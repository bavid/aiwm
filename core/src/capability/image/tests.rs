use super::*;

const DEFAULT_DIM: u32 = ImageDefaults::STANDARD.dim;
const DEFAULT_STEPS: u32 = ImageDefaults::STANDARD.steps;

#[test]
fn from_params_fills_defaults_and_resolves_a_seed() {
    let r = ImageRequest::from_params(&serde_json::json!({ "prompt": "  a cat  " })).unwrap();
    assert_eq!(r.prompt, "a cat");
    assert_eq!(r.negative, "");
    assert_eq!(r.width, DEFAULT_DIM);
    assert_eq!(r.height, DEFAULT_DIM);
    assert_eq!(r.steps, DEFAULT_STEPS);
    assert_eq!(r.sampler, ImageDefaults::STANDARD.sampler);
    assert!(r.seed >= 0);
}

#[test]
fn from_params_rejects_a_blank_prompt() {
    assert!(ImageRequest::from_params(&serde_json::json!({})).is_err());
    assert!(ImageRequest::from_params(&serde_json::json!({ "prompt": "   " })).is_err());
}

#[test]
fn from_params_clamps_and_rounds() {
    let r = ImageRequest::from_params(&serde_json::json!({
        "prompt": "x",
        "width": 5000,       // over the max
        "height": 999,       // rounds to a multiple of 8
        "steps": 9000,       // over the max
        "cfg": 0.1,          // under the min
    }))
    .unwrap();
    assert_eq!(r.width, MAX_DIM);
    assert_eq!(r.height, 1000);
    assert_eq!(r.steps, MAX_STEPS);
    assert_eq!(r.cfg, MIN_CFG);
}

#[test]
fn an_explicit_seed_is_kept() {
    let r =
        ImageRequest::from_params(&serde_json::json!({ "prompt": "x", "seed": 12345 })).unwrap();
    assert_eq!(r.seed, 12345);
}

#[test]
fn apply_to_pins_resolved_values_without_dropping_engine_metadata() {
    let mut params = serde_json::json!({ "prompt": "a dog", "vram_needed_mb": 8000 });
    let r = ImageRequest::from_params(&params).unwrap();
    r.apply_to(&mut params);

    assert_eq!(params["seed"], r.seed);
    assert_eq!(params["width"], DEFAULT_DIM);
    // The engine's own key survived.
    assert_eq!(params["vram_needed_mb"], 8000);
}

#[test]
fn encoder_name_heuristics_split_t5_from_clip_l() {
    assert!(name_is_t5("t5xxl_fp8_e4m3fn.safetensors"));
    assert!(name_is_t5("t5-v1_1-xxl-encoder-Q8_0.gguf"));
    assert!(!name_is_t5("clip_l.safetensors"));

    assert!(name_is_clip_l("clip_l.safetensors"));
    assert!(name_is_clip_l("CLIP-L.safetensors"));
    assert!(!name_is_clip_l("t5xxl_fp8.safetensors"));
    // A combined-name file must not be claimed as CLIP-L.
    assert!(!name_is_clip_l("clip_t5_combined.safetensors"));
}

#[tokio::test]
async fn resolve_flux_companions_needs_all_three() {
    use crate::db::{Database, NewModel};

    let db = Database::connect_in_memory().await.unwrap();
    let add = |name: &str, role: &str| {
        let (name, role) = (name.to_string(), role.to_string());
        let db = db.clone();
        async move {
            db.models()
                .insert(NewModel {
                    name: name.clone(),
                    format: "safetensors".into(),
                    file_path: format!("E:\\AI\\models\\image\\x\\{name}"),
                    size_bytes: 1_000,
                    source: "manual".into(),
                    roles: vec![role],
                    ..NewModel::default()
                })
                .await
                .unwrap();
        }
    };

    let err = resolve_flux_companions(&db).await.unwrap_err();
    assert!(err.to_string().contains("T5"), "{err}");

    add("t5xxl_fp8.safetensors", "text_encoder").await;
    assert!(resolve_flux_companions(&db)
        .await
        .unwrap_err()
        .to_string()
        .contains("CLIP-L"));

    add("clip_l.safetensors", "text_encoder").await;
    assert!(resolve_flux_companions(&db)
        .await
        .unwrap_err()
        .to_string()
        .contains("VAE"));

    add("ae.safetensors", "vae").await;
    let c = resolve_flux_companions(&db).await.unwrap();
    assert_eq!(c.t5, "t5xxl_fp8.safetensors");
    assert_eq!(c.clip_l, "clip_l.safetensors");
    assert_eq!(c.vae, "ae.safetensors");

    // FLUX.2's VAE shares the same `vae` role -- must not be mistaken for
    // FLUX.1's own, regardless of which was imported more recently.
    add("flux2-vae.safetensors", "vae").await;
    let c = resolve_flux_companions(&db).await.unwrap();
    assert_eq!(c.vae, "ae.safetensors");
}

#[tokio::test]
async fn resolve_flux2_klein_companions_needs_both_and_ignores_flux1s() {
    use crate::db::{Database, NewModel};

    let db = Database::connect_in_memory().await.unwrap();
    let add = |name: &str, role: &str| {
        let (name, role) = (name.to_string(), role.to_string());
        let db = db.clone();
        async move {
            db.models()
                .insert(NewModel {
                    name: name.clone(),
                    format: "safetensors".into(),
                    file_path: format!("E:\\AI\\models\\image\\x\\{name}"),
                    size_bytes: 1_000,
                    source: "manual".into(),
                    roles: vec![role],
                    ..NewModel::default()
                })
                .await
                .unwrap();
        }
    };

    // FLUX.1's own encoder/VAE are in the library too -- must be skipped.
    add("t5xxl_fp8.safetensors", "text_encoder").await;
    add("ae.safetensors", "vae").await;

    let err = resolve_flux2_klein_companions(&db).await.unwrap_err();
    assert!(err.to_string().contains("Qwen3"), "{err}");

    add("qwen_3_8b_fp8mixed.safetensors", "text_encoder").await;
    let err = resolve_flux2_klein_companions(&db).await.unwrap_err();
    assert!(err.to_string().contains("VAE"), "{err}");

    add("flux2-vae.safetensors", "vae").await;
    let c = resolve_flux2_klein_companions(&db).await.unwrap();
    assert_eq!(c.clip, "qwen_3_8b_fp8mixed.safetensors");
    assert_eq!(c.vae, "flux2-vae.safetensors");

    // FLUX.2's *edit* VAE shares the same `vae` role too -- generation
    // must not pick it up even though it's also flux2-family.
    add("full_encoder_small_decoder.safetensors", "vae").await;
    let c = resolve_flux2_klein_companions(&db).await.unwrap();
    assert_eq!(c.vae, "flux2-vae.safetensors");
}

#[tokio::test]
async fn resolve_flux2_klein_edit_companions_needs_its_own_vae_not_the_generation_one() {
    use crate::db::{Database, NewModel};

    let db = Database::connect_in_memory().await.unwrap();
    let add = |name: &str, role: &str| {
        let (name, role) = (name.to_string(), role.to_string());
        let db = db.clone();
        async move {
            db.models()
                .insert(NewModel {
                    name: name.clone(),
                    format: "safetensors".into(),
                    file_path: format!("E:\\AI\\models\\image\\x\\{name}"),
                    size_bytes: 1_000,
                    source: "manual".into(),
                    roles: vec![role],
                    ..NewModel::default()
                })
                .await
                .unwrap();
        }
    };

    // FLUX.1's encoder/VAE and FLUX.2's plain generation VAE are all in
    // the library -- none of them satisfy an edit request.
    add("t5xxl_fp8.safetensors", "text_encoder").await;
    add("ae.safetensors", "vae").await;
    add("qwen_3_8b_fp8mixed.safetensors", "text_encoder").await;
    add("flux2-vae.safetensors", "vae").await;

    let err = resolve_flux2_klein_edit_companions(&db).await.unwrap_err();
    assert!(err.to_string().contains("edit VAE"), "{err}");

    add("full_encoder_small_decoder.safetensors", "vae").await;
    let c = resolve_flux2_klein_edit_companions(&db).await.unwrap();
    assert_eq!(c.clip, "qwen_3_8b_fp8mixed.safetensors");
    assert_eq!(c.vae, "full_encoder_small_decoder.safetensors");
}

#[test]
fn source_image_round_trips_and_marks_the_request_as_an_edit() {
    let none = ImageRequest::from_params(&serde_json::json!({ "prompt": "x" })).unwrap();
    assert_eq!(none.source_image, None);

    let mut params = serde_json::json!({ "prompt": "  make the hair blonde  ", "source_image": "  C:\\shots\\a.png  " });
    let r = ImageRequest::from_params(&params).unwrap();
    assert_eq!(r.source_image.as_deref(), Some("C:\\shots\\a.png"));
    r.apply_to(&mut params);
    assert_eq!(params["source_image"], "C:\\shots\\a.png");
}

#[tokio::test]
async fn run_edit_refuses_a_non_flux2_model() {
    use crate::db::{Database, NewJob, NewModel};
    use crate::runtime::ComfyUiAdapter;

    let db = Database::connect_in_memory().await.unwrap();
    let model = db
        .models()
        .insert(NewModel {
            name: "SDXL Base 1.0".into(),
            format: "safetensors".into(),
            file_path: "E:\\AI\\models\\image\\sdxl.safetensors".into(),
            size_bytes: 1_000,
            source: "manual".into(),
            family: Some("sdxl".into()),
            ..NewModel::default()
        })
        .await
        .unwrap();
    let job = db.jobs().insert(NewJob::new("image")).await.unwrap();
    let (_cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
    let comfy = std::sync::Arc::new(ComfyUiAdapter::with_launch(
        db.clone(),
        None,
        crate::runtime::ComfyDirs {
            base: std::env::temp_dir(),
            output: std::env::temp_dir(),
            models_store: std::env::temp_dir(),
        },
    ));
    let req = ImageRequest::from_params(&serde_json::json!({
        "prompt": "make the hair blonde",
        "source_image": "C:\\nope.png"
    }))
    .unwrap();

    let err = run(
        &db,
        &comfy,
        std::path::Path::new("/tmp/out"),
        &job.id,
        &model,
        req,
        cancel_rx,
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("FLUX.2"), "{err}");
}

#[test]
fn reference_image_round_trips_with_its_weight() {
    let none = ImageRequest::from_params(&serde_json::json!({ "prompt": "x" })).unwrap();
    assert_eq!(none.reference_image, None);
    assert_eq!(none.reference_weight, DEFAULT_REFERENCE_WEIGHT);

    let mut params = serde_json::json!({
        "prompt": "portrait of Kira the ranger",
        "reference_image": "  job-earlier-portrait  ",
        "reference_weight": 5.0, // over the max
    });
    let r = ImageRequest::from_params(&params).unwrap();
    assert_eq!(r.reference_image.as_deref(), Some("job-earlier-portrait"));
    assert_eq!(r.reference_weight, MAX_REFERENCE_WEIGHT);
    r.apply_to(&mut params);
    assert_eq!(params["reference_image"], "job-earlier-portrait");
    assert_eq!(params["reference_weight"], MAX_REFERENCE_WEIGHT);
}

#[tokio::test]
async fn resolve_ipadapter_companions_needs_both_files() {
    use crate::db::{Database, NewModel};

    let db = Database::connect_in_memory().await.unwrap();
    let err = resolve_ipadapter_companions(&db).await.unwrap_err();
    assert!(err.to_string().contains("CLIP vision"), "{err}");

    db.models()
        .insert(NewModel {
            name: "CLIP-ViT-H-14".into(),
            format: "safetensors".into(),
            file_path: "E:\\AI\\models\\image\\clip_vision\\clip-h.safetensors".into(),
            size_bytes: 1_000,
            source: "manual".into(),
            roles: vec!["clip_vision".into()],
            ..NewModel::default()
        })
        .await
        .unwrap();
    let err = resolve_ipadapter_companions(&db).await.unwrap_err();
    assert!(err.to_string().contains("IP-Adapter"), "{err}");

    db.models()
        .insert(NewModel {
            name: "IPAdapter Plus SDXL".into(),
            format: "safetensors".into(),
            file_path: "E:\\AI\\models\\image\\ipadapter\\ip-plus-sdxl.safetensors".into(),
            size_bytes: 1_000,
            source: "manual".into(),
            roles: vec!["ip_adapter".into()],
            ..NewModel::default()
        })
        .await
        .unwrap();
    let ok = resolve_ipadapter_companions(&db).await.unwrap();
    assert_eq!(ok.clip_vision, "clip-h.safetensors");
    assert_eq!(ok.ipadapter, "ip-plus-sdxl.safetensors");
}

#[tokio::test]
async fn run_reference_refuses_plain_flux1() {
    use crate::db::{Database, NewJob, NewModel};
    use crate::runtime::ComfyUiAdapter;

    let db = Database::connect_in_memory().await.unwrap();
    let model = db
        .models()
        .insert(NewModel {
            name: "Flux1-dev Q8".into(),
            format: "gguf".into(),
            file_path: "E:\\AI\\models\\image\\diffusion_models\\flux1-dev-Q8_0.gguf".into(),
            size_bytes: 1_000,
            source: "manual".into(),
            family: Some("flux".into()),
            ..NewModel::default()
        })
        .await
        .unwrap();
    let job = db.jobs().insert(NewJob::new("image")).await.unwrap();
    let (_cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
    let comfy = std::sync::Arc::new(ComfyUiAdapter::with_launch(
        db.clone(),
        None,
        crate::runtime::ComfyDirs {
            base: std::env::temp_dir(),
            output: std::env::temp_dir(),
            models_store: std::env::temp_dir(),
        },
    ));
    let req = ImageRequest::from_params(&serde_json::json!({
        "prompt": "Kira the ranger in a tavern",
        "reference_image": "job-earlier-portrait"
    }))
    .unwrap();

    let err = run(
        &db,
        &comfy,
        std::path::Path::new("/tmp/out"),
        &job.id,
        &model,
        req,
        cancel_rx,
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("FLUX.1"), "{err}");
}

/// The reference path's IP-Adapter pair is SDXL's
/// (`ip-adapter-plus_sdxl_vit-h`); on an SD 1.5 UNet its cross-attention
/// shapes do not match, so an SD 1.5 reference render is refused up front
/// with a reason, before anything is staged or queued on ComfyUI.
#[tokio::test]
async fn run_reference_refuses_sd15_before_staging_anything() {
    use crate::db::{Database, NewJob, NewModel};
    use crate::runtime::ComfyUiAdapter;

    let db = Database::connect_in_memory().await.unwrap();
    let model = db
        .models()
        .insert(NewModel {
            name: "Stable Diffusion 1.5".into(),
            format: "safetensors".into(),
            file_path: "E:\\AI\\models\\image\\checkpoints\\v1-5-pruned-emaonly.safetensors".into(),
            size_bytes: 1_000,
            source: "manual".into(),
            family: Some("sd15".into()),
            ..NewModel::default()
        })
        .await
        .unwrap();
    let job = db.jobs().insert(NewJob::new("image")).await.unwrap();
    let (_cancel_tx, cancel_rx) = tokio::sync::watch::channel(false);
    let comfy = std::sync::Arc::new(ComfyUiAdapter::with_launch(
        db.clone(),
        None,
        crate::runtime::ComfyDirs {
            base: std::env::temp_dir(),
            output: std::env::temp_dir(),
            models_store: std::env::temp_dir(),
        },
    ));
    let req = ImageRequest::for_model(
        &serde_json::json!({
            "prompt": "Kira the ranger in a tavern",
            "reference_image": "job-earlier-portrait"
        }),
        &model,
    )
    .unwrap();

    let err = run(
        &db,
        &comfy,
        std::path::Path::new("/tmp/out"),
        &job.id,
        &model,
        req,
        cancel_rx,
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("SD 1.5"), "{err}");
}

// --- Hi-Res-Fix (Plan 3 Task 6) ---------------------------------------

#[test]
fn from_params_reads_hires_defaults() {
    let r = ImageRequest::from_params(&serde_json::json!({
        "prompt": "x",
        "steps": 20,
        "hires": {}
    }))
    .unwrap();
    let h = r.hires.expect("hires requested");
    assert_eq!(h.scale_by, DEFAULT_HIRES_SCALE);
    assert_eq!(h.denoise, DEFAULT_HIRES_DENOISE);
    // The default second pass runs half the first pass's steps.
    assert_eq!(h.steps, 10);
    assert_eq!(h.upscale_method, HiresFix::DEFAULT_METHOD);
}

#[test]
fn from_params_clamps_the_hires_knobs() {
    let high = ImageRequest::from_params(&serde_json::json!({
        "prompt": "x",
        "steps": 150,
        "hires": { "scale_by": 5.0, "denoise": 0.99, "steps": 500 }
    }))
    .unwrap()
    .hires
    .expect("hires requested");
    assert_eq!(high.scale_by, MAX_HIRES_SCALE);
    assert_eq!(high.denoise, MAX_HIRES_DENOISE);
    assert_eq!(high.steps, MAX_HIRES_STEPS);

    let low = ImageRequest::from_params(&serde_json::json!({
        "prompt": "x",
        "steps": 4,
        "hires": { "scale_by": 1.0, "denoise": 0.0, "steps": 1 }
    }))
    .unwrap()
    .hires
    .expect("hires requested");
    assert_eq!(low.scale_by, MIN_HIRES_SCALE);
    assert_eq!(low.denoise, MIN_HIRES_DENOISE);
    assert_eq!(low.steps, MIN_HIRES_STEPS);

    // Half of a 4-step first pass is under the floor — the default is
    // clamped exactly the way an explicit value is.
    let floor = ImageRequest::from_params(&serde_json::json!({
        "prompt": "x",
        "steps": 4,
        "hires": {}
    }))
    .unwrap()
    .hires
    .expect("hires requested");
    assert_eq!(floor.steps, MIN_HIRES_STEPS);
}

#[test]
fn from_params_keeps_known_upscale_methods_and_falls_back_otherwise() {
    let known = ImageRequest::from_params(&serde_json::json!({
        "prompt": "x",
        "hires": { "upscale_method": "  BICUBIC  " }
    }))
    .unwrap()
    .hires
    .expect("hires requested");
    assert_eq!(known.upscale_method, "bicubic");

    let unknown = ImageRequest::from_params(&serde_json::json!({
        "prompt": "x",
        "hires": { "upscale_method": "lanczos" }
    }))
    .unwrap()
    .hires
    .expect("hires requested");
    assert_eq!(unknown.upscale_method, HiresFix::DEFAULT_METHOD);
}

#[test]
fn from_params_has_no_hires_when_absent_null_or_malformed() {
    let absent = ImageRequest::from_params(&serde_json::json!({ "prompt": "x" })).unwrap();
    assert_eq!(absent.hires, None);

    let null =
        ImageRequest::from_params(&serde_json::json!({ "prompt": "x", "hires": null })).unwrap();
    assert_eq!(null.hires, None);

    let malformed =
        ImageRequest::from_params(&serde_json::json!({ "prompt": "x", "hires": 1.5 })).unwrap();
    assert_eq!(malformed.hires, None);
}

/// An *edit* has no canvas of its own to upscale — `run_edit` builds its
/// `EditInputs` without a `hires` field at all — so carrying a parsed
/// `HiresFix` past the parse boundary would only make `final_size` and the
/// VRAM plan lie about a second pass that never runs.
#[test]
fn from_params_drops_hires_for_an_edit_request() {
    let r = ImageRequest::from_params(&serde_json::json!({
        "prompt": "make it snow",
        "width": 1024,
        "height": 1024,
        "source_image": "job-abc",
        "hires": { "scale_by": 1.5, "denoise": 0.45 }
    }))
    .unwrap();
    assert_eq!(r.hires, None);
    assert_eq!(r.final_size(), (1024, 1024));

    // And the drop is visible to callers: `apply_to` writes it back.
    let mut params = serde_json::json!({
        "prompt": "make it snow",
        "source_image": "job-abc",
        "hires": { "scale_by": 1.5 }
    });
    r.apply_to(&mut params);
    assert_eq!(params["hires"], Value::Null);
    assert!(params.get("output_width").is_none());
}

/// A reference-anchored render deliberately trades resolution for
/// character consistency (`run_reference` pins `hires: None`), so the
/// request must not advertise a second pass either.
#[test]
fn from_params_drops_hires_for_a_reference_request() {
    let r = ImageRequest::from_params(&serde_json::json!({
        "prompt": "the same fox, on a boat",
        "width": 1024,
        "height": 1024,
        "reference_image": "job-abc",
        "hires": { "scale_by": 2.0, "denoise": 0.45 }
    }))
    .unwrap();
    assert_eq!(r.hires, None);
    assert_eq!(r.final_size(), (1024, 1024));
}

#[test]
fn apply_to_round_trips_hires() {
    let mut params = serde_json::json!({
        "prompt": "x",
        "width": 1024,
        "height": 1024,
        "steps": 20,
        "hires": { "scale_by": 1.75, "denoise": 0.3 }
    });
    let r = ImageRequest::from_params(&params).unwrap();
    r.apply_to(&mut params);

    assert_eq!(params["hires"]["scale_by"], 1.75);
    assert_eq!(params["hires"]["denoise"], 0.3);
    assert_eq!(params["hires"]["steps"], 10);
    assert_eq!(params["hires"]["upscale_method"], HiresFix::DEFAULT_METHOD);
    // The result card reads the finished pixel size from here.
    assert_eq!(params["output_width"], 1792);
    assert_eq!(params["output_height"], 1792);

    // Re-parsing the written-back params yields the same request.
    let again = ImageRequest::from_params(&params).unwrap();
    assert_eq!(again, r);
}

#[test]
fn apply_to_writes_a_null_hires_when_there_is_none() {
    let mut params = serde_json::json!({ "prompt": "x", "hires": { "scale_by": 1.5 } });
    let mut r = ImageRequest::from_params(&params).unwrap();
    r.hires = None;
    r.apply_to(&mut params);
    assert_eq!(params["hires"], Value::Null);
    assert!(params.get("output_width").is_none());
}

#[test]
fn final_size_follows_the_latent_upscale() {
    let size = |width: u32, height: u32, scale: f64| {
        ImageRequest::from_params(&serde_json::json!({
            "prompt": "x",
            "width": width,
            "height": height,
            "hires": { "scale_by": scale }
        }))
        .unwrap()
        .final_size()
    };

    // 1024 px = 128 latent units; 128 × 1.5 = 192 → 1536 px.
    assert_eq!(size(1024, 1024, 1.5), (1536, 1536));
    // 1000 px = 125 latent units; 125 × 1.5 = 187.5 → round 188 → 1504 px.
    assert_eq!(size(1000, 1000, 1.5), (1504, 1504));
    assert_eq!(size(1024, 768, 2.0), (2048, 1536));
    // 125 × 1.25 = 156.25 → 156 → 1248 px. The pipeline layer owns this
    // formula now, so there is exactly one of it: a pixel-space variant
    // would say 1250 (or 1264 once snapped to 16).
    assert_eq!(size(1000, 1000, 1.25), (1248, 1248));
    assert_eq!(
        size(1000, 1000, 1.25),
        (
            pipeline::latent_upscaled_px(1000, 1.25),
            pipeline::latent_upscaled_px(1000, 1.25)
        )
    );

    // No Hi-Res-Fix → the requested size *is* the final size.
    let plain = ImageRequest::from_params(&serde_json::json!({
        "prompt": "x",
        "width": 1024,
        "height": 768
    }))
    .unwrap();
    assert_eq!(plain.final_size(), (1024, 768));
}

// --- Krea 2 ---------------------------------------------------------------

async fn add_companion(db: &Database, name: &str, role: &str) {
    db.models()
        .insert(crate::db::NewModel {
            name: name.to_string(),
            format: "safetensors".into(),
            file_path: format!("E:\\AI\\models\\image\\x\\{name}"),
            size_bytes: 1_000,
            source: "manual".into(),
            roles: vec![role.to_string()],
            ..crate::db::NewModel::default()
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn resolve_krea2_companions_needs_its_own_encoder_and_vae() {
    let db = Database::connect_in_memory().await.unwrap();
    // FLUX.1's and FLUX.2's companions are no substitute.
    add_companion(&db, "t5xxl_fp8.safetensors", "text_encoder").await;
    add_companion(&db, "qwen_3_8b_fp8mixed.safetensors", "text_encoder").await;
    add_companion(&db, "ae.safetensors", "vae").await;
    add_companion(&db, "flux2-vae.safetensors", "vae").await;

    let err = resolve_krea2_companions(&db).await.unwrap_err().to_string();
    assert!(err.contains("qwen3vl_4b_fp8_scaled.safetensors"), "{err}");
    assert!(err.contains("Models \u{2192} Packages"), "{err}");

    add_companion(&db, "qwen3vl_4b_fp8_scaled.safetensors", "text_encoder").await;
    let err = resolve_krea2_companions(&db).await.unwrap_err().to_string();
    assert!(err.contains("qwen_image_vae.safetensors"), "{err}");
    assert!(err.contains("Models \u{2192} Packages"), "{err}");

    add_companion(&db, "qwen_image_vae.safetensors", "vae").await;
    let c = resolve_krea2_companions(&db).await.unwrap();
    assert_eq!(c.clip, "qwen3vl_4b_fp8_scaled.safetensors");
    assert_eq!(c.vae, "qwen_image_vae.safetensors");
}

#[tokio::test]
async fn klein_and_krea2_each_pick_their_own_qwen_encoder_when_both_are_installed() {
    let db = Database::connect_in_memory().await.unwrap();
    // `for_role` lists by name, and `qwen3vl…` sorts before `qwen_3_8b…`.
    add_companion(&db, "qwen3vl_4b_fp8_scaled.safetensors", "text_encoder").await;
    add_companion(&db, "qwen_3_8b_fp8mixed.safetensors", "text_encoder").await;
    add_companion(&db, "qwen_image_vae.safetensors", "vae").await;
    add_companion(&db, "flux2-vae.safetensors", "vae").await;
    add_companion(&db, "full_encoder_small_decoder.safetensors", "vae").await;

    let klein = resolve_flux2_klein_companions(&db).await.unwrap();
    assert_eq!(klein.clip, "qwen_3_8b_fp8mixed.safetensors");
    assert_eq!(klein.vae, "flux2-vae.safetensors");
    let edit = resolve_flux2_klein_edit_companions(&db).await.unwrap();
    assert_eq!(edit.clip, "qwen_3_8b_fp8mixed.safetensors");
    let krea = resolve_krea2_companions(&db).await.unwrap();
    assert_eq!(krea.clip, "qwen3vl_4b_fp8_scaled.safetensors");
    assert_eq!(krea.vae, "qwen_image_vae.safetensors");
}

#[tokio::test]
async fn klein_does_not_settle_for_the_krea2_encoder_alone() {
    let db = Database::connect_in_memory().await.unwrap();
    add_companion(&db, "qwen3vl_4b_fp8_scaled.safetensors", "text_encoder").await;
    add_companion(&db, "flux2-vae.safetensors", "vae").await;
    let err = resolve_flux2_klein_companions(&db).await.unwrap_err();
    assert!(err.to_string().contains("Qwen3"), "{err}");
}

#[test]
fn the_render_line_calls_krea2s_knob_cfg() {
    assert_eq!(cfg_label(Recipe::Krea2), "cfg");
    assert_eq!(cfg_label(Recipe::Checkpoint), "cfg");
    assert_eq!(cfg_label(Recipe::Flux2KleinGguf), "cfg");
    assert_eq!(cfg_label(Recipe::FluxGguf), "guidance");
    assert_eq!(cfg_label(Recipe::Flux2KleinSafetensors), "guidance");
}

/// A library row as a Civitai import leaves it: no family, no base
/// family, and a real file at `path`.
async fn unrecorded_checkpoint(db: &Database, name: &str, path: &str) -> Model {
    db.models()
        .insert(crate::db::NewModel {
            name: name.into(),
            format: "safetensors".into(),
            file_path: path.into(),
            size_bytes: 1_000,
            source: "civitai".into(),
            roles: vec!["base_diffusion".into()],
            ..crate::db::NewModel::default()
        })
        .await
        .unwrap()
}

fn offline_comfy(db: &Database) -> Arc<ComfyUiAdapter> {
    Arc::new(ComfyUiAdapter::with_launch(
        db.clone(),
        None,
        crate::runtime::ComfyDirs {
            base: std::env::temp_dir(),
            output: std::env::temp_dir(),
            models_store: std::env::temp_dir(),
        },
    ))
}

async fn render(db: &Database, model: &Model, params: serde_json::Value) -> String {
    let job = db
        .jobs()
        .insert(crate::db::NewJob::new("image"))
        .await
        .unwrap();
    let (_cancel_tx, cancel_rx) = watch::channel(false);
    let req = ImageRequest::for_model(&params, model).unwrap();
    run(
        db,
        &offline_comfy(db),
        Path::new("/tmp/out"),
        &job.id,
        model,
        req,
        cancel_rx,
    )
    .await
    .unwrap_err()
    .to_string()
}

const KREA2_KEYS: &[&str] = &[
    "blocks.0.attn.gate.weight",
    "txtfusion.projector.weight",
    "first.weight",
];

#[tokio::test]
async fn a_krea2_file_without_any_recorded_family_renders_as_krea2() {
    let dir = tempfile::tempdir().unwrap();
    let path = super::super::image_route::tests::write_safetensors(
        dir.path(),
        "civitai_2997637.safetensors",
        KREA2_KEYS,
    );
    let db = Database::connect_in_memory().await.unwrap();
    let model = unrecorded_checkpoint(&db, "Lustify Krea", &path).await;
    // No companions installed: the Krea 2 recipe asks for its encoder
    // before anything is queued — not the checkpoint graph's CLIP error.
    let err = render(&db, &model, serde_json::json!({ "prompt": "a fox" })).await;
    assert!(err.contains("qwen3vl_4b_fp8_scaled.safetensors"), "{err}");
}

#[tokio::test]
async fn a_diffusion_only_file_of_an_unknown_base_fails_before_queueing() {
    let dir = tempfile::tempdir().unwrap();
    let path = super::super::image_route::tests::write_safetensors(
        dir.path(),
        "mystery_v1.safetensors",
        &["layers.0.attn.qkv.weight", "final_layer.weight"],
    );
    let db = Database::connect_in_memory().await.unwrap();
    let model = unrecorded_checkpoint(&db, "Mystery v1", &path).await;
    let err = render(&db, &model, serde_json::json!({ "prompt": "a fox" })).await;
    assert!(
        err.contains("\u{201c}Mystery v1\u{201d} holds only a diffusion model"),
        "{err}"
    );
}

#[tokio::test]
async fn a_krea2_file_known_only_by_its_header_gets_the_turbo_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let path = super::super::image_route::tests::write_safetensors(
        dir.path(),
        "civitai_2997637.safetensors",
        KREA2_KEYS,
    );
    let db = Database::connect_in_memory().await.unwrap();
    let model = unrecorded_checkpoint(&db, "civitai_2997637", &path).await;
    let r = ImageRequest::for_library_model(&serde_json::json!({ "prompt": "a fox" }), &model)
        .await
        .unwrap();
    assert_eq!((r.steps, r.cfg, r.scheduler.as_str()), (8, 1.0, "simple"));
}

#[tokio::test]
async fn run_reference_refuses_krea2_before_staging_anything() {
    let dir = tempfile::tempdir().unwrap();
    let path = super::super::image_route::tests::write_safetensors(
        dir.path(),
        "civitai_2997637.safetensors",
        KREA2_KEYS,
    );
    let db = Database::connect_in_memory().await.unwrap();
    let model = unrecorded_checkpoint(&db, "Lustify Krea", &path).await;
    let err = render(
        &db,
        &model,
        serde_json::json!({
            "prompt": "Kira the ranger",
            "reference_image": "job-earlier-portrait"
        }),
    )
    .await;
    assert!(err.contains("Krea 2"), "{err}");
    assert!(err.contains("character-consistent"), "{err}");
}

#[tokio::test]
async fn flux1_does_not_take_the_qwen_image_vae_for_its_own() {
    let db = Database::connect_in_memory().await.unwrap();
    add_companion(&db, "t5xxl_fp8.safetensors", "text_encoder").await;
    add_companion(&db, "clip_l.safetensors", "text_encoder").await;
    // Krea 2's VAE shares the `vae` role; on its own it must not be taken.
    add_companion(&db, "qwen_image_vae.safetensors", "vae").await;
    let err = resolve_flux_companions(&db).await.unwrap_err();
    assert!(err.to_string().contains("VAE"), "{err}");
    add_companion(&db, "ae.safetensors", "vae").await;
    assert_eq!(
        resolve_flux_companions(&db).await.unwrap().vae,
        "ae.safetensors"
    );
}
