//! The feed over HTTP: its entity tag, its addresses on the web page, and
//! the token that reads it and nothing else.

mod common;

use axum::http::{StatusCode, header};
use chrono::Utc;
use common::*;
use decisions_core::api::{DeviceKind, ErrorCode};
use decisions_core::feed::FeedPage;
use decisions_service::app::Options;
use pretty_assertions::assert_eq;

/// A feed token of sam's, the admin.
fn feed_token(service: &Fixture) -> String {
    service
        .state
        .register()
        .operator_create_device(&login("sam"), "Roadmap tool", DeviceKind::Feed, Utc::now())
        .unwrap()
        .token
        .expose()
        .to_owned()
}

#[tokio::test]
async fn should_answer_with_an_entity_tag_and_nothing_new_when_nothing_changed() {
    let github = FakeGithub::signing_in("sam");
    let service = service_with_signin(&github, Options::default());
    let app = &service.app;
    let person = service.token("ana", "Mac");
    let tool = feed_token(&service);
    let filed = post("/api/v1/decisions")
        .bearer(&person)
        .json(&file_request("host", filing()))
        .send(app)
        .await;
    assert_eq!(filed.status, StatusCode::OK, "{}", filed.text());

    let first = get("/api/v1/feed").bearer(&tool).send(app).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.text());
    let tag = first.header(header::ETAG).unwrap().to_owned();
    assert!(tag.starts_with("W/\""), "{tag}");
    assert_eq!(first.header(header::CACHE_CONTROL), Some("no-store"));
    let page: FeedPage = first.json();
    assert_eq!(page.version, 1);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].id.as_str(), "D-1");
    // With sign-in on, the service knows where its page is.
    assert_eq!(
        page.items[0].url.as_deref(),
        Some("https://decisions.example.org/#/d/D-1")
    );

    // Read again with the tag: nothing changed, so nothing is sent.
    let again = get("/api/v1/feed")
        .bearer(&tool)
        .header(header::IF_NONE_MATCH, &tag)
        .send(app)
        .await;
    assert_eq!(again.status, StatusCode::NOT_MODIFIED);
    assert!(again.body.is_empty());
    assert_eq!(again.header(header::ETAG), Some(tag.as_str()));
    // A list of tags that holds it, or the tag without `W/`, matches too.
    let listed = get("/api/v1/feed")
        .bearer(&tool)
        .header(header::IF_NONE_MATCH, &format!("\"other\", {}", &tag[2..]))
        .send(app)
        .await;
    assert_eq!(listed.status, StatusCode::NOT_MODIFIED);

    // Something changed: the whole page comes, with a new tag.
    post("/api/v1/decisions")
        .bearer(&person)
        .json(&file_request("second", filing()))
        .send(app)
        .await;
    let changed = get("/api/v1/feed")
        .bearer(&tool)
        .header(header::IF_NONE_MATCH, &tag)
        .send(app)
        .await;
    assert_eq!(changed.status, StatusCode::OK);
    assert_ne!(changed.header(header::ETAG), Some(tag.as_str()));
    assert_eq!(changed.json::<FeedPage>().items.len(), 2);

    // A query asks for another page, with a tag of its own.
    let open_only = get("/api/v1/feed?closedWithinDays=0&kind=decision&limit=1")
        .bearer(&tool)
        .send(app)
        .await;
    assert_eq!(open_only.status, StatusCode::OK, "{}", open_only.text());
    let page: FeedPage = open_only.json();
    assert_eq!(page.items.len(), 1);
    let next = page.next_cursor.unwrap();
    let rest = get(&format!("/api/v1/feed?limit=1&cursor={next}"))
        .bearer(&tool)
        .send(app)
        .await;
    assert_eq!(rest.json::<FeedPage>().items[0].id.as_str(), "D-2");
    let wrong = get("/api/v1/feed?blocks=nothing")
        .bearer(&tool)
        .send(app)
        .await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(wrong.error().code, ErrorCode::InvalidInput);
    assert_eq!(wrong.header(header::ETAG), None);
}

#[tokio::test]
async fn should_give_no_addresses_without_a_page_and_let_anyone_signed_in_read() {
    let service = service(Options::default());
    let app = &service.app;
    let person = service.token("ana", "Mac");
    let agent = service.agent_token("ana", "decide on Ana's Mac");
    post("/api/v1/decisions")
        .bearer(&person)
        .json(&file_request("host", filing()))
        .send(app)
        .await;
    for token in [&person, &agent] {
        let reply = get("/api/v1/feed").bearer(token).send(app).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
        let page: FeedPage = reply.json();
        assert_eq!(page.items[0].url, None);
    }
    // Nobody signed in learns nothing, as for every call.
    let reply = get("/api/v1/feed").send(app).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(reply.header(header::ETAG), None);
}

#[tokio::test]
async fn should_refuse_a_feed_token_everything_but_the_feed() {
    let service = service(Options::default());
    let app = &service.app;
    let tool = feed_token(&service);
    assert_eq!(
        get("/api/v1/feed").bearer(&tool).send(app).await.status,
        StatusCode::OK
    );
    for path in [
        "/api/v1/me",
        "/api/v1/decisions",
        "/api/v1/decisions/D-1",
        "/api/v1/expectations",
        "/api/v1/questions",
        "/api/v1/roadmap",
        "/api/v1/events",
        "/api/v1/people",
        "/api/v1/devices",
        "/api/v1/export",
        // The stream too, which no engine call answers.
        "/api/v1/stream",
    ] {
        let reply = get(path).bearer(&tool).send(app).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{path}");
        let error = reply.error();
        assert_eq!(error.code, ErrorCode::NotAllowed, "{path}");
        assert!(
            error
                .message
                .starts_with("A feed token can only read the feed"),
            "{path}: {}",
            error.message
        );
    }
    // Making a token, the least of all.
    let reply = post("/api/v1/devices")
        .bearer(&tool)
        .json(&serde_json::json!({"name": "Another", "kind": "feed"}))
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    // The health call needs no token at all.
    assert_eq!(get("/api/v1/health").send(app).await.status, StatusCode::OK);
}
