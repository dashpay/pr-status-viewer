//! Restricted decisions over HTTP: who is shown one, and what a program
//! from before there were any is answered.

mod common;

use axum::http::StatusCode;
use common::*;
use decisions_core::Visibility;
use decisions_core::api::{DecisionView, ErrorCode, FileDecisionResponse, Page};
use decisions_service::app::Options;
use pretty_assertions::assert_eq;

fn secret() -> decisions_core::NewDecision {
    let mut filing = filing();
    filing.visibility = Visibility::Restricted;
    filing
}

async fn listed(service: &Fixture, call: Call) -> Vec<String> {
    let page: Page<DecisionView> = call.send(&service.app).await.json();
    page.items
        .iter()
        .map(|view| view.decision.id.to_string())
        .collect()
}

#[tokio::test]
async fn should_show_a_restricted_decision_to_its_readers_alone() {
    let service = service(Options::default());
    let ana = service.token("ana", "Ana's Mac");
    let bob = service.token("bob", "Bob's Mac");
    let filed: FileDecisionResponse = post("/api/v1/decisions")
        .bearer(&ana)
        .types()
        .json(&file_request("secret", secret()))
        .send(&service.app)
        .await
        .json();
    assert_eq!(filed.decision.decision.id.as_str(), "S-1");

    let list = || get("/api/v1/decisions");
    assert_eq!(listed(&service, list().bearer(&ana).types()).await, ["S-1"]);
    assert!(
        listed(&service, list().bearer(&bob).types())
            .await
            .is_empty()
    );
    let hidden = get("/api/v1/decisions/S-1")
        .bearer(&bob)
        .types()
        .send(&service.app)
        .await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND);
    assert_eq!(hidden.error().code, ErrorCode::NotFound);

    // An admin says bob is a DCG team member. His next call shows it.
    service
        .state
        .register()
        .operator_add_person(
            &login("bob"),
            false,
            decisions_register::Marks {
                dcg: Some(true),
                ..Default::default()
            },
            chrono::Utc::now(),
        )
        .unwrap();
    assert_eq!(listed(&service, list().bearer(&bob).types()).await, ["S-1"]);
}

#[tokio::test]
async fn should_answer_a_program_from_before_there_were_any_as_if_there_were_none() {
    let service = service(Options::default());
    let ana = service.token("ana", "Ana's Mac");
    post("/api/v1/decisions")
        .bearer(&ana)
        .types()
        .json(&file_request("secret", secret()))
        .send(&service.app)
        .await;
    post("/api/v1/decisions")
        .bearer(&ana)
        .json(&file_request("open", filing()))
        .send(&service.app)
        .await;
    // It could not read a list with an id it does not know, not even its
    // own person's.
    let old = get("/api/v1/decisions").bearer(&ana);
    assert_eq!(listed(&service, old).await, ["D-2"]);
    let refused = post("/api/v1/decisions")
        .bearer(&ana)
        .json(&file_request("from-an-old-one", secret()))
        .send(&service.app)
        .await;
    assert_eq!(refused.error().code, ErrorCode::NotAllowed);
}
