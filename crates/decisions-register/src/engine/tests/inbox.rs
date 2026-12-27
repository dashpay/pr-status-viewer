//! The inbox: drafts a sweeper found.

use decisions_core::api::{
    ConfirmDraftRequest, DismissDraftRequest, DraftFilter, ErrorCode, FileDraftRequest,
    FileDraftResponse, ListDraftsQuery,
};
use decisions_core::inbox::DraftState;
use decisions_core::status::Status;
use pretty_assertions::assert_eq;

use super::refused;
use crate::testing::*;
use crate::{Caller, Register};

fn draft_request(name: &str, filing: decisions_core::NewDecision) -> FileDraftRequest {
    FileDraftRequest {
        key: key(&format!("sweep-{name}-0000")),
        filing,
        source_thread: thread("t-swept"),
        quote: "Should we keep the old name? I can go either way.".to_owned(),
    }
}

fn draft(register: &Register, who: &Caller, name: &str) -> FileDraftResponse {
    register
        .file_draft(who, draft_request(name, filing()), at(0))
        .unwrap()
}

fn new_drafts(register: &Register, who: &Caller) -> Vec<String> {
    register
        .list_drafts(who, ListDraftsQuery::default())
        .unwrap()
        .items
        .into_iter()
        .map(|draft| draft.id.to_string())
        .collect()
}

#[test]
fn should_file_a_draft_once_however_often_the_sweep_runs() {
    let register = team();
    let first = draft(&register, &mac("ana"), "one");
    assert!(!first.already_existed);
    assert_eq!(first.draft.id.as_str(), "i_1");
    assert_eq!(first.draft.owner, login("ana"));
    assert_eq!(first.draft.state, DraftState::New);
    let again = draft(&register, &mac("ana"), "one");
    assert!(again.already_existed);
    assert_eq!(again.draft, first.draft);
    assert_eq!(new_drafts(&register, &mac("ana")), vec!["i_1"]);
    // A key that filed a draft does not file a decision, and the reverse.
    refused(
        register.file_decision(
            &mac("ana"),
            decisions_core::api::FileDecisionRequest {
                key: key("sweep-one-0000"),
                filing: filing(),
                thread: None,
                moved: None,
            },
            at(1),
        ),
        ErrorCode::InvalidInput,
    );
    file(&register, &mac("ana"), "filed", filing(), 1);
    let mut clash = draft_request("x", filing());
    clash.key = key("key-filed-0000");
    refused(
        register.file_draft(&mac("ana"), clash, at(2)),
        ErrorCode::InvalidInput,
    );
    // A draft needs a quote and a question, and nothing else yet.
    let mut empty = draft_request("two", filing());
    empty.quote = " ".to_owned();
    empty.filing.question = String::new();
    empty.filing.options.clear();
    let error = refused(
        register.file_draft(&mac("ana"), empty, at(3)),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems.len(), 2);
}

#[test]
fn should_keep_a_draft_of_a_restricted_decision_out_of_the_team_register() {
    let register = team();
    let error = refused(
        register.file_draft(
            &mac("ana"),
            draft_request("secret", restricted_filing()),
            at(0),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "filing.visibility");
    assert!(new_drafts(&register, &mac("ana")).is_empty());

    let on_the_mac = local();
    refused(
        on_the_mac.file_draft(&mac("sam"), draft_request("team", filing()), at(0)),
        ErrorCode::InvalidInput,
    );
    let kept = on_the_mac
        .file_draft(
            &mac("sam"),
            draft_request("secret", restricted_filing()),
            at(0),
        )
        .unwrap();
    assert_eq!(kept.draft.id.as_str(), "li_1");
}

#[test]
fn should_show_each_person_only_their_own_drafts() {
    let register = team();
    let hers = draft(&register, &mac("ana"), "hers");
    assert!(new_drafts(&register, &mac("bob")).is_empty());
    assert!(new_drafts(&register, &person("sam").with_admin()).is_empty());
    // Another person's draft is as good as not there.
    refused(
        register.confirm_draft(
            &mac("bob"),
            &hers.draft.id,
            ConfirmDraftRequest { filing: None },
            at(1),
        ),
        ErrorCode::NotFound,
    );
    refused(
        register.dismiss_draft(
            &mac("bob"),
            &hers.draft.id,
            DismissDraftRequest {
                reason: "Not mine.".to_owned(),
            },
            at(1),
        ),
        ErrorCode::NotFound,
    );
    assert_eq!(new_drafts(&register, &mac("ana")), vec!["i_1"]);
}

#[test]
fn should_confirm_a_draft_into_a_decision() {
    let register = team();
    let found = draft(&register, &mac("ana"), "one");
    let confirmed = register
        .confirm_draft(
            &person("ana"),
            &found.draft.id,
            ConfirmDraftRequest { filing: None },
            at(5),
        )
        .unwrap();
    let decision = &confirmed.decision.decision;
    assert_eq!(decision.id.as_str(), "D-1");
    // It goes straight to its decider, as every filing does.
    assert_eq!(decision.status, Status::NeedsYou);
    // Filed by the person, for the thread it was found in.
    assert_eq!(decision.filed_by.login, login("ana"));
    assert_eq!(decision.filed_by.thread, Some(thread("t-swept")));
    assert_eq!(
        confirmed.draft.state,
        DraftState::Confirmed {
            decision: decision.id.clone(),
            at: at(5),
        }
    );
    assert!(new_drafts(&register, &mac("ana")).is_empty());
    let confirmed_list = register
        .list_drafts(
            &mac("ana"),
            ListDraftsQuery {
                state: Some(DraftFilter::Confirmed),
                ..ListDraftsQuery::default()
            },
        )
        .unwrap();
    assert_eq!(confirmed_list.items.len(), 1);
    // It cannot be confirmed or dismissed a second time.
    refused(
        register.confirm_draft(
            &person("ana"),
            &found.draft.id,
            ConfirmDraftRequest { filing: None },
            at(6),
        ),
        ErrorCode::InvalidTransition,
    );
    refused(
        register.dismiss_draft(
            &person("ana"),
            &found.draft.id,
            DismissDraftRequest {
                reason: "Too late.".to_owned(),
            },
            at(6),
        ),
        ErrorCode::InvalidTransition,
    );
}

#[test]
fn should_keep_a_draft_whose_filing_is_refused_and_take_the_completed_one() {
    let register = team();
    let mut incomplete = filing();
    incomplete.options.truncate(1);
    let found = register
        .file_draft(&mac("ana"), draft_request("half", incomplete), at(0))
        .unwrap();
    let error = refused(
        register.confirm_draft(
            &person("ana"),
            &found.draft.id,
            ConfirmDraftRequest { filing: None },
            at(1),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "options");
    assert_eq!(new_drafts(&register, &mac("ana")), vec!["i_1"]);
    assert!(
        register
            .list_decisions(&person("sam"), Default::default(), at(2))
            .unwrap()
            .items
            .is_empty()
    );
    // The person completes it.
    let mut completed = filing();
    completed.question = "Should the old name stay?".to_owned();
    let confirmed = register
        .confirm_draft(
            &person("ana"),
            &found.draft.id,
            ConfirmDraftRequest {
                filing: Some(completed),
            },
            at(3),
        )
        .unwrap();
    assert_eq!(
        confirmed.decision.decision.question,
        "Should the old name stay?"
    );
}

#[test]
fn should_dismiss_a_draft_with_its_reason_kept() {
    let register = team();
    let found = draft(&register, &mac("ana"), "one");
    refused(
        register.dismiss_draft(
            &person("ana"),
            &found.draft.id,
            DismissDraftRequest {
                reason: "  ".to_owned(),
            },
            at(1),
        ),
        ErrorCode::InvalidInput,
    );
    let dismissed = register
        .dismiss_draft(
            &person("ana"),
            &found.draft.id,
            DismissDraftRequest {
                reason: " The thread can choose a name itself. ".to_owned(),
            },
            at(2),
        )
        .unwrap();
    assert_eq!(
        dismissed.draft.state,
        DraftState::Dismissed {
            reason: "The thread can choose a name itself.".to_owned(),
            at: at(2),
        }
    );
    // A sweeper reads the dismissed ones as guidance.
    let guidance = register
        .list_drafts(
            &mac("ana"),
            ListDraftsQuery {
                state: Some(DraftFilter::Dismissed),
                ..ListDraftsQuery::default()
            },
        )
        .unwrap();
    assert_eq!(guidance.items, vec![dismissed.draft]);
}

#[test]
fn should_page_drafts_newest_first() {
    let register = team();
    for name in ["one", "two", "three", "four", "five"] {
        draft(&register, &mac("ana"), name);
    }
    let mut seen = Vec::new();
    let mut cursor = None;
    loop {
        let page = register
            .list_drafts(
                &mac("ana"),
                ListDraftsQuery {
                    state: None,
                    cursor,
                    limit: Some(2),
                },
            )
            .unwrap();
        assert!(page.items.len() <= 2);
        seen.extend(page.items.iter().map(|draft| draft.id.to_string()));
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(seen, vec!["i_5", "i_4", "i_3", "i_2", "i_1"]);
}
