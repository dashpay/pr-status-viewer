//! The calls of the contract over HTTP: what is mounted, who is let in,
//! and a decision's whole life with device tokens.

mod common;

use std::time::Duration;

use axum::http::{Method, StatusCode, header};
use chrono::{TimeZone, Utc};
use common::*;
use decisions_core::action::ActionResult;
use decisions_core::api::{
    ActionResponse, ActionsResponse, AddCommentRequest, ClaimJobResponse, CommentResponse,
    CompleteActionRequest, CompleteJobRequest, CompleteJobResponse, ConfirmPlanRequest,
    DecisionResponse, DecisionView, DeviceKind, DevicesResponse, ErrorCode, FileDecisionResponse,
    HealthResponse, JobsResponse, LogEntry, MeResponse, Page, PlanResponse, PreviewPlanRequest,
    RecordOutcomeRequest, RecordOutcomeResponse, RegradeRequest, RegradeResponse,
    UpdateDecisionRequest,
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
        .replace("{expectation}", "E-1")
        .replace("{team}", "mobile")
        .replace("{question}", "Q-1")
        .replace("{epic}", "R-1")
        .replace("{category}", "pqai")
        .replace("{run}", "g_1")
        .replace("{meeting}", "M-1")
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
                    long_term: Some(score(8)),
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

    // Once there is a backup, when it was made, so that anyone can see
    // that backups are made.
    let made = Utc.with_ymd_and_hms(2026, 12, 28, 12, 0, 0).unwrap();
    service.state.set_last_backup(Some(made));
    let reply = get("/api/v1/health").send(&service.app).await;
    let health: HealthResponse = reply.json();
    assert_eq!(health.last_backup_at, Some(made));
    assert!(
        reply
            .text()
            .contains(r#""lastBackupAt":"2026-12-28T12:00:00Z""#)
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

    // It files, asks for a grading, and takes the job that queued.
    let filed: FileDecisionResponse = post("/api/v1/decisions")
        .bearer(&agent)
        .json(&file_request("host", filing()))
        .send(app)
        .await
        .json();
    assert_eq!(filed.decision.decision.id.as_str(), "D-1");
    let asked: RegradeResponse = post("/api/v1/decisions/D-1/regrade")
        .bearer(&agent)
        .json(&RegradeRequest::default())
        .send(app)
        .await
        .json();
    assert_eq!(asked.decision.decision.status, Status::NeedsYou);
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

    // It can never answer it or hand it on, and closes it only with a
    // reason. The service keeps only decisions other people read, so no
    // answer of an agent's is ever recorded here, with the person's words
    // or without.
    let outcome = RecordOutcomeRequest {
        expected_version: version,
        answer: Answer::option(OptionId::parse("A").unwrap()),
        note: None,
        person_said: None,
        thread: None,
        trusted_grading: false,
    };
    for said in [None, Some("Go with A.".to_owned())] {
        let refused = post("/api/v1/decisions/D-1/outcome")
            .bearer(&agent)
            .json(&RecordOutcomeRequest {
                person_said: said,
                ..outcome.clone()
            })
            .send(app)
            .await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN);
        assert_eq!(refused.error().code, ErrorCode::NotAllowed);
        assert_eq!(
            refused.error().message,
            "An agent can record an answer only on a local decision (L), which only its decider reads. D-1 is a team decision: only sam can answer it, in PR Status."
        );
    }
    let handed = call(Method::PATCH, "/api/v1/decisions/D-1")
        .bearer(&agent)
        .json(&UpdateDecisionRequest {
            expected_version: version,
            changes: vec![FieldChange::Decider(login("ana"))],
        })
        .send(app)
        .await;
    assert_eq!(handed.status, StatusCode::FORBIDDEN);
    for path in ["withdraw", "not-a-decision"] {
        let reply = post(&format!("/api/v1/decisions/D-1/{path}"))
            .bearer(&agent)
            .json(&serde_json::json!({"expectedVersion": version, "reason": null}))
            .send(app)
            .await;
        assert_eq!(reply.error().code, ErrorCode::InvalidInput, "{path}");
        assert_eq!(reply.error().problems[0].field, "reason");
    }
    for (verb, path, body) in [
        (
            Method::POST,
            "/api/v1/decisions/D-1/defer",
            serde_json::json!({
                "expectedVersion": version,
                "until": {"kind": "event", "name": "the release"},
            }),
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
async fn should_let_an_agents_token_close_its_persons_decision_over_http() {
    let service = service(Options::default());
    let app = &service.app;
    let agent = service.agent_token("sam", "decide on Sam's Mac");
    let anas = service.agent_token("ana", "decide on Ana's Mac");
    let own = service.token("sam", "Sam's Mac");
    for name in ["host", "region", "cache", "queue"] {
        let filed = post("/api/v1/decisions")
            .bearer(&anas)
            .json(&file_request(name, filing()))
            .send(app)
            .await;
        assert_eq!(filed.status, StatusCode::OK, "{}", filed.text());
    }
    let body = |reason: &str| {
        serde_json::json!({
            "expectedVersion": 1,
            "reason": reason,
            "thread": "thr_agent-1",
            // Nobody can say who closed it: the service reads that from
            // the token.
            "closedByAgent": {"computer": "Someone else's", "thread": null, "reason": "No."},
        })
    };

    // Ana's tool filed them, and sam decides them.
    let reply = post("/api/v1/decisions/D-2/withdraw")
        .bearer(&anas)
        .json(&body("Old."))
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(reply.error().code, ErrorCode::NotTheDecider);

    let mut replace = body("Settled there.");
    replace["by"] = serde_json::json!("D-1");
    for (path, body, status) in [
        (
            "/api/v1/decisions/D-2/withdraw",
            body("Settled there."),
            Status::Withdrawn,
        ),
        (
            "/api/v1/decisions/D-3/not-a-decision",
            body("Settled there."),
            Status::NotADecision,
        ),
        (
            "/api/v1/decisions/D-4/replace",
            replace,
            Status::Replaced {
                by: "D-1".parse().unwrap(),
            },
        ),
    ] {
        let closed: DecisionResponse = post(path).bearer(&agent).json(&body).send(app).await.json();
        let closed = closed.decision.decision;
        assert_eq!(closed.status, status);
        let mark = closed.closed_by_agent.unwrap();
        assert_eq!(mark.computer.as_deref(), Some("decide on Sam's Mac"));
        assert_eq!(mark.thread.unwrap().as_str(), "thr_agent-1");
        assert_eq!(mark.reason, "Settled there.");
    }

    // The same body from sam's own device leaves no mark.
    let closed: DecisionResponse = post("/api/v1/decisions/D-1/withdraw")
        .bearer(&own)
        .json(&body("Old."))
        .send(app)
        .await
        .json();
    assert_eq!(closed.decision.decision.status, Status::Withdrawn);
    assert_eq!(closed.decision.decision.closed_by_agent, None);
}

#[tokio::test]
async fn should_mark_a_decision_an_agent_moved_to_the_team_over_http() {
    let service = service(Options::default());
    let app = &service.app;
    let agent = service.agent_token("sam", "decide on Sam's Mac");
    let own = service.token("sam", "Sam's Mac");
    let body = |name: &str| {
        let mut body = serde_json::to_value(file_request(name, filing())).unwrap();
        body["moved"] = serde_json::json!({"from": "L-3", "thread": "thr_agent-1"});
        // Nobody can say which device it was: that is read from the token.
        body["movedByAgent"] = serde_json::json!({"from": "L-9", "computer": "Someone else's"});
        body
    };
    let filed: FileDecisionResponse = post("/api/v1/decisions")
        .bearer(&agent)
        .json(&body("moved"))
        .send(app)
        .await
        .json();
    let mark = filed.decision.decision.moved_by_agent.unwrap();
    assert_eq!(mark.from.as_str(), "L-3");
    assert_eq!(mark.computer.as_deref(), Some("decide on Sam's Mac"));
    assert_eq!(mark.thread.unwrap().as_str(), "thr_agent-1");

    // The same body from sam's own device leaves no mark.
    let filed: FileDecisionResponse = post("/api/v1/decisions")
        .bearer(&own)
        .json(&body("own"))
        .send(app)
        .await
        .json();
    assert_eq!(filed.decision.decision.moved_by_agent, None);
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
    // It goes to sam as filed.
    assert_eq!(filed.decision.decision.status, Status::NeedsYou);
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

    // Nothing is queued until someone asks. Ana asks, so the job is for
    // her computers; one of them takes it (with no body at all) and hands
    // the grading in.
    let jobs: JobsResponse = get("/api/v1/jobs").bearer(&ana).send(app).await.json();
    assert!(jobs.jobs.is_empty());
    let asked: RegradeResponse = post("/api/v1/decisions/D-1/regrade")
        .bearer(&ana)
        .json(&RegradeRequest {
            reason: Some("Check the costs.".to_owned()),
        })
        .send(app)
        .await
        .json();
    assert_eq!(asked.decision.decision.status, Status::NeedsYou);
    assert_eq!(asked.job.run_by.as_str(), "ana");
    // She takes it back (with no body at all): no computer is offered it,
    // and there is nothing left to cancel. Asking again queues a new one.
    let cancelled: DecisionResponse = post("/api/v1/decisions/D-1/grading/cancel")
        .bearer(&ana)
        .send(app)
        .await
        .json();
    assert_eq!(cancelled.decision.decision.status, Status::NeedsYou);
    let jobs: JobsResponse = get("/api/v1/jobs").bearer(&ana).send(app).await.json();
    assert!(jobs.jobs.is_empty());
    let nothing = post("/api/v1/decisions/D-1/grading/cancel")
        .bearer(&ana)
        .send(app)
        .await;
    assert_eq!(nothing.status, StatusCode::CONFLICT);
    assert_eq!(nothing.error().code, ErrorCode::InvalidTransition);
    let asked: RegradeResponse = post("/api/v1/decisions/D-1/regrade")
        .bearer(&ana)
        .json(&RegradeRequest::default())
        .send(app)
        .await
        .json();
    assert_eq!(asked.job.run_by.as_str(), "ana");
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
    // The grading says whose computer made it, in the JSON as well.
    let by = graded
        .decision
        .decision
        .grading
        .as_ref()
        .and_then(|grading| grading.graded_by.as_ref())
        .expect("the grading says who handed it in");
    assert_eq!(by.login.as_str(), "ana");
    assert!(by.computer.is_some());

    // Lists and filters travel as a query string.
    let needs_sam: Page<DecisionView> =
        get("/api/v1/decisions?decider=sam&status=needsYou,grading&order=recent&limit=5")
            .bearer(&sam)
            .send(app)
            .await
            .json();
    assert_eq!(needs_sam.items.len(), 1);
    // "Decide these first" is the first open decisions in this order.
    let first: Page<DecisionView> =
        get("/api/v1/decisions?status=needsYou,grading&order=frees&limit=3")
            .bearer(&sam)
            .send(app)
            .await
            .json();
    assert_eq!(first.items.len(), 1);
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
        person_said: None,
        thread: None,
        trusted_grading: false,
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
async fn should_carry_an_expectation_from_asked_to_agreed_over_http() {
    use decisions_core::api::{
        ExpectationResponse, ExpectationView, FileExpectationResponse, TeamResponse,
    };
    use decisions_core::expectation::{MoveKind, Standing, State, Trace};

    let service = service(Options::default());
    let app = &service.app;
    let sam = service.token("sam", "Sam's Mac");
    let ana = service.token("ana", "Ana's Mac");
    let tool = service.agent_token("sam", "decide on Sam's Mac");
    // The service reads the real clock, so the dates are counted from it.
    let today = chrono::Utc::now().date_naive();
    let due = today + chrono::TimeDelta::days(30);
    let later = today + chrono::TimeDelta::days(35);

    // A team is an admin's to make: bob is none, sam is.
    let team = serde_json::json!({"title": "Mobile", "lead": "ana"});
    let bob = service.token("bob", "Bob's Mac");
    let reply = call(Method::PUT, "/api/v1/teams/mobile")
        .bearer(&bob)
        .json(&team)
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let made: TeamResponse = call(Method::PUT, "/api/v1/teams/mobile")
        .bearer(&sam)
        .json(&team)
        .send(app)
        .await
        .json();
    assert_eq!(made.team.lead, login("ana"));

    let filing = serde_json::json!({
        "key": "expect-http-0001",
        "expectation": {
            "what": "Post-quantum identity registration is complete on iOS.",
            "expectedOf": {"kind": "team", "team": "mobile"},
            "due": due,
            "parent": null,
            "project": "dashpay/platform",
            "about": [{"kind": "epic", "repo": "dashpay/platform", "number": 7012}]
        }
    });
    let filed: FileExpectationResponse = post("/api/v1/expectations")
        .bearer(&sam)
        .json(&filing)
        .send(app)
        .await
        .json();
    let id = filed.expectation.expectation.id.clone();
    assert_eq!(id.as_str(), "E-1");
    assert_eq!(filed.expectation.waits_on, Some(login("ana")));
    // sam set it on a device of their own: it carries no agent's mark,
    // and the JSON has no such field.
    assert_eq!(filed.expectation.expectation.set_by_agent, None);
    let raw: serde_json::Value = get("/api/v1/expectations/E-1")
        .bearer(&sam)
        .send(app)
        .await
        .json();
    assert!(
        raw["expectation"]["expectation"]
            .get("setByAgent")
            .is_none()
    );

    // Ana sees it wait on her, with her moves, and offers another date.
    let waiting: Page<ExpectationView> = get("/api/v1/expectations?waitsOn=ana")
        .bearer(&ana)
        .send(app)
        .await
        .json();
    assert_eq!(waiting.items.len(), 1);
    assert!(waiting.items[0].critical_for_me);
    assert_eq!(waiting.items[0].moves[0], MoveKind::Agree);
    let countered: ExpectationResponse = post("/api/v1/expectations/E-1/moves")
        .bearer(&ana)
        .json(&serde_json::json!({"version": 1, "move": "counter", "due": later}))
        .send(app)
        .await
        .json();
    assert_eq!(countered.expectation.waits_on, Some(login("sam")));

    // Only sam or sam's tool can accept ana's offer.
    let accept = serde_json::json!({"version": 2, "move": "accept"});
    let reply = post("/api/v1/expectations/E-1/moves")
        .bearer(&ana)
        .json(&accept)
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(reply.error().code, ErrorCode::NotAllowed);
    let agreed: ExpectationResponse = post("/api/v1/expectations/E-1/moves")
        .bearer(&tool)
        .json(&accept)
        .send(app)
        .await
        .json();
    let accepted = &agreed.expectation.expectation.exchange[2];
    assert_eq!(accepted.set_by_agent.as_ref().unwrap().thread, None);
    assert_eq!(agreed.expectation.expectation.state, State::Agreed);
    assert_eq!(agreed.expectation.expectation.due, later);
    assert_eq!(agreed.expectation.standing, Standing::OnTrack);

    // The tool may read it and its trace.
    let read: ExpectationResponse = get("/api/v1/expectations/E-1")
        .bearer(&tool)
        .send(app)
        .await
        .json();
    assert_eq!(read.expectation.expectation.version, 3);
    let trace: Trace = get("/api/v1/expectations/E-1/trace")
        .bearer(&tool)
        .send(app)
        .await
        .json();
    assert_eq!(trace.of, id);
    // The date moved from the one first asked: the trace shows it, and
    // names nothing as having slipped.
    assert_eq!(
        trace.steps[0].troubles,
        [decisions_core::expectation::Trouble::DateMoved]
    );
    assert!(trace.causes.is_empty());

    let reply = get("/api/v1/expectations/E-9").bearer(&sam).send(app).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);

    // An agent's token sets one in sam's name (decision D-42): the service
    // says who set it, from the token and the thread the request names,
    // whatever else the request claims.
    let by_agent = serde_json::json!({
        "key": "expect-agent-0001",
        "thread": "thr_agent-1",
        "expectation": {
            "what": "The signer is reviewed.",
            "expectedOf": {"kind": "person", "login": "ana"},
            "due": due,
            "parent": null,
            "project": null,
            "setByAgent": null
        }
    });
    let set: FileExpectationResponse = post("/api/v1/expectations")
        .bearer(&tool)
        .json(&by_agent)
        .send(app)
        .await
        .json();
    let held = &set.expectation.expectation;
    assert_eq!(held.id.as_str(), "E-2");
    assert_eq!(held.expected_by, login("sam"));
    assert_eq!(set.expectation.waits_on, Some(login("ana")));
    let mark = held.set_by_agent.as_ref().unwrap();
    assert_eq!(mark.computer.as_deref(), Some("decide on Sam's Mac"));
    assert_eq!(mark.thread.as_ref().unwrap().as_str(), "thr_agent-1");
    // The same request from sam's own device is sam's own: a thread named
    // in it marks nothing.
    let mut own = by_agent.clone();
    own["key"] = serde_json::json!("expect-own-0001");
    let own: FileExpectationResponse = post("/api/v1/expectations")
        .bearer(&sam)
        .json(&own)
        .send(app)
        .await
        .json();
    assert_eq!(own.expectation.expectation.set_by_agent, None);
    let reply = call(Method::PUT, "/api/v1/teams/mobile")
        .bearer(&tool)
        .json(&team)
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let mut another = by_agent.clone();
    another["key"] = serde_json::json!("expect-agent-0002");
    let another: FileExpectationResponse = post("/api/v1/expectations")
        .bearer(&tool)
        .json(&another)
        .send(app)
        .await
        .json();
    let fake = serde_json::json!({"computer":"Someone else","thread":"wrong"});
    for (record, token, claim, marked) in [
        (held, &tool, serde_json::Value::Null, true),
        (&another.expectation.expectation, &tool, fake.clone(), true),
        (&own.expectation.expectation, &sam, fake, false),
    ] {
        let withdraw = serde_json::json!({"version":1,"move":"withdraw","thread":"thr_move","setByAgent":claim});
        let withdrawn: ExpectationResponse =
            post(&format!("/api/v1/expectations/{}/moves", record.id))
                .bearer(token)
                .json(&withdraw)
                .send(app)
                .await
                .json();
        let moved = withdrawn.expectation.expectation;
        assert_eq!(moved.state, State::Withdrawn);
        let step = &moved.exchange[1];
        if marked {
            let mark = step.set_by_agent.as_ref().unwrap();
            assert_eq!(mark.computer.as_deref(), Some("decide on Sam's Mac"));
            assert_eq!(mark.thread.as_ref().unwrap().as_str(), "thr_move");
        } else {
            assert_eq!(step.set_by_agent, None);
        }
    }
    let reply = post("/api/v1/expectations/E-1/moves")
        .bearer(&sam)
        .json(&serde_json::json!({"version": 1, "move": "withdraw"}))
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.error().current_version, Some(3));
}

#[tokio::test]
async fn should_carry_a_question_from_asked_to_its_threads_told_over_http() {
    use decisions_core::api::{
        ClaimQuestionNoticeResponse, FileQuestionResponse, QuestionResponse, QuestionView,
    };
    use decisions_core::question::{MoveKind, State};

    let service = service(Options::default());
    let app = &service.app;
    let sam = service.token("sam", "Sam's Mac");
    let laptop = service.token("sam", "Sam's laptop");
    let ana = service.token("ana", "Ana's Mac");
    let tool = service.agent_token("sam", "decide on Sam's Mac");

    let asking = serde_json::json!({
        "key": "ask-http-0001",
        "question": {
            "question": "Are we using ML-DSA-44 for voting keys?",
            "context": "The wallet has to know the key size.",
            "askedOf": {"kind": "person", "login": "ana"},
            "choices": ["Yes", "No"],
            "project": "dashpay/platform",
            "blocks": [{"kind": "pullRequest", "repo": "dashpay/platform", "number": 6101}],
            "threads": ["thr_wallet"]
        }
    });
    // An agent's token cannot ask in sam's name.
    let reply = post("/api/v1/questions")
        .bearer(&tool)
        .json(&asking)
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert!(reply.error().message.starts_with("An agent's token cannot"));

    let asked: FileQuestionResponse = post("/api/v1/questions")
        .bearer(&sam)
        .json(&asking)
        .send(app)
        .await
        .json();
    assert!(!asked.already_existed);
    let id = asked.question.question.id.clone();
    assert_eq!(id.as_str(), "Q-1");
    assert_eq!(asked.question.waits_on, Some(login("ana")));
    // Sent again with the same key, it is the same question.
    let again: FileQuestionResponse = post("/api/v1/questions")
        .bearer(&sam)
        .json(&asking)
        .send(app)
        .await
        .json();
    assert!(again.already_existed);

    // Ana sees it wait on her, with her moves.
    let waiting: Page<QuestionView> = get("/api/v1/questions?waitsOn=ana")
        .bearer(&ana)
        .send(app)
        .await
        .json();
    assert_eq!(waiting.items.len(), 1);
    assert!(waiting.items[0].needs_me);
    assert_eq!(
        waiting.items[0].moves,
        [MoveKind::Answer, MoveKind::AskBack]
    );

    // It is not sam's to answer, nor the tool's to answer for ana or to
    // withdraw for sam.
    let yes = serde_json::json!({"version": 1, "move": "answer", "choice": 0});
    let reply = post("/api/v1/questions/Q-1/moves")
        .bearer(&sam)
        .json(&yes)
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(reply.error().code, ErrorCode::NotAllowed);
    let reply = post("/api/v1/questions/Q-1/moves")
        .bearer(&tool)
        .json(&serde_json::json!({"version": 1, "move": "withdraw"}))
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert!(reply.error().message.starts_with("An agent's token cannot"));

    // Ana asks back, sam replies, ana answers yes.
    let back: QuestionResponse = post("/api/v1/questions/Q-1/moves")
        .bearer(&ana)
        .json(&serde_json::json!({
            "version": 1, "move": "askBack", "question": "For identity keys too?"
        }))
        .send(app)
        .await
        .json();
    assert_eq!(back.question.question.state, State::Clarifying);
    assert_eq!(back.question.waits_on, Some(login("sam")));
    let reply = post("/api/v1/questions/Q-1/moves")
        .bearer(&sam)
        .json(&serde_json::json!({"version": 1, "move": "clarify", "text": "Only voting."}))
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.error().current_version, Some(2));
    let _: QuestionResponse = post("/api/v1/questions/Q-1/moves")
        .bearer(&sam)
        .json(&serde_json::json!({"version": 2, "move": "clarify", "text": "Only voting."}))
        .send(app)
        .await
        .json();
    let answered: QuestionResponse = post("/api/v1/questions/Q-1/moves")
        .bearer(&ana)
        .json(&serde_json::json!({"version": 3, "move": "answer", "choice": 0, "text": null}))
        .send(app)
        .await
        .json();
    let answer = answered.question.question.answer().unwrap().clone();
    assert_eq!(answer.choice, Some(0));
    assert_eq!(answer.by, login("ana"));
    assert_eq!(answered.question.question.answers, 1);
    assert_eq!(answered.question.waits_on, None);

    // The open list is empty now; sam finds the answer among the closed.
    let open: Page<QuestionView> = get("/api/v1/questions?involves=sam")
        .bearer(&sam)
        .send(app)
        .await
        .json();
    assert!(open.items.is_empty());
    let closed: Page<QuestionView> = get("/api/v1/questions?involves=sam&show=closed")
        .bearer(&sam)
        .send(app)
        .await
        .json();
    assert_eq!(closed.items.len(), 1);
    assert!(closed.items[0].question.needs_telling());
    // The same list, asked for by what the runner needs: the questions
    // whose threads are still to be told.
    let to_tell: Page<QuestionView> =
        get("/api/v1/questions?involves=sam&show=closed&needsTelling=true")
            .bearer(&sam)
            .send(app)
            .await
            .json();
    assert_eq!(to_tell.items.len(), 1);
    let told: Page<QuestionView> =
        get("/api/v1/questions?involves=sam&show=closed&needsTelling=false")
            .bearer(&sam)
            .send(app)
            .await
            .json();
    assert!(told.items.is_empty());
    let reply = get("/api/v1/questions?needsTelling=perhaps")
        .bearer(&sam)
        .send(app)
        .await;
    assert_eq!(reply.error().code, ErrorCode::InvalidInput);

    // Telling the thread: not the tool's, not ana's computer's; one of
    // sam's computers takes it, and the other is then refused.
    for (token, status) in [
        (&tool, StatusCode::FORBIDDEN),
        (&ana, StatusCode::FORBIDDEN),
    ] {
        let reply = post("/api/v1/questions/Q-1/notice/claim")
            .bearer(token)
            .send(app)
            .await;
        assert_eq!(reply.status, status);
    }
    let claimed: ClaimQuestionNoticeResponse = post("/api/v1/questions/Q-1/notice/claim")
        .bearer(&sam)
        .send(app)
        .await
        .json();
    assert!(
        claimed
            .message
            .starts_with("Question Q-1 has been answered by ana.")
    );
    assert!(claimed.message.contains("Answer: Yes"));
    assert_eq!(claimed.question.question.told.as_ref().unwrap().answer, 1);
    let reply = post("/api/v1/questions/Q-1/notice/claim")
        .bearer(&laptop)
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.error().code, ErrorCode::InvalidTransition);
    // The laptop cannot give back what the Mac took; the Mac can.
    let reply = post("/api/v1/questions/Q-1/notice/release")
        .bearer(&laptop)
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let reply = post("/api/v1/questions/Q-1/notice/release")
        .bearer(&tool)
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let back: QuestionResponse = post("/api/v1/questions/Q-1/notice/release")
        .bearer(&sam)
        .send(app)
        .await
        .json();
    assert_eq!(back.question.question.told, None);

    // The tool may read it.
    let read: QuestionResponse = get("/api/v1/questions/Q-1")
        .bearer(&tool)
        .send(app)
        .await
        .json();
    assert_eq!(read.question.question.version, 4);
    assert!(read.question.moves.is_empty());
    let reply = get("/api/v1/questions/Q-9").bearer(&sam).send(app).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    let reply = get("/api/v1/questions/E-1").bearer(&sam).send(app).await;
    assert_eq!(reply.error().code, ErrorCode::InvalidInput);
}

#[tokio::test]
async fn should_carry_the_roadmap_from_an_imported_issue_to_a_done_epic_over_http() {
    use decisions_core::api::{
        CategoryResponse, CreateEpicResponse, EpicResponse, JoinEpicResponse,
        ReportEpicIssuesResponse, RoadmapView, UpdateEpicResponse,
    };
    use decisions_core::roadmap::{EpicState, Source};

    let service = service(Options::default());
    let app = &service.app;
    let sam = service.token("sam", "Sam's Mac");
    let ana = service.token("ana", "Ana's Mac");
    let tool = service.agent_token("sam", "decide on Sam's Mac");

    // Sam's app saw one epic issue on GitHub and reports it. The service
    // read nothing from GitHub itself. An agent's token cannot report.
    let seen = serde_json::json!({
        "issues": [{
            "repo": "dashpay/platform",
            "number": 7012,
            "title": "Epic: post-quantum identity keys",
            "open": true,
            "milestone": "v5.2",
            "subIssues": {"total": 8, "done": 3},
            "url": "https://github.com/dashpay/platform/issues/7012",
            "observedAt": "2026-12-17T12:00:00Z"
        }]
    });
    let reply = post("/api/v1/epics/observed")
        .bearer(&tool)
        .json(&seen)
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert!(reply.error().message.starts_with("An agent's token cannot"));
    let imported: ReportEpicIssuesResponse = post("/api/v1/epics/observed")
        .bearer(&sam)
        .json(&seen)
        .send(app)
        .await
        .json();
    assert_eq!(imported.created.len(), 1);
    assert_eq!(imported.created[0].as_str(), "R-1");
    // Reported again, nothing is made.
    let again: ReportEpicIssuesResponse = post("/api/v1/epics/observed")
        .bearer(&ana)
        .json(&seen)
        .send(app)
        .await
        .json();
    assert_eq!(again, ReportEpicIssuesResponse::default());

    // Ana makes a category, and an epic of her own in it. Any person on
    // the list may; an agent's token may not.
    let pqai = serde_json::json!({"title": "PQAI", "summary": "Post-quantum and AI work."});
    let reply = call(Method::PUT, "/api/v1/categories/pqai")
        .bearer(&tool)
        .json(&pqai)
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let made: CategoryResponse = call(Method::PUT, "/api/v1/categories/pqai")
        .bearer(&ana)
        .json(&pqai)
        .send(app)
        .await
        .json();
    assert_eq!(made.category.title, "PQAI");
    let segwit = serde_json::json!({
        "key": "epic-http-0001",
        "epic": {"title": "Segwit", "category": "pqai"}
    });
    let reply = post("/api/v1/epics")
        .bearer(&tool)
        .json(&segwit)
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let created: CreateEpicResponse = post("/api/v1/epics")
        .bearer(&ana)
        .json(&segwit)
        .send(app)
        .await
        .json();
    assert!(!created.already_existed);
    assert_eq!(created.epic.epic.id.as_str(), "R-2");
    assert_eq!(
        created.epic.epic.made_by,
        Source::Person {
            login: login("ana")
        }
    );
    let twice: CreateEpicResponse = post("/api/v1/epics")
        .bearer(&ana)
        .json(&segwit)
        .send(app)
        .await
        .json();
    assert!(twice.already_existed);

    // Sam puts the imported epic in the category and gives it his title.
    let updated: UpdateEpicResponse = call(Method::PATCH, "/api/v1/epics/R-1")
        .bearer(&sam)
        .json(&serde_json::json!({
            "version": 1,
            "changes": [
                {"field": "category", "value": "pqai"},
                {"field": "title", "value": "Post-quantum identity keys"}
            ]
        }))
        .send(app)
        .await
        .json();
    assert!(updated.skipped.is_empty());
    assert!(updated.epic.epic.held.title && updated.epic.epic.held.category);
    let reply = call(Method::PATCH, "/api/v1/epics/R-1")
        .bearer(&ana)
        .json(&serde_json::json!({
            "version": 1,
            "changes": [{"field": "title", "value": "Later"}]
        }))
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.error().code, ErrorCode::VersionConflict);
    assert_eq!(reply.error().current_version, Some(2));

    // A decision that blocks the epic's issue is in its way. An issue
    // joins one epic; moving it to the other takes a word.
    let mut blocking = filing();
    blocking.links = vec![NewLink::blocks(LinkTarget::Epic {
        repo: "dashpay/platform".parse().unwrap(),
        number: 7012,
        release: false,
        next_step: true,
    })];
    let filed: FileDecisionResponse = post("/api/v1/decisions")
        .bearer(&ana)
        .json(&file_request("keys", blocking))
        .send(app)
        .await
        .json();
    let issue = serde_json::json!({"kind": "issue", "repo": "dashpay/platform", "number": 7100});
    let joined: JoinEpicResponse = post("/api/v1/epics/R-1/items")
        .bearer(&sam)
        .json(&serde_json::json!({"version": 2, "item": issue}))
        .send(app)
        .await
        .json();
    assert_eq!(joined.epic.counts.issues, 1);
    assert_eq!(
        joined.epic.in_the_way.decisions,
        vec![filed.decision.decision.id.clone()]
    );
    // Sam's app reports what it saw of that issue on GitHub: noted, and
    // the epic's version stays. An agent's token cannot report.
    let items = serde_json::json!({
        "items": [{
            "item": issue,
            "title": "Key rotation",
            "state": "completed",
            "closedAt": "2026-12-18T12:00:00Z",
            "observedAt": "2026-12-18T12:00:00Z"
        }]
    });
    let reply = post("/api/v1/epics/observed/items")
        .bearer(&tool)
        .json(&items)
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let noted: decisions_core::api::ReportEpicItemsResponse = post("/api/v1/epics/observed/items")
        .bearer(&sam)
        .json(&items)
        .send(app)
        .await
        .json();
    assert_eq!(noted.changed.len(), 1);
    let after: EpicResponse = get("/api/v1/epics/R-1").bearer(&ana).send(app).await.json();
    assert_eq!(after.epic.epic.version, 3);
    assert_eq!(after.epic.progress.issues.done, 1);
    // The roadmap can be read for one area.
    let core: RoadmapView = get("/api/v1/roadmap?show=all&area=core")
        .bearer(&ana)
        .send(app)
        .await
        .json();
    assert!(core.categories.is_empty() && core.uncategorized.is_empty());
    // With its detail, each part says what it has done, with the title an
    // app saw; without it, no part carries one.
    let goals: RoadmapView = get("/api/v1/roadmap?show=all&detail=true")
        .bearer(&ana)
        .send(app)
        .await
        .json();
    let done: Vec<Option<String>> = goals
        .categories
        .iter()
        .filter_map(|part| part.detail.as_ref())
        .chain(goals.uncategorized_detail.as_ref())
        .flat_map(|detail| detail.done.iter().map(|entry| entry.title.clone()))
        .collect();
    assert_eq!(done, vec![Some("Key rotation".to_owned())]);
    let plain: RoadmapView = get("/api/v1/roadmap?show=all")
        .bearer(&ana)
        .send(app)
        .await
        .json();
    assert!(plain.uncategorized_detail.is_none());
    assert!(plain.categories.iter().all(|part| part.detail.is_none()));
    let reply = post("/api/v1/epics/R-2/items")
        .bearer(&tool)
        .json(&serde_json::json!({"version": 1, "item": issue}))
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let reply = post("/api/v1/epics/R-2/items")
        .bearer(&ana)
        .json(&serde_json::json!({"version": 1, "item": issue}))
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    let refusal = reply.error();
    assert_eq!(refusal.code, ErrorCode::InvalidTransition);
    assert_eq!(refusal.problems[0].field, "move");
    assert!(refusal.message.contains("already in epic R-1"));
    let moved: JoinEpicResponse = post("/api/v1/epics/R-2/items")
        .bearer(&ana)
        .json(&serde_json::json!({"version": 1, "item": issue, "move": true}))
        .send(app)
        .await
        .json();
    assert_eq!(moved.moved_from.as_ref().map(|id| id.as_str()), Some("R-1"));
    let left: EpicResponse = post("/api/v1/epics/R-2/items/remove")
        .bearer(&ana)
        .json(&serde_json::json!({"version": 2, "item": issue}))
        .send(app)
        .await
        .json();
    assert!(left.epic.epic.items.is_empty());
    assert_eq!(left.epic.epic.left_out.len(), 1);
    let reply = post("/api/v1/epics/R-2/items/remove")
        .bearer(&tool)
        .json(&serde_json::json!({"version": 3, "item": issue}))
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);

    // The roadmap: one category with both epics, open ones by title. The
    // tool may read it, and one epic.
    let roadmap: RoadmapView = get("/api/v1/roadmap").bearer(&tool).send(app).await.json();
    assert_eq!(roadmap.categories.len(), 1);
    let titles: Vec<&str> = roadmap.categories[0]
        .epics
        .iter()
        .map(|view| view.epic.title.as_str())
        .collect();
    assert_eq!(titles, ["Post-quantum identity keys", "Segwit"]);
    assert!(roadmap.uncategorized.is_empty());
    let read: EpicResponse = get("/api/v1/epics/R-1")
        .bearer(&tool)
        .send(app)
        .await
        .json();
    assert_eq!(
        read.epic
            .epic
            .observed
            .as_ref()
            .unwrap()
            .milestone
            .as_deref(),
        Some("v5.2")
    );
    assert_eq!(read.epic.in_the_way.decisions.len(), 1);

    // Ana marks hers done: it leaves the open roadmap for the closed one.
    let done: UpdateEpicResponse = call(Method::PATCH, "/api/v1/epics/R-2")
        .bearer(&ana)
        .json(&serde_json::json!({
            "version": 3,
            "changes": [{"field": "state", "value": "done"}]
        }))
        .send(app)
        .await
        .json();
    assert!(matches!(done.epic.epic.state, EpicState::Done { .. }));
    let closed: RoadmapView = get("/api/v1/roadmap?show=closed")
        .bearer(&sam)
        .send(app)
        .await
        .json();
    assert_eq!(closed.categories[0].epics.len(), 1);
    assert_eq!(closed.categories[0].epics[0].epic.id.as_str(), "R-2");

    // Removing the category refuses nothing: both epics are in none.
    let reply = call(Method::DELETE, "/api/v1/categories/pqai")
        .bearer(&tool)
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let reply = call(Method::DELETE, "/api/v1/categories/pqai")
        .bearer(&sam)
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let all: RoadmapView = get("/api/v1/roadmap?show=all")
        .bearer(&sam)
        .send(app)
        .await
        .json();
    assert!(all.categories.is_empty());
    assert_eq!(all.uncategorized.len(), 2);

    let reply = get("/api/v1/epics/R-9").bearer(&sam).send(app).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    let reply = get("/api/v1/epics/E-1").bearer(&sam).send(app).await;
    assert_eq!(reply.error().code, ErrorCode::InvalidInput);
    let reply = call(Method::PUT, "/api/v1/categories/PQAI")
        .bearer(&sam)
        .json(&pqai)
        .send(app)
        .await;
    assert_eq!(reply.error().code, ErrorCode::InvalidInput);
}

#[tokio::test]
async fn should_group_the_roadmap_over_http_and_refuse_an_agents_token() {
    use decisions_core::api::{
        ClaimGroupingResponse, CreateEpicResponse, EpicResponse, GroupingResponse, RoadmapView,
    };
    use decisions_core::roadmap::{GroupingState, Source};

    let service = service(Options::default());
    let app = &service.app;
    let sam = service.token("sam", "Sam's Mac");
    let ana = service.token("ana", "Ana's Mac");
    let tool = service.agent_token("sam", "decide on Sam's Mac");

    // Ana made one epic by hand. Nothing was grouped yet.
    let created: CreateEpicResponse = post("/api/v1/epics")
        .bearer(&ana)
        .json(&serde_json::json!({"key": "epic-http-0002", "epic": {"title": "Segwit"}}))
        .send(app)
        .await
        .json();
    assert_eq!(created.epic.epic.id.as_str(), "R-1");
    let before: RoadmapView = get("/api/v1/roadmap").bearer(&sam).send(app).await.json();
    assert_eq!(before.last_grouping, None);

    // Sam's app read two issues by people of the project and left one
    // stranger's out. The service reads nothing from GitHub: this is all
    // it knows of them.
    let claim = serde_json::json!({
        "key": "grouping-claim-0001",
        "candidates": [
            {"repo": "dashpay/platform", "number": 7100, "kind": "issue",
             "title": "Segwit: witness `commitment`", "labels": ["consensus"],
             "milestone": "v5.2", "updatedAt": "2026-12-19T12:00:00Z"},
            {"repo": "dashpay/platform", "number": 6101, "kind": "pullRequest",
             "title": "feat(wallet): backups", "updatedAt": "2026-12-18T12:00:00Z"}
        ],
        "untrustedCount": 1,
        "requestedByPerson": false
    });
    // An agent's token can take no run, whoever it belongs to.
    let reply = post("/api/v1/roadmap/grouping/claim")
        .bearer(&tool)
        .json(&claim)
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert!(reply.error().message.contains("claimGrouping"));
    let claimed: ClaimGroupingResponse = post("/api/v1/roadmap/grouping/claim")
        .bearer(&sam)
        .json(&claim)
        .send(app)
        .await
        .json();
    assert_eq!(claimed.run.as_str(), "g_1");
    assert_eq!(claimed.input.untrusted_count, 1);
    assert_eq!(claimed.input.epics.len(), 1);
    let refs: Vec<&str> = claimed
        .input
        .candidates
        .iter()
        .map(|candidate| candidate.reference.as_str())
        .collect();
    assert_eq!(refs, ["dashpay/platform#7100", "dashpay/platform#6101"]);
    // Titles reach the thread on one line with no backtick.
    assert_eq!(
        claimed.input.candidates[0].title,
        "Segwit: witness commitment"
    );

    // One at a time: Ana's computer is told who runs it, and until when.
    let reply = post("/api/v1/roadmap/grouping/claim")
        .bearer(&ana)
        .json(&claim)
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    let refusal = reply.error();
    assert_eq!(refusal.code, ErrorCode::InvalidTransition);
    assert!(
        refusal
            .message
            .starts_with("Sam's Mac is grouping the roadmap now, and holds that until "),
        "{}",
        refusal.message
    );
    let running: RoadmapView = get("/api/v1/roadmap").bearer(&ana).send(app).await.json();
    assert_eq!(
        running.last_grouping.as_ref().unwrap().state,
        GroupingState::Running
    );

    // The report: one join. Not from the tool, not from Ana's computer,
    // and not a report that names something that was never offered.
    let report = serde_json::json!({
        "report": {
            "newCategories": [],
            "newEpics": [],
            "joins": [{"epic": "R-1", "item": "dashpay/platform#7100"}],
            "categoriesSet": [],
            "leftAlone": 1,
            "notes": "The pull request fits no epic."
        },
        "thread": "thr_grouping",
        "model": "claude-fable-5-2"
    });
    for (token, status) in [
        (&tool, StatusCode::FORBIDDEN),
        (&ana, StatusCode::FORBIDDEN),
    ] {
        let reply = post("/api/v1/roadmap/grouping/g_1/complete")
            .bearer(token)
            .json(&report)
            .send(app)
            .await;
        assert_eq!(reply.status, status);
        let reply = post("/api/v1/roadmap/grouping/g_1/fail")
            .bearer(token)
            .json(&serde_json::json!({"error": "Not mine."}))
            .send(app)
            .await;
        assert_eq!(reply.status, status);
    }
    let mut odd = report.clone();
    odd["report"]["joins"][0]["item"] = serde_json::json!("dashpay/platform#9999");
    let reply = post("/api/v1/roadmap/grouping/g_1/complete")
        .bearer(&sam)
        .json(&odd)
        .send(app)
        .await;
    assert_eq!(reply.error().code, ErrorCode::InvalidInput);
    // A report with a field the schema does not have cannot be read.
    let mut more = report.clone();
    more["report"]["removals"] = serde_json::json!(["R-1"]);
    let reply = post("/api/v1/roadmap/grouping/g_1/complete")
        .bearer(&sam)
        .json(&more)
        .send(app)
        .await;
    assert_eq!(reply.error().code, ErrorCode::InvalidInput);
    let untouched: EpicResponse = get("/api/v1/epics/R-1").bearer(&sam).send(app).await.json();
    assert!(untouched.epic.epic.items.is_empty());

    let done: GroupingResponse = post("/api/v1/roadmap/grouping/g_1/complete")
        .bearer(&sam)
        .json(&report)
        .send(app)
        .await
        .json();
    let GroupingState::Done { outcome, notes, .. } = &done.grouping.state else {
        panic!("the run is not done: {:?}", done.grouping.state);
    };
    assert_eq!((outcome.joined, outcome.left_alone), (1, 1));
    assert_eq!(notes, "The pull request fits no epic.");
    let joined: EpicResponse = get("/api/v1/epics/R-1")
        .bearer(&tool)
        .send(app)
        .await
        .json();
    assert_eq!(joined.epic.epic.items.len(), 1);
    assert_eq!(joined.epic.epic.items[0].by, Source::Machine);
    assert_eq!(joined.epic.epic.title, "Segwit");

    // Everyone reads what it did, the tool too. The next one by itself is
    // twenty hours away.
    let after: RoadmapView = get("/api/v1/roadmap").bearer(&tool).send(app).await.json();
    let last = after.last_grouping.unwrap();
    assert_eq!(last.started_by.as_str(), "sam");
    assert_eq!(last.computer, "Sam's Mac");
    assert!(last.next_allowed_at.is_some() && last.next_by_person_at.is_some());
    // A new claim, so with a key of its own.
    let mut next_claim = claim.clone();
    next_claim["key"] = "grouping-claim-0002".into();
    let reply = post("/api/v1/roadmap/grouping/claim")
        .bearer(&sam)
        .json(&next_claim)
        .send(app)
        .await;
    let refusal = reply.error();
    assert_eq!(refusal.code, ErrorCode::InvalidTransition);
    assert!(
        refusal
            .message
            .starts_with("The roadmap was last grouped at "),
        "{}",
        refusal.message
    );
    let reply = post("/api/v1/roadmap/grouping/g_1/fail")
        .bearer(&sam)
        .json(&serde_json::json!({"error": "Too late."}))
        .send(app)
        .await;
    assert_eq!(reply.error().code, ErrorCode::InvalidTransition);
    let reply = post("/api/v1/roadmap/grouping/g_9/fail")
        .bearer(&sam)
        .json(&serde_json::json!({"error": "No such run."}))
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    // The run and the issues an app reported are in the export.
    let export: decisions_core::api::ExportResponse =
        get("/api/v1/export").bearer(&sam).send(app).await.json();
    assert_eq!(export.grouping_runs.len(), 1);
    assert_eq!(export.grouping_runs[0].input, claimed.input);
    assert!(export.epic_imports.is_empty());
}

#[tokio::test]
async fn should_keep_a_meeting_for_its_owner_alone_over_http() {
    use decisions_core::api::{ConfirmMeetingDraftResponse, FileMeetingResponse, MeetingResponse};

    let service = service(Options::default());
    let app = &service.app;
    let sam = service.token("sam", "Sam's Mac");
    let ana = service.token("ana", "Ana's Mac");
    let tool = service.agent_token("sam", "decide on Sam's Mac");

    let meeting = serde_json::json!({
        "key": "meeting-http-001",
        "meeting": {
            "title": "Platform standup",
            "heldAt": "2026-12-18T10:00:00Z",
            "source": "pasted",
            "notes": "",
            "skipped": 0,
            "drafts": [{
                "proposal": {
                    "kind": "question",
                    "text": "Do we ship the light client in 5.2?",
                    "detail": "",
                    "who": {"kind": "person", "login": "ana"},
                    "whoNamed": "Ana",
                    "due": null,
                    "options": ["Yes", "No"],
                    "project": null
                },
                "quote": "We should ask Ana whether the light client ships.",
                "saidBy": "Sam"
            }]
        }
    });
    // An agent's token can neither hand a meeting in nor read one.
    let reply = post("/api/v1/meetings")
        .bearer(&tool)
        .json(&meeting)
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let reply = get("/api/v1/meetings").bearer(&tool).send(app).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);

    let filed: FileMeetingResponse = post("/api/v1/meetings")
        .bearer(&sam)
        .json(&meeting)
        .send(app)
        .await
        .json();
    let id = filed.meeting.meeting.id.clone();
    assert_eq!(id.as_str(), "M-1");
    assert_eq!(filed.meeting.new_drafts, 1);

    // Ana cannot learn that it exists.
    let reply = get("/api/v1/meetings/M-1").bearer(&ana).send(app).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    let theirs: Page<decisions_core::api::MeetingView> = get("/api/v1/meetings?show=all")
        .bearer(&ana)
        .send(app)
        .await
        .json();
    assert!(theirs.items.is_empty());

    // Sam edits the draft, then confirms it as a question to Ana.
    let edited: MeetingResponse = call(Method::PUT, "/api/v1/meetings/M-1/drafts/d1")
        .bearer(&sam)
        .json(&serde_json::json!({
            "expectedVersion": 1,
            "proposal": {
                "kind": "question",
                "text": "Does the light client ship in 5.2?",
                "detail": "The release notes need it.",
                "who": {"kind": "person", "login": "ana"},
                "whoNamed": "Ana",
                "due": null,
                "options": ["Yes", "No"],
                "project": null
            }
        }))
        .send(app)
        .await
        .json();
    assert_eq!(edited.meeting.meeting.version, 2);
    let confirmed: ConfirmMeetingDraftResponse = post("/api/v1/meetings/M-1/drafts/d1/confirm")
        .bearer(&sam)
        .json(&serde_json::json!({"expectedVersion": 2}))
        .send(app)
        .await
        .json();
    assert_eq!(confirmed.record.id(), "Q-1");
    assert_eq!(confirmed.meeting.new_drafts, 0);
    assert_eq!(confirmed.meeting.meeting.drafts[0].content, None);
    let question: decisions_core::api::QuestionResponse = get("/api/v1/questions/Q-1")
        .bearer(&ana)
        .send(app)
        .await
        .json();
    assert_eq!(
        question.question.question.question,
        "Does the light client ship in 5.2?"
    );
    assert_eq!(question.question.question.asked_by.as_str(), "sam");

    // A settled draft cannot be thrown away.
    let reply = post("/api/v1/meetings/M-1/drafts/d1/discard")
        .bearer(&sam)
        .json(&serde_json::json!({"expectedVersion": 3}))
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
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

    // An epic made by hand is a filing too: it counts against the same
    // limit, and a refused one makes nothing.
    let reply = post("/api/v1/epics")
        .bearer(&ana)
        .json(&serde_json::json!({"key": "epic-limit-0001", "epic": {"title": "Segwit"}}))
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(reply.error().code, ErrorCode::RateLimited);
    let roadmap: decisions_core::api::RoadmapView =
        get("/api/v1/roadmap").bearer(&ana).send(app).await.json();
    assert!(roadmap.uncategorized.is_empty());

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

#[tokio::test]
async fn should_ask_whats_left_from_the_web_page_and_let_only_the_askers_computer_answer() {
    use decisions_core::api::{
        AskRoadmapRunResponse, ClaimRoadmapRunResponse, RoadmapRunResponse, RoadmapRunsResponse,
    };
    use decisions_core::roadmap::runs::{RunInput, RunStateKind};

    let github = FakeGithub::signing_in("sam");
    let service = service_with_signin(&github, Options::default());
    let app = &service.app;
    let mac = service.token("sam", "Sam's Mac Studio");
    let ana = service.token("ana", "Ana's Mac");
    let tool = service.agent_token("sam", "decide on Sam's Mac");
    let _: serde_json::Value = post("/api/v1/epics")
        .bearer(&mac)
        .json(&serde_json::json!({"key": "epic-http-left", "epic": {
            "title": "Post-quantum keys", "project": "dashpay/platform"
        }}))
        .send(app)
        .await
        .json();
    let asking = serde_json::json!({"kind": "whatsLeft", "scope": {"kind": "epic", "epic": "R-1"}});

    // An agent's token reads, and never asks.
    let reply = post("/api/v1/roadmap/runs")
        .bearer(&tool)
        .json(&asking)
        .send(app)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert!(reply.error().message.contains("askRoadmapRun"));

    // Sam asks from the web page.
    let session = sign_in(app).await;
    let asked: AskRoadmapRunResponse = post("/api/v1/roadmap/runs")
        .session(&session)
        .origin(ORIGIN)
        .json(&asking)
        .send(app)
        .await
        .json();
    assert!(!asked.already);
    assert_eq!(asked.run.id.as_str(), "run_1");
    assert_eq!(asked.run.state.kind(), RunStateKind::Asked);

    // What waits for Sam's computers, read the way the runner reads it.
    let waiting: RoadmapRunsResponse = get("/api/v1/roadmap/runs?waiting=true")
        .bearer(&mac)
        .send(app)
        .await
        .json();
    assert_eq!(waiting.scopes.len(), 1);
    let none: RoadmapRunsResponse = get("/api/v1/roadmap/runs?waiting=true")
        .bearer(&ana)
        .send(app)
        .await
        .json();
    assert!(none.scopes.is_empty());

    // Not Ana's computer, not the tool: Sam's own.
    let claim = serde_json::json!({"key": "whats-left-claim-1"});
    for (token, status) in [
        (&ana, StatusCode::FORBIDDEN),
        (&tool, StatusCode::FORBIDDEN),
    ] {
        let reply = post("/api/v1/roadmap/runs/run_1/claim")
            .bearer(token)
            .json(&claim)
            .send(app)
            .await;
        assert_eq!(reply.status, status, "{}", reply.text());
    }
    let claimed: ClaimRoadmapRunResponse = post("/api/v1/roadmap/runs/run_1/claim")
        .bearer(&mac)
        .json(&claim)
        .send(app)
        .await
        .json();
    let RunInput::WhatsLeft(input) = &claimed.input else {
        panic!("not a \"What's left?\" input");
    };
    assert_eq!(input.epics[0].title, "Post-quantum keys");
    assert_eq!(claimed.run.computer.as_deref(), Some("Sam's Mac Studio"));

    let report = serde_json::json!({
        "report": {
            "kind": "whatsLeft",
            "summary": "Nothing is done yet.",
            "done": [],
            "left": [{"epic": "R-1", "text": "Write it.", "next": "build", "waitsOn": "", "refs": []}],
            "notListed": [],
            "commits": [{"repository": "dashpay/platform", "sha": "0123456789abcdef0123456789abcdef01234567"}]
        },
        "thread": "thr_left",
        "model": "claude-opus-5-5"
    });
    let mut odd = report.clone();
    odd["report"]["shell"] = serde_json::json!("rm -rf");
    let reply = post("/api/v1/roadmap/runs/run_1/complete")
        .bearer(&mac)
        .json(&odd)
        .send(app)
        .await;
    assert_eq!(reply.error().code, ErrorCode::InvalidInput);
    let done: RoadmapRunResponse = post("/api/v1/roadmap/runs/run_1/complete")
        .bearer(&mac)
        .json(&report)
        .send(app)
        .await
        .json();
    assert_eq!(done.run.state.kind(), RunStateKind::Done);
    // Anyone signed in reads the answer, an agent's token too.
    let read: RoadmapRunsResponse = get("/api/v1/roadmap/runs?epic=R-1")
        .bearer(&tool)
        .send(app)
        .await
        .json();
    assert_eq!(read.scopes[0].latest.state.kind(), RunStateKind::Done);
    let one: RoadmapRunResponse = get("/api/v1/roadmap/runs/run_1")
        .bearer(&ana)
        .send(app)
        .await
        .json();
    assert_eq!(one.run, done.run);
}
