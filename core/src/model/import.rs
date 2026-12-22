//! Import a local model file into the canonical store and register it.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{
    catalog, read_gguf_info, read_safetensors_info, slugify, ModelKind, SafetensorsInfo, MIB,
};
use crate::compat::{self, ModelDims};
use crate::db::{Database, Model, NewModel};
use crate::{CoreError, Result};

/// VRAM headroom over the on-disk weight size for a diffusion / video model —
/// sampler activations + VAE decode + CUDA/compute buffers, per family. Still a
/// documented heuristic (`docs/HARDWARE.md` ranges); real calibration waits on
/// the hands-on ComfyUI run (slice 4.0).
pub(crate) fn media_headroom_mb(family: Option<&str>) -> i64 {
    match family {
        // Wan / LTX video: temporal attention over a long latent is dear.
        Some("wan") => 6144,
        Some("ltx") => 4096,
        // Flux / SD3: a big DiT plus a partly-resident T5 encoder.
        Some("flux") | Some("sd3") => 4096,
        // SDXL / SD1.5: a comfortable UNet.
        Some("sdxl") => 2048,
        // Unknown → a middle guess.
        _ => 2560,
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ImportRequest {
    pub source_path: PathBuf,
    #[serde(default)]
    pub roles: Vec<String>,
    /// `false` (default) moves the file into the store; `true` copies it.
    #[serde(default)]
    pub keep_original: bool,
    /// What the file is: `chat`, `checkpoint`, `vae`, `lora`, `diffusion_model`,
    /// `text_encoder`. Omitted → inferred from the extension (`.gguf` → chat,
    /// `.safetensors` → checkpoint).
    #[serde(default)]
    pub model_type: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportOutcome {
    pub model: Model,
    /// True when the file's hash already matched a registered model (no-op).
    pub already_present: bool,
}

pub async fn import_model(
    db: &Database,
    store_root: &Path,
    req: ImportRequest,
) -> Result<ImportOutcome> {
    let source = req.source_path.clone();
    let meta = std::fs::metadata(&source)
        .map_err(|e| CoreError::Config(format!("cannot read {}: {e}", source.display())))?;
    if !meta.is_file() {
        return Err(CoreError::Config(format!(
            "{} is not a file",
            source.display()
        )));
    }
    let size_bytes = meta.len();
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let kind = resolve_kind(req.model_type.as_deref(), &ext)?;

    // Hash off the async runtime (multi-GB reads); inspect the header by format.
    // A GGUF parse failure is fatal (the file claims to be a GGUF); a
    // `.safetensors` header we can't read just means "no extra metadata".
    let src = source.clone();
    let is_llm = kind.is_llm();
    let is_safetensors = ext == "safetensors";
    let (sha256, gguf, safet) = tokio::task::spawn_blocking(move || -> Result<_> {
        let sha = sha256_file(&src)?;
        let gguf = if is_llm {
            Some(read_gguf_info(&src)?)
        } else {
            None
        };
        let safet = if is_safetensors {
            read_safetensors_info(&src)
                .map_err(|e| tracing::debug!(error = %e, "safetensors header not readable"))
                .ok()
        } else {
            None
        };
        Ok((sha, gguf, safet))
    })
    .await
    .map_err(|e| CoreError::Other(anyhow::anyhow!("import worker panicked: {e}")))??;

    let pinned_file = pinned_file_for(kind, &ext, &sha256)
        .map_err(|e| CoreError::Config(format!("{}: {e}", source.display())))?;

    if let Some(existing) = db.models().find_by_sha256(&sha256).await? {
        // A pinned captioner file is loaded from its catalog location, so a
        // re-import ("reinstall the stack") must be able to repair a copy
        // that was tampered with or deleted there -- not just report the
        // row it matched.
        let model = match pinned_file {
            Some(file) => {
                let dest = store_root.join(kind.store_subdir()).join(file);
                // First: a stale old-revision row may hold `dest`, which the
                // repair re-points this row to (`models.file_path` is unique).
                prune_pinned_folder(db, store_root, kind).await?;
                repair_pinned_copy(db, existing, &source, &dest, &sha256, req.keep_original).await?
            }
            None => existing,
        };
        return Ok(ImportOutcome {
            model,
            already_present: true,
        });
    }

    let name = gguf
        .as_ref()
        .and_then(|g| g.name.clone())
        .or_else(|| file_stem(&source))
        .unwrap_or_else(|| "model".to_string());

    let dest = match pinned_file {
        Some(file) => store_root.join(kind.store_subdir()).join(file),
        None => unique_destination(store_root, kind, &name, &sha256, &source),
    };
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| CoreError::Config(format!("create {}: {e}", parent.display())))?;
    }

    let is_pinned = pinned_file.is_some();
    if is_pinned {
        // Before the insert: `models.file_path` is unique, and a file of an
        // earlier catalog revision may still hold this very path.
        prune_pinned_folder(db, store_root, kind).await?;
    }
    let (src, dst, keep) = (source.clone(), dest.clone(), req.keep_original);
    tokio::task::spawn_blocking(move || {
        if is_pinned {
            // Same rule as the repair path: never write through a link.
            remove_link_at(&dst)?;
        }
        place_file(&src, &dst, keep)
    })
    .await
    .map_err(|e| CoreError::Other(anyhow::anyhow!("copy worker panicked: {e}")))??;

    let mut new = match &gguf {
        Some(g) => gguf_new_model(g, &name, &dest, sha256.clone(), size_bytes, req.roles),
        None => media_new_model(
            kind,
            &name,
            &dest,
            &ext,
            safet.as_ref(),
            sha256.clone(),
            size_bytes,
        ),
    };
    if let Some(known) = catalog::find_by_sha256(&sha256) {
        // A verified match to the curated list: take its authoritative metadata.
        tracing::info!(catalog = known.id, "import recognized a known model");
        new.publisher = Some(known.publisher.to_string());
        new.source_revision = Some(format!("catalog:{}", known.id));
        if let Some(family) = known.family {
            new.family = Some(family.to_string());
        }
    }

    let model = db.models().insert(new).await?;
    link_for_kind(db, &model, kind, store_root).await?;
    let model = db
        .models()
        .get(&model.id)
        .await?
        .ok_or_else(|| CoreError::Db("model vanished right after import".into()))?;

    tracing::info!(id = %model.id, name = %model.name, kind = kind.as_str(), path = %model.file_path, "model imported");
    Ok(ImportOutcome {
        model,
        already_present: false,
    })
}

/// Make sure the pinned file `existing` stands for really sits at `dest`
/// with the verified content `sha256` (the just-hashed `source`): when the
/// copy there is missing or no longer matches, `source` is placed there, and
/// the row is re-pointed at `dest` if it recorded another path.
async fn repair_pinned_copy(
    db: &Database,
    existing: Model,
    source: &Path,
    dest: &Path,
    sha256: &str,
    keep_original: bool,
) -> Result<Model> {
    let (src, dst, want) = (source.to_path_buf(), dest.to_path_buf(), sha256.to_string());
    tokio::task::spawn_blocking(move || -> Result<()> {
        // `symlink_metadata`: a link to a correct file elsewhere is not an
        // intact copy (the load-time check refuses links too).
        let is_regular = std::fs::symlink_metadata(&dst).is_ok_and(|m| m.file_type().is_file());
        let intact = is_regular && sha256_file(&dst).is_ok_and(|h| h.eq_ignore_ascii_case(&want));
        if intact {
            return Ok(());
        }
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| CoreError::Config(format!("create {}: {e}", parent.display())))?;
        }
        tracing::warn!(path = %dst.display(), "restoring a pinned captioner file");
        remove_link_at(&dst)?;
        place_file(&src, &dst, keep_original)
    })
    .await
    .map_err(|e| CoreError::Other(anyhow::anyhow!("repair worker panicked: {e}")))??;

    let dest_str = dest.to_string_lossy();
    if existing.file_path == dest_str {
        return Ok(existing);
    }
    db.models().set_file_path(&existing.id, &dest_str).await
}

/// Remove a symlink or junction sitting where a pinned file is about to be
/// restored -- the link itself, never its target -- so the restore can
/// never write through it. A regular file is left for `place_file` to
/// replace; a real directory is refused rather than deleted.
fn remove_link_at(dst: &Path) -> Result<()> {
    let Ok(meta) = std::fs::symlink_metadata(dst) else {
        return Ok(()); // nothing there
    };
    let kind = meta.file_type();
    if kind.is_file() {
        return Ok(());
    }
    if !kind.is_symlink() {
        return Err(CoreError::Config(format!(
            "{} is a folder, not the pinned file -- remove it and reinstall the stack",
            dst.display()
        )));
    }
    // A directory link (junction / dir symlink) is removed with remove_dir,
    // a file symlink with remove_file; neither touches the target.
    std::fs::remove_dir(dst)
        .or_else(|_| std::fs::remove_file(dst))
        .map_err(|e| CoreError::Config(format!("remove link {}: {e}", dst.display())))
}

/// After a pinned captioner file of `kind` landed (install or repair): bring
/// its store folder back to "only catalog files". An install of an earlier
/// catalog revision (Plan 8: the `microsoft/Florence-2-large` remote-code
/// snapshot) leaves files the current catalog does not list, and the
/// load-time check refuses any extra file -- so they are removed here, and
/// every library row under that folder whose content is not a current
/// catalog file of this kind is dropped (the rows of removed files and of
/// files a new download overwrote), so stale rows can never make the
/// captioner read as installed.
///
/// Only entries directly inside the exact store folder are touched: a folder
/// that resolves elsewhere (junction) is left alone, links inside it are
/// removed as links (never followed), real subfolders are left in place.
async fn prune_pinned_folder(db: &Database, store_root: &Path, kind: ModelKind) -> Result<()> {
    let root = store_root.to_path_buf();
    let in_store = tokio::task::spawn_blocking(move || prune_non_catalog_entries(&root, kind))
        .await
        .map_err(|e| CoreError::Other(anyhow::anyhow!("prune worker panicked: {e}")))??;
    if !in_store {
        return Ok(());
    }
    let dir = store_root.join(kind.store_subdir());
    for m in db.models().list().await? {
        let path = Path::new(&m.file_path);
        if path.parent() != Some(dir.as_path()) || is_current_catalog_row(kind, &m) {
            continue;
        }
        tracing::warn!(id = %m.id, path = %m.file_path, "dropping the row of a stale captioner file");
        db.models().delete(&m.id).await?;
    }
    Ok(())
}

/// The row's content is a current catalog file of `kind`, under its name.
fn is_current_catalog_row(kind: ModelKind, m: &Model) -> bool {
    let name = Path::new(&m.file_path).file_name().and_then(|n| n.to_str());
    m.sha256
        .as_deref()
        .and_then(catalog::find_by_sha256)
        .is_some_and(|known| known.kind == kind.as_str() && Some(known.file) == name)
}

/// Remove every entry of `<store>/<kind.store_subdir()>` that is not named
/// after a catalog file of `kind`. Returns `false` (and touches nothing)
/// when the folder is missing or resolves outside the store.
fn prune_non_catalog_entries(store_root: &Path, kind: ModelKind) -> Result<bool> {
    let subdir = kind.store_subdir();
    let dir = store_root.join(subdir);
    let (Ok(canonical_dir), Ok(canonical_root)) = (dir.canonicalize(), store_root.canonicalize())
    else {
        return Ok(false);
    };
    if canonical_dir != canonical_root.join(subdir) {
        tracing::warn!(dir = %dir.display(), "pinned folder resolves outside the store; not pruning");
        return Ok(false);
    }
    let keep: Vec<&str> = catalog::KNOWN_MODELS
        .iter()
        .filter(|m| m.kind == kind.as_str())
        .map(|m| m.file)
        .collect();
    let entries = std::fs::read_dir(&dir)
        .map_err(|e| CoreError::Config(format!("cannot list {}: {e}", dir.display())))?;
    for entry in entries {
        let entry = entry.map_err(|e| CoreError::Config(format!("{}: {e}", dir.display())))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if keep.contains(&name.as_str()) {
            continue;
        }
        remove_stale_entry(&entry.path())?;
    }
    Ok(true)
}

/// Delete one stale folder entry: a regular file, or a link as a link.
fn remove_stale_entry(path: &Path) -> Result<()> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| CoreError::Config(format!("{}: {e}", path.display())))?;
    let file_type = meta.file_type();
    if file_type.is_file() {
        tracing::warn!(path = %path.display(), "removing a file that is not in the captioner catalog");
        std::fs::remove_file(path)
            .map_err(|e| CoreError::Config(format!("remove {}: {e}", path.display())))
    } else if file_type.is_symlink() {
        remove_link_at(path)
    } else {
        tracing::warn!(path = %path.display(), "leaving a subfolder in a captioner folder");
        Ok(())
    }
}

/// Extensions of a captioner snapshot directory that can steer what gets
/// loaded: any `.json` config can carry an `auto_map` that would point
/// `trust_remote_code` at an arbitrary Hub repo's Python. Neither captioner
/// loads remote code, but their configs are gated so no `auto_map` can ever
/// be slipped in.
fn is_code_bearing(kind: ModelKind, ext: &str) -> bool {
    matches!(kind, ModelKind::Florence2Engine | ModelKind::QwenVlEngine)
        && ext.eq_ignore_ascii_case("json")
}

/// For the Florence-2 / Qwen2.5-VL directory kinds: the catalog file name
/// this content is pinned as (`Some`), so the destination is named after the
/// catalog entry rather than whatever the source was called -- a pinned
/// `generation_config.json` renamed to `config.json` can never overwrite the
/// real sibling. **Any** file that is not a pinned catalog
/// entry of this exact kind is refused -- code-bearing files because they
/// could run unreviewed code, weights and tokenizer data because the folder
/// is loaded as a whole and would only fail the load-time
/// `model::integrity` check later. `None` for every other kind.
fn pinned_file_for(kind: ModelKind, ext: &str, sha256: &str) -> Result<Option<&'static str>> {
    if !matches!(kind, ModelKind::Florence2Engine | ModelKind::QwenVlEngine) {
        return Ok(None);
    }
    let pinned = catalog::find_by_sha256(sha256)
        .filter(|known| known.kind == kind.as_str())
        .map(|known| known.file);
    if pinned.is_none() {
        let why = if is_code_bearing(kind, ext) {
            "an unreviewed config could steer what the sidecar loads"
        } else {
            "the snapshot folder may only hold the pinned files, or it will not load"
        };
        return Err(CoreError::Config(format!(
            "this .{ext} file is not one of the pinned catalog files for a {} ({why}) — \
             refusing to import it",
            kind.as_str()
        )));
    }
    Ok(pinned)
}

/// The requested (or inferred) kind, validated against the file's extension.
fn resolve_kind(hint: Option<&str>, ext: &str) -> Result<ModelKind> {
    let kind = match hint.map(str::trim).filter(|s| !s.is_empty()) {
        Some(h) => ModelKind::from_hint(h)
            .ok_or_else(|| CoreError::Config(format!("unknown model type {h:?}")))?,
        None => ModelKind::default_for_ext(ext).ok_or_else(|| {
            CoreError::Config(if matches!(ext, "ckpt" | "bin" | "pt" | "pth") {
                format!(
                    ".{ext} is a Pickle format (can execute code on load) — convert to \
                     .safetensors first"
                )
            } else {
                "only .gguf and .safetensors files are supported".into()
            })
        })?,
    };
    if !kind.accepts_ext(ext) {
        return Err(CoreError::Config(format!(
            "a {} cannot be a .{ext} file",
            kind.as_str()
        )));
    }
    Ok(kind)
}

fn gguf_new_model(
    gguf: &super::GgufInfo,
    name: &str,
    dest: &Path,
    sha256: String,
    size_bytes: u64,
    roles: Vec<String>,
) -> NewModel {
    let dims = ModelDims {
        size_bytes,
        ctx_max: gguf.context_length.and_then(|v| u32::try_from(v).ok()),
        param_count: gguf.parameter_count,
        n_layers: gguf.block_count.and_then(|v| u32::try_from(v).ok()),
        n_embd: gguf.embedding_length.and_then(|v| u32::try_from(v).ok()),
        n_heads: gguf.head_count.and_then(|v| u32::try_from(v).ok()),
        n_kv_heads: gguf.head_count_kv.and_then(|v| u32::try_from(v).ok()),
    };
    // Estimate for the context a chat actually runs at, not the trained maximum.
    let estimate = compat::estimate(&dims, compat::effective_ctx(dims.ctx_max));
    NewModel {
        name: name.to_string(),
        family: gguf.architecture.clone(),
        format: "gguf".to_string(),
        quant: gguf.quantization.clone(),
        arch: gguf.architecture.clone(),
        param_count: gguf.parameter_count.and_then(|v| i64::try_from(v).ok()),
        file_path: dest.to_string_lossy().into_owned(),
        sha256: Some(sha256),
        size_bytes: i64::try_from(size_bytes).unwrap_or(i64::MAX),
        ctx_max: gguf.context_length.and_then(|v| i64::try_from(v).ok()),
        vram_estimate_mb: i64::try_from(estimate.total_mb).ok(),
        source: "manual".to_string(),
        n_layers: dims.n_layers.map(i64::from),
        n_embd: dims.n_embd.map(i64::from),
        n_heads: dims.n_heads.map(i64::from),
        n_kv_heads: dims.n_kv_heads.map(i64::from),
        roles,
        ..NewModel::default()
    }
}

/// A `.safetensors` / `.gguf` image or video model. The family still comes from
/// the file name (safetensors headers rarely say "flux"); the `.safetensors`
/// header, when readable, fills in the parameter count and weight precision and
/// firms up the VRAM estimate. The role comes from the typed [`ModelKind`] so
/// `Auto` selection can find it.
fn media_new_model(
    kind: ModelKind,
    name: &str,
    dest: &Path,
    ext: &str,
    safet: Option<&SafetensorsInfo>,
    sha256: String,
    size_bytes: u64,
) -> NewModel {
    let family = media_family(name);
    // The headroom (sampler activations + VAE decode + compute buffers) is a
    // cost the *base* model incurs while it drives a render -- a VAE/text-
    // encoder/LoRA companion doesn't carry it, and adding it there inflated a
    // 235 MB CLIP-L encoder's estimate to ~2.8 GB.
    let is_base_model = matches!(
        kind,
        ModelKind::Checkpoint | ModelKind::DiffusionModel | ModelKind::VideoModel
    );
    let headroom_mb = if is_base_model {
        media_headroom_mb(family.as_deref())
    } else {
        0
    };
    let size_mb = i64::try_from(size_bytes / MIB).unwrap_or(i64::MAX);
    let arch = safet
        .and_then(|s| s.metadata.get("modelspec.architecture").cloned())
        .or_else(|| safet.and_then(|s| s.metadata.get("architecture").cloned()));
    NewModel {
        name: name.to_string(),
        family,
        format: ext.to_string(),
        quant: safet.and_then(|s| s.precision.clone()),
        arch,
        param_count: safet
            .and_then(|s| s.parameter_count)
            .and_then(|n| i64::try_from(n).ok()),
        file_path: dest.to_string_lossy().into_owned(),
        sha256: Some(sha256),
        size_bytes: i64::try_from(size_bytes).unwrap_or(i64::MAX),
        vram_estimate_mb: Some(size_mb.saturating_add(headroom_mb)),
        source: "manual".to_string(),
        roles: kind
            .default_role()
            .map(str::to_string)
            .into_iter()
            .collect(),
        ..NewModel::default()
    }
}

/// Guess the diffusion / video family from a model's file name. Flux / SD3 / Wan
/// / LTX carry a large T5/umt5 encoder — see [`media_headroom_mb`].
fn media_family(name: &str) -> Option<String> {
    let n = name.to_ascii_lowercase();
    let f = if n.contains("flux") {
        "flux"
    } else if n.contains("sd3") || n.contains("sd35") {
        "sd3"
    } else if n.contains("wan") {
        "wan"
    } else if n.contains("ltx") {
        "ltx"
    } else if n.contains("xl") {
        "sdxl"
    } else {
        return None;
    };
    Some(f.to_string())
}

/// Record which runtime can reach the freshly-imported model, and how (ADR-007).
/// A no-op for a kind no runtime scans itself (voice files: the Python
/// sidecar is handed `file_path` directly, never a folder to search).
async fn link_for_kind(
    db: &Database,
    model: &Model,
    kind: ModelKind,
    store_root: &Path,
) -> Result<()> {
    if kind.is_llm() {
        // llama-server takes `-m <absolute path>`.
        db.models()
            .link_runtime(&model.id, "llamacpp", "passthrough", &model.file_path)
            .await
    } else if kind.comfy_folder().is_some() {
        // ComfyUI is pointed at the *directory* via extra_model_paths.yaml (3.3).
        let dir = store_root.join(kind.store_subdir());
        db.models()
            .link_runtime(&model.id, "comfyui", "extra_path", &dir.to_string_lossy())
            .await
    } else {
        Ok(())
    }
}

fn file_stem(path: &Path) -> Option<String> {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(str::to_string)
}

pub(super) fn sha256_file(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path)
        .map_err(|e| CoreError::Config(format!("open {}: {e}", path.display())))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; MIB as usize];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| CoreError::Config(format!("read: {e}")))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

/// Where the file lands in the store. Chat models get a per-model slug directory
/// (`<store>/llm/<slug>/<file>`); image models sit flat in their typed folder
/// (`<store>/image/checkpoints/<file>`) to match ComfyUI's own layout. A name
/// clash is broken with an 8-char hash.
///
/// Dia's two directory-shaped kinds, the WD tagger's `model.onnx` +
/// `selected_tags.csv` pair, and the Florence-2 / Qwen2.5-VL snapshot
/// directories are the exception: they always keep their exact
/// original filename with no hash-suffix, even on a "collision" (see
/// [`unique_destination`]'s doc below for why that's actually safe).
fn unique_destination(
    store_root: &Path,
    kind: ModelKind,
    name: &str,
    sha256: &str,
    source: &Path,
) -> PathBuf {
    let filename = source
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_else(|| "model.bin".to_string());
    let hash8 = &sha256[..8.min(sha256.len())];
    let type_dir = store_root.join(kind.store_subdir());

    if kind.is_llm() {
        let by_slug = type_dir.join(slugify(name));
        let candidate = by_slug.join(&filename);
        return if candidate.exists() {
            type_dir
                .join(format!("{}-{hash8}", slugify(name)))
                .join(&filename)
        } else {
            candidate
        };
    }

    // `DiaForConditionalGeneration::from_pretrained` (and `AutoProcessor` for
    // the codec) read a *directory* of siblings by their real Hugging Face
    // filenames -- renaming one to `config-a1b2c3d4.json` on a "collision"
    // would just make the directory unloadable. The WD tagger's Python
    // sidecar (`vision.tag_frame`) is the same shape: it opens `model.onnx`
    // and `selected_tags.csv` by their fixed names in one directory, so a
    // hash-suffixed `model-a1b2c3d4.onnx` from a re-import would silently
    // strand the sidecar with no model to find. There is no real collision
    // to avoid here: each kind gets its own fixed subdirectory
    // (`ModelKind::store_subdir`), so nothing else's file ever lands next to
    // it under the same name. A leftover file already at the destination (a
    // stale partial import that never reached the DB insert below) is
    // deliberately overwritten by `place_file`, not renamed around.
    if matches!(
        kind,
        ModelKind::DiaEngine
            | ModelKind::DiaCodec
            | ModelKind::WdTagger
            | ModelKind::Florence2Engine
            | ModelKind::QwenVlEngine
    ) {
        return type_dir.join(&filename);
    }

    let candidate = type_dir.join(&filename);
    if !candidate.exists() {
        return candidate;
    }
    let (stem, dot_ext) = filename
        .rsplit_once('.')
        .map_or((filename.as_str(), String::new()), |(s, e)| {
            (s, format!(".{e}"))
        });
    type_dir.join(format!("{stem}-{hash8}{dot_ext}"))
}

fn place_file(src: &Path, dst: &Path, keep_original: bool) -> Result<()> {
    if !keep_original {
        match std::fs::rename(src, dst) {
            Ok(()) => return Ok(()),
            // Cross-volume move: fall through to copy + delete.
            Err(e)
                if e.raw_os_error() == Some(17)
                    || e.kind() == std::io::ErrorKind::CrossesDevices => {}
            Err(e) => return Err(CoreError::Config(format!("move into store: {e}"))),
        }
    }
    std::fs::copy(src, dst).map_err(|e| CoreError::Config(format!("copy into store: {e}")))?;
    if !keep_original {
        let _ = std::fs::remove_file(src);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
