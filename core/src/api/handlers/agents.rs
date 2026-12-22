//! Coding agents, their sessions, and the external launcher.

use crate::api::dto::AgentPermissionDto;
use crate::api::dto::AgentSessionDetailDto;
use crate::api::dto::LaunchExternalDto;
use crate::api::dto::NewAgentDto;
use crate::api::dto::OpenAgentSessionDto;
use crate::db::Agent;
use crate::db::AgentSession;
use crate::db::NewAgent;
use crate::launcher::LaunchRequest;
use crate::App;
use crate::CoreError;
use crate::LaunchInfo;
use crate::Result;
use std::path::PathBuf;

pub async fn create_agent(app: &App, body: NewAgentDto) -> Result<Agent> {
    if body.name.trim().is_empty() {
        return Err(CoreError::Config("agent name must not be empty".into()));
    }
    if body.workspace_path.trim().is_empty() {
        return Err(CoreError::Config("workspace path must not be empty".into()));
    }
    if crate::AgentKind::from_adapter(body.adapter.trim()).is_none() {
        return Err(CoreError::Config(format!(
            "unknown agent adapter {:?}",
            body.adapter
        )));
    }
    app.db
        .agents()
        .create(NewAgent {
            name: body.name.trim().to_string(),
            adapter: body.adapter.trim().to_string(),
            model_id: body.model_id.filter(|s| !s.trim().is_empty()),
            workspace_path: body.workspace_path.trim().to_string(),
            allowed_paths: body.allowed_paths,
            toolset: body.toolset,
        })
        .await
}

pub async fn list_agents(app: &App) -> Result<Vec<Agent>> {
    app.db.agents().list().await
}

pub async fn delete_agent(app: &App, id: &str) -> Result<()> {
    app.db.agents().delete(id).await
}

/// Open a session and (optionally) send the first turn. The coding model is
/// placed + pinned before the runtime session opens.
pub async fn open_agent_session(app: &App, body: OpenAgentSessionDto) -> Result<AgentSession> {
    app.agents
        .open(&body.agent_id, body.first_message.as_deref())
        .await
}

/// A session plus its transcript. `None` = no such session.
pub async fn agent_session_detail(app: &App, id: &str) -> Result<Option<AgentSessionDetailDto>> {
    let Some(session) = app.db.agents().session(id).await? else {
        return Ok(None);
    };
    let events = app.db.agents().session_events(id).await?;
    Ok(Some(AgentSessionDetailDto {
        live: app.agents.is_live(id),
        session,
        events,
    }))
}

pub async fn agent_session_message(app: &App, id: &str, text: &str) -> Result<()> {
    if text.trim().is_empty() {
        return Err(CoreError::Config("message must not be empty".into()));
    }
    app.agents.message(id, text).await
}

pub async fn agent_session_permission(app: &App, id: &str, body: AgentPermissionDto) -> Result<()> {
    app.agents.reply(id, &body.request_id, body.decision).await
}

pub async fn stop_agent_session(app: &App, id: &str) -> Result<()> {
    app.agents.stop(id).await
}

/// Open a real, independent terminal running the requested tool against a
/// pinned local model. See the `launcher` module docs for why this
/// deliberately does not go through the same Job-Object supervision as
/// everything else `App` spawns.
pub async fn launch_external(app: &App, body: LaunchExternalDto) -> Result<LaunchInfo> {
    if body.workspace.trim().is_empty() {
        return Err(CoreError::Config("workspace path must not be empty".into()));
    }
    app.launcher
        .launch(LaunchRequest {
            tool: body.tool,
            model_id: body.model_id.filter(|s| !s.trim().is_empty()),
            workspace: PathBuf::from(body.workspace.trim()),
        })
        .await
}

/// What's pinned for an external launch right now, if anything.
pub fn launcher_status(app: &App) -> Option<LaunchInfo> {
    app.launcher.status()
}

/// Release the pinned model. Cannot close the terminal window itself — see
/// the `launcher` module docs.
pub async fn stop_external_launch(app: &App) -> Result<()> {
    app.launcher.stop().await
}
