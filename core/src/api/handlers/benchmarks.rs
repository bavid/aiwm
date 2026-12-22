//! Benchmarks and the "is there something better?" check.

use crate::api::dto::BenchmarkOptionsDto;
use crate::db::Benchmark;
use crate::db::Job;
use crate::db::NewJob;
use crate::App;
use crate::CoreError;
use crate::Result;

/// The most recent benchmark for every model that has one — the Model Library
/// score column polls this and joins by `model_id`.
pub async fn latest_benchmarks(app: &App) -> Result<Vec<Benchmark>> {
    app.db.benchmarks().latest_all().await
}

/// Every benchmark run for one model, newest first.
pub async fn model_benchmarks(app: &App, model_id: &str) -> Result<Vec<Benchmark>> {
    app.db.benchmarks().list_for(model_id).await
}

/// The built-in, versioned benchmark suites a run may name — the Benchmark
/// tab's picker. Static data; no store access.
pub fn bench_suites() -> &'static [crate::bench::suites::Suite] {
    crate::bench::suites::all()
}

/// Default rows for [`benchmark_history`] when the caller names no `limit`.
const DEFAULT_HISTORY_LIMIT: i64 = 50;

/// Upper bound for [`benchmark_history`], below the store's own `500` — the
/// Benchmark tab compares a screenful, it never needs the whole table.
const MAX_HISTORY_LIMIT: i64 = 200;

/// A suite id the caller supplied, checked against the built-in catalogue.
/// `None`/blank means "no suite", which is a valid ask everywhere here.
fn known_suite(id: Option<&str>) -> Result<Option<&'static str>> {
    let Some(id) = id.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    crate::bench::suites::find(id)
        .map(|s| Some(s.id))
        .ok_or_else(|| CoreError::Config(format!("unknown benchmark suite \"{id}\"")))
}

/// Benchmarks across all models, newest first — the Benchmark tab's history.
/// An unknown `suite` is a refusal rather than an empty list: silently showing
/// nothing would read as "this model was never tested".
pub async fn benchmark_history(
    app: &App,
    suite: Option<&str>,
    limit: Option<i64>,
) -> Result<Vec<Benchmark>> {
    let suite = known_suite(suite)?;
    let limit = limit
        .unwrap_or(DEFAULT_HISTORY_LIMIT)
        .clamp(1, MAX_HISTORY_LIMIT);
    app.db.benchmarks().list_all(suite, limit).await
}

/// Queue a "Test model" job for a local GGUF model. It goes through the
/// scheduler like a chat job (load / evict / run), then [`crate::bench`]
/// records a `benchmarks` row.
///
/// `opts` is what the Benchmark tab adds on top of the Model Library's plain
/// button: a suite to run instead of the single default prompt, and how many
/// passes per prompt. Omitting both is the original quick test, byte for byte.
pub async fn benchmark_model(app: &App, model_id: &str, opts: BenchmarkOptionsDto) -> Result<Job> {
    let model = app
        .db
        .models()
        .get(model_id)
        .await?
        .ok_or_else(|| CoreError::Config(format!("model {model_id} is not in the library")))?;
    if model.format != "gguf" {
        return Err(CoreError::Config(
            "benchmarking is llama.cpp / GGUF models only for now".into(),
        ));
    }
    let suite = known_suite(opts.suite.as_deref())?;
    let ctx = crate::compat::effective_ctx(model.ctx_max.and_then(|v| u32::try_from(v).ok()));
    let vram = crate::compat::estimate(&model.vram_dims(), ctx).total_mb;
    let mut new = NewJob::new("bench").on("llamacpp", &model.id, vram);
    // Only written when asked for — a plain quick test keeps the exact params
    // it had before suites existed. `runs` goes through unvalidated on purpose:
    // `BenchRequest::from_params` clamps it to `1..=10`.
    if let Some(suite) = suite {
        new.params["suite"] = suite.into();
    }
    if let Some(runs) = opts.runs {
        new.params["runs"] = runs.into();
    }
    app.jobs.submit(new).await
}

/// Queue an "is there something better?" job for one installed model. It reasons
/// with an `Auto`-picked chat/coding model and queries Hugging Face — refused in
/// offline mode. The result (an [`crate::UpgradeReport`]) lands in `jobs.result`.
pub async fn upgrade_check(app: &App, model_id: &str) -> Result<Job> {
    if app.offline() {
        return Err(CoreError::Config(
            "offline mode is on — the upgrade check needs Hugging Face".into(),
        ));
    }
    if app.db.models().get(model_id).await?.is_none() {
        return Err(CoreError::Config(format!(
            "model {model_id} is not in the library"
        )));
    }
    let mut new = NewJob::new("upgrade_check");
    new.params = serde_json::json!({ "target_model_id": model_id });
    app.jobs.submit(new).await
}
