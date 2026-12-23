//! `core::recommend` — tag/vibe-based model discovery: "given this free-text
//! description, what should I install?"
//!
//! Sibling to [`crate::upgrade`] (Phase 6.7), reusing the same shape and the
//! same anti-hallucination discipline, but framed as a fresh suggestion from
//! a description rather than "is there something better than what I already
//! have": search Hugging Face for the words that matter ([`terms`]) → drop
//! spam → read each repo's file list and keep only those with a real file that
//! runs on this card ([`pick`]) → rank the survivors by objective signals
//! (recency, downloads/likes) → let the local LLM re-order the top few and
//! write a one-line reason each, **validating every id it returns against
//! the real candidate list** so it cannot invent a result. The LLM step is
//! best-effort: a bad answer falls back to the objective order.
//!
//! "Recommended" is never a quality claim (see `crate::upgrade`'s ADR-024 /
//! ADR-025 note) — only "matches what you described, is real, and fits."

mod check;
pub mod pick;
mod terms;

use std::collections::BTreeSet;

use futures_util::future::join_all;
use serde::Serialize;

use crate::compat::FitVerdict;
use crate::registry::{Freshness, Registry, RemoteFormat, RemoteModel, SearchQuery, SearchSort};
use crate::upgrade::{looks_like_spam, Reasoner};
use crate::{CoreError, Result};

pub(crate) use check::{fitting, Checked, Fitting};
use pick::{SuggestedFile, Want};

/// Candidates kept for the LLM prompt / the final report.
const SHORTLIST: usize = 8;
/// Per HF search call.
const SEARCH_LIMIT: u32 = 40;
/// Max tags carried into the LLM prompt per candidate — enough to signal
/// content/style without bloating a local model's context.
const PROMPT_TAGS: usize = 6;
/// Max tokens for the ranking completion.
const RANK_MAX_TOKENS: i32 = 700;

fn recommend_err(msg: impl std::fmt::Display) -> CoreError {
    CoreError::Config(format!("model recommendation: {msg}"))
}

/// What kind of model the user is asking for — drives the Hugging Face
/// search and which of a repo's files counts as the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Chat,
    Coding,
    Image,
    Video,
    Lora,
}

impl MediaKind {
    fn want(self) -> Want {
        match self {
            MediaKind::Chat | MediaKind::Coding => Want::Llm,
            MediaKind::Image => Want::Image,
            MediaKind::Video => Want::Video,
            MediaKind::Lora => Want::Lora,
        }
    }

    /// The Hub-side filters, one search each.
    fn filters(self) -> Vec<SearchQuery> {
        let task = |t: &str| SearchQuery {
            pipeline_tag: Some(t.to_string()),
            ..SearchQuery::default()
        };
        match self {
            MediaKind::Chat | MediaKind::Coding => vec![SearchQuery {
                gguf_only: true,
                ..SearchQuery::default()
            }],
            MediaKind::Image => vec![task("text-to-image")],
            MediaKind::Video => vec![task("text-to-video"), task("image-to-video")],
            MediaKind::Lora => vec![SearchQuery {
                tag: Some("lora".to_string()),
                ..SearchQuery::default()
            }],
        }
    }

    fn label(self) -> &'static str {
        match self {
            MediaKind::Chat => "a chat model",
            MediaKind::Coding => "a coding model",
            MediaKind::Image => "an image generation model",
            MediaKind::Video => "a video generation model",
            MediaKind::Lora => "a LoRA",
        }
    }
}

/// One proposed model.
#[derive(Debug, Clone, Serialize)]
pub struct RecommendCandidate {
    pub id: String,
    /// One sentence — the LLM's reason, or an objective note.
    pub why: String,
    pub downloads: i64,
    pub likes: i64,
    pub last_modified: Option<String>,
    pub param_count: Option<u64>,
    pub format: RemoteFormat,
    pub gated: bool,
    pub tags: Vec<String>,
    pub fit: FitVerdict,
    /// The file that fits — what "Download" fetches.
    pub file: SuggestedFile,
    /// The LLM put this in its ranking (vs. objective-only).
    pub llm_ranked: bool,
}

/// The search's result — written to `jobs.result` as JSON.
#[derive(Debug, Clone, Serialize)]
pub struct RecommendReport {
    pub query: String,
    pub candidates: Vec<RecommendCandidate>,
    /// How the list was ranked + the quality caveat.
    pub note: String,
    pub freshness: Freshness,
}

/// With fewer matches than this, popular models that fit fill the list up: a
/// wish such as "realistic photo" names no checkpoint, but has good answers.
const TOP_UP_BELOW: usize = 4;

/// Run the search. Only models with a file that runs on a `vram_budget_mb`
/// card come back; `0` (no card known) reports them unjudged.
pub async fn run(
    registry: &Registry,
    reasoner: &dyn Reasoner,
    query: &str,
    kind: MediaKind,
    vram_budget_mb: u64,
) -> Result<RecommendReport> {
    let query = query.trim();
    if query.is_empty() {
        return Err(recommend_err("no search text"));
    }
    let words = search_words(query, kind);
    let (pool, searched) = search_pool(registry, &words, kind).await?;
    let is_empty_search = pool.is_empty();
    let looked_at: BTreeSet<String> = pool.iter().map(|m| m.id.clone()).collect();
    let mut checked = fitting(registry, pool, kind.want(), vram_budget_mb, SHORTLIST).await;
    let mut freshness = searched.stalest(checked.freshness);
    let matched = checked.found.len();
    if matched < TOP_UP_BELOW && !words.is_empty() {
        let (mut popular, searched) = search_pool(registry, &[], kind).await?;
        popular.retain(|m| !looked_at.contains(&m.id));
        let missing = TOP_UP_BELOW - matched;
        let extra = fitting(registry, popular, kind.want(), vram_budget_mb, missing).await;
        freshness = freshness.stalest(searched).stalest(extra.freshness);
        checked.found.extend(extra.found);
        checked.unfit += extra.unfit;
        checked.unreadable += extra.unreadable;
    }
    let is_topped_up = checked.found.len() > matched;
    if checked.found.is_empty() {
        return Ok(RecommendReport {
            query: query.to_string(),
            candidates: Vec::new(),
            note: nothing_note(is_empty_search, &checked),
            freshness,
        });
    }
    let unread_hint = checked.unread_hint();
    let mut candidates: Vec<RecommendCandidate> = checked
        .found
        .into_iter()
        .map(|f| candidate(f, vram_budget_mb))
        .collect();

    // Best-effort LLM re-ranking.
    let valid: BTreeSet<String> = candidates.iter().map(|c| c.id.clone()).collect();
    let note = match reasoner
        .think(&build_prompt(query, kind, &candidates), RANK_MAX_TOKENS)
        .await
    {
        Ok(raw) => {
            let ranking = parse_recommendations(&raw, &valid);
            if ranking.is_empty() {
                objective_note()
            } else {
                apply_ranking(&mut candidates, ranking);
                "Ranked by your local model against what you described. Quality and \
                 content claims (e.g. \u{201c}uncensored\u{201d}) are the publisher's own — \
                 not locally verified."
                    .to_string()
            }
        }
        Err(e) => {
            tracing::warn!(error = %e, "model recommendation: LLM ranking failed — objective order");
            objective_note()
        }
    };

    Ok(RecommendReport {
        query: query.to_string(),
        candidates,
        note: if is_topped_up {
            format!("{} {note}{unread_hint}", topped_up_note(matched))
        } else {
            format!("{note}{unread_hint}")
        },
        freshness,
    })
}

fn topped_up_note(matched: usize) -> String {
    let found = match matched {
        0 => "Nothing that matches your words runs on your card".to_string(),
        1 => "Only 1 model matches your words and runs on your card".to_string(),
        n => format!("Only {n} models match your words and run on your card"),
    };
    format!("{found}, so popular ones that fit were added.")
}

fn objective_note() -> String {
    "Ranked by objective signals only (downloads/likes, recency) — the local \
     model did not return a usable ranking. Quality is not locally verifiable."
        .to_string()
}

/// Reorder `candidates` so the LLM's picks come first, in its order, carrying
/// its reason; the rest keep their objective order.
fn apply_ranking(candidates: &mut Vec<RecommendCandidate>, ranking: Vec<(String, String)>) {
    let mut picked: Vec<RecommendCandidate> = Vec::new();
    for (id, why) in ranking {
        if let Some(pos) = candidates.iter().position(|c| c.id == id) {
            let mut c = candidates.remove(pos);
            c.why = why;
            c.llm_ranked = true;
            picked.push(c);
        }
    }
    picked.append(candidates);
    *candidates = picked;
}

/// What to search for; a wish made of filler words only ("the best model")
/// asks for whatever is popular.
fn search_words(query: &str, kind: MediaKind) -> Vec<String> {
    let words = terms::search_words(query);
    if words.is_empty() && kind == MediaKind::Coding {
        return vec!["coder".to_string()];
    }
    words
}

/// Everything the Hub finds for `words`, spam removed, best match first.
async fn search_pool(
    registry: &Registry,
    words: &[String],
    kind: MediaKind,
) -> Result<(Vec<RemoteModel>, Freshness)> {
    let mut texts = vec![words.join(" ")];
    texts.extend(terms::single_words(words).iter().cloned());

    let queries: Vec<SearchQuery> = texts
        .iter()
        .flat_map(|text| kind.filters().into_iter().map(move |f| (text, f)))
        .flat_map(|(text, filter)| {
            [SearchSort::Trending, SearchSort::Downloads].map(|sort| SearchQuery {
                text: (!text.is_empty()).then(|| text.clone()),
                sort,
                limit: SEARCH_LIMIT,
                ..filter.clone()
            })
        })
        .collect();

    let mut freshness = Freshness::Live;
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut pool: Vec<RemoteModel> = Vec::new();
    let mut has_answer = false;
    let mut last_error = None;
    for answer in join_all(queries.iter().map(|q| registry.search(q))).await {
        let answer = match answer {
            Ok(answer) => answer,
            Err(e) => {
                tracing::warn!(error = %e, "model recommendation: one search failed");
                last_error = Some(e);
                continue;
            }
        };
        has_answer = true;
        freshness = freshness.stalest(answer.freshness);
        pool.extend(answer.data.into_iter().filter(|m| {
            !looks_like_spam(m)
                && !terms::is_unasked_adult(words, m)
                && (kind.want() != Want::Llm || pick::is_llm_repo(m))
                && seen.insert(m.id.clone())
        }));
    }
    // One refused search out of a dozen must not cost the other answers.
    if let (false, Some(e)) = (has_answer, last_error) {
        return Err(e);
    }
    pool.sort_by(|a, b| {
        terms::matches(words, b)
            .cmp(&terms::matches(words, a))
            .then(objective_score(b).total_cmp(&objective_score(a)))
    });
    Ok((pool, freshness))
}

fn candidate(f: Fitting, vram_budget_mb: u64) -> RecommendCandidate {
    let Fitting { model: m, file } = f;
    RecommendCandidate {
        why: objective_why(&m),
        fit: pick::verdict(&file, vram_budget_mb),
        file,
        id: m.id,
        downloads: m.downloads,
        likes: m.likes,
        last_modified: m.last_modified,
        param_count: m.param_count,
        format: m.format,
        gated: m.gated.is_gated(),
        tags: m.tags,
        llm_ranked: false,
    }
}

/// Why the list is empty — nothing found, nothing readable and nothing that
/// fits are three different things to do next.
fn nothing_note(is_empty_search: bool, checked: &Checked) -> String {
    if is_empty_search {
        return "Nothing on Hugging Face matched that — try one or two words, like \
                \u{201c}coder\u{201d} or \u{201c}anime\u{201d}."
            .to_string();
    }
    checked.nothing_found()
}

/// Objective ranking score — higher is better. Recency + popularity (log).
fn objective_score(m: &RemoteModel) -> f64 {
    let recency = m
        .last_modified
        .as_deref()
        .map(recency_points)
        .unwrap_or(0.0);
    let popularity =
        ((m.downloads.max(0) as f64 + 1.0).ln() * 0.6) + ((m.likes.max(0) as f64 + 1.0).ln() * 1.2);
    recency + popularity
}

fn recency_points(last_modified: &str) -> f64 {
    match last_modified.get(..4).and_then(|y| y.parse::<i64>().ok()) {
        Some(y) if y >= 2026 => 6.0,
        Some(2025) => 4.0,
        Some(2024) => 2.0,
        Some(_) => 0.5,
        None => 0.0,
    }
}

fn objective_why(m: &RemoteModel) -> String {
    let mut bits: Vec<String> = Vec::new();
    if let Some(lm) = &m.last_modified {
        if let Some(y) = lm.get(..7) {
            bits.push(format!("updated {y}"));
        }
    }
    if m.downloads > 0 {
        bits.push(format!("{} downloads", human_count(m.downloads)));
    }
    if bits.is_empty() {
        "matched your search on Hugging Face".to_string()
    } else {
        bits.join(", ")
    }
}

fn human_params(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.0}B", n as f64 / 1e9)
    } else {
        format!("{:.0}M", n as f64 / 1e6)
    }
}

fn human_count(n: i64) -> String {
    match n {
        n if n >= 1_000_000 => format!("{:.1}M", n as f64 / 1e6),
        n if n >= 1_000 => format!("{:.0}k", n as f64 / 1e3),
        n => n.to_string(),
    }
}

/// The ranking prompt. Deterministic layout so the parser has a stable
/// target; each candidate carries a few of its own Hugging Face tags so the
/// model can weigh content/style descriptors (e.g. "uncensored", "anime")
/// that plain popularity/recency say nothing about.
pub fn build_prompt(query: &str, kind: MediaKind, candidates: &[RecommendCandidate]) -> String {
    let mut p = String::new();
    p.push_str(&format!(
        "You help find {} for a local AI tool from real Hugging Face search results. \
         The user described what they want as: \"{query}\"\n\nCandidates:\n",
        kind.label()
    ));
    for c in candidates {
        let tags: Vec<&str> = c
            .tags
            .iter()
            .take(PROMPT_TAGS)
            .map(String::as_str)
            .collect();
        p.push_str(&format!(
            "- {} | {} | {} downloads | {} likes | updated {} | tags: {}{}\n",
            c.id,
            c.param_count
                .map(human_params)
                .unwrap_or_else(|| "?".into()),
            human_count(c.downloads),
            human_count(c.likes),
            c.last_modified.as_deref().unwrap_or("?"),
            if tags.is_empty() {
                "none".to_string()
            } else {
                tags.join(", ")
            },
            if c.gated {
                " | GATED (needs an HF license click-through)"
            } else {
                ""
            },
        ));
    }
    p.push_str(
        "\nPick up to 4 that best match what the user described. Reply with ONLY a \
         JSON array, no prose:\n\
         [{\"id\": \"<exact id from the list above>\", \"why\": \"<one short sentence, \
         call out anything the tags/license contradict about what was asked for>\"}]\n\
         Use only ids from the list. If none is a good match, reply [].\n",
    );
    p
}

/// Extract `[{id, why}, …]` from a completion, keeping only ids in `valid`
/// and trimming each reason. Tolerant of surrounding prose / code fences —
/// same parser shape as `crate::upgrade::parse_ranking`.
pub fn parse_recommendations(raw: &str, valid: &BTreeSet<String>) -> Vec<(String, String)> {
    let Some(start) = raw.find('[') else {
        return Vec::new();
    };
    let Some(end) = raw.rfind(']') else {
        return Vec::new();
    };
    if end <= start {
        return Vec::new();
    }
    let Ok(items) = serde_json::from_str::<Vec<serde_json::Value>>(&raw[start..=end]) else {
        return Vec::new();
    };

    let mut out: Vec<(String, String)> = Vec::new();
    let mut taken: BTreeSet<String> = BTreeSet::new();
    for item in items {
        let Some(id) = item.get("id").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let id = id.trim();
        if !valid.contains(id) || !taken.insert(id.to_string()) {
            continue;
        }
        let why = item
            .get("why")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|w| !w.is_empty())
            .map(|w| truncate(w, 200))
            .unwrap_or_else(|| "suggested by your local model".to_string());
        out.push((id.to_string(), why));
    }
    out
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    format!("{}…", cut.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{Gated, ModelSource, RemoteFile, RemoteModelDetails};
    use async_trait::async_trait;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;

    fn rm(id: &str, downloads: i64, likes: i64, tags: &[&str], updated: &str) -> RemoteModel {
        RemoteModel {
            id: id.into(),
            name: None,
            author: id.split('/').next().map(str::to_string),
            downloads,
            likes,
            trending_score: None,
            created_at: Some("2025-01-01".into()),
            last_modified: Some(updated.into()),
            pipeline_tag: Some("text-generation".into()),
            library_name: None,
            gated: Gated::No,
            license: Some("apache-2.0".into()),
            base_model: None,
            tags: tags.iter().map(|t| t.to_string()).collect(),
            param_count: Some(7_000_000_000),
            arch: Some("qwen2".into()),
            ctx_max: Some(32_768),
            precision: Some("Q4_K_M".into()),
            format: RemoteFormat::Gguf,
            nsfw: false,
            preview_image_url: None,
            previews: Vec::new(),
            allow_commercial_use: vec![],
            model_kind_hint: None,
            base_model_family: None,
        }
    }

    /// Answers each search text with its own list and every repo with one
    /// file of the scripted size.
    #[derive(Debug, Default)]
    struct ScriptedSource {
        hits: Vec<(&'static str, Vec<RemoteModel>)>,
        big: Vec<&'static str>,
        broken: Vec<&'static str>,
    }
    #[async_trait]
    impl ModelSource for ScriptedSource {
        fn id(&self) -> &'static str {
            "scripted"
        }
        async fn search(&self, q: &SearchQuery) -> Result<Vec<RemoteModel>> {
            let text = q.text.as_deref().unwrap_or("");
            Ok(self
                .hits
                .iter()
                .find(|(t, _)| *t == text)
                .map(|(_, m)| m.clone())
                .unwrap_or_default())
        }
        async fn details(&self, id: &str) -> Result<RemoteModelDetails> {
            if self.broken.contains(&id) {
                return Err(recommend_err("503"));
            }
            let model = self
                .hits
                .iter()
                .flat_map(|(_, m)| m)
                .find(|m| m.id == id)
                .cloned()
                .unwrap();
            let gib = if self.big.contains(&id) { 14 } else { 5 };
            Ok(RemoteModelDetails {
                model,
                revision: "main".into(),
                files: vec![RemoteFile {
                    path: "model-Q4_K_M.gguf".into(),
                    size: gib * 1024 * 1024 * 1024,
                    // A mirror carries the same bytes as its original.
                    sha256: Some(id.trim_end_matches("-mirror").to_string()),
                    quant: Some("Q4_K_M".into()),
                    shard: None,
                    download_url: None,
                    pickle_scan_result: None,
                    virus_scan_result: None,
                }],
                versions: Vec::new(),
            })
        }
    }

    fn registry(source: ScriptedSource) -> (Registry, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let r = Registry::new(
            Box::new(source),
            dir.path().to_path_buf(),
            Arc::new(AtomicBool::new(false)),
        )
        // What someone gets who asks for it; the registry's tests cover the
        // Business edition.
        .for_edition(crate::edition::Edition::Nsfw);
        (r, dir)
    }

    async fn ask(source: ScriptedSource, reasoner: &dyn Reasoner, q: &str) -> RecommendReport {
        let (reg, _d) = registry(source);
        run(&reg, reasoner, q, MediaKind::Chat, 16_376)
            .await
            .unwrap()
    }

    fn ids(r: &RecommendReport) -> Vec<&str> {
        r.candidates.iter().map(|c| c.id.as_str()).collect()
    }

    struct CannedReasoner(String);
    #[async_trait]
    impl Reasoner for CannedReasoner {
        async fn think(&self, _p: &str, _m: i32) -> Result<String> {
            Ok(self.0.clone())
        }
    }
    struct BrokenReasoner;
    #[async_trait]
    impl Reasoner for BrokenReasoner {
        async fn think(&self, _p: &str, _m: i32) -> Result<String> {
            Err(recommend_err("no model loaded"))
        }
    }

    #[test]
    fn parse_recommendations_keeps_only_known_ids_and_trims() {
        let valid: BTreeSet<String> = ["a/one", "b/two"].iter().map(|s| s.to_string()).collect();
        let raw = "sure!\n```json\n[{\"id\":\"a/one\",\"why\":\"matches\"},\
                   {\"id\":\"ghost/invented\",\"why\":\"no\"},\
                   {\"id\":\"b/two\",\"why\":\"\"}]\n```";
        let got = parse_recommendations(raw, &valid);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], ("a/one".into(), "matches".into()));
        assert_eq!(got[1].0, "b/two");
        assert!(!got[1].1.is_empty());
    }

    #[test]
    fn parse_recommendations_handles_junk() {
        let valid: BTreeSet<String> = ["a/one"].iter().map(|s| s.to_string()).collect();
        assert!(parse_recommendations("no json here", &valid).is_empty());
        assert!(parse_recommendations("[]", &valid).is_empty());
    }

    #[test]
    fn each_kind_asks_the_hub_for_its_own_task() {
        assert!(MediaKind::Chat.filters().iter().all(|q| q.gguf_only));
        let video = MediaKind::Video.filters();
        assert_eq!(video.len(), 2);
        assert!(video.iter().all(|q| q.pipeline_tag.is_some()));
        assert_eq!(MediaKind::Lora.filters()[0].tag.as_deref(), Some("lora"));
    }

    #[tokio::test]
    async fn run_rejects_a_blank_query() {
        let (reg, _d) = registry(ScriptedSource::default());
        let err = run(&reg, &BrokenReasoner, "   ", MediaKind::Chat, 16_376)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("no search text"));
    }

    #[tokio::test]
    async fn only_models_with_a_file_that_fits_are_suggested() {
        let source = ScriptedSource {
            hits: vec![(
                "roleplay",
                vec![
                    rm("x/huge", 900_000, 900, &["roleplay"], "2026-05"),
                    rm("x/fits", 18_000, 214, &["roleplay"], "2026-03"),
                    rm("spam/nobody", 2, 0, &[], "2026-01"),
                ],
            )],
            big: vec!["x/huge"],
            ..ScriptedSource::default()
        };
        let reasoner = CannedReasoner("[{\"id\":\"x/fits\",\"why\":\"tagged roleplay\"}]".into());
        let report = ask(source, &reasoner, "roleplay").await;
        assert_eq!(ids(&report), ["x/fits"]);
        let c = &report.candidates[0];
        assert!(c.llm_ranked && c.why.contains("roleplay"));
        assert_eq!(c.file.path, "model-Q4_K_M.gguf");
        assert_eq!(c.fit, FitVerdict::Green);
    }

    #[tokio::test]
    async fn a_sentence_without_hits_is_searched_word_by_word() {
        let both = rm("x/uncensored-roleplay", 1_000, 10, &[], "2025-01");
        let source = ScriptedSource {
            hits: vec![
                (
                    "uncensored",
                    vec![
                        rm("x/uncensored", 900_000, 900, &[], "2026-05"),
                        both.clone(),
                    ],
                ),
                ("roleplay", vec![both]),
            ],
            ..ScriptedSource::default()
        };
        let report = ask(source, &BrokenReasoner, "best uncensored roleplay model").await;
        // Naming both words beats being more popular.
        assert_eq!(ids(&report), ["x/uncensored-roleplay", "x/uncensored"]);
        assert!(!report.candidates[0].llm_ranked);
        assert!(report.note.contains("objective signals only"));
    }

    #[tokio::test]
    async fn re_uploads_and_unasked_adult_models_stay_out() {
        let hits = vec![
            rm("x/photo", 90_000, 90, &[], "2026-05"),
            rm("x/photo-mirror", 9_000, 9, &[], "2026-05"),
            rm("x/photo-nsfw", 900_000, 900, &[], "2026-05"),
        ];
        let source = |text| ScriptedSource {
            hits: vec![(text, hits.clone())],
            ..ScriptedSource::default()
        };
        let report = ask(source("photo"), &BrokenReasoner, "photo").await;
        assert_eq!(ids(&report), ["x/photo"]);
        let report = ask(source("nsfw"), &BrokenReasoner, "nsfw").await;
        assert!(ids(&report).contains(&"x/photo-nsfw"));
    }

    #[tokio::test]
    async fn few_matches_are_topped_up_with_popular_models_and_say_so() {
        let source = ScriptedSource {
            hits: vec![
                ("photo", vec![rm("x/photo", 90, 9, &[], "2026-05")]),
                (
                    "",
                    vec![
                        rm("x/photo", 90, 9, &[], "2026-05"),
                        rm("x/popular", 900_000, 900, &[], "2026-05"),
                    ],
                ),
            ],
            ..ScriptedSource::default()
        };
        let report = ask(source, &BrokenReasoner, "photo").await;
        assert_eq!(ids(&report), ["x/photo", "x/popular"]);
        assert!(
            report.note.starts_with("Only 1 model matches"),
            "{}",
            report.note
        );
    }

    #[tokio::test]
    async fn an_empty_list_says_why() {
        let none = ask(ScriptedSource::default(), &BrokenReasoner, "xyzzy").await;
        assert!(none.candidates.is_empty() && none.note.contains("matched"));

        let hits = || vec![("xyzzy", vec![rm("x/m", 9_000, 90, &[], "2026-01")])];
        let too_big = ScriptedSource {
            hits: hits(),
            big: vec!["x/m"],
            ..ScriptedSource::default()
        };
        let report = ask(too_big, &BrokenReasoner, "xyzzy").await;
        assert!(report.note.contains("runs on your card"), "{}", report.note);

        let broken = ScriptedSource {
            hits: hits(),
            broken: vec!["x/m"],
            ..ScriptedSource::default()
        };
        let report = ask(broken, &BrokenReasoner, "xyzzy").await;
        assert!(report.note.contains("try again"), "{}", report.note);
    }
}
