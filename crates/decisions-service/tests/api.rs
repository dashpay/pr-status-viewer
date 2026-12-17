//! The calls of the contract over HTTP: what is mounted, who is let in,
//! and a decision's whole life with device tokens.

mod common;

use std::time::Duration;

use axum::http::{Method, StatusCode, header};
use common::*;
use decisions_core::action::ActionResult;
use decisions_core::api::{
    ActionResponse, ActionsResponse, AddCommentRequest, ClaimJobResponse, CommentResponse,
    CompleteActionRequest, CompleteJobRequest, CompleteJobResponse, ConfirmPlanRequest,
    DecisionResponse, DecisionView, DeviceKind, DevicesResponse, ErrorCode, FileDecisionResponse,
    HealthResponse, JobsResponse, LogEntry, MeResponse, Page, PlanResponse, PreviewPlanRequest,
    RecordOutcomeRequest, RecordOutcomeResponse, UpdateDecisionRequest,
};
use decisions_core::edit::FieldChange;
use decisions_core::grading::{
    Confidence, GradingReport, OptionGrade, Score, Scores, VerifiedFact,
};
use decisions_core::ids::{OptionId, ThreadId};
use decisions_core::link::{LinkTarget, NewLink};
use decisions_core::outcome::Answer;
use decisions_core::port::{self, ENDPOINTS};
use decisions_core::status::Status;
use decisions_core::{Decision, Level, Pick};
use decisions_service::app::Options;
use decisions_service::limit::{Rate, Rates};
use pretty_assertions::assert_eq;

fn method(method: port::Method) -> Method {
    Method::from_bytes(method.as_str().as_bytes()).unwrap()
}

/// A path for a route template, with an id of the right shape in each
/// placeholder.
fn example_path(route: &str) -> String {
    route
        .replace("{decision}", "D-1")
        .replace("{option}", "A")
        .replace("{link}", "1")
        .replace("{action}", "a_1")
        .replace("{job}", "j_1")
        .replace("{draft}", "i_1")
        .replace("{login}", "bob")
        .replace("{device}", "dev_9")
}

fn score(value: u8) -> Score {
    Score::new(value).unwrap()
}

fn report_for(decision: &Decision) -> GradingReport {
    GradingReport {
        grades: decision
            .options
            .iter()
            .map(|option| OptionGrade {
                option: option.id.clone(),
                scores: Scores {
                    fit: score(8),
                    safety: score(8),
                    undo: score(7),
                    effort: score(6),
                    speed: score(7),
                    rules: score(8),
                },
                pros: vec![format!("Checked pro of {}.", option.id)],
                cons: vec![format!("Checked con of {}.", option.id)],
            })
            .collect(),
        added_options: Vec::new(),
        pick: Pick {
            option: decision.options[1].id.clone(),
            reason: "It frees the blocked work sooner.".to_owned(),
        },
        confidence: Confidence::Medium,
        verified: vec![VerifiedFact {
            fact: "The limit is checked in validation.".to_owned(),
            links: vec![
                "https://github.com/dashpay/platform/blob/aaaaaaa/src/lib.rs#L10".to_owned(),
            ],
        }],
        unverified: Vec::new(),
        would_change_mind: vec!["A measured cost above one day of work.".to_owned()],
        conflicts: Vec::new(),
        proposed_level: Level::Medium,
        proposed_cannot_be_undone: false,
    }
}

#[tokio::test]
async fn should_say_it_is_up_to_anyone_and_nothing_more() {
    let service = service(Options::default());
    let reply = get("/api/v1/health").send(&service.app).await;
    assert_eq!(reply.status, StatusCode::OK);
    let health: HealthResponse = reply.json();
    assert!(health.ok);
    assert_eq!(health.schema_version, decisions_core::SCHEMA_VERSION);
    assert_eq!(reply.header(header::CACHE_CONTROL), Some("no-store"));
    assert_eq!(
        reply.text().matches(':').count(),
        3,
        "three fields and no more"
    );
}

/// Nothing is public: without a sign-in every call, and anything else
/// under `/api`, gets the same 401, byte for byte. It does not depend on
/// whether the thing asked for exists, or even on whether the call does.
#[tokio::test]
async fn should_answer_everything_with_the_same_401_when_nobody_is_signed_in() {
    let service = service(Options::default());
    let token = service.token("ana", "Mac");
    // Something exists, so "found" and "not found" could differ.
    let filed = post("/api/v1/decisions")
        .bearer(&token)
        .json(&file_request("host", filing()))
        .send(&service.app)
        .await;
    assert_eq!(filed.status, StatusCode::OK, "{}", filed.text());

    let mut bodies = Vec::new();
    let mut asked = 0;
    for endpoint in ENDPOINTS.iter().filter(|endpoint| !endpoint.public) {
        let path = example_path(endpoint.route);
        let plain = call(method(endpoint.method), &path);
        let made_up_token = call(method(endpoint.method), &path)
            .bearer("dcs_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
        let not_a_token = call(method(endpoint.method), &path).bearer("hello");
        let other_scheme = call(method(endpoint.method), &path)
            .header(header::AUTHORIZATION, "Basic c2FtOnNhbQ==");
        // Sign-in is off, so no cookie is a session.
        let cookie = call(method(endpoint.method), &path)
            .session("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA")
            .origin(ORIGIN);
        for call in [plain, made_up_token, not_a_token, other_scheme, cookie] {
            let reply = call.raw(b"{}").send(&service.app).await;
            assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{}", endpoint.name);
            assert_eq!(reply.header(header::WWW_AUTHENTICATE), Some("Bearer"));
            assert_eq!(reply.header(header::CACHE_CONTROL), Some("no-store"));
            bodies.push(reply.body);
            asked += 1;
        }
    }
    assert_eq!(asked, (ENDPOINTS.len() - 1) * 5);
    // Paths that are no call, a method no call has, a decision that is
    // not there, an id that is not one.
    for (verb, path) in [
        (Method::GET, "/api"),
        (Method::GET, "/api/v1"),
        (Method::GET, "/api/v1/nothing"),
        (Method::GET, "/api/v2/decisions"),
        (Method::PUT, "/api/v1/decisions"),
        (Method::DELETE, "/api/v1/health/x"),
        (Method::GET, "/api/v1/decisions/D-999"),
        (Method::GET, "/api/v1/decisions/not-an-id"),
        (Method::GET, "/api/v1/decisions/D-1/options/A"),
    ] {
        let reply = call(verb.clone(), path).send(&service.app).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{verb} {path}");
        bodies.push(reply.body);
    }
    let first = &bodies[0];
    assert!(bodies.iter().all(|body| body == first));
    assert_eq!(
        String::from_utf8_lossy(first),
        r#"{"code":"unauthorized","message":"Sign in to use the register.","problems":[],"currentVersion":null,"retryAfterSeconds":null}"#
    );
}

/// The other half of "every call is mounted": with a token, every call of
/// the contract reaches its handler at its method and path.
#[tokio::test]
async fn should_reach_a_handler_for_every_call_of_the_contract() {
    let service = service(Options::default());
    let token = service.token("ana", "Mac");
    for endpoint in ENDPOINTS {
        let path = example_path(endpoint.route);
        let response = call(method(endpoint.method), &path)
            .bearer(&token)
            .raw(b"{}")
            .open(&service.app)
            .await;
        let status = response.status();
        assert_ne!(status, StatusCode::UNAUTHORIZED, "{}", endpoint.name);
        assert_ne!(status, StatusCode::METHOD_NOT_ALLOWED, "{}", endpoint.name);
        if endpoint.streams {
            assert_eq!(status, StatusCode::OK);
            assert_eq!(
                response.headers()[header::CONTENT_TYPE],
                "text/event-stream"
            );
            continue;
        }
        let body = http_body_util::BodyExt::collect(response.into_body())
            .await
            .unwrap()
            .to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&body)
            .unwrap_or_else(|error| panic!("{}: {error}", endpoint.name));
        // "Not found" is fine when it is the engine speaking of a thing,
        // not the router speaking of the call.
        assert_ne!(
            json["message"], "There is no such call.",
            "{} is not mounted",
            endpoint.name
        );
    }
    // And what is not a call says so, once the caller is signed in.
    for (verb, path) in [
        (Method::GET, "/api/v1/nothing"),
        (Method::PUT, "/api/v1/decisions"),
    ] {
        let reply = call(verb, path).bearer(&token).send(&service.app).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND);
        assert_eq!(reply.error().message, "There is no such call.");
    }
}

#[tokio::test]
async fn should_let_an_agents_token_file_and_never_answer_over_http() {
    let service = service(Options::default());
    let app = &service.app;
    // Both tokens are sam's, the decider's: only the kind differs.
    let agent = service.agent_token("sam", "decide on Sam's Mac");
    let own = service.token("sam", "Sam's Mac");

    let me: MeResponse = get("/api/v1/me").bearer(&agent).send(app).await.json();
    assert_eq!(me.login, login("sam"));
    assert_eq!(me.device.unwrap().kind, DeviceKind::Agent);

    // It files, and takes the grading job its filing queued.
    let filed: FileDecisionResponse = post("/api/v1/decisions")
        .bearer(&agent)
        .json(&file_request("host", filing()))
        .send(app)
        .await
        .json();
    assert_eq!(filed.decision.decision.id.as_str(), "D-1");
    let jobs: JobsResponse = get("/api/v1/jobs").bearer(&agent).send(app).await.json();
    let job = &jobs.jobs[0].id;
    let claimed: ClaimJobResponse = post(&format!("/api/v1/jobs/{job}/claim"))
        .bearer(&agent)
        .send(app)
        .await
        .json();
    let graded: CompleteJobResponse = post(&format!("/api/v1/jobs/{job}/complete"))
        .bearer(&agent)
        .json(&CompleteJobRequest {
            report: report_for(&filed.decision.decision),
            model: "claude-fable-5-2".to_owned(),
            read_at: claimed.input.read_at,
            thread: ThreadId::parse("t-grader").unwrap(),
        })
        .send(app)
        .await
        .json();
    assert_eq!(graded.decision.decision.status, Status::NeedsYou);
    let version = graded.decision.decision.version;

    // It can never answer, hand the decision on, or close it.
    let outcome = RecordOutcomeRequest {
        expected_version: version,
        answer: Answer::option(OptionId::parse("A").unwrap()),
        note: None,
    };
    let refused = post("/api/v1/decisions/D-1/outcome")
        .bearer(&agent)
        .json(&outcome)
        .send(app)
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    assert_eq!(refused.error().code, ErrorCode::NotAllowed);
    assert_eq!(
        refused.error().message,
        "An agent's token cannot do this (recordOutcome). Only a person can, signed in on a device of their own."
    );
    let handed = call(Method::PATCH, "/api/v1/decisions/D-1")
        .bearer(&agent)
        .json(&UpdateDecisionRequest {
            expected_version: version,
            changes: vec![FieldChange::Decider(login("ana"))],
        })
        .send(app)
        .await;
    assert_eq!(handed.status, StatusCode::FORBIDDEN);
    for (verb, path, body) in [
        (
            Method::POST,
            "/api/v1/decisions/D-1/withdraw",
            serde_json::json!({"expectedVersion": version, "reason": null}),
        ),
        (
            Method::POST,
            "/api/v1/decisions/D-1/not-a-decision",
            serde_json::json!({"expectedVersion": version, "reason": null}),
        ),
        (
            Method::POST,
            "/api/v1/decisions/D-1/actions/confirm",
            serde_json::json!({"expectedVersion": version}),
        ),
        (Method::GET, "/api/v1/export", serde_json::Value::Null),
        (Method::GET, "/api/v1/devices", serde_json::Value::Null),
        (Method::GET, "/api/v1/people", serde_json::Value::Null),
    ] {
        let mut request = call(verb, path).bearer(&agent);
        if !body.is_null() {
            request = request.json(&body);
        }
        let reply = request.send(app).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{path}");
        assert!(
            reply.error().message.starts_with("An agent's token cannot"),
            "{path}: {}",
            reply.error().message
        );
    }
    let still: DecisionResponse = get("/api/v1/decisions/D-1")
        .bearer(&agent)
        .send(app)
        .await
        .json();
    assert_eq!(still.decision.decision.status, Status::NeedsYou);
    assert_eq!(still.decision.decision.version, version);

    // The same person on a device of their own answers it.
    let decided = post("/api/v1/decisions/D-1/outcome")
        .bearer(&own)
        .json(&outcome)
        .send(app)
        .await;
    assert_eq!(decided.status, StatusCode::OK, "{}", decided.text());
    // A person signed in on their own device lists their devices, and
    // the list says which holds what.
    let devices: DevicesResponse = get("/api/v1/devices").bearer(&own).send(app).await.json();
    let kinds: Vec<DeviceKind> = devices.devices.iter().map(|device| device.kind).collect();
    assert_eq!(kinds, vec![DeviceKind::Agent, DeviceKind::Person]);
}

#[tokio::test]
async fn should_carry_a_decision_through_its_life_over_http() {
    let service = service(Options::default());
    let app = &service.app;
    let ana = service.token("ana", "Ana's Mac");
    let sam = service.token("sam", "Sam's Mac");

    // Who am I: the device behind the token.
    let me: MeResponse = get("/api/v1/me").bearer(&ana).send(app).await.json();
    assert_eq!(me.login, login("ana"));
    assert!(!me.admin);
    assert_eq!(me.device.unwrap().name, "Ana's Mac");

    // File, for sam to answer, blocking a thread of ana's.
    let mut filing = filing();
    filing.links = vec![NewLink::blocks(LinkTarget::Thread {
        thread: ThreadId::parse("t-waiting").unwrap(),
    })];
    let request = file_request("host", filing);
    let reply = post("/api/v1/decisions")
        .bearer(&ana)
        .json(&request)
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let filed: FileDecisionResponse = reply.json();
    assert_eq!(filed.decision.decision.id.as_str(), "D-1");
    assert_eq!(filed.decision.decision.status, Status::Grading);
    assert!(!filed.already_existed);
    // Sent again, as an outbox would: the same decision.
    let again: FileDecisionResponse = post("/api/v1/decisions")
        .bearer(&ana)
        .json(&request)
        .send(app)
        .await
        .json();
    assert!(again.already_existed);

    // A body that is not the request is refused as invalid input.
    let unreadable = post("/api/v1/decisions")
        .bearer(&ana)
        .raw(b"{\"key\": 7}")
        .send(app)
        .await;
    assert_eq!(unreadable.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(unreadable.error().code, ErrorCode::InvalidInput);

    // Ana's computer takes the grading job (with no body at all) and
    // hands the grading in.
    let jobs: JobsResponse = get("/api/v1/jobs").bearer(&ana).send(app).await.json();
    assert_eq!(jobs.jobs.len(), 1);
    let job = &jobs.jobs[0].id;
    let claimed: ClaimJobResponse = post(&format!("/api/v1/jobs/{job}/claim"))
        .bearer(&ana)
        .send(app)
        .await
        .json();
    assert_eq!(claimed.input.id.as_str(), "D-1");
    let graded: CompleteJobResponse = post(&format!("/api/v1/jobs/{job}/complete"))
        .bearer(&ana)
        .json(&CompleteJobRequest {
            report: report_for(&filed.decision.decision),
            model: "claude-fable-5-2".to_owned(),
            read_at: claimed.input.read_at,
            thread: ThreadId::parse("t-grader").unwrap(),
        })
        .send(app)
        .await
        .json();
    assert_eq!(graded.decision.decision.status, Status::NeedsYou);

    // Lists and filters travel as a query string.
    let needs_sam: Page<DecisionView> =
        get("/api/v1/decisions?decider=sam&status=needsYou,grading&order=recent&limit=5")
            .bearer(&sam)
            .send(app)
            .await
            .json();
    assert_eq!(needs_sam.items.len(), 1);
    let none: Page<DecisionView> = get("/api/v1/decisions?status=done")
        .bearer(&sam)
        .send(app)
        .await
        .json();
    assert!(none.items.is_empty());
    let bad_filter = get("/api/v1/decisions?status=finished")
        .bearer(&sam)
        .send(app)
        .await;
    assert_eq!(bad_filter.status, StatusCode::UNPROCESSABLE_ENTITY);

    // An edit against an old version is a conflict that says the new one.
    let stale = call(Method::PATCH, "/api/v1/decisions/D-1")
        .bearer(&sam)
        .json(&UpdateDecisionRequest {
            expected_version: 1,
            changes: vec![FieldChange::Area(Some("service".to_owned()))],
        })
        .send(app)
        .await;
    assert_eq!(stale.status, StatusCode::CONFLICT);
    assert_eq!(
        stale.error().current_version,
        Some(graded.decision.decision.version)
    );

    // Anyone on the list comments.
    let bob = service.token("bob", "Bob's laptop");
    let comment: CommentResponse = post("/api/v1/decisions/D-1/comments")
        .bearer(&bob)
        .json(&AddCommentRequest {
            kind: Default::default(),
            text: "I would pick B too.".to_owned(),
        })
        .send(app)
        .await
        .json();
    assert_eq!(comment.event.summary, "I would pick B too.");

    // The preview, then the answer. Only the decider's is taken.
    let preview: PlanResponse = post("/api/v1/decisions/D-1/plan")
        .bearer(&sam)
        .json(&PreviewPlanRequest {
            answer: Answer::option(OptionId::parse("B").unwrap()),
            note: None,
        })
        .send(app)
        .await
        .json();
    assert_eq!(preview.summary, "Choosing B messages 1 thread.");
    let answer = RecordOutcomeRequest {
        expected_version: graded.decision.decision.version,
        answer: Answer::option(OptionId::parse("B").unwrap()),
        note: Some("Go ahead.".to_owned()),
    };
    let not_hers = post("/api/v1/decisions/D-1/outcome")
        .bearer(&ana)
        .json(&answer)
        .send(app)
        .await;
    assert_eq!(not_hers.status, StatusCode::FORBIDDEN);
    assert_eq!(not_hers.error().code, ErrorCode::NotTheDecider);
    let outcome: RecordOutcomeResponse = post("/api/v1/decisions/D-1/outcome")
        .bearer(&sam)
        .json(&answer)
        .send(app)
        .await
        .json();
    assert_eq!(outcome.decision.decision.status, Status::Decided);
    assert_eq!(outcome.actions.len(), 1);

    // Confirm once; then ana's computer carries the message out.
    let confirmed: ActionsResponse = post("/api/v1/decisions/D-1/actions/confirm")
        .bearer(&sam)
        .json(&ConfirmPlanRequest {
            expected_version: outcome.decision.decision.version,
        })
        .send(app)
        .await
        .json();
    let action = &confirmed.actions[0].id;
    let offered: ActionsResponse = get("/api/v1/actions").bearer(&ana).send(app).await.json();
    assert_eq!(offered.actions.len(), 1);
    let not_his = post(&format!("/api/v1/actions/{action}/claim"))
        .bearer(&sam)
        .send(app)
        .await;
    assert_eq!(not_his.status, StatusCode::FORBIDDEN);
    let taken = post(&format!("/api/v1/actions/{action}/claim"))
        .bearer(&ana)
        .raw(b"{\"leaseSeconds\": 120}")
        .send(app)
        .await;
    assert_eq!(taken.status, StatusCode::OK, "{}", taken.text());
    let done: ActionResponse = post(&format!("/api/v1/actions/{action}/complete"))
        .bearer(&ana)
        .json(&CompleteActionRequest {
            result: ActionResult::Sent,
        })
        .send(app)
        .await
        .json();
    assert!(done.action.is_done());

    let read: DecisionResponse = get("/api/v1/decisions/D-1")
        .bearer(&bob)
        .send(app)
        .await
        .json();
    assert_eq!(read.decision.decision.status, Status::Done);

    // The log of answers, by a query string.
    let answers: Page<LogEntry> = get("/api/v1/events?decision=D-1&kind=decided")
        .bearer(&bob)
        .send(app)
        .await
        .json();
    assert_eq!(answers.items.len(), 1);
    assert_eq!(answers.items[0].event.who.login, login("sam"));

    // What is not there is "not found", and an id that is not one is
    // invalid input.
    let missing = get("/api/v1/decisions/D-9").bearer(&bob).send(app).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.error().message, "There is no decision D-9.");
    let malformed = get("/api/v1/decisions/D-09").bearer(&bob).send(app).await;
    assert_eq!(malformed.status, StatusCode::UNPROCESSABLE_ENTITY);

    // A device cannot make more tokens, and sees only its owner's.
    let more = post("/api/v1/devices")
        .bearer(&ana)
        .raw(b"{\"name\": \"Another\"}")
        .send(app)
        .await;
    assert_eq!(more.status, StatusCode::FORBIDDEN);
    let devices: DevicesResponse = get("/api/v1/devices").bearer(&ana).send(app).await.json();
    assert_eq!(devices.devices.len(), 1);
    let everyone = get("/api/v1/devices?all=true").bearer(&ana).send(app).await;
    assert_eq!(everyone.status, StatusCode::FORBIDDEN);
    let everyone: DevicesResponse = get("/api/v1/devices?all=true")
        .bearer(&sam)
        .send(app)
        .await
        .json();
    assert_eq!(everyone.devices.len(), 3);

    // A revoked token is nobody, at once.
    let revoked = call(
        Method::DELETE,
        &format!("/api/v1/devices/{}", devices.devices[0].id),
    )
    .bearer(&ana)
    .send(app)
    .await;
    assert_eq!(revoked.status, StatusCode::OK);
    assert_eq!(revoked.text(), "{}");
    let after = get("/api/v1/me").bearer(&ana).send(app).await;
    assert_eq!(after.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn should_limit_how_fast_one_caller_files() {
    let service = service(Options {
        rates: Rates {
            filings: Rate {
                max: 2,
                per: Duration::from_secs(600),
            },
            drafts: Rate {
                max: 1,
                per: Duration::from_secs(600),
            },
            ..Rates::default()
        },
        ..Options::default()
    });
    let app = &service.app;
    let ana = service.token("ana", "Mac");
    let other = service.token("ana", "Laptop");
    for name in ["one", "two"] {
        let reply = post("/api/v1/decisions")
            .bearer(&ana)
            .json(&file_request(name, filing()))
            .send(app)
            .await;
        assert_eq!(reply.status, StatusCode::OK);
    }
    let third = post("/api/v1/decisions")
        .bearer(&ana)
        .json(&file_request("three", filing()))
        .send(app)
        .await;
    assert_eq!(third.status, StatusCode::TOO_MANY_REQUESTS);
    let error = third.error();
    assert_eq!(error.code, ErrorCode::RateLimited);
    let wait = error.retry_after_seconds.unwrap();
    assert!((1..=601).contains(&wait), "{wait}");
    assert_eq!(
        third.header(header::RETRY_AFTER),
        Some(wait.to_string().as_str())
    );
    // Nothing was filed by the refused call, reads are not counted, and
    // another device has its own count.
    let listed: Page<DecisionView> = get("/api/v1/decisions").bearer(&ana).send(app).await.json();
    assert_eq!(listed.items.len(), 2);
    let reply = post("/api/v1/decisions")
        .bearer(&other)
        .json(&file_request("three", filing()))
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::OK);

    // Drafts have a limit of their own.
    let draft = |name: &str| {
        serde_json::json!({
            "key": format!("sweep-{name}-0000"),
            "filing": filing(),
            "sourceThread": "t-swept",
            "quote": "Either way works for me.",
        })
    };
    let first = post("/api/v1/inbox")
        .bearer(&ana)
        .json(&draft("one"))
        .send(app)
        .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.text());
    let second = post("/api/v1/inbox")
        .bearer(&ana)
        .json(&draft("two"))
        .send(app)
        .await;
    assert_eq!(second.status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn should_refuse_a_body_over_the_limit() {
    let service = service(Options {
        body_limit: 600,
        ..Options::default()
    });
    let token = service.token("ana", "Mac");
    let mut big = filing();
    big.why_it_matters = "word ".repeat(150);
    for call in [
        post("/api/v1/decisions").json(&file_request("big", big.clone())),
        // Also when the length is not said up front.
        post("/api/v1/decisions").raw(&serde_json::to_vec(&file_request("big", big)).unwrap()),
    ] {
        let reply = call.bearer(&token).send(&service.app).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            reply.error().message,
            "The request is larger than 600 bytes."
        );
    }
    let small = post("/api/v1/decisions/D-1/comments")
        .bearer(&token)
        .raw(b"{\"text\": \"Fine.\"}")
        .send(&service.app)
        .await;
    assert_eq!(small.status, StatusCode::NOT_FOUND);
}
