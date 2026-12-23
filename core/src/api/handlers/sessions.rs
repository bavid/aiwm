//! Sessions, the documents attached to them, and saved voices.

use crate::api::dto::NewSessionDto;
use crate::api::dto::NewVoiceIdentityDto;
use crate::db::Session;
use crate::db::VoiceIdentity;
use crate::voice_identity;
use crate::voice_identity::CreateVoiceIdentity;
use crate::App;
use crate::CoreError;
use crate::Result;
use std::path::PathBuf;

const SESSION_CAPABILITIES: [&str; 3] = ["chat", "image", "video"];

pub async fn create_session(app: &App, body: NewSessionDto) -> Result<Session> {
    if body.name.trim().is_empty() {
        return Err(CoreError::Config("session name must not be empty".into()));
    }
    if !SESSION_CAPABILITIES.contains(&body.capability.as_str()) {
        return Err(CoreError::Config(format!(
            "unknown session capability {:?}",
            body.capability
        )));
    }
    app.db
        .sessions()
        .create(&body.capability, body.name.trim())
        .await
}

pub async fn list_sessions(app: &App, capability: &str) -> Result<Vec<Session>> {
    app.db.sessions().list_for(capability).await
}

pub async fn rename_session(app: &App, id: &str, name: &str) -> Result<()> {
    if name.trim().is_empty() {
        return Err(CoreError::Config("session name must not be empty".into()));
    }
    app.db.sessions().rename(id, name.trim()).await
}

pub async fn set_session_archived(app: &App, id: &str, archived: bool) -> Result<()> {
    app.db.sessions().set_archived(id, archived).await
}

pub async fn delete_session(app: &App, id: &str) -> Result<()> {
    app.db.sessions().delete(id).await
}

//
// Every "unknown id" here comes back as an `Option`/enum rather than an error,
// so the transports can turn it into a 404; the *limits* come back as
// `CoreError::Config`, which is already a 400.

/// `POST /sessions/{id}/documents` — read, chunk, and store a document for
/// local RAG grounding in this chat session. `path` is a path on this
/// machine; the file picker resolves it before calling here.
pub async fn attach_document(
    app: &App,
    session_id: &str,
    path: &str,
) -> Result<crate::db::Document> {
    if app.db.sessions().get(session_id).await?.is_none() {
        return Err(CoreError::Config(format!(
            "session {session_id} does not exist"
        )));
    }
    let file_path = std::path::Path::new(path);
    let name = file_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
        .to_string();
    let format = file_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let text = crate::rag::read_document(file_path)?;
    let chunks = crate::rag::chunk_text(
        &text,
        crate::rag::DEFAULT_CHUNK_WORDS,
        crate::rag::DEFAULT_OVERLAP_WORDS,
    );
    app.db
        .documents()
        .insert(
            crate::db::NewDocument {
                session_id: session_id.to_string(),
                name,
                source_path: path.to_string(),
                format,
            },
            &chunks,
        )
        .await
}

pub async fn list_documents(app: &App, session_id: &str) -> Result<Vec<crate::db::Document>> {
    app.db.documents().list_for_session(session_id).await
}

pub async fn delete_document(app: &App, id: &str) -> Result<()> {
    app.db.documents().delete(id).await
}

/// `POST /voice-identities` — save a reference clip + transcript under a
/// name, once, for reuse across many Dia narration calls. Copies the picked
/// file into AIWM's own data dir (`voice_identity::create_voice_identity`)
/// rather than referencing it in place.
pub async fn create_voice_identity(app: &App, body: NewVoiceIdentityDto) -> Result<VoiceIdentity> {
    voice_identity::create_voice_identity(
        &app.db,
        &app.paths.voice_identities_dir(),
        CreateVoiceIdentity {
            name: body.name,
            source_audio_path: PathBuf::from(body.source_audio_path),
            reference_transcript: body.reference_transcript,
        },
    )
    .await
}

pub async fn list_voice_identities(app: &App) -> Result<Vec<VoiceIdentity>> {
    app.db.voice_identities().list().await
}

pub async fn delete_voice_identity(app: &App, id: &str) -> Result<()> {
    let Some(identity) = app.db.voice_identities().get(id).await? else {
        return Ok(()); // already gone — deleting is idempotent, same as sessions/documents
    };
    voice_identity::delete_voice_identity(&app.db, &identity).await
}

//
// Portrait/reference images and Scene images are never generated here --
// they are plain `job_id`s pointing at a `job_type=image` job the caller
// already submitted through the ordinary Image capability (`submit_job`
// above). Story Studio only remembers which job was picked.
