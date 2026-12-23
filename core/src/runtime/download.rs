//! Verified downloads + the `uv` toolchain, shared by the runtime and agent
//! installers (llama.cpp, ComfyUI, Hermes).
//!
//! Stream a file while hashing it, reject on a size or SHA-256 mismatch (and
//! delete the partial), then unpack the archive. These hit GitHub / PyPI — not
//! `127.0.0.1` — but only ever behind an explicit "set up <runtime>" action,
//! and every caller refuses first in offline mode (ADR-009).

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt as _;

use crate::{CoreError, Result};

/// Pinned `uv` (astral-sh) — a single static binary, `0.12.11`. Bump this URL
/// together with [`UV_ARCHIVE`]'s digest + size.
pub(crate) const UV_RELEASE_BASE: &str =
    "https://github.com/astral-sh/uv/releases/download/0.12.11";

/// The `uv` archive for [`UV_RELEASE_BASE`] on this platform. SHA-256 from the
/// release's published `.sha256` sidecar; size from the release asset.
#[cfg(windows)]
pub(crate) const UV_ARCHIVE: Archive<'static> = Archive {
    name: "uv-x86_64-pc-windows-msvc.zip",
    sha256: "e94225dea91e051472847bd6d146d7d66c4f54ffcd1f106678866a99580845f9",
    size: 16_996_332,
};
#[cfg(not(windows))]
pub(crate) const UV_ARCHIVE: Archive<'static> = Archive {
    name: "uv-x86_64-unknown-linux-gnu.tar.gz",
    sha256: "4ae93e0f148a18434cc094072547cec88912fc4a72b984183c7d0d0e9586cb5e",
    size: 19_422_570,
};

const UV_EXE: &str = if cfg!(windows) { "uv.exe" } else { "uv" };

/// One archive to fetch: URL basename, expected SHA-256 (lowercase hex) and
/// exact byte size. Both are checked.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Archive<'a> {
    pub name: &'a str,
    pub sha256: &'a str,
    pub size: u64,
}

fn dl_err(msg: impl std::fmt::Display) -> CoreError {
    CoreError::Config(format!("download: {msg}"))
}

/// GET `url`, streaming to `dest` while hashing. Verifies size + SHA-256 and
/// deletes `dest` on any mismatch. `on_bytes` reports cumulative bytes written.
pub(crate) async fn download_verified(
    url: &str,
    archive: &Archive<'_>,
    dest: &Path,
    on_bytes: impl Fn(u64),
) -> Result<()> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("aiwm/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| dl_err(format!("build http client: {e}")))?;

    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| dl_err(format!("GET {url}: {e}")))?
        .error_for_status()
        .map_err(|e| dl_err(format!("GET {url}: {e}")))?;

    let mut file = tokio::fs::File::create(dest)
        .await
        .map_err(|e| dl_err(format!("create {}: {e}", dest.display())))?;
    let mut hasher = Sha256::new();
    let mut downloaded = 0u64;
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| dl_err(format!("download {url}: {e}")))?
    {
        hasher.update(&chunk);
        file.write_all(&chunk)
            .await
            .map_err(|e| dl_err(format!("write {}: {e}", dest.display())))?;
        downloaded += chunk.len() as u64;
        on_bytes(downloaded);
    }
    file.flush().await.ok();
    drop(file);

    if downloaded != archive.size {
        let _ = tokio::fs::remove_file(dest).await;
        return Err(dl_err(format!(
            "{}: expected {} bytes, got {downloaded}",
            archive.name, archive.size
        )));
    }
    let got = hex(&hasher.finalize());
    if got != archive.sha256 {
        let _ = tokio::fs::remove_file(dest).await;
        return Err(dl_err(format!(
            "{}: SHA-256 mismatch — expected {}, got {got}",
            archive.name, archive.sha256
        )));
    }
    Ok(())
}

/// Download + verify + unpack the pinned `uv` into `<dir>/uv/`, returning the
/// executable path. Idempotent — skips the fetch when it is already there.
/// `base` / `archive` are parameters so the installers' tests can substitute a
/// local server (production passes [`UV_RELEASE_BASE`] / [`UV_ARCHIVE`]).
pub(crate) async fn ensure_uv(
    base: &str,
    archive: &Archive<'_>,
    dir: &Path,
    on_bytes: impl Fn(u64),
) -> Result<PathBuf> {
    let exe = dir.join("uv").join(UV_EXE);
    if exe.is_file() {
        return Ok(exe);
    }
    let staging = dir.join(".uv-download");
    let _ = tokio::fs::remove_dir_all(&staging).await;
    tokio::fs::create_dir_all(&staging)
        .await
        .map_err(|e| dl_err(format!("create {}: {e}", staging.display())))?;
    let zip = staging.join(archive.name);
    download_verified(&format!("{base}/{}", archive.name), archive, &zip, on_bytes).await?;
    extract(&zip, &dir.join("uv")).await?;
    let _ = tokio::fs::remove_dir_all(&staging).await;
    Ok(exe)
}

/// Unpack a release archive into `target`: a `.zip`, or a `.tar.gz` whose
/// single wrapping folder (if it has one) is dropped.
pub(crate) async fn extract(archive: &Path, target: &Path) -> Result<()> {
    if archive.extension().is_some_and(|e| e == "zip") {
        return extract_zip(archive, target).await;
    }
    let (archive, target) = (archive.to_path_buf(), target.to_path_buf());
    tokio::task::spawn_blocking(move || untar_blocking(&archive, &target))
        .await
        .map_err(|e| dl_err(format!("extract worker panicked: {e}")))?
}

/// Unpacks next to its destination first, then moves the content over: the
/// `tar` crate refuses paths and links that leave the folder it unpacks into,
/// and keeps the executable bits and library links Linux builds rely on.
fn untar_blocking(archive: &Path, target: &Path) -> Result<()> {
    let at =
        |what: &str, p: &Path, e: std::io::Error| dl_err(format!("{what} {}: {e}", p.display()));
    let staging = target.join(".unpack");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| at("create", &staging, e))?;

    let file = std::fs::File::open(archive).map_err(|e| at("open", archive, e))?;
    tar::Archive::new(flate2::read::GzDecoder::new(file))
        .unpack(&staging)
        .map_err(|e| at("unpack", archive, e))?;

    let entries = |dir: &Path| -> Result<Vec<PathBuf>> {
        std::fs::read_dir(dir)
            .and_then(|r| r.map(|e| e.map(|e| e.path())).collect())
            .map_err(|e| at("read", dir, e))
    };
    let mut content = entries(&staging)?;
    if let [only] = content.as_slice() {
        // Not `is_dir`, which would follow a link out of the archive.
        if only.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            content = entries(only)?;
        }
    }
    for from in content {
        let Some(name) = from.file_name() else {
            continue;
        };
        let to = target.join(name);
        std::fs::rename(&from, &to).map_err(|e| at("move to", &to, e))?;
    }
    std::fs::remove_dir_all(&staging).map_err(|e| at("remove", &staging, e))
}

/// Unpack `zip_path` into `target`, rejecting entries with unsafe paths.
async fn extract_zip(zip_path: &Path, target: &Path) -> Result<()> {
    unzip(zip_path, target, 0).await
}

/// Like [`extract_zip`], but drops the first path segment of every entry — for
/// GitHub source archives, which wrap everything in `<repo>-<ref>/`.
pub(crate) async fn extract_zip_flat(zip_path: &Path, target: &Path) -> Result<()> {
    unzip(zip_path, target, 1).await
}

async fn unzip(zip_path: &Path, target: &Path, strip: usize) -> Result<()> {
    let (zip_path, target) = (zip_path.to_path_buf(), target.to_path_buf());
    tokio::task::spawn_blocking(move || unzip_blocking(&zip_path, &target, strip))
        .await
        .map_err(|e| dl_err(format!("extract worker panicked: {e}")))?
}

fn unzip_blocking(zip_path: &Path, target: &Path, strip: usize) -> Result<()> {
    use std::io::Write as _;

    let file = std::fs::File::open(zip_path)
        .map_err(|e| dl_err(format!("open {}: {e}", zip_path.display())))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| dl_err(format!("read {}: {e}", zip_path.display())))?;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| dl_err(format!("zip entry {i}: {e}")))?;
        let Some(rel) = entry.enclosed_name() else {
            return Err(dl_err(format!(
                "zip entry {:?} has an unsafe path",
                entry.name()
            )));
        };
        let rel: std::path::PathBuf = rel.components().skip(strip).collect();
        if rel.as_os_str().is_empty() {
            continue; // the stripped top-level dir entry itself
        }
        let out = target.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out)
                .map_err(|e| dl_err(format!("create {}: {e}", out.display())))?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| dl_err(format!("create {}: {e}", parent.display())))?;
        }
        let mut w = std::fs::File::create(&out)
            .map_err(|e| dl_err(format!("create {}: {e}", out.display())))?;
        std::io::copy(&mut entry, &mut w)
            .map_err(|e| dl_err(format!("write {}: {e}", out.display())))?;
        w.flush().ok();
    }
    Ok(())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
    }
    s
}

// --- subprocess boundary ----------------------------------------------------

/// Runs one external command (a `uv` / `pip` step). Injected so the install
/// orchestration is testable without a real Python toolchain.
#[async_trait::async_trait]
pub(crate) trait CmdRunner: Send + Sync {
    async fn run(&self, program: &Path, args: &[&str], env: &[(&str, &str)]) -> Result<()>;

    /// Like [`run`](Self::run), but returns the command's stdout — the trainer
    /// adapter's import probe reads JSON the child prints
    /// (`runtime::training::TrainingAdapter::probe`). Defaults to an explicit
    /// error so a runner that only records arguments (every installer test
    /// fake) fails loudly instead of silently reporting empty output; runners
    /// used for probing override it.
    async fn run_capture(
        &self,
        program: &Path,
        _args: &[&str],
        _env: &[(&str, &str)],
    ) -> Result<String> {
        Err(dl_err(format!(
            "this runner cannot capture the output of {}",
            program.display()
        )))
    }
}

/// The real runner: `tokio::process::Command`, non-zero exit → error with the
/// tail of stderr.
pub(crate) struct SystemRunner;

#[async_trait::async_trait]
impl CmdRunner for SystemRunner {
    async fn run(&self, program: &Path, args: &[&str], env: &[(&str, &str)]) -> Result<()> {
        self.run_capture(program, args, env).await.map(|_| ())
    }

    async fn run_capture(
        &self,
        program: &Path,
        args: &[&str],
        env: &[(&str, &str)],
    ) -> Result<String> {
        let mut cmd = tokio::process::Command::new(program);
        cmd.args(args).kill_on_drop(true);
        for (k, v) in env {
            cmd.env(k, v);
        }
        let out = cmd
            .output()
            .await
            .map_err(|e| dl_err(format!("run {}: {e}", program.display())))?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        let tail: String = stderr
            .lines()
            .rev()
            .take(8)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        Err(dl_err(format!(
            "{} {} exited with {}:\n{tail}",
            program
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("cmd"),
            args.first().copied().unwrap_or(""),
            out.status
        )))
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::io::Write as _;

    /// A `.tar.gz` of `(name, contents, mode)` entries.
    pub(crate) fn make_tar_gz(entries: &[(&str, &[u8], u32)]) -> Vec<u8> {
        let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut tar = tar::Builder::new(gz);
        for (name, data, mode) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(*mode);
            tar.append_data(&mut header, name, *data).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    /// A minimal stored (uncompressed) zip of `(name, contents)` entries.
    pub(crate) fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(&mut buf));
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            for (name, data) in entries {
                w.start_file(*name, opts).unwrap();
                w.write_all(data).unwrap();
            }
            w.finish().unwrap();
        }
        buf
    }
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::header;
    use axum::response::IntoResponse;
    use axum::routing::get;
    use axum::Router;

    use super::test_support::{make_tar_gz, make_zip};
    use super::*;

    #[test]
    fn hex_encodes_lowercase() {
        assert_eq!(hex(&[0x00, 0x0f, 0xa0, 0xff]), "000fa0ff");
    }

    #[tokio::test]
    async fn extract_unpacks_every_entry() {
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("a.zip");
        std::fs::write(&zip, make_zip(&[("bin/x.exe", b"MZ"), ("y.dll", b"dll")])).unwrap();

        extract_zip(&zip, tmp.path()).await.unwrap();

        assert_eq!(std::fs::read(tmp.path().join("bin/x.exe")).unwrap(), b"MZ");
        assert!(tmp.path().join("y.dll").is_file());
    }

    #[tokio::test]
    async fn a_tar_gz_loses_its_wrapping_folder_and_keeps_its_modes() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.tar.gz");
        let entries: [(&str, &[u8], u32); 2] = [
            ("rel-1/server", b"ELF", 0o755),
            ("rel-1/lib/x.so", b"so", 0o644),
        ];
        std::fs::write(&file, make_tar_gz(&entries)).unwrap();
        let target = tmp.path().join("out");

        extract(&file, &target).await.unwrap();

        assert_eq!(std::fs::read(target.join("server")).unwrap(), b"ELF");
        assert!(target.join("lib/x.so").is_file());
        assert!(!target.join("rel-1").exists() && !target.join(".unpack").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |p: &str| target.join(p).metadata().unwrap().permissions().mode();
            assert_ne!(mode("server") & 0o100, 0);
            assert_eq!(mode("lib/x.so") & 0o100, 0);
        }
    }

    #[tokio::test]
    async fn a_flat_tar_gz_unpacks_as_it_is() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("a.tar.gz");
        std::fs::write(
            &file,
            make_tar_gz(&[("coli", b"#!", 0o755), ("b.py", b"b", 0o644)]),
        )
        .unwrap();
        extract(&file, &tmp.path().join("out")).await.unwrap();
        assert!(tmp.path().join("out/coli").is_file());
        assert!(tmp.path().join("out/b.py").is_file());
    }

    #[tokio::test]
    async fn extract_flat_drops_the_wrapping_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("src.zip");
        std::fs::write(
            &zip,
            make_zip(&[
                ("ComfyUI-0.34.0/", b""),
                ("ComfyUI-0.34.0/main.py", b"# comfy"),
                ("ComfyUI-0.34.0/comfy/model.py", b"x"),
            ]),
        )
        .unwrap();

        extract_zip_flat(&zip, tmp.path()).await.unwrap();

        assert_eq!(
            std::fs::read(tmp.path().join("main.py")).unwrap(),
            b"# comfy"
        );
        assert!(tmp.path().join("comfy/model.py").is_file());
        assert!(!tmp.path().join("ComfyUI-0.34.0").exists());
    }

    #[tokio::test]
    async fn download_verified_rejects_a_bad_hash() {
        let body = b"not the real archive".to_vec();
        let app = Router::new().route(
            "/x.zip",
            get(move || {
                let body = body.clone();
                async move {
                    (
                        [(header::CONTENT_TYPE, "application/zip")],
                        Body::from(body),
                    )
                        .into_response()
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("x.zip");
        let archive = Archive {
            name: "x.zip",
            sha256: "0000000000000000000000000000000000000000000000000000000000000000",
            size: 20,
        };
        let err = download_verified(
            &format!("http://127.0.0.1:{port}/x.zip"),
            &archive,
            &dest,
            |_| {},
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("SHA-256 mismatch"));
        assert!(!dest.exists(), "a failed download must not leave the file");
    }
}
