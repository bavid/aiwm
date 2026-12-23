#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::body::Body;
use axum::routing::{get, post};
use axum::Router;
use tower::ServiceExt as _;

use super::*;

fn options(pairs: &[(&str, &str)]) -> Result<WebOptions> {
    WebOptions::from_lookup(|key| {
        pairs
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| (*v).to_string())
    })
}

fn app(options: &WebOptions) -> Router {
    Router::new()
        .route("/models", get(|| async { "models" }))
        .route("/import", post(|| async { "imported" }))
        .route("/v1/{*path}", get(|| async { "v1" }))
        .layer(axum::middleware::from_fn_with_state(
            Arc::new(Access::new(options)),
            guard,
        ))
}

async fn send(app: &Router, method: &str, path: &str, headers: &[(&str, &str)]) -> Response {
    let mut req = Request::builder().method(method).uri(path);
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    app.clone()
        .oneshot(req.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

#[tokio::test]
async fn a_foreign_host_name_is_refused() {
    let app = app(&WebOptions::default());
    for host in ["127.0.0.1:48160", "localhost", "[::1]:48160"] {
        let resp = send(&app, "GET", "/models", &[("host", host)]).await;
        assert_eq!(resp.status(), StatusCode::OK, "{host}");
    }
    for host in ["evil.example:48160", "localhost.evil.example", ""] {
        let resp = send(&app, "GET", "/models", &[("host", host)]).await;
        assert_eq!(resp.status(), StatusCode::FORBIDDEN, "{host}");
    }
}

#[tokio::test]
async fn a_page_of_another_site_cannot_post() {
    let app = app(&WebOptions::default());
    let host = ("host", "127.0.0.1:48160");
    let status = |origin: &'static str| {
        let app = app.clone();
        async move {
            send(&app, "POST", "/import", &[host, ("origin", origin)])
                .await
                .status()
        }
    };
    for own in [
        "http://127.0.0.1:48160",
        "http://tauri.localhost",
        "tauri://localhost",
    ] {
        assert_eq!(status(own).await, StatusCode::OK, "{own}");
    }
    // Another program's page on this computer is a stranger too.
    for foreign in ["https://evil.example", "http://127.0.0.1:3000", "null"] {
        assert_eq!(status(foreign).await, StatusCode::FORBIDDEN, "{foreign}");
    }
}

#[tokio::test]
async fn the_password_opens_a_session() {
    let options = options(&[
        ("AIWM_LISTEN", "0.0.0.0"),
        ("AIWM_WEB_PASSWORD", "correct horse"),
    ]);
    let app = app(&options.unwrap());
    let host = ("host", "localhost");
    let basic = |password: &str| {
        let raw = format!("me:{password}");
        let code = base64::engine::general_purpose::STANDARD.encode(raw);
        format!("Basic {code}")
    };

    let refused = send(&app, "GET", "/models", &[host]).await;
    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    assert!(refused.headers().contains_key("www-authenticate"));
    let wrong = send(
        &app,
        "GET",
        "/models",
        &[host, ("authorization", &basic("nope"))],
    )
    .await;
    assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);

    let auth = basic("correct horse");
    let ok = send(&app, "GET", "/models", &[host, ("authorization", &auth)]).await;
    assert_eq!(ok.status(), StatusCode::OK);
    let cookie = ok.headers()["set-cookie"].to_str().unwrap();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
    let session = cookie.split(';').next().unwrap();
    let with_cookie = send(&app, "GET", "/models", &[host, ("cookie", session)]).await;
    assert_eq!(with_cookie.status(), StatusCode::OK);
    let forged = send(
        &app,
        "GET",
        "/models",
        &[host, ("cookie", "aiwm_session=x")],
    )
    .await;
    assert_eq!(forged.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test(start_paused = true)]
async fn wrong_passwords_are_checked_one_after_another() {
    let access = Access::new(&options(&[("AIWM_WEB_PASSWORD", "correct horse")]).unwrap());
    let login = access.login.unwrap();
    let start = tokio::time::Instant::now();
    for _ in 0..3 {
        // Gives up at once, like a client that hangs up.
        assert!(!login.check("nope").await);
    }
    assert!(login.check("correct horse").await);
    assert!(start.elapsed() >= WRONG_PASSWORD_PAUSE * 3);
}

#[tokio::test]
async fn the_model_endpoint_keeps_its_own_token_check() {
    let app = app(&WebOptions::default());
    let resp = send(
        &app,
        "GET",
        "/v1/models",
        &[("host", "host.docker.internal")],
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
}

#[test]
fn opening_up_needs_a_password() {
    assert!(options(&[]).unwrap().listen.is_loopback());
    for pairs in [
        &[("AIWM_LISTEN", "0.0.0.0")][..],
        &[("AIWM_WEB_HOSTS", "ai.lan")][..],
        // A proxy on this computer would hand it to everyone.
        &[("AIWM_WEB_DIR", "/opt/aiwm/ui")][..],
        &[("AIWM_LISTEN", "0.0.0.0"), ("AIWM_WEB_PASSWORD", "short")][..],
        &[("AIWM_LISTEN", "everywhere")][..],
    ] {
        assert!(options(pairs).is_err(), "{pairs:?}");
    }
    let open = options(&[
        ("AIWM_LISTEN", "0.0.0.0"),
        ("AIWM_WEB_HOSTS", "AI.lan, box"),
        ("AIWM_WEB_PASSWORD", "long enough"),
    ])
    .unwrap();
    assert_eq!(open.hosts, ["ai.lan", "box"]);
    assert!(!format!("{open:?}").contains("long enough"));
}

#[tokio::test]
async fn only_listed_files_are_served() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("secret.txt"), "s").unwrap();
    let dist = tmp.path().join("dist");
    assert!(Pages::read(&dist).is_err(), "no interface there");
    std::fs::create_dir_all(dist.join("assets")).unwrap();
    std::fs::write(dist.join("index.html"), "<html>").unwrap();
    std::fs::write(dist.join("assets/a-1.js"), "1").unwrap();
    let pages = Pages::read(&dist).unwrap();

    let index = pages.serve(&Method::GET, "/").await;
    assert_eq!(index.status(), StatusCode::OK);
    assert_eq!(index.headers()["cache-control"], "no-cache");
    assert!(index.headers().contains_key("content-security-policy"));
    let script = pages.serve(&Method::GET, "/assets/a-1.js").await;
    assert_eq!(
        script.headers()["content-type"],
        "text/javascript; charset=utf-8"
    );
    for path in ["/../secret.txt", "/assets/../../secret.txt", "/nope"] {
        let resp = pages.serve(&Method::GET, path).await;
        assert_eq!(resp.status(), StatusCode::NOT_FOUND, "{path}");
    }
    let posted = pages.serve(&Method::POST, "/").await;
    assert_eq!(posted.status(), StatusCode::NOT_FOUND);
}
