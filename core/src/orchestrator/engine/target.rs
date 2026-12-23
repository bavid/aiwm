//! Which model and runtime a job runs on, and how much VRAM to plan for it.

use super::{JobEngine, COLIBRI, COMFYUI, DATASET_VISION_MODEL_ID, TRAINING, TTS, VISION};
use crate::capability::dataset::DatasetPrepRequest;
use crate::capability::image::ImageRequest;
use crate::capability::video::VideoRequest;
use crate::compat::{self, VramEstimate};
use crate::db::{EventLevel, Job, Model};
use crate::runtime::training::DOCUMENT_TRAINING_ID;
use crate::{docmodel, recommend, upgrade, CoreError, Result};

/// Fallback VRAM reservation for a ComfyUI model whose import estimate is
/// missing — enough for SDXL on a 16 GB card.
const IMAGE_VRAM_FALLBACK_MB: u64 = 8192;
/// Same, for a video model (Wan 2.2 5B is ~10 GB of weights).
const VIDEO_VRAM_FALLBACK_MB: u64 = 11_264;
/// RTX Video Super Resolution has no downloadable weights file to size a real
/// estimate from (it's a custom-node install wrapping NVIDIA's `nvidia-vfx`
/// SDK, not a checkpoint) — a fixed-function CUDA effect, not a diffusion
/// model, so this is a deliberately conservative placeholder pending a real
/// measurement, not a scaled-down image/video constant.
const UPSCALE_VRAM_FALLBACK_MB: u64 = 2048;
/// Synthetic `model_id` for an `upscale` job's [`Target`] — there is no
/// library `Model` row for it (see `capability::upscale`'s module doc), just
/// a fixed label the scheduler's single-VRAM-slot bookkeeping can key on.
const UPSCALE_MODEL_ID: &str = "rtx-video-super-resolution";
const UPSCALE_MODEL_NAME: &str = "RTX Video Super Resolution";
const DATASET_VISION_MODEL_NAME: &str = "Dataset captioning (Florence-2 / Qwen2.5-VL)";
/// The job "shape" `media_headroom_mb`'s per-family constants were sized for
/// (matches the UI's own "getting heavy" cutoff — `EASY_PIXELS`/`EASY_FRAMES`
/// in `ui/src/features/video/Video.tsx`, and `Image.tsx`'s 1024×1024 default).
/// A request below this needs proportionally less sampler/VAE-decode memory,
/// a bigger one needs more — a flat per-model number can't tell a small test
/// clip from a full one apart and blocked *every* video job identically on a
/// 16 GB card, no matter what was actually asked for.
const REFERENCE_IMAGE_PIXELS: u64 = 1024 * 1024;
const REFERENCE_VIDEO_PIXEL_FRAMES: u64 = 832 * 480 * 81;
/// Never scale the headroom below this fraction of the per-family constant —
/// some fixed sampler/VAE-decode cost remains no matter how small the ask.
pub(super) const MIN_HEADROOM_RATIO: f64 = 0.4;
/// The base model a `document_train` job names.
pub(super) fn document_base(job: &Job) -> Result<&'static docmodel::train::Base> {
    job.params
        .get("base")
        .and_then(serde_json::Value::as_str)
        .and_then(docmodel::train::base)
        .ok_or_else(|| CoreError::Config("the job names no base model AIWM can train".into()))
}

/// Where a job's model should run, after `Auto` resolution.
pub(super) struct Target {
    pub(super) runtime_id: String,
    pub(super) model_id: String,
    /// Display name for messages; the id when the model isn't in the library.
    pub(super) model_name: String,
    /// VRAM to plan against: the larger of the job's explicit ask and the
    /// compatibility estimate.
    pub(super) vram_mb: u64,
    /// The fit estimate, when the model is in the library.
    pub(super) estimate: Option<VramEstimate>,
}

impl JobEngine {
    /// Resolve the job's target — honouring an explicit model, or picking one for
    /// a `chat` job that asked for `Auto`. Computes a fresh VRAM fit estimate
    /// (weights + KV cache at the effective context + overhead) so the scheduler
    /// plans against a realistic number, not the on-disk size.
    pub(super) async fn resolve_target(&self, job: &Job) -> Result<Target> {
        // Image / video jobs run on ComfyUI; the VRAM math is different (no KV
        // cache), so resolve them on their own path — explicit model or `Auto`.
        if job.job_type == "image" || job.job_type == "video" {
            return self.resolve_comfyui_target(job).await;
        }
        // Upscale has no library `Model` to resolve (custom-node install, not
        // a checkpoint — see `capability::upscale`'s module doc) — a fixed
        // synthetic target, still on ComfyUI and still worth a real (if
        // approximate) VRAM reservation, unlike tts/colibri below. Unlike
        // those two, still worth `assign`-ing (unlike "no single model" for
        // tts, this synthetic id *is* "the model" here) so the job row and
        // the UI have something concrete to show.
        if job.job_type == "upscale" {
            self.db
                .jobs()
                .assign(&job.id, COMFYUI, UPSCALE_MODEL_ID)
                .await?;
            return Ok(Target {
                runtime_id: COMFYUI.into(),
                model_id: UPSCALE_MODEL_ID.into(),
                model_name: UPSCALE_MODEL_NAME.into(),
                vram_mb: job.vram_needed_mb().max(UPSCALE_VRAM_FALLBACK_MB),
                estimate: None,
            });
        }
        // The narrator never charges against the VRAM budget (see
        // `TtsAdapter`'s own doc comment) -- Kokoro is a tiny CPU model
        // cached inside the sidecar itself, not a scheduler-tracked resident.
        // No `db.jobs().assign` here (same as Colibri's branch below): there
        // is no single "the model" for a tts job the way there is for chat/
        // image/video, since `capability::tts::run` resolves the voice model
        // *and* its voices file by role itself.
        if job.job_type == "tts" {
            return Ok(Target {
                runtime_id: TTS.into(),
                model_id: "kokoro".into(),
                model_name: "Kokoro narrator".into(),
                vram_mb: 0,
                estimate: None,
            });
        }
        // Same "no single library Model" shape as upscale above, but unlike
        // upscale/tts this one is *not* zero-VRAM: Florence-2 (always) and
        // Qwen2.5-VL (only when the request asks for temporal-context
        // escalation) are real GPU-resident models, so the reservation is
        // read straight from the request instead of a flat constant — see
        // `DatasetPrepRequest::vram_estimate_mb`'s own doc comment.
        if job.job_type == "dataset_prep" {
            let req = DatasetPrepRequest::from_params(&job.params)?;
            self.db
                .jobs()
                .assign(&job.id, VISION, DATASET_VISION_MODEL_ID)
                .await?;
            return Ok(Target {
                runtime_id: VISION.into(),
                model_id: DATASET_VISION_MODEL_ID.into(),
                model_name: DATASET_VISION_MODEL_NAME.into(),
                vram_mb: job.vram_needed_mb().max(req.vram_estimate_mb()),
                estimate: None,
            });
        }
        if job.job_type == "document_train" {
            let base = document_base(job)?;
            self.db
                .jobs()
                .assign(&job.id, TRAINING, DOCUMENT_TRAINING_ID)
                .await?;
            return Ok(Target {
                runtime_id: TRAINING.into(),
                model_id: DOCUMENT_TRAINING_ID.into(),
                model_name: format!("training of {}", base.name),
                vram_mb: job.vram_needed_mb().max(base.vram_mb),
                estimate: None,
            });
        }
        if let (Some(runtime_id), Some(model_id)) = (&job.runtime_id, &job.model_id) {
            // Colibri never charges against the VRAM budget (its constraint is
            // system RAM, checked separately by `capability::colibri`'s own
            // preflight) — the GGUF-shaped weights+KV-cache estimate below
            // would otherwise treat a multi-GB model directory's on-disk size
            // as VRAM weight bytes and wrongly block every Colibri job.
            if runtime_id == COLIBRI {
                let name = self.model_label(model_id).await;
                return Ok(Target {
                    runtime_id: runtime_id.clone(),
                    model_id: model_id.clone(),
                    model_name: name,
                    vram_mb: 0,
                    estimate: None,
                });
            }
            let (name, estimate) = self.vram_estimate(model_id).await;
            let need = estimate.as_ref().map_or(0, |e| e.total_mb);
            return Ok(Target {
                runtime_id: runtime_id.clone(),
                model_id: model_id.clone(),
                model_name: name.unwrap_or_else(|| model_id.clone()),
                vram_mb: job.vram_needed_mb().max(need),
                estimate,
            });
        }
        if job.job_type == "chat" {
            let model = self
                .pick_llm("chat", None)
                .await?
                .ok_or_else(|| CoreError::Runtime {
                    runtime: "llamacpp".into(),
                    message: "no chat model in the library — import a .gguf first".into(),
                })?;
            return self.llm_target(job, model, "auto-selected model").await;
        }
        if job.job_type == "upgrade_check" {
            // Reason with a chat model, or a coding one if that is all there is.
            let model = self
                .pick_llm("chat", Some("coding"))
                .await?
                .ok_or_else(|| CoreError::Runtime {
                    runtime: "llamacpp".into(),
                    message: "no chat or coding model — import a .gguf to run the upgrade check"
                        .into(),
                })?;
            return self.llm_target(job, model, "reasoning with").await;
        }
        if job.job_type == "recommend" {
            // An explicit `reasoner_model_id` (the user picked which local model
            // reasons about the search) wins; otherwise the same chat-or-coding
            // fallback as the upgrade check.
            let explicit = job
                .params
                .get("reasoner_model_id")
                .and_then(serde_json::Value::as_str);
            let model = match explicit {
                Some(id) => self.require_model(id).await?,
                None => self
                    .pick_llm("chat", Some("coding"))
                    .await?
                    .ok_or_else(|| CoreError::Runtime {
                        runtime: "llamacpp".into(),
                        message: "no chat or coding model — import a .gguf to get recommendations"
                            .into(),
                    })?,
            };
            return self.llm_target(job, model, "reasoning with").await;
        }
        Err(CoreError::Runtime {
            runtime: "?".into(),
            message: format!("job {} has no runtime or model to run on", job.id),
        })
    }

    /// Best benchmark-aware pick for `role`, falling back to `fallback_role`.
    async fn pick_llm(&self, role: &str, fallback_role: Option<&str>) -> Result<Option<Model>> {
        let budget = self.scheduler.budget_mb();
        if let Some(m) =
            crate::select::pick_for_role(&self.db, role, budget, self.auto_preference).await?
        {
            return Ok(Some(m));
        }
        match fallback_role {
            Some(r) => {
                crate::select::pick_for_role(&self.db, r, budget, self.auto_preference).await
            }
            None => Ok(None),
        }
    }

    /// Bind `model` to a llama.cpp job, log it, and build the `Target`.
    async fn llm_target(&self, job: &Job, model: Model, verb: &str) -> Result<Target> {
        self.db
            .jobs()
            .assign(&job.id, "llamacpp", &model.id)
            .await?;
        self.db
            .jobs()
            .append_event(
                &job.id,
                EventLevel::Info,
                &format!("{verb} \u{201c}{}\u{201d}", model.name),
            )
            .await?;
        let estimate = compat::estimate(
            &model.vram_dims(),
            compat::effective_ctx(model.ctx_max.and_then(|v| u32::try_from(v).ok())),
        );
        Ok(Target {
            runtime_id: "llamacpp".into(),
            model_id: model.id,
            model_name: model.name,
            vram_mb: job.vram_needed_mb().max(estimate.total_mb),
            estimate: Some(estimate),
        })
    }

    /// Build the `UpgradeTarget` for an `upgrade_check` job from its params.
    pub(super) async fn upgrade_target(&self, job: &Job) -> Result<upgrade::UpgradeTarget> {
        let model_id = job
            .params
            .get("target_model_id")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| CoreError::Config("upgrade_check job has no target_model_id".into()))?;
        let model =
            self.db.models().get(model_id).await?.ok_or_else(|| {
                CoreError::Config(format!("model {model_id} is not in the library"))
            })?;

        let family = model
            .family
            .clone()
            .or_else(|| model.arch.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| first_tokens(&model.name, 2));
        let is_llm =
            model.format == "gguf" || model.roles.iter().any(|r| r == "chat" || r == "coding");

        // Repo ids we already have — from the download history's HF URLs.
        let installed_ids = self
            .db
            .downloads()
            .list()
            .await
            .unwrap_or_default()
            .iter()
            .filter_map(|d| hf_repo_from_url(&d.url))
            .collect();

        Ok(upgrade::UpgradeTarget {
            label: model.name.clone(),
            family,
            params: model.param_count.and_then(|n| u64::try_from(n).ok()),
            is_llm,
            installed_ids,
        })
    }

    /// Pull the free-text query + [`recommend::MediaKind`] out of a
    /// `recommend` job's params.
    pub(super) fn recommend_target(&self, job: &Job) -> Result<(String, recommend::MediaKind)> {
        parse_recommend_params(&job.params)
    }

    /// Resolve an `image` / `video` job onto ComfyUI: an explicit model, or
    /// `Auto` (the `base_diffusion` / `base_video`-role model, most-recently-used
    /// first). The VRAM reservation is the model's import estimate (weights + a
    /// headroom for activations / the VAE) — there is no KV cache to size.
    async fn resolve_comfyui_target(&self, job: &Job) -> Result<Target> {
        let (role, missing) = if job.job_type == "video" {
            (
                "base_video",
                "no video model in the library — import Wan 2.2 5B (Video model) first",
            )
        } else {
            (
                "base_diffusion",
                "no image model in the library — import an SDXL .safetensors first",
            )
        };

        let model = match &job.model_id {
            Some(id) => self
                .db
                .models()
                .get(id)
                .await?
                .ok_or_else(|| CoreError::Runtime {
                    runtime: COMFYUI.into(),
                    message: format!("model {id} is not in the library"),
                })?,
            None => {
                let picked = crate::select::pick_for_role(
                    &self.db,
                    role,
                    self.scheduler.budget_mb(),
                    self.auto_preference,
                )
                .await?
                .ok_or_else(|| CoreError::Runtime {
                    runtime: COMFYUI.into(),
                    message: missing.into(),
                })?;
                self.db
                    .jobs()
                    .append_event(
                        &job.id,
                        EventLevel::Info,
                        &format!("auto-selected model \u{201c}{}\u{201d}", picked.name),
                    )
                    .await?;
                picked
            }
        };

        self.db.jobs().assign(&job.id, COMFYUI, &model.id).await?;

        let (width, height, frames) = if job.job_type == "video" {
            let req = VideoRequest::from_params(&job.params)?;
            (req.width, req.height, req.length)
        } else {
            let req = ImageRequest::for_library_model(&job.params, &model).await?;
            // The *finished* size, not the requested one: with Hi-Res-Fix the
            // sampler and the VAE decode both run on the second pass's larger
            // latent, so that's the shape the headroom has to cover.
            let (width, height) = req.final_size();
            (width, height, 1)
        };

        Ok(Target {
            runtime_id: COMFYUI.into(),
            model_id: model.id.clone(),
            model_name: model.name.clone(),
            vram_mb: job
                .vram_needed_mb()
                .max(media_vram_mb(&model, width, height, frames)),
            estimate: None,
        })
    }

    /// `(display name, fit estimate)` for a library model; `(None, None)` when the
    /// job names a model that was never imported (e.g. a synthetic test id).
    async fn vram_estimate(&self, model_id: &str) -> (Option<String>, Option<VramEstimate>) {
        match self.db.models().get(model_id).await.ok().flatten() {
            Some(m) => {
                let ctx = compat::effective_ctx(m.ctx_max.and_then(|v| u32::try_from(v).ok()));
                (
                    Some(m.name.clone()),
                    Some(compat::estimate(&m.vram_dims(), ctx)),
                )
            }
            None => (None, None),
        }
    }
}

/// First `n` whitespace tokens of `s`, joined — the family fallback for the
/// upgrade check when a model carries no `family` / `arch`.
fn first_tokens(s: &str, n: usize) -> String {
    s.split_whitespace().take(n).collect::<Vec<_>>().join(" ")
}

/// `owner/repo` from a Hugging Face `…/resolve/…` URL, else `None`.
fn hf_repo_from_url(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://huggingface.co/")
        .or_else(|| url.strip_prefix("http://huggingface.co/"))?;
    let mut parts = rest.split('/');
    let owner = parts.next().filter(|s| !s.is_empty())?;
    let repo = parts.next().filter(|s| !s.is_empty())?;
    (parts.next() == Some("resolve")).then(|| format!("{owner}/{repo}"))
}

/// Pull the free-text query + [`recommend::MediaKind`] out of a `recommend`
/// job's params (`{"query": "...", "kind": "chat"|"coding"|"image"|"video"|"lora"}`,
/// `kind` defaulting to `"chat"`).
pub(super) fn parse_recommend_params(
    params: &serde_json::Value,
) -> Result<(String, recommend::MediaKind)> {
    let query = params
        .get("query")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .ok_or_else(|| CoreError::Config("recommend job has no `query`".into()))?
        .to_string();
    let kind = match params.get("kind").and_then(serde_json::Value::as_str) {
        Some("chat") | None => recommend::MediaKind::Chat,
        Some("coding") => recommend::MediaKind::Coding,
        Some("image") => recommend::MediaKind::Image,
        Some("video") => recommend::MediaKind::Video,
        Some("lora") => recommend::MediaKind::Lora,
        Some(other) => {
            return Err(CoreError::Config(format!(
                "unknown recommend kind {other:?}"
            )));
        }
    };
    Ok((query, kind))
}

/// VRAM (MB) to reserve for this specific image/video job. Starts from the
/// model's import estimate (on-disk weight size + a family-shaped headroom —
/// falls back to a family-aware default when an older import left it unset),
/// then rescales the headroom portion to the job's actual pixel count (and,
/// for video, frame count) instead of always charging the full reference-size
/// headroom — see `REFERENCE_IMAGE_PIXELS`/`REFERENCE_VIDEO_PIXEL_FRAMES`.
///
/// `width`/`height` are the *finished* pixel size, which for a Hi-Res-Fix
/// render is the second pass's (`ImageRequest::final_size`) — that pass is
/// where the peak sits, and its `scale_by²` more pixels is exactly what this
/// rescaling then charges for.
pub(super) fn media_vram_mb(model: &Model, width: u32, height: u32, frames: u32) -> u64 {
    let family = model.family.as_deref();
    let fallback = match family {
        Some("wan" | "ltx") => VIDEO_VRAM_FALLBACK_MB,
        _ => IMAGE_VRAM_FALLBACK_MB,
    };
    let stored = model
        .vram_estimate_mb
        .and_then(|mb| u64::try_from(mb).ok())
        .filter(|mb| *mb > 0)
        .unwrap_or(fallback);

    // Split the stored (weights + headroom) figure back into its two parts
    // using today's per-family headroom constant, so the scaling below only
    // ever touches the headroom -- the weights themselves don't shrink just
    // because a smaller image/clip was asked for.
    let base_headroom = u64::try_from(crate::model::media_headroom_mb(family)).unwrap_or(0);
    let weights = stored.saturating_sub(base_headroom);

    let pixel_units = u64::from(width) * u64::from(height) * u64::from(frames.max(1));
    let reference = if frames > 1 {
        REFERENCE_VIDEO_PIXEL_FRAMES
    } else {
        REFERENCE_IMAGE_PIXELS
    };
    let ratio = if reference == 0 {
        1.0
    } else {
        (pixel_units as f64 / reference as f64).max(MIN_HEADROOM_RATIO)
    };
    let scaled_headroom = (base_headroom as f64 * ratio).round() as u64;

    weights + scaled_headroom
}
