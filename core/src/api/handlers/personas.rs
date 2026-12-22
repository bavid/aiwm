//! Personas and which one a session uses.

use crate::api::dto::ActivePersonaDto;
use crate::api::dto::PersonaBodyDto;
use crate::api::dto::SetSessionPersonaDto;
use crate::db::Persona;
use crate::persona;
use crate::App;
use crate::Result;

pub async fn list_personas(app: &App) -> Result<Vec<Persona>> {
    app.db.personas().list().await
}

pub async fn create_persona(app: &App, body: PersonaBodyDto) -> Result<Persona> {
    persona::create(&app.db, &body.name, &body.icon, &body.system_prompt).await
}

/// `None` = no such persona (404).
pub async fn update_persona(app: &App, id: &str, body: PersonaBodyDto) -> Result<Option<Persona>> {
    persona::update(&app.db, id, &body.name, &body.icon, &body.system_prompt).await
}

/// Deleting also clears every reference to the persona (sessions pointing at it,
/// the global active key). Idempotent, like sessions and documents: an unknown id
/// is a success, and the returned flag only says whether a row was really there.
pub async fn delete_persona(app: &App, id: &str) -> Result<bool> {
    app.db.personas().delete(id).await
}

pub async fn active_persona(app: &App) -> Result<ActivePersonaDto> {
    Ok(ActivePersonaDto {
        id: persona::active(&app.db).await?.map(|p| p.id),
    })
}

/// `false` = the id names no persona (404). `{ id: null }` clears the global
/// choice.
///
/// Takes the same [`ActivePersonaDto`] [`active_persona`] hands back, so HTTP and
/// Tauri cross into the core through one shape rather than two.
pub async fn set_active_persona(app: &App, body: ActivePersonaDto) -> Result<bool> {
    persona::set_active(&app.db, body.id.as_deref()).await
}

pub async fn set_session_persona(
    app: &App,
    session_id: &str,
    body: SetSessionPersonaDto,
) -> Result<persona::SetSessionPersona> {
    persona::set_session_persona(&app.db, session_id, body.mode, body.persona_id.as_deref()).await
}

/// The persona a chat would actually use plus where it came from, so the Chat
/// tab's chip never re-implements the rule. `session_id` is optional: `None` is
/// the "Ungrouped" case, where only the global persona applies.
pub async fn effective_persona(
    app: &App,
    session_id: Option<&str>,
) -> Result<persona::EffectivePersona> {
    persona::resolve_effective(&app.db, session_id).await
}
