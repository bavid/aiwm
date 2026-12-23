//! `HuggingFaceSource` + `Registry` driven against `aiwm-fake-hfhub`: a real
//! child process, real loopback HTTP, real JSON parsing.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{BufRead, BufReader};
use std::net::{Ipv4Addr, SocketAddr};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use aiwm_core::registry::{Gated, RemoteFormat};
use aiwm_core::{
    ApiServer, AppPaths, Freshness, HuggingFaceSource, ModelSource, Registry, SearchQuery,
    SearchSort,
};

/// The fixture process + the base URL it bound.
struct FakeHub {
    child: Child,
    base: String,
}

impl Drop for FakeHub {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start_fake_hub() -> FakeHub {
    let mut child = Command::new(env!("CARGO_BIN_EXE_aiwm-fake-hfhub"))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn aiwm-fake-hfhub");

    let stdout = child.stdout.take().unwrap();
    let mut line = String::new();
    BufReader::new(stdout)
        .read_line(&mut line)
        .expect("fixture should announce its address");
    let addr = line
        .rsplit("listening on ")
        .next()
        .unwrap()
        .trim()
        .to_string();
    assert!(!addr.is_empty(), "no address in {line:?}");
    FakeHub {
        child,
        base: format!("http://{addr}"),
    }
}

fn source(base: &str) -> HuggingFaceSource {
    HuggingFaceSource::with_base_url(base).unwrap()
}

#[tokio::test]
async fn search_parses_the_expanded_hub_fields() {
    let hub = start_fake_hub();
    let src = source(&hub.base);

    let hits = src
        .search(&SearchQuery {
            text: Some("coder".into()),
            gguf_only: true,
            sort: SearchSort::Downloads,
            limit: 10,
            ..SearchQuery::default()
        })
        .await
        .unwrap();

    assert_eq!(hits.len(), 1, "the gguf filter drops the base repo");
    let m = &hits[0];
    assert_eq!(m.id, "Qwen/Qwen2.5-Coder-7B-Instruct-GGUF");
    assert_eq!(m.downloads, 1_780_676, "downloadsAllTime wins");
    assert_eq!(m.param_count, Some(7_615_616_512));
    assert_eq!(m.ctx_max, Some(131_072));
    assert_eq!(m.arch.as_deref(), Some("qwen2"));
    assert_eq!(m.license.as_deref(), Some("apache-2.0"));
    assert_eq!(
        m.base_model.as_deref(),
        Some("Qwen/Qwen2.5-Coder-7B-Instruct")
    );
    assert_eq!(m.format, RemoteFormat::Gguf);
    assert_eq!(m.gated, Gated::No);
    // The Hub answers only what `expand[]` names, so each of these has to be
    // asked for. Without them every repo read as `format: other`, no likes.
    assert_eq!(m.likes, 436);
    assert_eq!(m.pipeline_tag.as_deref(), Some("text-generation"));
    assert_eq!(m.library_name.as_deref(), Some("transformers"));
    assert!(m.tags.iter().any(|t| t == "gguf"), "{:?}", m.tags);
}

#[tokio::test]
async fn search_can_be_limited_to_one_task_and_one_tag() {
    let hub = start_fake_hub();
    let src = source(&hub.base);
    let query = |task: &str, tag: &str| SearchQuery {
        pipeline_tag: Some(task.into()),
        tag: Some(tag.into()),
        limit: 10,
        ..SearchQuery::default()
    };

    let hits = src.search(&query("text-generation", "safetensors")).await;
    let ids: Vec<String> = hits.unwrap().into_iter().map(|m| m.id).collect();
    assert_eq!(ids, ["Qwen/Qwen2.5-Coder-7B-Instruct"]);
    let none = src.search(&query("text-to-image", "safetensors")).await;
    assert!(none.unwrap().is_empty());
}

#[tokio::test]
async fn search_by_base_model_finds_the_quant_re_uploads() {
    let hub = start_fake_hub();
    let src = source(&hub.base);

    let hits = src
        .search(&SearchQuery {
            base_model: Some("Qwen/Qwen2.5-Coder-7B-Instruct".into()),
            limit: 10,
            ..SearchQuery::default()
        })
        .await
        .unwrap();

    let ids: Vec<_> = hits.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["Qwen/Qwen2.5-Coder-7B-Instruct-GGUF"]);
}

#[tokio::test]
async fn details_lists_files_with_the_sha256_from_lfs_oid() {
    let hub = start_fake_hub();
    let src = source(&hub.base);

    let d = src
        .details("Qwen/Qwen2.5-Coder-7B-Instruct-GGUF")
        .await
        .unwrap();

    assert_eq!(d.model.param_count, Some(7_615_616_512));
    assert_eq!(d.model.format, RemoteFormat::Gguf);
    assert_eq!(d.revision, "abc123", "pinned to the commit, not `main`");
    let gguf = d
        .files
        .iter()
        .find(|f| f.path.ends_with("q4_k_m.gguf"))
        .unwrap();
    assert_eq!(
        gguf.sha256.as_deref(),
        Some("509287f78cb4d4cf6b3843734733b914b2c158e43e22a7f4bf5e963800894d3c")
    );
    assert_eq!(gguf.quant.as_deref(), Some("Q4_K_M"));
    assert_eq!(gguf.size, 4_683_073_536);

    let shard = d.files.iter().find(|f| f.shard.is_some()).unwrap();
    assert_eq!(shard.shard, Some((1, 2)));
    assert_eq!(shard.quant.as_deref(), Some("Q8_0"));
    assert_eq!(shard.sha256.as_deref().map(str::len), Some(64));

    // The README has no LFS pointer → listed, no hash.
    let readme = d.files.iter().find(|f| f.path == "README.md").unwrap();
    assert_eq!(readme.sha256, None);
}

#[tokio::test]
async fn the_registry_serves_the_cache_when_offline() {
    let hub = start_fake_hub();
    let cache_dir = tempfile::tempdir().unwrap();
    let offline = Arc::new(AtomicBool::new(false));
    let reg = Registry::new(
        Box::new(source(&hub.base)),
        cache_dir.path().to_path_buf(),
        offline.clone(),
    );
    let q = SearchQuery {
        text: Some("coder".into()),
        limit: 10,
        ..SearchQuery::default()
    };

    let live = reg.search(&q).await.unwrap();
    assert_eq!(live.freshness, Freshness::Live);

    // Kill the fixture, go offline: the same query still answers, from disk.
    drop(hub);
    offline.store(true, std::sync::atomic::Ordering::Relaxed);
    let cached = reg.search(&q).await.unwrap();
    assert!(matches!(cached.freshness, Freshness::Offline { .. }));
    assert_eq!(cached.data[0].id, "Qwen/Qwen2.5-Coder-7B-Instruct-GGUF");

    // An uncached query offline is a clean refusal.
    let other = SearchQuery {
        text: Some("never-searched".into()),
        ..SearchQuery::default()
    };
    assert!(reg.search(&other).await.is_err());
}

/// Hits the real Hub. `cargo test -p aiwm-core --test registry -- --ignored`
/// to calibrate the parser against live data.
#[tokio::test]
#[ignore = "network — real huggingface.co"]
async fn real_hub_search_and_details() {
    let src = HuggingFaceSource::new().unwrap();
    let hits = src
        .search(&SearchQuery {
            text: Some("Qwen2.5-Coder-7B-Instruct-GGUF".into()),
            gguf_only: true,
            limit: 3,
            ..SearchQuery::default()
        })
        .await
        .unwrap();
    assert!(!hits.is_empty());
    let first = &hits[0];
    assert!(
        first.param_count.is_some(),
        "expand[]=gguf should populate params"
    );

    let d = src.details(&first.id).await.unwrap();
    assert!(
        d.files.iter().any(|f| f.sha256.is_some()),
        "at least one file must carry an lfs.oid sha256"
    );
}

#[tokio::test]
async fn a_dead_source_falls_back_to_a_stale_cache() {
    let hub = start_fake_hub();
    let cache_dir = tempfile::tempdir().unwrap();
    let reg = Registry::new(
        Box::new(source(&hub.base)),
        cache_dir.path().to_path_buf(),
        Arc::new(AtomicBool::new(false)),
    );
    let q = SearchQuery::default();

    reg.search(&q).await.unwrap(); // seed
    drop(hub); // the source is now unreachable, but we are not "offline"

    tokio::time::sleep(Duration::from_millis(50)).await;
    let stale = reg.search(&q).await.unwrap();
    assert!(matches!(stale.freshness, Freshness::Stale { .. }));
}

/// `GET /registry/search` + `GET /registry/models/{id}` over the real loopback
/// HTTP server, with the app's registry pointed at the fixture (6.2).
#[tokio::test]
async fn discovery_endpoints_over_http() {
    let hub = start_fake_hub();
    let data = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let reg = Registry::new(
        Box::new(source(&hub.base)),
        cache.path().to_path_buf(),
        Arc::new(AtomicBool::new(false)),
    );
    let app = Arc::new(
        aiwm_core::App::load(AppPaths::rooted(data.path()))
            .await
            .unwrap()
            .with_registry(reg),
    );
    let server = ApiServer::bind(app, SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .await
        .unwrap();
    let base = format!("http://{}", server.addr);

    // Search: the gguf filter narrows to the one quant repo; freshness = live.
    let search: serde_json::Value =
        reqwest::get(format!("{base}/registry/search?q=coder&gguf=true"))
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(search["freshness"]["kind"], "live");
    let hits = search["data"].as_array().unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["id"], "Qwen/Qwen2.5-Coder-7B-Instruct-GGUF");
    assert_eq!(hits[0]["param_count"], 7_615_616_512_u64);

    // Details: files carry the browser link, a sha256 from lfs.oid, and a fit.
    let details: serde_json::Value = reqwest::get(format!(
        "{base}/registry/models/Qwen/Qwen2.5-Coder-7B-Instruct-GGUF"
    ))
    .await
    .unwrap()
    .json()
    .await
    .unwrap();
    assert_eq!(details["id"], "Qwen/Qwen2.5-Coder-7B-Instruct-GGUF");
    let files = details["files"].as_array().unwrap();
    let gguf = files
        .iter()
        .find(|f| f["path"].as_str().unwrap().ends_with("q4_k_m.gguf"))
        .unwrap();
    let url = gguf["download_url"].as_str().unwrap();
    assert!(
        url.starts_with("https://huggingface.co/Qwen/Qwen2.5-Coder-7B-Instruct-GGUF/resolve/"),
        "{url}"
    );
    assert!(
        url.ends_with("/qwen2.5-coder-7b-instruct-q4_k_m.gguf"),
        "{url}"
    );
    assert_eq!(gguf["sha256"].as_str().unwrap().len(), 64);
    assert!(gguf["vram_estimate_mb"].as_u64().unwrap() > 4_000);
    // A ~4.4 GB Q4_K_M is never "red" on a real budget (16 GB card here).
    let level = gguf["fit"]["level"].as_str().unwrap();
    assert!(level == "green" || level == "yellow", "{level}");

    // A non-weight file has no estimate and an unknown fit.
    let readme = files.iter().find(|f| f["path"] == "README.md").unwrap();
    assert!(readme["vram_estimate_mb"].is_null());
    assert_eq!(readme["fit"]["level"], "unknown");
}
