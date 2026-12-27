//! The change stream over HTTP: replay, live changes, and who hears what.

mod common;

use std::time::Duration;

use axum::body::Body;
use axum::http::{StatusCode, header};
use common::*;
use decisions_core::Visibility;
use decisions_core::api::{ChangeEvent, ChangeKind};
use decisions_service::app::Options;
use http_body_util::BodyExt;
use pretty_assertions::assert_eq;

/// A stream being read: the body, and what has arrived but is not yet a
/// whole message.
struct Reader {
    body: Body,
    buffered: String,
}

/// One message of the stream.
#[derive(Debug, PartialEq)]
struct Message {
    name: String,
    id: u64,
    change: ChangeEvent,
}

impl Reader {
    async fn open(call: Call, app: &axum::Router) -> Self {
        let response = call.open(app).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/event-stream"
        );
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        Self {
            body: response.into_body(),
            buffered: String::new(),
        }
    }

    /// The next message. `None` when the stream ends, or when nothing
    /// comes for so long that something is wrong.
    async fn next(&mut self) -> Option<Message> {
        self.next_within(Duration::from_secs(10)).await
    }

    /// True when nothing arrives for a moment: the reader has caught up.
    async fn idle(&mut self) -> bool {
        self.next_within(Duration::from_millis(300)).await.is_none()
    }

    async fn next_within(&mut self, wait: Duration) -> Option<Message> {
        loop {
            if let Some((block, rest)) = self.buffered.split_once("\n\n") {
                let block = block.to_owned();
                self.buffered = rest.to_owned();
                let field = |name: &str| {
                    block
                        .lines()
                        .find_map(|line| line.strip_prefix(&format!("{name}: ")))
                        .map(str::to_owned)
                };
                // A block with no data is a keep-alive comment.
                let Some(data) = field("data") else {
                    continue;
                };
                return Some(Message {
                    name: field("event").unwrap(),
                    id: field("id").unwrap().parse().unwrap(),
                    change: serde_json::from_str(&data).unwrap(),
                });
            }
            let frame = tokio::time::timeout(wait, self.body.frame())
                .await
                .ok()??
                .unwrap();
            if let Some(data) = frame.data_ref() {
                self.buffered.push_str(&String::from_utf8_lossy(data));
            }
        }
    }
}

fn kind(change: &ChangeEvent) -> Option<ChangeKind> {
    match change {
        ChangeEvent::Decision { change, .. } => Some(*change),
        ChangeEvent::Inbox { .. }
        | ChangeEvent::Expectation { .. }
        | ChangeEvent::Question { .. }
        | ChangeEvent::Roadmap { .. }
        | ChangeEvent::RoadmapRun { .. }
        | ChangeEvent::Meeting { .. } => None,
    }
}

#[tokio::test]
async fn should_tell_of_a_restricted_decision_only_those_who_may_read_it() {
    let service = service(Options::default());
    let ana = service.token("ana", "Ana's Mac");
    let bob = service.token("bob", "Bob's Mac");
    // For sam, as every filing here: ana filed it, and bob may not read it.
    let mut filing = filing();
    filing.visibility = Visibility::Restricted;
    let reply = post("/api/v1/decisions")
        .bearer(&ana)
        .types()
        .json(&file_request("secret", filing))
        .send(&service.app)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let replay = "/api/v1/stream?after=0";

    let mut hers = Reader::open(get(replay).bearer(&ana).types(), &service.app).await;
    let told = hers.next().await.expect("she filed it");
    assert!(matches!(
        &told.change,
        ChangeEvent::Decision { decision, .. } if decision.as_str() == "S-1"
    ));
    let mut his = Reader::open(get(replay).bearer(&bob).types(), &service.app).await;
    assert!(his.idle().await);
    // Her older program could not read the id, and is not sent it.
    let mut older = Reader::open(get(replay).bearer(&ana), &service.app).await;
    assert!(older.idle().await);
}

async fn file(service: &Fixture, token: &str, name: &str) {
    let reply = post("/api/v1/decisions")
        .bearer(token)
        .json(&file_request(name, filing()))
        .send(&service.app)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
}

#[tokio::test]
async fn should_replay_what_was_missed_and_then_send_changes_as_they_happen() {
    let service = service(Options::default());
    let token = service.token("ana", "Mac");
    // Three changes happen before anyone listens: filed, a grading asked
    // for, its job queued.
    file(&service, &token, "one").await;
    let asked = post("/api/v1/decisions/D-1/regrade")
        .bearer(&token)
        .json(&serde_json::json!({}))
        .send(&service.app)
        .await;
    assert_eq!(asked.status, StatusCode::OK, "{}", asked.text());

    let mut reader = Reader::open(get("/api/v1/stream?after=1").bearer(&token), &service.app).await;
    let second = reader.next().await.unwrap();
    assert_eq!(second.name, "change");
    assert_eq!(second.id, 2);
    assert_eq!(second.change.seq(), 2);
    assert_eq!(kind(&second.change), Some(ChangeKind::JobsChanged));
    let third = reader.next().await.unwrap();
    assert_eq!(third.id, 3);
    assert_eq!(kind(&third.change), Some(ChangeKind::JobsChanged));
    // Caught up: nothing more until something happens.
    assert!(reader.idle().await);

    // A change made now arrives on the open stream.
    file(&service, &token, "two").await;
    let live = reader.next().await.unwrap();
    assert_eq!(live.id, 4);
    assert_eq!(kind(&live.change), Some(ChangeKind::Filed));
    match &live.change {
        ChangeEvent::Decision { decision, .. } => assert_eq!(decision.as_str(), "D-2"),
        other => panic!("{other:?}"),
    }
    // A filing is one change: nothing is queued to grade it.
    assert!(reader.idle().await);
}

#[tokio::test]
async fn should_start_with_what_happens_next_when_no_place_is_named() {
    let service = service(Options::default());
    let token = service.token("ana", "Mac");
    file(&service, &token, "before").await;
    let mut reader = Reader::open(get("/api/v1/stream").bearer(&token), &service.app).await;
    assert!(reader.idle().await);
    file(&service, &token, "after").await;
    assert_eq!(reader.next().await.unwrap().id, 2);

    // A browser that reconnects names its place in a header by itself.
    let mut resumed = Reader::open(
        get("/api/v1/stream")
            .bearer(&token)
            .header(header::HeaderName::from_static("last-event-id"), "1"),
        &service.app,
    )
    .await;
    assert_eq!(resumed.next().await.unwrap().id, 2);
    assert!(resumed.idle().await);
}

#[tokio::test]
async fn should_keep_another_persons_inbox_out_of_a_stream() {
    let service = service(Options::default());
    let ana = service.token("ana", "Mac");
    let bob = service.token("bob", "Laptop");
    let mut hers = Reader::open(get("/api/v1/stream").bearer(&ana), &service.app).await;
    let mut his = Reader::open(get("/api/v1/stream").bearer(&bob), &service.app).await;

    let draft = post("/api/v1/inbox")
        .bearer(&ana)
        .json(&serde_json::json!({
            "key": "sweep-0000-1",
            "filing": filing(),
            "sourceThread": "t-swept",
            "quote": "Either way works for me.",
        }))
        .send(&service.app)
        .await;
    assert_eq!(draft.status, StatusCode::OK, "{}", draft.text());
    file(&service, &ana, "one").await;

    // She hears of her draft and of the decision; he only of the decision.
    let first = hers.next().await.unwrap();
    assert_eq!(first.id, 1);
    assert!(matches!(first.change, ChangeEvent::Inbox { .. }));
    assert_eq!(hers.next().await.unwrap().id, 2);
    let first = his.next().await.unwrap();
    assert_eq!(first.id, 2);
    assert_eq!(kind(&first.change), Some(ChangeKind::Filed));

    // The same holds for what is replayed from the file.
    let mut replayed = Reader::open(get("/api/v1/stream?after=0").bearer(&bob), &service.app).await;
    assert_eq!(replayed.next().await.unwrap().id, 2);
}

#[tokio::test]
async fn should_refuse_a_place_that_is_not_a_number() {
    let service = service(Options::default());
    let token = service.token("ana", "Mac");
    let reply = get("/api/v1/stream?after=soon")
        .bearer(&token)
        .send(&service.app)
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let nobody = get("/api/v1/stream?after=0").send(&service.app).await;
    assert_eq!(nobody.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn should_end_every_stream_when_the_service_shuts_down() {
    let service = service(Options::default());
    let token = service.token("ana", "Mac");
    let mut reader = Reader::open(get("/api/v1/stream").bearer(&token), &service.app).await;
    assert!(reader.idle().await);
    service.state.end_streams();
    // The body ends: no frame comes, and not because of a wait.
    let ended = tokio::time::timeout(Duration::from_secs(5), reader.body.frame())
        .await
        .expect("the stream ends promptly");
    assert!(ended.is_none());
    // A stream opened during the shutdown ends at once as well.
    let mut late = Reader::open(get("/api/v1/stream").bearer(&token), &service.app).await;
    let ended = tokio::time::timeout(Duration::from_secs(5), late.body.frame())
        .await
        .expect("the stream ends promptly");
    assert!(ended.is_none());
}
