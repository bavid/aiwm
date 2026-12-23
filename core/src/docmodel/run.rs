//! What the `document_read` and `document_test` jobs do: ask the loaded model
//! for a document's values, and compare them with the confirmed ones.

use std::sync::Arc;

use serde_json::Value;
use tokio::sync::{mpsc, watch};

use super::score::{score, Score};
use super::Template;
use crate::db::{Database, EventLevel, Job};
use crate::runtime::{GenerationEvent, GenerationOptions, LlamaCppAdapter};
use crate::{CoreError, Result};

/// Enough for an invoice with about a hundred rows.
const MAX_ANSWER_TOKENS: i32 = 6000;

/// `None`: cancelled.
pub type Stoppable<T> = Option<T>;

fn refusal(message: impl Into<String>) -> CoreError {
    CoreError::Config(message.into())
}

/// Resolves once the user cancels; never, when nobody can any more.
async fn cancelled(cancel: &mut watch::Receiver<bool>) {
    if cancel.wait_for(|c| *c).await.is_err() {
        std::future::pending::<()>().await;
    }
}

/// The values the loaded model reads out of `text`.
async fn read(
    llama: &Arc<LlamaCppAdapter>,
    template: &Template,
    text: &str,
    cancel: &mut watch::Receiver<bool>,
) -> Result<Stoppable<Value>> {
    let prompt = template.prompt(text);
    let opts = GenerationOptions::json(template.schema());
    let (tx, mut rx) = mpsc::channel::<GenerationEvent>(64);
    let ask = llama.stream_completion_with(&prompt, MAX_ANSWER_TOKENS, &opts, tx);
    let listen = async {
        let mut answer = String::new();
        while let Some(event) = rx.recv().await {
            if let GenerationEvent::Token(t) = event {
                answer.push_str(&t);
            }
        }
        answer
    };
    let answer = tokio::select! {
        (asked, answer) = async { tokio::join!(ask, listen) } => {
            asked.map_err(|e| refusal(format!(
                "the model did not take this document, it may be too long for it ({e})"
            )))?;
            answer
        }
        () = cancelled(cancel) => return Ok(None),
    };
    let value: Value = serde_json::from_str(&answer)
        .map_err(|_| refusal("the model's answer broke off; the document may be too long"))?;
    Ok(Some(template.normalize(&value)))
}

/// Reads the documents of a `document_read` job. One that fails is marked and
/// does not stop the others.
pub async fn read_items(
    db: &Database,
    llama: &Arc<LlamaCppAdapter>,
    job: &Job,
    item_ids: &[String],
    model_name: &str,
    mut cancel: watch::Receiver<bool>,
) -> Result<Stoppable<()>> {
    let job_id = &job.id;
    let mut failed = 0;
    for (i, id) in item_ids.iter().enumerate() {
        report(db, job_id, i, item_ids.len()).await?;
        // Deleted or confirmed while the job was waiting.
        let Some(item) = db.doc_models().item(id).await? else {
            continue;
        };
        if item.verified_at.is_some() {
            continue;
        }
        let Some(template) = db.doc_models().template(&item.template_id).await? else {
            continue;
        };
        match read(llama, &template.template, &item.text, &mut cancel).await {
            Ok(None) => return Ok(None),
            Ok(Some(values)) => {
                db.doc_models()
                    .set_read(id, model_name, &job.created_at, Ok(&values))
                    .await?;
            }
            Err(e) => {
                failed += 1;
                db.doc_models()
                    .set_read(id, model_name, &job.created_at, Err(&e.to_string()))
                    .await?;
            }
        }
    }
    report(db, job_id, item_ids.len(), item_ids.len()).await?;
    let summary = format!("{} document(s) read", item_ids.len() - failed);
    db.jobs()
        .append_event(job_id, EventLevel::Info, &summary)
        .await?;
    if failed > 0 && failed == item_ids.len() {
        return Err(refusal("none of the documents could be read"));
    }
    Ok(Some(()))
}

/// Has the loaded model read the documents kept for testing and stores how
/// often it agrees with the user.
pub async fn test_model(
    db: &Database,
    llama: &Arc<LlamaCppAdapter>,
    job_id: &str,
    template_id: &str,
    model_id: &str,
    mut cancel: watch::Receiver<bool>,
) -> Result<Stoppable<()>> {
    let template = db
        .doc_models()
        .template(template_id)
        .await?
        .ok_or_else(|| refusal("this template no longer exists"))?
        .template;
    let documents: Vec<(String, Value)> = db
        .doc_models()
        .items(template_id)
        .await?
        .into_iter()
        .filter(|i| i.for_testing && i.verified_at.is_some())
        .filter_map(|i| Some((i.text, i.values?)))
        .collect();
    if documents.is_empty() {
        return Err(refusal(
            "no document kept for testing is confirmed yet, so there is nothing to compare with",
        ));
    }
    let (mut total, mut docs_right, mut unread) = (Score::default(), 0, 0);
    for (i, (text, expected)) in documents.iter().enumerate() {
        report(db, job_id, i, documents.len()).await?;
        let one = match read(llama, &template, text, &mut cancel).await {
            Ok(None) => return Ok(None),
            Ok(Some(values)) => score(&template, expected, &values),
            // An answer that cannot be used is wrong in every field, also in
            // those that are empty on the document.
            Err(e) => {
                tracing::info!(error = %e, "a test document could not be read");
                unread += 1;
                Score {
                    right: 0,
                    total: score(&template, expected, expected).total,
                }
            }
        };
        docs_right += u32::from(one.right == one.total);
        total = total.plus(one);
    }
    if unread == documents.len() {
        return Err(refusal("the model could not read any of the documents"));
    }
    let docs_total = u32::try_from(documents.len()).unwrap_or(u32::MAX);
    db.doc_models()
        .set_score(
            template_id,
            model_id,
            (total.right, total.total),
            (docs_right, docs_total),
        )
        .await?;
    let summary = format!(
        "{} of {} fields right, {docs_right} of {docs_total} documents without a mistake",
        total.right, total.total
    );
    db.jobs()
        .append_event(job_id, EventLevel::Info, &summary)
        .await?;
    report(db, job_id, documents.len(), documents.len()).await?;
    Ok(Some(()))
}

/// Progress for the interface, in the job's result.
async fn report(db: &Database, job_id: &str, done: usize, of: usize) -> Result<()> {
    let progress = serde_json::json!({ "phase": "reading", "done": done, "of": of });
    db.jobs().set_result(job_id, &progress.to_string()).await
}
