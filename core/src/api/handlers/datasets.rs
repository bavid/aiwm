//! Datasets: preparation, frames, concepts, captioners, curation and export.

use crate::api::dto::AssignedDto;
use crate::api::dto::BulkFramesDto;
use crate::api::dto::BulkUpdatedDto;
use crate::api::dto::CleanupDatasetDto;
use crate::api::dto::ConceptBodyDto;
use crate::api::dto::ConceptFramesDto;
use crate::api::dto::ConceptSummaryDto;
use crate::api::dto::DedupDatasetDto;
use crate::api::dto::DeleteFramesDto;
use crate::api::dto::ExportDatasetDto;
use crate::api::dto::UpdateDatasetDto;
use crate::api::dto::UpdateDatasetFrameDto;
use crate::App;
use crate::CoreError;
use crate::Result;
use std::path::PathBuf;

/// The on-disk file behind one curated frame (`GET /jobs/{id}/dataset-
/// frames/{frame_id}/image` serves it). Unlike `job_output_path`, this does
/// *not* confine the result to `outputs_dir`: a frame's path was written
/// entirely by our own ingest/extraction code (`capability::dataset`), never
/// taken from the HTTP request itself, and legitimately points anywhere on
/// disk the user's dataset root lives — a plain image file the user already
/// had is referenced in place, not copied into `outputs_dir` first.
pub async fn dataset_frame_image_path(app: &App, frame_id: &str) -> Result<Option<PathBuf>> {
    let Some(frame) = app.db.dataset_frames().get(frame_id).await? else {
        return Ok(None);
    };
    let path = PathBuf::from(&frame.frame_path);
    Ok(if path.is_file() { Some(path) } else { None })
}

/// `GET /jobs/{id}/dataset-frames` — every frame a `dataset_prep` job has
/// produced so far, for the curation grid. Safe to poll while the job is
/// still running (rows land incrementally, per-source, as the pipeline
/// works through the tree).
pub async fn list_dataset_frames(app: &App, job_id: &str) -> Result<Vec<crate::db::DatasetFrame>> {
    app.db.dataset_frames().list_for_job(job_id).await
}

/// `PUT /jobs/{id}/dataset-frames/{frame_id}` — a curator's edit: a caption
/// rewrite, an exclude toggle, a "doch behalten" on an auto-rejected frame, a
/// clip in/out trim, or any combination in one call.
pub async fn update_dataset_frame(
    app: &App,
    frame_id: &str,
    body: UpdateDatasetFrameDto,
) -> Result<crate::db::DatasetFrame> {
    if let Some(excluded) = body.excluded {
        app.db
            .dataset_frames()
            .set_excluded(frame_id, excluded)
            .await?;
    }
    if let Some(caption) = &body.caption {
        // An empty engine name records this as a hand-written edit, distinct
        // from `"florence2"`/`"qwen2.5-vl"` — see `DatasetFrameRepo::set_caption`.
        app.db
            .dataset_frames()
            .set_caption(frame_id, caption, "")
            .await?;
    }
    if body.restore == Some(true) {
        // An empty reason *is* "kept" — see `DatasetFrame::rejection_reason`.
        app.db
            .dataset_frames()
            .set_rejection_reason(frame_id, "")
            .await?;
    }
    if body.clip_start_secs.is_some() || body.clip_end_secs.is_some() {
        // `set_clip_range` writes both columns, so a one-sided edit has to
        // read the stored row and carry the untouched bound through.
        let current = app
            .db
            .dataset_frames()
            .get(frame_id)
            .await?
            .ok_or_else(|| CoreError::Config(format!("no such dataset frame {frame_id}")))?;
        let start = body.clip_start_secs.unwrap_or(current.clip_start_secs);
        let end = body.clip_end_secs.unwrap_or(current.clip_end_secs);
        app.db
            .dataset_frames()
            .set_clip_range(frame_id, start, end)
            .await?;
    }
    app.db
        .dataset_frames()
        .get(frame_id)
        .await?
        .ok_or_else(|| CoreError::Config(format!("no such dataset frame {frame_id}")))
}

/// `POST /jobs/{id}/dataset-export` — write the curator's final, non-excluded
/// selection to `dest_dir` as `NNNN.png` + `NNNN.txt` pairs.
///
/// Always prose-first: this shim keeps the pre-dataset-object clients working
/// and `export_dataset_for_job` takes no caption order, so a `caption_order`
/// in the body is accepted and ignored here. The dataset-keyed
/// [`export_dataset_by_id`] is the route that honours it.
pub async fn export_dataset(
    app: &App,
    job_id: &str,
    dest_dir: &str,
) -> Result<crate::capability::dataset::ExportSummary> {
    crate::capability::dataset::export_dataset_for_job(
        &app.db,
        job_id,
        std::path::Path::new(dest_dir),
    )
    .await
}

/// `GET /captioners` — the registry with install state. A captioner that
/// loads from a pinned snapshot folder only counts as installed when that
/// folder passes the load-time integrity check; otherwise `unusable` says
/// why (the Models tab then offers a re-download).
pub async fn list_captioners(
    app: &App,
) -> Result<Vec<crate::capability::dataset::CaptionerStatus>> {
    crate::capability::dataset::captioner_statuses_verified(&app.db, &app.config.store_path).await
}

/// `GET /captioners/escalation` — the Qwen2.5-VL escalation model's files and
/// integrity state, for its card on the Models tab.
pub async fn escalation_status(app: &App) -> Result<crate::capability::dataset::EscalationStatus> {
    crate::capability::dataset::escalation_status(&app.db, &app.config.store_path).await
}

/// `GET /datasets` — every dataset, newest prep run included; a dataset
/// outlives the `dataset_prep` job that produced it.
pub async fn list_datasets(app: &App) -> Result<Vec<crate::db::Dataset>> {
    app.db.datasets().list().await
}

/// `GET /datasets/{id}` — `None` when there is no such dataset (the route
/// answers 404).
pub async fn get_dataset(app: &App, id: &str) -> Result<Option<crate::db::Dataset>> {
    app.db.datasets().get(id).await
}

/// `PUT /datasets/{id}` — today only the trigger word; returns the stored row
/// so the caller never has to guess how it was normalised.
pub async fn update_dataset(
    app: &App,
    id: &str,
    body: UpdateDatasetDto,
) -> Result<crate::db::Dataset> {
    if let Some(trigger_word) = &body.trigger_word {
        app.db.datasets().set_trigger_word(id, trigger_word).await?;
    }
    app.db
        .datasets()
        .get(id)
        .await?
        .ok_or_else(|| CoreError::Config(format!("no such dataset {id}")))
}

/// The folders dataset housekeeping judges files against.
fn dataset_roots(app: &App) -> crate::capability::dataset::DataRoots {
    crate::capability::dataset::DataRoots {
        outputs: app.paths.outputs_dir(),
        datasets: app.paths.datasets_dir(),
        models: app.config.store_path.clone(),
        training: app.paths.training_dir(),
    }
}

/// `DELETE /datasets/{id}` — drops the dataset, its frames and its concepts
/// (SQLite cascade) *and* its files: the app-owned work folder and an export
/// that lies inside the outputs folder. Source files and a user-chosen
/// export folder stay. Refused while a training run of the dataset is not
/// finished. `None` for an unknown dataset (the route answers 404).
pub async fn delete_dataset(
    app: &App,
    id: &str,
) -> Result<Option<crate::capability::dataset::DatasetDeleteSummary>> {
    crate::capability::dataset::housekeeping::delete_dataset_with_files(
        &app.db,
        &dataset_roots(app),
        id,
    )
    .await
}

/// `GET /datasets/{id}/usage` — the dataset's disk use, measured by walking
/// its folders; what the delete and cleanup confirmations show.
pub async fn dataset_usage(
    app: &App,
    id: &str,
) -> Result<Option<crate::capability::dataset::DatasetUsage>> {
    crate::capability::dataset::housekeeping::usage(&app.db, &dataset_roots(app), id).await
}

/// `POST /datasets/{id}/frames/bulk` — move a whole selection to Keep or
/// Discard in one request; keeping also clears a filter rejection.
pub async fn bulk_update_dataset_frames(
    app: &App,
    id: &str,
    body: BulkFramesDto,
) -> Result<Option<BulkUpdatedDto>> {
    crate::capability::dataset::housekeeping::check_frame_ids(&body.frame_ids)?;
    if app.db.datasets().get(id).await?.is_none() {
        return Ok(None);
    }
    let updated = app
        .db
        .dataset_frames()
        .set_excluded_many(id, &body.frame_ids, body.excluded)
        .await?;
    Ok(Some(BulkUpdatedDto {
        requested: body.frame_ids.len(),
        updated,
    }))
}

/// `POST /datasets/{id}/frames/delete` — delete frames with their files.
pub async fn delete_dataset_frames(
    app: &App,
    id: &str,
    body: DeleteFramesDto,
) -> Result<Option<crate::capability::dataset::FramesDeleteSummary>> {
    crate::capability::dataset::housekeeping::delete_frames(
        &app.db,
        &dataset_roots(app),
        id,
        &body.frame_ids,
    )
    .await
}

/// `POST /datasets/{id}/cleanup` — preview (`dry_run`) or delete every
/// discarded frame with its file.
pub async fn cleanup_dataset(
    app: &App,
    id: &str,
    body: CleanupDatasetDto,
) -> Result<Option<crate::capability::dataset::CleanupSummary>> {
    crate::capability::dataset::housekeeping::cleanup(
        &app.db,
        &dataset_roots(app),
        id,
        body.dry_run,
    )
    .await
}

/// `POST /datasets/{id}/dedup` — mark near-duplicates across the whole
/// dataset `duplicate_global`, keeping the sharpest of each group.
pub async fn dedup_dataset(
    app: &App,
    id: &str,
    body: DedupDatasetDto,
) -> Result<Option<crate::capability::dataset::DedupSummary>> {
    crate::capability::dataset::housekeeping::dedup(&app.db, id, body.threshold).await
}

/// `GET /datasets/{id}/frames` — the dataset-keyed curation set. Unlike the
/// job-keyed list this still works once the prep job has been deleted.
pub async fn list_dataset_frames_for_dataset(
    app: &App,
    dataset_id: &str,
) -> Result<Vec<crate::db::DatasetFrame>> {
    app.db.dataset_frames().list_for_dataset(dataset_id).await
}

/// `GET /datasets/{id}/concepts` — each concept with the number of frames
/// carrying it and a token warning when the token is an ordinary word.
pub async fn list_concepts(app: &App, dataset_id: &str) -> Result<Vec<ConceptSummaryDto>> {
    let concepts = app.db.concepts().list_for_dataset(dataset_id).await?;
    let counts = app.db.concepts().counts_for_dataset(dataset_id).await?;
    Ok(concepts
        .into_iter()
        .map(|c| ConceptSummaryDto {
            frame_count: counts.get(&c.id).copied().unwrap_or(0),
            token_warning: crate::capability::dataset::token_warning(&c.token),
            concept: c,
        })
        .collect())
}

/// The empty-field and duplicate-token checks both `create_concept` and
/// `update_concept` run. `exclude_id` is the row being edited, which must not
/// clash with itself.
async fn check_concept_body(
    app: &App,
    dataset_id: &str,
    body: &ConceptBodyDto,
    exclude_id: Option<&str>,
) -> Result<()> {
    if body.name.trim().is_empty() || body.token.trim().is_empty() {
        return Err(CoreError::Config(
            "concept name and token must not be empty".into(),
        ));
    }
    // A duplicate token is a user mistake, not a server fault: the UNIQUE
    // (dataset_id, token) violation would otherwise surface as a DB error
    // -> HTTP 500. Pre-check and answer 400. Compared trimmed, because that
    // is how `ConceptRepo` stores it.
    let token = body.token.trim();
    if app
        .db
        .concepts()
        .list_for_dataset(dataset_id)
        .await?
        .iter()
        .any(|c| c.token == token && Some(c.id.as_str()) != exclude_id)
    {
        return Err(CoreError::Config(format!(
            "token {token:?} is already used by another concept in this dataset"
        )));
    }
    Ok(())
}

/// `POST /datasets/{id}/concepts` — add one concept the dataset teaches.
pub async fn create_concept(
    app: &App,
    dataset_id: &str,
    body: ConceptBodyDto,
) -> Result<crate::db::DatasetConcept> {
    check_concept_body(app, dataset_id, &body, None).await?;
    app.db
        .concepts()
        .create(crate::db::NewConcept {
            dataset_id: dataset_id.to_string(),
            name: body.name,
            token: body.token,
            description: body.description,
        })
        .await
}

/// `PUT /concepts/{id}` — rewrite name, token and description in one go.
pub async fn update_concept(app: &App, id: &str, body: ConceptBodyDto) -> Result<()> {
    let current = app
        .db
        .concepts()
        .get(id)
        .await?
        .ok_or_else(|| CoreError::Config(format!("no such concept {id}")))?;
    check_concept_body(app, &current.dataset_id, &body, Some(id)).await?;
    app.db
        .concepts()
        .update(id, &body.name, &body.token, &body.description)
        .await
}

/// `DELETE /concepts/{id}` — the assignments go with it (cascade).
pub async fn delete_concept(app: &App, id: &str) -> Result<()> {
    app.db.concepts().delete(id).await
}

/// `POST /concepts/{id}/frames` — attach frames. Already-assigned ids and ids
/// from another dataset are skipped, so `attached` can be lower than
/// `requested`; the UI reports the difference rather than claiming success
/// for frames that never moved.
pub async fn assign_concept(
    app: &App,
    concept_id: &str,
    body: ConceptFramesDto,
) -> Result<AssignedDto> {
    let attached = app
        .db
        .concepts()
        .assign(concept_id, &body.frame_ids)
        .await?;
    Ok(AssignedDto {
        requested: body.frame_ids.len(),
        attached,
    })
}

/// `DELETE /concepts/{id}/frames` — detach frames; unknown pairs are no-ops.
pub async fn unassign_concept(app: &App, concept_id: &str, body: ConceptFramesDto) -> Result<()> {
    app.db
        .concepts()
        .unassign(concept_id, &body.frame_ids)
        .await
}

/// `GET /datasets/{id}/frame-concepts` — frame id -> concept ids, for the
/// curation grid's per-frame concept chips. Frames without a concept are
/// simply absent.
pub async fn frame_concept_map(
    app: &App,
    dataset_id: &str,
) -> Result<std::collections::HashMap<String, Vec<String>>> {
    app.db.concepts().map_for_dataset(dataset_id).await
}

/// `POST /datasets/{id}/export` — the full export: composed captions, the
/// caller's caption order, and in clips mode the trimmed source clips.
pub async fn export_dataset_by_id(
    app: &App,
    dataset_id: &str,
    body: ExportDatasetDto,
) -> Result<crate::capability::dataset::ExportSummary> {
    crate::capability::dataset::export_dataset(
        &app.db,
        &crate::capability::dataset::ExportRequest {
            dataset_id: dataset_id.to_string(),
            dest_dir: PathBuf::from(body.dest_dir),
            caption_order: body.caption_order,
        },
    )
    .await
}
