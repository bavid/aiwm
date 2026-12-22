//! Finding models on Hugging Face and Civitai.

use super::access::write_token_file;
use super::models::fit_inputs;
use crate::api::dto::CivitaiSearchDto;
use crate::api::dto::RegistryDetailsDto;
use crate::api::dto::RegistryFileDto;
use crate::api::dto::RegistrySearchDto;
use crate::compat::FitVerdict;
use crate::registry::Fetched;
use crate::registry::RemoteFile;
use crate::registry::RemoteFormat;
use crate::registry::RemoteModel;
use crate::App;
use crate::Result;

/// `GET /registry/search` — the "Discover" panel's Hugging Face source.
/// `Fetched.freshness` tells the UI whether this is `live`, a `stale` cache
/// (the Hub was unreachable) or an `offline` cache.
pub async fn registry_search(
    app: &App,
    params: RegistrySearchDto,
) -> Result<Fetched<Vec<RemoteModel>>> {
    app.registry.search(&params.into_query()).await
}

/// `GET /registry/models/{id}` — one repo, with every file enriched with the
/// browser link and a VRAM fit verdict against the current budget + free RAM.
pub async fn registry_details(app: &App, id: &str) -> Result<RegistryDetailsDto> {
    let fetched = app.registry.details(id).await?;
    let (budget_mb, free_ram_mb) = fit_inputs(app);
    let d = fetched.data;
    let files = d
        .files
        .iter()
        .map(|f| enrich_hf_file(id, &d.revision, &d.model, f, budget_mb, free_ram_mb))
        .collect();
    Ok(RegistryDetailsDto {
        model: d.model,
        revision: d.revision,
        files,
        freshness: fetched.freshness,
    })
}

/// The registry health line for the Civitai source (Diagnostics).
pub fn civitai_status(app: &App) -> crate::registry::RegistryStatus {
    app.civitai_registry.status()
}

/// Write (or clear, when blank) the Civitai API key. Takes effect on the next
/// restart. Same machine-local-file treatment as [`set_hf_token`] — never in
/// a backup. Only needed for gated/early-access Civitai content; anonymous
/// browsing works without one.
pub fn set_civitai_token(app: &App, token: &str) -> Result<()> {
    write_token_file(&app.paths.civitai_token_file(), token)
}

/// `GET /civitai/search` — the "Discover" panel's Civitai source, for
/// image/video checkpoints and LoRAs. Defaults to excluding NSFW results
/// (`CivitaiSearchDto::nsfw` defaults `false`) — the caller must opt in.
pub async fn civitai_search(
    app: &App,
    params: CivitaiSearchDto,
) -> Result<Fetched<Vec<RemoteModel>>> {
    app.civitai_registry.search(&params.into_query()).await
}

/// `GET /civitai/models/{id}` — one Civitai model's primary version, with
/// every file enriched with a VRAM fit verdict *and* Civitai's own
/// pickle/virus-scan verdicts (surfaced verbatim, never hidden — see
/// `registry::civitai`'s module doc for why that is informational only and
/// never a substitute for AIWM's own import-time Pickle guard).
pub async fn civitai_details(app: &App, id: &str) -> Result<RegistryDetailsDto> {
    let fetched = app.civitai_registry.details(id).await?;
    let (budget_mb, free_ram_mb) = fit_inputs(app);
    let d = fetched.data;
    let files = d
        .files
        .iter()
        .map(|f| enrich_civitai_file(&d.model, f, budget_mb, free_ram_mb))
        .collect();
    Ok(RegistryDetailsDto {
        model: d.model,
        revision: d.revision,
        files,
        freshness: fetched.freshness,
    })
}

/// The GGUF / safetensors weight files, not `README.md` / `config.json`. A
/// Civitai Pickle/unknown-format file never reaches here as "safetensors":
/// `registry::civitai::format_of_version` only ever reports
/// [`RemoteFormat::Safetensors`] when every real weight file in the version
/// is actually safetensors-format.
pub(super) fn is_weight_file(model: &RemoteModel, path: &str) -> bool {
    matches!(model.format, RemoteFormat::Gguf | RemoteFormat::Safetensors)
        && (path.ends_with(".gguf") || path.ends_with(".safetensors"))
}

/// VRAM estimate + fit verdict for one file — shared by every source, since
/// it depends only on the source-agnostic [`RemoteModel`] / [`RemoteFile`]
/// fields, never on how a URL is built.
fn weight_fit(
    model: &RemoteModel,
    f: &RemoteFile,
    budget_mb: u64,
    free_ram_mb: u64,
) -> (Option<u64>, FitVerdict) {
    if !is_weight_file(model, &f.path) || f.size == 0 {
        return (None, FitVerdict::Unknown);
    }
    let dims = crate::compat::ModelDims {
        size_bytes: f.size,
        ctx_max: model.ctx_max,
        param_count: model.param_count,
        ..Default::default()
    };
    let ctx = crate::compat::effective_ctx(model.ctx_max);
    (
        Some(crate::compat::estimate(&dims, ctx).total_mb),
        crate::compat::verdict(&dims, ctx, budget_mb, free_ram_mb),
    )
}

/// Hugging Face has no per-file download URL of its own — build the
/// `/resolve/<rev>/<path>` link from the repo id + revision.
fn enrich_hf_file(
    id: &str,
    revision: &str,
    model: &RemoteModel,
    f: &RemoteFile,
    budget_mb: u64,
    free_ram_mb: u64,
) -> RegistryFileDto {
    let (vram_estimate_mb, fit) = weight_fit(model, f, budget_mb, free_ram_mb);
    RegistryFileDto {
        download_url: f.download_url.clone().unwrap_or_else(|| {
            format!("https://huggingface.co/{id}/resolve/{revision}/{}", f.path)
        }),
        path: f.path.clone(),
        size_bytes: f.size,
        sha256: f.sha256.clone(),
        quant: f.quant.clone(),
        shard: f.shard.map(|(a, b)| [a, b]),
        vram_estimate_mb,
        fit,
        pickle_scan_result: f.pickle_scan_result.clone(),
        virus_scan_result: f.virus_scan_result.clone(),
    }
}

/// Civitai always hands back its own absolute `downloadUrl` per file — never
/// fall back to Hugging Face's `/resolve/` URL shape for a Civitai file (that
/// would build a broken cross-source URL out of a numeric Civitai id).
fn enrich_civitai_file(
    model: &RemoteModel,
    f: &RemoteFile,
    budget_mb: u64,
    free_ram_mb: u64,
) -> RegistryFileDto {
    let (vram_estimate_mb, fit) = weight_fit(model, f, budget_mb, free_ram_mb);
    RegistryFileDto {
        download_url: f.download_url.clone().unwrap_or_default(),
        path: f.path.clone(),
        size_bytes: f.size,
        sha256: f.sha256.clone(),
        quant: f.quant.clone(),
        shard: f.shard.map(|(a, b)| [a, b]),
        vram_estimate_mb,
        fit,
        pickle_scan_result: f.pickle_scan_result.clone(),
        virus_scan_result: f.virus_scan_result.clone(),
    }
}
