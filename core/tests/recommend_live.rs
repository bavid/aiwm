//! What the suggestions really look like: the full search against the real
//! Hugging Face Hub, for a 16 GB card. Ignored by default (network); run with
//! `cargo test -p aiwm-core --test recommend_live -- --ignored --nocapture`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use aiwm_core::compat::FitVerdict;
use aiwm_core::recommend::{self, MediaKind};
use aiwm_core::registry::{HuggingFaceSource, Registry};
use aiwm_core::upgrade::Reasoner;
use async_trait::async_trait;

const CARD_MB: u64 = 16_376;

/// No model loaded → the objective order, which is what is checked here.
struct NoReasoner;
#[async_trait]
impl Reasoner for NoReasoner {
    async fn think(&self, _p: &str, _m: i32) -> aiwm_core::Result<String> {
        Ok("[]".into())
    }
}

#[tokio::test]
#[ignore = "talks to huggingface.co"]
async fn every_live_suggestion_fits_a_16_gb_card() {
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new(
        Box::new(HuggingFaceSource::new().unwrap()),
        dir.path().to_path_buf(),
        Arc::new(AtomicBool::new(false)),
    );
    for (query, kind) in [
        ("best local coding model", MediaKind::Coding),
        ("uncensored roleplay", MediaKind::Chat),
        ("gutes Modell für Deutsch", MediaKind::Chat),
        ("realistic photo", MediaKind::Image),
        ("anime", MediaKind::Image),
        ("best model", MediaKind::Video),
        ("pixel art", MediaKind::Lora),
    ] {
        let started = std::time::Instant::now();
        let report = recommend::run(&registry, &NoReasoner, query, kind, CARD_MB)
            .await
            .unwrap();
        println!(
            "\n== {query} ({kind:?}) in {:.1}s",
            started.elapsed().as_secs_f32()
        );
        for c in &report.candidates {
            println!(
                "  {:>6} MB  {}  [{}]  {}",
                c.file.vram_mb.unwrap_or(0),
                c.id,
                c.file.family.unwrap_or("-"),
                c.file.path
            );
            assert!(!matches!(c.fit, FitVerdict::Red { .. }), "{}", c.id);
            assert!(c.file.vram_mb.unwrap_or(0) <= CARD_MB);
        }
        assert!(!report.candidates.is_empty(), "{query}: {}", report.note);
    }
}
