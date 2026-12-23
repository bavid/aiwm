//! Finding models on Hugging Face and Civitai.

use super::access::write_token_file;
use crate::api::dto::CivitaiSearchDto;
use crate::api::dto::RegistryDetailsDto;
use crate::api::dto::RegistryFileDto;
use crate::api::dto::RegistryHitDto;
use crate::api::dto::RegistrySearchDto;
use crate::compat::FitVerdict;
use crate::recommend::pick;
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
) -> Result<Fetched<Vec<RegistryHitDto>>> {
    let fetched = app.registry.search(&params.into_query()).await?;
    let budget_mb = app.scheduler.budget_mb();
    Ok(Fetched {
        data: fetched
            .data
            .into_iter()
            .map(|model| registry_hit(model, budget_mb))
            .collect(),
        freshness: fetched.freshness,
    })
}

/// A search hit with a first guess at whether it fits — the exact answer
/// needs the file list ([`registry_details`]).
fn registry_hit(model: RemoteModel, budget_mb: u64) -> RegistryHitDto {
    let judged = pick::judge_hit(&model, budget_mb);
    RegistryHitDto {
        vram_estimate_mb: judged.as_ref().map(|(mb, _)| *mb),
        fit: judged.map_or(FitVerdict::Unknown, |(_, fit)| fit),
        model,
    }
}

/// `GET /registry/models/{id}` — one repo, with every file enriched with the
/// browser link and a VRAM fit verdict against the card.
pub async fn registry_details(app: &App, id: &str) -> Result<RegistryDetailsDto> {
    let fetched = app.registry.details(id).await?;
    let budget_mb = app.scheduler.budget_mb();
    let d = fetched.data;
    let files = d
        .files
        .iter()
        .map(|f| enrich_hf_file(id, &d.revision, &d.model, f, budget_mb))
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
    let budget_mb = app.scheduler.budget_mb();
    let d = fetched.data;
    let files = d
        .files
        .iter()
        .map(|f| enrich_civitai_file(&d.model, f, budget_mb))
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
fn weight_fit(model: &RemoteModel, f: &RemoteFile, budget_mb: u64) -> (Option<u64>, FitVerdict) {
    if !is_weight_file(model, &f.path) || f.size == 0 {
        return (None, FitVerdict::Unknown);
    }
    let (need_mb, fit) = pick::judge(model, &f.path, f.size, budget_mb);
    (Some(need_mb), fit)
}

/// Hugging Face has no per-file download URL of its own — build the
/// `/resolve/<rev>/<path>` link from the repo id + revision.
fn enrich_hf_file(
    id: &str,
    revision: &str,
    model: &RemoteModel,
    f: &RemoteFile,
    budget_mb: u64,
) -> RegistryFileDto {
    let (vram_estimate_mb, fit) = weight_fit(model, f, budget_mb);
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
fn enrich_civitai_file(model: &RemoteModel, f: &RemoteFile, budget_mb: u64) -> RegistryFileDto {
    let (vram_estimate_mb, fit) = weight_fit(model, f, budget_mb);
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
