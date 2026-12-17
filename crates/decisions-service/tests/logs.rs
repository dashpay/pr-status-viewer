//! What the log holds. A test binary of its own, with one test: the log is
//! captured by the process-wide subscriber, which any other test in the
//! process would write into or race with.

mod common;

use std::sync::{Arc, Mutex};

use axum::http::{StatusCode, header};
use common::*;
use decisions_core::api::AddCommentRequest;
use decisions_service::app::Options;
use decisions_service::auth::SESSION_COOKIE;
use decisions_service::github::GithubError;

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A device token, a session id, a sign-in code, GitHub's token, the
/// client secret, the pre-login id, the state and the verifier: none of
/// them is ever written to the log, on any path, at any level. Nor is an
/// `Authorization` or `Cookie` header.
#[tokio::test]
async fn should_never_log_a_token_a_cookie_a_code_or_a_secret() {
    let log = Captured::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let github = FakeGithub::signing_in("sam");
    let service = service_with_signin(&github, Options::default());
    let app = &service.app;
    let mut secrets = vec![
        CODE.to_owned(),
        GITHUB_TOKEN.to_owned(),
        CLIENT_SECRET.to_owned(),
    ];

    // A sign-in that works, and calls with its session.
    let started = start(app).await;
    secrets.extend([started.prelogin.clone(), started.state.clone()]);
    let reply = callback(
        app,
        Some(&started.prelogin),
        &format!("code={CODE}&state={}", started.state),
    )
    .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    let session = cookie_value(&reply.set_cookie(SESSION_COOKIE).unwrap());
    get("/api/v1/me").session(&session).send(app).await;

    // Sign-ins that fail: a wrong state, GitHub refusing, the user not
    // read and the revocation failing, and someone not on the list.
    let started = start(app).await;
    secrets.extend([started.prelogin.clone(), started.state.clone()]);
    callback(
        app,
        Some(&started.prelogin),
        &format!("code={CODE}&state=wrong"),
    )
    .await;

    *github.revoke.lock().unwrap() = Err(GithubError::Status(500));
    *github.user.lock().unwrap() = Err(GithubError::Status(502));
    let started = start(app).await;
    secrets.extend([started.prelogin.clone(), started.state.clone()]);
    callback(
        app,
        Some(&started.prelogin),
        &format!("code={CODE}&state={}", started.state),
    )
    .await;

    *github.user.lock().unwrap() = Ok(decisions_service::github::GithubUser {
        id: 7,
        login: "stranger".to_owned(),
    });
    let started = start(app).await;
    secrets.extend([started.prelogin.clone(), started.state.clone()]);
    let refused = callback(
        app,
        Some(&started.prelogin),
        &format!("code={CODE}&state={}", started.state),
    )
    .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    // Calls with a device token: one that works, one that is refused by
    // the engine, one with a token nobody has, and a body that cannot be
    // read.
    let token = service.token("ana", "Mac");
    secrets.push(token.clone());
    let made_up = "dcs_BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB".to_owned();
    secrets.push(made_up.clone());
    let filed = post("/api/v1/decisions")
        .bearer(&token)
        .json(&file_request("host", filing()))
        .send(app)
        .await;
    assert_eq!(filed.status, StatusCode::OK);
    get("/api/v1/decisions/D-99").bearer(&token).send(app).await;
    get("/api/v1/decisions").bearer(&made_up).send(app).await;
    post("/api/v1/decisions")
        .bearer(&token)
        .raw(token.as_bytes())
        .send(app)
        .await;
    post("/api/v1/decisions/D-1/comments")
        .session(&session)
        .origin("https://evil.example.org")
        .json(&AddCommentRequest {
            kind: Default::default(),
            text: "From elsewhere.".to_owned(),
        })
        .send(app)
        .await;
    post("/auth/logout")
        .session(&session)
        .origin(ORIGIN)
        .send(app)
        .await;

    for asked in github.asked() {
        if let Asked::Exchange { verifier, .. } = asked {
            secrets.push(verifier);
        }
    }
    secrets.push(session);

    let text = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    // The log was captured, and says what happened.
    for expected in [
        "request",
        "signed in",
        "sign-in failed",
        "sign-in refused: the login is not on the list",
        "revoking the sign-in token failed",
        "/api/v1/decisions/D-99",
        "/auth/callback",
    ] {
        assert!(
            text.contains(expected),
            "missing \"{expected}\" in:\n{text}"
        );
    }
    for secret in &secrets {
        assert!(
            !text.contains(secret.as_str()),
            "a secret was logged:\n{text}"
        );
    }
    let lower = text.to_lowercase();
    for name in [
        header::AUTHORIZATION.as_str(),
        "bearer",
        "cookie",
        "code=",
        "state=",
        "dcs_",
    ] {
        assert!(!lower.contains(name), "\"{name}\" was logged:\n{text}");
    }
}
