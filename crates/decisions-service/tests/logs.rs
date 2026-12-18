//! What the log holds. A test binary of its own, with one test: the log is
//! captured by the process-wide subscriber, which any other test in the
//! process would write into or race with.

mod common;

use std::sync::{Arc, Mutex};

use axum::http::{StatusCode, header};
use common::*;
use decisions_core::api::AddCommentRequest;
use decisions_core::nudge::Detail;
use decisions_service::app::Options;
use decisions_service::auth::SESSION_COOKIE;
use decisions_service::github::GithubError;
use decisions_service::nudge::Nudger;
use decisions_service::slack::SlackError;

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
    // Expectations, questions and the roadmap, each with a token: calls
    // that work, calls the engine refuses, and a call an agent's token is
    // refused. Their bodies hold titles and people's words, which are not
    // secrets, but none of them may bring a token into the log.
    let agent = service.agent_token("ana", "decide on Ana's Mac");
    secrets.push(agent.clone());
    let due = (chrono::Utc::now().date_naive() + chrono::TimeDelta::days(30)).to_string();
    let expecting = post("/api/v1/expectations")
        .bearer(&token)
        .json(&serde_json::json!({
            "key": "expect-logs-0001",
            "expectation": {
                "what": "The register runs on the new host.",
                "expectedOf": {"kind": "person", "login": "sam"},
                "due": due
            }
        }))
        .send(app)
        .await;
    assert_eq!(expecting.status, StatusCode::OK, "{}", expecting.text());
    get("/api/v1/expectations").bearer(&token).send(app).await;
    get("/api/v1/expectations/E-1")
        .bearer(&agent)
        .send(app)
        .await;
    get("/api/v1/expectations/E-1/trace")
        .bearer(&token)
        .send(app)
        .await;
    post("/api/v1/expectations/E-1/moves")
        .bearer(&token)
        .json(&serde_json::json!({"version": 1, "move": "agree"}))
        .send(app)
        .await;
    post("/api/v1/expectations/E-99/moves")
        .bearer(&agent)
        .json(&serde_json::json!({"version": 1, "move": "agree"}))
        .send(app)
        .await;
    get("/api/v1/teams").bearer(&token).send(app).await;
    call(axum::http::Method::PUT, "/api/v1/teams/mobile")
        .bearer(&token)
        .json(&serde_json::json!({"title": "Mobile", "lead": "ana", "members": ["ana"]}))
        .send(app)
        .await;
    call(axum::http::Method::DELETE, "/api/v1/teams/mobile")
        .bearer(&made_up)
        .send(app)
        .await;

    let asking = post("/api/v1/questions")
        .bearer(&token)
        .json(&serde_json::json!({
            "key": "ask-logs-0001",
            "question": {
                "question": "Is the new host ready?",
                "askedOf": {"kind": "person", "login": "sam"},
                "threads": ["thr_logs"]
            }
        }))
        .send(app)
        .await;
    assert_eq!(asking.status, StatusCode::OK, "{}", asking.text());
    get("/api/v1/questions?needsTelling=true")
        .bearer(&token)
        .send(app)
        .await;
    get("/api/v1/questions/Q-1").bearer(&agent).send(app).await;
    post("/api/v1/questions/Q-1/moves")
        .bearer(&token)
        .json(&serde_json::json!({"version": 1, "move": "withdraw", "reason": null}))
        .send(app)
        .await;
    post("/api/v1/questions/Q-1/notice/claim")
        .bearer(&token)
        .send(app)
        .await;
    post("/api/v1/questions/Q-1/notice/release")
        .bearer(&agent)
        .send(app)
        .await;

    let made = post("/api/v1/epics")
        .bearer(&token)
        .json(&serde_json::json!({"key": "epic-logs-0001", "epic": {"title": "Hosting"}}))
        .send(app)
        .await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.text());
    get("/api/v1/roadmap").bearer(&token).send(app).await;
    get("/api/v1/epics/R-1").bearer(&agent).send(app).await;
    call(axum::http::Method::PATCH, "/api/v1/epics/R-1")
        .bearer(&token)
        .json(&serde_json::json!({
            "version": 1,
            "changes": [{"field": "summary", "value": "Where the register runs."}]
        }))
        .send(app)
        .await;
    post("/api/v1/epics/R-1/items")
        .bearer(&token)
        .json(&serde_json::json!({
            "version": 2,
            "item": {"kind": "issue", "repo": "dashpay/platform", "number": 7100}
        }))
        .send(app)
        .await;
    post("/api/v1/epics/R-1/items/remove")
        .bearer(&token)
        .json(&serde_json::json!({
            "version": 3,
            "item": {"kind": "issue", "repo": "dashpay/platform", "number": 7100}
        }))
        .send(app)
        .await;
    call(axum::http::Method::PUT, "/api/v1/categories/infra")
        .bearer(&token)
        .json(&serde_json::json!({"title": "Infrastructure"}))
        .send(app)
        .await;
    call(axum::http::Method::DELETE, "/api/v1/categories/infra")
        .bearer(&agent)
        .send(app)
        .await;
    post("/api/v1/epics/observed")
        .bearer(&token)
        .json(&serde_json::json!({"issues": []}))
        .send(app)
        .await;
    // The grouping: a claim an agent's token is refused, one that works,
    // a report that is refused, the report handed in, and a late failure.
    let claim = serde_json::json!({
        "key": "grouping-claim-0001",
        "candidates": [{
            "repo": "dashpay/platform", "number": 7101, "kind": "issue",
            "title": "Move the register to the new host",
            "updatedAt": "2026-12-19T12:00:00Z"
        }],
        "untrustedCount": 0,
        "requestedByPerson": true
    });
    post("/api/v1/roadmap/grouping/claim")
        .bearer(&agent)
        .json(&claim)
        .send(app)
        .await;
    let claimed = post("/api/v1/roadmap/grouping/claim")
        .bearer(&token)
        .json(&claim)
        .send(app)
        .await;
    assert_eq!(claimed.status, StatusCode::OK, "{}", claimed.text());
    let report = |item: &str| {
        serde_json::json!({
            "report": {
                "newCategories": [], "newEpics": [],
                "joins": [{"epic": "R-1", "item": item}],
                "categoriesSet": [], "leftAlone": 0, "notes": ""
            },
            "thread": "thr_grouping",
            "model": "claude-fable-5-2"
        })
    };
    post("/api/v1/roadmap/grouping/g_1/complete")
        .bearer(&token)
        .json(&report("dashpay/platform#9999"))
        .send(app)
        .await;
    let grouped = post("/api/v1/roadmap/grouping/g_1/complete")
        .bearer(&token)
        .json(&report("dashpay/platform#7101"))
        .send(app)
        .await;
    assert_eq!(grouped.status, StatusCode::OK, "{}", grouped.text());
    post("/api/v1/roadmap/grouping/g_1/fail")
        .bearer(&token)
        .json(&serde_json::json!({"error": "Too late."}))
        .send(app)
        .await;
    post("/api/v1/roadmap/grouping/g_2/fail")
        .bearer(&made_up)
        .json(&serde_json::json!({"error": "Nobody's."}))
        .send(app)
        .await;

    // The feed, with a feed token: a read, a read that matched its tag,
    // a query the engine refuses, and a call the token is refused. Its
    // query string, which a reader fills in, is never logged either.
    let feed = service
        .state
        .register()
        .operator_create_device(
            &login("sam"),
            "Roadmap tool",
            decisions_core::api::DeviceKind::Feed,
            chrono::Utc::now(),
        )
        .unwrap()
        .token
        .expose()
        .to_owned();
    secrets.push(feed.clone());
    let read = get("/api/v1/feed").bearer(&feed).send(app).await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.text());
    let tag = read.header(header::ETAG).unwrap().to_owned();
    get("/api/v1/feed")
        .bearer(&feed)
        .header(header::IF_NONE_MATCH, &tag)
        .send(app)
        .await;
    get("/api/v1/feed?blocks=feed-query-secret")
        .bearer(&feed)
        .send(app)
        .await;
    secrets.push("feed-query-secret".to_owned());
    get("/api/v1/stream").bearer(&feed).send(app).await;

    // Slack nudges: a person's own settings, refused to an agent's token,
    // and the sender's passes against a fake Slack, one that sends and
    // one Slack refuses the service's token for. A message is never
    // logged.
    get("/api/v1/me/nudges").bearer(&token).send(app).await;
    get("/api/v1/me/nudges").bearer(&agent).send(app).await;
    let nudges_on = call(axum::http::Method::PUT, "/api/v1/me/nudges")
        .bearer(&token)
        .json(&serde_json::json!({
            "expectedVersion": 0,
            "slackUser": "U0ANA",
            "on": true,
            "timeZone": "UTC",
            "quiet": {"from": 0, "to": 0, "weekends": false}
        }))
        .send(app)
        .await;
    assert_eq!(nudges_on.status, StatusCode::OK, "{}", nudges_on.text());
    let slack = FakeSlack::default();
    let nudger = Nudger::new(
        Arc::new(slack.clone()),
        Detail::Full,
        Some(ORIGIN.to_owned()),
    )
    .with_gap(std::time::Duration::ZERO);
    slack.answer(Err(SlackError::Token("invalid_auth".into())));
    nudger
        .pass(&service.state, chrono::Utc::now())
        .await
        .unwrap();
    nudger
        .pass(&service.state, chrono::Utc::now())
        .await
        .unwrap();
    let messages = slack.sent();
    assert!(!messages.is_empty(), "no nudge was sent");

    // The team's Google client: handed to a person's own device, refused
    // to an agent's token and to a browser session. Its secret is never
    // logged, whoever asks.
    let google_secret = "GOCSPX-the-google-client-secret";
    secrets.push(google_secret.to_owned());
    service
        .state
        .register()
        .set_google_client(decisions_core::api::GoogleClient::from_setting(
            "123-abc.apps.googleusercontent.com",
            Some(google_secret),
        ));
    let handed = get("/api/v1/google-client").bearer(&token).send(app).await;
    assert_eq!(handed.status, StatusCode::OK, "{}", handed.text());
    assert!(handed.text().contains(google_secret));
    get("/api/v1/google-client").bearer(&agent).send(app).await;
    get("/api/v1/google-client")
        .session(&session)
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
        "/api/v1/expectations/E-1/moves",
        "/api/v1/questions/Q-1/notice/claim",
        "/api/v1/epics/R-1/items",
        "/api/v1/roadmap/grouping/claim",
        "/api/v1/roadmap/grouping/g_1/complete",
        "/api/v1/feed",
        "/api/v1/me/nudges",
        "/api/v1/google-client",
        "Slack refused the service's token",
        "result=\"sent\"",
    ] {
        assert!(
            text.contains(expected),
            "missing \"{expected}\" in:\n{text}"
        );
    }
    // What a nudge says stays between the service and Slack.
    for (_, message) in &messages {
        for line in message.lines().filter(|line| line.len() > 12) {
            assert!(!text.contains(line), "a nudge was logged:\n{text}");
        }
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
