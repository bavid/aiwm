use std::net::Ipv4Addr;

use axum::routing::get;
use axum::{Json, Router};

use super::discovery::is_weight_file;
use super::jobs::new_job_from;
use super::models::combined_fit;
use super::models::stack_fit;
use super::training::reload_run;
use super::*;
use crate::api::dto::ConceptBodyDto;
use crate::api::dto::ConceptFramesDto;
use crate::api::dto::ConfigUpdate;
use crate::api::dto::PathsUpdateDto;
use crate::api::dto::RegistrySearchDto;
use crate::api::dto::StartRunDto;
use crate::api::dto::SubmitJobDto;
use crate::api::dto::UpdateDatasetFrameDto;
use crate::db::JobFilter;
use crate::db::NewJob;
use crate::registry::RemoteFormat;
use crate::registry::RemoteModel;
use crate::registry::SearchSort;
use crate::runtime::RuntimeAdapter;
use crate::App;
use crate::CoreError;
use std::path::PathBuf;

/// A live `App` on a throwaway data dir, plus one dataset and two frames
/// in it — the shape every dataset/concept handler test needs. The
/// returned `TempDir` must outlive the `App` (it backs its data dir).
async fn dataset_fixture() -> (std::sync::Arc<App>, tempfile::TempDir, String, Vec<String>) {
    let tmp = tempfile::tempdir().unwrap();
    let app = std::sync::Arc::new(
        App::load(crate::AppPaths::rooted(tmp.path()))
            .await
            .unwrap(),
    );
    let job = app
        .db
        .jobs()
        .insert(NewJob::new("dataset_prep"))
        .await
        .unwrap();
    let ds = app
        .db
        .datasets()
        .create(crate::db::NewDataset {
            name: "Demo".into(),
            mode: crate::db::DatasetMode::Clips,
            source_root: "E:\\Data\\Demo".into(),
            prep_job_id: Some(job.id.clone()),
            work_dir: None,
        })
        .await
        .unwrap();
    let mut frames = Vec::new();
    for i in 0..2 {
        let f = app
            .db
            .dataset_frames()
            .insert(crate::db::NewDatasetFrame {
                job_id: job.id.clone(),
                dataset_id: Some(ds.id.clone()),
                tag: "Ghibli".into(),
                source_path: "clip.mp4".into(),
                frame_path: format!("clip_{i}.png"),
                timestamp_secs: Some(f64::from(i)),
                rejection_reason: String::new(),
                duration_secs: Some(6.0),
            })
            .await
            .unwrap();
        frames.push(f.id);
    }
    (app, tmp, ds.id, frames)
}

fn frame_edit() -> UpdateDatasetFrameDto {
    UpdateDatasetFrameDto {
        caption: None,
        excluded: None,
        restore: None,
        clip_start_secs: None,
        clip_end_secs: None,
    }
}

/// `set_clip_range` writes *both* bounds, so a one-sided edit has to read
/// the row first and carry the other bound through — otherwise clearing
/// the out-point would silently throw the in-point away too.
#[tokio::test]
async fn clearing_one_clip_bound_leaves_the_other_one_alone() {
    let (app, _tmp, _ds, frames) = dataset_fixture().await;

    let both = update_dataset_frame(
        &app,
        &frames[0],
        UpdateDatasetFrameDto {
            clip_start_secs: Some(Some(1.5)),
            clip_end_secs: Some(Some(4.0)),
            ..frame_edit()
        },
    )
    .await
    .unwrap();
    assert_eq!(
        (both.clip_start_secs, both.clip_end_secs),
        (Some(1.5), Some(4.0))
    );

    let cleared = update_dataset_frame(
        &app,
        &frames[0],
        UpdateDatasetFrameDto {
            clip_end_secs: Some(None),
            ..frame_edit()
        },
    )
    .await
    .unwrap();
    assert_eq!(cleared.clip_start_secs, Some(1.5), "in-point survives");
    assert_eq!(cleared.clip_end_secs, None, "out-point cleared");
}

/// "Doch behalten" on an auto-rejected frame: the rejection goes away and
/// the frame rejoins the kept set.
#[tokio::test]
async fn restore_clears_the_rejection_reason() {
    let (app, _tmp, _ds, frames) = dataset_fixture().await;
    app.db
        .dataset_frames()
        .set_rejection_reason(&frames[0], "blur")
        .await
        .unwrap();

    let restored = update_dataset_frame(
        &app,
        &frames[0],
        UpdateDatasetFrameDto {
            restore: Some(true),
            ..frame_edit()
        },
    )
    .await
    .unwrap();
    assert_eq!(restored.rejection_reason, "");
}

fn concept_body(name: &str, token: &str) -> ConceptBodyDto {
    ConceptBodyDto {
        name: name.into(),
        token: token.into(),
        description: String::new(),
    }
}

/// Two concepts in one dataset sharing a token is a user mistake, not a
/// server fault: without the pre-check the UNIQUE (dataset_id, token)
/// violation would surface as `CoreError::Db` -> HTTP 500.
#[tokio::test]
async fn creating_a_concept_with_a_taken_token_is_a_config_error() {
    let (app, _tmp, ds, _frames) = dataset_fixture().await;
    create_concept(&app, &ds, concept_body("Kenji", "kenji_xy"))
        .await
        .unwrap();

    let dup = create_concept(&app, &ds, concept_body("Other", " kenji_xy ")).await;
    assert!(matches!(dup, Err(CoreError::Config(_))), "got: {dup:?}");

    let blank = create_concept(&app, &ds, concept_body("Kenji", "  ")).await;
    assert!(matches!(blank, Err(CoreError::Config(_))), "got: {blank:?}");
}

/// Renaming a concept to its *own* token must stay legal — the duplicate
/// pre-check has to exclude the row being edited.
#[tokio::test]
async fn updating_a_concept_allows_its_own_token_but_not_a_sibling_s() {
    let (app, _tmp, ds, _frames) = dataset_fixture().await;
    let kenji = create_concept(&app, &ds, concept_body("Kenji", "kenji_xy"))
        .await
        .unwrap();
    create_concept(&app, &ds, concept_body("Mira", "mira_xy"))
        .await
        .unwrap();

    update_concept(&app, &kenji.id, concept_body("Kenji R.", "kenji_xy"))
        .await
        .unwrap();
    assert_eq!(
        app.db
            .concepts()
            .get(&kenji.id)
            .await
            .unwrap()
            .unwrap()
            .name,
        "Kenji R."
    );

    let clash = update_concept(&app, &kenji.id, concept_body("Kenji", "mira_xy")).await;
    assert!(matches!(clash, Err(CoreError::Config(_))), "got: {clash:?}");
}

/// "Alle im Set" sends the whole visible page; the response tells the user
/// how much of it actually landed.
#[tokio::test]
async fn assigning_reports_requested_and_newly_attached_separately() {
    let (app, _tmp, ds, frames) = dataset_fixture().await;
    let c = create_concept(&app, &ds, concept_body("Kenji", "kenji_xy"))
        .await
        .unwrap();
    assign_concept(
        &app,
        &c.id,
        ConceptFramesDto {
            frame_ids: vec![frames[0].clone()],
        },
    )
    .await
    .unwrap();

    // frames[0] again, frames[1] new, and an id that is not a frame at all.
    let got = assign_concept(
        &app,
        &c.id,
        ConceptFramesDto {
            frame_ids: vec![frames[0].clone(), frames[1].clone(), "nope".into()],
        },
    )
    .await
    .unwrap();
    assert_eq!((got.requested, got.attached), (3, 1));

    let summaries = list_concepts(&app, &ds).await.unwrap();
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].frame_count, 2);
    assert_eq!(summaries[0].token_warning, None, "kenji_xy is a good token");
}

/// An ordinary word as a token trains nothing new — the summary carries
/// the warning the Concepts panel shows inline.
#[tokio::test]
async fn a_common_word_token_comes_back_with_a_warning() {
    let (app, _tmp, ds, _frames) = dataset_fixture().await;
    create_concept(&app, &ds, concept_body("Anime look", "anime"))
        .await
        .unwrap();
    let summaries = list_concepts(&app, &ds).await.unwrap();
    assert!(
        summaries[0]
            .token_warning
            .as_deref()
            .is_some_and(|w| w.contains("anime")),
        "got: {:?}",
        summaries[0].token_warning
    );
}

/// Bare-minimum ComfyUI stand-in — just enough for `attach` + `health` to
/// succeed, mirroring `runtime::comfyui`'s own test fixture.
async fn mock_comfy() -> u16 {
    let router = Router::new().route(
        "/system_stats",
        get(|| async {
            Json(serde_json::json!({
                "system": { "comfyui_version": "0.34.0-mock" },
                "devices": [{ "name": "cuda:0 test", "vram_total": 17_000_000_000u64, "vram_free": 15_000_000_000u64 }]
            }))
        }),
    );
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    port
}

/// End-to-end wiring check for the 3.7 live-apply gap: saving a changed
/// `[comfyui]` block through the same handler the HTTP/Tauri surfaces call
/// must reach `ComfyUiAdapter::set_options` with the freshly derived
/// options — not just rewrite `config.toml` and leave the running server
/// on its old flags until a full app restart.
#[tokio::test]
async fn save_config_live_applies_a_changed_comfyui_vram_mode() {
    let tmp = tempfile::tempdir().unwrap();
    let app = crate::App::load(crate::AppPaths::rooted(tmp.path()))
        .await
        .unwrap();

    let port = mock_comfy().await;
    app.comfyui.attach(port).await.unwrap();
    assert!(!app.comfyui.detail().unwrap().contains("lowvram"));

    let mut update = ConfigUpdate {
        store_path: app.config.store_path.display().to_string(),
        offline_mode: false,
        vram_budget_mb: app.config.vram_budget_mb,
        llama: app.config.llama.clone(),
        comfyui: app.config.comfyui.clone(),
        models: app.config.models,
        paths: Default::default(),
        retention: Default::default(),
        civitai: Default::default(),
    };
    update.comfyui.vram_mode = "lowvram".to_string();

    let saved = save_config(&app, update).await.unwrap();
    assert_eq!(saved.comfyui.vram_mode, "lowvram");

    // Reached the real adapter: an attached server isn't restarted (not
    // ours to kill), but the new options are recorded live, immediately
    // visible in `detail()` -- no app restart needed.
    let detail = app.comfyui.detail().unwrap();
    assert!(detail.contains("lowvram"), "{detail}");
    assert!(
        detail.starts_with(&format!("attached to :{port}")),
        "{detail}"
    );
    assert_eq!(app.comfyui.health().await, crate::runtime::Health::Healthy);
}

/// The common case (an unrelated field changes, `[comfyui]` doesn't)
/// must not touch the running server at all.
#[tokio::test]
async fn save_config_leaves_comfyui_alone_when_its_block_is_unchanged() {
    let tmp = tempfile::tempdir().unwrap();
    let app = crate::App::load(crate::AppPaths::rooted(tmp.path()))
        .await
        .unwrap();

    let port = mock_comfy().await;
    app.comfyui.attach(port).await.unwrap();

    let update = ConfigUpdate {
        store_path: app.config.store_path.display().to_string(),
        offline_mode: false,
        vram_budget_mb: 12_000, // an unrelated field changes
        llama: app.config.llama.clone(),
        comfyui: app.config.comfyui.clone(), // unchanged
        models: app.config.models,
        paths: Default::default(),
        retention: Default::default(),
        civitai: Default::default(),
    };

    let saved = save_config(&app, update).await.unwrap();
    assert_eq!(saved.vram_budget_mb, 12_000);
    // Still attached on the same port, health untouched -- no restart
    // attempt was made for an unrelated config change.
    assert_eq!(app.comfyui.health().await, crate::runtime::Health::Healthy);
}

/// Plan 10: the two new `[paths]` fields round-trip through
/// `save_config` exactly like `outputs_path`/`runtimes_path`/`cache_path`
/// already do -- a blank field clears the override, a non-blank one sets
/// it.
#[tokio::test]
async fn save_config_persists_datasets_and_training_path_overrides() {
    let tmp = tempfile::tempdir().unwrap();
    let app = crate::App::load(crate::AppPaths::rooted(tmp.path()))
        .await
        .unwrap();
    let datasets_path = tmp.path().join("elsewhere-datasets");
    let training_path = tmp.path().join("elsewhere-training");

    let update = ConfigUpdate {
        store_path: app.config.store_path.display().to_string(),
        offline_mode: false,
        vram_budget_mb: app.config.vram_budget_mb,
        llama: app.config.llama.clone(),
        comfyui: app.config.comfyui.clone(),
        models: app.config.models,
        paths: PathsUpdateDto {
            datasets_path: datasets_path.display().to_string(),
            training_path: training_path.display().to_string(),
            ..Default::default()
        },
        retention: Default::default(),
        civitai: Default::default(),
    };

    let saved = save_config(&app, update).await.unwrap();
    assert_eq!(saved.paths.datasets_path.as_deref(), Some(&*datasets_path));
    assert_eq!(saved.paths.training_path.as_deref(), Some(&*training_path));

    // A blank field clears the override back to the portable default.
    let clear = ConfigUpdate {
        store_path: app.config.store_path.display().to_string(),
        offline_mode: false,
        vram_budget_mb: app.config.vram_budget_mb,
        llama: app.config.llama.clone(),
        comfyui: app.config.comfyui.clone(),
        models: app.config.models,
        paths: PathsUpdateDto::default(),
        retention: Default::default(),
        civitai: Default::default(),
    };
    let saved = save_config(&app, clear).await.unwrap();
    assert_eq!(saved.paths.datasets_path, None);
    assert_eq!(saved.paths.training_path, None);
}

/// Plan 10: `about()` reports where dataset-prep and training-run work
/// folders land, alongside the existing outputs/runtimes/cache fields.
#[tokio::test]
async fn about_reports_the_datasets_and_training_dirs() {
    let tmp = tempfile::tempdir().unwrap();
    let app = crate::App::load(crate::AppPaths::rooted(tmp.path()))
        .await
        .unwrap();

    let dto = about(&app);

    assert_eq!(
        dto.datasets_dir,
        app.paths.datasets_dir().display().to_string()
    );
    assert_eq!(
        dto.training_dir,
        app.paths.training_dir().display().to_string()
    );
}

fn stack_members(id: &str) -> Vec<&'static crate::model::KnownModel> {
    crate::model::MODEL_STACKS
        .iter()
        .find(|s| s.id == id)
        .unwrap()
        .member_ids
        .iter()
        .filter_map(|id| crate::model::KNOWN_MODELS.iter().find(|m| &m.id == id))
        .collect()
}

/// A captioner's fit is what it needs *at run time*, not the bytes it
/// downloads: the WD tagger runs on the CPU, Florence-2 needs its
/// fallback reservation, Qwen2.5-VL loads 4-bit (~9 GB reserved, measured
/// ~7.7 GB) from ~16 GB of bf16 shards.
#[test]
fn training_stacks_fit_by_the_captioners_runtime_need_not_the_download_size() {
    use crate::capability::dataset::{FLORENCE2_VRAM_FALLBACK_MB, QWEN_VL_VRAM_FALLBACK_MB};
    use crate::compat::{verdict_from_total_mb, FitVerdict};

    // 1 GB budget: the 1.2 GB tagger download would not "fit", but it
    // never touches VRAM.
    assert_eq!(
        stack_fit(&stack_members("wd-tagger"), 1_000, 0),
        FitVerdict::Green
    );

    // 16 GB budget: summing Qwen's shards (~15.8 GB) reads tight; the
    // 4-bit runtime need is comfortable.
    let qwen = stack_members("qwen2.5-vl-7b");
    assert_ne!(combined_fit(&qwen, 16_000, 0), FitVerdict::Green);
    assert_eq!(
        stack_fit(&qwen, 16_000, 0),
        verdict_from_total_mb(QWEN_VL_VRAM_FALLBACK_MB, 16_000, 0)
    );
    assert_eq!(stack_fit(&qwen, 16_000, 0), FitVerdict::Green);

    // Florence-2: judged by its 2.5 GB reservation, not its 1.5 GB files.
    let florence = stack_members("florence2-large");
    assert_eq!(
        stack_fit(&florence, 1_900, 0),
        verdict_from_total_mb(FLORENCE2_VRAM_FALLBACK_MB, 1_900, 0)
    );
    assert_ne!(
        stack_fit(&florence, 1_900, 0),
        combined_fit(&florence, 1_900, 0)
    );

    // Every other stack keeps the summed-size rule.
    let flux = stack_members("flux");
    assert_eq!(
        stack_fit(&flux, 16_000, 32_000),
        combined_fit(&flux, 16_000, 32_000)
    );
}

#[test]
fn combined_fit_sums_every_members_size_not_just_the_base() {
    let flux: Vec<&crate::model::KnownModel> = crate::model::MODEL_STACKS
        .iter()
        .find(|s| s.id == "flux")
        .unwrap()
        .member_ids
        .iter()
        .filter_map(|id| crate::model::KNOWN_MODELS.iter().find(|m| &m.id == id))
        .collect();
    assert_eq!(flux.len(), 4, "flux stack: model + T5 + CLIP-L + VAE");

    // A budget sized for the base model alone plus real headroom --
    // comfortable for member [0] by itself, but not for all four summed.
    let base_alone_mb = flux[0].size_bytes / crate::model::MIB;
    let budget_mb = base_alone_mb + 4_000;

    let base_only = crate::compat::verdict_from_total_mb(base_alone_mb, budget_mb, 32_000);
    assert_eq!(base_only, crate::compat::FitVerdict::Green);

    let combined = combined_fit(&flux, budget_mb, 32_000);
    assert!(
        matches!(
            combined,
            crate::compat::FitVerdict::Red { .. } | crate::compat::FitVerdict::Yellow { .. }
        ),
        "expected the whole stack to be tight/red at a budget sized for the base model alone, got {combined:?}"
    );
}

#[test]
fn is_weight_file_needs_the_format_and_the_extension() {
    let gguf = RemoteModel {
        format: RemoteFormat::Gguf,
        ..sample_model()
    };
    assert!(is_weight_file(&gguf, "model-q4_k_m.gguf"));
    assert!(!is_weight_file(&gguf, "README.md"));
    assert!(!is_weight_file(&gguf, "config.json"));

    let other = RemoteModel {
        format: RemoteFormat::Other,
        ..sample_model()
    };
    assert!(!is_weight_file(&other, "weights.gguf"));
}

#[tokio::test]
async fn clean_audio_reports_a_clear_error_for_a_nonexistent_job() {
    let tmp = tempfile::tempdir().unwrap();
    let app = crate::App::load(crate::AppPaths::rooted(tmp.path()))
        .await
        .unwrap();

    let err = clean_audio(&app, "no-such-job").await.unwrap_err();
    assert!(err.to_string().contains("no such job"), "{err}");
}

#[tokio::test]
async fn clean_audio_refuses_a_job_that_is_not_narration() {
    use crate::db::NewJob;

    let tmp = tempfile::tempdir().unwrap();
    let app = crate::App::load(crate::AppPaths::rooted(tmp.path()))
        .await
        .unwrap();
    let job = app.db.jobs().insert(NewJob::new("image")).await.unwrap();

    let err = clean_audio(&app, &job.id).await.unwrap_err();
    assert!(err.to_string().contains("only narration clips"), "{err}");
}

/// Plan 13: the scan handler reads the retention rule fresh from
/// `config.toml` (like `cleanup_outputs`), so a policy just saved shows
/// up in `media_retention` without a restart — and it never deletes.
#[tokio::test]
async fn cleanup_scan_reads_the_saved_retention_policy_and_deletes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = crate::AppPaths::rooted(tmp.path().join("data"));
    std::fs::create_dir_all(paths.root()).unwrap();
    let store = tmp.path().join("models");
    std::fs::write(
        paths.config_file(),
        format!("store_path = {:?}\n", store.display().to_string()),
    )
    .unwrap();
    let app = crate::App::load(paths).await.unwrap();
    let outputs = app.paths.outputs_dir();
    std::fs::create_dir_all(&outputs).unwrap();
    let old_file = outputs.join("job-old.png");
    std::fs::write(&old_file, b"stale bytes").unwrap();
    let ancient = std::time::SystemTime::now() - std::time::Duration::from_secs(90 * 86_400);
    std::fs::OpenOptions::new()
        .write(true)
        .open(&old_file)
        .unwrap()
        .set_modified(ancient)
        .unwrap();
    let job = app.db.jobs().insert(NewJob::new("image")).await.unwrap();
    for next in [
        crate::orchestrator::JobState::Scheduled,
        crate::orchestrator::JobState::Preparing,
        crate::orchestrator::JobState::Running,
        crate::orchestrator::JobState::Post,
        crate::orchestrator::JobState::Completed,
    ] {
        app.db
            .jobs()
            .set_state(
                &job.id,
                next,
                crate::db::JobPatch {
                    output_path: Some(old_file.to_string_lossy().into_owned()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
    }

    let before = cleanup_scan(&app).await.unwrap();
    let retention = |r: &crate::cleanup::CleanupReport| {
        r.groups
            .iter()
            .find(|g| g.key == "media_retention")
            .unwrap()
            .entries
            .len()
    };
    assert_eq!(retention(&before), 0, "no policy saved yet");

    let mut cfg = config(&app).unwrap();
    cfg.retention = crate::config::RetentionConfig {
        max_age_days: 30,
        max_total_mb: 0,
    };
    save_config(
        &app,
        ConfigUpdate {
            store_path: cfg.store_path.display().to_string(),
            offline_mode: cfg.offline_mode,
            vram_budget_mb: cfg.vram_budget_mb,
            llama: cfg.llama,
            comfyui: cfg.comfyui,
            models: cfg.models,
            paths: crate::api::dto::PathsUpdateDto::default(),
            retention: cfg.retention,
            civitai: cfg.civitai,
        },
    )
    .await
    .unwrap();

    let after = cleanup_scan(&app).await.unwrap();
    assert_eq!(retention(&after), 1);
    assert!(old_file.exists(), "a scan never deletes");
    assert_eq!(after.groups.len(), 9);
}

#[tokio::test]
async fn cleanup_outputs_is_a_noop_until_a_policy_is_saved() {
    let tmp = tempfile::tempdir().unwrap();
    let app = crate::App::load(crate::AppPaths::rooted(tmp.path()))
        .await
        .unwrap();
    let outputs = app.paths.outputs_dir();
    std::fs::create_dir_all(&outputs).unwrap();
    let old_file = outputs.join("job-old.png");
    std::fs::write(&old_file, b"stale bytes").unwrap();
    let ancient = std::time::SystemTime::now() - std::time::Duration::from_secs(90 * 86_400);
    std::fs::OpenOptions::new()
        .write(true)
        .open(&old_file)
        .unwrap()
        .set_modified(ancient)
        .unwrap();

    // No retention configured yet -- the file must survive.
    let result = cleanup_outputs(&app).await.unwrap();
    assert_eq!(result.deleted_files, 0);
    assert!(old_file.exists());

    // Save a policy through the same path the Settings UI uses, then the
    // very next cleanup call (no restart) picks it up and removes it.
    let mut cfg = config(&app).unwrap();
    cfg.retention = crate::config::RetentionConfig {
        max_age_days: 30,
        max_total_mb: 0,
    };
    save_config(
        &app,
        ConfigUpdate {
            store_path: cfg.store_path.display().to_string(),
            offline_mode: cfg.offline_mode,
            vram_budget_mb: cfg.vram_budget_mb,
            llama: cfg.llama,
            comfyui: cfg.comfyui,
            models: cfg.models,
            paths: crate::api::dto::PathsUpdateDto::default(),
            retention: cfg.retention,
            civitai: cfg.civitai,
        },
    )
    .await
    .unwrap();

    let result = cleanup_outputs(&app).await.unwrap();
    assert_eq!(result.deleted_files, 1);
    assert_eq!(result.freed_bytes, "stale bytes".len() as u64);
    assert!(!old_file.exists(), "the stale output should be gone");
}

#[tokio::test]
async fn runtimes_reports_which_models_are_loaded_where() {
    let tmp = tempfile::tempdir().unwrap();
    let app = crate::App::load(crate::AppPaths::rooted(tmp.path()))
        .await
        .unwrap();

    let statuses = runtimes(&app).await;
    assert!(!statuses.is_empty(), "expected at least one runtime");
    for s in &statuses {
        // Nothing is loaded in a fresh app -- the field must exist and
        // default to empty, not be silently missing from the DTO.
        assert!(
            s.loaded_models.is_empty(),
            "{} should report no loaded models yet",
            s.id
        );
    }

    // Round-trips through JSON with the field present (not skipped),
    // which is what the UI's "resident models" panel depends on.
    let json = serde_json::to_value(&statuses[0]).unwrap();
    assert!(json.get("loaded_models").is_some());
}

/// Plan 10: a dataset prep asking to store its frames inside the model
/// store is refused with a 400 before a job is queued.
#[tokio::test]
async fn submit_job_refuses_a_dataset_prep_storing_frames_in_the_model_store() {
    let tmp = tempfile::tempdir().unwrap();
    let app = App::load(crate::AppPaths::rooted(tmp.path()))
        .await
        .unwrap();
    let body = SubmitJobDto {
        job_type: "dataset_prep".into(),
        capability: None,
        runtime_id: None,
        model_id: None,
        vram_needed_mb: 0,
        agent_session: false,
        session_id: None,
        params: serde_json::json!({
            "root": tmp.path().join("src").to_string_lossy(),
            "data_dir": app.config.store_path.join("frames").to_string_lossy(),
        }),
    };
    let err = submit_job(&app, body).await.unwrap_err();
    assert!(matches!(err, CoreError::Config(_)), "{err}");
    assert!(err.to_string().contains("model store"), "{err}");
    assert!(app
        .db
        .jobs()
        .list(&JobFilter::default())
        .await
        .unwrap()
        .is_empty());
}

/// A dataset prep storing its frames inside another dataset's source
/// folder is refused at submission, naming that dataset.
#[tokio::test]
async fn submit_job_refuses_a_data_dir_inside_another_datasets_source() {
    let tmp = tempfile::tempdir().unwrap();
    let app = App::load(crate::AppPaths::rooted(tmp.path()))
        .await
        .unwrap();
    let other_src = tmp.path().join("other-src");
    app.db
        .datasets()
        .create(crate::db::NewDataset {
            name: "Neighbour".into(),
            mode: crate::db::DatasetMode::Frames,
            source_root: other_src.to_string_lossy().into_owned(),
            prep_job_id: None,
            work_dir: None,
        })
        .await
        .unwrap();
    let body = SubmitJobDto {
        job_type: "dataset_prep".into(),
        capability: None,
        runtime_id: None,
        model_id: None,
        vram_needed_mb: 0,
        agent_session: false,
        session_id: None,
        params: serde_json::json!({
            "root": tmp.path().join("src").to_string_lossy(),
            "data_dir": other_src.join("frames").to_string_lossy(),
        }),
    };
    let err = submit_job(&app, body).await.unwrap_err();
    assert!(matches!(err, CoreError::Config(_)), "{err}");
    assert!(err.to_string().contains("Neighbour"), "{err}");
    assert!(app
        .db
        .jobs()
        .list(&JobFilter::default())
        .await
        .unwrap()
        .is_empty());
}

#[test]
fn submit_job_dto_carries_the_session_id_through() {
    let body = SubmitJobDto {
        job_type: "chat".into(),
        capability: None,
        runtime_id: None,
        model_id: None,
        vram_needed_mb: 0,
        agent_session: false,
        session_id: Some("sess-123".into()),
        params: serde_json::Value::Null,
    };
    let new = new_job_from(body);
    assert_eq!(new.session_id.as_deref(), Some("sess-123"));
}

#[test]
fn submit_job_dto_defaults_to_no_session() {
    let body = SubmitJobDto {
        job_type: "chat".into(),
        capability: None,
        runtime_id: None,
        model_id: None,
        vram_needed_mb: 0,
        agent_session: false,
        session_id: None,
        params: serde_json::Value::Null,
    };
    let new = new_job_from(body);
    assert_eq!(new.session_id, None);
}

#[test]
fn search_dto_maps_the_sort_strings() {
    assert_eq!(dto_sort(None), SearchSort::Downloads);
    assert_eq!(dto_sort(Some("downloads")), SearchSort::Downloads);
    assert_eq!(dto_sort(Some("likes")), SearchSort::Likes);
    assert_eq!(dto_sort(Some("trending")), SearchSort::Trending);
    assert_eq!(dto_sort(Some("updated")), SearchSort::RecentlyUpdated);
    assert_eq!(dto_sort(Some("new")), SearchSort::RecentlyCreated);
    assert_eq!(dto_sort(Some("garbage")), SearchSort::Downloads);
}

fn dto_sort(s: Option<&str>) -> SearchSort {
    RegistrySearchDto {
        sort: s.map(str::to_string),
        ..RegistrySearchDto::default()
    }
    .into_query()
    .sort
}

#[test]
fn search_dto_drops_blank_text_and_defaults_the_limit() {
    let q = RegistrySearchDto {
        q: Some("   ".into()),
        base_model: Some(String::new()),
        ..RegistrySearchDto::default()
    }
    .into_query();
    assert_eq!(q.text, None);
    assert_eq!(q.base_model, None);
    assert_eq!(q.limit, 25);
}

fn sample_model() -> RemoteModel {
    RemoteModel {
        id: "x/y".into(),
        name: None,
        author: None,
        downloads: 0,
        likes: 0,
        trending_score: None,
        created_at: None,
        last_modified: None,
        pipeline_tag: None,
        library_name: None,
        gated: crate::registry::Gated::No,
        license: None,
        base_model: None,
        tags: vec![],
        param_count: None,
        arch: None,
        ctx_max: None,
        precision: None,
        format: RemoteFormat::Gguf,
        nsfw: false,
        preview_image_url: None,
        previews: Vec::new(),
        allow_commercial_use: vec![],
        model_kind_hint: None,
        base_model_family: None,
    }
}

// --------------------------------------- per-run location (Plan 10)

fn start_body(data_dir: Option<&std::path::Path>) -> StartRunDto {
    StartRunDto {
        name: "lora".into(),
        target_model_id: "m".into(),
        dataset_id: "d".into(),
        trigger_word: "tgr_xy".into(),
        preset: crate::db::Preset::Fast,
        hyperparams: crate::training::config::Hyperparams::default(),
        sample_prompts: vec!["tgr_xy a cat".into()],
        data_dir: data_dir.map(|d| d.to_string_lossy().into_owned()),
        init_lora_model_id: None,
    }
}

async fn loaded_app() -> (App, tempfile::TempDir) {
    let tmp = tempfile::tempdir().unwrap();
    let app = App::load(crate::AppPaths::rooted(tmp.path()))
        .await
        .unwrap();
    (app, tmp)
}

fn new_run(work_dir: &std::path::Path) -> crate::db::NewTrainingRun {
    crate::db::NewTrainingRun {
        name: "Earlier".into(),
        profile_family: "flux2-klein-4b".into(),
        target_model_id: None,
        dataset_id: None,
        data_kind: crate::db::DatasetMode::Frames,
        trigger_word: "tgr_xy".into(),
        preset: crate::db::Preset::Fast,
        hyperparams_json: "{}".into(),
        sample_prompts_json: "[]".into(),
        work_dir: work_dir.to_string_lossy().into_owned(),
        init_lora_model_id: None,
        image_count: None,
    }
}

/// `data_dir` refused before anything is created, with `needle` in the
/// message.
async fn assert_start_refused(app: &App, data_dir: &std::path::Path, needle: &str) {
    let err = start_training_run(app, start_body(Some(data_dir)))
        .await
        .unwrap_err();
    assert!(matches!(err, CoreError::Config(_)), "{err}");
    assert!(err.to_string().contains(needle), "{needle:?} in: {err}");
    assert!(
        !err.to_string().contains("not installed"),
        "refused by the folder check, not the runner: {err}"
    );
}

#[test]
fn a_blank_or_missing_data_dir_means_the_default_folder() {
    let body: StartRunDto = serde_json::from_value(serde_json::json!({
        "name": "l", "target_model_id": "m", "dataset_id": "d",
        "trigger_word": "t", "preset": "fast"
    }))
    .unwrap();
    assert_eq!(body.chosen_data_dir(), None);
    let blank: StartRunDto = serde_json::from_value(serde_json::json!({
        "name": "l", "target_model_id": "m", "dataset_id": "d",
        "trigger_word": "t", "preset": "fast", "data_dir": "  "
    }))
    .unwrap();
    assert_eq!(blank.chosen_data_dir(), None);
    let set: StartRunDto = serde_json::from_value(serde_json::json!({
        "name": "l", "target_model_id": "m", "dataset_id": "d",
        "trigger_word": "t", "preset": "fast", "data_dir": " E:\\runs "
    }))
    .unwrap();
    assert_eq!(set.chosen_data_dir(), Some(PathBuf::from("E:\\runs")));
}

#[test]
fn a_blank_or_missing_init_lora_means_a_fresh_lora() {
    let body: StartRunDto = serde_json::from_value(serde_json::json!({
        "name": "l", "target_model_id": "m", "dataset_id": "d",
        "trigger_word": "t", "preset": "fast"
    }))
    .unwrap();
    assert_eq!(body.chosen_init_lora(), None);
    let blank: StartRunDto = serde_json::from_value(serde_json::json!({
        "name": "l", "target_model_id": "m", "dataset_id": "d",
        "trigger_word": "t", "preset": "fast", "init_lora_model_id": "  "
    }))
    .unwrap();
    assert_eq!(blank.chosen_init_lora(), None);
    let set: StartRunDto = serde_json::from_value(serde_json::json!({
        "name": "l", "target_model_id": "m", "dataset_id": "d",
        "trigger_word": "t", "preset": "fast", "init_lora_model_id": " lora-1 "
    }))
    .unwrap();
    assert_eq!(set.chosen_init_lora().as_deref(), Some("lora-1"));
}

#[tokio::test]
async fn start_run_refuses_a_relative_data_dir() {
    let (app, _tmp) = loaded_app().await;
    assert_start_refused(&app, std::path::Path::new("runs\\here"), "absolute").await;
}

#[tokio::test]
async fn start_run_refuses_a_whole_drive() {
    let (app, tmp) = loaded_app().await;
    let drive = tmp.path().ancestors().last().unwrap().to_path_buf();
    assert_start_refused(&app, &drive, "whole drive").await;
}

#[tokio::test]
async fn start_run_refuses_a_data_dir_in_the_model_store() {
    let (app, _tmp) = loaded_app().await;
    let store = app.config.store_path.clone();
    assert_start_refused(&app, &store, "model store").await;
    assert_start_refused(&app, &store.join("runs"), "model store").await;
}

#[tokio::test]
async fn start_run_refuses_a_data_dir_overlapping_a_dataset() {
    let (app, tmp) = loaded_app().await;
    let media = tmp.path().join("media");
    let source = media.join("src");
    let job = app
        .db
        .jobs()
        .insert(NewJob::new("dataset_prep"))
        .await
        .unwrap();
    let work = tmp.path().join("frames").join(&job.id);
    app.db
        .datasets()
        .create(crate::db::NewDataset {
            name: "Neighbour".into(),
            mode: crate::db::DatasetMode::Frames,
            source_root: source.to_string_lossy().into_owned(),
            prep_job_id: Some(job.id.clone()),
            work_dir: Some(work.to_string_lossy().into_owned()),
        })
        .await
        .unwrap();
    // Inside, equal to, or holding the source; inside the work folder.
    for dir in [
        source.join("runs"),
        source.clone(),
        media,
        work.join("runs"),
    ] {
        assert_start_refused(&app, &dir, "Neighbour").await;
    }
}

#[tokio::test]
async fn start_run_refuses_a_data_dir_inside_another_runs_folder() {
    let (app, tmp) = loaded_app().await;
    let earlier = tmp.path().join("runs").join("earlier-run");
    app.db
        .training_runs()
        .create(new_run(&earlier))
        .await
        .unwrap();
    assert_start_refused(&app, &earlier, "Earlier").await;
    assert_start_refused(&app, &earlier.join("nested"), "Earlier").await;
}

/// A folder that breaks no rule — holding other runs' folders is what
/// the default root does — reaches the runner, which then refuses for
/// its own reason (no trainer in a throwaway app).
#[tokio::test]
async fn start_run_accepts_a_folder_that_breaks_no_rule() {
    let (app, tmp) = loaded_app().await;
    let runs = tmp.path().join("runs");
    app.db
        .training_runs()
        .create(new_run(&runs.join("earlier-run")))
        .await
        .unwrap();
    let err = start_training_run(&app, start_body(Some(&runs)))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("not installed"), "{err}");
}

/// Purge removes the folder recorded on the row — and nothing at the
/// derived default path, which may belong to nobody.
#[tokio::test]
async fn purging_a_run_deletes_its_stored_folder_only() {
    let (app, tmp) = loaded_app().await;
    let (run, stored) = cancelled_run_in(&app, &tmp.path().join("elsewhere")).await;
    std::fs::write(stored.join("train.log"), b"log").unwrap();
    let derived = app.training_runner.default_work_dir(&run.id);
    std::fs::create_dir_all(&derived).unwrap();
    std::fs::write(derived.join("keep.txt"), b"keep").unwrap();

    delete_training_run(&app, &run.id, true).await.unwrap();

    assert!(!stored.exists(), "the stored folder is purged");
    assert!(
        derived.join("keep.txt").exists(),
        "the derived path is untouched"
    );
}

/// A cancelled run whose recorded folder is `<parent>/<run id>`
/// (created).
async fn cancelled_run_in(
    app: &App,
    parent: &std::path::Path,
) -> (crate::db::TrainingRun, PathBuf) {
    let run = app
        .db
        .training_runs()
        .create(new_run(std::path::Path::new("")))
        .await
        .unwrap();
    let stored = parent.join(&run.id);
    std::fs::create_dir_all(&stored).unwrap();
    app.db
        .training_runs()
        .set_work_dir(&run.id, &stored.to_string_lossy())
        .await
        .unwrap();
    app.db
        .training_runs()
        .set_state(&run.id, crate::db::RunState::Cancelled)
        .await
        .unwrap();
    (reload_run(app, &run.id).await.unwrap(), stored)
}

/// A refused purge deletes nothing — neither the folder nor the row.
async fn assert_purge_refused(app: &App, run: &crate::db::TrainingRun, needle: &str) {
    let err = delete_training_run(app, &run.id, true).await.unwrap_err();
    assert!(matches!(err, CoreError::Config(_)), "{err}");
    assert!(err.to_string().contains(needle), "{needle:?} in: {err}");
    assert!(
        app.db.training_runs().get(&run.id).await.unwrap().is_some(),
        "the row stays so the user sees why"
    );
}

/// The review's data-loss path: a dataset's frames ended up inside a
/// run's folder. Purging the run must not take them along.
#[tokio::test]
async fn purging_a_run_that_holds_a_datasets_frames_is_refused() {
    let (app, tmp) = loaded_app().await;
    let (run, stored) = cancelled_run_in(&app, &tmp.path().join("runs")).await;
    let work = stored.join("frames").join("job-x");
    let frame = work.join("f.png");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(&frame, b"frame").unwrap();
    app.db
        .datasets()
        .create(crate::db::NewDataset {
            name: "Nested".into(),
            mode: crate::db::DatasetMode::Frames,
            source_root: tmp.path().join("src").to_string_lossy().into_owned(),
            prep_job_id: None,
            work_dir: Some(work.to_string_lossy().into_owned()),
        })
        .await
        .unwrap();

    assert_purge_refused(&app, &run, "Nested").await;
    assert!(frame.exists(), "the dataset's frames survive");
}

/// A row pointing at a folder not named after the run (edited, or
/// corrupted) is never purged.
#[tokio::test]
async fn purging_a_folder_not_named_after_the_run_is_refused() {
    let (app, tmp) = loaded_app().await;
    let (run, _stored) = cancelled_run_in(&app, &tmp.path().join("runs")).await;
    let foreign = tmp.path().join("someone-elses");
    std::fs::create_dir_all(&foreign).unwrap();
    std::fs::write(foreign.join("keep.txt"), b"keep").unwrap();
    app.db
        .training_runs()
        .set_work_dir(&run.id, &foreign.to_string_lossy())
        .await
        .unwrap();
    let run = reload_run(&app, &run.id).await.unwrap();

    assert_purge_refused(&app, &run, "not named after the run").await;
    assert!(foreign.join("keep.txt").exists());
}

/// A junction inside the run folder is removed as a link: the folder it
/// points at, and its files, stay.
#[cfg(windows)]
#[tokio::test]
async fn purging_a_run_leaves_a_junction_target_alone() {
    let (app, tmp) = loaded_app().await;
    let (run, stored) = cancelled_run_in(&app, &tmp.path().join("runs")).await;
    let target = tmp.path().join("precious");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("keep.txt"), b"keep").unwrap();
    let linked = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(stored.join("link"))
        .arg(&target)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !linked {
        eprintln!("skipped: cannot create a junction here");
        return;
    }

    delete_training_run(&app, &run.id, true).await.unwrap();

    assert!(!stored.exists(), "the run folder is purged");
    assert!(
        target.join("keep.txt").exists(),
        "the junction target survives"
    );
}

/// Plan 10 fix: a dataset prep may not store its frames in a training
/// run's folder (recorded or derived) or inside it — purging the run
/// would delete them.
#[tokio::test]
async fn submit_job_refuses_a_data_dir_in_a_training_run_folder() {
    let (app, tmp) = loaded_app().await;
    let (_run, stored) = cancelled_run_in(&app, &tmp.path().join("runs")).await;
    let legacy = app
        .db
        .training_runs()
        .create(crate::db::NewTrainingRun {
            name: "Legacy".into(),
            ..new_run(std::path::Path::new(""))
        })
        .await
        .unwrap();
    let derived = app.paths.training_dir().join(&legacy.id);
    for (dir, needle) in [
        (stored.clone(), "Earlier"),
        (stored.join("frames"), "Earlier"),
        (derived.join("frames"), "Legacy"),
    ] {
        let err = submit_job(&app, prep_body(&tmp, &dir)).await.unwrap_err();
        assert!(matches!(err, CoreError::Config(_)), "{err}");
        assert!(err.to_string().contains(needle), "{needle:?} in: {err}");
    }
    assert!(app
        .db
        .jobs()
        .list(&JobFilter::default())
        .await
        .unwrap()
        .is_empty());
}

/// Holding run folders is fine: the prep's own folder
/// `<data_dir>/<job id>` is a sibling of theirs.
#[tokio::test]
async fn submit_job_accepts_a_data_dir_holding_run_folders() {
    let (app, tmp) = loaded_app().await;
    let runs = tmp.path().join("runs");
    cancelled_run_in(&app, &runs).await;
    submit_job(&app, prep_body(&tmp, &runs)).await.unwrap();
}

fn prep_body(tmp: &tempfile::TempDir, data_dir: &std::path::Path) -> SubmitJobDto {
    SubmitJobDto {
        job_type: "dataset_prep".into(),
        capability: None,
        runtime_id: None,
        model_id: None,
        vram_needed_mb: 0,
        agent_session: false,
        session_id: None,
        params: serde_json::json!({
            "root": tmp.path().join("src").to_string_lossy(),
            "data_dir": data_dir.to_string_lossy(),
        }),
    }
}
