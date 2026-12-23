//! Where data lives, cleaning it up, and backup.

use crate::config::Config;
use crate::App;
use crate::CoreError;
use crate::Result;

/// `POST /outputs/cleanup` — apply the configured output-retention policy to
/// `<outputs_dir>` right now (the Settings "Clean up now" button). Reads
/// `config.toml` fresh rather than the startup snapshot, so a policy change
/// just saved via `save_config` applies immediately, no restart needed. See
/// `cleanup::outputs`'s module doc for why this only ever deletes files, never
/// a job's DB row.
pub async fn cleanup_outputs(app: &App) -> Result<crate::cleanup::SweepResult> {
    let cfg = Config::read_from(&app.paths)?;
    let policy = cfg.retention.to_policy();
    let dir = app.paths.outputs_dir();
    tokio::task::spawn_blocking(move || crate::cleanup::outputs::sweep(&dir, policy))
        .await
        .map_err(|e| CoreError::Config(format!("cleanup task did not finish: {e}")))
}

/// Storage overview + the "safe to delete" reports (Phase 6.8).
pub async fn storage_report(app: &App) -> Result<crate::cleanup::StorageReport> {
    let models = app.db.models().list().await?;
    Ok(crate::cleanup::report(
        &models,
        &app.config.store_path,
        crate::cleanup::DEFAULT_STALE_DAYS,
    ))
}

/// `GET /storage/locations` — every folder the app writes to (outputs,
/// datasets, training, the model store, runtimes, cache, downloads staging,
/// logs, backups, voice identities, ComfyUI scratch, pending import), each
/// with its size on disk, free/total space on its volume, and whether it
/// can be pointed elsewhere in Settings (Plan 10, Plan 13).
pub async fn storage_locations(app: &App) -> Result<Vec<crate::cleanup::StorageLocation>> {
    crate::cleanup::locations::report(&app.paths, &app.config.store_path).await
}

/// `GET /cleanup/scan` — what the app generated and could remove, grouped
/// with counts and sizes, plus what was deliberately not offered (Plan 13).
/// Reports only. Reads `config.toml` fresh for the retention rule, like
/// [`cleanup_outputs`], so a policy just saved applies without a restart.
pub async fn cleanup_scan(app: &App) -> Result<crate::cleanup::CleanupReport> {
    let cfg = Config::read_from(&app.paths)?;
    let ctx = crate::cleanup::scan::ScanContext {
        paths: app.paths.clone(),
        store: app.config.store_path.clone(),
        policy: cfg.retention.to_policy(),
    };
    crate::cleanup::scan::report(&app.db, &ctx).await
}

/// `POST /cleanup/apply` — delete the selected scan entries through the
/// existing gates, or with `dry_run` list exactly what would go (Plan 13).
/// The retention rule is read fresh, like [`cleanup_scan`]. A busy dataset,
/// an unfinished run or an active download among the selections refuses the
/// whole request before anything is deleted; only a real run writes the
/// cleanup log.
pub async fn cleanup_apply(
    app: &App,
    req: crate::cleanup::ApplyRequest,
) -> Result<crate::cleanup::ApplyResult> {
    let cfg = Config::read_from(&app.paths)?;
    let ctx = crate::cleanup::scan::ScanContext {
        paths: app.paths.clone(),
        store: app.config.store_path.clone(),
        policy: cfg.retention.to_policy(),
    };
    crate::cleanup::apply::apply(&app.db, &ctx, req).await
}

/// Rows `GET /cleanup/log` returns when the caller names no limit — the
/// page's "Cleanup history".
pub const DEFAULT_CLEANUP_LOG_LIMIT: i64 = 20;

/// `GET /cleanup/log` — the newest cleanup history rows, newest first.
pub async fn cleanup_log(app: &App, limit: Option<i64>) -> Result<Vec<crate::db::CleanupLogEntry>> {
    app.db
        .cleanup_log()
        .list(limit.unwrap_or(DEFAULT_CLEANUP_LOG_LIMIT))
        .await
}

/// Build the export archive (zip bytes) — `GET /export` streams this.
pub async fn export_backup(app: &App) -> Result<Vec<u8>> {
    crate::backup::export(&app.paths, &app.db).await
}

/// Write the export to `<data>/exports/` and return the path (the Tauri command
/// uses this; the browser downloads the bytes instead).
pub async fn export_backup_to_file(app: &App) -> Result<String> {
    let path = crate::backup::export_to_file(&app.paths, &app.db).await?;
    Ok(path.to_string_lossy().into_owned())
}

/// A backup holds the database, never model files.
pub const MAX_BACKUP_BYTES: usize = 512 * 1024 * 1024;

/// Validate an export archive and stage it for the next startup.
pub async fn import_backup(app: &App, zip_bytes: &[u8]) -> Result<crate::backup::ImportSummary> {
    crate::backup::stage_import(&app.paths, zip_bytes, &app.db).await
}

/// Same, from a path on disk (the Tauri command; the user picks a file).
pub async fn import_backup_from_file(
    app: &App,
    path: &str,
) -> Result<crate::backup::ImportSummary> {
    let unreadable = |e: std::io::Error| CoreError::Config(format!("cannot read {path}: {e}"));
    let meta = tokio::fs::metadata(path).await.map_err(unreadable)?;
    if !meta.is_file() || meta.len() > MAX_BACKUP_BYTES as u64 {
        return Err(CoreError::Config(format!("{path} is not an AIWM backup")));
    }
    let bytes = tokio::fs::read(path).await.map_err(unreadable)?;
    import_backup(app, &bytes).await
}
