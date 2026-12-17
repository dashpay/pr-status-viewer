//! "Sign in with GitHub", against a stand-in for GitHub: the happy path,
//! its failures, the list, and what a browser session may do.

mod common;

use axum::http::{Method, StatusCode, header};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::Utc;
use common::*;
use decisions_core::api::{AddCommentRequest, CreateDeviceResponse, ErrorCode, MeResponse};
use decisions_service::app::Options;
use decisions_service::auth::{PRELOGIN_COOKIE, SESSION_COOKIE};
use decisions_service::github::GithubError;
use decisions_service::limit::{Rate, Rates};
use pretty_assertions::assert_eq;
use sha2::{Digest, Sha256};

#[tokio::test]
async fn should_sign_a_listed_person_in_and_revoke_the_token_at_once() {
    let github = FakeGithub::signing_in("Sam");
    let service = service_with_signin(&github, Options::default());
    let app = &service.app;

    let started = start(app).await;
    // The browser is sent to GitHub with the App's id, the one callback,
    // a state and a PKCE challenge, and no scope.
    assert!(
        started
            .location
            .starts_with("https://github.com/login/oauth/authorize?")
    );
    assert_eq!(
        query_value(&started.location, "client_id").unwrap(),
        CLIENT_ID
    );
    assert_eq!(
        query_value(&started.location, "redirect_uri").unwrap(),
        format!("{ORIGIN}/auth/callback")
    );
    assert_eq!(
        query_value(&started.location, "code_challenge_method").unwrap(),
        "S256"
    );
    assert_eq!(query_value(&started.location, "scope"), None);
    assert!(!started.location.contains(CLIENT_SECRET));
    assert_eq!(
        started.set_cookie,
        format!(
            "{PRELOGIN_COOKIE}={}; Path=/; Max-Age=600; Secure; HttpOnly; SameSite=Lax",
            started.prelogin
        )
    );
    assert!(github.asked().is_empty());

    let reply = callback(
        app,
        Some(&started.prelogin),
        &format!("code={CODE}&state={}", started.state),
    )
    .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(reply.header(header::LOCATION), Some("/"));
    assert_eq!(reply.header(header::CACHE_CONTROL), Some("no-store"));
    assert_eq!(reply.header(header::REFERRER_POLICY), Some("no-referrer"));
    let session = reply.set_cookie(SESSION_COOKIE).unwrap();
    assert!(session.ends_with("; Path=/; Max-Age=2592000; Secure; HttpOnly; SameSite=Lax"));
    assert!(
        reply
            .set_cookie(PRELOGIN_COOKIE)
            .unwrap()
            .starts_with(&format!("{PRELOGIN_COOKIE}=; Path=/; Max-Age=0"))
    );

    // GitHub was asked three things, in order, and the token is revoked.
    let asked = github.asked();
    assert_eq!(asked.len(), 3);
    let Asked::Exchange { code, verifier } = &asked[0] else {
        panic!("{asked:?}");
    };
    assert_eq!(code, CODE);
    assert_eq!(
        URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())),
        started.challenge
    );
    assert_eq!(
        asked[1..],
        [
            Asked::User {
                token: GITHUB_TOKEN.to_owned()
            },
            Asked::Revoke {
                token: GITHUB_TOKEN.to_owned()
            },
        ]
    );

    // The session is the person, as the list spells them, with no device.
    let session = cookie_value(&session);
    let me: MeResponse = get("/api/v1/me").session(&session).send(app).await.json();
    assert_eq!(me.login.as_str(), "sam");
    assert!(me.admin);
    assert_eq!(me.device, None);

    // Only the hash of the session's id is in the database.
    let export = serde_json::to_string(
        &service
            .state
            .register()
            .operator_export(Utc::now())
            .unwrap(),
    )
    .unwrap();
    assert!(!export.contains(&session));
}

#[tokio::test]
async fn should_give_someone_who_is_not_on_the_list_a_plain_page_and_nothing_else() {
    let github = FakeGithub::signing_in("stranger");
    let service = service_with_signin(&github, Options::default());
    let app = &service.app;
    let started = start(app).await;
    let reply = callback(
        app,
        Some(&started.prelogin),
        &format!("code={CODE}&state={}", started.state),
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert!(reply.set_cookie(SESSION_COOKIE).is_none());
    assert!(reply.set_cookie(PRELOGIN_COOKIE).is_some());
    let page = reply.text();
    assert!(page.contains("Not on the list"));
    // The page names nobody and counts nothing.
    for hint in ["sam", "ana", "bob", "stranger", "decision", "D-"] {
        assert!(!page.contains(hint), "{hint}: {page}");
    }
    assert_eq!(
        reply.header(header::CONTENT_SECURITY_POLICY),
        Some("default-src 'none'; frame-ancestors 'none'")
    );
    // The token GitHub gave was still revoked.
    assert!(github.asked().contains(&Asked::Revoke {
        token: GITHUB_TOKEN.to_owned()
    }));
}

#[tokio::test]
async fn should_end_a_sign_in_that_goes_wrong_without_a_session() {
    let github = FakeGithub::signing_in("sam");
    let service = service_with_signin(&github, Options::default());
    let app = &service.app;
    let failed = |reply: &Reply| {
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.text());
        assert!(reply.set_cookie(SESSION_COOKIE).is_none());
        assert!(reply.text().contains("Sign-in did not work"));
    };

    // No pre-login cookie, or one nobody handed out.
    let good = start(app).await;
    failed(&callback(app, None, &format!("code={CODE}&state={}", good.state)).await);
    failed(
        &callback(
            app,
            Some("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
            &format!("code={CODE}&state={}", good.state),
        )
        .await,
    );
    assert!(github.asked().is_empty());

    // The wrong state: GitHub is never asked, and the pre-login is used
    // up, so the right state does not work afterwards either.
    let started = start(app).await;
    failed(
        &callback(
            app,
            Some(&started.prelogin),
            &format!("code={CODE}&state=wrong"),
        )
        .await,
    );
    failed(
        &callback(
            app,
            Some(&started.prelogin),
            &format!("code={CODE}&state={}", started.state),
        )
        .await,
    );
    // No code, or one GitHub would not send.
    let started = start(app).await;
    failed(
        &callback(
            app,
            Some(&started.prelogin),
            &format!("state={}", started.state),
        )
        .await,
    );
    let started = start(app).await;
    failed(
        &callback(
            app,
            Some(&started.prelogin),
            &format!("code=a%20b&state={}", started.state),
        )
        .await,
    );
    // GitHub's own error is not echoed.
    let started = start(app).await;
    let reply = callback(
        app,
        Some(&started.prelogin),
        "error=access_denied&error_description=%3Cscript%3E",
    )
    .await;
    failed(&reply);
    assert!(!reply.text().contains("script"));
    assert!(github.asked().is_empty());

    // GitHub refuses the code.
    *github.exchange.lock().unwrap() = Err(GithubError::Refused("bad_verification_code".into()));
    let started = start(app).await;
    failed(
        &callback(
            app,
            Some(&started.prelogin),
            &format!("code={CODE}&state={}", started.state),
        )
        .await,
    );
    assert_eq!(github.asked().len(), 1);

    // The user cannot be read: the token is revoked all the same.
    github.forget();
    *github.exchange.lock().unwrap() = Ok(GITHUB_TOKEN.to_owned());
    *github.user.lock().unwrap() = Err(GithubError::Status(502));
    let started = start(app).await;
    failed(
        &callback(
            app,
            Some(&started.prelogin),
            &format!("code={CODE}&state={}", started.state),
        )
        .await,
    );
    assert!(matches!(github.asked().last(), Some(Asked::Revoke { .. })));

    // A finished sign-in cannot be played again.
    *github.user.lock().unwrap() = Ok(decisions_service::github::GithubUser {
        id: 42,
        login: "sam".to_owned(),
    });
    let started = start(app).await;
    let query = format!("code={CODE}&state={}", started.state);
    let first = callback(app, Some(&started.prelogin), &query).await;
    assert_eq!(first.status, StatusCode::SEE_OTHER);
    failed(&callback(app, Some(&started.prelogin), &query).await);
}

#[tokio::test]
async fn should_take_changes_from_a_browser_only_from_its_own_page() {
    let github = FakeGithub::signing_in("sam");
    let service = service_with_signin(&github, Options::default());
    let app = &service.app;
    let session = sign_in(app).await;
    let token = service.token("ana", "Mac");
    let filed = post("/api/v1/decisions")
        .bearer(&token)
        .json(&file_request("host", filing()))
        .send(app)
        .await;
    // A device token needs no Origin.
    assert_eq!(filed.status, StatusCode::OK);

    let comment = || {
        post("/api/v1/decisions/D-1/comments").json(&AddCommentRequest {
            kind: Default::default(),
            text: "From the page.".to_owned(),
        })
    };
    // With the session: no Origin, another site's, or two of them are
    // all refused.
    for call in [
        comment().session(&session),
        comment()
            .session(&session)
            .origin("https://evil.example.org"),
        comment().session(&session).origin(&format!("{ORIGIN}/")),
        comment().session(&session).origin("null"),
        comment().session(&session).origin(ORIGIN).origin(ORIGIN),
    ] {
        let reply = call.send(app).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.text());
        assert_eq!(reply.error().code, ErrorCode::NotAllowed);
    }
    let from_the_page = comment().session(&session).origin(ORIGIN).send(app).await;
    assert_eq!(
        from_the_page.status,
        StatusCode::OK,
        "{}",
        from_the_page.text()
    );
    // Reading needs no Origin.
    let read = get("/api/v1/decisions/D-1")
        .session(&session)
        .send(app)
        .await;
    assert_eq!(read.status, StatusCode::OK);
    // The Origin alone is not a sign-in.
    let nobody = comment().origin(ORIGIN).send(app).await;
    assert_eq!(nobody.status, StatusCode::UNAUTHORIZED);

    // A browser session is where a device's token is made.
    let made: CreateDeviceResponse = post("/api/v1/devices")
        .session(&session)
        .origin(ORIGIN)
        .raw(b"{\"name\": \"Sam's phone\"}")
        .send(app)
        .await
        .json();
    let me: MeResponse = get("/api/v1/me")
        .bearer(made.token.expose())
        .send(app)
        .await
        .json();
    assert_eq!(me.device.unwrap().name, "Sam's phone");
}

#[tokio::test]
async fn should_end_a_session_on_sign_out_and_when_its_person_leaves_the_list() {
    let github = FakeGithub::signing_in("ana");
    let service = service_with_signin(&github, Options::default());
    let app = &service.app;
    let session = sign_in(app).await;
    let me = || get("/api/v1/me").session(&session);
    assert_eq!(me().send(app).await.status, StatusCode::OK);

    // Signing out is a change: it needs the page's Origin.
    let cross_site = post("/auth/logout").session(&session).send(app).await;
    assert_eq!(cross_site.status, StatusCode::FORBIDDEN);
    assert_eq!(me().send(app).await.status, StatusCode::OK);
    let out = post("/auth/logout")
        .session(&session)
        .origin(ORIGIN)
        .send(app)
        .await;
    assert_eq!(out.status, StatusCode::NO_CONTENT);
    assert!(
        out.set_cookie(SESSION_COOKIE)
            .unwrap()
            .contains("Max-Age=0")
    );
    assert_eq!(me().send(app).await.status, StatusCode::UNAUTHORIZED);
    // Signed out already is fine.
    let again = post("/auth/logout").origin(ORIGIN).send(app).await;
    assert_eq!(again.status, StatusCode::NO_CONTENT);

    // A person taken off the list is out at once, session and all.
    let session = sign_in(app).await;
    assert_eq!(
        get("/api/v1/me").session(&session).send(app).await.status,
        StatusCode::OK
    );
    service
        .state
        .register()
        .operator_remove_person(&login("ana"), Utc::now())
        .unwrap();
    assert_eq!(
        get("/api/v1/me").session(&session).send(app).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn should_offer_no_sign_in_until_it_is_configured() {
    let service = service(Options::default());
    for (verb, path) in [
        (Method::GET, "/auth/login"),
        (Method::GET, "/auth/callback?code=x&state=y"),
        (Method::POST, "/auth/logout"),
    ] {
        let reply = call(verb, path).origin(ORIGIN).send(&service.app).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
        assert!(reply.set_cookie(PRELOGIN_COOKIE).is_none());
    }
}

#[tokio::test]
async fn should_limit_sign_in_attempts() {
    let github = FakeGithub::signing_in("sam");
    let service = service_with_signin(
        &github,
        Options {
            rates: Rates {
                sign_in: Rate {
                    max: 3,
                    per: std::time::Duration::from_secs(600),
                },
                ..Rates::default()
            },
            ..Options::default()
        },
    );
    let app = &service.app;
    // One whole sign-in is two attempts: leaving and coming back.
    sign_in(app).await;
    start(app).await;
    let fourth = get("/auth/login").send(app).await;
    assert_eq!(fourth.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(fourth.error().code, ErrorCode::RateLimited);
    assert!(fourth.set_cookie(PRELOGIN_COOKIE).is_none());
    let back = callback(app, None, "code=x&state=y").await;
    assert_eq!(back.status, StatusCode::TOO_MANY_REQUESTS);
}
