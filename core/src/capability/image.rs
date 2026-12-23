//! The text-to-image capability: drive one `job_type=image` body.
//!
//! By the time this runs the engine has put the checkpoint's VRAM slot on the
//! GPU (scheduler → `ComfyUiAdapter::load_model`, which starts the server).
//! Here we turn the job's params into a fixed SDXL workflow
//! ([`crate::pipeline`]), hand it to ComfyUI, wait for the image, and write it
//! to `<outputs>/<job_id>.<ext>`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tokio::sync::watch;

use super::image_defaults::{is_sd15, ImageDefaults};
use super::image_route;
use super::media::{
    comfy_err as image_err, file_name, parse_loras, resolve_loras, resolve_seed, round_to,
    str_param, write_output, LoraRef,
};
use crate::db::{Database, EventLevel, Model};
use crate::pipeline::{
    self, EditInputs, Flux2KleinModels, FluxModels, HiresFix, Krea2Models, LoraSpec, Recipe,
    Txt2ImgInputs,
};
use crate::runtime::ComfyUiAdapter;
use crate::Result;

// Default size / steps / CFG: see `ImageDefaults` (they follow the family).
const MIN_DIM: u32 = 256;
const MAX_DIM: u32 = 2048;
const DIM_MULTIPLE: u32 = 8;

const MAX_STEPS: u32 = 150;

const MIN_CFG: f64 = 1.0;
const MAX_CFG: f64 = 30.0;

/// `IPAdapterAdvanced`'s own default is `1.0`; the node pack's README
/// recommends lowering it ("at least 0.8") for better prompt adherence, so
/// Story Studio's default starts there instead of at the node's own default.
const DEFAULT_REFERENCE_WEIGHT: f64 = 0.8;
const MIN_REFERENCE_WEIGHT: f64 = 0.0;
const MAX_REFERENCE_WEIGHT: f64 = 2.0;

/// Hi-Res-Fix bounds (spec §2). Below `MIN_HIRES_SCALE` the second pass isn't
/// worth its render time; above `MAX_HIRES_SCALE` it stops filling in detail
/// and starts inventing a second composition (and the VRAM cost grows with
/// the square of the factor).
const MIN_HIRES_SCALE: f64 = 1.25;
const MAX_HIRES_SCALE: f64 = 2.0;
const DEFAULT_HIRES_SCALE: f64 = 1.5;
/// Denoise for the second pass. Under the minimum nothing changes; over the
/// maximum the first pass's composition is thrown away.
const MIN_HIRES_DENOISE: f64 = 0.2;
const MAX_HIRES_DENOISE: f64 = 0.7;
const DEFAULT_HIRES_DENOISE: f64 = 0.45;
const MIN_HIRES_STEPS: u32 = 4;
const MAX_HIRES_STEPS: u32 = 60;
/// `LatentUpscaleBy`'s own `upscale_methods` list, verbatim (ComfyUI v0.34.0,
/// `nodes.py`). Anything else would make ComfyUI reject the graph, so an
/// unknown request value falls back to [`HiresFix::DEFAULT_METHOD`] instead.
const HIRES_UPSCALE_METHODS: [&str; 5] =
    ["nearest-exact", "bilinear", "area", "bicubic", "bislerp"];

/// Upper bound on one image render — a slow first checkpoint load plus a large,
/// high-step render. Past this the job fails rather than hanging forever.
const IMAGE_TIMEOUT: Duration = Duration::from_secs(600);

/// A resolved text-to-image request, pulled from a job's `params`. Every field
/// has a default; only a non-empty `prompt` is required.
#[derive(Debug, Clone, PartialEq)]
pub struct ImageRequest {
    pub prompt: String,
    pub negative: String,
    pub width: u32,
    pub height: u32,
    pub steps: u32,
    pub cfg: f64,
    pub sampler: String,
    pub scheduler: String,
    /// Always concrete here — a missing or negative seed was resolved to a
    /// random one.
    pub seed: i64,
    /// Library references, not yet resolved to files — [`run`] does that once
    /// it has a `Database` handle.
    pub loras: Vec<LoraRef>,
    /// A finished job's id, or a path to an image file — when set, this is an
    /// instruction-based *edit* of that image (`prompt` is the instruction)
    /// rather than a fresh generation. Only FLUX.2 [klein] supports it today.
    pub source_image: Option<String>,
    /// A finished job's id, or a path to an image file — when set, `prompt`
    /// generates a *fresh* image whose subject/style is anchored to this
    /// reference (Story Studio Phase 2 character consistency), instead of an
    /// unconditioned generation. Distinct from [`Self::source_image`]: that's
    /// an edit of the given image; this is a new image that merely looks
    /// consistent with it. SDXL-family checkpoints and FLUX.2 [klein] support
    /// it; plain FLUX.1 dev does not yet (see `docs/TODO.md`).
    pub reference_image: Option<String>,
    /// How strongly `reference_image` steers the render (SDXL: IP-Adapter's
    /// `weight`; FLUX.2: unused today, the reference latent's pull isn't a
    /// single scalar knob in that graph). Ignored when `reference_image` is
    /// `None`.
    pub reference_weight: f64,
    /// `Some` → render in two passes: compose at `width`×`height`, then
    /// upscale the latent and re-sample it at a low denoise (see
    /// [`crate::pipeline::HiresFix`]). Already clamped — the recipes wire
    /// whatever they're handed verbatim.
    ///
    /// Only the text-to-image recipes honour it. An *edit*
    /// ([`Self::source_image`]) has no latent of its own to upscale, and a
    /// reference-anchored render ([`Self::reference_image`]) deliberately
    /// skips it: Story Studio trades resolution for character consistency
    /// (spec §3). Both cases are forced to `None` in
    /// [`Self::from_params`], so this field is never `Some` for a request the
    /// renderer would ignore it on.
    pub hires: Option<HiresFix>,
}

impl ImageRequest {
    /// [`Self::from_params_with`] at the [`ImageDefaults::STANDARD`] (SDXL /
    /// FLUX) defaults — for callers that do not know the model yet.
    pub fn from_params(params: &Value) -> Result<Self> {
        Self::from_params_with(params, ImageDefaults::STANDARD)
    }

    /// [`Self::from_params_with`] at the defaults of `model`'s family
    /// ([`ImageDefaults::for_model`]): an SD 1.5 checkpoint renders at 512 px
    /// unless the job asks for another size.
    pub fn for_model(params: &Value, model: &Model) -> Result<Self> {
        Self::from_params_with(params, ImageDefaults::for_model(model))
    }

    /// [`Self::for_model`], but with the base family decided the way the
    /// renderer decides it — the safetensors header included, so a Krea 2
    /// fine-tune imported with no family and a name that says nothing still
    /// gets Krea 2's defaults. For the engine, which knows the library row.
    pub async fn for_library_model(params: &Value, model: &Model) -> Result<Self> {
        let family = image_route::base_family(model).await;
        Self::from_params_with(params, ImageDefaults::for_family(family))
    }

    /// Read a job's `params`; a size, step count or CFG it leaves out comes
    /// from `defaults`.
    pub fn from_params_with(params: &Value, defaults: ImageDefaults) -> Result<Self> {
        let prompt = params
            .get("prompt")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .ok_or_else(|| image_err("image job has no `prompt`"))?
            .to_string();

        let negative = params
            .get("negative")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_string();

        let dim = |key: &str| {
            params
                .get(key)
                .and_then(Value::as_u64)
                .map_or(defaults.dim, |v| {
                    round_to(v, DIM_MULTIPLE).clamp(MIN_DIM, MAX_DIM)
                })
        };
        let steps = params
            .get("steps")
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .map_or(defaults.steps, |v| v.clamp(1, MAX_STEPS));
        let cfg = params
            .get("cfg")
            .and_then(Value::as_f64)
            .map_or(defaults.cfg, |v| v.clamp(MIN_CFG, MAX_CFG));

        let source_image = params
            .get("source_image")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let reference_image = params
            .get("reference_image")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let reference_weight = params
            .get("reference_weight")
            .and_then(Value::as_f64)
            .map_or(DEFAULT_REFERENCE_WEIGHT, |v| {
                v.clamp(MIN_REFERENCE_WEIGHT, MAX_REFERENCE_WEIGHT)
            });

        // Only the text-to-image recipes honour Hi-Res-Fix: an edit has
        // no canvas of its own and a reference render trades resolution for
        // consistency. Dropping it here — at the parse boundary, not at
        // render time — keeps `final_size`, `apply_to` and the VRAM plan
        // honest about what the render will actually produce.
        let hires = if source_image.is_some() || reference_image.is_some() {
            None
        } else {
            parse_hires(params, steps)
        };

        Ok(Self {
            prompt,
            negative,
            width: dim("width"),
            height: dim("height"),
            steps,
            cfg,
            sampler: str_param(params, "sampler", defaults.sampler),
            scheduler: str_param(params, "scheduler", defaults.scheduler),
            seed: resolve_seed(params),
            loras: parse_loras(params),
            source_image,
            reference_image,
            reference_weight,
            hires,
        })
    }

    /// The pixel size the finished image actually has: `width`×`height` for a
    /// single-pass render, the second pass's size when Hi-Res-Fix is on.
    ///
    /// True for *every* request, not just the text-to-image recipes,
    /// because [`Self::from_params`] already dropped `hires` for the edit and
    /// reference paths that would ignore it.
    ///
    /// The second pass's size is decided by `LatentUpscaleBy`, so the formula
    /// belongs to the layer that builds the graph: this is
    /// [`pipeline::latent_upscaled_px`] and nothing else, which is how the
    /// size advertised here and the size the graph produces stay the same
    /// number.
    ///
    /// (FLUX.2 \[klein\] GGUF additionally rounds *the schedule's* size up to
    /// a multiple of 16 — see `fragments::hires::scheduler_px` — but that only
    /// feeds `Flux2Scheduler`'s sequence length, never the latent, so the
    /// decoded size is this one in every family.)
    pub fn final_size(&self) -> (u32, u32) {
        let Some(hires) = self.hires else {
            return (self.width, self.height);
        };
        (
            pipeline::latent_upscaled_px(self.width, hires.scale_by),
            pipeline::latent_upscaled_px(self.height, hires.scale_by),
        )
    }

    /// Write the resolved values back over a job's `params` object so a random
    /// seed becomes reproducible and the gallery (3.5) has concrete numbers.
    pub fn apply_to(&self, params: &mut Value) {
        let Some(obj) = params.as_object_mut() else {
            return;
        };
        obj.insert("prompt".into(), self.prompt.clone().into());
        obj.insert("negative".into(), self.negative.clone().into());
        obj.insert("width".into(), self.width.into());
        obj.insert("height".into(), self.height.into());
        obj.insert("steps".into(), self.steps.into());
        obj.insert("cfg".into(), self.cfg.into());
        obj.insert("sampler".into(), self.sampler.clone().into());
        obj.insert("scheduler".into(), self.scheduler.clone().into());
        obj.insert("seed".into(), self.seed.into());
        if let Some(src) = &self.source_image {
            obj.insert("source_image".into(), src.clone().into());
        }
        if let Some(reference) = &self.reference_image {
            obj.insert("reference_image".into(), reference.clone().into());
            obj.insert("reference_weight".into(), self.reference_weight.into());
        }
        obj.insert(
            "loras".into(),
            serde_json::to_value(&self.loras).unwrap_or(Value::Array(Vec::new())),
        );
        obj.insert(
            "hires".into(),
            self.hires.map_or(Value::Null, |h| {
                json!({
                    "scale_by": h.scale_by,
                    "denoise": h.denoise,
                    "steps": h.steps,
                    "upscale_method": h.upscale_method,
                })
            }),
        );
        // Only a Hi-Res-Fix render finishes at a size other than the one that
        // was asked for, so that's the only case worth spelling out — absent
        // keys mean "the output is `width`×`height`".
        if self.hires.is_some() {
            let (width, height) = self.final_size();
            obj.insert("output_width".into(), width.into());
            obj.insert("output_height".into(), height.into());
        }
    }
}

/// Read `params["hires"]` — `{ scale_by, denoise, steps?, upscale_method? }` —
/// clamping every knob to the bounds above. Absent, `null` or a non-object
/// yields `None`: Hi-Res-Fix is always opt-in, and a malformed value should
/// render a plain image rather than fail the job (same posture as
/// [`parse_loras`]).
///
/// `first_pass_steps` only supplies the `steps` default: a second pass at a
/// low denoise runs a fraction of the schedule anyway, so half the first
/// pass's steps is the useful starting point.
fn parse_hires(params: &Value, first_pass_steps: u32) -> Option<HiresFix> {
    let hires = params.get("hires")?.as_object()?;
    let scale_by = hires
        .get("scale_by")
        .and_then(Value::as_f64)
        .map_or(DEFAULT_HIRES_SCALE, |v| {
            v.clamp(MIN_HIRES_SCALE, MAX_HIRES_SCALE)
        });
    let denoise = hires
        .get("denoise")
        .and_then(Value::as_f64)
        .map_or(DEFAULT_HIRES_DENOISE, |v| {
            v.clamp(MIN_HIRES_DENOISE, MAX_HIRES_DENOISE)
        });
    let steps = hires
        .get("steps")
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(first_pass_steps / 2)
        .clamp(MIN_HIRES_STEPS, MAX_HIRES_STEPS);
    let upscale_method = hires
        .get("upscale_method")
        .and_then(Value::as_str)
        .map(str::trim)
        .and_then(|m| {
            HIRES_UPSCALE_METHODS
                .into_iter()
                .find(|known| known.eq_ignore_ascii_case(m))
        })
        .unwrap_or(HiresFix::DEFAULT_METHOD);

    Some(HiresFix {
        scale_by,
        denoise,
        steps,
        upscale_method,
    })
}

/// A finished image body.
#[derive(Debug, Clone)]
pub struct ImageDone {
    pub output_path: PathBuf,
    pub seed: i64,
    pub width: u32,
    pub height: u32,
}

/// How the image body came to rest.
#[derive(Debug, Clone)]
pub enum ImageOutcome {
    Done(ImageDone),
    /// The user cancelled while ComfyUI was rendering.
    Cancelled,
}

/// Render `req` on `comfyui` with `model` as the checkpoint, save the result
/// under `outputs_dir`. Returns when the image is written, ComfyUI errors, or
/// `cancel` flips to `true`.
pub async fn run(
    db: &Database,
    comfyui: &Arc<ComfyUiAdapter>,
    outputs_dir: &Path,
    job_id: &str,
    model: &Model,
    req: ImageRequest,
    cancel: watch::Receiver<bool>,
) -> Result<ImageOutcome> {
    let model_file = file_name(&model.file_path)?;

    if let Some(spec) = &req.source_image {
        return run_edit(
            db,
            comfyui,
            outputs_dir,
            job_id,
            model,
            model_file,
            &req,
            spec,
            cancel,
        )
        .await;
    }

    if let Some(spec) = &req.reference_image {
        return run_reference(
            db,
            comfyui,
            outputs_dir,
            job_id,
            model,
            model_file,
            &req,
            spec,
            cancel,
        )
        .await;
    }

    let recipe = image_route::route(model, model_file).await?;
    let resolved_loras = resolve_loras(db, &req.loras).await?;
    if !resolved_loras.is_empty() {
        let summary = resolved_loras
            .iter()
            .map(|l| format!("{} @ {:.2}", l.file, l.strength))
            .collect::<Vec<_>>()
            .join(", ");
        db.jobs()
            .append_event(job_id, EventLevel::Info, &format!("LoRA: {summary}"))
            .await?;
    }
    let lora_specs: Vec<LoraSpec> = resolved_loras
        .iter()
        .map(|l| LoraSpec {
            file: &l.file,
            strength: l.strength,
        })
        .collect();

    db.jobs()
        .append_event(
            job_id,
            EventLevel::Info,
            &format!(
                "rendering {}\u{00d7}{}, {} steps, {} {:.1}, seed {} \u{2014} {}",
                req.width,
                req.height,
                req.steps,
                cfg_label(recipe),
                req.cfg,
                req.seed,
                model.name
            ),
        )
        .await?;

    if let Some(h) = req.hires {
        let (width, height) = req.final_size();
        db.jobs()
            .append_event(
                job_id,
                EventLevel::Info,
                &format!(
                    "Hi-Res-Fix: {:.2}\u{00d7} \u{2192} {}\u{00d7}{}, denoise {:.2}, {} steps",
                    h.scale_by, width, height, h.denoise, h.steps
                ),
            )
            .await?;
    }

    let inputs = Txt2ImgInputs {
        positive: &req.prompt,
        negative: &req.negative,
        width: req.width,
        height: req.height,
        steps: req.steps,
        cfg: req.cfg,
        sampler: &req.sampler,
        scheduler: &req.scheduler,
        seed: req.seed,
        filename_prefix: job_id,
        hires: req.hires,
    };
    let workflow = match recipe {
        Recipe::Checkpoint => pipeline::checkpoint_txt2img(&inputs, model_file, &lora_specs),
        Recipe::FluxGguf => {
            let c = resolve_flux_companions(db).await?;
            db.jobs()
                .append_event(
                    job_id,
                    EventLevel::Info,
                    &format!(
                        "Flux — T5 “{}”, CLIP-L “{}”, VAE “{}”",
                        c.t5, c.clip_l, c.vae
                    ),
                )
                .await?;
            pipeline::flux_txt2img(
                &inputs,
                &FluxModels {
                    unet: model_file,
                    t5: &c.t5,
                    clip_l: &c.clip_l,
                    vae: &c.vae,
                },
                &lora_specs,
            )
        }
        Recipe::Flux2KleinGguf => {
            let c = resolve_flux2_klein_companions(db).await?;
            db.jobs()
                .append_event(
                    job_id,
                    EventLevel::Info,
                    &format!("FLUX.2 — text encoder “{}”, VAE “{}”", c.clip, c.vae),
                )
                .await?;
            pipeline::flux2_klein_txt2img(
                &inputs,
                &Flux2KleinModels {
                    unet: model_file,
                    clip: &c.clip,
                    vae: &c.vae,
                },
                &lora_specs,
            )
        }
        Recipe::Flux2KleinSafetensors => {
            let c = resolve_flux2_klein_companions(db).await?;
            db.jobs()
                .append_event(
                    job_id,
                    EventLevel::Info,
                    &format!("FLUX.2 — text encoder “{}”, VAE “{}”", c.clip, c.vae),
                )
                .await?;
            pipeline::flux2_klein_txt2img_safetensors(
                &inputs,
                &Flux2KleinModels {
                    unet: model_file,
                    clip: &c.clip,
                    vae: &c.vae,
                },
                &lora_specs,
            )
        }
        Recipe::Krea2 => {
            let c = resolve_krea2_companions(db).await?;
            db.jobs()
                .append_event(
                    job_id,
                    EventLevel::Info,
                    &format!(
                        "Krea 2 \u{2014} text encoder \u{201c}{}\u{201d}, VAE \u{201c}{}\u{201d}",
                        c.clip, c.vae
                    ),
                )
                .await?;
            pipeline::krea2_txt2img(
                &inputs,
                &Krea2Models {
                    unet: model_file,
                    clip: &c.clip,
                    vae: &c.vae,
                },
                &lora_specs,
            )
        }
    };

    // The reported size is the *finished* one, which a Hi-Res-Fix render
    // decides in its second pass (see `ImageRequest::final_size`).
    let (out_width, out_height) = req.final_size();
    finish(
        db,
        comfyui,
        outputs_dir,
        job_id,
        &workflow,
        req.seed,
        out_width,
        out_height,
        cancel,
    )
    .await
}

/// What the render event line calls the request's CFG: FLUX.1 and FLUX.2
/// \[klein\] `.safetensors` wire it into `FluxGuidance`; every other recipe
/// (Krea 2 included) hands it to the sampler as CFG.
fn cfg_label(recipe: Recipe) -> &'static str {
    match recipe {
        Recipe::FluxGguf | Recipe::Flux2KleinSafetensors => "guidance",
        Recipe::Checkpoint | Recipe::Flux2KleinGguf | Recipe::Krea2 => "cfg",
    }
}

/// Submit `workflow`, wait for the image, write it under `outputs_dir`, and
/// log the "saved" event — the common tail every generation path (plain,
/// edit, reference-anchored) ends with.
#[allow(clippy::too_many_arguments)]
async fn finish(
    db: &Database,
    comfyui: &Arc<ComfyUiAdapter>,
    outputs_dir: &Path,
    job_id: &str,
    workflow: &Value,
    seed: i64,
    width: u32,
    height: u32,
    cancel: watch::Receiver<bool>,
) -> Result<ImageOutcome> {
    let Some(image) = comfyui
        .generate_media(job_id, workflow, cancel, IMAGE_TIMEOUT)
        .await?
    else {
        return Ok(ImageOutcome::Cancelled);
    };

    let output_path = write_output(outputs_dir, job_id, &image.extension, &image.bytes).await?;

    db.jobs()
        .append_event(
            job_id,
            EventLevel::Info,
            &format!(
                "saved {} ({} KB)",
                output_path.display(),
                image.bytes.len() / 1024
            ),
        )
        .await?;

    Ok(ImageOutcome::Done(ImageDone {
        output_path,
        seed,
        width,
        height,
    }))
}

/// Edit `req.source_image` per `req.prompt` (the instruction) instead of
/// generating from nothing. Only FLUX.2 [klein] supports this today — a
/// plain-language config error names the requirement rather than silently
/// misapplying a text-to-image recipe to a model that can't do it.
#[allow(clippy::too_many_arguments)]
async fn run_edit(
    db: &Database,
    comfyui: &Arc<ComfyUiAdapter>,
    outputs_dir: &Path,
    job_id: &str,
    model: &Model,
    model_file: &str,
    req: &ImageRequest,
    source_spec: &str,
    cancel: watch::Receiver<bool>,
) -> Result<ImageOutcome> {
    if !model
        .family
        .as_deref()
        .is_some_and(|f| f.eq_ignore_ascii_case("flux2"))
    {
        return Err(image_err(
            "editing an image needs the FLUX.2 [klein] 9B stack \u{2014} pick it from the \
             Model dropdown, or import it from the Models tab first",
        ));
    }

    let staged = super::media::stage_image(db, &comfyui.input_dir(), job_id, source_spec).await?;
    db.jobs()
        .append_event(
            job_id,
            EventLevel::Info,
            &format!("editing {}", staged.source),
        )
        .await?;

    let resolved_loras = resolve_loras(db, &req.loras).await?;
    let lora_specs: Vec<LoraSpec> = resolved_loras
        .iter()
        .map(|l| LoraSpec {
            file: &l.file,
            strength: l.strength,
        })
        .collect();

    let c = resolve_flux2_klein_edit_companions(db).await?;
    db.jobs()
        .append_event(
            job_id,
            EventLevel::Info,
            &format!(
                "FLUX.2 edit — text encoder \u{201c}{}\u{201d}, VAE \u{201c}{}\u{201d}",
                c.clip, c.vae
            ),
        )
        .await?;

    let inputs = EditInputs {
        instruction: &req.prompt,
        source_image: &staged.name,
        steps: req.steps,
        cfg: req.cfg,
        sampler: &req.sampler,
        seed: req.seed,
        filename_prefix: job_id,
    };
    let workflow = pipeline::flux2_klein_edit(
        &inputs,
        &Flux2KleinModels {
            unet: model_file,
            clip: &c.clip,
            vae: &c.vae,
        },
        &lora_specs,
    );

    // The edited output's real size follows the source image, not
    // `req.width`/`req.height` (an edit request has no dimension inputs of
    // its own) -- these are only used for a display line, not a correctness
    // path, so the slight imprecision doesn't need a second image-decode
    // just to read the real pixel size back out.
    finish(
        db,
        comfyui,
        outputs_dir,
        job_id,
        &workflow,
        req.seed,
        req.width,
        req.height,
        cancel,
    )
    .await
}

/// Generate a *fresh* image anchored to `reference_spec` (a finished job's
/// image, or a path) instead of an unconditioned generation — Story Studio
/// Phase 2 character consistency. SDXL-family checkpoints get IP-Adapter
/// conditioning; FLUX.2 [klein] gets a `ReferenceLatent`-anchored generation
/// (the same mechanism [`run_edit`] uses, repurposed — see
/// [`pipeline::flux2_klein_reference_txt2img`]'s doc comment for why that only
/// works on an edit-trained model). Plain FLUX.1 dev isn't offered this path.
#[allow(clippy::too_many_arguments)]
async fn run_reference(
    db: &Database,
    comfyui: &Arc<ComfyUiAdapter>,
    outputs_dir: &Path,
    job_id: &str,
    model: &Model,
    model_file: &str,
    req: &ImageRequest,
    reference_spec: &str,
    cancel: watch::Receiver<bool>,
) -> Result<ImageOutcome> {
    let recipe = image_route::route(model, model_file).await?;
    if matches!(recipe, Recipe::FluxGguf) {
        return Err(image_err(
            "character-consistent generation needs an SDXL checkpoint or the FLUX.2 [klein] \
             stack \u{2014} FLUX.1 dev doesn't support it yet (see docs/TODO.md)",
        ));
    }
    if matches!(recipe, Recipe::Krea2) {
        return Err(image_err(
            "character-consistent generation needs an SDXL checkpoint or the FLUX.2 [klein] \
             stack \u{2014} Krea 2 doesn't support it yet",
        ));
    }
    // The IP-Adapter pair the reference path loads is SDXL's; its
    // cross-attention shapes do not fit an SD 1.5 UNet.
    if is_sd15(model) {
        return Err(image_err(
            "character-consistent generation needs an SDXL checkpoint or the FLUX.2 [klein] \
             stack \u{2014} the IP-Adapter it uses is made for SDXL, not SD 1.5",
        ));
    }

    let staged =
        super::media::stage_image(db, &comfyui.input_dir(), job_id, reference_spec).await?;
    db.jobs()
        .append_event(
            job_id,
            EventLevel::Info,
            &format!("anchoring to reference {}", staged.source),
        )
        .await?;

    let resolved_loras = resolve_loras(db, &req.loras).await?;
    let lora_specs: Vec<LoraSpec> = resolved_loras
        .iter()
        .map(|l| LoraSpec {
            file: &l.file,
            strength: l.strength,
        })
        .collect();

    let inputs = Txt2ImgInputs {
        positive: &req.prompt,
        negative: &req.negative,
        width: req.width,
        height: req.height,
        steps: req.steps,
        cfg: req.cfg,
        sampler: &req.sampler,
        scheduler: &req.scheduler,
        seed: req.seed,
        filename_prefix: job_id,
        // Deliberately never set here: a reference-anchored render is Story
        // Studio's consistency path, where a second pass at a low denoise
        // would pull the subject away from the reference for the sake of
        // resolution (spec §3). The Image tab's toggle is the place for it.
        //
        // Doubly guaranteed since `ImageRequest::from_params` drops `hires`
        // for any request carrying a `reference_image`, so `req.hires` is
        // already `None` here — and the story recipes `debug_assert!` it.
        hires: None,
    };
    let workflow = match recipe {
        Recipe::Checkpoint => {
            let ip = resolve_ipadapter_companions(db).await?;
            db.jobs()
                .append_event(
                    job_id,
                    EventLevel::Info,
                    &format!(
                        "IP-Adapter \u{201c}{}\u{201d}, CLIP vision \u{201c}{}\u{201d}",
                        ip.ipadapter, ip.clip_vision
                    ),
                )
                .await?;
            pipeline::checkpoint_ipadapter_txt2img(
                &inputs,
                model_file,
                &pipeline::IpAdapterSpec {
                    clip_vision: &ip.clip_vision,
                    ipadapter_model: &ip.ipadapter,
                    reference_image: &staged.name,
                    weight: req.reference_weight,
                },
                &lora_specs,
            )
        }
        Recipe::Flux2KleinGguf => {
            let c = resolve_flux2_klein_companions(db).await?;
            db.jobs()
                .append_event(
                    job_id,
                    EventLevel::Info,
                    &format!(
                        "FLUX.2 — text encoder \u{201c}{}\u{201d}, VAE \u{201c}{}\u{201d}",
                        c.clip, c.vae
                    ),
                )
                .await?;
            pipeline::flux2_klein_reference_txt2img(
                &inputs,
                &Flux2KleinModels {
                    unet: model_file,
                    clip: &c.clip,
                    vae: &c.vae,
                },
                &staged.name,
                &lora_specs,
            )
        }
        Recipe::Flux2KleinSafetensors => {
            let c = resolve_flux2_klein_companions(db).await?;
            db.jobs()
                .append_event(
                    job_id,
                    EventLevel::Info,
                    &format!(
                        "FLUX.2 — text encoder \u{201c}{}\u{201d}, VAE \u{201c}{}\u{201d}",
                        c.clip, c.vae
                    ),
                )
                .await?;
            pipeline::flux2_klein_reference_txt2img_safetensors(
                &inputs,
                &Flux2KleinModels {
                    unet: model_file,
                    clip: &c.clip,
                    vae: &c.vae,
                },
                &staged.name,
                &lora_specs,
            )
        }
        // Refused above, before anything was staged.
        Recipe::FluxGguf | Recipe::Krea2 => {
            return Err(image_err(
                "character-consistent generation needs an SDXL checkpoint or the FLUX.2 \
                 [klein] stack",
            ))
        }
    };

    finish(
        db,
        comfyui,
        outputs_dir,
        job_id,
        &workflow,
        req.seed,
        req.width,
        req.height,
        cancel,
    )
    .await
}

/// The two files SDXL-family IP-Adapter character-consistency needs, resolved
/// from the library by role.
#[derive(Debug)]
struct IpAdapterCompanionFiles {
    clip_vision: String,
    ipadapter: String,
}

async fn resolve_ipadapter_companions(db: &Database) -> Result<IpAdapterCompanionFiles> {
    let clip_vision = db
        .models()
        .pick_for_role("clip_vision")
        .await?
        .ok_or_else(|| {
            image_err(
                "character-consistent generation needs a CLIP vision encoder — import \
             CLIP-ViT-H-14-laion2B-s32B-b79K.safetensors as \u{201c}CLIP vision\u{201d} on the \
             Models tab",
            )
        })?;
    let ipadapter = db
        .models()
        .pick_for_role("ip_adapter")
        .await?
        .ok_or_else(|| {
            image_err(
                "character-consistent generation needs an IP-Adapter model — import \
             ip-adapter-plus_sdxl_vit-h.safetensors as \u{201c}IP-Adapter\u{201d} on the Models \
             tab",
            )
        })?;

    Ok(IpAdapterCompanionFiles {
        clip_vision: file_name(&clip_vision.file_path)?.to_string(),
        ipadapter: file_name(&ipadapter.file_path)?.to_string(),
    })
}

/// Flux's three companion files, resolved from the library by role + name.
#[derive(Debug)]
struct FluxCompanionFiles {
    t5: String,
    clip_l: String,
    vae: String,
}

/// Find the T5 encoder, the CLIP-L encoder and the VAE a Flux job needs. Each
/// missing piece is a plain-language "import this" error rather than a cryptic
/// ComfyUI node failure.
async fn resolve_flux_companions(db: &Database) -> Result<FluxCompanionFiles> {
    let encoders = db.models().for_role("text_encoder").await?;
    let t5 = encoders
        .iter()
        .find(|m| name_is_t5(&m.name) || name_is_t5(&m.file_path))
        .ok_or_else(|| {
            image_err(
                "Flux needs a T5 text encoder — import a t5xxl file (safetensors or GGUF) as \
                 \u{201c}Text encoder / CLIP\u{201d} on the Models tab",
            )
        })?;
    let clip_l = encoders
        .iter()
        .find(|m| name_is_clip_l(&m.name) || name_is_clip_l(&m.file_path))
        .ok_or_else(|| {
            image_err(
                "Flux needs the CLIP-L text encoder — import clip_l.safetensors as \
                 \u{201c}Text encoder / CLIP\u{201d}",
            )
        })?;
    // Excludes FLUX.2's VAEs (plain and edit) by name -- now that other
    // `vae`-role files can exist in the library, picking blindly
    // (`pick_for_role`, most-recently-used) risked handing a FLUX.1 job one
    // of FLUX.2's incompatible VAEs. Krea 2's Qwen-Image VAE likewise.
    let vae = db
        .models()
        .for_role("vae")
        .await?
        .into_iter()
        .find(|m| {
            !name_is_flux2(&m.name)
                && !name_is_flux2(&m.file_path)
                && !name_is_flux2_edit_vae(&m.name)
                && !name_is_flux2_edit_vae(&m.file_path)
                && !is_qwen_image_vae(m)
        })
        .ok_or_else(|| {
            image_err("Flux needs a VAE — import ae.safetensors as \u{201c}VAE\u{201d}")
        })?;

    Ok(FluxCompanionFiles {
        t5: file_name(&t5.file_path)?.to_string(),
        clip_l: file_name(&clip_l.file_path)?.to_string(),
        vae: file_name(&vae.file_path)?.to_string(),
    })
}

fn name_is_t5(s: &str) -> bool {
    s.to_ascii_lowercase().contains("t5")
}

fn name_is_clip_l(s: &str) -> bool {
    let n = s.to_ascii_lowercase();
    n.contains("clip") && !n.contains("t5")
}

/// FLUX.2 [klein]'s two companion files, resolved from the library by role +
/// name. Unlike FLUX.1, one text encoder does the whole job — but it still
/// needs telling apart from FLUX.1's T5/CLIP-L (same `text_encoder` role) and
/// from FLUX.1's own VAE (same `vae` role).
#[derive(Debug)]
struct Flux2KleinCompanionFiles {
    clip: String,
    vae: String,
}

async fn resolve_flux2_klein_companions(db: &Database) -> Result<Flux2KleinCompanionFiles> {
    let clip = db
        .models()
        .for_role("text_encoder")
        .await?
        .into_iter()
        .find(is_klein_encoder)
        .ok_or_else(|| {
            image_err(
                "FLUX.2 needs its Qwen3 text encoder — import qwen_3_8b_fp8mixed.safetensors \
                 as \u{201c}Text encoder / CLIP\u{201d} on the Models tab",
            )
        })?;
    let vae = db
        .models()
        .for_role("vae")
        .await?
        .into_iter()
        .find(|m| name_is_flux2(&m.name) || name_is_flux2(&m.file_path))
        .ok_or_else(|| {
            image_err(
                "FLUX.2 needs its own VAE — import flux2-vae.safetensors as \u{201c}VAE\u{201d}",
            )
        })?;

    Ok(Flux2KleinCompanionFiles {
        clip: file_name(&clip.file_path)?.to_string(),
        vae: file_name(&vae.file_path)?.to_string(),
    })
}

fn name_is_qwen(s: &str) -> bool {
    s.to_ascii_lowercase().contains("qwen")
}

/// Krea 2's Qwen3-VL encoder (`qwen3vl_4b_fp8_scaled.safetensors`) —
/// `qwen` like FLUX.2's Qwen3, so the two need telling apart.
fn name_is_qwen3vl(s: &str) -> bool {
    let n = s.to_ascii_lowercase();
    ["qwen3vl", "qwen3_vl", "qwen3-vl"]
        .iter()
        .any(|needle| n.contains(needle))
}

/// FLUX.2 [klein]'s Qwen3 encoder: a `qwen` text encoder that is not Krea
/// 2's Qwen3-VL, by display name and file name alike.
fn is_klein_encoder(m: &Model) -> bool {
    (name_is_qwen(&m.name) || name_is_qwen(&m.file_path))
        && !name_is_qwen3vl(&m.name)
        && !name_is_qwen3vl(&m.file_path)
}

fn is_krea2_encoder(m: &Model) -> bool {
    name_is_qwen3vl(&m.name) || name_is_qwen3vl(&m.file_path)
}

/// The Qwen-Image VAE Krea 2 decodes with (`qwen_image_vae.safetensors`).
fn name_is_qwen_image_vae(s: &str) -> bool {
    let n = s.to_ascii_lowercase();
    n.contains("qwen_image") || n.contains("qwen-image")
}

fn is_qwen_image_vae(m: &Model) -> bool {
    name_is_qwen_image_vae(&m.name) || name_is_qwen_image_vae(&m.file_path)
}

/// Krea 2's two companion files, resolved from the library by role + name.
#[derive(Debug)]
struct Krea2CompanionFiles {
    clip: String,
    vae: String,
}

/// Find Krea 2's Qwen3-VL text encoder and its Qwen-Image VAE. FLUX.2's
/// Qwen3 encoder shares the role and the `qwen` in its name but is a
/// different model, so only a Qwen3-VL file counts.
async fn resolve_krea2_companions(db: &Database) -> Result<Krea2CompanionFiles> {
    let clip = db
        .models()
        .for_role("text_encoder")
        .await?
        .into_iter()
        .find(is_krea2_encoder)
        .ok_or_else(|| {
            image_err(
                "Krea 2 needs its Qwen3-VL text encoder, qwen3vl_4b_fp8_scaled.safetensors \
                 \u{2014} get it on Models \u{2192} Packages (Krea 2), or import it as \
                 \u{201c}Text encoder / CLIP\u{201d}",
            )
        })?;
    let vae = db
        .models()
        .for_role("vae")
        .await?
        .into_iter()
        .find(is_qwen_image_vae)
        .ok_or_else(|| {
            image_err(
                "Krea 2 needs its own VAE, qwen_image_vae.safetensors \u{2014} get it on \
                 Models \u{2192} Packages (Krea 2), or import it as \u{201c}VAE\u{201d}",
            )
        })?;

    Ok(Krea2CompanionFiles {
        clip: file_name(&clip.file_path)?.to_string(),
        vae: file_name(&vae.file_path)?.to_string(),
    })
}

fn name_is_flux2(s: &str) -> bool {
    s.to_ascii_lowercase().contains("flux2")
}

/// FLUX.2's editing-only VAE (`full_encoder_small_decoder.safetensors`) --
/// its name doesn't contain "flux2" like the plain generation VAE does, so it
/// needs its own heuristic, distinct from [`name_is_flux2`], to keep the two
/// apart now that both share the `vae` role.
fn name_is_flux2_edit_vae(s: &str) -> bool {
    let n = s.to_ascii_lowercase();
    n.contains("small_decoder") || n.contains("small-decoder") || n.contains("small decoder")
}

/// FLUX.2 [klein]'s companions for *editing* — the same Qwen3 text encoder as
/// generation, but its own edit-specific VAE (a fuller encoder path for
/// re-encoding a real photo), not the plain generation one.
async fn resolve_flux2_klein_edit_companions(db: &Database) -> Result<Flux2KleinCompanionFiles> {
    let clip = db
        .models()
        .for_role("text_encoder")
        .await?
        .into_iter()
        .find(is_klein_encoder)
        .ok_or_else(|| {
            image_err(
                "Editing needs FLUX.2's Qwen3 text encoder — import \
                 qwen_3_8b_fp8mixed.safetensors as \u{201c}Text encoder / CLIP\u{201d} on the \
                 Models tab",
            )
        })?;
    let vae = db
        .models()
        .for_role("vae")
        .await?
        .into_iter()
        .find(|m| name_is_flux2_edit_vae(&m.name) || name_is_flux2_edit_vae(&m.file_path))
        .ok_or_else(|| {
            image_err(
                "Editing needs FLUX.2's edit VAE — import full_encoder_small_decoder.safetensors \
                 as \u{201c}VAE\u{201d} (Models tab \u{2192} Discover)",
            )
        })?;

    Ok(Flux2KleinCompanionFiles {
        clip: file_name(&clip.file_path)?.to_string(),
        vae: file_name(&vae.file_path)?.to_string(),
    })
}

#[cfg(test)]
mod tests;
