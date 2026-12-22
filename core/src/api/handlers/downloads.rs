//! The download queue.

use crate::api::dto::EnqueueDownloadDto;
use crate::db::Download;
use crate::download::EnqueueRequest;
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
