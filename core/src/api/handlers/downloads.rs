//! The download queue.

use crate::api::dto::EnqueueDownloadDto;
use crate::db::Download;
use crate::download::EnqueueRequest;
use crate::edition::{link_target, Edition, LinkTarget};
use crate::App;
use crate::CoreError;
use crate::Result;

pub async fn list_downloads(app: &App) -> Result<Vec<Download>> {
    app.downloads.list().await
}

/// Queue a model download (from a Discover card). Refused in offline mode.
pub async fn enqueue_download(app: &App, dto: EnqueueDownloadDto) -> Result<Download> {
    let filename = std::path::Path::new(dto.filename.trim())
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| CoreError::Config("download needs a filename".into()))?
        .to_string();
    if !Edition::BUILT.allows_adult() {
        check_source(app, &dto).await?;
    }
    let origin = crate::download::DownloadOrigin::from_dto(dto.origin.as_ref())?;
    app.downloads
        .enqueue(EnqueueRequest {
            url: dto.url,
            filename,
            model_type: dto.model_type.filter(|s| !s.trim().is_empty()),
            sha256: dto.sha256.filter(|s| !s.trim().is_empty()),
            size_bytes: dto.size_bytes,
            roles: dto.roles,
            origin,
        })
        .await
}

/// The Business edition looks up what a link loads before it loads it; looking
/// it up refuses adult models. Models from the built-in list are known by their
/// checksum, which the download is held to.
async fn check_source(app: &App, dto: &EnqueueDownloadDto) -> Result<()> {
    let is_curated = dto
        .sha256
        .as_deref()
        .is_some_and(|sha| crate::model::catalog::find_by_sha256(sha).is_some());
    if is_curated {
        return Ok(());
    }
    match link_target(&dto.url) {
        LinkTarget::HuggingFace(repo) => app.registry.details(&repo).await.map(|_| ()),
        LinkTarget::Civitai => {
            let origin = dto.origin.as_ref().filter(|o| o.source == "civitai");
            let model_id = origin.map(|o| o.model_id.as_str()).ok_or_else(|| {
                CoreError::Config(
                    "a direct Civitai link does not say which model it is; the Business edition \
                     loads Civitai models from Discover"
                        .into(),
                )
            })?;
            app.civitai_registry.details(model_id).await.map(|_| ())
        }
        LinkTarget::Elsewhere => Err(CoreError::Config(
            "the Business edition downloads models from Hugging Face and Civitai only".into(),
        )),
    }
}

pub async fn pause_download(app: &App, id: &str) -> Result<()> {
    app.downloads.pause(id).await
}

pub async fn resume_download(app: &App, id: &str) -> Result<()> {
    app.downloads.resume(id).await
}

pub async fn cancel_download(app: &App, id: &str) -> Result<()> {
    app.downloads.cancel(id).await
}

/// Remove one finished (`done` / `failed`) download from the history —
/// housekeeping only, never touches an already-imported model.
pub async fn delete_download(app: &App, id: &str) -> Result<()> {
    app.downloads.delete(id).await
}

/// Clear every finished download at once — the "history is full of stuff I
/// already deleted" cleanup. Returns how many rows were removed.
pub async fn clear_finished_downloads(app: &App) -> Result<u64> {
    app.downloads.clear_finished().await
}
