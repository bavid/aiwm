//! What each job type actually does once its model is resident. The engine
//! ([`super`]) owns the state machine; a body only does the work, logs it, and
//! reports how it ended.

use std::time::Duration;

use tokio::sync::watch;

use super::{JobEngine, COLIBRI, COMFYUI, LLAMACPP, TTS, VISION};
use crate::bench::{self, BenchOutcome};
use crate::capability;
use crate::capability::chat::{self, ChatOutcome};
use crate::capability::colibri::ColibriOutcome;
use crate::capability::dataset::{self, DatasetPrepOutcome, DatasetPrepRequest};
use crate::capability::image::{self, ImageOutcome};
use crate::capability::upscale::{self, UpscaleOutcome, UpscaleRequest};
use crate::capability::video::{self, VideoOutcome};
use crate::db::{EventLevel, Job, NewJob};
use crate::docmodel::{run, train};
use crate::{recommend, upgrade, CoreError, Result};

/// How a job body ended when it did not fail.
pub(super) enum BodyOutcome {
    /// Finished, with the file it produced, if any.
    Done(Option<String>),
    /// Stopped by the user; the text says at what point, for the job's log.
    Cancelled(String),
}

/// A body only works on the runtime it was written for.
fn require_runtime(actual: &str, expected: &str, message: &str) -> Result<()> {
    if actual == expected {
        return Ok(());
    }
    Err(CoreError::Runtime {
        runtime: actual.into(),
        message: message.into(),
    })
}

fn document_template(job: &Job) -> Result<&str> {
    job.params["template_id"]
        .as_str()
        .ok_or_else(|| CoreError::Config("the job names no template".into()))
}

impl JobEngine {
    /// Run the job's body. A type without one is a no-op placeholder.
    /// `load_dur` is how long loading the model took, if it had to be loaded.
    pub(super) async fn run_body(
        &self,
        job: &Job,
        runtime_id: &str,
        model_id: &str,
        load_dur: Option<Duration>,
        cancel: watch::Receiver<bool>,
    ) -> Result<BodyOutcome> {
        match job.job_type.as_str() {
            "chat" => {
                require_runtime(runtime_id, LLAMACPP, "chat jobs run on llama.cpp")?;
                self.run_chat(job, model_id, cancel).await
            }
            "image" => {
                require_runtime(runtime_id, COMFYUI, "image jobs run on ComfyUI")?;
                self.run_image(job, model_id, cancel).await
            }
            "video" => {
                require_runtime(runtime_id, COMFYUI, "video jobs run on ComfyUI")?;
                self.run_video(job, model_id, cancel).await
            }
            "upscale" => {
                require_runtime(runtime_id, COMFYUI, "upscale jobs run on ComfyUI")?;
                self.run_upscale(job, cancel).await
            }
            "bench" => {
                require_runtime(runtime_id, LLAMACPP, "benchmarks run on llama.cpp")?;
                self.run_bench(job, model_id, load_dur, cancel).await
            }
            "upgrade_check" => {
                require_runtime(
                    runtime_id,
                    LLAMACPP,
                    "the upgrade check reasons with llama.cpp",
                )?;
                self.run_upgrade_check(job, model_id).await
            }
            "recommend" => {
                require_runtime(
                    runtime_id,
                    LLAMACPP,
                    "model recommendations reason with llama.cpp",
                )?;
                self.run_recommend(job, model_id).await
            }
            "colibri" => {
                require_runtime(runtime_id, COLIBRI, "colibri jobs run on colibri")?;
                self.run_colibri(job, model_id, cancel).await
            }
            "tts" => {
                require_runtime(runtime_id, TTS, "tts jobs run on the narrator")?;
                self.run_tts(job).await
            }
            "dataset_prep" => {
                require_runtime(
                    runtime_id,
                    VISION,
                    "dataset_prep jobs run on the vision captioning pipeline",
                )?;
                self.run_dataset_prep(job, cancel).await
            }
            "document_read" | "document_test" => {
                require_runtime(
                    runtime_id,
                    LLAMACPP,
                    "documents are read by a language model on llama.cpp",
                )?;
                self.run_document_model(job, model_id, cancel).await
            }
            "document_train" => self.run_document_train(job, cancel).await,
            _ => Ok(BodyOutcome::Done(None)),
        }
    }

    /// Reads documents, or tests how well the model reads them.
    async fn run_document_model(
        &self,
        job: &Job,
        model_id: &str,
        cancel: watch::Receiver<bool>,
    ) -> Result<BodyOutcome> {
        let _ = self.db.models().mark_used(model_id).await;
        let ended = if job.job_type == "document_test" {
            let template_id = document_template(job)?;
            run::test_model(
                &self.db,
                &self.llama,
                &job.id,
                template_id,
                model_id,
                cancel,
            )
            .await?
        } else {
            let item_ids: Vec<String> = serde_json::from_value(job.params["item_ids"].clone())
                .map_err(|e| CoreError::Config(format!("the job names no documents: {e}")))?;
            let name = self.require_model(model_id).await?.name;
            run::read_items(&self.db, &self.llama, job, &item_ids, &name, cancel).await?
        };
        Ok(match ended {
            Some(()) => BodyOutcome::Done(None),
            None => BodyOutcome::Cancelled("stopped; what was read so far is kept".into()),
        })
    }

    /// Trains a model and queues its test.
    async fn run_document_train(
        &self,
        job: &Job,
        cancel: watch::Receiver<bool>,
    ) -> Result<BodyOutcome> {
        let training = self.document_training.as_ref().ok_or_else(|| {
            CoreError::Config("document training is not configured on this app".into())
        })?;
        let template_id = document_template(job)?;
        let setup = train::Setup {
            db: &self.db,
            job_id: &job.id,
            python: &training.python,
            store: &training.store,
            work_dir: &training.work_dir.join(&job.id),
            is_offline: training.offline.load(std::sync::atomic::Ordering::Relaxed),
        };
        let base = super::target::document_base(job)?;
        let Some(model_id) = train::train(&setup, template_id, base, cancel).await? else {
            return Ok(BodyOutcome::Cancelled("stopped; no model was made".into()));
        };
        let template = self.db.doc_models().template(template_id).await?;
        if template.is_some_and(|t| t.verified_for_testing > 0) {
            let mut test = NewJob::new("document_test");
            test.runtime_id = Some(LLAMACPP.into());
            test.model_id = Some(model_id);
            test.params = serde_json::json!({ "template_id": template_id });
            self.submit(test).await?;
        }
        Ok(BodyOutcome::Done(None))
    }

    /// Streams an answer from llama.cpp.
    async fn run_chat(
        &self,
        job: &Job,
        model_id: &str,
        cancel: watch::Receiver<bool>,
    ) -> Result<BodyOutcome> {
        let req = chat::ChatRequest::from_params(&job.params)?;
        match chat::run(
            &self.db,
            &self.llama,
            &job.id,
            job.session_id.as_deref(),
            req,
            cancel,
        )
        .await?
        {
            ChatOutcome::Done(done) => {
                let _ = self.db.models().mark_used(model_id).await;
                self.db
                    .jobs()
                    .append_event(
                        &job.id,
                        EventLevel::Info,
                        &format!(
                            "answered — {} tokens, {:.1} tok/s",
                            done.tokens, done.tokens_per_second
                        ),
                    )
                    .await?;
                Ok(BodyOutcome::Done(None))
            }
            ChatOutcome::Cancelled { partial } => Ok(BodyOutcome::Cancelled(format!(
                "cancelled after {} chars",
                partial.chars().count()
            ))),
        }
    }

    /// Renders an image on ComfyUI.
    async fn run_image(
        &self,
        job: &Job,
        model_id: &str,
        cancel: watch::Receiver<bool>,
    ) -> Result<BodyOutcome> {
        let model = self.require_model(model_id).await?;
        // Defaults follow the model's family (SD 1.5 renders at 512 px).
        let req = image::ImageRequest::for_library_model(&job.params, &model).await?;
        // Pin the resolved request (concrete seed, defaulted size) back
        // onto the job.
        let mut params = job.params.clone();
        req.apply_to(&mut params);
        self.db.jobs().set_params(&job.id, &params).await?;

        match image::run(
            &self.db,
            &self.comfyui,
            &self.outputs_dir,
            &job.id,
            &model,
            req,
            cancel,
        )
        .await?
        {
            ImageOutcome::Done(done) => {
                let _ = self.db.models().mark_used(model_id).await;
                self.db
                    .jobs()
                    .append_event(
                        &job.id,
                        EventLevel::Info,
                        &format!(
                            "image ready — {}×{}, seed {}",
                            done.width, done.height, done.seed
                        ),
                    )
                    .await?;
                Ok(BodyOutcome::Done(Some(
                    done.output_path.to_string_lossy().into_owned(),
                )))
            }
            ImageOutcome::Cancelled => {
                Ok(BodyOutcome::Cancelled("cancelled while rendering".into()))
            }
        }
    }

    /// Renders a clip on ComfyUI.
    async fn run_video(
        &self,
        job: &Job,
        model_id: &str,
        cancel: watch::Receiver<bool>,
    ) -> Result<BodyOutcome> {
        let model = self.require_model(model_id).await?;
        let req = video::VideoRequest::from_params(&job.params)?;
        let mut params = job.params.clone();
        req.apply_to(&mut params);
        self.db.jobs().set_params(&job.id, &params).await?;

        match video::run(
            &self.db,
            &self.comfyui,
            &self.outputs_dir,
            &job.id,
            &model,
            req,
            cancel,
        )
        .await?
        {
            VideoOutcome::Done(done) => {
                let _ = self.db.models().mark_used(model_id).await;
                self.db
                    .jobs()
                    .append_event(
                        &job.id,
                        EventLevel::Info,
                        &format!(
                            "video ready — {}×{}, {} frames @ {} fps, seed {}",
                            done.width, done.height, done.length, done.fps, done.seed
                        ),
                    )
                    .await?;
                Ok(BodyOutcome::Done(Some(
                    done.output_path.to_string_lossy().into_owned(),
                )))
            }
            VideoOutcome::Cancelled => {
                Ok(BodyOutcome::Cancelled("cancelled while rendering".into()))
            }
        }
    }

    /// Upscales a finished job's output on ComfyUI.
    async fn run_upscale(&self, job: &Job, cancel: watch::Receiver<bool>) -> Result<BodyOutcome> {
        let req = UpscaleRequest::from_params(&job.params)?;

        match upscale::run(
            &self.db,
            &self.comfyui,
            &self.outputs_dir,
            &job.id,
            req,
            cancel,
        )
        .await?
        {
            UpscaleOutcome::Done(done) => {
                self.db
                    .jobs()
                    .append_event(&job.id, EventLevel::Info, "upscale ready")
                    .await?;
                Ok(BodyOutcome::Done(Some(
                    done.output_path.to_string_lossy().into_owned(),
                )))
            }
            UpscaleOutcome::Cancelled => {
                Ok(BodyOutcome::Cancelled("cancelled while upscaling".into()))
            }
        }
    }

    /// Benchmarks a model on llama.cpp.
    async fn run_bench(
        &self,
        job: &Job,
        model_id: &str,
        load_dur: Option<Duration>,
        cancel: watch::Receiver<bool>,
    ) -> Result<BodyOutcome> {
        let model = self.require_model(model_id).await?;
        let req = bench::BenchRequest::from_params(&job.params);
        match bench::run(
            &self.db,
            &self.llama,
            self.telemetry.clone(),
            &job.id,
            &model,
            req,
            load_dur,
            self.scheduler.budget_mb(),
            cancel,
        )
        .await?
        {
            BenchOutcome::Done(report) => {
                let _ = self.db.models().mark_used(model_id).await;
                self.db
                    .jobs()
                    .append_event(
                        &job.id,
                        EventLevel::Info,
                        &format!(
                            "benchmark done — score {}, {:.1} tok/s",
                            report.overall_score,
                            report.gen_tps.unwrap_or(0.0),
                        ),
                    )
                    .await?;
                Ok(BodyOutcome::Done(None))
            }
            BenchOutcome::Cancelled => Ok(BodyOutcome::Cancelled("cancelled mid-benchmark".into())),
        }
    }

    /// Looks for a better model than the target and lets the local one rank them.
    async fn run_upgrade_check(&self, job: &Job, model_id: &str) -> Result<BodyOutcome> {
        let registry = self.model_index.clone().ok_or_else(|| {
            CoreError::Config("the upgrade check needs the model registry".into())
        })?;
        let target = self.upgrade_target(job).await?;
        self.db
            .jobs()
            .append_event(
                &job.id,
                EventLevel::Info,
                &format!(
                    "asking Hugging Face for a better \u{201c}{}\u{201d}",
                    target.label
                ),
            )
            .await?;
        let report =
            upgrade::run(&registry, &*self.llama, &target, self.scheduler.budget_mb()).await?;
        let json = serde_json::to_string(&report)
            .map_err(|e| CoreError::Db(format!("serialize upgrade report: {e}")))?;
        self.db.jobs().set_result(&job.id, &json).await?;
        let _ = self.db.models().mark_used(model_id).await;
        self.db
            .jobs()
            .append_event(
                &job.id,
                EventLevel::Info,
                &format!("{} candidate(s) that fit", report.candidates.len()),
            )
            .await?;
        Ok(BodyOutcome::Done(None))
    }

    /// Looks for models that fit a described need.
    async fn run_recommend(&self, job: &Job, model_id: &str) -> Result<BodyOutcome> {
        let registry = self.model_index.clone().ok_or_else(|| {
            CoreError::Config("model recommendations need the model registry".into())
        })?;
        let (query, kind) = self.recommend_target(job)?;
        self.db
            .jobs()
            .append_event(
                &job.id,
                EventLevel::Info,
                &format!("asking Hugging Face for: \u{201c}{query}\u{201d}"),
            )
            .await?;
        let report = recommend::run(
            &registry,
            &*self.llama,
            &query,
            kind,
            self.scheduler.budget_mb(),
        )
        .await?;
        let json = serde_json::to_string(&report)
            .map_err(|e| CoreError::Db(format!("serialize recommend report: {e}")))?;
        self.db.jobs().set_result(&job.id, &json).await?;
        let _ = self.db.models().mark_used(model_id).await;
        self.db
            .jobs()
            .append_event(
                &job.id,
                EventLevel::Info,
                &format!("{} candidate(s) that fit", report.candidates.len()),
            )
            .await?;
        Ok(BodyOutcome::Done(None))
    }

    /// Answers on Colibri.
    async fn run_colibri(
        &self,
        job: &Job,
        model_id: &str,
        cancel: watch::Receiver<bool>,
    ) -> Result<BodyOutcome> {
        let colibri = self
            .colibri
            .clone()
            .ok_or_else(|| CoreError::Config("colibri is not configured on this app".into()))?;
        let model = self.require_model(model_id).await?;
        let req = capability::colibri::ColibriChatRequest::from_params(&job.params)?;
        match capability::colibri::run(
            &self.db,
            &colibri,
            &job.id,
            job.session_id.as_deref(),
            &model,
            req,
            cancel,
        )
        .await?
        {
            ColibriOutcome::Done(done) => {
                let _ = self.db.models().mark_used(model_id).await;
                self.db
                    .jobs()
                    .append_event(
                        &job.id,
                        EventLevel::Info,
                        &format!("answered — {} tokens", done.tokens),
                    )
                    .await?;
                Ok(BodyOutcome::Done(None))
            }
            ColibriOutcome::Cancelled { partial } => Ok(BodyOutcome::Cancelled(format!(
                "cancelled after {} chars",
                partial.chars().count()
            ))),
        }
    }

    /// Narrates a text.
    async fn run_tts(&self, job: &Job) -> Result<BodyOutcome> {
        let tts = self.tts.clone().ok_or_else(|| {
            CoreError::Config("the narrator is not configured on this app".into())
        })?;
        let req = capability::tts::TtsRequest::from_params(&job.params)?;
        let done = capability::tts::run(&self.db, &tts, &self.outputs_dir, &job.id, req).await?;
        self.db
            .jobs()
            .append_event(
                &job.id,
                EventLevel::Info,
                &format!("narrated \u{2014} {:.1}s", done.duration_secs),
            )
            .await?;
        Ok(BodyOutcome::Done(Some(
            done.output_path.to_string_lossy().into_owned(),
        )))
    }

    /// Extracts, captions and tags the frames of a dataset.
    async fn run_dataset_prep(
        &self,
        job: &Job,
        cancel: watch::Receiver<bool>,
    ) -> Result<BodyOutcome> {
        let vision = self.vision.clone().ok_or_else(|| {
            CoreError::Config(
                "the dataset captioning pipeline is not configured on this app".into(),
            )
        })?;
        let req = DatasetPrepRequest::from_params(&job.params)?;
        // Plan 10: the chosen folder, or the configured default. The
        // store check repeats the HTTP one for jobs that did not come
        // through it; the preflight refuses a nearly full drive before
        // anything is extracted.
        req.check_outside_store(&self.vision_store)?;
        let datasets = self.db.datasets().list().await?;
        req.check_against_datasets(&datasets, &self.datasets_dir)?;
        let runs = self.db.training_runs().list().await?;
        req.check_against_runs(&runs, &self.training_dir)?;
        let work_dir = req
            .data_dir
            .clone()
            .unwrap_or_else(|| self.datasets_dir.clone());
        dataset::location::prepare_work_root(&work_dir, self.prep_free_space)?;
        match dataset::run(
            &self.db,
            &vision,
            &self.vision_store,
            &work_dir,
            &job.id,
            req,
            cancel,
        )
        .await?
        {
            DatasetPrepOutcome::Done(done) => {
                self.db
                    .jobs()
                    .append_event(
                        &job.id,
                        EventLevel::Info,
                        &format!(
                            "dataset ready \u{2014} {} frame(s) across {} tag(s)",
                            done.frame_count,
                            done.tag_counts.len()
                        ),
                    )
                    .await?;
                Ok(BodyOutcome::Done(None))
            }
            DatasetPrepOutcome::Cancelled => Ok(BodyOutcome::Cancelled(
                "cancelled during dataset prep".into(),
            )),
        }
    }
}
