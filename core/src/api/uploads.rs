//! Files sent from a browser. The desktop app hands over paths; a browser can
//! only hand over bytes, so they are stored in the data folder and every other
//! route then takes the resulting path.

use std::path::Path as FsPath;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::Json;
use futures_util::StreamExt as _;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt as _;

use super::handlers;
use super::http::ApiError;
use crate::{App, CoreError, Result};

/// Enough for a video or a voice clip; models come in through Downloads.
const MAX_UPLOAD_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// In bytes: file systems count those, not characters.
const MAX_NAME_LEN: usize = 120;
/// Kept free on the data volume, for the database and the logs.
const MIN_FREE_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Debug, Serialize)]
pub(super) struct Uploaded {
    path: String,
}

/// `POST /uploads/{name}` with the file as the body.
pub(super) async fn upload(
    State(app): State<Arc<App>>,
    Path(name): Path<String>,
    body: Body,
) -> std::result::Result<Json<Uploaded>, ApiError> {
    let dir = app.paths.root().join("uploads");
    let limit = match crate::cleanup::volume_free(app.paths.root()) {
        Some((free, _)) => MAX_UPLOAD_BYTES.min(free.saturating_sub(MIN_FREE_BYTES)),
        None => MAX_UPLOAD_BYTES,
    };
    let path = store(&dir, &name, body, limit).await?;
    Ok(Json(Uploaded { path }))
}

async fn store(dir: &FsPath, name: &str, body: Body, limit: u64) -> Result<String> {
    tokio::fs::create_dir_all(dir)
        .await
        .map_err(CoreError::Io)?;
    let path = dir.join(format!("{}-{}", uuid::Uuid::now_v7(), safe_name(name)));
    if let Err(e) = write_all(&path, body, limit).await {
        let _ = tokio::fs::remove_file(&path).await;
        return Err(e);
    }
    Ok(path.to_string_lossy().into_owned())
}

async fn write_all(path: &FsPath, body: Body, limit: u64) -> Result<()> {
    let mut file = tokio::fs::File::create(path).await.map_err(CoreError::Io)?;
    let mut chunks = body.into_data_stream();
    let mut written = 0u64;
    while let Some(chunk) = chunks.next().await {
        let chunk = chunk.map_err(|e| CoreError::Config(format!("upload broke off: {e}")))?;
        written += chunk.len() as u64;
        if written > limit {
            return Err(CoreError::Config(format!(
                "the file is larger than the {} MB there is room for",
                limit / (1024 * 1024)
            )));
        }
        file.write_all(&chunk).await.map_err(CoreError::Io)?;
    }
    file.flush().await.map_err(CoreError::Io)
}

/// Letters, digits and a few signs of the original name, so that it can
/// neither leave the folder nor confuse a tool. Keeps the extension.
fn safe_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut start = clean.len().saturating_sub(MAX_NAME_LEN);
    while !clean.is_char_boundary(start) {
        start += 1;
    }
    let tail = &clean[start..];
    match tail.trim_matches('.') {
        "" => "file".to_string(),
        rest => rest.to_string(),
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct ImportFile {
    path: String,
}

/// `POST /import/file` — restore a backup that already lies on this machine.
pub(super) async fn import_from_file(
    State(app): State<Arc<App>>,
    Json(body): Json<ImportFile>,
) -> std::result::Result<Json<crate::backup::ImportSummary>, ApiError> {
    Ok(Json(
        handlers::import_backup_from_file(&app, &body.path).await?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_cannot_leave_the_folder() {
        assert_eq!(safe_name("clip 1.wav"), "clip_1.wav");
        assert_eq!(safe_name("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(safe_name("C:\\x\\y.png"), "C__x_y.png");
        assert_eq!(safe_name(".."), "file");
        assert!(safe_name(&"ü".repeat(500)).len() <= MAX_NAME_LEN);
        assert!(safe_name(&format!("{}.png", "a".repeat(500))).ends_with(".png"));
    }

    #[tokio::test]
    async fn an_upload_is_stored_and_one_too_large_leaves_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let path = store(tmp.path(), "a.txt", Body::from("hello"), 5)
            .await
            .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"hello");
        std::fs::remove_file(path).unwrap();

        let err = store(tmp.path(), "a.txt", Body::from("hello!"), 5).await;
        assert!(err.is_err());
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
    }
}
