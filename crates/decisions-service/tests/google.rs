//! The team's Google OAuth client over HTTP: handed to a person's own
//! device, and to nobody else.

mod common;

use axum::http::StatusCode;
use common::*;
use decisions_core::api::{ErrorCode, GoogleClient, GoogleClientView};
use decisions_service::app::Options;
use pretty_assertions::assert_eq;

const PATH: &str = "/api/v1/google-client";

fn client() -> GoogleClient {
    GoogleClient::from_setting(
        "123-abc.apps.googleusercontent.com",
        Some("GOCSPX-not-a-real-secret"),
    )
    .unwrap()
}

#[tokio::test]
async fn should_hand_the_google_client_to_a_persons_own_device_only() {
    let github = FakeGithub::signing_in("sam");
    let service = service_with_signin(&github, Options::default());
    let app = &service.app;
    service.state.register().set_google_client(Some(client()));

    // A person's own device is given it, as the contract writes it.
    let token = service.token("ana", "Mac");
    let reply = get(PATH).bearer(&token).send(app).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(
        reply.json::<GoogleClientView>(),
        GoogleClientView {
            client: Some(client())
        }
    );
    assert_eq!(
        reply.json::<serde_json::Value>(),
        serde_json::json!({"client": {
            "clientId": "123-abc.apps.googleusercontent.com",
            "clientSecret": "GOCSPX-not-a-real-secret"
        }})
    );

    // Nobody signed in: the same 401 as everything else, and nothing of it.
    let reply = get(PATH).send(app).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert!(!reply.text().contains("GOCSPX"));

    // An agent's token is refused by core's table.
    let agent = service.agent_token("ana", "decide on Ana's Mac");
    let reply = get(PATH).bearer(&agent).send(app).await;
    assert_eq!(
        reply.error().code,
        ErrorCode::NotAllowed,
        "{}",
        reply.text()
    );
    assert!(!reply.text().contains("GOCSPX"));

    // A browser session has no use for it, and is not given it.
    let session = sign_in(app).await;
    let reply = get(PATH).session(&session).send(app).await;
    assert_eq!(
        reply.error().code,
        ErrorCode::NotAllowed,
        "{}",
        reply.text()
    );
    assert!(!reply.text().contains("GOCSPX"));
}

#[tokio::test]
async fn should_answer_with_no_client_when_the_service_was_given_none() {
    let service = service(Options::default());
    let token = service.token("bob", "Mac");
    let reply = get(PATH).bearer(&token).send(&service.app).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(
        reply.json::<serde_json::Value>(),
        serde_json::json!({"client": null})
    );
}
