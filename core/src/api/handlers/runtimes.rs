//! Runtimes: status, installs, attached engines and unloading.

use crate::api::dto::AttachExternalDto;
use crate::api::dto::DetachEngineDto;
use crate::api::dto::RuntimeStatusDto;
use crate::App;
use crate::CoreError;
use crate::Result;

/// `GET /external-engines` — bring-your-own-engine (7.x): already-running
/// local LLM servers found on well-known ports (Ollama, LM Studio), so the
/// user can attach to one instead of installing AIWM's own llama-server.
pub async fn external_engines(_app: &App) -> Vec<crate::runtime::DetectedEngine> {
    crate::runtime::detect_external_engines().await
}

/// `POST /external-engines/attach` — point the llama.cpp runtime slot at an
/// already-running external server instead of a self-managed one.
pub async fn attach_external_engine(app: &App, body: AttachExternalDto) -> Result<()> {
    app.llama
        .attach_external(body.port, &body.model_id, body.vram_mb)
        .await
}

/// `POST /external-engines/detach` — release the runtime slot without
/// touching a process AIWM doesn't own (a no-op if `model_id` isn't the
/// currently resident one).
pub async fn detach_engine(app: &App, body: DetachEngineDto) -> Result<()> {
    use crate::runtime::RuntimeAdapter;
    app.llama.unload_model(&body.model_id).await
}

/// `POST /models/{id}/unload` — manually free a resident model's VRAM/RAM
/// without waiting for the scheduler to evict it for something else. Works
/// for any runtime (llama.cpp, ComfyUI, Colibri) since it looks the model up
/// by which one currently has it loaded, rather than assuming llama.cpp like
/// [`detach_engine`]. A no-op error rather than silent success when the model
/// isn't actually resident, so a stale "Unload" click says why it did nothing.
///
/// Unloading the dataset captioners (`dataset-vision-pipeline`) while a prep
/// is running is harmless: the sidecar drops its cached engines, and the next
/// frame's caption request simply loads them again (costing one reload).
pub async fn unload_model(app: &App, model_id: &str) -> Result<()> {
    match app.runtimes.runtime_with_model(model_id) {
        Some(runtime) => runtime.unload_model(model_id).await,
        None => Err(CoreError::Config(format!(
            "model {model_id} is not currently loaded"
        ))),
    }
}

pub async fn runtimes(app: &App) -> Vec<RuntimeStatusDto> {
    let mut out = Vec::new();
    for adapter in app.runtimes.all() {
        out.push(RuntimeStatusDto {
            id: adapter.id().to_string(),
            kind: adapter.kind(),
            health: adapter.health().await,
            vram_used_mb: adapter.vram_used_mb(),
            detail: adapter.detail(),
            loaded_models: adapter.loaded_models(),
        });
    }
    out
}

/// Kick off the pinned llama.cpp download+install in the background. Returns
/// immediately (`"started"`); progress shows up in [`runtimes`]'s `detail`.
/// Returns `"already_installed"` when it is already there, and errors up front
/// on offline mode or an in-flight install.
pub fn install_llamacpp(app: &App) -> Result<&'static str> {
    if app.offline() {
        return Err(CoreError::Config(
            "offline mode is on — cannot download llama.cpp".into(),
        ));
    }
    if app.llama.is_installed() {
        return Ok("already_installed");
    }
    if matches!(
        app.llama.install_state(),
        crate::runtime::InstallState::Running { .. }
    ) {
        return Err(CoreError::Config(
            "a llama.cpp install is already running".into(),
        ));
    }

    let llama = app.llama.clone();
    let offline = app.offline();
    tokio::spawn(async move {
        if let Err(e) = llama.install(offline).await {
            tracing::error!(error = %e, "llama.cpp install failed");
        }
    });
    Ok("started")
}

/// Kick off the pinned ComfyUI install (uv + source + venv + torch + deps) in
/// the background. Same contract as [`install_llamacpp`]: `"started"` /
/// `"already_installed"`, errors up front on offline mode or an in-flight run.
pub fn install_comfyui(app: &App) -> Result<&'static str> {
    if app.offline() {
        return Err(CoreError::Config(
            "offline mode is on — cannot download ComfyUI".into(),
        ));
    }
    if app.comfyui.is_installed() {
        return Ok("already_installed");
    }
    if app.comfyui.is_installing() {
        return Err(CoreError::Config(
            "a ComfyUI install is already running".into(),
        ));
    }

    let comfyui = app.comfyui.clone();
    let offline = app.offline();
    tokio::spawn(async move {
        if let Err(e) = comfyui.install(offline).await {
            tracing::error!(error = %e, "ComfyUI install failed");
        }
    });
    Ok("started")
}

/// Kick off the pinned Colibri release download+extract (CPU-only — see
/// `runtime::colibri`'s module doc for why the GPU tier isn't automated) in
/// the background. Same contract as [`install_comfyui`].
pub fn install_colibri(app: &App) -> Result<&'static str> {
    if app.offline() {
        return Err(CoreError::Config(
            "offline mode is on — cannot download Colibri".into(),
        ));
    }
    if app.colibri.is_installed() {
        return Ok("already_installed");
    }
    if app.colibri.is_installing() {
        return Err(CoreError::Config(
            "a Colibri install is already running".into(),
        ));
    }

    let colibri = app.colibri.clone();
    let offline = app.offline();
    tokio::spawn(async move {
        if let Err(e) = colibri.install(offline).await {
            tracing::error!(error = %e, "Colibri install failed");
        }
    });
    Ok("started")
}

/// Kick off the pinned Hermes install (`uv` venv + `hermes-agent` + a
/// best-effort `hermes postinstall`) in the background. Same contract as
/// [`install_comfyui`].
pub fn install_hermes(app: &App) -> Result<&'static str> {
    if app.offline() {
        return Err(CoreError::Config(
            "offline mode is on — cannot download Hermes".into(),
        ));
    }
    if app.hermes.is_installed() {
        return Ok("already_installed");
    }
    if app.hermes.is_installing() {
        return Err(CoreError::Config(
            "a Hermes install is already running".into(),
        ));
    }

    let hermes = app.hermes.clone();
    let offline = app.offline();
    tokio::spawn(async move {
        if let Err(e) = hermes.install(offline).await {
            tracing::error!(error = %e, "Hermes install failed");
        }
    });
    Ok("started")
}

/// Deterministic "is a newer version available upstream" check for the five
/// externally-sourced tools AIWM installs or resolves (`GET
/// /runtimes/versions`) — see [`crate::runtime`]'s `version_check` module doc
/// for exactly which upstream each tool is checked against. **Not** the
/// LLM-driven per-model [`upgrade_check`] above (job type `upgrade_check`,
/// Phase 6.7) — that answers "is there a better MODEL on Hugging Face"; this
/// answers "did AIWM's own curated pin for ComfyUI/llama.cpp/Colibri/Hermes/
/// OpenCode fall behind upstream". Refuses up front in offline mode, exactly
/// like `install_llamacpp` et al.
pub async fn check_tool_versions(app: &App) -> Result<Vec<crate::runtime::ToolVersionCheck>> {
    crate::runtime::check_versions(app.offline()).await
}

/// Availability of the agent runtimes (`GET /agent-runtimes`). The UI's profile
/// form uses `installed` to enable each runtime option.
pub fn agent_runtimes(app: &App) -> Vec<crate::api::dto::AgentRuntimeDto> {
    use crate::api::dto::AgentRuntimeDto;
    vec![
        AgentRuntimeDto {
            id: "opencode".into(),
            installed: app.opencode.is_installed(),
            install: None,
        },
        AgentRuntimeDto {
            id: "hermes".into(),
            installed: app.hermes.is_installed(),
            install: Some(app.hermes.install_state()),
        },
    ]
}
