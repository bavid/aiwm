use std::sync::Arc;

use super::target::{media_vram_mb, parse_recommend_params, MIN_HEADROOM_RATIO};
use super::*;
use crate::capability::image;
use crate::db::NewModel;
use crate::recommend;
use crate::runtime::{ComfyDirs, FakeRuntimeAdapter, RuntimeAdapter};
use crate::scheduler::HybridScheduler;

struct Fixture {
    engine: JobEngine,
    db: Database,
    rt: Arc<FakeRuntimeAdapter>,
    scheduler: Arc<HybridScheduler>,
}

fn test_llama(db: &Database) -> Arc<LlamaCppAdapter> {
    Arc::new(LlamaCppAdapter::with_binary(db.clone(), None))
}

/// A ComfyUI adapter with no launch command — image jobs never run in these
/// unit tests, so it only needs to exist for `JobEngine::new`.
fn test_comfy(db: &Database) -> Arc<crate::runtime::ComfyUiAdapter> {
    let tmp = std::env::temp_dir();
    Arc::new(crate::runtime::ComfyUiAdapter::with_launch(
        db.clone(),
        None,
        ComfyDirs {
            base: tmp.clone(),
            output: tmp.clone(),
            models_store: tmp,
        },
    ))
}

fn test_engine(
    db: &Database,
    registry: RuntimeRegistry,
    scheduler: Arc<dyn Scheduler>,
) -> JobEngine {
    JobEngine::new(
        db.clone(),
        registry,
        scheduler,
        test_llama(db),
        test_comfy(db),
        std::env::temp_dir(),
        std::env::temp_dir().join("datasets"),
    )
}

async fn fixture(budget_mb: u64) -> Fixture {
    let db = Database::connect_in_memory().await.unwrap();
    let registry = RuntimeRegistry::new();
    let rt = Arc::new(FakeRuntimeAdapter::healthy("llamacpp"));
    registry.register(rt.clone());
    let scheduler = Arc::new(HybridScheduler::new(registry.clone(), budget_mb));
    let engine = test_engine(&db, registry, scheduler.clone());
    Fixture {
        engine,
        db,
        rt,
        scheduler,
    }
}

#[tokio::test]
async fn happy_path_runs_a_job_to_completion() {
    let fx = fixture(16_384).await;
    let job = fx
        .engine
        .submit(NewJob::new("noop").on("llamacpp", "qwen-14b", 9_000))
        .await
        .unwrap();

    let outcome = fx.engine.run_next().await.unwrap().unwrap();
    assert_eq!(
        outcome,
        JobOutcome::Completed {
            job_id: job.id.clone()
        }
    );

    let stored = fx.db.jobs().get(&job.id).await.unwrap().unwrap();
    assert_eq!(stored.state, JobState::Completed);
    assert!(stored.started_at.is_some() && stored.finished_at.is_some());
    assert_eq!(fx.rt.vram_used_mb(), 9_000);

    // Every transition left an event trail.
    let events = fx.db.jobs().events(&job.id).await.unwrap();
    let messages: Vec<_> = events.iter().map(|e| e.message.as_str()).collect();
    assert!(messages
        .iter()
        .any(|m| m.contains("scheduled -> preparing")));
    assert!(messages.iter().any(|m| m.contains("post -> completed")));
}

/// The `dataset_prep` branch of `resolve_target` reserves whatever the
/// *chosen* captioner needs — nothing at all when the run only extracts,
/// filters and curates.
#[tokio::test]
async fn dataset_prep_reserves_vram_only_for_the_chosen_captioner() {
    let fx = fixture(16_384).await;

    let mut plain = NewJob::new("dataset_prep");
    plain.params = serde_json::json!({ "root": std::env::temp_dir().to_string_lossy() });
    let plain = fx.engine.submit(plain).await.unwrap();
    let target = fx.engine.resolve_target(&plain).await.unwrap();
    assert_eq!(target.model_id, DATASET_VISION_MODEL_ID);
    assert_eq!(target.vram_mb, 0, "no captioner, nothing to reserve");

    let mut with_florence = NewJob::new("dataset_prep");
    with_florence.params = serde_json::json!({ "root": std::env::temp_dir().to_string_lossy(), "captioner": "florence2", "escalate": false });
    let with_florence = fx.engine.submit(with_florence).await.unwrap();
    let target = fx.engine.resolve_target(&with_florence).await.unwrap();
    assert_eq!(target.model_id, DATASET_VISION_MODEL_ID);
    assert_eq!(
        target.vram_mb,
        crate::capability::dataset::FLORENCE2_VRAM_FALLBACK_MB
    );
}

/// A dataset-prep engine whose registry holds a fake `vision` runtime, so
/// a test can see exactly which `unload_model` calls the engine makes
/// (the real `VisionAdapter` still runs the pipeline itself).
struct VisionFixture {
    engine: JobEngine,
    db: Database,
    vision_rt: Arc<FakeRuntimeAdapter>,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
}

async fn vision_fixture(budget_mb: u64, load_delay: Duration) -> VisionFixture {
    let outputs = tempfile::tempdir().unwrap();
    let datasets_dir = outputs.path().join("datasets");
    vision_fixture_with_datasets_dir(budget_mb, load_delay, outputs, datasets_dir).await
}

async fn vision_fixture_with_datasets_dir(
    budget_mb: u64,
    load_delay: Duration,
    outputs: tempfile::TempDir,
    datasets_dir: PathBuf,
) -> VisionFixture {
    let db = Database::connect_in_memory().await.unwrap();
    let registry = RuntimeRegistry::new();
    let vision_rt = Arc::new(FakeRuntimeAdapter::new(crate::runtime::FakeConfig {
        id: VISION.into(),
        load_delay,
        ..Default::default()
    }));
    registry.register(vision_rt.clone());
    let scheduler = Arc::new(HybridScheduler::new(registry.clone(), budget_mb));
    let store = tempfile::tempdir().unwrap();
    let engine = JobEngine::new(
        db.clone(),
        registry,
        scheduler,
        test_llama(&db),
        test_comfy(&db),
        outputs.path().to_path_buf(),
        datasets_dir,
    )
    .with_vision(
        Arc::new(crate::runtime::VisionAdapter::new()),
        store.path().to_path_buf(),
    )
    // Plenty of room: the real probe would make these tests depend on
    // the test machine's free disk space.
    .with_prep_free_space_probe(|_| Some((u64::MAX / 2, u64::MAX)));
    VisionFixture {
        engine,
        db,
        vision_rt,
        _dirs: (store, outputs),
    }
}

/// A root folder holding one sharp image, so a prep without a captioner
/// completes (keeps one frame) without any sidecar.
fn prep_root_with_one_image() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let mut img = ::image::GrayImage::new(32, 32);
    for (x, y, px) in img.enumerate_pixels_mut() {
        *px = ::image::Luma([if (x / 4 + y / 4) % 2 == 0 { 255 } else { 0 }]);
    }
    img.save(root.path().join("a.png")).unwrap();
    root
}

async fn submit_prep(engine: &JobEngine, params: serde_json::Value) -> Job {
    let mut new = NewJob::new("dataset_prep");
    new.params = params;
    engine.submit(new).await.unwrap()
}

#[tokio::test]
async fn a_completed_dataset_prep_releases_its_captioners() {
    let fx = vision_fixture(16_384, Duration::ZERO).await;
    let root = prep_root_with_one_image();
    let job = submit_prep(
        &fx.engine,
        serde_json::json!({ "root": root.path().to_string_lossy() }),
    )
    .await;

    let outcome = fx.engine.run_next().await.unwrap().unwrap();

    assert_eq!(outcome, JobOutcome::Completed { job_id: job.id });
    assert_eq!(fx.vision_rt.unload_call_count(), 1);
    assert!(fx.vision_rt.loaded_models().is_empty());
}

#[tokio::test]
async fn dataset_prep_uses_the_engine_s_configured_datasets_dir_not_outputs() {
    // The dataset-prep work folder must come from the engine's own
    // `datasets_dir` field (wired from `AppPaths::datasets_dir`, Plan
    // 10), never recomputed as `outputs_dir.join("datasets")` — a
    // dataset-location override must not depend on where outputs live.
    let outputs = tempfile::tempdir().unwrap();
    let datasets_tmp = tempfile::tempdir().unwrap();
    let datasets_dir = datasets_tmp.path().join("elsewhere-datasets");
    let fx =
        vision_fixture_with_datasets_dir(16_384, Duration::ZERO, outputs, datasets_dir.clone())
            .await;

    assert_eq!(fx.engine.datasets_dir, datasets_dir);
    assert_ne!(
        fx.engine.datasets_dir,
        fx.engine.outputs_dir.join("datasets"),
        "the configured datasets root must not equal the outputs-derived default here"
    );

    // End to end: a real prep run still completes normally against the
    // custom root (image mode never touches disk under `work_dir` — see
    // `capability::dataset::pipeline` — so this only proves the run isn't
    // broken by threading a distinct root through, not that files land
    // there; that is covered by the pipeline's own `work_dir` handling).
    let root = prep_root_with_one_image();
    let job = submit_prep(
        &fx.engine,
        serde_json::json!({ "root": root.path().to_string_lossy() }),
    )
    .await;
    let outcome = fx.engine.run_next().await.unwrap().unwrap();
    assert_eq!(outcome, JobOutcome::Completed { job_id: job.id });
}

/// Plan 10: a prep asking for its own `data_dir` gets its work folder
/// there — created if missing, recorded on the dataset row — and nothing
/// under the default datasets folder.
#[tokio::test]
async fn dataset_prep_stores_its_work_folder_in_the_chosen_data_dir() {
    let fx = vision_fixture(16_384, Duration::ZERO).await;
    let root = prep_root_with_one_image();
    let chosen = tempfile::tempdir().unwrap();
    let data_dir = chosen.path().join("my-frames");
    let job = submit_prep(
        &fx.engine,
        serde_json::json!({
            "root": root.path().to_string_lossy(),
            "data_dir": data_dir.to_string_lossy(),
        }),
    )
    .await;

    let outcome = fx.engine.run_next().await.unwrap().unwrap();

    assert_eq!(
        outcome,
        JobOutcome::Completed {
            job_id: job.id.clone()
        }
    );
    assert!(data_dir.is_dir(), "the chosen folder is created");
    let datasets = fx.db.datasets().list().await.unwrap();
    assert_eq!(
        datasets[0].work_dir.as_deref(),
        Some(data_dir.join(&job.id).to_string_lossy().as_ref())
    );
    assert!(
        !fx.engine.datasets_dir.exists(),
        "nothing is written under the default datasets folder"
    );
}

#[tokio::test]
async fn dataset_prep_without_a_data_dir_records_the_default_work_folder() {
    let fx = vision_fixture(16_384, Duration::ZERO).await;
    let root = prep_root_with_one_image();
    let job = submit_prep(
        &fx.engine,
        serde_json::json!({ "root": root.path().to_string_lossy() }),
    )
    .await;

    fx.engine.run_next().await.unwrap().unwrap();

    let datasets = fx.db.datasets().list().await.unwrap();
    assert_eq!(
        datasets[0].work_dir.as_deref(),
        Some(
            fx.engine
                .datasets_dir
                .join(&job.id)
                .to_string_lossy()
                .as_ref()
        )
    );
}

/// Less than 5 GiB free on the chosen drive refuses the run before any
/// dataset exists, naming the drive and the free space.
#[tokio::test]
async fn dataset_prep_refuses_a_drive_with_too_little_free_space() {
    let mut fx = vision_fixture(16_384, Duration::ZERO).await;
    fx.engine = fx
        .engine
        .with_prep_free_space_probe(|_| Some((1024 * 1024 * 1024, 500 * 1024 * 1024 * 1024)));
    let root = prep_root_with_one_image();
    let chosen = tempfile::tempdir().unwrap();
    let data_dir = chosen.path().join("my-frames");
    let job = submit_prep(
        &fx.engine,
        serde_json::json!({
            "root": root.path().to_string_lossy(),
            "data_dir": data_dir.to_string_lossy(),
        }),
    )
    .await;

    let outcome = fx.engine.run_next().await.unwrap().unwrap();

    assert!(matches!(outcome, JobOutcome::Failed { .. }), "{outcome:?}");
    let stored = fx.db.jobs().get(&job.id).await.unwrap().unwrap();
    let err = stored.error_text.unwrap_or_default();
    assert!(err.contains("1.0 GiB free"), "{err}");
    assert!(
        err.contains(&crate::cleanup::volume_label(&data_dir)),
        "{err}"
    );
    assert!(fx.db.datasets().list().await.unwrap().is_empty());
    assert!(!data_dir.exists(), "nothing is created on a refused drive");
}

/// A job that reached the engine without the HTTP check (an agent, an
/// older client) is still refused when it would write into the store.
#[tokio::test]
async fn dataset_prep_refuses_a_data_dir_inside_the_model_store() {
    let fx = vision_fixture(16_384, Duration::ZERO).await;
    let root = prep_root_with_one_image();
    let data_dir = fx.engine.vision_store.join("frames");
    let job = submit_prep(
        &fx.engine,
        serde_json::json!({
            "root": root.path().to_string_lossy(),
            "data_dir": data_dir.to_string_lossy(),
        }),
    )
    .await;

    let outcome = fx.engine.run_next().await.unwrap().unwrap();

    assert!(matches!(outcome, JobOutcome::Failed { .. }), "{outcome:?}");
    let stored = fx.db.jobs().get(&job.id).await.unwrap().unwrap();
    assert!(
        stored
            .error_text
            .unwrap_or_default()
            .contains("model store"),
        "the store refusal is the reason"
    );
    assert!(!data_dir.exists());
}

/// Re-checked in the engine for jobs that did not come through HTTP: a
/// `data_dir` inside another dataset's work folder is refused before
/// anything is created.
#[tokio::test]
async fn dataset_prep_refuses_a_data_dir_inside_another_datasets_work_folder() {
    let fx = vision_fixture(16_384, Duration::ZERO).await;
    let chosen = tempfile::tempdir().unwrap();
    let other_work = chosen.path().join("frames").join("job-other");
    fx.db
        .datasets()
        .create(crate::db::NewDataset {
            name: "Neighbour".into(),
            mode: crate::db::DatasetMode::Frames,
            source_root: chosen
                .path()
                .join("other-src")
                .to_string_lossy()
                .into_owned(),
            prep_job_id: None,
            work_dir: Some(other_work.to_string_lossy().into_owned()),
        })
        .await
        .unwrap();
    let root = prep_root_with_one_image();
    let data_dir = other_work.join("nested");
    let job = submit_prep(
        &fx.engine,
        serde_json::json!({
            "root": root.path().to_string_lossy(),
            "data_dir": data_dir.to_string_lossy(),
        }),
    )
    .await;

    let outcome = fx.engine.run_next().await.unwrap().unwrap();

    assert!(matches!(outcome, JobOutcome::Failed { .. }), "{outcome:?}");
    let stored = fx.db.jobs().get(&job.id).await.unwrap().unwrap();
    let err = stored.error_text.unwrap_or_default();
    assert!(err.contains("Neighbour"), "{err}");
    assert!(!data_dir.exists(), "nothing is created");
    assert_eq!(fx.db.datasets().list().await.unwrap().len(), 1);
}

/// Re-checked in the engine for jobs that did not come through HTTP: a
/// `data_dir` inside a training run's folder is refused before anything
/// is created — purging the run would take the frames with it.
#[tokio::test]
async fn dataset_prep_refuses_a_data_dir_inside_a_training_run_folder() {
    let fx = vision_fixture(16_384, Duration::ZERO).await;
    let chosen = tempfile::tempdir().unwrap();
    let run_folder = chosen.path().join("runs").join("run-1");
    fx.db
        .training_runs()
        .create(crate::db::NewTrainingRun {
            name: "Earlier".into(),
            profile_family: "flux2-klein-4b".into(),
            target_model_id: None,
            dataset_id: None,
            data_kind: crate::db::DatasetMode::Frames,
            trigger_word: "t".into(),
            preset: crate::db::Preset::Fast,
            hyperparams_json: "{}".into(),
            sample_prompts_json: "[]".into(),
            work_dir: run_folder.to_string_lossy().into_owned(),
            init_lora_model_id: None,
            image_count: None,
        })
        .await
        .unwrap();
    let root = prep_root_with_one_image();
    let data_dir = run_folder.join("frames");
    let job = submit_prep(
        &fx.engine,
        serde_json::json!({
            "root": root.path().to_string_lossy(),
            "data_dir": data_dir.to_string_lossy(),
        }),
    )
    .await;

    let outcome = fx.engine.run_next().await.unwrap().unwrap();

    assert!(matches!(outcome, JobOutcome::Failed { .. }), "{outcome:?}");
    let stored = fx.db.jobs().get(&job.id).await.unwrap().unwrap();
    let err = stored.error_text.unwrap_or_default();
    assert!(err.contains("Earlier"), "{err}");
    assert!(!data_dir.exists(), "nothing is created");
}

#[tokio::test]
async fn a_failed_dataset_prep_releases_its_captioners() {
    let fx = vision_fixture(16_384, Duration::ZERO).await;
    let root = prep_root_with_one_image();
    // Florence-2 was never installed into the fixture's store: the job
    // loads (reserves) and then fails inside the pipeline.
    let job = submit_prep(
        &fx.engine,
        serde_json::json!({
            "root": root.path().to_string_lossy(),
            "captioner": "florence2",
            "escalate": false,
        }),
    )
    .await;

    let outcome = fx.engine.run_next().await.unwrap().unwrap();

    assert!(matches!(outcome, JobOutcome::Failed { .. }), "{outcome:?}");
    let stored = fx.db.jobs().get(&job.id).await.unwrap().unwrap();
    assert_eq!(stored.state, JobState::Failed);
    assert_eq!(fx.vision_rt.unload_call_count(), 1);
    assert!(fx.vision_rt.loaded_models().is_empty());
}

#[tokio::test]
async fn a_cancelled_dataset_prep_releases_its_captioners() {
    // A slow load keeps the job in `preparing` long enough to cancel it
    // while the engine is driving it.
    let fx = vision_fixture(16_384, Duration::from_millis(300)).await;
    let root = prep_root_with_one_image();
    let job = submit_prep(
        &fx.engine,
        serde_json::json!({ "root": root.path().to_string_lossy() }),
    )
    .await;

    let cancel_while_preparing = async {
        for _ in 0..400 {
            let state = fx.db.jobs().get(&job.id).await.unwrap().unwrap().state;
            if state == JobState::Preparing {
                assert!(fx.engine.cancel(&job.id).await.unwrap());
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the job never reached preparing");
    };
    let (outcome, ()) = tokio::join!(fx.engine.run_next(), cancel_while_preparing);

    assert_eq!(
        outcome.unwrap().unwrap(),
        JobOutcome::Cancelled {
            job_id: job.id.clone()
        }
    );
    assert_eq!(fx.vision_rt.unload_call_count(), 1);
    assert!(fx.vision_rt.loaded_models().is_empty());
}

/// A blocked prep never loaded anything and is re-checked every tick —
/// no release request for it.
#[tokio::test]
async fn a_blocked_dataset_prep_does_not_ask_for_a_release() {
    let fx = vision_fixture(1_000, Duration::ZERO).await;
    let root = prep_root_with_one_image();
    submit_prep(
        &fx.engine,
        serde_json::json!({
            "root": root.path().to_string_lossy(),
            "captioner": "florence2",
            "escalate": false,
        }),
    )
    .await;

    let outcome = fx.engine.run_next().await.unwrap().unwrap();

    assert!(matches!(outcome, JobOutcome::Blocked { .. }), "{outcome:?}");
    assert_eq!(fx.vision_rt.unload_call_count(), 0);
}

/// The scheduler's eviction path reaches the vision runtime's
/// `unload_model` too (which is what tells the sidecar to let go).
#[tokio::test]
async fn evicting_a_resident_captioner_pipeline_unloads_it() {
    let fx = vision_fixture(16_384, Duration::ZERO).await;
    fx.vision_rt
        .load_model(DATASET_VISION_MODEL_ID, 10_000)
        .await
        .unwrap();
    fx.engine
        .submit(NewJob::new("noop").on(VISION, "bigger-model", 10_000))
        .await
        .unwrap();

    fx.engine.run_next().await.unwrap().unwrap();

    assert_eq!(fx.vision_rt.unload_call_count(), 1);
    let resident: Vec<_> = fx
        .vision_rt
        .loaded_models()
        .into_iter()
        .map(|m| m.model_id)
        .collect();
    assert_eq!(resident, vec!["bigger-model".to_string()]);
}

/// A job of another type never touches the vision runtime.
#[tokio::test]
async fn other_jobs_do_not_release_the_captioners() {
    let fx = vision_fixture(16_384, Duration::ZERO).await;
    fx.engine
        .submit(NewJob::new("noop").on(VISION, "something-else", 100))
        .await
        .unwrap();

    fx.engine.run_next().await.unwrap().unwrap();

    assert_eq!(fx.vision_rt.unload_call_count(), 0);
}

#[tokio::test]
async fn run_next_is_none_when_idle() {
    let fx = fixture(16_384).await;
    assert!(fx.engine.run_next().await.unwrap().is_none());
}

#[tokio::test]
async fn job_without_runtime_fails_cleanly() {
    let fx = fixture(16_384).await;
    let job = fx.engine.submit(NewJob::new("noop")).await.unwrap();

    let outcome = fx.engine.run_next().await.unwrap().unwrap();
    assert!(matches!(outcome, JobOutcome::Failed { .. }));
    let stored = fx.db.jobs().get(&job.id).await.unwrap().unwrap();
    assert_eq!(stored.state, JobState::Failed);
    assert!(stored.error_text.unwrap().contains("no runtime"));
}

#[tokio::test]
async fn simulated_load_failure_fails_the_job() {
    let db = Database::connect_in_memory().await.unwrap();
    let registry = RuntimeRegistry::new();
    let rt = Arc::new(FakeRuntimeAdapter::new(crate::runtime::FakeConfig {
        fail_load_for: vec!["broken".to_string()],
        ..Default::default()
    }));
    registry.register(rt.clone());
    let scheduler = Arc::new(HybridScheduler::new(registry.clone(), 16_384));
    let engine = test_engine(&db, registry, scheduler);

    let job = engine
        .submit(NewJob::new("noop").on("fake", "broken", 100))
        .await
        .unwrap();
    let outcome = engine.run_next().await.unwrap().unwrap();

    assert!(matches!(outcome, JobOutcome::Failed { .. }));
    assert_eq!(
        db.jobs().get(&job.id).await.unwrap().unwrap().state,
        JobState::Failed
    );
}

#[tokio::test]
async fn blocked_job_stays_blocked_and_is_picked_up_again() {
    // Tiny budget: 2000 usable after margins. A 1500 MB job fits; then a
    // pinned session holds it and a second 1500 MB job is blocked.
    let fx = fixture(2_000 + 1024 + 512).await;

    let a = fx
        .engine
        .submit(
            NewJob::new("agent")
                .on("llamacpp", "agent-model", 1_500)
                .agent_session(),
        )
        .await
        .unwrap();
    assert!(matches!(
        fx.engine.run_next().await.unwrap().unwrap(),
        JobOutcome::Completed { .. }
    ));
    assert!(fx.scheduler.is_pinned("agent-model"));

    let b = fx
        .engine
        .submit(NewJob::new("noop").on("llamacpp", "other-model", 1_500))
        .await
        .unwrap();
    let outcome = fx.engine.run_next().await.unwrap().unwrap();
    match outcome {
        JobOutcome::Blocked { job_id, reason } => {
            assert_eq!(job_id, b.id);
            assert!(reason.contains("agent-model"));
        }
        other => panic!("expected Blocked, got {other:?}"),
    }
    assert_eq!(
        fx.db.jobs().get(&b.id).await.unwrap().unwrap().state,
        JobState::Blocked
    );

    // Session ends: unpin, unload, and the blocked job now goes through.
    fx.scheduler.unpin("agent-model");
    fx.rt.unload_model("agent-model").await.unwrap();
    assert!(matches!(
        fx.engine.run_next().await.unwrap().unwrap(),
        JobOutcome::Completed { job_id } if job_id == b.id
    ));
    let _ = a;
}

#[tokio::test]
async fn blocked_reason_explains_the_vram_math() {
    use crate::db::NewModel;

    // 4000 MB usable after margins.
    let fx = fixture(4_000 + 1024 + 512).await;
    let model = fx
        .db
        .models()
        .insert(NewModel {
            name: "Big Model 14B".into(),
            format: "gguf".into(),
            file_path: "E:\\AI\\models\\llm\\big\\big.gguf".into(),
            size_bytes: 6_000 * 1024 * 1024,
            ctx_max: Some(8192),
            n_layers: Some(32),
            n_embd: Some(4096),
            n_heads: Some(32),
            n_kv_heads: Some(32),
            source: "manual".into(),
            ..NewModel::default()
        })
        .await
        .unwrap();

    let job = fx
        .engine
        .submit(NewJob::new("noop").on("llamacpp", &model.id, 0))
        .await
        .unwrap();
    match fx.engine.run_next().await.unwrap().unwrap() {
        JobOutcome::Blocked { job_id, reason } => {
            assert_eq!(job_id, job.id);
            assert!(reason.contains("Big Model 14B"), "{reason}");
            assert!(reason.contains("weights"), "{reason}");
            assert!(reason.contains("KV cache"), "{reason}");
            assert!(reason.to_lowercase().contains("vram"), "{reason}");
        }
        other => panic!("expected Blocked, got {other:?}"),
    }

    let events = fx.db.jobs().events(&job.id).await.unwrap();
    assert!(events.iter().any(|e| e.message.contains("weights")));

    // Re-driving a job that is already `blocked` and still doesn't fit must
    // be silent — no churn back through `scheduled`, no new events.
    let before = fx.db.jobs().events(&job.id).await.unwrap().len();
    assert!(matches!(
        fx.engine.run_next().await.unwrap().unwrap(),
        JobOutcome::Blocked { .. }
    ));
    assert_eq!(
        fx.db.jobs().get(&job.id).await.unwrap().unwrap().state,
        JobState::Blocked
    );
    assert_eq!(fx.db.jobs().events(&job.id).await.unwrap().len(), before);
}

#[tokio::test]
async fn evict_then_load_swaps_models() {
    // 14848 usable. Load a 10 GB model, then a 6 GB job forces its eviction.
    let fx = fixture(16_384).await;

    fx.engine
        .submit(NewJob::new("noop").on("llamacpp", "big", 10_000))
        .await
        .unwrap();
    fx.engine.run_next().await.unwrap();
    assert_eq!(fx.rt.vram_used_mb(), 10_000);

    let small = fx
        .engine
        .submit(NewJob::new("noop").on("llamacpp", "small", 6_000))
        .await
        .unwrap();
    assert!(matches!(
        fx.engine.run_next().await.unwrap().unwrap(),
        JobOutcome::Completed { .. }
    ));

    let loaded: Vec<_> = fx
        .rt
        .loaded_models()
        .into_iter()
        .map(|m| m.model_id)
        .collect();
    assert_eq!(loaded, ["small"]);

    // The eviction is on the job's event trail, not silent.
    let events = fx.db.jobs().events(&small.id).await.unwrap();
    assert!(
        events
            .iter()
            .any(|e| e.message.contains("made room") && e.message.contains("big")),
        "{events:?}"
    );
}

#[tokio::test]
async fn recover_marks_interrupted_jobs_failed() {
    let fx = fixture(16_384).await;
    let job = fx
        .engine
        .submit(NewJob::new("noop").on("llamacpp", "m", 1_000))
        .await
        .unwrap();
    // Simulate a crash mid-run.
    fx.db
        .jobs()
        .set_state(&job.id, JobState::Scheduled, JobPatch::default())
        .await
        .unwrap();
    fx.db
        .jobs()
        .set_state(&job.id, JobState::Preparing, JobPatch::default())
        .await
        .unwrap();
    fx.db
        .jobs()
        .set_state(&job.id, JobState::Running, JobPatch::default())
        .await
        .unwrap();

    assert_eq!(fx.engine.recover().await.unwrap(), 1);
    assert_eq!(
        fx.db.jobs().get(&job.id).await.unwrap().unwrap().state,
        JobState::Failed
    );
}

async fn model_with(db: &Database, family: Option<&str>, vram_estimate_mb: i64) -> Model {
    let id = db
        .models()
        .insert(NewModel {
            name: "m".into(),
            family: family.map(str::to_string),
            format: "safetensors".into(),
            file_path: "m.safetensors".into(),
            vram_estimate_mb: Some(vram_estimate_mb),
            source: "manual".into(),
            ..NewModel::default()
        })
        .await
        .unwrap()
        .id;
    db.models().get(&id).await.unwrap().unwrap()
}

#[tokio::test]
async fn media_vram_mb_is_unchanged_at_the_reference_shape() {
    let db = Database::connect_in_memory().await.unwrap();
    let model = model_with(&db, Some("wan"), 15_680).await;
    assert_eq!(media_vram_mb(&model, 832, 480, 81), 15_680);
}

#[tokio::test]
async fn media_vram_mb_scales_the_headroom_down_for_a_small_video_request() {
    let db = Database::connect_in_memory().await.unwrap();
    // Wan headroom is 6144 MB; a 15680 MB stored estimate at the default
    // 832x480x81 shape decomposes to ~9536 MB weights + 6144 MB headroom.
    let model = model_with(&db, Some("wan"), 15_680).await;

    // A tiny test clip needs far less headroom, but the weights -- which
    // must be loaded onto the GPU no matter the resolution -- don't
    // shrink. This is exactly the case that blocked a small test clip the
    // same as a full-size render before this fix.
    let small = media_vram_mb(&model, 256, 256, 9);
    assert!(
        small < 15_680,
        "expected less than the unscaled estimate, got {small}"
    );
    assert!(
        small > 9_536,
        "the weights alone should still be reserved, got {small}"
    );
}

#[tokio::test]
async fn media_vram_mb_never_drops_the_headroom_below_the_floor() {
    let db = Database::connect_in_memory().await.unwrap();
    let model = model_with(&db, Some("sdxl"), 8_000).await;

    // Some fixed sampler/VAE-decode cost remains no matter how small the
    // request -- the headroom never scales below `MIN_HEADROOM_RATIO`.
    let tiny = media_vram_mb(&model, 256, 256, 1);
    let sdxl_headroom = 2_048.0;
    let weights = 8_000.0 - sdxl_headroom;
    let expected = (weights + sdxl_headroom * MIN_HEADROOM_RATIO).round() as u64;
    assert_eq!(tiny, expected);
}

/// A Hi-Res-Fix render decodes the *second* pass, so the activations the
/// headroom has to cover follow the upscaled size — the whole reason
/// `plan_comfyui` feeds `media_vram_mb` the request's `final_size()`
/// rather than its `width`/`height`.
#[tokio::test]
async fn hires_fix_raises_the_headroom_with_the_second_pass_size() {
    let db = Database::connect_in_memory().await.unwrap();
    let model = model_with(&db, Some("sdxl"), 8_000).await;

    let req = image::ImageRequest::from_params(&serde_json::json!({
        "prompt": "x",
        "width": 1024,
        "height": 1024,
        "hires": { "scale_by": 1.5, "denoise": 0.45 }
    }))
    .unwrap();
    let (width, height) = req.final_size();
    assert_eq!((width, height), (1536, 1536));

    // 1024² is exactly the reference shape, so the plain render charges
    // the stored estimate verbatim.
    assert_eq!(media_vram_mb(&model, 1024, 1024, 1), 8_000);

    // 1536² is 2.25× the pixels — the headroom scales by that, the
    // weights don't move.
    let sdxl_headroom: f64 = 2_048.0;
    let weights = 8_000.0 - sdxl_headroom;
    let expected = (weights + sdxl_headroom * 2.25).round() as u64;
    assert_eq!(media_vram_mb(&model, width, height, 1), expected);
}

/// Neither an edit nor a reference render honours Hi-Res-Fix, so a
/// `hires` block in their params must not move the headroom: `plan_comfyui`
/// sizes the charge from `final_size`, and charging 2.25x for a second pass
/// that never runs would both over-reserve VRAM and show a size the render
/// cannot produce.
#[tokio::test]
async fn an_edit_or_reference_job_is_not_charged_for_hires_headroom() {
    let db = Database::connect_in_memory().await.unwrap();
    let model = model_with(&db, Some("sdxl"), 8_000).await;

    let charge = |params: serde_json::Value| {
        let req = image::ImageRequest::from_params(&params).unwrap();
        let (width, height) = req.final_size();
        (req.hires, media_vram_mb(&model, width, height, 1))
    };

    let plain = charge(serde_json::json!({
        "prompt": "x",
        "width": 1024,
        "height": 1024,
        "source_image": "job-abc"
    }));
    let with_hires = charge(serde_json::json!({
        "prompt": "x",
        "width": 1024,
        "height": 1024,
        "source_image": "job-abc",
        "hires": { "scale_by": 1.5, "denoise": 0.45 }
    }));
    assert_eq!(with_hires.0, None, "an edit drops hires at the boundary");
    assert_eq!(with_hires.1, plain.1);

    let reference = charge(serde_json::json!({
        "prompt": "x",
        "width": 1024,
        "height": 1024,
        "reference_image": "job-abc",
        "hires": { "scale_by": 1.5, "denoise": 0.45 }
    }));
    assert_eq!(reference.0, None);
    assert_eq!(reference.1, plain.1);

    // The guard is worth having: the same params without the edit/reference
    // key really would cost more.
    let txt2img = charge(serde_json::json!({
        "prompt": "x",
        "width": 1024,
        "height": 1024,
        "hires": { "scale_by": 1.5, "denoise": 0.45 }
    }));
    assert!(txt2img.0.is_some());
    assert!(txt2img.1 > plain.1);
}

#[test]
fn parse_recommend_params_reads_query_and_kind() {
    let (query, kind) = parse_recommend_params(&serde_json::json!({
        "query": "  realistic uncensored nsfw  ",
        "kind": "image",
    }))
    .unwrap();
    assert_eq!(query, "realistic uncensored nsfw");
    assert_eq!(kind, recommend::MediaKind::Image);
}

#[test]
fn parse_recommend_params_defaults_kind_to_chat() {
    let (_, kind) = parse_recommend_params(&serde_json::json!({ "query": "best coder" })).unwrap();
    assert_eq!(kind, recommend::MediaKind::Chat);
}

#[test]
fn parse_recommend_params_rejects_a_blank_or_missing_query() {
    assert!(parse_recommend_params(&serde_json::json!({})).is_err());
    assert!(parse_recommend_params(&serde_json::json!({ "query": "   " })).is_err());
}

#[test]
fn parse_recommend_params_rejects_an_unknown_kind() {
    let err = parse_recommend_params(&serde_json::json!({
        "query": "x",
        "kind": "spreadsheet",
    }))
    .unwrap_err();
    assert!(err.to_string().contains("spreadsheet"));
}

/// Whatever happens to a document training, the card is free again afterwards.
#[tokio::test]
async fn a_failed_document_training_gives_its_video_memory_back() {
    let db = Database::connect_in_memory().await.unwrap();
    let registry = RuntimeRegistry::new();
    let training = Arc::new(FakeRuntimeAdapter::new(crate::runtime::FakeConfig {
        id: TRAINING.into(),
        ..Default::default()
    }));
    registry.register(training.clone());
    let scheduler = Arc::new(HybridScheduler::new(registry.clone(), 16_384));
    let tmp = tempfile::tempdir().unwrap();
    let engine = test_engine(&db, registry, scheduler).with_document_training(DocumentTraining {
        python: tmp.path().join("python"),
        store: tmp.path().join("store"),
        work_dir: tmp.path().join("work"),
        offline: Arc::new(AtomicBool::new(true)),
    });
    let mut job = NewJob::new("document_train");
    job.params = serde_json::json!({ "template_id": "gone", "base": "qwen3-1.7b" });
    engine.submit(job).await.unwrap();

    let outcome = engine.run_next().await.unwrap().unwrap();

    assert!(matches!(outcome, JobOutcome::Failed { .. }), "{outcome:?}");
    assert_eq!(training.unload_call_count(), 1);
    assert!(training.loaded_models().is_empty());
}
