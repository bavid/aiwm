//! The app in a browser: who may talk to the server, and the built interface
//! as static files. Used by `aiwm-cored` on a machine without a desktop
//! (Linux server, Docker); the desktop app only uses the access check.
//!
//! The server was written for `127.0.0.1` alone (ADR-008). That keeps other
//! computers out, but not web pages: any site open in the user's browser can
//! send requests to `127.0.0.1`, and with a rebound DNS name even read the
//! answers. [`guard`] therefore refuses foreign host names and foreign
//! origins, always. Serving the interface or listening beyond this computer
//! needs a password as well: neither a proxy in front of the server nor a
//! neighbouring container looks any different from a local browser.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use tokio::sync::Semaphore;

use super::http::{error_response, token_matches};
use crate::{CoreError, Result};

const SESSION_COOKIE: &str = "aiwm_session";
const MIN_PASSWORD_LEN: usize = 8;
const WRONG_PASSWORD_PAUSE: Duration = Duration::from_millis(400);
/// What the desktop shell's own page sends as its origin.
const DESKTOP_ORIGINS: [&str; 3] = [
    "tauri://localhost",
    "http://tauri.localhost",
    "https://tauri.localhost",
];
/// The interface's dev server (`pnpm dev`), for the desktop shell in a debug build.
const DEV_ORIGIN: &str = "http://localhost:5173";
const PAGE_CSP: &str = "default-src 'self'; img-src 'self' data: blob:; media-src 'self' blob:; \
                        object-src 'none'; base-uri 'none'; frame-ancestors 'none'";

/// How the server is reached.
#[derive(Clone)]
pub struct WebOptions {
    /// Address to listen on; loopback unless told otherwise.
    pub listen: IpAddr,
    /// The built interface (`ui/dist`) to serve at `/`.
    pub ui_dir: Option<PathBuf>,
    /// Host names besides `localhost` this server answers to.
    pub hosts: Vec<String>,
    /// Asked for by the browser when set.
    pub password: Option<String>,
}

impl std::fmt::Debug for WebOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebOptions")
            .field("listen", &self.listen)
            .field("ui_dir", &self.ui_dir)
            .field("hosts", &self.hosts)
            .field("has_password", &self.password.is_some())
            .finish()
    }
}

impl Default for WebOptions {
    fn default() -> Self {
        Self {
            listen: Ipv4Addr::LOCALHOST.into(),
            ui_dir: None,
            hosts: Vec::new(),
            password: None,
        }
    }
}

impl WebOptions {
    /// Reads `AIWM_LISTEN`, `AIWM_WEB_DIR`, `AIWM_WEB_HOSTS` and
    /// `AIWM_WEB_PASSWORD`.
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let get = |key: &str| {
            lookup(key)
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        };
        let listen = match get("AIWM_LISTEN") {
            Some(v) => v.parse().map_err(|_| {
                CoreError::Config(format!("AIWM_LISTEN must be an IP address, got {v:?}"))
            })?,
            None => Ipv4Addr::LOCALHOST.into(),
        };
        let options = Self {
            listen,
            ui_dir: get("AIWM_WEB_DIR").map(PathBuf::from),
            hosts: get("AIWM_WEB_HOSTS")
                .map(|v| v.split(',').map(|h| h.trim().to_lowercase()).collect())
                .unwrap_or_default(),
            password: get("AIWM_WEB_PASSWORD"),
        };
        options.validate()?;
        Ok(options)
    }

    fn validate(&self) -> Result<()> {
        let is_open = self.ui_dir.is_some() || !self.listen.is_loopback() || !self.hosts.is_empty();
        match &self.password {
            Some(p) if p.chars().count() < MIN_PASSWORD_LEN => Err(CoreError::Config(format!(
                "AIWM_WEB_PASSWORD needs at least {MIN_PASSWORD_LEN} characters"
            ))),
            None if is_open => Err(CoreError::Config(
                "AIWM in the browser needs a password — set AIWM_WEB_PASSWORD".into(),
            )),
            _ => Ok(()),
        }
    }
}

/// What [`guard`] checks against.
#[derive(Debug)]
pub(super) struct Access {
    hosts: Vec<String>,
    login: Option<Login>,
}

struct Login {
    password: String,
    /// Handed out as a cookie after the password was right, so that images
    /// and WebSockets, which cannot carry the password, are let in too.
    session: String,
    /// One password is checked at a time, see [`Login::check`].
    turn: Arc<Semaphore>,
}

impl Login {
    /// Compares one password. A wrong one keeps the next check waiting, also
    /// after its sender hung up, so guessing in parallel gains nothing.
    async fn check(&self, password: &str) -> bool {
        let Ok(turn) = self.turn.clone().acquire_owned().await else {
            return false;
        };
        if token_matches(password, &self.password) {
            return true;
        }
        tracing::warn!("a login with a wrong password was refused");
        tokio::spawn(async move {
            tokio::time::sleep(WRONG_PASSWORD_PAUSE).await;
            drop(turn);
        });
        false
    }
}

impl std::fmt::Debug for Login {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Login")
    }
}

impl Access {
    pub(super) fn new(options: &WebOptions) -> Self {
        Self {
            hosts: options.hosts.clone(),
            login: options.password.clone().map(|password| Login {
                password,
                // Two v7 ids carry 148 random bits.
                session: format!("{}{}", uuid::Uuid::now_v7(), uuid::Uuid::now_v7()),
                turn: Arc::new(Semaphore::new(1)),
            }),
        }
    }

    fn is_own_host(&self, host: &str) -> bool {
        let name = host_name(host).to_lowercase();
        matches!(name.as_str(), "localhost" | "127.0.0.1" | "[::1]") || self.hosts.contains(&name)
    }
}

/// `example.org:8080` → `example.org`; an IPv6 address keeps its brackets.
fn host_name(host: &str) -> &str {
    match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    }
}

fn is_own_origin(origin: &str, host: Option<&str>) -> bool {
    let is_same_host = origin
        .split_once("://")
        .is_some_and(|(_, authority)| Some(authority) == host);
    is_same_host
        || DESKTOP_ORIGINS.contains(&origin)
        || (cfg!(debug_assertions) && origin == DEV_ORIGIN)
}

/// Runs before every route. `/v1` is left alone: other programs use it, and
/// it asks for its own token.
pub(super) async fn guard(State(access): State<Arc<Access>>, req: Request, next: Next) -> Response {
    if req.uri().path().starts_with("/v1/") {
        return next.run(req).await;
    }
    let headers = req.headers();
    let text = |name: header::HeaderName| headers.get(name).map(|v| v.to_str().unwrap_or("?"));
    let host = text(header::HOST);
    if host.is_some_and(|h| !access.is_own_host(h)) {
        return error_response(
            StatusCode::FORBIDDEN,
            "this address is not allowed — add it to AIWM_WEB_HOSTS",
        );
    }
    if text(header::ORIGIN).is_some_and(|o| !is_own_origin(o, host)) {
        return error_response(
            StatusCode::FORBIDDEN,
            "requests from other sites are refused",
        );
    }
    let Some(login) = &access.login else {
        return next.run(req).await;
    };
    if cookie(headers, SESSION_COOKIE).is_some_and(|c| token_matches(c, &login.session)) {
        return next.run(req).await;
    }
    let is_right = match basic_password(headers) {
        Some(password) => login.check(&password).await,
        None => false,
    };
    if !is_right {
        let mut resp = error_response(StatusCode::UNAUTHORIZED, "password needed");
        resp.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            HeaderValue::from_static("Basic realm=\"AIWM\", charset=\"UTF-8\""),
        );
        return resp;
    }
    let cookie = format!(
        "{SESSION_COOKIE}={}; HttpOnly; SameSite=Strict; Path=/",
        login.session
    );
    let mut resp = next.run(req).await;
    if let Ok(value) = HeaderValue::from_str(&cookie) {
        resp.headers_mut().append(header::SET_COOKIE, value);
    }
    resp
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(k, v)| (k == name).then_some(v))
}

/// The password of a `Basic` login; the user name is ignored.
fn basic_password(headers: &HeaderMap) -> Option<String> {
    let encoded = headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Basic ")?;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    let (_, password) = std::str::from_utf8(&decoded).ok()?.split_once(':')?;
    Some(password.to_string())
}

/// The built interface, listed once at start: a request can only name a file
/// from this list, never a path.
#[derive(Debug, Default)]
pub(super) struct Pages {
    files: BTreeMap<String, PathBuf>,
}

impl Pages {
    pub(super) fn read(dir: &Path) -> Result<Self> {
        let files: BTreeMap<String, PathBuf> = walkdir::WalkDir::new(dir)
            .into_iter()
            .filter_map(std::result::Result::ok)
            .filter(|e| e.file_type().is_file())
            .filter_map(|e| {
                let rel = e.path().strip_prefix(dir).ok()?;
                let parts: Vec<_> = rel.iter().map(|p| p.to_string_lossy()).collect();
                Some((format!("/{}", parts.join("/")), e.path().to_path_buf()))
            })
            .collect();
        if !files.contains_key("/index.html") {
            return Err(CoreError::Config(format!(
                "AIWM_WEB_DIR {} holds no built interface (index.html is missing)",
                dir.display()
            )));
        }
        Ok(Self { files })
    }

    pub(super) async fn serve(&self, method: &Method, path: &str) -> Response {
        let path = if path == "/" { "/index.html" } else { path };
        let file = self.files.get(path).filter(|_| *method == Method::GET);
        let Some(file) = file else {
            return error_response(StatusCode::NOT_FOUND, "no such page");
        };
        let bytes = match tokio::fs::read(file).await {
            Ok(bytes) => bytes,
            Err(e) => {
                tracing::error!(file = %file.display(), error = %e, "interface file unreadable");
                return error_response(StatusCode::INTERNAL_SERVER_ERROR, "file unreadable");
            }
        };
        // Vite puts a content hash into every name under /assets.
        let caching = if path.starts_with("/assets/") {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        (
            [
                (header::CONTENT_TYPE, content_type(path)),
                (header::CACHE_CONTROL, caching),
                (header::CONTENT_SECURITY_POLICY, PAGE_CSP),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (header::REFERRER_POLICY, "no-referrer"),
            ],
            bytes,
        )
            .into_response()
    }
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, ext)| ext) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
#[path = "web_tests.rs"]
mod tests;
