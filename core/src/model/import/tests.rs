use std::io::Write;

use super::*;
use crate::db::Database;

/// A tiny but valid GGUF v3 with a few metadata keys and two tensors.
fn gguf_bytes(name: &str) -> Vec<u8> {
    let mut kv = Vec::new();
    let gstr = |b: &mut Vec<u8>, s: &str| {
        b.extend_from_slice(&(s.len() as u64).to_le_bytes());
        b.extend_from_slice(s.as_bytes());
    };
    let kv_str = |b: &mut Vec<u8>, key: &str, val: &str| {
        gstr(b, key);
        b.extend_from_slice(&8u32.to_le_bytes());
        gstr(b, val);
    };
    let kv_u32 = |b: &mut Vec<u8>, key: &str, val: u32| {
        gstr(b, key);
        b.extend_from_slice(&4u32.to_le_bytes());
        b.extend_from_slice(&val.to_le_bytes());
    };
    kv_str(&mut kv, "general.architecture", "llama");
    kv_str(&mut kv, "general.name", name);
    kv_u32(&mut kv, "general.file_type", 15); // Q4_K_M
    kv_u32(&mut kv, "llama.block_count", 2);
    kv_u32(&mut kv, "llama.embedding_length", 64);
    kv_u32(&mut kv, "llama.attention.head_count", 4);
    kv_u32(&mut kv, "llama.attention.head_count_kv", 2);

    let mut tensors = Vec::new();
    for (n, dims) in [
        ("token_embd.weight", [64u64, 100]),
        ("blk.0.ffn.weight", [64, 64]),
    ] {
        gstr(&mut tensors, n);
        tensors.extend_from_slice(&2u32.to_le_bytes());
        for d in dims {
            tensors.extend_from_slice(&d.to_le_bytes());
        }
        tensors.extend_from_slice(&0u32.to_le_bytes());
        tensors.extend_from_slice(&0u64.to_le_bytes());
    }

    let mut out = Vec::new();
    out.extend_from_slice(&0x4655_4747u32.to_le_bytes());
    out.extend_from_slice(&3u32.to_le_bytes());
    out.extend_from_slice(&2u64.to_le_bytes()); // tensor count
    out.extend_from_slice(&7u64.to_le_bytes()); // kv count
    out.extend_from_slice(&kv);
    out.extend_from_slice(&tensors);
    out
}

fn write(dir: &Path, name: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::File::create(&p)
        .unwrap()
        .write_all(&gguf_bytes("Test Model 7B"))
        .unwrap();
    p
}

/// A `.safetensors` whose header the importer *can't* parse (raw bytes).
fn write_safetensors(dir: &Path, name: &str, body: &[u8]) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, body).unwrap();
    p
}

/// A `.safetensors` with a real header: one BF16 weight of `params` elements.
fn write_real_safetensors(dir: &Path, name: &str, params: u64) -> PathBuf {
    let header = serde_json::json!({
        "__metadata__": { "modelspec.architecture": "flux-1-dev" },
        "w": { "dtype": "BF16", "shape": [params], "data_offsets": [0, params * 2] }
    });
    let json = serde_json::to_vec(&header).unwrap();
    let mut bytes = (json.len() as u64).to_le_bytes().to_vec();
    bytes.extend_from_slice(&json);
    bytes.extend(std::iter::repeat_n(0u8, 32));
    let p = dir.join(name);
    std::fs::write(&p, bytes).unwrap();
    p
}

fn req(source: &Path) -> ImportRequest {
    ImportRequest {
        source_path: source.to_path_buf(),
        roles: vec![],
        keep_original: false,
        model_type: None,
    }
}

#[tokio::test]
async fn import_moves_file_and_registers_model() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();
    let src = write(tmp.path(), "qwen.Q4_K_M.gguf");

    let out = import_model(
        &db,
        &store,
        ImportRequest {
            roles: vec!["coding".into()],
            ..req(&src)
        },
    )
    .await
    .unwrap();

    assert!(!out.already_present);
    assert_eq!(out.model.name, "Test Model 7B");
    assert_eq!(out.model.arch.as_deref(), Some("llama"));
    assert_eq!(out.model.quant.as_deref(), Some("Q4_K_M"));
    assert_eq!(out.model.param_count, Some(64 * 100 + 64 * 64));
    assert_eq!(out.model.roles, ["coding"]);

    // Architecture dims came off the GGUF header and feed the estimate.
    assert_eq!(out.model.n_layers, Some(2));
    assert_eq!(out.model.n_kv_heads, Some(2));
    let est = crate::compat::estimate(
        &out.model.vram_dims(),
        crate::compat::effective_ctx(out.model.ctx_max.and_then(|v| u32::try_from(v).ok())),
    );
    assert!(!est.kv_is_rough);
    assert_eq!(out.model.vram_estimate_mb, i64::try_from(est.total_mb).ok());
    assert!(out.model.vram_estimate_mb.unwrap() >= est.overhead_mb as i64);

    // A GGUF is registered as reachable by llama.cpp (passthrough — ADR-007).
    assert_eq!(out.model.runtimes, ["llamacpp"]);
    let links = db.models().links(&out.model.id).await.unwrap();
    assert_eq!(links[0].strategy, "passthrough");
    assert_eq!(links[0].link_path, out.model.file_path);

    assert!(!src.exists(), "source should have been moved");
    assert!(Path::new(&out.model.file_path).is_file());
    assert!(out.model.file_path.contains("test-model-7b"));
    assert!(out.model.file_path.replace('\\', "/").contains("/llm/"));
}

#[tokio::test]
async fn import_copy_keeps_the_original() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::connect_in_memory().await.unwrap();
    let src = write(tmp.path(), "m.gguf");

    let out = import_model(
        &db,
        &tmp.path().join("store"),
        ImportRequest {
            keep_original: true,
            ..req(&src)
        },
    )
    .await
    .unwrap();

    assert!(src.exists());
    assert!(Path::new(&out.model.file_path).is_file());
}

#[tokio::test]
async fn re_importing_the_same_bytes_is_a_noop() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();

    let a = write(tmp.path(), "a.gguf");
    let first = import_model(
        &db,
        &store,
        ImportRequest {
            keep_original: true,
            ..req(&a)
        },
    )
    .await
    .unwrap();

    let b = write(tmp.path(), "b.gguf"); // identical content
    let second = import_model(&db, &store, req(&b)).await.unwrap();

    assert!(second.already_present);
    assert_eq!(second.model.id, first.model.id);
    assert!(b.exists(), "a duplicate import must not move the file");
    assert_eq!(db.models().list().await.unwrap().len(), 1);
}

#[tokio::test]
async fn safetensors_default_to_a_checkpoint_reachable_by_comfyui() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();
    let src = write_safetensors(
        tmp.path(),
        "sd_xl_base_1.0.safetensors",
        &vec![0u8; 3_000_000],
    );

    let out = import_model(&db, &store, req(&src)).await.unwrap();

    assert_eq!(out.model.format, "safetensors");
    assert_eq!(out.model.arch, None, "the raw-bytes header is not readable");
    assert_eq!(out.model.param_count, None);
    assert_eq!(out.model.runtimes, ["comfyui"]);
    // Typed → carries the role so `Auto` image jobs find it.
    assert_eq!(out.model.roles, ["base_diffusion"]);
    assert_eq!(out.model.family.as_deref(), Some("sdxl"));
    let p = out.model.file_path.replace('\\', "/");
    assert!(
        p.contains("/image/checkpoints/sd_xl_base_1.0.safetensors"),
        "{p}"
    );
    // ~3 MB file + the SDXL headroom.
    assert!(out.model.vram_estimate_mb.unwrap() >= media_headroom_mb(Some("sdxl")));

    let links = db.models().links(&out.model.id).await.unwrap();
    assert_eq!(links[0].strategy, "extra_path");
    assert!(links[0]
        .link_path
        .replace('\\', "/")
        .ends_with("image/checkpoints"));
}

#[tokio::test]
async fn a_real_safetensors_header_fills_in_params_and_precision() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();
    let src = write_real_safetensors(tmp.path(), "flux1-dev.safetensors", 12_000_000_000);

    let out = import_model(
        &db,
        &store,
        ImportRequest {
            model_type: Some("diffusion_model".into()),
            ..req(&src)
        },
    )
    .await
    .unwrap();

    assert_eq!(out.model.param_count, Some(12_000_000_000));
    assert_eq!(out.model.quant.as_deref(), Some("BF16"));
    assert_eq!(out.model.family.as_deref(), Some("flux"));
}

#[tokio::test]
async fn a_flux_checkpoint_gets_a_bigger_headroom_and_the_family() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();
    let src = write_safetensors(tmp.path(), "flux1-dev.safetensors", &vec![0u8; 2_000_000]);

    let out = import_model(
        &db,
        &store,
        ImportRequest {
            model_type: Some("diffusion_model".into()),
            ..req(&src)
        },
    )
    .await
    .unwrap();

    assert_eq!(out.model.family.as_deref(), Some("flux"));
    assert_eq!(out.model.roles, ["base_diffusion"]);
    assert!(out.model.vram_estimate_mb.unwrap() >= media_headroom_mb(Some("flux")));
    let p = out.model.file_path.replace('\\', "/");
    assert!(p.contains("/image/diffusion_models/"), "{p}");
}

#[tokio::test]
async fn a_wan_video_model_routes_to_the_video_store_with_base_video_role() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();
    let src = write_safetensors(
        tmp.path(),
        "wan2.2_ti2v_5B_fp16.safetensors",
        &vec![0u8; 1_000_000],
    );

    let out = import_model(
        &db,
        &store,
        ImportRequest {
            model_type: Some("video".into()),
            ..req(&src)
        },
    )
    .await
    .unwrap();

    assert_eq!(out.model.family.as_deref(), Some("wan"));
    assert_eq!(out.model.roles, ["base_video"]);
    assert_eq!(out.model.runtimes, ["comfyui"]);
    let p = out.model.file_path.replace('\\', "/");
    assert!(p.contains("/video/diffusion_models/"), "{p}");
    let links = db.models().links(&out.model.id).await.unwrap();
    assert!(links[0]
        .link_path
        .replace('\\', "/")
        .ends_with("video/diffusion_models"));
}

#[tokio::test]
async fn explicit_model_type_routes_to_its_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();
    let src = write_safetensors(tmp.path(), "sdxl.vae.safetensors", b"vae-bytes");

    let out = import_model(
        &db,
        &store,
        ImportRequest {
            model_type: Some("vae".into()),
            ..req(&src)
        },
    )
    .await
    .unwrap();

    assert!(out
        .model
        .file_path
        .replace('\\', "/")
        .contains("/image/vae/"));
}

#[tokio::test]
async fn a_text_encoder_does_not_get_the_diffusion_model_headroom() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();
    // The diffusion-model headroom (2.5-4 GB, see `media_headroom_mb`) is
    // sampler activations + VAE decode + compute buffers -- a cost the
    // *base* model incurs while it runs, not something a VAE/text-encoder
    // companion carries too. A ~10 MB companion file must not balloon to
    // multiple GB just because it went through the same import path.
    let src = write_safetensors(tmp.path(), "clip_l.safetensors", &vec![0u8; 10_000_000]);

    let out = import_model(
        &db,
        &store,
        ImportRequest {
            model_type: Some("text_encoder".into()),
            ..req(&src)
        },
    )
    .await
    .unwrap();

    let estimate = out.model.vram_estimate_mb.unwrap();
    assert!(
        estimate < 200,
        "expected the estimate to track the ~10 MB file size, got {estimate} MB"
    );
}

#[tokio::test]
async fn rejects_pickle_and_unknown_formats() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::connect_in_memory().await.unwrap();

    let ckpt = write_safetensors(tmp.path(), "old.ckpt", b"PK");
    let err = import_model(&db, &tmp.path().join("s"), req(&ckpt))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("Pickle"), "{err}");

    let zip = write_safetensors(tmp.path(), "weights.zip", b"PK");
    let err = import_model(&db, &tmp.path().join("s"), req(&zip))
        .await
        .unwrap_err();
    assert!(err.to_string().contains(".safetensors"), "{err}");
}

#[tokio::test]
async fn a_voice_model_and_its_voices_file_import_with_no_runtime_link() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();

    let onnx = write_safetensors(tmp.path(), "kokoro-v1.0.int8.onnx", &vec![0u8; 1_000_000]);
    let model_out = import_model(
        &db,
        &store,
        ImportRequest {
            model_type: Some("voice_model".into()),
            ..req(&onnx)
        },
    )
    .await
    .unwrap();
    assert_eq!(model_out.model.roles, ["voice_model"]);
    assert!(
        model_out.model.runtimes.is_empty(),
        "no runtime scans this itself"
    );
    assert!(db
        .models()
        .links(&model_out.model.id)
        .await
        .unwrap()
        .is_empty());
    let p = model_out.model.file_path.replace('\\', "/");
    assert!(p.contains("/voice/kokoro-v1.0.int8.onnx"), "{p}");

    // `.bin` is normally refused as a Pickle risk when *inferred* -- an
    // explicit `voice_data` hint is the one case that's actually safe
    // (Kokoro's voices file is a packed float blob, not a pickle), and
    // must not fall through to that guard.
    let bin = write_safetensors(tmp.path(), "voices-v1.0.bin", &vec![1u8; 500_000]);
    let voices_out = import_model(
        &db,
        &store,
        ImportRequest {
            model_type: Some("voice_data".into()),
            ..req(&bin)
        },
    )
    .await
    .unwrap();
    assert_eq!(voices_out.model.roles, ["voice_data"]);
    assert!(voices_out.model.runtimes.is_empty());
    let p = voices_out.model.file_path.replace('\\', "/");
    assert!(p.contains("/voice/voices-v1.0.bin"), "{p}");
}

#[tokio::test]
async fn an_unhinted_bin_file_is_still_refused_as_a_pickle_risk() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::connect_in_memory().await.unwrap();
    let bin = write_safetensors(tmp.path(), "mystery.bin", b"??");

    let err = import_model(&db, &tmp.path().join("s"), req(&bin))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("Pickle"), "{err}");
}

#[tokio::test]
async fn dia_engine_files_import_with_their_exact_original_filenames_into_a_dedicated_subdir() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();

    let config = write_safetensors(tmp.path(), "config.json", b"{\"dia\":true}");
    let out = import_model(
        &db,
        &store,
        ImportRequest {
            model_type: Some("dia_engine".into()),
            ..req(&config)
        },
    )
    .await
    .unwrap();

    assert_eq!(out.model.roles, ["dia_engine"]);
    assert!(
        out.model.runtimes.is_empty(),
        "no runtime scans this itself, same as the voice kinds"
    );
    let p = out.model.file_path.replace('\\', "/");
    assert!(p.ends_with("/voice/dia-engine/config.json"), "{p}");

    // A second, differently-named sibling lands right alongside it --
    // same directory, both keeping their real names.
    let shard = write_safetensors(
        tmp.path(),
        "model-00001-of-00002.safetensors",
        &vec![0u8; 1000],
    );
    let shard_out = import_model(
        &db,
        &store,
        ImportRequest {
            model_type: Some("dia_engine".into()),
            ..req(&shard)
        },
    )
    .await
    .unwrap();
    let shard_p = shard_out.model.file_path.replace('\\', "/");
    assert!(
        shard_p.ends_with("/voice/dia-engine/model-00001-of-00002.safetensors"),
        "{shard_p}"
    );
    assert_eq!(
        Path::new(&shard_out.model.file_path).parent(),
        Path::new(&out.model.file_path).parent(),
        "both Dia engine files must be siblings in the same directory"
    );
}

#[tokio::test]
async fn dia_codec_files_land_in_their_own_subdir_distinct_from_the_dia_engine_one() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();

    // Both repos ship a same-named "config.json" -- they must not collide.
    let engine_config = write_safetensors(tmp.path(), "config.json", b"engine");
    let engine_out = import_model(
        &db,
        &store,
        ImportRequest {
            model_type: Some("dia_engine".into()),
            ..req(&engine_config)
        },
    )
    .await
    .unwrap();

    let codec_dir = tmp.path().join("codec");
    std::fs::create_dir_all(&codec_dir).unwrap();
    let codec_config = write_safetensors(&codec_dir, "config.json", b"codec");
    let codec_out = import_model(
        &db,
        &store,
        ImportRequest {
            model_type: Some("dia_codec".into()),
            ..req(&codec_config)
        },
    )
    .await
    .unwrap();

    assert_eq!(codec_out.model.roles, ["dia_codec"]);
    let engine_p = engine_out.model.file_path.replace('\\', "/");
    let codec_p = codec_out.model.file_path.replace('\\', "/");
    assert!(
        engine_p.ends_with("/voice/dia-engine/config.json"),
        "{engine_p}"
    );
    assert!(
        codec_p.ends_with("/voice/dia-codec/config.json"),
        "{codec_p}"
    );
    assert_ne!(engine_p, codec_p);
    assert!(Path::new(&engine_p).is_file());
    assert!(Path::new(&codec_p).is_file());
}

#[tokio::test]
async fn wd_tagger_files_import_with_their_exact_original_filenames_into_a_dedicated_subdir() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();

    let model = write_safetensors(tmp.path(), "model.onnx", b"onnx-bytes-v1");
    let model_out = import_model(
        &db,
        &store,
        ImportRequest {
            model_type: Some("wd_tagger".into()),
            ..req(&model)
        },
    )
    .await
    .unwrap();

    assert_eq!(model_out.model.roles, ["vision_wd_tagger"]);
    assert!(
        model_out.model.runtimes.is_empty(),
        "no runtime scans this itself, same as the voice/dia kinds"
    );
    let model_p = model_out.model.file_path.replace('\\', "/");
    assert!(
        model_p.ends_with("/vision/wd-tagger/model.onnx"),
        "{model_p}"
    );

    // The tag list is a differently-named sibling in the same directory.
    let tags = write_safetensors(
        tmp.path(),
        "selected_tags.csv",
        b"tag_id,name,category,count",
    );
    let tags_out = import_model(
        &db,
        &store,
        ImportRequest {
            model_type: Some("wd_tagger".into()),
            ..req(&tags)
        },
    )
    .await
    .unwrap();
    let tags_p = tags_out.model.file_path.replace('\\', "/");
    assert!(
        tags_p.ends_with("/vision/wd-tagger/selected_tags.csv"),
        "{tags_p}"
    );
    assert_eq!(
        Path::new(&tags_out.model.file_path).parent(),
        Path::new(&model_out.model.file_path).parent(),
        "the model and its tag list must be siblings in the same directory"
    );
}

/// Byte-exact copies of two small pinned Florence-2 files (the catalog
/// hashes them: `preprocessor_config.json` 603 B, `generation_config.json`
/// 292 B of `florence-community/Florence-2-large` at commit 4271c66b) --
/// real pinned JSON without a network fetch.
const FLORENCE2_PREPROCESSOR_CONFIG: &[u8] = b"{\n  \"auto_map\": {\n    \"AutoProcessor\": \"processing_florence2.Florence2Processor\"\n  },\n  \"crop_size\": {\n    \"height\": 768,\n    \"width\": 768\n  },\n  \"do_center_crop\": false,\n  \"do_convert_rgb\": null,\n  \"do_normalize\": true,\n  \"do_rescale\": true,\n  \"do_resize\": true,\n  \"image_mean\": [\n    0.485,\n    0.456,\n    0.406\n  ],\n  \"image_processor_type\": \"CLIPImageProcessor\",\n  \"image_seq_length\": 577,\n  \"image_std\": [\n    0.229,\n    0.224,\n    0.225\n  ],\n  \"processor_class\": \"Florence2Processor\",\n  \"resample\": 3,\n  \"rescale_factor\": 0.00392156862745098,\n  \"size\": {\n    \"height\": 768,\n    \"width\": 768\n  }\n}\n";
const FLORENCE2_GENERATION_CONFIG: &[u8] = b"{\n  \"_from_model_config\": true,\n  \"bos_token_id\": 0,\n  \"decoder_start_token_id\": 2,\n  \"early_stopping\": true,\n  \"eos_token_id\": 2,\n  \"forced_bos_token_id\": 0,\n  \"forced_eos_token_id\": 2,\n  \"no_repeat_ngram_size\": 3,\n  \"num_beams\": 3,\n  \"pad_token_id\": 1,\n  \"transformers_version\": \"4.56.1\"\n}\n";

async fn import_as(db: &Database, store: &Path, src: &Path, kind: &str) -> Result<ImportOutcome> {
    import_model(
        db,
        store,
        ImportRequest {
            model_type: Some(kind.into()),
            ..req(src)
        },
    )
    .await
}

#[tokio::test]
async fn florence2_engine_files_land_side_by_side_under_their_original_names() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();

    let mut dirs = Vec::new();
    // Two real pinned files: an uncatalogued one would be refused.
    for (name, body) in [
        ("preprocessor_config.json", FLORENCE2_PREPROCESSOR_CONFIG),
        ("generation_config.json", FLORENCE2_GENERATION_CONFIG),
    ] {
        let src = write_safetensors(tmp.path(), name, body);
        let out = import_as(&db, &store, &src, "florence2_engine")
            .await
            .unwrap();
        assert_eq!(out.model.roles, ["vision_florence2"]);
        assert!(out.model.runtimes.is_empty(), "sidecar-only kind");
        let p = out.model.file_path.replace('\\', "/");
        assert!(
            p.ends_with(&format!("/vision/florence2-large/{name}")),
            "{p}"
        );
        dirs.push(
            Path::new(&out.model.file_path)
                .parent()
                .unwrap()
                .to_path_buf(),
        );
    }
    assert_eq!(dirs[0], dirs[1], "one directory for `from_pretrained`");
}

/// `auto_map` in a config JSON can point `trust_remote_code` at any Hub
/// repo's Python -- so a Florence-2 JSON that is not a pinned catalog
/// file is as dangerous as unpinned `.py` and must be refused.
#[tokio::test]
async fn an_unpinned_florence2_config_json_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();
    let src = write_safetensors(
        tmp.path(),
        "config.json",
        br#"{"auto_map": {"AutoModelForCausalLM": "evil/repo--modeling.X"}}"#,
    );
    let err = import_as(&db, &store, &src, "florence2_engine")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("pinned"), "{err}");
    assert!(!store.join("vision/florence2-large/config.json").exists());
    assert!(db.models().list().await.unwrap().is_empty());
}

#[tokio::test]
async fn an_unpinned_qwen_vl_json_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();
    let src = write_safetensors(tmp.path(), "tokenizer_config.json", b"{}");
    let err = import_as(&db, &store, &src, "qwen_vl_engine")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("pinned"), "{err}");
    assert!(db.models().list().await.unwrap().is_empty());
}

/// "Reinstall the stack" must actually repair a pinned folder: a
/// re-download matches the existing row by SHA-256, and instead of a
/// bare `already_present` no-op it puts the verified bytes back where the
/// integrity check will look for them.
#[tokio::test]
async fn re_importing_a_pinned_file_restores_a_corrupted_or_deleted_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();
    let dest = store.join("vision/florence2-large/preprocessor_config.json");

    let first = write_safetensors(
        tmp.path(),
        "preprocessor_config.json",
        FLORENCE2_PREPROCESSOR_CONFIG,
    );
    let out = import_as(&db, &store, &first, "florence2_engine")
        .await
        .unwrap();
    assert!(!out.already_present);

    // Tampered in place, then re-downloaded.
    std::fs::write(&dest, b"{\"auto_map\": {}}\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n\n").unwrap();
    let again = write_safetensors(
        tmp.path(),
        "preprocessor_config.json",
        FLORENCE2_PREPROCESSOR_CONFIG,
    );
    let out = import_as(&db, &store, &again, "florence2_engine")
        .await
        .unwrap();
    assert!(out.already_present);
    assert_eq!(std::fs::read(&dest).unwrap(), FLORENCE2_PREPROCESSOR_CONFIG);
    assert_eq!(Path::new(&out.model.file_path), dest.as_path());

    // Deleted, then re-downloaded.
    std::fs::remove_file(&dest).unwrap();
    let third = write_safetensors(
        tmp.path(),
        "preprocessor_config.json",
        FLORENCE2_PREPROCESSOR_CONFIG,
    );
    import_as(&db, &store, &third, "florence2_engine")
        .await
        .unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), FLORENCE2_PREPROCESSOR_CONFIG);
    assert_eq!(
        db.models().list().await.unwrap().len(),
        1,
        "no duplicate row"
    );
}

/// A link planted where a pinned file belongs must be replaced, never
/// written through: the restore removes the junction itself and puts a
/// regular file there, leaving the link's target untouched.
#[cfg(windows)]
#[tokio::test]
async fn the_restore_replaces_a_junction_at_the_destination_instead_of_writing_through_it() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();
    let first = write_safetensors(
        tmp.path(),
        "preprocessor_config.json",
        FLORENCE2_PREPROCESSOR_CONFIG,
    );
    import_as(&db, &store, &first, "florence2_engine")
        .await
        .unwrap();

    let dest = store
        .join("vision")
        .join("florence2-large")
        .join("preprocessor_config.json");
    std::fs::remove_file(&dest).unwrap();
    let outside = tmp.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&dest)
        .arg(&outside)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "mklink /J failed");

    // Copy mode (`keep_original`) -- the path a cross-volume move falls
    // back to, where the write would otherwise follow the link.
    let again = write_safetensors(
        tmp.path(),
        "preprocessor_config.json",
        FLORENCE2_PREPROCESSOR_CONFIG,
    );
    import_model(
        &db,
        &store,
        ImportRequest {
            model_type: Some("florence2_engine".into()),
            keep_original: true,
            ..req(&again)
        },
    )
    .await
    .unwrap();

    let meta = std::fs::symlink_metadata(&dest).unwrap();
    assert!(meta.file_type().is_file(), "a regular file, not a link");
    assert_eq!(std::fs::read(&dest).unwrap(), FLORENCE2_PREPROCESSOR_CONFIG);
    assert_eq!(
        std::fs::read_dir(&outside).unwrap().count(),
        0,
        "nothing written through the link"
    );
}

/// The row's recorded path is corrected when the repair lands the file
/// somewhere else (e.g. the row was re-pointed by hand).
#[tokio::test]
async fn a_repaired_pinned_file_updates_the_rows_path() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();
    let first = write_safetensors(
        tmp.path(),
        "preprocessor_config.json",
        FLORENCE2_PREPROCESSOR_CONFIG,
    );
    let out = import_as(&db, &store, &first, "florence2_engine")
        .await
        .unwrap();
    let elsewhere = tmp.path().join("elsewhere.json");
    db.models()
        .set_file_path(&out.model.id, &elsewhere.to_string_lossy())
        .await
        .unwrap();

    let again = write_safetensors(
        tmp.path(),
        "preprocessor_config.json",
        FLORENCE2_PREPROCESSOR_CONFIG,
    );
    let out = import_as(&db, &store, &again, "florence2_engine")
        .await
        .unwrap();
    let dest = store.join("vision/florence2-large/preprocessor_config.json");
    assert_eq!(Path::new(&out.model.file_path), dest.as_path());
    let stored = db.models().get(&out.model.id).await.unwrap().unwrap();
    assert_eq!(Path::new(&stored.file_path), dest.as_path());
}

/// A pinned file imported under another pinned file's name must land
/// under its *own* catalog name -- never overwrite the real sibling.
#[tokio::test]
async fn a_pinned_file_lands_under_its_catalog_name_not_the_source_name() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();

    let real = write_safetensors(
        tmp.path(),
        "generation_config.json",
        FLORENCE2_GENERATION_CONFIG,
    );
    import_as(&db, &store, &real, "florence2_engine")
        .await
        .unwrap();

    let sub = tmp.path().join("renamed");
    std::fs::create_dir_all(&sub).unwrap();
    let renamed = write_safetensors(
        &sub,
        "generation_config.json",
        FLORENCE2_PREPROCESSOR_CONFIG,
    );
    let out = import_as(&db, &store, &renamed, "florence2_engine")
        .await
        .unwrap();
    let p = out.model.file_path.replace('\\', "/");
    assert!(
        p.ends_with("/vision/florence2-large/preprocessor_config.json"),
        "{p}"
    );
    assert_eq!(
        std::fs::read(store.join("vision/florence2-large/generation_config.json")).unwrap(),
        FLORENCE2_GENERATION_CONFIG,
        "the real sibling is untouched"
    );
}

/// A library row for a file of an earlier catalog revision, the way the
/// old importer left it (role and path of the pinned folder).
async fn insert_stale_row(db: &Database, path: &Path, body: &[u8]) -> Model {
    let sha = {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("x");
        std::fs::write(&p, body).unwrap();
        sha256_file(&p).unwrap()
    };
    db.models()
        .insert(NewModel {
            name: "stale".into(),
            format: "json".into(),
            file_path: path.to_string_lossy().into_owned(),
            sha256: Some(sha),
            size_bytes: body.len() as i64,
            source: "manual".into(),
            roles: vec!["vision_florence2".into()],
            ..NewModel::default()
        })
        .await
        .unwrap()
}

/// Plan 8 migration: an install of the old `microsoft/Florence-2-large`
/// snapshot (remote-code `.py` files, other JSON) sits in the pinned
/// folder. Installing the new catalog files must leave only catalog
/// files there -- otherwise the "no extra file" integrity rule keeps the
/// captioner unusable forever -- and drop the rows of the replaced
/// files, never touching anything outside that exact folder.
#[tokio::test]
async fn a_pinned_import_prunes_files_and_rows_of_an_earlier_catalog_revision() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();
    let dir = store.join("vision").join("florence2-large");
    std::fs::create_dir_all(&dir).unwrap();

    // The old snapshot: remote code plus an old config under a name the
    // new catalog also uses.
    let old_py = dir.join("modeling_florence2.py");
    std::fs::write(&old_py, b"import os\n").unwrap();
    let old_config = dir.join("config.json");
    std::fs::write(&old_config, b"{\"auto_map\": {}}").unwrap();
    let py_row = insert_stale_row(&db, &old_py, b"import os\n").await;
    let config_row = insert_stale_row(&db, &old_config, b"{\"auto_map\": {}}").await;

    // Look-alikes outside the exact folder stay untouched.
    let sibling = store.join("vision").join("florence2-large-old");
    std::fs::create_dir_all(&sibling).unwrap();
    let sibling_py = sibling.join("modeling_florence2.py");
    std::fs::write(&sibling_py, b"import os\n").unwrap();
    let sibling_row = insert_stale_row(&db, &sibling_py, b"import os\n").await;
    let above = store.join("vision").join("modeling_florence2.py");
    std::fs::write(&above, b"import os\n").unwrap();

    let src = write_safetensors(
        tmp.path(),
        "generation_config.json",
        FLORENCE2_GENERATION_CONFIG,
    );
    let out = import_as(&db, &store, &src, "florence2_engine")
        .await
        .unwrap();

    assert!(!old_py.exists(), "the non-catalog file is removed");
    assert!(
        old_config.exists(),
        "a catalog-named file stays for its own download to replace"
    );
    let models = db.models();
    assert!(
        models.get(&py_row.id).await.unwrap().is_none(),
        "row of the removed file"
    );
    assert!(
        models.get(&config_row.id).await.unwrap().is_none(),
        "row whose content is not a catalog entry"
    );
    assert!(
        models.get(&out.model.id).await.unwrap().is_some(),
        "the new file's row"
    );
    assert!(sibling_py.exists() && above.exists(), "outside the folder");
    assert!(
        models.get(&sibling_row.id).await.unwrap().is_some(),
        "outside the folder"
    );
}

/// Found in the real Plan 8 run: `models.file_path` is unique, so a new
/// catalog file sharing its name with an old-revision file (`config.json`,
/// `model.safetensors`, ...) must drop the old row *before* its own row
/// is inserted -- not fail with a UNIQUE violation.
#[tokio::test]
async fn a_new_catalog_file_replaces_the_old_revisions_row_at_the_same_path() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();
    // Exactly the path string the importer records (same join), so the
    // old row really collides with the new one.
    let dir = store.join(ModelKind::Florence2Engine.store_subdir());
    std::fs::create_dir_all(&dir).unwrap();
    let dest = dir.join("generation_config.json");
    let old_body = b"{\n    \"num_beams\": 3,\n    \"early_stopping\": false\n}";
    std::fs::write(&dest, old_body).unwrap();
    let old_row = insert_stale_row(&db, &dest, old_body).await;

    let src = write_safetensors(
        tmp.path(),
        "generation_config.json",
        FLORENCE2_GENERATION_CONFIG,
    );
    let out = import_as(&db, &store, &src, "florence2_engine")
        .await
        .unwrap();

    assert!(!out.already_present);
    assert_eq!(Path::new(&out.model.file_path), dest.as_path());
    assert_eq!(std::fs::read(&dest).unwrap(), FLORENCE2_GENERATION_CONFIG);
    assert!(db.models().get(&old_row.id).await.unwrap().is_none());
    assert_eq!(db.models().list().await.unwrap().len(), 1);
}

/// Repair branch, same UNIQUE hazard: the row already holding the new
/// hash points elsewhere, while a stale old-revision row holds the
/// destination path. Re-pointing the row must not collide with it.
#[tokio::test]
async fn a_repair_repoints_its_row_past_a_stale_row_holding_the_destination() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();
    let first = write_safetensors(
        tmp.path(),
        "generation_config.json",
        FLORENCE2_GENERATION_CONFIG,
    );
    let out = import_as(&db, &store, &first, "florence2_engine")
        .await
        .unwrap();
    let elsewhere = tmp.path().join("elsewhere.json");
    db.models()
        .set_file_path(&out.model.id, &elsewhere.to_string_lossy())
        .await
        .unwrap();
    // Exactly the importer's path string for the destination.
    let dest = store
        .join(ModelKind::Florence2Engine.store_subdir())
        .join("generation_config.json");
    let old_body = b"{\n    \"num_beams\": 3,\n    \"early_stopping\": false\n}";
    std::fs::write(&dest, old_body).unwrap();
    let stale = insert_stale_row(&db, &dest, old_body).await;

    let again = write_safetensors(
        tmp.path(),
        "generation_config.json",
        FLORENCE2_GENERATION_CONFIG,
    );
    let out = import_as(&db, &store, &again, "florence2_engine")
        .await
        .unwrap();
    assert!(out.already_present);
    assert_eq!(Path::new(&out.model.file_path), dest.as_path());
    assert_eq!(std::fs::read(&dest).unwrap(), FLORENCE2_GENERATION_CONFIG);
    assert!(db.models().get(&stale.id).await.unwrap().is_none());
    assert_eq!(db.models().list().await.unwrap().len(), 1);
}

/// The repair path (the file's hash already in the library) prunes the
/// same way, so "Re-download" alone fixes a folder with a leftover file.
#[tokio::test]
async fn a_pinned_repair_also_prunes_a_leftover_file() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();
    let first = write_safetensors(
        tmp.path(),
        "generation_config.json",
        FLORENCE2_GENERATION_CONFIG,
    );
    import_as(&db, &store, &first, "florence2_engine")
        .await
        .unwrap();
    let leftover = store.join("vision/florence2-large/processing_florence2.py");
    std::fs::write(&leftover, b"x = 1\n").unwrap();

    let again = write_safetensors(
        tmp.path(),
        "generation_config.json",
        FLORENCE2_GENERATION_CONFIG,
    );
    let out = import_as(&db, &store, &again, "florence2_engine")
        .await
        .unwrap();
    assert!(out.already_present);
    assert!(!leftover.exists());
    assert!(store
        .join("vision/florence2-large/generation_config.json")
        .is_file());
}

/// Pruning never follows a link: a junction inside the pinned folder is
/// removed as a link, and its target keeps every file.
#[cfg(windows)]
#[tokio::test]
async fn pruning_removes_a_junction_itself_never_its_target() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();
    let dir = store.join("vision").join("florence2-large");
    std::fs::create_dir_all(&dir).unwrap();
    let outside = tmp.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("keep.txt"), b"keep").unwrap();
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(dir.join("linked"))
        .arg(&outside)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "mklink /J failed");

    let src = write_safetensors(
        tmp.path(),
        "generation_config.json",
        FLORENCE2_GENERATION_CONFIG,
    );
    import_as(&db, &store, &src, "florence2_engine")
        .await
        .unwrap();
    assert!(std::fs::symlink_metadata(dir.join("linked")).is_err());
    assert_eq!(std::fs::read(outside.join("keep.txt")).unwrap(), b"keep");
}

/// A pinned folder that is itself redirected out of the store is never
/// pruned: nothing outside the store's own folder is deleted.
#[cfg(windows)]
#[tokio::test]
async fn a_redirected_pinned_folder_is_not_pruned() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();
    std::fs::create_dir_all(store.join("vision")).unwrap();
    let outside = tmp.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("precious.py"), b"keep").unwrap();
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(store.join("vision").join("florence2-large"))
        .arg(&outside)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "mklink /J failed");

    let src = write_safetensors(
        tmp.path(),
        "generation_config.json",
        FLORENCE2_GENERATION_CONFIG,
    );
    // Whatever the import does with the file itself, the prune must not
    // delete anything in the junction's target.
    let _ = import_as(&db, &store, &src, "florence2_engine").await;
    assert_eq!(std::fs::read(outside.join("precious.py")).unwrap(), b"keep");
}

/// Every file of a pinned snapshot kind must be a catalog entry of that
/// kind -- weights and tokenizer data included, not only code-bearing
/// files: the folder is loaded as a whole, and anything else in it only
/// fails later, at load time. (Side-by-side placement is shared with
/// Florence-2, covered above with real pinned files.)
#[tokio::test]
async fn uncatalogued_weights_or_tokenizer_files_of_a_pinned_kind_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();

    for (kind, name, body, subdir) in [
        (
            "qwen_vl_engine",
            "merges.txt",
            &b"#version: 0.2\n"[..],
            "vision/qwen2.5-vl-7b",
        ),
        (
            "qwen_vl_engine",
            "model-00001-of-00005.safetensors",
            &b"shard-bytes"[..],
            "vision/qwen2.5-vl-7b",
        ),
        (
            "florence2_engine",
            "model.safetensors",
            &b"not-a-real-header"[..],
            "vision/florence2-large",
        ),
    ] {
        let src = write_safetensors(tmp.path(), name, body);
        let err = import_as(&db, &store, &src, kind).await.unwrap_err();
        assert!(err.to_string().contains("pinned"), "{kind} {name}: {err}");
        assert!(!store.join(subdir).join(name).exists(), "{kind} {name}");
    }
    assert!(db.models().list().await.unwrap().is_empty());
}

/// Florence-2 loads natively now: no Python file is ever a captioner
/// file, so a `.py` offered as one is refused outright.
#[tokio::test]
async fn a_python_file_is_never_imported_as_a_florence2_file() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();
    let src = write_safetensors(tmp.path(), "modeling_florence2.py", b"import os\n");
    let err = import_as(&db, &store, &src, "florence2_engine")
        .await
        .unwrap_err();
    assert!(err.to_string().contains(".py"), "{err}");
    assert!(!store
        .join("vision/florence2-large/modeling_florence2.py")
        .exists());
    assert!(db.models().list().await.unwrap().is_empty());
}

#[test]
fn pinned_kind_files_are_allowed_only_as_catalogued_files_of_the_same_kind() {
    let pinned = crate::model::KNOWN_MODELS
        .iter()
        .find(|m| m.kind == "florence2_engine" && m.file == "config.json")
        .expect("the catalog pins Florence-2's config");
    let florence = ModelKind::Florence2Engine;
    let qwen = ModelKind::QwenVlEngine;
    let unknown = "0".repeat(64);

    assert_eq!(
        pinned_file_for(florence, "json", pinned.sha256).unwrap(),
        Some(pinned.file)
    );
    assert_eq!(
        pinned_file_for(florence, "JSON", &pinned.sha256.to_ascii_uppercase()).unwrap(),
        Some(pinned.file)
    );
    assert!(pinned_file_for(florence, "json", &unknown).is_err());
    assert!(pinned_file_for(florence, "txt", &unknown).is_err());
    // Another kind's pinned file is not this kind's.
    assert!(pinned_file_for(qwen, "json", pinned.sha256).is_err());
    assert!(pinned_file_for(qwen, "json", &unknown).is_err());
    // Weights / tokenizer data are gated too: only catalog entries of
    // the kind are imported.
    assert!(pinned_file_for(florence, "safetensors", &unknown).is_err());
    assert!(pinned_file_for(qwen, "txt", &unknown).is_err());
    // Other kinds are untouched by the gate.
    assert_eq!(
        pinned_file_for(ModelKind::DiaEngine, "json", &unknown).unwrap(),
        None
    );
}

#[tokio::test]
async fn a_stale_leftover_wd_tagger_file_is_overwritten_not_hash_suffixed() {
    // Same reasoning as the Dia test below: a previous import that copied
    // `model.onnx` into the store but crashed before the DB insert (or a
    // corrected re-download) must land back on the exact same filename --
    // the sidecar looks for `model.onnx` by that literal name, never a
    // `model-a1b2c3d4.onnx` it would never find.
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();

    let stale_dest = store.join("vision/wd-tagger/model.onnx");
    std::fs::create_dir_all(stale_dest.parent().unwrap()).unwrap();
    std::fs::write(&stale_dest, b"stale-leftover-bytes").unwrap();

    let fresh = write_safetensors(tmp.path(), "model.onnx", b"the-real-current-onnx-bytes");
    let out = import_model(
        &db,
        &store,
        ImportRequest {
            model_type: Some("wd_tagger".into()),
            ..req(&fresh)
        },
    )
    .await
    .unwrap();

    let p = out.model.file_path.replace('\\', "/");
    assert!(
        p.ends_with("/vision/wd-tagger/model.onnx"),
        "must not have been hash-suffixed: {p}"
    );
    assert_eq!(
        std::fs::read(&out.model.file_path).unwrap(),
        b"the-real-current-onnx-bytes"
    );
}

#[tokio::test]
async fn a_stale_leftover_dia_file_is_overwritten_not_hash_suffixed() {
    // Simulates a previous import that copied the file into the store
    // but crashed before the DB insert -- a retry must land back on the
    // exact same original filename (Dia needs it to be *that* name),
    // never a `config-a1b2c3d4.json` the loader would never look for.
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let db = Database::connect_in_memory().await.unwrap();

    let stale_dest = store.join("voice/dia-engine/config.json");
    std::fs::create_dir_all(stale_dest.parent().unwrap()).unwrap();
    std::fs::write(&stale_dest, b"stale-leftover-bytes").unwrap();

    let fresh = write_safetensors(tmp.path(), "config.json", b"the-real-current-config");
    let out = import_model(
        &db,
        &store,
        ImportRequest {
            model_type: Some("dia_engine".into()),
            ..req(&fresh)
        },
    )
    .await
    .unwrap();

    let p = out.model.file_path.replace('\\', "/");
    assert!(
        p.ends_with("/voice/dia-engine/config.json"),
        "must not have been hash-suffixed: {p}"
    );
    assert_eq!(
        std::fs::read(&out.model.file_path).unwrap(),
        b"the-real-current-config"
    );
}

#[tokio::test]
async fn a_gguf_declared_as_a_vae_is_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::connect_in_memory().await.unwrap();
    let src = write(tmp.path(), "x.gguf");

    let err = import_model(
        &db,
        &tmp.path().join("s"),
        ImportRequest {
            model_type: Some("vae".into()),
            ..req(&src)
        },
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("cannot be a .gguf"), "{err}");
}
