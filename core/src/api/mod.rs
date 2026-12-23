//! The core's outward surface, exposed over two transports that serialize the
//! **same** [`handlers`] outputs:
//!
//! - Tauri IPC — thin `#[tauri::command]` wrappers in `src-tauri`
//! - an HTTP + WebSocket server on `127.0.0.1:<core_api_port>` (ADR-008), which
//!   `aiwm-cored` can also use to serve the interface to a browser ([`WebOptions`])
//!
//! [`spawn`] starts that server plus the background job loop; the returned
//! [`Services`] handle stops both when dropped.

pub mod doc_models;
pub mod dto;
pub mod handlers;
mod http;
pub mod packages;
mod uploads;
mod web;

pub use web::WebOptions;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::task::JoinHandle;

use crate::orchestrator::JobOutcome;
use crate::{App, CoreError, Result};

/// Idle poll interval for the job loop when the queue is empty.
const JOB_LOOP_IDLE: Duration = Duration::from_millis(250);
/// Backoff after a job comes to rest `blocked` (needs a human or freed VRAM).
/// It stays in the runnable set, so without this the loop would re-check it as
/// fast as it can spin. A few seconds keeps it responsive without the churn.
const JOB_LOOP_BLOCKED_BACKOFF: Duration = Duration::from_secs(3);

/// A running HTTP/WS server. Bound address in [`ApiServer::addr`]; the task is
/// aborted on drop.
#[derive(Debug)]
pub struct ApiServer {
    pub addr: SocketAddr,
    task: JoinHandle<()>,
}

impl ApiServer {
    /// Bind and serve the plain API, without the interface.
    pub async fn bind(app: Arc<App>, addr: SocketAddr) -> Result<Self> {
        Self::bind_web(app, addr, &WebOptions::default()).await
    }

    async fn bind_web(app: Arc<App>, addr: SocketAddr, web: &WebOptions) -> Result<Self> {
        let router = http::router(app, web)?;
        let listener = tokio::net::TcpListener::bind(addr)
            .await
            .map_err(CoreError::Io)?;
        let addr = listener.local_addr().map_err(CoreError::Io)?;
        let task = tokio::spawn(async move {
            if let Err(e) = axum::serve(listener, router).await {
                tracing::error!(error = %e, "core API server stopped");
            }
        });
        Ok(Self { addr, task })
    }
}

impl Drop for ApiServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The core's long-running background work: the loopback API, the job loop and
/// the download worker.
#[derive(Debug)]
pub struct Services {
    api: ApiServer,
    job_loop: JoinHandle<()>,
    download_worker: JoinHandle<()>,
}

impl Services {
    /// The address the loopback API is bound to.
    pub fn api_addr(&self) -> SocketAddr {
        self.api.addr
    }
}

impl Drop for Services {
    fn drop(&mut self) {
        self.job_loop.abort();
        self.download_worker.abort();
    }
}

/// Start the loopback API (on `127.0.0.1:core_api_port`), the job loop and the
/// download worker.
pub async fn spawn(app: Arc<App>) -> Result<Services> {
    spawn_web(app, &WebOptions::default()).await
}

/// Like [`spawn`], reached the way `web` says.
pub async fn spawn_web(app: Arc<App>, web: &WebOptions) -> Result<Services> {
    let addr = SocketAddr::from((web.listen, app.config.core_api_port));
    start(app, addr, web).await
}

/// Like [`spawn`] but with an explicit bind address (tests use `127.0.0.1:0`).
pub async fn spawn_on(app: Arc<App>, api_addr: SocketAddr) -> Result<Services> {
    start(app, api_addr, &WebOptions::default()).await
}

async fn start(app: Arc<App>, api_addr: SocketAddr, web: &WebOptions) -> Result<Services> {
    let api = ApiServer::bind_web(app.clone(), api_addr, web).await?;
    tracing::info!(addr = %api.addr, "core API listening");

    let download_worker = tokio::spawn(app.downloads.clone().run());
    let job_loop = tokio::spawn(run_job_loop(app));
    Ok(Services {
        api,
        job_loop,
        download_worker,
    })
}

async fn run_job_loop(app: Arc<App>) {
    loop {
        match app.jobs.run_next().await {
            Ok(Some(JobOutcome::Blocked { job_id, reason })) => {
                tracing::debug!(%job_id, %reason, "job blocked — backing off");
                tokio::time::sleep(JOB_LOOP_BLOCKED_BACKOFF).await;
            }
            Ok(Some(outcome)) => tracing::info!(?outcome, "job finished"),
            Ok(None) => tokio::time::sleep(JOB_LOOP_IDLE).await,
            Err(e) => {
                tracing::error!(error = %e, "job loop error");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests;
