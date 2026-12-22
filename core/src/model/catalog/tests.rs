use super::*;
use crate::model::ModelKind;

#[test]
fn every_entry_is_internally_consistent() {
    for m in KNOWN_MODELS {
        assert_eq!(m.sha256.len(), 64, "{}: sha256 not 64 hex chars", m.id);
        assert!(m.sha256.chars().all(|c| c.is_ascii_hexdigit()), "{}", m.id);
        assert!(m.size_bytes > 0, "{}", m.id);
        // A small allowlist of hosts trusted to serve immutable, versioned
        // release assets -- not "any https URL" (Hugging Face's own
        // `resolve/<rev>/` path is itself one such immutable-per-revision
        // scheme; a GitHub release asset URL is the same idea).
        let trusted_host = m.url.starts_with("https://huggingface.co/")
            || (m.url.starts_with("https://github.com/") && m.url.contains("/releases/download/"));
        assert!(trusted_host, "{}: url is not from a trusted host", m.id);
        assert!(m.url.ends_with(m.file), "{}: url/file mismatch", m.id);
        // The declared kind must parse back to a real ModelKind.
        assert!(ModelKind::from_hint(m.kind).is_some(), "{}: bad kind", m.id);
        assert!(
            matches!(m.media, "image" | "video" | "voice" | "training"),
            "{}: bad media",
            m.id
        );
    }
}

#[test]
fn ids_are_unique() {
    let mut ids: Vec<_> = KNOWN_MODELS.iter().map(|m| m.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), KNOWN_MODELS.len());
}

#[test]
fn find_by_sha256_is_case_insensitive() {
    let got = find_by_sha256("31E35C80FC4829D14F90153F4C74CD59C90B779F6AFE05A74CD6120B893F7E5B");
    assert_eq!(got.map(|m| m.id), Some("sdxl-base-1.0"));
    assert!(find_by_sha256("deadbeef").is_none());
}

#[test]
fn exactly_one_default_base_model_per_group() {
    let base_image = KNOWN_MODELS
        .iter()
        .filter(|m| matches!(m.kind, "checkpoint" | "diffusion_model") && m.is_default)
        .count();
    assert_eq!(base_image, 1, "exactly one default image base model");

    let base_video = KNOWN_MODELS
        .iter()
        .filter(|m| m.kind == "video" && m.is_default)
        .count();
    assert_eq!(base_video, 1, "exactly one default video base model");

    let base_voice = KNOWN_MODELS
        .iter()
        .filter(|m| m.kind == "voice_model" && m.is_default)
        .count();
    assert_eq!(base_voice, 1, "exactly one default voice base model");

    // Companions (vae/text_encoder/voice_data/dia_engine/dia_codec) are
    // required, not alternatives -- none of them should be marked "the
    // pick". Dia's own 9+3 files have no single "the pick" at all: every
    // one of them is a required sibling, not an alternative to another.
    assert!(KNOWN_MODELS
        .iter()
        .filter(|m| matches!(
            m.kind,
            "vae"
                | "text_encoder"
                | "voice_data"
                | "dia_engine"
                | "dia_codec"
                | "wd_tagger"
                | "florence2_engine"
                | "qwen_vl_engine"
        ))
        .all(|m| !m.is_default));
}

#[test]
fn every_stack_member_id_resolves_to_a_real_known_model() {
    for s in MODEL_STACKS {
        assert!(!s.member_ids.is_empty(), "{}: empty stack", s.id);
        for id in s.member_ids {
            assert!(
                KNOWN_MODELS.iter().any(|m| &m.id == id),
                "{}: member {id:?} is not in KNOWN_MODELS",
                s.id
            );
        }
    }
}

#[test]
fn stack_ids_are_unique_and_the_base_model_matches_its_media() {
    let mut ids: Vec<_> = MODEL_STACKS.iter().map(|s| s.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), MODEL_STACKS.len());

    // Only the *base* model (first member) has to match the stack's
    // declared media -- a companion can be shared across media (LTX's
    // video stack borrows Flux's image-tagged T5 text encoder).
    for s in MODEL_STACKS {
        let base_id = s.member_ids[0];
        let base = KNOWN_MODELS.iter().find(|m| m.id == base_id).unwrap();
        assert_eq!(
            base.media, s.media,
            "{}: base model {base_id:?} is {} media, stack is {}",
            s.id, base.media, s.media
        );
    }
}

#[test]
fn exactly_one_default_stack_per_media() {
    for media in ["image", "video", "voice", "training"] {
        let count = MODEL_STACKS
            .iter()
            .filter(|s| s.media == media && s.is_default)
            .count();
        assert_eq!(
            count, 1,
            "media {media} should have exactly one default stack"
        );
    }
}

#[test]
fn featured_ids_are_unique_and_every_entry_is_consistent() {
    let mut ids: Vec<_> = FEATURED_MODELS.iter().map(|m| m.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), FEATURED_MODELS.len());

    for m in FEATURED_MODELS {
        assert!(matches!(m.role, "chat" | "coding"), "{}: bad role", m.id);
        assert_eq!(
            m.repo.matches('/').count(),
            1,
            "{}: repo must be owner/repo",
            m.id
        );
        assert!(m.typical_vram_mb > 0, "{}", m.id);
        assert!(!m.quant_hint.is_empty(), "{}", m.id);
        assert!(!m.license.is_empty(), "{}", m.id);
        assert!(!m.note.is_empty(), "{}", m.id);
        assert!(
            m.import_roles.contains(&"chat"),
            "{}: chat.cpp only imports as chat",
            m.id
        );
    }
}

#[test]
fn exactly_one_default_featured_model_per_role() {
    for role in ["chat", "coding"] {
        let count = FEATURED_MODELS
            .iter()
            .filter(|m| m.role == role && m.is_default)
            .count();
        assert_eq!(count, 1, "role {role} should have exactly one default");
    }
}

#[test]
fn dia_stack_bundles_all_nine_engine_files_and_all_three_codec_files() {
    let stack = MODEL_STACKS.iter().find(|s| s.id == "dia").unwrap();
    assert_eq!(stack.media, "voice");
    assert!(!stack.is_default, "kokoro-en stays the default voice stack");

    let engine_count = stack
        .member_ids
        .iter()
        .filter(|id| {
            KNOWN_MODELS
                .iter()
                .find(|m| &m.id == *id)
                .is_some_and(|m| m.kind == "dia_engine")
        })
        .count();
    let codec_count = stack
        .member_ids
        .iter()
        .filter(|id| {
            KNOWN_MODELS
                .iter()
                .find(|m| &m.id == *id)
                .is_some_and(|m| m.kind == "dia_codec")
        })
        .count();
    // Every dia_engine/dia_codec catalog entry belongs to this one stack
    // -- so these counts double as "the whole catalogue is bundled".
    let total_engine = KNOWN_MODELS
        .iter()
        .filter(|m| m.kind == "dia_engine")
        .count();
    let total_codec = KNOWN_MODELS
        .iter()
        .filter(|m| m.kind == "dia_codec")
        .count();
    assert_eq!(engine_count, 9);
    assert_eq!(engine_count, total_engine);
    assert_eq!(codec_count, 3);
    assert_eq!(codec_count, total_codec);
    assert_eq!(stack.member_ids.len(), 12);
}

#[test]
fn dia_catalog_entries_are_all_apache_or_mit_and_never_claim_freeform_emotion_tags() {
    for m in KNOWN_MODELS
        .iter()
        .filter(|m| matches!(m.kind, "dia_engine" | "dia_codec"))
    {
        assert!(
            matches!(m.license, "Apache-2.0" | "MIT"),
            "{}: unexpected license {}",
            m.id,
            m.license
        );
        // Dia cannot perform a freeform stage direction like "(angry)"
        // from text -- individual file notes must never imply otherwise.
        assert!(
            !m.note.to_lowercase().contains("(angry)"),
            "{}: note must not imply freeform emotion tags work",
            m.id
        );
    }
}

fn stack(id: &str) -> &'static ModelStack {
    MODEL_STACKS
        .iter()
        .find(|s| s.id == id)
        .unwrap_or_else(|| panic!("stack {id:?} missing"))
}

fn member(id: &str) -> &'static KnownModel {
    KNOWN_MODELS.iter().find(|m| m.id == id).unwrap()
}

#[test]
fn sha256_values_are_unique_so_an_import_matches_exactly_one_entry() {
    let mut shas: Vec<String> = KNOWN_MODELS
        .iter()
        .map(|m| m.sha256.to_ascii_lowercase())
        .collect();
    shas.sort_unstable();
    shas.dedup();
    assert_eq!(shas.len(), KNOWN_MODELS.len());
}

#[test]
fn the_training_category_holds_the_three_captioner_stacks_wd_tagger_first() {
    let training: Vec<&str> = MODEL_STACKS
        .iter()
        .filter(|s| s.media == "training")
        .map(|s| s.id)
        .collect();
    assert_eq!(training, ["wd-tagger", "florence2-large", "qwen2.5-vl-7b"]);
    assert!(
        stack("wd-tagger").is_default,
        "the WD tagger is recommended"
    );
    assert!(!stack("florence2-large").is_default);
    assert!(!stack("qwen2.5-vl-7b").is_default);
}

#[test]
fn the_wd_tagger_stack_is_the_two_existing_catalog_files() {
    let s = stack("wd-tagger");
    assert_eq!(
        s.member_ids,
        [
            "wd-eva02-large-tagger-v3-model",
            "wd-eva02-large-tagger-v3-tags"
        ]
    );
    let files: Vec<&str> = s.member_ids.iter().map(|id| member(id).file).collect();
    assert_eq!(files, ["model.onnx", "selected_tags.csv"]);
}

/// Every file of a directory-shaped captioner kind belongs to its one
/// stack (nothing half-listed), and the stack carries exactly the files
/// its `from_pretrained` loader reads.
fn assert_directory_stack(stack_id: &str, kind: &str, expected_files: &[&str]) {
    let s = stack(stack_id);
    let mut files: Vec<&str> = s.member_ids.iter().map(|id| member(id).file).collect();
    files.sort_unstable();
    let mut expected = expected_files.to_vec();
    expected.sort_unstable();
    assert_eq!(files, expected, "{stack_id}");
    for id in s.member_ids {
        assert_eq!(member(id).kind, kind, "{id}");
        assert_eq!(member(id).media, "training", "{id}");
    }
    let total = KNOWN_MODELS.iter().filter(|m| m.kind == kind).count();
    assert_eq!(
        total,
        s.member_ids.len(),
        "{kind}: every file is in the stack"
    );
}

/// The converted checkpoint `Florence2ForConditionalGeneration` +
/// `AutoProcessor` load natively (transformers 5.x) -- no remote code.
#[test]
fn the_florence2_stack_is_the_native_checkpoint_without_any_python() {
    assert_directory_stack(
        "florence2-large",
        "florence2_engine",
        &[
            "added_tokens.json",
            "config.json",
            "generation_config.json",
            "merges.txt",
            "model.safetensors",
            "preprocessor_config.json",
            "processor_config.json",
            "special_tokens_map.json",
            "tokenizer.json",
            "tokenizer_config.json",
            "vocab.json",
        ],
    );
    for m in KNOWN_MODELS.iter().filter(|m| m.kind == "florence2_engine") {
        assert!(
            !m.file.to_ascii_lowercase().ends_with(".py"),
            "{}: no remote code in the Florence-2 stack",
            m.id
        );
        assert_eq!(m.repo, "florence-community/Florence-2-large", "{}", m.id);
        assert!(
            m.url
                .contains("/resolve/4271c66b88cdbc05735372ec13b2360108de5317/"),
            "{}: pinned to the converted checkpoint's commit",
            m.id
        );
    }
    let weights = member("florence2-large-model");
    assert_eq!(
        weights.sha256,
        "7715423d6549bf1e71188bdd84f4ac960cc0597886af24a5ef7b66f128660685"
    );
    assert_eq!(weights.size_bytes, 1_553_541_016);
}

#[test]
fn the_qwen_vl_stack_bundles_all_five_shards_and_the_processor_files() {
    assert_directory_stack(
        "qwen2.5-vl-7b",
        "qwen_vl_engine",
        &[
            "chat_template.json",
            "config.json",
            "generation_config.json",
            "merges.txt",
            "model-00001-of-00005.safetensors",
            "model-00002-of-00005.safetensors",
            "model-00003-of-00005.safetensors",
            "model-00004-of-00005.safetensors",
            "model-00005-of-00005.safetensors",
            "model.safetensors.index.json",
            "preprocessor_config.json",
            "tokenizer.json",
            "tokenizer_config.json",
            "vocab.json",
        ],
    );
}

/// Remote code and weights must never change under us: every file of a
/// directory-shaped captioner (and the WD tagger pair) is fetched from
/// one pinned 40-hex commit, never a moving branch like `main`.
#[test]
fn captioner_engine_urls_are_pinned_to_one_commit_per_repo() {
    for kind in ["florence2_engine", "qwen_vl_engine", "wd_tagger"] {
        let mut commits: Vec<&str> = Vec::new();
        for m in KNOWN_MODELS.iter().filter(|m| m.kind == kind) {
            let prefix = format!("https://huggingface.co/{}/resolve/", m.repo);
            let rest = m
                .url
                .strip_prefix(&prefix)
                .unwrap_or_else(|| panic!("{}: unexpected url {}", m.id, m.url));
            let (commit, file) = rest.split_once('/').unwrap();
            assert_eq!(file, m.file, "{}", m.id);
            assert_eq!(commit.len(), 40, "{}: not a commit: {commit}", m.id);
            assert!(
                commit
                    .chars()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
                "{}: not a commit: {commit}",
                m.id
            );
            assert!(m.note.contains(commit), "{}: note names the commit", m.id);
            commits.push(commit);
        }
        commits.sort_unstable();
        commits.dedup();
        assert_eq!(
            commits.len(),
            1,
            "{kind}: one revision for the whole directory"
        );
    }
}

#[test]
fn captioner_licenses_match_their_model_cards() {
    for m in KNOWN_MODELS {
        let expected = match m.kind {
            "florence2_engine" => "MIT",
            "qwen_vl_engine" | "wd_tagger" => "Apache-2.0",
            _ => continue,
        };
        assert_eq!(m.license, expected, "{}", m.id);
    }
}

#[test]
fn colibri_ids_are_unique_and_every_entry_is_consistent() {
    let mut ids: Vec<_> = COLIBRI_MODELS.iter().map(|m| m.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), COLIBRI_MODELS.len());

    for m in COLIBRI_MODELS {
        assert_eq!(
            m.repo.matches('/').count(),
            1,
            "{}: repo must be owner/repo",
            m.id
        );
        assert!(m.ram_estimate_mb > 0, "{}", m.id);
        assert!(m.disk_estimate_bytes > 0, "{}", m.id);
        assert!(!m.license.is_empty(), "{}", m.id);
        assert!(!m.note.is_empty(), "{}", m.id);
    }
}

/// Krea 2: the three files of Comfy-Org's own text-to-image template,
/// pinned to `Comfy-Org/Krea-2` commit e5ea8b4d, sizes and SHA-256 as the
/// Hugging Face tree lists them.
#[test]
fn krea2_stack_is_the_turbo_model_its_qwen3_vl_encoder_and_the_qwen_image_vae() {
    const REV: &str = "e5ea8b4dd7f38f348b138eb0fe29f92c0e367e96";
    let s = stack("krea2");
    assert_eq!(s.label, "Krea 2");
    assert_eq!(s.media, "image");
    assert!(!s.is_default, "SDXL stays the default image stack");
    assert_eq!(
        s.member_ids,
        &[
            "krea2-turbo-fp8",
            "qwen3vl-4b-krea2-encoder",
            "qwen-image-vae"
        ]
    );

    let cases = [
        (
            "krea2-turbo-fp8",
            "diffusion_model",
            Some("krea2"),
            "diffusion_models/krea2_turbo_fp8_scaled.safetensors",
            13_141_730_784,
            "eb4dd8c612cfd10f64f25b057e6e6bbcb5737c94a7372177e456dbf7579502f1",
        ),
        (
            "qwen3vl-4b-krea2-encoder",
            "text_encoder",
            None,
            "text_encoders/qwen3vl_4b_fp8_scaled.safetensors",
            5_242_467_968,
            "54bd5144df0bbc25dd6ccadfcb826b521445a1b06ae5a42570bdd2974ca87094",
        ),
        (
            "qwen-image-vae",
            "vae",
            None,
            "vae/qwen_image_vae.safetensors",
            253_806_246,
            "a70580f0213e67967ee9c95f05bb400e8fb08307e017a924bf3441223e023d1f",
        ),
    ];
    for (id, kind, family, path, size, sha) in cases {
        let m = member(id);
        assert_eq!(m.kind, kind, "{id}");
        assert_eq!(m.family, family, "{id}");
        assert_eq!(m.media, "image", "{id}");
        assert!(!m.is_default, "{id}");
        assert_eq!(m.repo, "Comfy-Org/Krea-2", "{id}");
        assert_eq!(
            m.url,
            format!("https://huggingface.co/Comfy-Org/Krea-2/resolve/{REV}/{path}"),
            "{id}"
        );
        assert_eq!(m.size_bytes, size, "{id}");
        assert_eq!(m.sha256, sha, "{id}");
        assert!(m.license.contains("Krea 2"), "{id}: {}", m.license);
    }
}

/// The SD 1.5 checkpoint was downloaded from the pinned revision and
/// hashed on 2026-09-21; the SHA-256 and size agree with the Hugging
/// Face tree's `lfs.oid` / `size` for that file.
#[test]
fn sd15_stack_is_one_pinned_checkpoint_that_carries_everything() {
    let s = stack("sd15");
    assert_eq!(s.label, "Stable Diffusion 1.5");
    assert_eq!(s.media, "image");
    assert!(!s.is_default, "SDXL stays the default image stack");
    assert_eq!(s.member_ids, &["sd15-v1-5-emaonly"]);

    let m = member("sd15-v1-5-emaonly");
    assert_eq!(m.kind, "checkpoint");
    assert_eq!(m.family, Some("sd15"));
    assert_eq!(m.media, "image");
    assert!(!m.is_default);
    assert_eq!(m.repo, "stable-diffusion-v1-5/stable-diffusion-v1-5");
    assert_eq!(m.file, "v1-5-pruned-emaonly.safetensors");
    assert_eq!(
        m.url,
        "https://huggingface.co/stable-diffusion-v1-5/stable-diffusion-v1-5/resolve/\
             451f4fe16113bff5a5d2269ed5ad43b0592e9a14/v1-5-pruned-emaonly.safetensors"
    );
    assert_eq!(
        m.sha256,
        "6ce0161689b3853acaa03779ec93eafe75a02f4ced659bee03f50797806fa2fa"
    );
    assert_eq!(m.size_bytes, 4_265_146_304);
    assert!(
        m.license.contains("CreativeML Open RAIL-M"),
        "{}",
        m.license
    );
    assert_eq!(
        find_by_sha256(m.sha256).map(|k| k.id),
        Some("sd15-v1-5-emaonly")
    );
}
