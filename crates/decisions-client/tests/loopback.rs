//! The real transport, against servers on this computer's loopback
//! address only: the decisions service itself, and small stand-ins that
//! misbehave. Nothing here leaves the machine.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::http::{StatusCode, header};
use axum::routing::get;
use chrono::Utc;
use decisions_client::{ClientError, ServiceAddress, ServiceClient, StreamEvent};
use decisions_core::StoreKind;
use decisions_core::api::{
    ChangeEvent, DeviceKind, DeviceToken, Empty, FileDecisionRequest, RecordOutcomeRequest,
};
use decisions_core::decision::{DecisionOption, OptionEffort, OptionSource, Visibility};
use decisions_core::filing::NewDecision;
use decisions_core::outcome::Answer;
use decisions_core::port;
use decisions_register::{Register, SqliteStore};
use decisions_service::app::{self, AppState, Options};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

/// Serves `router` on a free loopback port. Answers with its address and
/// the task that serves it.
async fn serve(router: Router) -> (ServiceAddress, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let address = ServiceAddress::parse(&format!("http://127.0.0.1:{port}")).unwrap();
    (address, task)
}

fn option(id: &str) -> DecisionOption {
    DecisionOption {
        id: id.parse().unwrap(),
        title: format!("Option {id}"),
        what_it_means: format!("What {id} means."),
        pros: vec![format!("Pro of {id}.")],
        cons: vec![format!("Con of {id}.")],
        what_happens_next: format!("Next for {id}."),
        effort: OptionEffort::Small,
        can_be_undone: true,
        source: OptionSource::Filer,
    }
}

fn filing() -> NewDecision {
    NewDecision {
        question: "Which host should the service run on?".to_owned(),
        why_it_matters: "It sets who can reach the register.".to_owned(),
        decider: Some("sam".parse().unwrap()),
        project: None,
        area: None,
        cannot_be_undone: false,
        grading_depth: Default::default(),
        options: vec![option("A"), option("B")],
        author_pick: None,
        links: Vec::new(),
        linked_decisions: Vec::new(),
        read_at: Vec::new(),
        due_at: None,
        visibility: Visibility::Team,
    }
}

/// The decisions service in memory, with `sam` on its list.
fn service() -> Arc<AppState> {
    let register = Register::new(SqliteStore::in_memory().unwrap(), StoreKind::Service).unwrap();
    register
        .operator_add_person(
            &"sam".parse().unwrap(),
            false,
            decisions_register::Marks::default(),
            Utc::now(),
        )
        .unwrap();
    Arc::new(AppState::new(register, Options::default()))
}

fn token(state: &AppState, kind: DeviceKind) -> DeviceToken {
    state
        .register()
        .operator_create_device(&"sam".parse().unwrap(), "test", kind, Utc::now())
        .unwrap()
        .token
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn should_call_the_real_service_and_follow_its_stream() {
    let state = service();
    let (address, server) = serve(app::router(state.clone())).await;
    let client = ServiceClient::new(address.clone(), token(&state, DeviceKind::Agent)).unwrap();

    // The public call, and one that needs the token.
    let health = client.call::<port::Health>(&(), &Empty {}).await.unwrap();
    assert!(health.ok);
    let me = client.call::<port::WhoAmI>(&(), &Empty {}).await.unwrap();
    assert_eq!(me.login.as_str(), "sam");
    assert_eq!(me.device.unwrap().kind, DeviceKind::Agent);

    // The stream is open before anything is filed, so the filing shows.
    let mut changes = client.changes(None);
    let first = tokio::time::timeout(Duration::from_secs(10), changes.next())
        .await
        .unwrap();
    assert_eq!(first, Some(StreamEvent::Connected));
    tokio::time::sleep(Duration::from_millis(100)).await;
    let filed = client
        .call::<port::FileDecision>(
            &(),
            &FileDecisionRequest {
                key: "key-loopback-0001".parse().unwrap(),
                filing: filing(),
                thread: None,
                moved: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(filed.decision.decision.id.as_str(), "D-1");
    let change = tokio::time::timeout(Duration::from_secs(10), changes.next())
        .await
        .unwrap();
    assert!(
        matches!(
            &change,
            Some(StreamEvent::Change(ChangeEvent::Decision { decision, .. }))
                if decision.as_str() == "D-1"
        ),
        "{change:?}"
    );

    // The service's own refusal comes back as it was given: an agent
    // answers no decision that other people read.
    let refused = client
        .call::<port::RecordOutcome>(
            &filed.decision.decision.id,
            &RecordOutcomeRequest {
                expected_version: filed.decision.decision.version,
                answer: Answer::option("A".parse().unwrap()),
                note: None,
                person_said: None,
                thread: None,
                trusted_grading: false,
            },
        )
        .await
        .unwrap_err();
    assert!(
        matches!(&refused, ClientError::Api(error)
            if error.message.starts_with("An agent can record an answer only on a local decision")),
        "{refused:?}"
    );

    // A token the service does not know.
    let stranger = ServiceClient::new(
        address.clone(),
        DeviceToken::new("dcs_a-token-the-service-never-made-0000000000".to_owned()),
    )
    .unwrap();
    assert_eq!(
        stranger
            .call::<port::WhoAmI>(&(), &Empty {})
            .await
            .unwrap_err(),
        ClientError::Unauthorized
    );
    let mut refused_stream = stranger.changes(None);
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(10), refused_stream.next())
            .await
            .unwrap(),
        Some(StreamEvent::Lost(ClientError::Unauthorized))
    );

    // The service goes away: no answer, which is not a refusal.
    drop(changes);
    server.abort();
    let _ = server.await;
    let gone = client
        .call::<port::WhoAmI>(&(), &Empty {})
        .await
        .unwrap_err();
    assert!(matches!(gone, ClientError::Unreachable(_)), "{gone:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn should_never_follow_a_redirect_with_the_token() {
    // A second server that must never be asked.
    let hits = Arc::new(AtomicUsize::new(0));
    let counted = hits.clone();
    let (elsewhere, _other) = serve(Router::new().fallback(move || {
        let counted = counted.clone();
        async move {
            counted.fetch_add(1, Ordering::SeqCst);
            "{}"
        }
    }))
    .await;
    let location = elsewhere.join("/api/v1/me");
    let (address, _server) = serve(Router::new().route(
        "/api/v1/me",
        get(move || {
            let location = location.clone();
            async move { (StatusCode::FOUND, [(header::LOCATION, location)]) }
        }),
    ))
    .await;
    let client =
        ServiceClient::new(address, DeviceToken::new("dcs_secret-token".to_owned())).unwrap();
    let error = client
        .call::<port::WhoAmI>(&(), &Empty {})
        .await
        .unwrap_err();
    assert!(
        matches!(&error, ClientError::Failed(text) if text.contains("redirect")),
        "{error:?}"
    );
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn should_cut_off_an_answer_that_is_too_large() {
    let (address, _server) = serve(Router::new().route(
        "/api/v1/me",
        get(|| async { "x".repeat(decisions_client::transport::MAX_BODY + 1) }),
    ))
    .await;
    let client =
        ServiceClient::new(address, DeviceToken::new("dcs_secret-token".to_owned())).unwrap();
    let error = client
        .call::<port::WhoAmI>(&(), &Empty {})
        .await
        .unwrap_err();
    assert_eq!(
        error,
        ClientError::Failed("the answer is too large".to_owned())
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn should_call_a_port_nothing_listens_on_unreachable() {
    // A port that was free a moment ago, and is closed again.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let address = ServiceAddress::parse(&format!("http://127.0.0.1:{port}")).unwrap();
    let client =
        ServiceClient::new(address, DeviceToken::new("dcs_secret-token".to_owned())).unwrap();
    let error = client
        .call::<port::WhoAmI>(&(), &Empty {})
        .await
        .unwrap_err();
    assert!(matches!(error, ClientError::Unreachable(_)), "{error:?}");
    // And the error says nothing of the token.
    assert!(!format!("{error:?} {error}").contains("secret-token"));
}
