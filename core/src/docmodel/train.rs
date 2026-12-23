//! The `document_train` job: fetch the base model once, run `train.py` with
//! the trainer's Python on the confirmed documents, and put the result into
//! the library as a model like any other.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::watch;

use super::run::Stoppable;
use super::Template;
use crate::db::{Database, DocItem, EventLevel};
use crate::model::{import_model, ImportRequest};
use crate::runtime::download::{download_verified, Archive};
use crate::runtime::{lead_own_group, JobObject};
use crate::{CoreError, Result};

/// Confirmed documents needed before training is offered.
pub const MIN_VERIFIED: i64 = 10;
/// Marks a model made here, so chat does not pick it on its own.
pub const MODEL_ROLE: &str = "document";

const SCRIPT: &str = include_str!("train.py");
const MARKER: &str = "AIWM ";
const REPORT_EVERY: Duration = Duration::from_millis(700);
/// Prompt and answer of one document; what the readers load a model with.
const MAX_TOKENS: u32 = 8192;
/// Kept free beside what is downloaded and written.
const FREE_MARGIN_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug)]
pub struct Base {
    pub id: &'static str,
    pub name: &'static str,
    /// Hub repo and revision the weights for training come from.
    weights: (&'static str, &'static str),
    /// The same model as published Q8_0 GGUF; the result is a copy of it.
    gguf: (&'static str, &'static str),
    /// Name, size, SHA-256. The last one is the GGUF.
    files: &'static [(&'static str, u64, &'static str)],
    load_in_4bit: bool,
    pub vram_mb: u64,
}

const QWEN3_TOKENIZER: (&str, u64, &str) = (
    "tokenizer.json",
    11_422_654,
    "aeb13307a71acd8fe81861d94ad54ab689df773318809eed3cbe794b4492dae4",
);
const QWEN3_TOKENIZER_CONFIG: (&str, u64, &str) = (
    "tokenizer_config.json",
    9_732,
    "d5d09f07b48c3086c508b30d1c9114bd1189145b74e982a265350c923acd8101",
);

/// Both Apache 2.0. Hashes taken from downloads made on 2026-12-23.
pub const BASES: &[Base] = &[
    Base {
        id: "qwen3-1.7b",
        name: "Qwen3 1.7B",
        weights: (
            "Qwen/Qwen3-1.7B",
            "70d244cc86ccca08cf5af4e1e306ecf908b1ad5e",
        ),
        gguf: (
            "Qwen/Qwen3-1.7B-GGUF",
            "90862c4b9d2787eaed51d12237eafdfe7c5f6077",
        ),
        files: &[
            (
                "config.json",
                726,
                "1ddb5b89ebc90dcb417a45c213d818577e65976454d29385c8f6140771d95197",
            ),
            (
                "model.safetensors.index.json",
                25_605,
                "0d660e94b165eb912669a5249dff44b83188c4777a07ddb9611fb78d91b0578d",
            ),
            QWEN3_TOKENIZER,
            QWEN3_TOKENIZER_CONFIG,
            (
                "model-00001-of-00002.safetensors",
                3_441_185_608,
                "169ad53ec313c3a34b06c0809216e4fc072cce444a5d4ff2b59690d064130ed5",
            ),
            (
                "model-00002-of-00002.safetensors",
                622_329_984,
                "912becff8d60672aa8628ef08c05898d9adf17c2ad4ae3caf99b065622fdeff9",
            ),
            (
                "Qwen3-1.7B-Q8_0.gguf",
                1_834_426_016,
                "061b54daade076b5d3362dac252678d17da8c68f07560be70818cace6590cb1a",
            ),
        ],
        load_in_4bit: false,
        vram_mb: 8_000,
    },
    Base {
        id: "qwen3-4b",
        name: "Qwen3 4B",
        weights: ("Qwen/Qwen3-4B", "1cfa9a7208912126459214e8b04321603b3df60c"),
        gguf: (
            "Qwen/Qwen3-4B-GGUF",
            "bc640142c66e1fdd12af0bd68f40445458f3869b",
        ),
        files: &[
            (
                "config.json",
                726,
                "8ba006f74fecfaaeb392872a60f4a480e7ec9860153d2e1b769ec81f9a147f8a",
            ),
            (
                "model.safetensors.index.json",
                32_819,
                "6dc0981b8829fead746441f68f38f24c5ca4a3a66351f652c26c6df0efc43ab2",
            ),
            QWEN3_TOKENIZER,
            QWEN3_TOKENIZER_CONFIG,
            (
                "model-00001-of-00003.safetensors",
                3_957_900_840,
                "328a91d3122359d5547f9d79521205bc0a46e1f79a792dfe650e99fc2d651223",
            ),
            (
                "model-00002-of-00003.safetensors",
                3_987_450_520,
                "6cd087b316306a68c562436b5492edbcf6e16c6dba3a1308279caa5a58e21ca5",
            ),
            (
                "model-00003-of-00003.safetensors",
                99_630_640,
                "e4bf436957184f4eeb86a80e9db394503f1f56446b2e6b7edeac5b81470f4ca1",
            ),
            (
                "Qwen3-4B-Q8_0.gguf",
                4_280_404_704,
                "8c2f07f26af9747e41988551106f149b03eb9b5cb6df636027b6bf6278473300",
            ),
        ],
        load_in_4bit: true,
        vram_mb: 10_000,
    },
];

pub fn base(id: &str) -> Option<&'static Base> {
    BASES.iter().find(|b| b.id == id)
}

impl Base {
    pub fn dir(&self, store: &Path) -> PathBuf {
        store.join("training").join("documents").join(self.id)
    }

    pub fn download_bytes(&self) -> u64 {
        self.files.iter().map(|(_, size, _)| size).sum()
    }

    /// Bytes still to fetch. Files are checked while they are downloaded; here
    /// the size is what tells a half one apart.
    pub fn missing_bytes(&self, store: &Path) -> u64 {
        self.missing(&self.dir(store))
            .map(|(_, size, _)| size)
            .sum()
    }

    fn missing(
        &self,
        dir: &Path,
    ) -> impl Iterator<Item = &'static (&'static str, u64, &'static str)> {
        let dir = dir.to_path_buf();
        self.files.iter().filter(move |(name, size, _)| {
            std::fs::metadata(dir.join(name)).map_or(true, |m| m.len() != *size)
        })
    }

    fn gguf_name(&self) -> &'static str {
        self.files.last().map_or("", |f| f.0)
    }

    fn url(&self, name: &str) -> String {
        let (repo, revision) = if name == self.gguf_name() {
            self.gguf
        } else {
            self.weights
        };
        format!("https://huggingface.co/{repo}/resolve/{revision}/{name}")
    }
}

#[derive(Debug)]
pub struct Setup<'a> {
    pub db: &'a Database,
    pub job_id: &'a str,
    /// The trainer's Python.
    pub python: &'a Path,
    pub store: &'a Path,
    /// Where this job may put its files; removed afterwards.
    pub work_dir: &'a Path,
    pub is_offline: bool,
}

fn refusal(message: impl Into<String>) -> CoreError {
    CoreError::Config(message.into())
}

/// Passes over the documents: few need more of them, many would only learn
/// them by heart.
fn epochs(documents: usize) -> usize {
    match documents {
        0..=15 => 8,
        16..=40 => 5,
        41..=150 => 3,
        _ => 2,
    }
}

/// What is learnt from one document. Exactly what reading asks for and expects.
fn example(template: &Template, item: &DocItem) -> Option<Value> {
    let answer = template.normalize(item.values.as_ref()?);
    Some(json!({ "prompt": template.prompt(&item.text), "answer": answer.to_string() }))
}

/// Returns the new model's id.
pub async fn train(
    setup: &Setup<'_>,
    template_id: &str,
    base: &Base,
    mut cancel: watch::Receiver<bool>,
) -> Result<Stoppable<String>> {
    let repo = setup.db.doc_models();
    let template = repo
        .template(template_id)
        .await?
        .ok_or_else(|| refusal("this template no longer exists"))?
        .template;
    let examples: Vec<Value> = repo
        .items(template_id)
        .await?
        .iter()
        .filter(|i| i.verified_at.is_some() && !i.for_testing)
        .filter_map(|i| example(&template, i))
        .collect();
    if examples.is_empty() {
        return Err(refusal("there is no confirmed document to learn from"));
    }
    check_free_space(setup.store, base)?;
    tokio::select! {
        fetched = fetch(setup, base) => fetched?,
        _ = cancel.wait_for(|c| *c) => return Ok(None),
    }

    tokio::fs::create_dir_all(setup.work_dir).await?;
    let outcome = run_script(setup, base, &examples, cancel).await;
    let outcome = match outcome {
        Ok(Some(gguf)) => {
            let added = add_to_library(setup, &template, &gguf).await;
            if added.is_err() {
                let _ = tokio::fs::remove_file(&gguf).await;
            }
            added.map(Some)
        }
        Ok(None) => Ok(None),
        Err(e) => Err(e),
    };
    // It holds the documents' text.
    if let Err(e) = tokio::fs::remove_dir_all(setup.work_dir).await {
        tracing::warn!(error = %e, dir = %setup.work_dir.display(), "could not clean up after training");
    }
    outcome
}

/// Removes what a training left behind when AIWM was ended in the middle of it.
/// Only for the start of the app, when none can be running.
pub fn clean_up(store: &Path, work_dir: &Path) {
    let entries = |dir: &Path| {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect::<Vec<_>>()
    };
    let is_job = |name: &str| uuid::Uuid::try_parse(name).is_ok();
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
    let jobs = entries(work_dir)
        .into_iter()
        .filter(|p| p.is_dir() && name(p).is_some_and(|n| is_job(&n)));
    let models = entries(&store.join("training").join("documents"))
        .iter()
        .flat_map(|base| entries(base))
        .filter(|p| {
            name(p).is_some_and(|n| {
                n.strip_prefix("trained-")
                    .and_then(|n| n.split_once('.'))
                    .is_some_and(|(id, end)| is_job(id) && matches!(end, "gguf" | "part"))
            })
        })
        .collect::<Vec<_>>();
    for path in jobs.chain(models) {
        let removed = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        if let Err(e) = removed {
            tracing::warn!(error = %e, path = %path.display(), "could not remove a training leftover");
        }
    }
}

fn check_free_space(store: &Path, base: &Base) -> Result<()> {
    let gguf_bytes = base.files.last().map_or(0, |f| f.1);
    let need = base.missing_bytes(store) + gguf_bytes + FREE_MARGIN_BYTES;
    match crate::cleanup::volume_free(store) {
        Some((free, _)) if free < need => Err(refusal(format!(
            "not enough free space on the model drive: this needs {} GB",
            need.div_ceil(1024 * 1024 * 1024)
        ))),
        _ => Ok(()),
    }
}

async fn fetch(setup: &Setup<'_>, base: &Base) -> Result<()> {
    let dir = base.dir(setup.store);
    let missing: Vec<_> = base.missing(&dir).collect();
    if missing.is_empty() {
        return Ok(());
    }
    if setup.is_offline {
        return Err(refusal(format!(
            "{} is not downloaded yet and offline mode is on",
            base.name
        )));
    }
    tokio::fs::create_dir_all(&dir).await?;
    let of: u64 = missing.iter().map(|f| f.1).sum();
    let mut done = 0;
    for (name, size, sha256) in missing {
        report(setup, "downloading", done / 1_000_000, of / 1_000_000).await?;
        let archive = Archive {
            name,
            sha256,
            size: *size,
        };
        let unfinished = dir.join(format!("{name}.part"));
        let (tx, mut rx) = watch::channel(0_u64);
        let download = async {
            let result = download_verified(&base.url(name), &archive, &unfinished, |b| {
                tx.send_replace(b);
            })
            .await;
            drop(tx);
            result
        };
        let tell = async {
            while rx.changed().await.is_ok() {
                let now = done + *rx.borrow_and_update();
                report(setup, "downloading", now / 1_000_000, of / 1_000_000).await?;
                tokio::time::sleep(REPORT_EVERY).await;
            }
            Ok::<_, CoreError>(())
        };
        tokio::try_join!(download, tell)?;
        tokio::fs::rename(&unfinished, dir.join(name)).await?;
        done += size;
    }
    Ok(())
}

/// One line `train.py` prints for us.
#[derive(Debug, Deserialize, PartialEq)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Line {
    Examples { used: usize, too_long: usize },
    Step { step: u64, steps: u64, loss: f64 },
    Writing,
    Done { peak_vram_mb: u64 },
    Error { message: String },
}

fn parse(line: &str) -> Option<Line> {
    serde_json::from_str(line.strip_prefix(MARKER)?).ok()
}

/// Returns the finished GGUF.
async fn run_script(
    setup: &Setup<'_>,
    base: &Base,
    examples: &[Value],
    mut cancel: watch::Receiver<bool>,
) -> Result<Stoppable<PathBuf>> {
    let dir = base.dir(setup.store);
    // On the model drive: moving it into the library is then a rename.
    let out = dir.join(format!("trained-{}.gguf", setup.job_id));
    let script = setup.work_dir.join("train.py");
    let job_file = setup.work_dir.join("job.json");
    let log = setup.work_dir.join("log.txt");
    let job = json!({
        "base_dir": dir, "base_gguf": dir.join(base.gguf_name()), "out_gguf": out,
        "load_in_4bit": base.load_in_4bit, "rank": 16, "learning_rate": 1e-4,
        "epochs": epochs(examples.len()), "max_tokens": MAX_TOKENS, "seed": 0,
        "examples": examples,
    });
    tokio::fs::write(&script, SCRIPT).await?;
    tokio::fs::write(&job_file, job.to_string()).await?;

    let mut cmd = tokio::process::Command::new(setup.python);
    cmd.arg("-I")
        .arg(&script)
        .arg(&job_file)
        .env("PYTHONUTF8", "1")
        .env("HF_HUB_OFFLINE", "1")
        .current_dir(setup.work_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(std::fs::File::create(&log)?)
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    lead_own_group(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|e| refusal(format!("the trainer's Python does not start: {e}")))?;
    // Ends the script and everything it started when this function returns.
    let guard = JobObject::new()?;
    guard.assign_child(&child)?;

    let outcome = tokio::select! {
        followed = follow(setup, &mut child) => followed.map(Some),
        _ = cancel.wait_for(|c| *c) => Ok(None),
    };
    if !matches!(outcome, Ok(Some(()))) {
        drop(guard);
        let _ = child.wait().await;
        for leftover in [out.clone(), out.with_extension("part")] {
            let _ = tokio::fs::remove_file(leftover).await;
        }
        if let Ok(log) = tokio::fs::read_to_string(&log).await {
            tracing::warn!(job = setup.job_id, log = %tail(&log), "document training did not finish");
        }
        return outcome.map(|_| None);
    }
    Ok(Some(out))
}

fn tail(log: &str) -> &str {
    let from = log.len().saturating_sub(4_000);
    let from = (from..=log.len()).find(|i| log.is_char_boundary(*i));
    &log[from.unwrap_or(0)..]
}

async fn follow(setup: &Setup<'_>, child: &mut tokio::process::Child) -> Result<()> {
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| refusal("the trainer has no output"))?;
    let mut lines = BufReader::new(stdout).lines();
    let mut said = None;
    let mut reported = None::<Instant>;
    let event = |text: String| async move {
        setup
            .db
            .jobs()
            .append_event(setup.job_id, EventLevel::Info, &text)
            .await
    };
    while let Some(line) = lines.next_line().await? {
        match parse(&line) {
            Some(Line::Examples { used, too_long }) => {
                event(format!("learning from {used} document(s)")).await?;
                if too_long > 0 {
                    event(format!(
                        "{too_long} document(s) are too long and were left out"
                    ))
                    .await?;
                }
            }
            Some(Line::Step { step, steps, .. }) => {
                if step == steps || reported.is_none_or(|t| t.elapsed() > REPORT_EVERY) {
                    report(setup, "training", step, steps).await?;
                    reported = Some(Instant::now());
                }
            }
            Some(Line::Writing) => report(setup, "writing", 0, 0).await?,
            Some(Line::Done { peak_vram_mb }) => {
                event(format!(
                    "trained, {peak_vram_mb} MB of video memory at most"
                ))
                .await?;
            }
            Some(Line::Error { message }) => said = Some(message),
            None => {}
        }
    }
    let status = child.wait().await?;
    if status.success() {
        return Ok(());
    }
    let why = said.unwrap_or_else(|| format!("the trainer ended with {status}"));
    Err(refusal(format!("training failed: {why}")))
}

async fn add_to_library(setup: &Setup<'_>, template: &Template, gguf: &Path) -> Result<String> {
    let imported = import_model(
        setup.db,
        setup.store,
        ImportRequest {
            source_path: gguf.to_path_buf(),
            roles: vec![MODEL_ROLE.into()],
            keep_original: false,
            model_type: Some("chat".into()),
        },
    )
    .await?;
    let id = imported.model.id;
    let made = crate::db::now_rfc3339();
    let day = made.get(..10).unwrap_or_default();
    let name = format!("{} reader {day}", template.name.trim());
    setup.db.models().rename(&id, &name).await?;
    let text = format!("added to the library as \u{201c}{name}\u{201d}");
    setup
        .db
        .jobs()
        .append_event(setup.job_id, EventLevel::Info, &text)
        .await?;
    Ok(id)
}

async fn report(setup: &Setup<'_>, phase: &str, done: u64, of: u64) -> Result<()> {
    let progress = json!({ "phase": phase, "done": done, "of": of });
    setup
        .db
        .jobs()
        .set_result(setup.job_id, &progress.to_string())
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_marked_lines_count() {
        assert_eq!(
            parse(r#"AIWM {"event": "step", "step": 3, "steps": 40, "loss": 0.5}"#),
            Some(Line::Step {
                step: 3,
                steps: 40,
                loss: 0.5
            })
        );
        assert_eq!(parse(r#"AIWM {"event": "writing"}"#), Some(Line::Writing));
        for other in [
            "",
            "Loading weights",
            r#"{"event": "writing"}"#,
            "AIWM nonsense",
        ] {
            assert_eq!(parse(other), None);
        }
    }

    #[test]
    fn a_base_knows_what_is_missing_and_where_it_comes_from() {
        let store = tempfile::tempdir().unwrap();
        let b = base("qwen3-1.7b").unwrap();
        assert_eq!(b.missing_bytes(store.path()), b.download_bytes());
        std::fs::create_dir_all(b.dir(store.path())).unwrap();
        std::fs::write(b.dir(store.path()).join("config.json"), [b' '; 726]).unwrap();
        std::fs::write(b.dir(store.path()).join("tokenizer.json"), "half").unwrap();
        assert_eq!(b.missing_bytes(store.path()), b.download_bytes() - 726);
        assert!(b
            .url(b.gguf_name())
            .contains("Qwen3-1.7B-GGUF/resolve/90862c4b"));
        assert!(b.url("config.json").contains("Qwen3-1.7B/resolve/70d244cc"));
    }

    #[test]
    fn the_tail_of_a_log_never_splits_a_letter() {
        let log = "ü".repeat(4_001);
        assert!(tail(&log).len() <= 4_000);
        assert_eq!(tail("short"), "short");
    }

    #[test]
    fn leftovers_go_and_everything_else_stays() {
        let tmp = tempfile::tempdir().unwrap();
        let (store, work) = (tmp.path().join("store"), tmp.path().join("work"));
        let base = store.join("training/documents/qwen3-1.7b");
        let id = uuid::Uuid::now_v7();
        std::fs::create_dir_all(work.join(id.to_string())).unwrap();
        std::fs::create_dir_all(work.join("mine")).unwrap();
        std::fs::create_dir_all(&base).unwrap();
        for file in [
            format!("trained-{id}.gguf"),
            format!("trained-{id}.part"),
            "trained-by-me.gguf".into(),
            "model.safetensors".into(),
        ] {
            std::fs::write(base.join(file), "x").unwrap();
        }
        clean_up(&store, &work);
        let left = |dir: &Path| {
            let mut names: Vec<_> = std::fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        assert_eq!(left(&work), ["mine"]);
        assert_eq!(left(&base), ["model.safetensors", "trained-by-me.gguf"]);
    }
}
