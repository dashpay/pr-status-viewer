//! The static site, and that it never stands in for the API.

mod common;

use axum::http::{StatusCode, header};
use common::*;
use decisions_service::app::Options;
use decisions_service::site;
use pretty_assertions::assert_eq;

fn with_site() -> (Fixture, tempfile::TempDir) {
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path().join("site");
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::write(
        dir.join("index.html"),
        "<!doctype html><title>Decisions</title>",
    )
    .unwrap();
    std::fs::write(dir.join("assets").join("app.js"), "console.log('page')").unwrap();
    std::fs::write(folder.path().join("secret.txt"), "outside the site").unwrap();
    let mut service = service(Options::default());
    service.app = service.app.fallback_service(site::site(dir));
    (service, folder)
}

#[tokio::test]
async fn should_serve_the_page_with_strict_headers() {
    let (service, _folder) = with_site();
    for path in ["/", "/index.html", "/assets/app.js"] {
        let reply = get(path).send(&service.app).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        let policy = reply.header(header::CONTENT_SECURITY_POLICY).unwrap();
        assert!(policy.contains("frame-ancestors 'none'"), "{policy}");
        assert!(policy.contains("default-src 'none'"), "{policy}");
        assert!(policy.contains("script-src 'self'"), "{policy}");
        assert!(!policy.contains("script-src 'self' 'unsafe"), "{policy}");
        assert_eq!(
            reply.header(header::X_CONTENT_TYPE_OPTIONS),
            Some("nosniff")
        );
        assert_eq!(reply.header(header::REFERRER_POLICY), Some("no-referrer"));
    }
    let script = get("/assets/app.js").send(&service.app).await;
    assert_eq!(script.text(), "console.log('page')");
    assert!(
        script
            .header(header::CONTENT_TYPE)
            .unwrap()
            .contains("javascript")
    );
}

#[tokio::test]
async fn should_answer_the_pages_own_routes_with_the_page() {
    let (service, _folder) = with_site();
    for path in ["/decisions/D-1", "/needs-me", "/log?person=sam"] {
        let reply = get(path).send(&service.app).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        assert!(reply.text().contains("<title>Decisions</title>"), "{path}");
        assert!(reply.header(header::CONTENT_SECURITY_POLICY).is_some());
    }
    // Nothing outside the folder is ever served.
    for path in [
        "/../secret.txt",
        "/%2e%2e/secret.txt",
        "/assets/../../secret.txt",
    ] {
        let reply = get(path).send(&service.app).await;
        assert!(!reply.text().contains("outside the site"), "{path}");
    }
}

#[tokio::test]
async fn should_never_answer_an_api_call_with_the_page() {
    let (service, _folder) = with_site();
    let token = service.token("ana", "Mac");
    // Not signed in: the 401, never the page.
    for path in ["/api/v1/decisions", "/api/v1/nothing", "/api"] {
        let reply = get(path).send(&service.app).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(reply.header(header::CACHE_CONTROL), Some("no-store"));
        assert!(!reply.text().contains("<title>"));
    }
    // Signed in: the answer is never stored by a browser or a cache.
    let reply = get("/api/v1/decisions")
        .bearer(&token)
        .send(&service.app)
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.header(header::CACHE_CONTROL), Some("no-store"));
    assert_eq!(
        reply.header(header::X_CONTENT_TYPE_OPTIONS),
        Some("nosniff")
    );
    let missing = get("/api/v1/nothing")
        .bearer(&token)
        .send(&service.app)
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert!(!missing.text().contains("<title>"));
    // Sign-in is off here: its routes say so, and are not the page.
    let login = get("/auth/login").send(&service.app).await;
    assert_eq!(login.status, StatusCode::NOT_FOUND);
    assert!(!login.text().contains("<title>"));
}

#[tokio::test]
async fn should_serve_nothing_at_the_root_without_a_site() {
    let service = service(Options::default());
    let reply = get("/").send(&service.app).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert!(reply.body.is_empty());
}
