//! The model library, the curated catalog and imports.

use crate::api::dto::ColibriModelDto;
use crate::api::dto::FeaturedModelDto;
use crate::api::dto::KnownModelDto;
use crate::api::dto::ModelStackDto;
use crate::api::dto::RegisterColibriModelDto;
use crate::db::Model;
use crate::model::ImportOutcome;
use crate::model::ImportRequest;
use crate::App;
use crate::CoreError;
use crate::Result;
use std::collections::BTreeMap;

pub async fn list_models(app: &App) -> Result<Vec<Model>> {
    app.db.models().list().await
}

/// `model_id -> [tags]` for every tagged model.
pub async fn model_tags(app: &App) -> Result<BTreeMap<String, Vec<String>>> {
    app.db.models().all_tags().await
}

/// Replace one model's tags; returns the cleaned set.
pub async fn set_model_tags(app: &App, id: &str, tags: &[String]) -> Result<Vec<String>> {
    if app.db.models().get(id).await?.is_none() {
        return Err(CoreError::Config(format!(
            "model {id} is not in the library"
        )));
    }
    app.db.models().set_tags(id, tags).await
}

/// Rename a model's display name. The file on disk is never touched.
pub async fn rename_model(app: &App, id: &str, name: &str) -> Result<Model> {
    app.db.models().rename(id, name).await
}

/// Replace one model's roles (e.g. add `coding` after the fact); returns the
/// cleaned set.
pub async fn set_model_roles(app: &App, id: &str, roles: &[String]) -> Result<Vec<String>> {
    if app.db.models().get(id).await?.is_none() {
        return Err(CoreError::Config(format!(
            "model {id} is not in the library"
        )));
    }
    app.db.models().set_roles(id, roles).await
}

/// Delete one model — its file, its runtime links, and its DB rows. Refused
/// while the model is loaded. **Permanent** (the caller confirms).
pub async fn delete_model(app: &App, id: &str) -> Result<crate::model::DeleteOutcome> {
    let model = app
        .db
        .models()
        .get(id)
        .await?
        .ok_or_else(|| CoreError::Config(format!("model {id} is not in the library")))?;
    if app.runtimes.runtime_with_model(id).is_some() {
        return Err(CoreError::Config(format!(
            "\u{201c}{}\u{201d} is loaded right now — unload it first (close the Chat tab or stop the agent using it)",
            model.name
        )));
    }
    crate::model::delete_model(&app.db, &model).await
}

/// The curated "known models" list the Models tab shows for assisted import
/// (`GET /models/known`), each enriched with a fit verdict against the
/// current VRAM budget (from its known on-disk size — no network call).
pub fn known_models(app: &App) -> Vec<KnownModelDto> {
    let (budget_mb, free_ram_mb) = fit_inputs(app);
    crate::model::KNOWN_MODELS
        .iter()
        .map(|m| enrich_known(m, budget_mb, free_ram_mb))
        .collect()
}

/// The curated "stacks" — a base image/video model plus every companion file
/// (VAE, text encoder, …) it needs to actually run — for the Models tab's
/// "download the whole thing" button (`GET /models/stacks`).
pub fn model_stacks(app: &App) -> Vec<ModelStackDto> {
    let (budget_mb, free_ram_mb) = fit_inputs(app);
    crate::model::MODEL_STACKS
        .iter()
        .map(|s| {
            let resolved: Vec<&crate::model::KnownModel> = s
                .member_ids
                .iter()
                .filter_map(|id| crate::model::KNOWN_MODELS.iter().find(|m| &m.id == id))
                .collect();
            ModelStackDto {
                id: s.id.to_string(),
                label: s.label.to_string(),
                media: s.media.to_string(),
                note: s.note.to_string(),
                is_default: s.is_default,
                fit: stack_fit(&resolved, budget_mb, free_ram_mb),
                members: resolved
                    .iter()
                    .map(|m| enrich_known(m, budget_mb, free_ram_mb))
                    .collect(),
            }
        })
        .collect()
}

/// A stack's fit badge. Dataset captioners (`media == "training"`) are judged
/// by what they reserve at run time -- the WD tagger runs on the CPU
/// (always green), Florence-2 by its registry VRAM figure, Qwen2.5-VL by its
/// 4-bit estimate -- because their download size says nothing about VRAM
/// (Qwen's ~16 GB of bf16 shards load 4-bit into ~6 GB). Every other stack
/// keeps [`combined_fit`].
pub(super) fn stack_fit(
    members: &[&crate::model::KnownModel],
    budget_mb: u64,
    free_ram_mb: u64,
) -> crate::compat::FitVerdict {
    match captioner_vram_need_mb(members) {
        Some(0) => crate::compat::FitVerdict::Green,
        Some(need_mb) => crate::compat::verdict_from_total_mb(need_mb, budget_mb, free_ram_mb),
        None => combined_fit(members, budget_mb, free_ram_mb),
    }
}

/// The run-time VRAM a captioner stack reserves, from its base member's
/// kind: the captioner registry's `vram_mb` for a captioner (WD tagger 0,
/// Florence-2 its fallback), the 4-bit estimate for the Qwen2.5-VL
/// escalation model. `None` for anything that is not a captioner stack.
fn captioner_vram_need_mb(members: &[&crate::model::KnownModel]) -> Option<u64> {
    use crate::capability::dataset::{CAPTIONERS, QWEN_VL_VRAM_FALLBACK_MB};
    let base = members.first().filter(|m| m.media == "training")?;
    let kind = crate::model::ModelKind::from_hint(base.kind)?;
    if kind == crate::model::ModelKind::QwenVlEngine {
        return Some(QWEN_VL_VRAM_FALLBACK_MB);
    }
    let role = kind.default_role()?;
    CAPTIONERS
        .iter()
        .find(|c| c.role == role)
        .map(|c| c.vram_mb)
}

/// Fit for every member's size **summed** — a real render needs the base
/// model and every companion resident in VRAM at once, so judging a stack's
/// fit off any single member (even the largest) understates what it actually
/// takes. Found live: Flux's four members each showed green/yellow
/// individually while the combined ~19 GB plainly doesn't fit a 16 GB card.
pub(super) fn combined_fit(
    members: &[&crate::model::KnownModel],
    budget_mb: u64,
    free_ram_mb: u64,
) -> crate::compat::FitVerdict {
    let total_mb: u64 = members
        .iter()
        .map(|m| m.size_bytes / crate::model::MIB)
        .sum();
    crate::compat::verdict_from_total_mb(total_mb, budget_mb, free_ram_mb)
}

fn enrich_known(m: &crate::model::KnownModel, budget_mb: u64, free_ram_mb: u64) -> KnownModelDto {
    let dims = crate::compat::ModelDims {
        size_bytes: m.size_bytes,
        ..Default::default()
    };
    let ctx = crate::compat::effective_ctx(None);
    KnownModelDto {
        id: m.id.to_string(),
        name: m.name.to_string(),
        kind: m.kind.to_string(),
        family: m.family.map(str::to_string),
        publisher: m.publisher.to_string(),
        repo: m.repo.to_string(),
        file: m.file.to_string(),
        url: m.url.to_string(),
        sha256: m.sha256.to_string(),
        size_bytes: m.size_bytes,
        license: m.license.to_string(),
        note: m.note.to_string(),
        is_default: m.is_default,
        media: m.media.to_string(),
        fit: crate::compat::verdict(&dims, ctx, budget_mb, free_ram_mb),
    }
}

/// The curated chat/coding recommendations (`GET /models/featured`), each
/// enriched with a fit verdict from `typical_vram_mb` — see
/// [`FeaturedModelDto`].
pub fn featured_models(app: &App) -> Vec<FeaturedModelDto> {
    let (budget_mb, free_ram_mb) = fit_inputs(app);
    crate::model::FEATURED_MODELS
        .iter()
        .map(|m| FeaturedModelDto {
            id: m.id.to_string(),
            role: m.role.to_string(),
            label: m.label.to_string(),
            repo: m.repo.to_string(),
            quant_hint: m.quant_hint.to_string(),
            typical_vram_mb: m.typical_vram_mb,
            license: m.license.to_string(),
            note: m.note.to_string(),
            import_roles: m.import_roles.iter().map(|s| (*s).to_string()).collect(),
            is_default: m.is_default,
            fit: crate::compat::verdict_from_total_mb(
                u64::from(m.typical_vram_mb),
                budget_mb,
                free_ram_mb,
            ),
        })
        .collect()
}

/// `(vram_budget_mb, free_ram_mb)` for a local (no-network) fit judgement —
/// shared by [`known_models`] and [`featured_models`].
pub(super) fn fit_inputs(app: &App) -> (u64, u64) {
    let budget_mb = app.scheduler.budget_mb();
    let host = app.telemetry.latest().host;
    (
        budget_mb,
        host.ram_total_mb.saturating_sub(host.ram_used_mb),
    )
}

pub async fn import_model(app: &App, req: ImportRequest) -> Result<ImportOutcome> {
    crate::model::import_model(&app.db, &app.config.store_path, req).await
}

/// The curated Colibri model(s) (`GET /models/colibri`) — no network call and
/// no fit verdict computed server-side: the constraint is system RAM, and the
/// UI already has `SystemTelemetry.host` to compare against directly.
pub fn colibri_models(_app: &App) -> Vec<ColibriModelDto> {
    crate::model::COLIBRI_MODELS
        .iter()
        .map(|m| ColibriModelDto {
            id: m.id.to_string(),
            label: m.label.to_string(),
            repo: m.repo.to_string(),
            ram_estimate_mb: m.ram_estimate_mb,
            disk_estimate_bytes: m.disk_estimate_bytes,
            license: m.license.to_string(),
            note: m.note.to_string(),
        })
        .collect()
}

/// Register a Colibri model directory the user already downloaded themselves
/// (`hf download <repo> --local-dir <dir>`) as a Model Library entry.
pub async fn register_colibri_model(app: &App, req: RegisterColibriModelDto) -> Result<Model> {
    let catalog = crate::model::COLIBRI_MODELS
        .iter()
        .find(|m| m.id == req.catalog_id)
        .ok_or_else(|| CoreError::Config(format!("unknown colibri model {:?}", req.catalog_id)))?;
    crate::model::register_directory_model(
        &app.db,
        std::path::Path::new(&req.dir),
        catalog.label,
        "colibri",
        vec!["chat".into()],
        Some(i64::from(catalog.ram_estimate_mb)),
    )
    .await
}
