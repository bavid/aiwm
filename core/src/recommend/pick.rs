//! Which file of a repo would this machine actually load — and does it fit
//! on the card?
//!
//! A search hit says nothing reliable about size: a GGUF repo carries every
//! quant from 2 to 32 bit, an image repo mixes checkpoints with encoders and
//! LoRAs. So a suggestion is judged by a **real file with its real size**,
//! picked here from the repo's file list. No file that fits → no suggestion.

use serde::Serialize;

use crate::compat::{self, FitVerdict, ModelDims};
use crate::model::family::{
    family_by_id, family_for_civitai, family_for_hf, family_from_name, ArchGroup, BaseFamily,
    Runnable,
};
use crate::model::media_headroom_mb;
use crate::registry::{RemoteFile, RemoteFormat, RemoteModel, RemoteModelDetails};

const MIB: u64 = 1024 * 1024;
/// Above this a "LoRA" is a full model that was tagged wrong.
const MAX_LORA: u64 = 2048 * MIB;

/// What the caller is looking for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    Llm,
    Image,
    Video,
    /// Image or video — for the upgrade check, which only knows the family.
    Media,
    Lora,
}

/// The one file a suggestion stands for: everything the UI needs to show it
/// and to queue the download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SuggestedFile {
    pub path: String,
    pub size_bytes: u64,
    pub quant: Option<String>,
    pub sha256: Option<String>,
    pub download_url: String,
    pub revision: String,
    /// The `import_model` type this file is.
    pub model_type: &'static str,
    /// Base family label (`"Stable Diffusion XL"`), for image/video/LoRA.
    pub family: Option<&'static str>,
    /// Estimated VRAM while running; `None` for a LoRA (it rides on its base).
    pub vram_mb: Option<u64>,
}

/// The best file of `details` for `want` that fits the card, or `None` when
/// nothing in the repo is usable here. `budget_mb == 0` (no GPU known) skips
/// the size check and takes the smallest usable file.
pub fn best_file(
    details: &RemoteModelDetails,
    want: Want,
    budget_mb: u64,
) -> Option<SuggestedFile> {
    match want {
        Want::Llm => best_llm(details, budget_mb),
        Want::Lora => best_lora(details),
        Want::Image | Want::Video | Want::Media => best_media(details, want, budget_mb),
    }
}

/// The verdict that goes with a picked file.
pub fn verdict(file: &SuggestedFile, budget_mb: u64) -> FitVerdict {
    match file.vram_mb {
        Some(mb) => compat::verdict_on_card(mb, usable_mb(file.model_type != "chat", budget_mb)),
        None => FitVerdict::Green,
    }
}

/// What the card has to give. The image/video headroom is a generous guess
/// that already covers the desktop (ComfyUI moves parts out by itself), so
/// those are measured against the whole card; a language model's estimate is
/// tight and leaves the desktop its share.
fn usable_mb(is_media: bool, budget_mb: u64) -> u64 {
    if is_media {
        budget_mb
    } else {
        compat::usable_on_card_mb(budget_mb)
    }
}

/// VRAM and verdict for any weight file of any repo, picked or not — the
/// badge in a file list.
pub fn judge(
    model: &RemoteModel,
    path: &str,
    size_bytes: u64,
    budget_mb: u64,
) -> (u64, FitVerdict) {
    let need = need_mb(model, path, size_bytes);
    let is_media = is_lora(model) || is_media_task(model) || media_family(model, path).is_some();
    let verdict = compat::verdict_on_card(need, usable_mb(is_media, budget_mb));
    (need, verdict)
}

fn is_media_task(m: &RemoteModel) -> bool {
    m.pipeline_tag
        .as_deref()
        .is_some_and(|t| t.ends_with("-to-image") || t.ends_with("-to-video"))
}

/// [`file_family`], unless the repo is a language model: a quant such as
/// `Q3_K_XL` in a file name would otherwise read as SDXL.
fn media_family(m: &RemoteModel, path: &str) -> Option<&'static BaseFamily> {
    match m.pipeline_tag.as_deref() {
        Some(task) if LLM_TASKS.contains(&task) => None,
        Some(_) => file_family(m, path),
        None => repo_family(m).and_then(|_| file_family(m, path)),
    }
}

/// VRAM one weight file needs while running: an image/video model by its
/// family's headroom, a LoRA just its own size, everything else as a language
/// model at chat context.
fn need_mb(model: &RemoteModel, path: &str, size_bytes: u64) -> u64 {
    if is_lora(model) {
        return size_bytes / MIB;
    }
    match media_family(model, path) {
        Some(family) => media_need_mb(size_bytes, family),
        None if is_media_task(model) => size_bytes / MIB + media_headroom(None),
        None => llm_need_mb(model, size_bytes),
    }
}

/// [`judge`] for a search hit whose files are not known yet, from its
/// parameter count. A GGUF repo is judged at 4 bit, the usual choice, or at
/// 3 bit when only that fits. `None` when the Hub reports no count.
pub fn judge_hit(model: &RemoteModel, budget_mb: u64) -> Option<(u64, FitVerdict)> {
    let params = model.param_count.filter(|p| *p > 0)?;
    let at = |bytes_per_100_params: u64| {
        let size = params.saturating_mul(bytes_per_100_params) / 100;
        judge(model, "", size, budget_mb)
    };
    match (model.format, model.precision.as_deref()) {
        (RemoteFormat::Gguf, _) => {
            let usual = at(56);
            let is_too_big = matches!(usual.1, FitVerdict::Red { .. });
            Some(if is_too_big { at(43) } else { usual })
        }
        (_, Some(p)) if p.starts_with("F32") => Some(at(400)),
        (_, Some(p)) if p.contains("16") => Some(at(200)),
        (_, Some(p)) if p.contains('8') => Some(at(100)),
        _ => None,
    }
}

fn is_lora(m: &RemoteModel) -> bool {
    m.model_kind_hint.as_deref() == Some("LORA") || m.tags.iter().any(|t| t == "lora")
}

// --- language models -------------------------------------------------------

/// Hub tasks a chat runtime can serve. Anything else that ships as GGUF
/// (embeddings, speech, image models) is not a chat model.
const LLM_TASKS: &[&str] = &[
    "text-generation",
    "image-text-to-text",
    "any-to-any",
    "conversational",
    "text2text-generation",
];

/// Words for files that end in `.gguf` but are not the model.
const LLM_COMPANIONS: &[&str] = &["dflash", "draft", "lora", "adapter"];
/// These also appear inside a model's own name ("…-Imatrix-Q4_K_M"), so they
/// only count at the start or the end of the file name.
const LLM_COMPANIONS_AT_THE_EDGE: &[&str] = &["imatrix", "mtp"];

fn is_llm_companion(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let words = tokens(stem);
    let is_at_the_edge = [words.first(), words.last()]
        .into_iter()
        .flatten()
        .any(|w| LLM_COMPANIONS_AT_THE_EDGE.contains(&w.as_str()));
    is_at_the_edge
        || words
            .iter()
            .any(|w| w.starts_with("mmproj") || LLM_COMPANIONS.contains(&w.as_str()))
}

/// Whether a chat runtime can serve this repo at all — known before its file
/// list is.
pub fn is_llm_repo(m: &RemoteModel) -> bool {
    m.pipeline_tag
        .as_deref()
        .is_none_or(|t| LLM_TASKS.contains(&t))
}

fn best_llm(d: &RemoteModelDetails, budget_mb: u64) -> Option<SuggestedFile> {
    if !is_llm_repo(&d.model) {
        return None;
    }
    let usable: Vec<&RemoteFile> = d
        .files
        .iter()
        .filter(|f| has_ext(&f.path, ".gguf") && f.shard.is_none() && f.size > 0)
        .filter(|f| holds_the_weights(&d.model, f.size))
        .filter(|f| !is_llm_companion(&f.path))
        .filter(|f| !tokens(&f.path).iter().any(|t| is_low_quant(t)))
        .collect();
    let file = largest_fitting(&usable, usable_mb(false, budget_mb), is_unquantised, |f| {
        llm_need_mb(&d.model, f.size)
    })?;
    Some(suggested(
        d,
        file,
        "chat",
        None,
        Some(llm_need_mb(&d.model, file.size)),
    ))
}

/// Under 0.3 bytes per parameter a file is a draft head or some other helper
/// next to the model, whatever its name says (3 bit is about 0.4).
fn holds_the_weights(m: &RemoteModel, size_bytes: u64) -> bool {
    m.param_count
        .is_none_or(|params| size_bytes.saturating_mul(10) >= params.saturating_mul(3))
}

fn llm_need_mb(m: &RemoteModel, size_bytes: u64) -> u64 {
    let dims = ModelDims {
        size_bytes,
        ctx_max: m.ctx_max,
        param_count: m.param_count,
        ..ModelDims::default()
    };
    compat::estimate(&dims, compat::effective_ctx(m.ctx_max)).total_mb
}

// --- image and video models ------------------------------------------------

/// Words that mark a file or repo as something other than a base model you
/// can type a prompt into.
const NOT_A_BASE: &[&str] = &[
    "lora",
    "loras",
    "lycoris",
    "controlnet",
    "inpaint",
    "inpainting",
    "adapter",
    "ipadapter",
    "encoder",
    "encoders",
    "refiner",
    "upscaler",
    "kontext",
    "fill",
    "canny",
    "depth",
    "edit",
    "redux",
    "vace",
    "animate",
    "clip",
    "vae",
    "pixart",
];
/// Text encoders sit next to the image model and are larger than some of them.
const ENCODER_PREFIXES: &[&str] = &["t5", "umt5", "byt5", "qwen", "gemma", "mistral", "llama"];
/// Folders of a diffusers repo: parts of a model, not a loadable file.
const DIFFUSERS_PARTS: &[&str] = &["unet", "transformer", "transformer_2", "prior"];

fn best_media(d: &RemoteModelDetails, want: Want, budget_mb: u64) -> Option<SuggestedFile> {
    if tokens(&d.model.id)
        .iter()
        .any(|t| NOT_A_BASE.contains(&t.as_str()))
    {
        return None;
    }
    let usable: Vec<&RemoteFile> = d
        .files
        .iter()
        .filter(|f| f.shard.is_none())
        .filter(|f| is_base_weight(&f.path))
        .filter(|f| {
            file_family(&d.model, &f.path).is_some_and(|fam| {
                wanted(fam, want) && loads(fam, &f.path) && f.size >= min_weight(fam)
            })
        })
        .collect();
    let need = |f: &RemoteFile| {
        file_family(&d.model, &f.path).map_or(u64::MAX, |fam| media_need_mb(f.size, fam))
    };
    let file = largest_fitting(
        &usable,
        usable_mb(true, budget_mb),
        is_double_precision,
        need,
    )?;
    let family = file_family(&d.model, &file.path)?;
    Some(suggested(
        d,
        file,
        media_model_type(family),
        Some(family.label),
        Some(need(file)),
    ))
}

fn is_base_weight(path: &str) -> bool {
    let in_diffusers_part = path
        .rsplit_once('/')
        .is_some_and(|(dir, _)| dir.split('/').any(|p| DIFFUSERS_PARTS.contains(&p)));
    !in_diffusers_part
        && !tokens(path).iter().any(|t| {
            NOT_A_BASE.contains(&t.as_str())
                || ENCODER_PREFIXES.iter().any(|p| t.starts_with(p))
                || is_low_quant(t)
        })
}

/// The family of one file: what its own name says, else what the repo is.
/// A repo may hold a 5B and a 14B side by side, so the file name wins.
fn file_family(m: &RemoteModel, path: &str) -> Option<&'static BaseFamily> {
    let name = path.rsplit('/').next().unwrap_or(path);
    family_from_name(name).or_else(|| repo_family(m))
}

/// The family a repo targets: its Civitai label, its declared base models, then the diffusers
/// pipeline it names, then its own name.
fn repo_family(m: &RemoteModel) -> Option<&'static BaseFamily> {
    let by_base = m
        .base_model
        .iter()
        .chain(m.tags.iter().filter(|t| t.starts_with("base_model:")))
        .find_map(|b| family_for_hf(b));
    let by_pipeline = || {
        m.tags.iter().find_map(|t| match t.as_str() {
            "diffusers:StableDiffusionXLPipeline" | "stable-diffusion-xl" => family_by_id("sdxl"),
            _ => None,
        })
    };
    let by_label = m
        .base_model_family
        .iter()
        .flat_map(|l| l.split(','))
        .find_map(family_for_civitai);
    by_label
        .or(by_base)
        .or_else(|| family_for_hf(&m.id))
        .or_else(|| family_from_name(&m.id))
        .or_else(by_pipeline)
}

fn is_video(family: &BaseFamily) -> bool {
    matches!(
        family.arch_group,
        ArchGroup::Wan22Ti2v5b | ArchGroup::Wan14b | ArchGroup::Ltxv | ArchGroup::Ltx2
    )
}

fn is_sd_checkpoint(family: &BaseFamily) -> bool {
    matches!(family.arch_group, ArchGroup::Sd15 | ArchGroup::Sdxl)
}

fn wanted(family: &BaseFamily, want: Want) -> bool {
    family.runnable == Runnable::Yes
        && match want {
            Want::Image => !is_video(family),
            Want::Video => is_video(family),
            Want::Media | Want::Lora => true,
            Want::Llm => false,
        }
}

/// The smallest usable file of a family (about 4 bit). Anything below is a
/// LoRA, a VAE or another part that forgot to say so in its name.
fn min_weight(family: &BaseFamily) -> u64 {
    let mib = match family.arch_group {
        ArchGroup::Sd15 | ArchGroup::Ltxv => 1_300,
        ArchGroup::Flux2Klein4b => 2_000,
        ArchGroup::Wan22Ti2v5b => 2_500,
        ArchGroup::Sdxl => 3_000,
        ArchGroup::Flux2Klein9b => 4_500,
        ArchGroup::Flux1 | ArchGroup::Krea2 | ArchGroup::Wan14b | ArchGroup::Ltx2 => 5_500,
    };
    mib * MIB
}

/// Whether this app has a graph that loads this file of this family.
fn loads(family: &BaseFamily, path: &str) -> bool {
    let is_safetensors = has_ext(path, ".safetensors");
    if is_sd_checkpoint(family) {
        return is_safetensors;
    }
    if is_video(family) {
        // The 14B/13B siblings share the repo and the family name.
        return is_safetensors
            && !tokens(path)
                .iter()
                .any(|t| t.ends_with("14b") || t == "13b");
    }
    if tokens(path)
        .iter()
        .any(|t| NEEDS_EXTRA_NODES.iter().any(|n| t.starts_with(n)))
    {
        return false;
    }
    match family.arch_group {
        // `Recipe::for_family`: FLUX.1 always goes through the GGUF loader,
        // Krea 2 always through the safetensors one.
        ArchGroup::Flux1 => has_ext(path, ".gguf"),
        ArchGroup::Krea2 => is_safetensors,
        _ => is_safetensors || has_ext(path, ".gguf"),
    }
}

/// Safetensors formats ComfyUI only reads with extra nodes.
const NEEDS_EXTRA_NODES: &[&str] = &["nf4", "bnb", "svdq", "nunchaku"];

fn media_model_type(family: &BaseFamily) -> &'static str {
    if is_video(family) {
        "video"
    } else if is_sd_checkpoint(family) {
        "checkpoint"
    } else {
        "diffusion_model"
    }
}

fn media_need_mb(size_bytes: u64, family: &BaseFamily) -> u64 {
    size_bytes / MIB + media_headroom(Some(family))
}

fn media_headroom(family: Option<&BaseFamily>) -> u64 {
    let key = family.and_then(|f| match f.arch_group {
        ArchGroup::Sdxl => Some("sdxl"),
        ArchGroup::Flux1 | ArchGroup::Flux2Klein4b | ArchGroup::Flux2Klein9b => Some("flux"),
        ArchGroup::Wan22Ti2v5b | ArchGroup::Wan14b => Some("wan"),
        ArchGroup::Ltxv | ArchGroup::Ltx2 => Some("ltx"),
        ArchGroup::Sd15 | ArchGroup::Krea2 => None,
    });
    u64::try_from(media_headroom_mb(key)).unwrap_or(0)
}

// --- LoRAs -----------------------------------------------------------------

fn best_lora(d: &RemoteModelDetails) -> Option<SuggestedFile> {
    let family = repo_family(&d.model).filter(|f| f.runnable == Runnable::Yes)?;
    let file = d
        .files
        .iter()
        .filter(|f| has_ext(&f.path, ".safetensors") && f.shard.is_none())
        .filter(|f| f.size > 0 && f.size <= MAX_LORA)
        .max_by_key(|f| f.size)?;
    Some(suggested(d, file, "lora", Some(family.label), None))
}

// --- shared ----------------------------------------------------------------

/// The largest file that fits — more bits are better as long as they fit.
/// Files `wasteful` flags only count when the repo offers nothing else.
fn largest_fitting<'a>(
    files: &[&'a RemoteFile],
    usable_mb: u64,
    wasteful: fn(&str) -> bool,
    need: impl Fn(&RemoteFile) -> u64,
) -> Option<&'a RemoteFile> {
    let is_wasteful = |f: &RemoteFile| tokens(&f.path).iter().any(|t| wasteful(t));
    let has_lean = files.iter().any(|f| !is_wasteful(f));
    let pool = files
        .iter()
        .copied()
        .filter(|f| !has_lean || !is_wasteful(f));
    if usable_mb == 0 {
        return pool.min_by_key(|f| f.size);
    }
    pool.filter(|f| need(f) <= usable_mb).max_by_key(|f| f.size)
}

fn suggested(
    d: &RemoteModelDetails,
    f: &RemoteFile,
    model_type: &'static str,
    family: Option<&'static str>,
    vram_mb: Option<u64>,
) -> SuggestedFile {
    SuggestedFile {
        path: f.path.clone(),
        size_bytes: f.size,
        quant: f.quant.clone(),
        sha256: f.sha256.clone(),
        download_url: f.download_url.clone().unwrap_or_else(|| {
            format!(
                "https://huggingface.co/{}/resolve/{}/{}",
                d.model.id, d.revision, f.path
            )
        }),
        revision: d.revision.clone(),
        model_type,
        family,
        vram_mb,
    }
}

fn has_ext(path: &str, ext: &str) -> bool {
    path.to_ascii_lowercase().ends_with(ext)
}

/// Lower-case words of a path or id, split at everything but letters/digits.
fn tokens(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

/// 1- and 2-bit quants: they load, but the answers fall apart.
fn is_low_quant(token: &str) -> bool {
    let t = token.strip_prefix('i').unwrap_or(token);
    let t = t.strip_prefix('t').unwrap_or(t);
    let digits: String = t
        .strip_prefix('q')
        .unwrap_or("")
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    matches!(digits.as_str(), "1" | "2")
}

fn is_unquantised(token: &str) -> bool {
    matches!(token, "f16" | "fp16" | "bf16") || is_double_precision(token)
}

fn is_double_precision(token: &str) -> bool {
    matches!(token, "f32" | "fp32" | "bf32")
}

#[cfg(test)]
#[path = "pick_tests.rs"]
mod tests;
