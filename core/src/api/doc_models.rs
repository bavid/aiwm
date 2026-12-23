//! Document models: templates, documents and the jobs that read, test, train.

use std::path::{Component, Path};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::db::{DocItem, DocScore, DocTemplate, Job, NewJob};
use crate::docmodel::{pdf, problems, template, train, xrechnung, Problem, Template};
use crate::{App, CoreError, Result};

/// Per request; more go in with the next one.
const MAX_FILES: usize = 200;

#[derive(Debug, Serialize)]
pub struct DocOverviewDto {
    pub templates: Vec<DocTemplate>,
    /// The built-in template to start from.
    pub invoice: Template,
    pub bases: Vec<DocBaseDto>,
    pub is_trainer_ready: bool,
    pub min_verified: i64,
}

/// A model that can be trained.
#[derive(Debug, Serialize)]
pub struct DocBaseDto {
    pub id: &'static str,
    pub name: &'static str,
    /// Still to download before the first training.
    pub missing_bytes: u64,
    pub vram_mb: u64,
}

#[derive(Debug, Serialize)]
pub struct DocItemDto {
    pub id: String,
    pub file_name: String,
    /// Has values, from a model or typed.
    pub is_read: bool,
    pub read_by: Option<String>,
    pub problems: usize,
    /// Why the last reading failed.
    pub error: Option<String>,
    pub for_testing: bool,
    pub verified_at: Option<String>,
    /// The user has changed what the model read.
    pub is_edited: bool,
}

#[derive(Debug, Serialize)]
pub struct DocItemDetailDto {
    #[serde(flatten)]
    pub summary: DocItemDto,
    pub text: String,
    pub values: Value,
    pub problems_found: Vec<Problem>,
    /// Whether its template can be written as an XRechnung.
    pub can_export: bool,
}

#[derive(Debug, Deserialize)]
pub struct AddDocItemsDto {
    pub paths: Vec<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct DocsAddedDto {
    /// Ids of the new documents.
    pub added: Vec<String>,
    pub skipped: Vec<SkippedDocDto>,
}

#[derive(Debug, Serialize)]
pub struct SkippedDocDto {
    pub file_name: String,
    pub reason: String,
}

#[derive(Debug, Deserialize)]
pub struct DocValuesDto {
    pub values: Value,
    /// The user has compared them with the document.
    pub is_verified: bool,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StartDocJobDto {
    Read {
        model_id: String,
        item_ids: Vec<String>,
    },
    Test {
        model_id: String,
    },
    Train {
        base: String,
    },
}

#[derive(Debug, Serialize)]
pub struct XRechnungDto {
    pub file_name: String,
    pub xml: String,
    /// Where it was saved, on the computer AIWM runs on.
    pub path: String,
}

fn refusal(message: impl Into<String>) -> CoreError {
    CoreError::Config(message.into())
}

/// Everything the page needs besides the documents.
pub async fn doc_overview(app: &App) -> Result<DocOverviewDto> {
    let store = &app.config.store_path;
    Ok(DocOverviewDto {
        templates: app.db.doc_models().templates().await?,
        invoice: template::invoice(),
        bases: train::BASES
            .iter()
            .map(|b| DocBaseDto {
                id: b.id,
                name: b.name,
                missing_bytes: b.missing_bytes(store),
                vram_mb: b.vram_mb,
            })
            .collect(),
        is_trainer_ready: app.training.is_installed(),
        min_verified: train::MIN_VERIFIED,
    })
}

pub async fn create_doc_template(app: &App, body: Template) -> Result<DocTemplate> {
    body.validate()?;
    let id = app.db.doc_models().create_template(&body).await?;
    app.db
        .doc_models()
        .template(&id)
        .await?
        .ok_or_else(|| refusal("the template was deleted right away"))
}

/// `None` = no such template.
pub async fn update_doc_template(
    app: &App,
    id: &str,
    body: Template,
) -> Result<Option<DocTemplate>> {
    body.validate()?;
    let repo = app.db.doc_models();
    let Some(old) = repo.template(id).await? else {
        return Ok(None);
    };
    ensure_idle(app, id).await?;
    let is_recheck = body.asks_more_than(&old.template);
    repo.update_template(id, &body, is_recheck).await?;
    app.db.doc_models().template(id).await
}

/// Its documents and scores go with it; trained models stay in the library.
pub async fn delete_doc_template(app: &App, id: &str) -> Result<bool> {
    app.db.doc_models().delete_template(id).await
}

pub async fn doc_scores(app: &App, template_id: &str) -> Result<Vec<DocScore>> {
    app.db.doc_models().scores(template_id).await
}

/// One job per template at a time, and no other fields while one runs.
async fn ensure_idle(app: &App, template_id: &str) -> Result<()> {
    let jobs = app.db.jobs().active().await?;
    let is_busy = jobs
        .iter()
        .any(|j| j.job_type.starts_with("document_") && j.params["template_id"] == template_id);
    if is_busy {
        return Err(refusal(
            "wait until the job of this template is done, or cancel it",
        ));
    }
    Ok(())
}

async fn template_of(app: &App, id: &str) -> Result<Template> {
    app.db
        .doc_models()
        .template(id)
        .await?
        .map(|t| t.template)
        .ok_or_else(|| refusal("no such template"))
}

pub async fn doc_items(app: &App, template_id: &str) -> Result<Vec<DocItemDto>> {
    let template = template_of(app, template_id).await?;
    let items = app.db.doc_models().items(template_id).await?;
    Ok(items.iter().map(|i| summary(&template, i)).collect())
}

fn summary(template: &Template, item: &DocItem) -> DocItemDto {
    DocItemDto {
        id: item.id.clone(),
        file_name: item.file_name.clone(),
        is_read: item.values.is_some(),
        read_by: item.read_by.clone(),
        problems: item
            .values
            .as_ref()
            .map_or(0, |v| problems(template, v).len()),
        error: item.error.clone(),
        for_testing: item.for_testing,
        verified_at: item.verified_at.clone(),
        is_edited: item.edited_at.is_some(),
    }
}

fn detail(template: &Template, item: DocItem) -> DocItemDetailDto {
    // The template may have changed since the values were stored.
    let values = template.normalize(item.values.as_ref().unwrap_or(&json!({})));
    DocItemDetailDto {
        summary: summary(template, &item),
        text: item.text,
        problems_found: problems(template, &values),
        can_export: xrechnung::is_supported(template),
        values,
    }
}

/// `None` = no such document.
pub async fn doc_item(app: &App, id: &str) -> Result<Option<DocItemDetailDto>> {
    let Some(item) = app.db.doc_models().item(id).await? else {
        return Ok(None);
    };
    let template = template_of(app, &item.template_id).await?;
    Ok(Some(detail(&template, item)))
}

/// Reads the text out of each file; one that cannot be used is reported and
/// does not stop the others.
pub async fn add_doc_items(
    app: &App,
    template_id: &str,
    body: AddDocItemsDto,
) -> Result<DocsAddedDto> {
    template_of(app, template_id).await?;
    if body.paths.len() > MAX_FILES {
        return Err(refusal(format!("add at most {MAX_FILES} files at a time")));
    }
    let mut out = DocsAddedDto::default();
    for path in &body.paths {
        let path = Path::new(path);
        let file_name = display_name(path);
        match add_one(app, template_id, path, &file_name).await {
            Ok(Some(id)) => out.added.push(id),
            Ok(None) => out.skipped.push(SkippedDocDto {
                file_name,
                reason: "already in this template".into(),
            }),
            Err(e) => out.skipped.push(SkippedDocDto {
                file_name,
                reason: match e {
                    CoreError::Config(reason) => reason,
                    other => other.to_string(),
                },
            }),
        }
    }
    Ok(out)
}

/// The file's name, without the id an upload from a browser puts in front.
fn display_name(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match (name.get(..36), name.get(36..37), name.get(37..)) {
        (Some(id), Some("-"), Some(rest)) if uuid::Uuid::try_parse(id).is_ok() => rest.to_string(),
        _ => name,
    }
}

async fn add_one(
    app: &App,
    template_id: &str,
    path: &Path,
    file_name: &str,
) -> Result<Option<String>> {
    let text = pdf::text_of(path).await;
    // What a browser sent was only a copy; nobody else would ever remove it.
    if path.starts_with(app.paths.root().join("uploads"))
        && !path.components().any(|c| c == Component::ParentDir)
    {
        if let Err(e) = tokio::fs::remove_file(path).await {
            tracing::warn!(error = %e, "could not remove an uploaded PDF");
        }
    }
    let text = text?;
    let hash = crate::runtime::download::hex(&Sha256::digest(text.as_bytes()));
    app.db
        .doc_models()
        .add_item(template_id, file_name, &text, &hash)
        .await
}

/// `None` = no such document. Problems do not stop a confirmation: a document
/// may truly lack something.
pub async fn save_doc_values(
    app: &App,
    id: &str,
    body: DocValuesDto,
) -> Result<Option<DocItemDetailDto>> {
    let Some(item) = app.db.doc_models().item(id).await? else {
        return Ok(None);
    };
    if !body.values.is_object() {
        return Err(refusal("the values must be one JSON object"));
    }
    let template = template_of(app, &item.template_id).await?;
    let values = template.normalize(&body.values);
    app.db
        .doc_models()
        .save_values(id, &values, body.is_verified)
        .await?;
    doc_item(app, id).await
}

pub async fn delete_doc_item(app: &App, id: &str) -> Result<bool> {
    app.db.doc_models().delete_item(id).await
}

/// `None` = no such document. Problems come back as text the user can act on.
pub async fn doc_xrechnung(app: &App, id: &str) -> Result<Option<XRechnungDto>> {
    let Some(item) = doc_item(app, id).await? else {
        return Ok(None);
    };
    if !item.can_export {
        return Err(refusal("this template lacks fields an XRechnung needs"));
    }
    if item.summary.verified_at.is_none() {
        return Err(refusal(
            "confirm the document first: nobody has checked what the model read",
        ));
    }
    let xml = xrechnung::to_xml(&item.values).map_err(|problems| {
        let list: Vec<String> = problems
            .iter()
            .map(|p| format!("{}: {}", p.path, p.message))
            .collect();
        refusal(format!("not an XRechnung yet: {}", list.join("; ")))
    })?;
    let stem = Path::new(&item.summary.file_name)
        .file_stem()
        .map_or_else(|| "invoice".into(), |s| s.to_string_lossy().into_owned());
    // Many invoices are called the same; the id keeps them apart.
    let file_name = format!(
        "{stem}-{}.xml",
        id.get(id.len().saturating_sub(6)..).unwrap_or(id)
    );
    let dir = app.paths.exports_dir().join("xrechnung");
    tokio::fs::create_dir_all(&dir).await?;
    let path = dir.join(&file_name);
    tokio::fs::write(&path, &xml).await?;
    Ok(Some(XRechnungDto {
        file_name,
        xml,
        path: path.display().to_string(),
    }))
}

/// Queues reading, testing or training; what cannot work is refused here.
pub async fn start_doc_job(app: &App, template_id: &str, body: StartDocJobDto) -> Result<Job> {
    let template = app
        .db
        .doc_models()
        .template(template_id)
        .await?
        .ok_or_else(|| refusal("no such template"))?;
    ensure_idle(app, template_id).await?;
    let new = match body {
        StartDocJobDto::Read { model_id, item_ids } => {
            if item_ids.is_empty() {
                return Err(refusal("choose at least one document"));
            }
            let mut new = NewJob::new("document_read");
            new.params = json!({ "template_id": template_id, "item_ids": item_ids });
            on_model(app, new, &model_id).await?
        }
        StartDocJobDto::Test { model_id } => {
            if template.verified_for_testing == 0 {
                return Err(refusal(
                    "confirm at least one document marked \u{201c}for testing\u{201d} first",
                ));
            }
            let mut new = NewJob::new("document_test");
            new.params = json!({ "template_id": template_id });
            on_model(app, new, &model_id).await?
        }
        StartDocJobDto::Train { base } => {
            if train::base(&base).is_none() {
                return Err(refusal("no such base model"));
            }
            if !app.training.is_installed() {
                return Err(refusal("set up the trainer first (Training page)"));
            }
            let verified = template.verified_for_training + template.verified_for_testing;
            if verified < train::MIN_VERIFIED {
                return Err(refusal(format!(
                    "training needs {} confirmed documents, there are {verified}",
                    train::MIN_VERIFIED
                )));
            }
            let mut new = NewJob::new("document_train");
            new.params = json!({ "template_id": template_id, "base": base });
            new
        }
    };
    app.jobs.submit(new).await
}

async fn on_model(app: &App, mut new: NewJob, model_id: &str) -> Result<NewJob> {
    let model = app
        .db
        .models()
        .get(model_id)
        .await?
        .filter(|m| m.format == "gguf")
        .ok_or_else(|| refusal("choose a language model from the library"))?;
    new.runtime_id = Some("llamacpp".into());
    new.model_id = Some(model.id);
    Ok(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_uploaded_file_shows_its_own_name() {
        let id = uuid::Uuid::now_v7();
        assert_eq!(
            display_name(Path::new(&format!("up/{id}-R 1.pdf"))),
            "R 1.pdf"
        );
        assert_eq!(display_name(Path::new("up/Rechnung.pdf")), "Rechnung.pdf");
        let umlauts = "Übergrößenträgerfußbodenschleifmaschinenverleih.pdf";
        assert_eq!(display_name(Path::new(umlauts)), umlauts);
    }
}
