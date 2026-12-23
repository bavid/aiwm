//! Installing the pinned ComfyUI (ADR-002, ADR-018). One curated version.
//!
//! The pipeline: bootstrap `uv` (a single verified static binary), fetch the
//! ComfyUI source at a pinned tag, then build a self-contained venv with `uv`
//! (`uv venv` downloads Python 3.13; then the CUDA `torch` build and ComfyUI's
//! `requirements.txt`). Everything lands under `<runtimes_dir>/comfyui/` so a
//! "repair" is a single delete. Three custom node packs ride along, each a git
//! source archive extracted flat into `custom_nodes/`: `ComfyUI-GGUF` (3.2b,
//! quantized Flux/SD3.5) and `Nvidia_RTX_Nodes_ComfyUI` (7.x, the "Upscale"
//! step's RTX Video Super Resolution node — real, official, Apache-licensed;
//! not to be confused with the unrelated, declined "DLSS 5" tooling), each with
//! its own `requirements.txt` pip-installed into the same venv, and
//! `ComfyUI_IPAdapter_plus` (Story Studio Phase 2's SDXL character-consistency
//! node — real, the de-facto standard IP-Adapter implementation for ComfyUI,
//! GPL-3.0, ships **no** `requirements.txt` of its own — its base functionality
//! needs nothing beyond what ComfyUI's own `requirements.txt` already installs;
//! only its optional FaceID variants need `insightface`, unused here).
//!
//! The `uv` subprocess steps go through a [`CmdRunner`] so the orchestration is
//! unit-tested with a recording fake; a real end-to-end run is the smoke test.

use std::path::{Path, PathBuf};

use crate::runtime::download::{
    download_verified, ensure_uv, extract_zip_flat, Archive, UV_ARCHIVE, UV_RELEASE_BASE,
};
// Re-exported so `comfyui::mod` (and this module's tests) reach them via `install::`.
pub(crate) use crate::runtime::download::{CmdRunner, SystemRunner};
use crate::{CoreError, Result};

use super::RUNTIME_ID;

/// Pinned ComfyUI release tag. Bump together with [`COMFYUI_SRC`] below.
pub const PINNED_TAG: &str = "v0.34.0";
/// Python the venv is built with (`uv venv --python` downloads it).
const PYTHON_VERSION: &str = "3.13";
/// PyTorch wheel index — CUDA 13.0, ComfyUI's current recommendation for
/// RTX 20-series and newer. Needs a recent NVIDIA driver.
const TORCH_INDEX_URL: &str = "https://download.pytorch.org/whl/cu130";

const COMFYUI_ARCHIVE_BASE: &str = "https://github.com/comfyanonymous/ComfyUI/archive/refs/tags";
const GGUF_ARCHIVE_BASE: &str = "https://github.com/city96/ComfyUI-GGUF/archive";
const RTX_ARCHIVE_BASE: &str = "https://github.com/Comfy-Org/Nvidia_RTX_Nodes_ComfyUI/archive";
const IPADAPTER_ARCHIVE_BASE: &str = "https://github.com/cubiq/ComfyUI_IPAdapter_plus/archive";

/// GGUF quantization support (ADR-018), needed to run Flux / SD3.5 on 16 GB.
/// Pinned to a commit — the repo has no tags — and the archive SHA-256 we
/// computed. Same caveat as [`COMFYUI_SRC`].
const GGUF_NODE_DIR: &str = "ComfyUI-GGUF";
const GGUF_NODE_ARCHIVE: Archive<'static> = Archive {
    name: "6ea2651e7df66d7585f6ffee804b20e92fb38b8a.zip",
    sha256: "aad273a0b774684285b4496f6edff7e2293bd29d71ef89926d6861bfdf4947ac",
    size: 38_051,
};

/// The real, official `Comfy-Org` RTX Video Super Resolution node (7.x
/// "Upscale") — Apache-2.0, wraps NVIDIA's proprietary `nvidia-vfx` SDK
/// bindings (that dependency's own `LicenseRef-NvidiaProprietary` is normal
/// for an NVIDIA SDK binding, same as a CUDA wheel). Needs an RTX GPU. Also
/// pinned to a commit — no tags — same caveat as [`COMFYUI_SRC`].
const RTX_NODE_DIR: &str = "Nvidia_RTX_Nodes_ComfyUI";
const RTX_NODE_ARCHIVE: Archive<'static> = Archive {
    name: "892515e3eb9a4920a131a502a047e47adca9eb0d.zip",
    sha256: "d67e1a02934e8cd20294abab76012b15abd4515cd8238456fa4cee21516fdbfb",
    size: 96_109,
};

/// `ComfyUI_IPAdapter_plus` (Story Studio Phase 2, ADR pending): the reference
/// IP-Adapter implementation for ComfyUI, GPL-3.0. The repo went to
/// "maintenance only" on 2025-04-14 (its own README says so verbatim) — no
/// active feature development, but it is still the de-facto standard, by far
/// the most-used IP-Adapter node pack, and this pin (its last real commit) is
/// fully functional; nothing about "maintenance only" means broken. Pinned to
/// a commit — no tags — same caveat as [`COMFYUI_SRC`]. GPL-3.0 governs this
/// node pack's own source only: ComfyUI runs it as a separate Python
/// subprocess AIWM drives over HTTP, never linked into AIWM's own binary.
const IPADAPTER_NODE_DIR: &str = "ComfyUI_IPAdapter_plus";
const IPADAPTER_NODE_ARCHIVE: Archive<'static> = Archive {
    name: "a0f451a5113cf9becb0847b92884cb10cbdec0ef.zip",
    sha256: "c6c49c82aa65cb96b93bdf9f9b547f9c95310a2668a7a9aaa0285cccf4590347",
    size: 306_422,
};

/// The GitHub source archive for [`PINNED_TAG`]. GitHub does **not** publish a
/// digest for source archives, so this SHA-256 is the one we computed while
/// curating the pin. A regeneration on GitHub's side surfaces as a
/// `SHA-256 mismatch` — verify the new archive by hand, then bump this.
const COMFYUI_SRC: Archive<'static> = Archive {
    name: "v0.34.0.zip",
    sha256: "7e0d0afd8e9b18d6df2b1401bc579187e36cebb5a0be69c3b2580bc48eca8a2a",
    size: 12_613_058,
};

const VENV_PYTHON: &str = if cfg!(windows) {
    ".venv\\Scripts\\python.exe"
} else {
    ".venv/bin/python"
};

/// `<runtimes_dir>/comfyui/` — everything ComfyUI-related lives under here so a
/// "repair" is a single `rm -rf`.
pub fn install_root(runtimes_dir: &Path) -> PathBuf {
    runtimes_dir.join(RUNTIME_ID)
}

/// The bootstrapped `uv` executable.
pub fn uv_bin(runtimes_dir: &Path) -> PathBuf {
    let exe = if cfg!(windows) { "uv.exe" } else { "uv" };
    install_root(runtimes_dir).join("uv").join(exe)
}

/// The ComfyUI checkout: `main.py`, `requirements.txt`, `.venv/`, `custom_nodes/`.
pub fn comfy_home(runtimes_dir: &Path) -> PathBuf {
    install_root(runtimes_dir).join(PINNED_TAG)
}

fn venv_python(runtimes_dir: &Path) -> PathBuf {
    comfy_home(runtimes_dir).join(VENV_PYTHON)
}

fn gguf_node_dir(runtimes_dir: &Path) -> PathBuf {
    comfy_home(runtimes_dir)
        .join("custom_nodes")
        .join(GGUF_NODE_DIR)
}

/// Same tree as [`gguf_node_dir`] — both custom node packs are siblings under
/// the one real `custom_nodes/`, which `launch::ComfyDirs::ensure` junctions
/// under ComfyUI's `--base-directory` in one shot, so anything landing here
/// is automatically discoverable exactly like GGUF already is.
fn rtx_node_dir(runtimes_dir: &Path) -> PathBuf {
    comfy_home(runtimes_dir)
        .join("custom_nodes")
        .join(RTX_NODE_DIR)
}

/// Same tree again — `ComfyUI_IPAdapter_plus`, the third sibling node pack.
fn ipadapter_node_dir(runtimes_dir: &Path) -> PathBuf {
    comfy_home(runtimes_dir)
        .join("custom_nodes")
        .join(IPADAPTER_NODE_DIR)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallPhase {
    Downloading,
    Extracting,
    CreatingVenv,
    InstallingTorch,
    InstallingDeps,
    InstallingNode,
}

/// Bytes to fetch for the toolchain — surfaced in the UI. The venv build adds
/// gigabytes of wheels whose size we cannot know up front.
pub const TOOLCHAIN_DOWNLOAD_BYTES: u64 = UV_ARCHIVE.size
    + COMFYUI_SRC.size
    + GGUF_NODE_ARCHIVE.size
    + RTX_NODE_ARCHIVE.size
    + IPADAPTER_NODE_ARCHIVE.size;

// --- the installer --------------------------------------------------------

/// The pinned archives + their base URLs. Bundled so the pipeline functions
/// stay readable; tests substitute a local server.
struct FetchSpec<'a> {
    uv_base: &'a str,
    comfy_base: &'a str,
    gguf_base: &'a str,
    rtx_base: &'a str,
    ipadapter_base: &'a str,
    uv: &'a Archive<'a>,
    comfy: &'a Archive<'a>,
    gguf: &'a Archive<'a>,
    rtx: &'a Archive<'a>,
    ipadapter: &'a Archive<'a>,
}

const PINNED_SPEC: FetchSpec<'static> = FetchSpec {
    uv_base: UV_RELEASE_BASE,
    comfy_base: COMFYUI_ARCHIVE_BASE,
    gguf_base: GGUF_ARCHIVE_BASE,
    rtx_base: RTX_ARCHIVE_BASE,
    ipadapter_base: IPADAPTER_ARCHIVE_BASE,
    uv: &UV_ARCHIVE,
    comfy: &COMFYUI_SRC,
    gguf: &GGUF_NODE_ARCHIVE,
    rtx: &RTX_NODE_ARCHIVE,
    ipadapter: &IPADAPTER_NODE_ARCHIVE,
};

/// Install the pinned ComfyUI into `runtimes_dir`. Idempotent — a complete
/// existing install returns immediately. `on_progress` gets
/// `(phase, done_bytes, total_bytes)` for the download phases; the `uv` phases
/// report `(phase, 0, 0)` (no byte total available).
pub async fn install<F>(
    runtimes_dir: &Path,
    offline: bool,
    runner: &dyn CmdRunner,
    on_progress: F,
) -> Result<()>
where
    F: Fn(InstallPhase, u64, u64) + Send + Sync,
{
    install_with(runtimes_dir, offline, runner, &PINNED_SPEC, on_progress).await
}

async fn install_with<F>(
    runtimes_dir: &Path,
    offline: bool,
    runner: &dyn CmdRunner,
    spec: &FetchSpec<'_>,
    on_progress: F,
) -> Result<()>
where
    F: Fn(InstallPhase, u64, u64) + Send + Sync,
{
    let root = install_root(runtimes_dir);
    let uv = uv_bin(runtimes_dir);
    let home = comfy_home(runtimes_dir);
    let py = venv_python(runtimes_dir);
    let gguf_marker = gguf_node_dir(runtimes_dir).join("__init__.py");
    let rtx_marker = rtx_node_dir(runtimes_dir).join("__init__.py");
    let ipadapter_marker = ipadapter_node_dir(runtimes_dir).join("__init__.py");

    if py.is_file()
        && home.join("main.py").is_file()
        && gguf_marker.is_file()
        && rtx_marker.is_file()
        && ipadapter_marker.is_file()
    {
        return Ok(()); // already installed
    }
    if offline {
        return Err(CoreError::Config(
            "offline mode is on — cannot download ComfyUI. Turn it off, or install ComfyUI \
             manually and point AIWM_COMFYUI_PYTHON / AIWM_COMFYUI_DIR at it."
                .into(),
        ));
    }

    fetch_sources(
        &root,
        &home,
        gguf_node_dir(runtimes_dir).as_path(),
        rtx_node_dir(runtimes_dir).as_path(),
        ipadapter_node_dir(runtimes_dir).as_path(),
        spec,
        &on_progress,
    )
    .await?;
    build_venv(&root, &uv, &home, &py, runner, &on_progress).await?;

    if !py.is_file()
        || !gguf_marker.is_file()
        || !rtx_marker.is_file()
        || !ipadapter_marker.is_file()
    {
        return Err(comfy_install_err(
            "install finished but the venv python or a custom node is missing — the steps \
             did not complete",
        ));
    }
    tracing::info!(tag = PINNED_TAG, home = %home.display(), "ComfyUI installed");
    Ok(())
}

/// Fetch + unpack the verified toolchain: `uv` (via [`ensure_uv`]), the ComfyUI
/// source, and the three pinned custom nodes (GGUF, RTX Video Super Resolution,
/// IP-Adapter Plus).
async fn fetch_sources<F>(
    root: &Path,
    home: &Path,
    gguf_dir: &Path,
    rtx_dir: &Path,
    ipadapter_dir: &Path,
    spec: &FetchSpec<'_>,
    on_progress: &F,
) -> Result<()>
where
    F: Fn(InstallPhase, u64, u64) + Send + Sync,
{
    let staging = root.join(".download");
    let _ = tokio::fs::remove_dir_all(&staging).await;
    tokio::fs::create_dir_all(&staging)
        .await
        .map_err(|e| comfy_install_err(format!("create {}: {e}", staging.display())))?;
    let total =
        spec.uv.size + spec.comfy.size + spec.gguf.size + spec.rtx.size + spec.ipadapter.size;
    let mut done = 0u64;

    ensure_uv(spec.uv_base, spec.uv, root, |n| {
        on_progress(InstallPhase::Downloading, done + n, total);
    })
    .await?;
    done += spec.uv.size;

    if !home.join("main.py").is_file() {
        let zip = staging.join(spec.comfy.name);
        download_verified(
            &format!("{}/{}", spec.comfy_base, spec.comfy.name),
            spec.comfy,
            &zip,
            |n| on_progress(InstallPhase::Downloading, done + n, total),
        )
        .await?;
        extract_zip_flat(&zip, home).await?;
    }
    done += spec.comfy.size;

    if !gguf_dir.join("__init__.py").is_file() {
        let zip = staging.join(spec.gguf.name);
        download_verified(
            &format!("{}/{}", spec.gguf_base, spec.gguf.name),
            spec.gguf,
            &zip,
            |n| on_progress(InstallPhase::Downloading, done + n, total),
        )
        .await?;
        extract_zip_flat(&zip, gguf_dir).await?;
    }
    done += spec.gguf.size;

    if !rtx_dir.join("__init__.py").is_file() {
        let zip = staging.join(spec.rtx.name);
        download_verified(
            &format!("{}/{}", spec.rtx_base, spec.rtx.name),
            spec.rtx,
            &zip,
            |n| on_progress(InstallPhase::Downloading, done + n, total),
        )
        .await?;
        extract_zip_flat(&zip, rtx_dir).await?;
    }
    done += spec.rtx.size;

    if !ipadapter_dir.join("__init__.py").is_file() {
        let zip = staging.join(spec.ipadapter.name);
        download_verified(
            &format!("{}/{}", spec.ipadapter_base, spec.ipadapter.name),
            spec.ipadapter,
            &zip,
            |n| on_progress(InstallPhase::Downloading, done + n, total),
        )
        .await?;
        extract_zip_flat(&zip, ipadapter_dir).await?;
    }

    on_progress(InstallPhase::Extracting, total, total);
    let _ = tokio::fs::remove_dir_all(&staging).await;
    Ok(())
}

async fn build_venv<F>(
    root: &Path,
    uv: &Path,
    home: &Path,
    py: &Path,
    runner: &dyn CmdRunner,
    on_progress: &F,
) -> Result<()>
where
    F: Fn(InstallPhase, u64, u64) + Send + Sync,
{
    // Keep uv's managed Python + wheel cache inside our tree so a repair is clean.
    let py_dir = root.join("python").to_string_lossy().into_owned();
    let cache_dir = root.join("uv-cache").to_string_lossy().into_owned();
    let env = [
        ("UV_PYTHON_INSTALL_DIR", py_dir.as_str()),
        ("UV_CACHE_DIR", cache_dir.as_str()),
        ("UV_NO_PROGRESS", "1"),
    ];
    let venv_s = home.join(".venv").to_string_lossy().into_owned();
    let reqs_s = home.join("requirements.txt").to_string_lossy().into_owned();
    let gguf_reqs_s = home
        .join("custom_nodes")
        .join(GGUF_NODE_DIR)
        .join("requirements.txt")
        .to_string_lossy()
        .into_owned();
    let rtx_reqs_s = home
        .join("custom_nodes")
        .join(RTX_NODE_DIR)
        .join("requirements.txt")
        .to_string_lossy()
        .into_owned();
    let py_s = py.to_string_lossy().into_owned();

    if !py.is_file() {
        on_progress(InstallPhase::CreatingVenv, 0, 0);
        runner
            .run(uv, &["venv", "--python", PYTHON_VERSION, &venv_s], &env)
            .await?;
    }

    on_progress(InstallPhase::InstallingTorch, 0, 0);
    let torch = &[
        "pip",
        "install",
        "--python",
        &py_s,
        "--index-url",
        TORCH_INDEX_URL,
        "torch",
        "torchvision",
        "torchaudio",
    ];
    runner.run(uv, torch, &env).await?;

    on_progress(InstallPhase::InstallingDeps, 0, 0);
    runner
        .run(
            uv,
            &["pip", "install", "--python", &py_s, "-r", &reqs_s],
            &env,
        )
        .await?;

    on_progress(InstallPhase::InstallingNode, 0, 0);
    runner
        .run(
            uv,
            &["pip", "install", "--python", &py_s, "-r", &gguf_reqs_s],
            &env,
        )
        .await?;
    runner
        .run(
            uv,
            &["pip", "install", "--python", &py_s, "-r", &rtx_reqs_s],
            &env,
        )
        .await?;

    Ok(())
}

fn comfy_install_err(msg: impl std::fmt::Display) -> CoreError {
    CoreError::Config(format!("ComfyUI setup: {msg}"))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use axum::body::Body;
    use axum::routing::get;
    use axum::Router;
    use sha2::{Digest, Sha256};

    use crate::runtime::download::hex;
    use crate::runtime::download::test_support::make_zip;

    use super::*;

    /// Records every command it is asked to run; always succeeds.
    #[derive(Default)]
    struct RecordingRunner {
        calls: Mutex<Vec<Vec<String>>>,
    }

    #[async_trait::async_trait]
    impl CmdRunner for RecordingRunner {
        async fn run(&self, program: &Path, args: &[&str], _env: &[(&str, &str)]) -> Result<()> {
            let mut call = vec![program.file_name().unwrap().to_string_lossy().into_owned()];
            call.extend(args.iter().map(|s| s.to_string()));
            self.calls.lock().unwrap().push(call);
            Ok(())
        }
    }

    struct FailingRunner;

    #[async_trait::async_trait]
    impl CmdRunner for FailingRunner {
        async fn run(&self, _p: &Path, args: &[&str], _e: &[(&str, &str)]) -> Result<()> {
            Err(comfy_install_err(format!(
                "boom running uv {}",
                args.first().unwrap()
            )))
        }
    }

    /// Like [`RecordingRunner`] but drops a fake venv python on the `venv` call,
    /// so the "already there?" guards in `build_venv` behave.
    struct VenvCreatingRunner {
        py: PathBuf,
        calls: Mutex<Vec<Vec<String>>>,
    }

    #[async_trait::async_trait]
    impl CmdRunner for VenvCreatingRunner {
        async fn run(&self, _p: &Path, args: &[&str], _e: &[(&str, &str)]) -> Result<()> {
            self.calls
                .lock()
                .unwrap()
                .push(args.iter().map(|s| s.to_string()).collect());
            if args.first() == Some(&"venv") {
                std::fs::create_dir_all(self.py.parent().unwrap()).unwrap();
                std::fs::write(&self.py, b"py").unwrap();
            }
            Ok(())
        }
    }

    fn sha(b: &[u8]) -> String {
        hex(&Sha256::digest(b))
    }

    struct Fixtures {
        port: u16,
        uv_zip: Vec<u8>,
        src_zip: Vec<u8>,
        node_zip: Vec<u8>,
        rtx_zip: Vec<u8>,
        ipadapter_zip: Vec<u8>,
        uv_sha: String,
        src_sha: String,
        node_sha: String,
        rtx_sha: String,
        ipadapter_sha: String,
    }

    impl Fixtures {
        /// The five archives, served from one local server. `src`/`node`/`rtx`
        /// contents can be overridden (`None` = a valid minimal one).
        async fn serve(
            src_body: Option<Vec<u8>>,
            node_body: Option<Vec<u8>>,
            rtx_body: Option<Vec<u8>>,
        ) -> Self {
            let uv = if cfg!(windows) { "uv.exe" } else { "uv" };
            let uv_zip = make_zip(&[(uv, b"MZ uv")]);
            let src_zip = src_body.unwrap_or_else(|| {
                make_zip(&[
                    ("ComfyUI-0.34.0/main.py", b"# comfy"),
                    ("ComfyUI-0.34.0/requirements.txt", b"torch\ntorchsde\n"),
                ])
            });
            let node_zip = node_body.unwrap_or_else(|| {
                make_zip(&[
                    ("ComfyUI-GGUF-abc/__init__.py", b"NODE_CLASS_MAPPINGS = {}"),
                    ("ComfyUI-GGUF-abc/requirements.txt", b"gguf>=0.13.0\n"),
                ])
            });
            let rtx_zip = rtx_body.unwrap_or_else(|| {
                make_zip(&[
                    ("Nvidia_RTX_Nodes_ComfyUI-abc/__init__.py", b"import nvvfx"),
                    (
                        "Nvidia_RTX_Nodes_ComfyUI-abc/requirements.txt",
                        b"nvidia-vfx\n",
                    ),
                ])
            });
            // No requirements.txt -- matches the real ComfyUI_IPAdapter_plus,
            // which ships none for its base (non-FaceID) functionality.
            let ipadapter_zip = make_zip(&[(
                "ComfyUI_IPAdapter_plus-abc/__init__.py",
                b"NODE_CLASS_MAPPINGS = {}",
            )]);
            let (u, s, n, r, ip) = (
                uv_zip.clone(),
                src_zip.clone(),
                node_zip.clone(),
                rtx_zip.clone(),
                ipadapter_zip.clone(),
            );
            let app = Router::new()
                .route(
                    "/uv/uv.zip",
                    get(move || {
                        let b = u.clone();
                        async move { Body::from(b) }
                    }),
                )
                .route(
                    "/src/comfy.zip",
                    get(move || {
                        let b = s.clone();
                        async move { Body::from(b) }
                    }),
                )
                .route(
                    "/node/gguf.zip",
                    get(move || {
                        let b = n.clone();
                        async move { Body::from(b) }
                    }),
                )
                .route(
                    "/rtx/rtx.zip",
                    get(move || {
                        let b = r.clone();
                        async move { Body::from(b) }
                    }),
                )
                .route(
                    "/ipadapter/ipadapter.zip",
                    get(move || {
                        let b = ip.clone();
                        async move { Body::from(b) }
                    }),
                );
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .unwrap();
            let port = listener.local_addr().unwrap().port();
            tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

            Self {
                port,
                uv_sha: sha(&uv_zip),
                src_sha: sha(&src_zip),
                node_sha: sha(&node_zip),
                rtx_sha: sha(&rtx_zip),
                ipadapter_sha: sha(&ipadapter_zip),
                uv_zip,
                src_zip,
                node_zip,
                rtx_zip,
                ipadapter_zip,
            }
        }

        fn spec(&self) -> (String, String, String, String, String, [Archive<'_>; 5]) {
            let (ub, cb, nb, rb, ib) = (
                format!("http://127.0.0.1:{}/uv", self.port),
                format!("http://127.0.0.1:{}/src", self.port),
                format!("http://127.0.0.1:{}/node", self.port),
                format!("http://127.0.0.1:{}/rtx", self.port),
                format!("http://127.0.0.1:{}/ipadapter", self.port),
            );
            let archives = [
                Archive {
                    name: "uv.zip",
                    sha256: &self.uv_sha,
                    size: self.uv_zip.len() as u64,
                },
                Archive {
                    name: "comfy.zip",
                    sha256: &self.src_sha,
                    size: self.src_zip.len() as u64,
                },
                Archive {
                    name: "gguf.zip",
                    sha256: &self.node_sha,
                    size: self.node_zip.len() as u64,
                },
                Archive {
                    name: "rtx.zip",
                    sha256: &self.rtx_sha,
                    size: self.rtx_zip.len() as u64,
                },
                Archive {
                    name: "ipadapter.zip",
                    sha256: &self.ipadapter_sha,
                    size: self.ipadapter_zip.len() as u64,
                },
            ];
            (ub, cb, nb, rb, ib, archives)
        }
    }

    async fn run_install_with<F>(
        fx: &Fixtures,
        tmp: &Path,
        runner: &dyn CmdRunner,
        on_progress: F,
    ) -> Result<()>
    where
        F: Fn(InstallPhase, u64, u64) + Send + Sync,
    {
        let (ub, cb, nb, rb, ib, a) = fx.spec();
        let spec = FetchSpec {
            uv_base: &ub,
            comfy_base: &cb,
            gguf_base: &nb,
            rtx_base: &rb,
            ipadapter_base: &ib,
            uv: &a[0],
            comfy: &a[1],
            gguf: &a[2],
            rtx: &a[3],
            ipadapter: &a[4],
        };
        install_with(tmp, false, runner, &spec, on_progress).await
    }

    #[tokio::test]
    async fn refuses_in_offline_mode() {
        let tmp = tempfile::tempdir().unwrap();
        let err = install(tmp.path(), true, &RecordingRunner::default(), |_, _, _| {})
            .await
            .unwrap_err();
        assert!(err.to_string().contains("offline mode"));
    }

    #[tokio::test]
    async fn idempotent_when_already_installed() {
        let tmp = tempfile::tempdir().unwrap();
        let py = venv_python(tmp.path());
        std::fs::create_dir_all(py.parent().unwrap()).unwrap();
        std::fs::write(&py, b"py").unwrap();
        std::fs::write(comfy_home(tmp.path()).join("main.py"), b"# comfy").unwrap();
        std::fs::create_dir_all(gguf_node_dir(tmp.path())).unwrap();
        std::fs::write(gguf_node_dir(tmp.path()).join("__init__.py"), b"x").unwrap();
        std::fs::create_dir_all(rtx_node_dir(tmp.path())).unwrap();
        std::fs::write(rtx_node_dir(tmp.path()).join("__init__.py"), b"x").unwrap();
        std::fs::create_dir_all(ipadapter_node_dir(tmp.path())).unwrap();
        std::fs::write(ipadapter_node_dir(tmp.path()).join("__init__.py"), b"x").unwrap();

        let runner = RecordingRunner::default();
        install(tmp.path(), true, &runner, |_, _, _| {})
            .await
            .unwrap();
        assert!(runner.calls.lock().unwrap().is_empty(), "nothing to do");
    }

    #[tokio::test]
    async fn full_install_fetches_all_five_then_runs_the_uv_steps_in_order() {
        let fx = Fixtures::serve(None, None, None).await;
        let tmp = tempfile::tempdir().unwrap();
        let runner = VenvCreatingRunner {
            py: venv_python(tmp.path()),
            calls: Mutex::new(Vec::new()),
        };
        let phases: Mutex<Vec<InstallPhase>> = Mutex::new(Vec::new());

        run_install_with(&fx, tmp.path(), &runner, |p, _, _| {
            phases.lock().unwrap().push(p)
        })
        .await
        .unwrap();

        assert_eq!(std::fs::read(uv_bin(tmp.path())).unwrap(), b"MZ uv");
        assert!(comfy_home(tmp.path()).join("main.py").is_file());
        assert!(gguf_node_dir(tmp.path()).join("__init__.py").is_file());
        assert!(
            !gguf_node_dir(tmp.path()).join("ComfyUI-GGUF-abc").exists(),
            "flattened"
        );
        assert!(rtx_node_dir(tmp.path()).join("__init__.py").is_file());
        assert!(
            !rtx_node_dir(tmp.path())
                .join("Nvidia_RTX_Nodes_ComfyUI-abc")
                .exists(),
            "flattened"
        );
        assert!(ipadapter_node_dir(tmp.path()).join("__init__.py").is_file());
        assert!(
            !ipadapter_node_dir(tmp.path())
                .join("ComfyUI_IPAdapter_plus-abc")
                .exists(),
            "flattened"
        );

        let calls = runner.calls.into_inner().unwrap();
        assert_eq!(
            calls.len(),
            5,
            "venv, torch, requirements, gguf node, rtx node: {calls:?}"
        );
        assert_eq!(calls[0][0], "venv");
        assert!(
            calls[1].contains(&"--index-url".to_string())
                && calls[1].contains(&"torch".to_string())
        );
        assert!(calls[2].last().unwrap().ends_with("requirements.txt"));
        assert!(calls[3]
            .last()
            .unwrap()
            .replace('\\', "/")
            .ends_with("custom_nodes/ComfyUI-GGUF/requirements.txt"));
        assert!(calls[4]
            .last()
            .unwrap()
            .replace('\\', "/")
            .ends_with("custom_nodes/Nvidia_RTX_Nodes_ComfyUI/requirements.txt"));

        let phases = phases.into_inner().unwrap();
        for expected in [
            InstallPhase::Extracting,
            InstallPhase::CreatingVenv,
            InstallPhase::InstallingTorch,
            InstallPhase::InstallingDeps,
            InstallPhase::InstallingNode,
        ] {
            assert!(
                phases.contains(&expected),
                "missing {expected:?} in {phases:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_failing_uv_step_surfaces_the_error() {
        let fx = Fixtures::serve(None, None, None).await;
        let tmp = tempfile::tempdir().unwrap();
        let err = run_install_with(&fx, tmp.path(), &FailingRunner, |_, _, _| {})
            .await
            .unwrap_err();
        assert!(err.to_string().contains("boom running uv"));
    }

    #[tokio::test]
    async fn a_bad_source_hash_aborts_before_the_uv_steps() {
        let fx = Fixtures::serve(Some(b"corrupt".to_vec()), None, None).await;
        let tmp = tempfile::tempdir().unwrap();
        let runner = RecordingRunner::default();

        // Override the source sha to a wrong one.
        let (ub, cb, nb, rb, ib, a) = fx.spec();
        let spec = FetchSpec {
            uv_base: &ub,
            comfy_base: &cb,
            gguf_base: &nb,
            rtx_base: &rb,
            ipadapter_base: &ib,
            uv: &a[0],
            comfy: &Archive {
                name: "comfy.zip",
                sha256: "0000000000000000000000000000000000000000000000000000000000000000",
                size: 7,
            },
            gguf: &a[2],
            rtx: &a[3],
            ipadapter: &a[4],
        };
        let err = install_with(tmp.path(), false, &runner, &spec, |_, _, _| {})
            .await
            .unwrap_err();
        assert!(err.to_string().contains("SHA-256 mismatch"));
        assert!(runner.calls.lock().unwrap().is_empty(), "no uv steps ran");
        assert!(uv_bin(tmp.path()).is_file(), "uv still landed");
    }

    /// The real thing: run the whole pinned install against GitHub + PyPI.
    /// `#[ignore]` — downloads gigabytes. Run explicitly for the slice smoke:
    /// `cargo test -p aiwm-core --lib comfyui::install::tests::real -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "network + disk: downloads uv, ComfyUI source and a CUDA torch build"]
    async fn real_pinned_install() {
        let tmp = tempfile::tempdir().unwrap();
        install(tmp.path(), false, &SystemRunner, |phase, done, total| {
            eprintln!("  {phase:?} {done}/{total}");
        })
        .await
        .expect("the pinned ComfyUI install should succeed on this machine");

        let home = comfy_home(tmp.path());
        assert!(venv_python(tmp.path()).is_file());
        assert!(home.join("main.py").is_file());
        assert!(gguf_node_dir(tmp.path()).join("__init__.py").is_file());
        assert!(rtx_node_dir(tmp.path()).join("__init__.py").is_file());
        assert!(ipadapter_node_dir(tmp.path()).join("__init__.py").is_file());
        // torch, the GGUF node's `gguf` dep, and the RTX node's `nvvfx` dep all
        // import (proves the wheels + Python match; not the GPU driver — that
        // waits for a real render in 3.4 / the upscale slice). IPAdapter Plus
        // ships no requirements.txt for its base functionality, so there's no
        // matching import to prove here -- the real end-to-end job run is
        // what actually proves it (Story Studio Phase 2).
        SystemRunner
            .run(
                &venv_python(tmp.path()),
                &[
                    "-c",
                    "import torch, gguf, nvvfx; print('ok', torch.__version__)",
                ],
                &[],
            )
            .await
            .expect("torch, gguf and nvvfx should import in the fresh venv");
    }
}
