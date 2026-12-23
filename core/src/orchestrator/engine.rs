//! The job engine: pull a runnable job, resolve its target model (explicit or
//! `Auto`), ask the scheduler where that model goes, act on the decision, and
//! drive the job through the state machine — recording every transition and
//! event.
//!
//! `job_type == "chat"` streams from llama.cpp ([`crate::capability::chat`]);
//! `job_type == "image"` / `"video"` run a fixed workflow on ComfyUI
//! ([`crate::capability::image`] / [`crate::capability::video`]);
//! `job_type == "upscale"` runs NVIDIA's RTX Video Super Resolution node on an
//! already-finished image/video job's output, also on ComfyUI
//! ([`crate::capability::upscale`]); `job_type == "bench"` runs a local
//! micro-benchmark ([`crate::bench`]); every other type is still a no-op
//! placeholder.

mod bodies;
mod target;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::sync::watch;

use self::bodies::BodyOutcome;
use self::target::Target;
use super::JobState;
use crate::bench;
use crate::compat::VramEstimate;
use crate::db::{EventLevel, Job, JobPatch, Model, NewJob};
use crate::registry::Registry;
use crate::runtime::training::DOCUMENT_TRAINING_ID;
use crate::runtime::{
    ColibriAdapter, ComfyUiAdapter, LlamaCppAdapter, RuntimeRegistry, TtsAdapter, VisionAdapter,
};
use crate::scheduler::{Decision, PlanRequest, Scheduler};
use crate::telemetry::{GpuStatus, SystemTelemetry};
use crate::{CoreError, Database, Result};

const CANCEL_REASON: &str = "cancelled by user";
/// Runtime ids the engine wires capability bodies to.
const LLAMACPP: &str = "llamacpp";
const COMFYUI: &str = "comfyui";
const COLIBRI: &str = "colibri";
const TTS: &str = "tts";
const VISION: &str = "vision";
const TRAINING: &str = "training";
/// Synthetic `model_id` for a `dataset_prep` job's [`Target`] — same
/// reasoning as `target::UPSCALE_MODEL_ID`: the captioning stage may use one or two
/// underlying checkpoints (Florence-2, optionally Qwen2.5-VL) depending on
/// the request, so there is no single library `Model` row to point at; the
/// scheduler still needs one id to key its VRAM ledger on for the job.
const DATASET_VISION_MODEL_ID: &str = "dataset-vision-pipeline";

/// How a job came to rest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum JobOutcome {
    Completed { job_id: String },
    Blocked { job_id: String, reason: String },
    Cancelled { job_id: String },
    Failed { job_id: String, error: String },
}

/// What a `document_train` job needs besides the database.
#[derive(Debug, Clone)]
pub struct DocumentTraining {
    /// The trainer's Python.
    pub python: PathBuf,
    pub store: PathBuf,
    /// Each job gets a folder of its own in here while it runs.
    pub work_dir: PathBuf,
    pub offline: Arc<AtomicBool>,
}

#[derive(Debug)]
pub struct JobEngine {
    db: Database,
    registry: RuntimeRegistry,
    scheduler: Arc<dyn Scheduler>,
    llama: Arc<LlamaCppAdapter>,
    comfyui: Arc<ComfyUiAdapter>,
    /// Set only when Colibri is wired up (`with_colibri`) — unlike llama.cpp
    /// and ComfyUI, it's not a required part of every app (CPU-only,
    /// optional, RAM-hungry). A `job_type=colibri` job without one is a clear
    /// config error, not a panic.
    colibri: Option<Arc<ColibriAdapter>>,
    /// Set only when the narrator is wired up (`with_tts`) — same shape as
    /// `colibri`: optional, a clear config error rather than a panic if a
    /// `job_type=tts` job is submitted without one.
    tts: Option<Arc<TtsAdapter>>,
    /// Set only when the dataset-prep captioning pipeline is wired up
    /// (`with_vision`) — same shape as `colibri`/`tts`: optional, a clear
    /// config error rather than a panic if a `job_type=dataset_prep` job is
    /// submitted without one.
    vision: Option<Arc<VisionAdapter>>,
    /// The model store (`config.store_path`), set with `vision`: the dataset
    /// captioners' pinned snapshot folders are resolved and integrity-checked
    /// under it (`model::integrity`), never taken from a model row's parent.
    vision_store: PathBuf,
    /// Set with [`Self::with_document_training`].
    document_training: Option<DocumentTraining>,
    /// Where image jobs write their output (`<job_id>.png`).
    outputs_dir: PathBuf,
    /// Where a `dataset_prep` job writes its work folder
    /// (`<datasets_dir>/<prep_job_id>/{raw|previews}/…`). Overridable via
    /// `config.toml`'s `[paths]` table (`AppPaths::datasets_dir`);
    /// independent of `outputs_dir` so a dataset override doesn't move
    /// generated media and vice versa.
    datasets_dir: PathBuf,
    /// The default training folder (`AppPaths::training_dir`): a prep's
    /// chosen `data_dir` is checked against every training run's folder,
    /// derived under it for a row without a recorded one. Empty until
    /// [`Self::with_training_dir`] sets it — then only recorded run folders
    /// are checked.
    training_dir: PathBuf,
    /// Free-space probe for the dataset-prep preflight
    /// ([`dataset::location::prepare_work_root`]); a test seam, the real one
    /// is [`crate::cleanup::volume_free`].
    prep_free_space: crate::cleanup::FreeSpaceProbe,
    /// Latest system reading — a `bench` job samples the VRAM / RAM peak from it.
    telemetry: watch::Receiver<SystemTelemetry>,
    /// How `Auto` weighs speed vs heft (`[models]` config, 6.6).
    auto_preference: crate::select::AutoPreference,
    /// The online model index — an `upgrade_check` job queries it (6.7).
    model_index: Option<Arc<Registry>>,
    /// Cancel signals for jobs the engine is actively driving right now.
    cancels: Mutex<HashMap<String, watch::Sender<bool>>>,
}

impl JobEngine {
    pub fn new(
        db: Database,
        registry: RuntimeRegistry,
        scheduler: Arc<dyn Scheduler>,
        llama: Arc<LlamaCppAdapter>,
        comfyui: Arc<ComfyUiAdapter>,
        outputs_dir: PathBuf,
        datasets_dir: PathBuf,
    ) -> Self {
        Self {
            db,
            registry,
            scheduler,
            llama,
            comfyui,
            colibri: None,
            tts: None,
            vision: None,
            vision_store: PathBuf::new(),
            document_training: None,
            outputs_dir,
            datasets_dir,
            training_dir: PathBuf::new(),
            prep_free_space: crate::cleanup::volume_free,
            telemetry: frozen_telemetry(),
            auto_preference: crate::select::AutoPreference::default(),
            model_index: None,
            cancels: Mutex::new(HashMap::new()),
        }
    }

    /// Feed the engine live system readings so a `bench` job can sample the
    /// VRAM / RAM peak. Without this it uses a static "no GPU" reading.
    #[must_use]
    pub fn with_telemetry(mut self, telemetry: watch::Receiver<SystemTelemetry>) -> Self {
        self.telemetry = telemetry;
        self
    }

    /// The default training folder, for the prep `data_dir` check against
    /// training runs (see the field docs).
    #[must_use]
    pub fn with_training_dir(mut self, training_dir: PathBuf) -> Self {
        self.training_dir = training_dir;
        self
    }

    /// Set the `Auto` selection preference (`[models].auto_preference`).
    #[must_use]
    pub fn with_auto_preference(mut self, pref: crate::select::AutoPreference) -> Self {
        self.auto_preference = pref;
        self
    }

    /// Give the engine the model index for `upgrade_check` jobs.
    #[must_use]
    pub fn with_registry(mut self, registry: Arc<Registry>) -> Self {
        self.model_index = Some(registry);
        self
    }

    /// Wire up Colibri so `job_type=colibri` jobs can run. Optional — an app
    /// without it just can't run that job type (a clear config error, not a
    /// panic, if one is ever submitted).
    #[must_use]
    pub fn with_colibri(mut self, colibri: Arc<ColibriAdapter>) -> Self {
        self.colibri = Some(colibri);
        self
    }

    /// Wire up the narrator so `job_type=tts` jobs can run. Optional — an app
    /// without it just can't run that job type (a clear config error, not a
    /// panic, if one is ever submitted).
    #[must_use]
    pub fn with_tts(mut self, tts: Arc<TtsAdapter>) -> Self {
        self.tts = Some(tts);
        self
    }

    /// Wire up the dataset captioning pipeline so `job_type=dataset_prep`
    /// jobs can run. Optional, same reasoning as `with_tts`. `store_root` is
    /// the model store the pinned captioner folders live in.
    #[must_use]
    pub fn with_vision(mut self, vision: Arc<VisionAdapter>, store_root: PathBuf) -> Self {
        self.vision = Some(vision);
        self.vision_store = store_root;
        self
    }

    /// Wire up `job_type=document_train`.
    #[must_use]
    pub fn with_document_training(mut self, training: DocumentTraining) -> Self {
        crate::docmodel::train::clean_up(&training.store, &training.work_dir);
        self.document_training = Some(training);
        self
    }

    /// Replace the free-space probe of the dataset-prep preflight. Test seam
    /// only — the real one reports the machine's actual volumes.
    #[must_use]
    pub fn with_prep_free_space_probe(mut self, probe: crate::cleanup::FreeSpaceProbe) -> Self {
        self.prep_free_space = probe;
        self
    }

    /// Re-point the model index (test helper — [`crate::App::with_registry`]).
    pub fn set_registry(&mut self, registry: Arc<Registry>) {
        self.model_index = Some(registry);
    }

    fn cancels(&self) -> std::sync::MutexGuard<'_, HashMap<String, watch::Sender<bool>>> {
        self.cancels.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ask a job to stop. `Queued` / `Blocked` jobs are cancelled outright; a job
    /// the engine is currently driving is signalled and unwinds itself. Returns
    /// `false` when the job is already finished or in a transient step with no
    /// cancel hook (the caller may retry once it is `running`).
    pub async fn cancel(&self, job_id: &str) -> Result<bool> {
        let job = self
            .db
            .jobs()
            .get(job_id)
            .await?
            .ok_or_else(|| CoreError::Db(format!("no job {job_id}")))?;

        if job.state.is_terminal() {
            return Ok(false);
        }
        if let Some(tx) = self.cancels().get(job_id) {
            let _ = tx.send(true);
            return Ok(true);
        }
        // No live runner: only Queued / Blocked can be cancelled from the outside.
        if matches!(job.state, JobState::Queued | JobState::Blocked) {
            self.db
                .jobs()
                .set_state(
                    job_id,
                    JobState::Cancelled,
                    JobPatch {
                        error_text: Some(CANCEL_REASON.into()),
                        set_finished_at: true,
                        ..Default::default()
                    },
                )
                .await?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Queue a job.
    pub async fn submit(&self, new: NewJob) -> Result<Job> {
        self.db.jobs().insert(new).await
    }

    /// Mark crash-interrupted jobs as failed. Call once at startup.
    pub async fn recover(&self) -> Result<u64> {
        let n = self.db.jobs().recover_interrupted().await?;
        if n > 0 {
            tracing::warn!(count = n, "recovered interrupted jobs as failed");
        }
        Ok(n)
    }

    /// Process the next runnable job to a resting state. `None` when idle.
    pub async fn run_next(&self) -> Result<Option<JobOutcome>> {
        let Some(job) = self.db.jobs().next_runnable().await? else {
            return Ok(None);
        };
        Ok(Some(self.drive(job).await))
    }

    async fn drive(&self, job: Job) -> JobOutcome {
        let is_dataset_prep = job.job_type == "dataset_prep";
        let is_document_train = job.job_type == "document_train";
        let job_id = job.id.clone();
        let outcome = self.drive_to_rest(job).await;
        if is_dataset_prep && !matches!(outcome, JobOutcome::Blocked { .. }) {
            self.release_dataset_captioners(&job_id).await;
        }
        if is_document_train && !matches!(outcome, JobOutcome::Blocked { .. }) {
            self.release_document_training().await;
        }
        outcome
    }

    /// Give a finished `dataset_prep` job's captioner VRAM back — whether it
    /// completed, failed or was cancelled. Unlike a chat or image model,
    /// nothing reuses a warm captioner soon enough to justify holding
    /// Florence-2 / Qwen2.5-VL (~2–10 GB) away from training and generation.
    /// Asked of the `vision` runtime unconditionally (not only when the
    /// ledger says resident), so a job that failed mid-load still clears
    /// whatever the sidecar holds. Only one job is driven at a time
    /// (`api::run_job_loop`), so no other prep can be using the captioners.
    async fn release_dataset_captioners(&self, job_id: &str) {
        let Some(rt) = self.registry.get(VISION) else {
            return;
        };
        // Defensive only: preps are never agent sessions, so nothing pins it.
        self.scheduler.unpin(DATASET_VISION_MODEL_ID);
        if let Err(e) = rt.unload_model(DATASET_VISION_MODEL_ID).await {
            tracing::warn!(%job_id, error = %e, "could not release the dataset captioners");
        }
    }

    /// The training process is gone; so is its claim on the card.
    async fn release_document_training(&self) {
        self.scheduler.unpin(DOCUMENT_TRAINING_ID);
        if let Some(rt) = self.registry.get(TRAINING) {
            let _ = rt.unload_model(DOCUMENT_TRAINING_ID).await;
        }
    }

    async fn drive_to_rest(&self, job: Job) -> JobOutcome {
        let job_id = job.id.clone();

        let (cancel_tx, cancel_rx) = watch::channel(false);
        self.cancels().insert(job_id.clone(), cancel_tx);
        let result = self.try_drive(job, cancel_rx).await;
        self.cancels().remove(&job_id);

        match result {
            Ok(outcome) => outcome,
            Err(err) => {
                // A cancel that raced the first transition surfaces here as an
                // "invalid transition" error; report the real resting state.
                if let Ok(Some(j)) = self.db.jobs().get(&job_id).await {
                    if j.state == JobState::Cancelled {
                        return JobOutcome::Cancelled { job_id };
                    }
                }
                let error = err.to_string();
                let _ = self
                    .db
                    .jobs()
                    .set_state(
                        &job_id,
                        JobState::Failed,
                        JobPatch {
                            error_text: Some(error.clone()),
                            set_finished_at: true,
                            ..Default::default()
                        },
                    )
                    .await;
                JobOutcome::Failed { job_id, error }
            }
        }
    }

    /// A model's display name, falling back to its id when it isn't in the
    /// library (or the lookup fails).
    async fn model_label(&self, model_id: &str) -> String {
        self.db
            .models()
            .get(model_id)
            .await
            .ok()
            .flatten()
            .map_or_else(|| model_id.to_string(), |m| m.name)
    }

    /// The GPU driver's real free VRAM right now (all processes, not just ours),
    /// from the live telemetry sampler; `None` with no NVIDIA GPU (or the frozen
    /// pre-`with_telemetry` reading in tests) — the scheduler then falls back to
    /// its own budget bookkeeping alone.
    fn live_free_vram_mb(&self) -> Option<u64> {
        match self.telemetry.borrow().gpu {
            GpuStatus::Available(ref gpu) => Some(gpu.vram_free_mb),
            GpuStatus::Unavailable { .. } => None,
        }
    }

    async fn try_drive(
        &self,
        mut job: Job,
        mut cancel: watch::Receiver<bool>,
    ) -> Result<JobOutcome> {
        // Params that cannot possibly work are rejected here, before the VRAM
        // plan and a cold model load: a `bench` job naming a suite that does not
        // exist should cost nothing (Task-1 review I-5).
        if job.job_type == "bench" {
            bench::validate_params(&job.params)?;
        }

        let Target {
            runtime_id,
            model_id,
            model_name,
            vram_mb,
            estimate,
        } = self.resolve_target(&job).await?;

        let request = PlanRequest {
            job_id: job.id.clone(),
            runtime_id: runtime_id.clone(),
            model_id: model_id.clone(),
            vram_needed_mb: vram_mb,
            is_agent_session: job.is_agent_session(),
            live_free_vram_mb: self.live_free_vram_mb(),
        };

        // A job already resting in `blocked` is still in the runnable set, so the
        // loop re-enters here on every tick. Re-check the plan silently and only
        // move it (and log) once VRAM has actually freed up — otherwise it would
        // churn `blocked -> scheduled -> blocked` and spam the event log.
        if job.state == JobState::Blocked {
            if let Decision::Blocked { .. } = self.scheduler.plan(&request).await {
                return Ok(JobOutcome::Blocked {
                    reason: job.error_text.clone().unwrap_or_default(),
                    job_id: job.id,
                });
            }
        }

        self.to(&mut job, JobState::Scheduled, JobPatch::default())
            .await?;
        if let Some(o) = self.bail_if_cancelled(&mut job, &mut cancel).await? {
            return Ok(o);
        }

        // How long the engine spent loading the model this run, if it loaded one
        // — the `bench` body reports it as the cold load time.
        let mut load_dur: Option<Duration> = None;
        match self.scheduler.plan(&request).await {
            Decision::Blocked { reason } => {
                let reason = blocked_message(&model_name, estimate.as_ref(), &reason);
                self.db
                    .jobs()
                    .append_event(&job.id, EventLevel::Warn, &reason)
                    .await?;
                self.to(
                    &mut job,
                    JobState::Blocked,
                    JobPatch {
                        error_text: Some(reason.clone()),
                        ..Default::default()
                    },
                )
                .await?;
                return Ok(JobOutcome::Blocked {
                    job_id: job.id,
                    reason,
                });
            }
            Decision::RunNow => {
                self.to(&mut job, JobState::Preparing, JobPatch::default())
                    .await?;
            }
            Decision::LoadThenRun => {
                self.to(&mut job, JobState::Preparing, JobPatch::default())
                    .await?;
                if let Some(o) = self.bail_if_cancelled(&mut job, &mut cancel).await? {
                    return Ok(o);
                }
                let t0 = Instant::now();
                self.load(&runtime_id, &model_id, request.vram_needed_mb)
                    .await?;
                load_dur = Some(t0.elapsed());
            }
            Decision::EvictThenLoad { victim_model } => {
                self.to(&mut job, JobState::Preparing, JobPatch::default())
                    .await?;
                if let Some(o) = self.bail_if_cancelled(&mut job, &mut cancel).await? {
                    return Ok(o);
                }
                let victim = self.model_label(&victim_model).await;
                self.db
                    .jobs()
                    .append_event(
                        &job.id,
                        EventLevel::Info,
                        &format!("made room on the GPU — unloaded \u{201c}{victim}\u{201d}"),
                    )
                    .await?;
                self.evict(&victim_model).await?;
                let t0 = Instant::now();
                self.load(&runtime_id, &model_id, request.vram_needed_mb)
                    .await?;
                load_dur = Some(t0.elapsed());
            }
        }

        if let Some(o) = self.bail_if_cancelled(&mut job, &mut cancel).await? {
            return Ok(o);
        }
        // A training process cannot be evicted, only stopped.
        if request.is_agent_session || job.job_type == "document_train" {
            self.scheduler.pin(&model_id);
        }

        self.to(
            &mut job,
            JobState::Running,
            JobPatch {
                set_started_at: true,
                ..Default::default()
            },
        )
        .await?;

        let body = self
            .run_body(&job, &runtime_id, &model_id, load_dur, cancel)
            .await?;
        let output_path = match body {
            BodyOutcome::Done(output_path) => output_path,
            BodyOutcome::Cancelled(note) => {
                self.db
                    .jobs()
                    .append_event(&job.id, EventLevel::Warn, &note)
                    .await?;
                return self.finish_cancelled(&mut job).await;
            }
        };

        self.to(&mut job, JobState::Post, JobPatch::default())
            .await?;
        self.to(
            &mut job,
            JobState::Completed,
            JobPatch {
                output_path,
                set_finished_at: true,
                ..Default::default()
            },
        )
        .await?;

        Ok(JobOutcome::Completed { job_id: job.id })
    }

    /// Fetch a library model the engine already resolved, erroring if it
    /// vanished between resolution and use.
    async fn require_model(&self, model_id: &str) -> Result<Model> {
        self.db
            .models()
            .get(model_id)
            .await?
            .ok_or_else(|| CoreError::Runtime {
                runtime: COMFYUI.into(),
                message: format!("model {model_id} disappeared from the library"),
            })
    }

    /// If the cancel flag is set, move `job` to `Cancelled` and return the
    /// outcome; otherwise `None` and carry on.
    async fn bail_if_cancelled(
        &self,
        job: &mut Job,
        cancel: &mut watch::Receiver<bool>,
    ) -> Result<Option<JobOutcome>> {
        if !*cancel.borrow_and_update() {
            return Ok(None);
        }
        self.finish_cancelled(job).await.map(Some)
    }

    /// Put `job` to rest as cancelled by the user.
    async fn finish_cancelled(&self, job: &mut Job) -> Result<JobOutcome> {
        self.to(
            job,
            JobState::Cancelled,
            JobPatch {
                error_text: Some(CANCEL_REASON.into()),
                set_finished_at: true,
                ..Default::default()
            },
        )
        .await?;
        Ok(JobOutcome::Cancelled {
            job_id: job.id.clone(),
        })
    }

    async fn load(&self, runtime_id: &str, model_id: &str, vram_mb: u64) -> Result<()> {
        let rt = self
            .registry
            .get(runtime_id)
            .ok_or_else(|| CoreError::Runtime {
                runtime: runtime_id.to_string(),
                message: "runtime not registered".into(),
            })?;
        rt.load_model(model_id, vram_mb).await
    }

    async fn evict(&self, model_id: &str) -> Result<()> {
        if let Some(rt) = self.registry.runtime_with_model(model_id) {
            self.scheduler.unpin(model_id);
            rt.unload_model(model_id).await?;
        }
        Ok(())
    }

    async fn to(&self, job: &mut Job, next: JobState, patch: JobPatch) -> Result<()> {
        self.db.jobs().set_state(&job.id, next, patch).await?;
        job.state = next;
        Ok(())
    }
}

/// A telemetry receiver frozen at a "no GPU" reading — the engine's default
/// until [`JobEngine::with_telemetry`] wires in the live sampler. `borrow`
/// keeps working after the sender drops.
fn frozen_telemetry() -> watch::Receiver<SystemTelemetry> {
    use crate::telemetry::{GpuStatus, HostStatus};
    watch::channel(SystemTelemetry {
        captured_at_ms: 0,
        gpu: GpuStatus::Unavailable {
            reason: "telemetry not wired to the engine".into(),
        },
        host: HostStatus {
            ram_total_mb: 0,
            ram_used_mb: 0,
            cpu_total_pct: 0,
            cpu_per_core_pct: Vec::new(),
        },
    })
    .1
}

/// Turn the scheduler's terse `Blocked` reason into a plain-language sentence
/// that names the model and breaks down where the VRAM goes.
fn blocked_message(
    model_name: &str,
    estimate: Option<&VramEstimate>,
    scheduler_reason: &str,
) -> String {
    match estimate {
        Some(est) => format!(
            "not enough VRAM for {model_name}: needs {} — {scheduler_reason}. \
             Free VRAM by closing the resident model, or import a smaller quant / lower the context.",
            est.describe(),
        ),
        None => format!("not enough VRAM for {model_name}: {scheduler_reason}"),
    }
}

#[cfg(test)]
mod tests;
