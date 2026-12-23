//! Submitting, watching, cancelling and deleting jobs, and their outputs.

use crate::api::dto::JobDetailDto;
use crate::api::dto::SubmitJobDto;
use crate::db::EventLevel;
use crate::db::Job;
use crate::db::JobFilter;
use crate::db::NewJob;
use crate::orchestrator::JobOutcome;
use crate::App;
use crate::CoreError;
use crate::Result;
use std::path::PathBuf;

pub async fn list_jobs(app: &App, filter: JobFilter) -> Result<Vec<Job>> {
    app.db.jobs().list(&filter).await
}

pub async fn job_detail(app: &App, id: &str) -> Result<Option<JobDetailDto>> {
    match app.db.jobs().get(id).await? {
        Some(job) => {
            let events = app.db.jobs().events(id).await?;
            Ok(Some(JobDetailDto { job, events }))
        }
        None => Ok(None),
    }
}

pub async fn submit_job(app: &App, body: SubmitJobDto) -> Result<Job> {
    let new = new_job_from(body);
    // A dataset prep request is fully checkable up front (e.g. a relative
    // root folder): refuse it now with a 400 instead of queueing a job that
    // can only fail.
    if new.job_type == "dataset_prep" {
        let datasets = app.db.datasets().list().await?;
        let runs = app.db.training_runs().list().await?;
        crate::capability::dataset::DatasetPrepRequest::from_params(&new.params)
            .and_then(|req| {
                req.check_outside_store(&app.config.store_path)?;
                req.check_against_datasets(&datasets, &app.paths.datasets_dir())?;
                req.check_against_runs(&runs, &app.paths.training_dir())?;
                Ok(req)
            })
            .map_err(|e| match e {
                CoreError::Config(msg) => CoreError::Config(msg),
                other => CoreError::Config(other.to_string()),
            })?;
    }
    app.jobs.submit(new).await
}

pub(super) fn new_job_from(body: SubmitJobDto) -> NewJob {
    let mut new = NewJob::new(body.job_type);
    new.capability = body.capability;
    new.runtime_id = body.runtime_id;
    new.model_id = body.model_id;
    new.session_id = body.session_id;
    new.params = if body.params.is_null() {
        serde_json::json!({})
    } else {
        body.params
    };
    if body.vram_needed_mb > 0 {
        new.params["vram_needed_mb"] = body.vram_needed_mb.into();
    }
    if body.agent_session {
        new.params["agent_session"] = true.into();
    }
    new
}

/// Ask a job to stop. `Ok(Some(true))` = a cancel was applied or signalled,
/// `Ok(Some(false))` = the job is already finished or in a step with no cancel
/// hook, `Ok(None)` = no such job.
pub async fn cancel_job(app: &App, id: &str) -> Result<Option<bool>> {
    match app.db.jobs().get(id).await? {
        Some(_) => Ok(Some(app.jobs.cancel(id).await?)),
        None => Ok(None),
    }
}

/// Run the next queued job now (used by tests and the daemon loop).
pub async fn run_next_job(app: &App) -> Result<Option<JobOutcome>> {
    app.jobs.run_next().await
}

/// Permanently remove a finished job — its history entry, events, and any
/// output file on disk (best-effort; a missing/already-gone file is fine). A
/// still-running job must be cancelled first, since deleting out from under
/// the engine could leave the scheduler pointed at a job that no longer
/// exists.
pub async fn delete_job(app: &App, id: &str) -> Result<()> {
    let Some(job) = app.db.jobs().get(id).await? else {
        return Err(CoreError::Config(format!("no such job {id}")));
    };
    if !job.state.is_terminal() {
        return Err(CoreError::Config(
            "this job is still running — cancel it first".into(),
        ));
    }
    if let Some(path) = &job.output_path {
        let _ = std::fs::remove_file(path);
    }
    app.db.jobs().delete(id).await
}

/// The on-disk file a finished image job produced (`GET /jobs/{id}/output`
/// serves it). `None` when the job has no output, or its recorded path is
/// missing or — defensively — escaped the outputs directory.
pub async fn job_output_path(app: &App, id: &str) -> Result<Option<PathBuf>> {
    let Some(job) = app.db.jobs().get(id).await? else {
        return Ok(None);
    };
    let Some(raw) = job.output_path else {
        return Ok(None);
    };

    let path = PathBuf::from(&raw);
    let (Ok(canonical), Ok(root)) = (path.canonicalize(), app.paths.outputs_dir().canonicalize())
    else {
        return Ok(None); // file gone, or the outputs dir was never created
    };
    if canonical.starts_with(&root) && canonical.is_file() {
        Ok(Some(canonical))
    } else {
        Ok(None)
    }
}

/// `POST /jobs/{id}/clean-audio` — run the sidecar's DSP cleanup pass
/// (DC-offset removal, a gentle high-pass filter, spectral-gate noise
/// reduction) on an already-rendered narration clip, overwriting it in
/// place. Only makes sense for finished `tts` jobs with real output.
pub async fn clean_audio(app: &App, id: &str) -> Result<f64> {
    let job = app
        .db
        .jobs()
        .get(id)
        .await?
        .ok_or_else(|| CoreError::Config(format!("no such job {id}")))?;
    if job.job_type != "tts" {
        return Err(CoreError::Config(
            "only narration clips can be cleaned".into(),
        ));
    }
    let path = job_output_path(app, id)
        .await?
        .ok_or_else(|| CoreError::Config("no output for this job".into()))?;

    let duration_secs = crate::capability::audio_clean::clean_in_place(&app.tts, &path).await?;
    app.db
        .jobs()
        .append_event(id, EventLevel::Info, "cleaned")
        .await?;
    Ok(duration_secs)
}
