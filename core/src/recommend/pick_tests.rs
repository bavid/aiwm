use super::*;
use crate::registry::{Gated, RemoteFormat};

/// The card this app is built on: RTX 4080 SUPER.
const CARD_MB: u64 = 16_376;
const GIB: u64 = 1024 * MIB;

fn repo(id: &str, task: Option<&str>, tags: &[&str], files: &[(&str, f64)]) -> RemoteModelDetails {
    RemoteModelDetails {
        model: RemoteModel {
            id: id.into(),
            name: None,
            author: None,
            downloads: 10_000,
            likes: 100,
            trending_score: None,
            created_at: None,
            last_modified: None,
            pipeline_tag: task.map(str::to_string),
            library_name: None,
            gated: Gated::No,
            license: None,
            base_model: None,
            tags: tags.iter().map(|t| t.to_string()).collect(),
            param_count: None,
            arch: None,
            ctx_max: Some(32_768),
            precision: None,
            format: RemoteFormat::Other,
            nsfw: false,
            preview_image_url: None,
            previews: Vec::new(),
            allow_commercial_use: Vec::new(),
            model_kind_hint: None,
            base_model_family: None,
        },
        revision: "rev1".into(),
        files: files
            .iter()
            .map(|(path, gib)| RemoteFile {
                path: (*path).into(),
                size: (gib * GIB as f64) as u64,
                sha256: Some("a".repeat(64)),
                quant: None,
                shard: path.contains("-of-").then_some((1, 2)),
                download_url: None,
                pickle_scan_result: None,
                virus_scan_result: None,
            })
            .collect(),
        versions: Vec::new(),
    }
}

fn path_of(d: &RemoteModelDetails, want: Want) -> Option<String> {
    best_file(d, want, CARD_MB).map(|f| f.path)
}

const LLM: Option<&str> = Some("text-generation");
const T2I: Option<&str> = Some("text-to-image");
const T2V: Option<&str> = Some("text-to-video");

#[test]
fn the_largest_quant_that_fits_wins() {
    let d = repo(
        "x/Model-24B-GGUF",
        LLM,
        &["gguf"],
        &[
            ("m-Q3_K_M.gguf", 10.7),
            ("m-Q4_K_M.gguf", 13.3),
            ("m-Q8_0.gguf", 23.3),
        ],
    );
    let f = best_file(&d, Want::Llm, CARD_MB).unwrap();
    assert_eq!(f.path, "m-Q4_K_M.gguf");
    assert_eq!(f.model_type, "chat");
    assert_eq!(
        f.download_url,
        "https://huggingface.co/x/Model-24B-GGUF/resolve/rev1/m-Q4_K_M.gguf"
    );
    assert!(f.vram_mb.unwrap() <= compat::usable_on_card_mb(CARD_MB));
}

#[test]
fn a_file_as_big_as_the_card_is_no_suggestion() {
    // 14.5 GB of weights leave no room for the context.
    let d = repo("x/Big-GGUF", LLM, &["gguf"], &[("m-Q4_K_M.gguf", 14.5)]);
    assert_eq!(path_of(&d, Want::Llm), None);
}

#[test]
fn a_big_model_is_not_offered_as_a_two_bit_quant() {
    let d = repo(
        "x/Model-35B-GGUF",
        LLM,
        &["gguf"],
        &[
            ("m-UD-IQ2_M.gguf", 11.0),
            ("m_Q2_K.gguf", 12.0),
            ("m-TQ1_0.gguf", 9.0),
            ("m-Q4_K_M.gguf", 20.0),
        ],
    );
    assert_eq!(path_of(&d, Want::Llm), None);
}

#[test]
fn companions_shards_and_full_precision_are_not_the_model() {
    let d = repo(
        "x/Vision-7B-GGUF",
        Some("image-text-to-text"),
        &["gguf"],
        &[
            ("mmproj-F16.gguf", 1.3),
            ("m-imatrix.gguf", 5.0),
            ("BF16/m-7b.gguf", 14.0),
            ("m-Q8_0-00001-of-00002.gguf", 6.0),
            ("m-Q6_K.gguf", 5.8),
        ],
    );
    assert_eq!(path_of(&d, Want::Llm).as_deref(), Some("m-Q6_K.gguf"));
}

#[test]
fn full_precision_is_fine_when_it_is_all_there_is() {
    let d = repo("x/Tiny", None, &["gguf"], &[("tiny-f16.gguf", 2.5)]);
    assert_eq!(path_of(&d, Want::Llm).as_deref(), Some("tiny-f16.gguf"));
}

#[test]
fn a_gguf_that_is_no_chat_model_is_dropped() {
    for task in ["text-to-image", "feature-extraction", "text-to-speech"] {
        let d = repo("x/Other", Some(task), &["gguf"], &[("m-Q4_K_M.gguf", 4.0)]);
        assert_eq!(path_of(&d, Want::Llm), None, "{task}");
    }
}

#[test]
fn an_sdxl_checkpoint_is_found_between_the_parts() {
    let d = repo(
        "x/Realistic-XL",
        T2I,
        &["base_model:finetune:stabilityai/stable-diffusion-xl-base-1.0"],
        &[
            ("unet/diffusion_pytorch_model.safetensors", 9.6),
            ("text_encoder_2/model.safetensors", 2.6),
            ("realistic-lora.safetensors", 1.4),
            ("realistic.ckpt", 6.5),
            ("realistic.safetensors", 6.5),
        ],
    );
    let f = best_file(&d, Want::Image, CARD_MB).unwrap();
    assert_eq!(f.path, "realistic.safetensors");
    assert_eq!(f.model_type, "checkpoint");
    assert!(f.family.unwrap().contains("XL"));
}

#[test]
fn a_checkpoint_may_mention_its_baked_vae() {
    let d = repo("x/Mix", T2I, &[], &[("mixXL_bakedvae.safetensors", 6.5)]);
    assert!(path_of(&d, Want::Image).is_some());
}

#[test]
fn an_encoder_never_passes_for_the_image_model() {
    let d = repo(
        "Comfy-Org/Flux-2-Klein-4B",
        T2I,
        &[],
        &[
            ("split_files/text_encoders/qwen_3_4b.safetensors", 7.5),
            (
                "split_files/diffusion_models/flux-2-klein-4b.safetensors",
                7.2,
            ),
        ],
    );
    let f = best_file(&d, Want::Image, CARD_MB).unwrap();
    assert!(f.path.ends_with("flux-2-klein-4b.safetensors"));
    assert_eq!(f.model_type, "diffusion_model");
}

#[test]
fn unknown_and_special_purpose_image_models_are_dropped() {
    let file = [("model-fp8.safetensors", 7.0)];
    for id in [
        "x/Some-New-Image-Model",
        "x/sdxl-controlnet-canny",
        "x/FLUX.1-Kontext-dev",
        "x/sdxl-inpainting",
        "x/FLUX.2-dev",
    ] {
        assert_eq!(
            path_of(&repo(id, T2I, &[], &file), Want::Image),
            None,
            "{id}"
        );
    }
}

#[test]
fn krea_2_fp8_still_fits_this_card() {
    let d = repo(
        "Comfy-Org/Krea-2",
        T2I,
        &[],
        &[("krea2_fp8.safetensors", 12.24)],
    );
    assert!(path_of(&d, Want::Image).is_some());
}

#[test]
fn video_takes_the_5b_and_leaves_the_14b() {
    let d = repo(
        "Comfy-Org/Wan-2.2",
        T2V,
        &[],
        &[
            (
                "diffusion_models/wan2.2_t2v_low_noise_14B_fp8.safetensors",
                7.0,
            ),
            ("diffusion_models/wan2.2_ti2v_5B_fp8.safetensors", 5.0),
            ("text_encoders/umt5_xxl_fp8.safetensors", 6.3),
        ],
    );
    let f = best_file(&d, Want::Video, CARD_MB).unwrap();
    assert!(f.path.contains("ti2v_5B"));
    assert_eq!(f.model_type, "video");
    assert_eq!(
        path_of(&d, Want::Image),
        None,
        "a video model is no image model"
    );
}

#[test]
fn a_lora_needs_a_base_this_app_runs() {
    let files = [("style.safetensors", 0.2)];
    let sdxl = repo("n/pixel-art-xl", T2I, &["lora"], &files);
    let f = best_file(&sdxl, Want::Lora, 0).unwrap();
    assert_eq!((f.model_type, f.vram_mb), ("lora", None));
    assert_eq!(verdict(&f, CARD_MB), FitVerdict::Green);

    let other = repo("n/qwen-image-style", T2I, &["lora"], &files);
    assert_eq!(best_file(&other, Want::Lora, 0), None);
}

#[test]
fn without_a_known_card_the_smallest_file_is_named_and_not_judged() {
    let d = repo(
        "x/M-GGUF",
        LLM,
        &["gguf"],
        &[("m-Q8_0.gguf", 8.0), ("m-Q4_K_M.gguf", 4.4)],
    );
    let f = best_file(&d, Want::Llm, 0).unwrap();
    assert_eq!(f.path, "m-Q4_K_M.gguf");
    assert_eq!(verdict(&f, 0), FitVerdict::Unknown);
}

#[test]
fn an_image_file_needs_its_familys_headroom_not_a_chat_context() {
    let d = repo("x/Realistic-XL", T2I, &[], &[("r.safetensors", 6.5)]);
    let (need, fit) = judge(&d.model, "r.safetensors", d.files[0].size, CARD_MB);
    assert_eq!(need, 6_656 + 2_048);
    assert_eq!(fit, FitVerdict::Green);
}

#[test]
fn the_wan_5b_this_app_ships_with_is_not_called_too_big() {
    let d = repo(
        "Comfy-Org/Wan-2.2",
        T2V,
        &[],
        &[("wan2.2_ti2v_5B_fp16.safetensors", 9.31)],
    );
    let f = best_file(&d, Want::Video, CARD_MB).unwrap();
    assert!(matches!(verdict(&f, CARD_MB), FitVerdict::Yellow { .. }));
}

#[test]
fn a_draft_head_or_an_unlabelled_lora_is_not_the_model() {
    let mut d = repo(
        "x/M-27B-GGUF",
        LLM,
        &["gguf"],
        &[("M-FastMTP-32K.gguf", 0.9)],
    );
    d.model.param_count = Some(27_000_000_000);
    assert_eq!(path_of(&d, Want::Llm), None);

    let style = repo(
        "x/animal-photography",
        T2I,
        &["base_model:black-forest-labs/FLUX.1-dev"],
        &[("animal-photography.safetensors", 1.3)],
    );
    assert_eq!(path_of(&style, Want::Image), None);
}

#[test]
fn a_search_hit_is_judged_by_its_parameters() {
    let with = |params: Option<u64>, format, precision: Option<&str>| {
        let mut m = repo("x/M", LLM, &[], &[]).model;
        m.param_count = params;
        m.format = format;
        m.precision = precision.map(str::to_string);
        judge_hit(&m, CARD_MB).map(|(_, fit)| fit)
    };
    let small = with(Some(8_000_000_000), RemoteFormat::Gguf, None);
    assert_eq!(small, Some(FitVerdict::Green));
    let large = with(Some(70_000_000_000), RemoteFormat::Gguf, None);
    assert!(matches!(large, Some(FitVerdict::Red { .. })));
    assert_eq!(with(None, RemoteFormat::Gguf, None), None);
    assert_eq!(with(Some(1), RemoteFormat::Safetensors, Some("U4")), None);
}

#[test]
fn only_files_a_workflow_can_load_are_suggested() {
    let flux = "base_model:black-forest-labs/FLUX.1-dev";
    let only = |id: &str, tags: &[&str], file: &str| {
        path_of(&repo(id, T2I, tags, &[(file, 8.0)]), Want::Image).is_some()
    };
    assert!(!only("x/F", &[flux], "flux1-dev-fp8.safetensors"));
    assert!(only("x/F", &[flux], "flux1-dev-Q5_K_S.gguf"));
    assert!(only("x/Krea-2", &[], "krea2_turbo_fp8.safetensors"));
    assert!(!only("x/Krea-2", &[], "krea2_turbo-Q5_K_S.gguf"));
    assert!(!only(
        "x/flux2-klein-9b",
        &[],
        "flux2-klein-9b-nf4.safetensors"
    ));
}

#[test]
fn an_xl_quant_of_a_language_model_is_not_sdxl() {
    let d = repo("x/M-GGUF", LLM, &["gguf"], &[("m-Q6_K_XL.gguf", 13.8)]);
    let (need, fit) = judge(&d.model, "m-Q6_K_XL.gguf", d.files[0].size, CARD_MB);
    let (same, _) = judge(&d.model, "m-Q6_K.gguf", d.files[0].size, CARD_MB);
    assert_eq!(need, same);
    assert!(matches!(fit, FitVerdict::Red { .. }));
}

#[test]
fn a_companion_word_inside_the_models_own_name_is_fine() {
    for file in [
        "M-NEO-Imatrix-Q4_K_M.gguf",
        "M-lorablated-Q4_K_M.gguf",
        "M-MTP-Q4_K_M.gguf",
    ] {
        let d = repo("x/M-GGUF", LLM, &["gguf"], &[(file, 5.0)]);
        assert_eq!(path_of(&d, Want::Llm).as_deref(), Some(file));
    }
    for file in [
        "imatrix-M.gguf",
        "M-lora.gguf",
        "mmproj-M-f16.gguf",
        "M-mtp.gguf",
    ] {
        let d = repo("x/M-GGUF", LLM, &["gguf"], &[(file, 5.0)]);
        assert_eq!(path_of(&d, Want::Llm), None, "{file}");
    }
}

#[test]
fn a_hit_that_only_fits_at_three_bit_is_not_called_too_big() {
    let mut m = repo("x/Coder-30B-GGUF", LLM, &["gguf"], &[]).model;
    m.param_count = Some(30_500_000_000);
    m.format = RemoteFormat::Gguf;
    let (_, fit) = judge_hit(&m, CARD_MB).unwrap();
    assert!(!matches!(fit, FitVerdict::Red { .. }), "{fit:?}");
}
