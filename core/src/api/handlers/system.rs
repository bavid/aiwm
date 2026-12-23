//! The app itself: about, config, settings, telemetry and logs.

use crate::api::dto::AboutDto;
use crate::api::dto::ConfigUpdate;
use crate::config::Config;
use crate::telemetry::SystemTelemetry;
use crate::App;
use crate::CoreError;
use crate::Result;
use std::collections::BTreeMap;
use std::path::PathBuf;

pub fn about(app: &App) -> AboutDto {
    let outputs_dir = app.paths.outputs_dir();
    AboutDto {
        edition: crate::Edition::BUILT,
        core_version: crate::CORE_VERSION.to_string(),
        data_dir: app.paths.root().display().to_string(),
        store_path: app.config.store_path.display().to_string(),
        outputs_dir: outputs_dir.display().to_string(),
        outputs_bytes: dir_file_bytes(&outputs_dir),
        runtimes_dir: app.paths.runtimes_dir().display().to_string(),
        cache_dir: app.paths.cache_dir().display().to_string(),
        datasets_dir: app.paths.datasets_dir().display().to_string(),
        training_dir: app.paths.training_dir().display().to_string(),
        core_api_port: app.config.core_api_port,
        vram_budget_mb: app.scheduler.budget_mb(),
        offline_mode: app.offline(),
    }
}

/// Sum of the regular files directly in `dir` (the outputs folder is flat —
/// `<job_id>.png` / `.mp4`). Missing dir → 0.
fn dir_file_bytes(dir: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}

/// The current `config.toml` as it sits on disk, with the *live* offline flag
/// overlaid (the Settings UI shows and rewrites this).
pub fn config(app: &App) -> Result<Config> {
    let mut cfg = Config::read_from(&app.paths)?;
    cfg.offline_mode = app.offline();
    Ok(cfg)
}

/// Apply the user-editable fields, persist `config.toml`, and flip the live
/// offline switch. Most fields still need an app restart (`[llama]`,
/// `[paths]`, `vram_budget_mb`) — the UI says so. `[comfyui]` is the
/// exception: a change is pushed to [`ComfyUiAdapter::set_options`], which
/// live-restarts a server we manage (best-effort — a failure here doesn't
/// fail the save, since the new config is already persisted and will apply on
/// the next start regardless). Returns the full saved config.
pub async fn save_config(app: &App, update: ConfigUpdate) -> Result<Config> {
    if update.store_path.trim().is_empty() {
        return Err(CoreError::Config("store path must not be empty".into()));
    }
    let mut cfg = Config::read_from(&app.paths)?;
    let comfyui_changed = cfg.comfyui != update.comfyui;
    cfg.store_path = update.store_path.trim().into();
    cfg.offline_mode = update.offline_mode;
    cfg.vram_budget_mb = update.vram_budget_mb;
    cfg.llama = update.llama;
    cfg.comfyui = update.comfyui;
    cfg.models = update.models;
    cfg.paths.outputs_path = non_empty_path(&update.paths.outputs_path);
    cfg.paths.runtimes_path = non_empty_path(&update.paths.runtimes_path);
    cfg.paths.cache_path = non_empty_path(&update.paths.cache_path);
    cfg.paths.datasets_path = non_empty_path(&update.paths.datasets_path);
    cfg.paths.training_path = non_empty_path(&update.paths.training_path);
    cfg.retention = update.retention;
    cfg.civitai = update.civitai;
    cfg.save(&app.paths)?;
    app.set_offline(cfg.offline_mode);

    if comfyui_changed {
        if let Err(e) = app.comfyui.set_options(cfg.comfyui.to_options()).await {
            tracing::warn!(
                error = %e,
                "saved the new ComfyUI options, but the live restart failed — \
                 they'll still apply on the next manual restart"
            );
        }
    }
    Ok(cfg)
}

/// A blank field means "use the portable default", not a literal path.
fn non_empty_path(s: &str) -> Option<PathBuf> {
    let trimmed = s.trim();
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

pub fn telemetry(app: &App) -> SystemTelemetry {
    app.telemetry.latest()
}

pub async fn settings(app: &App) -> Result<BTreeMap<String, String>> {
    app.db.settings().all().await
}

pub async fn set_setting(app: &App, key: &str, value: &str) -> Result<()> {
    if key.trim().is_empty() {
        return Err(CoreError::Config("setting key must not be empty".into()));
    }
    app.db.settings().set(key, value).await
}

/// Tail of the current day's log file.
pub fn recent_logs(app: &App, lines: usize) -> Result<Vec<String>> {
    let dir = app.paths.logs_dir();
    let newest = std::fs::read_dir(&dir)
        .map_err(|e| CoreError::Config(format!("read {}: {e}", dir.display())))?
        .filter_map(std::result::Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with("aiwm.log"))
        .max_by_key(std::fs::DirEntry::file_name);

    let Some(entry) = newest else {
        return Ok(Vec::new());
    };
    let content = std::fs::read_to_string(entry.path())
        .map_err(|e| CoreError::Config(format!("read log: {e}")))?;
    let all: Vec<&str> = content.lines().collect();
    let start = all.len().saturating_sub(lines);
    Ok(all[start..].iter().map(|s| s.to_string()).collect())
}
