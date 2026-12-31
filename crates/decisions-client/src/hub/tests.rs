//! Tests of the hub, against the real service run in process and a real
//! local register, in memory or in a temporary file.

use std::time::Duration;

use chrono::Utc;
use decisions_core::api::{
    AddCommentRequest, AddOptionRequest, ApiError, ChangeEvent, ChangeKind, ChangeTypeRequest,
    ClaimRequest, CompleteJobRequest, DecisionView, DeviceKind, DeviceToken, DraftFilter,
    ErrorCode, FileDecisionRequest, FileDraftRequest, FindDecisionsQuery, ListDecisionsQuery,
    ListDraftsQuery, ListEventsQuery, ListJobsQuery, ListOrder, NotADecisionRequest,
    RecordOutcomeRequest, RegradeRequest, ReplaceRequest, ReportPullRequestsRequest, StatusFilter,
    UpdateDecisionRequest, WithdrawRequest,
};
use decisions_core::decision::Visibility;
use decisions_core::edit::FieldChange;
use decisions_core::filing::NewDecision;
use decisions_core::grading::GradingDepth;
use decisions_core::ids::{DecisionId, DeviceId, StoreKind};
use decisions_core::link::{LinkTarget, NewLink, PullRequestState};
use decisions_core::moving::{StaysBehind, service_filing, team_filing};
use decisions_core::outcome::Answer;
use decisions_core::port::Method;
use decisions_core::status::{Status, StatusKind};
use decisions_core::{Level, ReadAt};
use pretty_assertions::assert_eq;

use super::team::move_key;
use super::*;
use crate::fake::FakeTransport;
use crate::fixtures::{
    asking, at, filing_for, kept_local, key, login, option, option_id, report_for, thread,
};
use crate::testing::{self, TestService};
use crate::transport::{HttpRequest, HttpResponse};

/// A hub for `who` on their own computer: signed in to `service` with a
/// token of `kind`, with a local register in memory.
fn hub_of(service: &TestService, who: &str, kind: DeviceKind) -> Hub {
    let token = service.token(who, "this computer", kind);
    let local = LocalRegister::in_memory(login(who), kind).unwrap();
    Hub::new(
        Service::Ready(service.client(&token)),
        Some(local),
        Outbox::in_memory().unwrap(),
        login(who),
    )
}

fn local_of(hub: &Hub) -> &LocalRegister {
    hub.inner.local.as_ref().unwrap()
}

fn file_request(name: &str, filing: NewDecision) -> FileDecisionRequest {
    FileDecisionRequest {
        key: key(name),
        filing,
        thread: Some(thread("t-filer")),
        moved: None,
    }
}

async fn file(hub: &Hub, name: &str, filing: NewDecision) -> DecisionView {
    match hub.file(file_request(name, filing)).await.unwrap() {
        Filed::Done(filed) => filed.decision,
        Filed::Queued { key } => panic!("{key} was queued"),
    }
}

/// Files a decision and has it graded. It waits for its decider either
/// way; the grading is what the tests that use this look at.
async fn waiting(
    service: &TestService,
    hub: &Hub,
    name: &str,
    filing: NewDecision,
) -> DecisionView {
    let filed = file(hub, name, filing).await;
    let id = &filed.decision.id;
    let who = hub.login().as_str();
    match id.store() {
        StoreKind::Service => service.grade(id, who, Utc::now()),
        StoreKind::Local => testing::grade(local_of(hub).register(), id, who, Utc::now()),
    }
}

fn blocking_pull_requests(count: u64) -> Vec<NewLink> {
    (1..=count)
        .map(|number| {
            NewLink::blocks(LinkTarget::pull_request(
                "dashpay/platform".parse().unwrap(),
                number,
            ))
        })
        .collect()
}

fn ids(views: &[DecisionView]) -> Vec<&str> {
    views.iter().map(|view| view.decision.id.as_str()).collect()
}

fn api(error: HubError) -> ApiError {
    match error {
        HubError::Api(error) => error,
        other => panic!("expected a refusal by a register, got {other:?}"),
    }
}

fn unavailable(error: HubError) -> Unavailable {
    match error {
        HubError::Unavailable(unavailable) => unavailable,
        other => panic!("expected the service to be unavailable, got {other:?}"),
    }
}

// ----------------------------------------------------------------------
// What the app builds on.

/// The app calls the hub from commands that run on any thread: every
/// future the hub hands out has to be `Send`.
#[allow(dead_code)]
fn should_hand_out_futures_that_can_move_between_threads(hub: &Hub) {
    fn sendable<T: Send>(_: T) {}
    fn shareable<T: Send + Sync>(_: &T) {}
    shareable(hub);
    let id = DecisionId::service(1);
    sendable(hub.who_am_i());
    sendable(hub.check_connection());
    sendable(hub.needs_me());
    sendable(hub.list(ListDecisionsQuery::default()));
    sendable(hub.events(ListEventsQuery::default()));
    sendable(hub.inbox(ListDraftsQuery::default()));
    sendable(hub.find(FindDecisionsQuery::default()));
    sendable(hub.read(&id));
    sendable(hub.file(file_request("x", filing_for("sam"))));
    sendable(hub.move_to_team(&id, 1, Visibility::Team));
    sendable(hub.move_to_team_by_agent(&id, 1, as_agent()));
    sendable(hub.preview_move(&id, Visibility::Team));
    sendable(hub.list_jobs(true));
    sendable(hub.list_actions(true));
    sendable(hub.flush());
    sendable(hub.tick_local());
    sendable(hub.changes());
    sendable(hub.report_pull_requests(ReportPullRequestsRequest {
        pull_requests: Vec::new(),
    }));
}

#[cfg(unix)]
#[tokio::test]
async fn should_open_from_its_folder_with_files_only_their_owner_can_read() {
    use std::os::unix::fs::PermissionsExt;

    use crate::paths::DataDir;
    let folder = tempfile::tempdir().unwrap();
    let dir = DataDir::in_config(folder.path());
    let mode =
        |path: std::path::PathBuf| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let setup = |address: Option<&str>, token: Option<&str>, with_local: bool| HubSetup {
        address: address.map(|address| ServiceAddress::parse(address).unwrap()),
        token: token.map(|token| DeviceToken::new(token.to_owned())),
        login: login("sam"),
        kind: DeviceKind::Person,
        with_local,
    };

    // No address: this computer only.
    let hub = Hub::open(&dir, setup(None, None, true)).unwrap();
    assert_eq!(hub.connection_state(), ConnectionState::NotSetUp);
    assert!(hub.has_local());
    assert_eq!(hub.address(), None);
    assert_eq!(mode(dir.dir().to_path_buf()), 0o700);
    assert_eq!(mode(dir.local_register()), 0o600);
    assert_eq!(mode(dir.outbox()), 0o600);
    let filed = file(&hub, "local", kept_local(filing_for("sam"))).await;
    assert_eq!(filed.decision.id, DecisionId::local(1));
    drop(hub);

    // An address and no token: signed out. What was filed is still there.
    let hub = Hub::open(
        &dir,
        setup(Some("https://decisions.example.org"), None, true),
    )
    .unwrap();
    assert_eq!(hub.connection_state(), ConnectionState::SignedOut);
    assert_eq!(
        hub.read(&filed.decision.id)
            .await
            .unwrap()
            .decision
            .decision
            .id,
        filed.decision.id
    );
    drop(hub);

    // An address and a token: a client is made. Making it opens nothing.
    let hub = Hub::open(
        &dir,
        setup(
            Some("https://decisions.example.org"),
            Some("dcs_secret-token"),
            true,
        ),
    )
    .unwrap();
    assert_eq!(hub.connection_state(), ConnectionState::Connected);
    assert_eq!(
        hub.address().unwrap().as_str(),
        "https://decisions.example.org"
    );
    assert!(!format!("{hub:?}").contains("secret-token"));
    drop(hub);

    // A phone: no local register is opened or made.
    let phone_folder = tempfile::tempdir().unwrap();
    let phone_dir = DataDir::in_config(phone_folder.path());
    let phone = Hub::open(&phone_dir, setup(None, None, false)).unwrap();
    assert!(!phone.has_local());
    assert!(!phone_dir.local_register().exists());
    assert!(phone_dir.outbox().exists());
}

// ----------------------------------------------------------------------
// Routing.

#[tokio::test]
async fn should_keep_a_local_decision_on_this_computer_and_send_a_team_one_to_the_service() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Person);

    let secret = asking(
        kept_local(filing_for("sam")),
        "Should the unannounced finding be fixed before the release?",
    );
    let local_one = file(&hub, "local", secret).await;
    assert_eq!(local_one.decision.id, DecisionId::local(1));
    assert_eq!(local_one.decision.visibility, Visibility::Local);
    // Nothing of it reached the service: no request at all was made.
    assert!(service.seen().is_empty(), "{:?}", service.seen());
    assert!(service.decisions().is_empty());

    let team_one = file(&hub, "team", filing_for("sam")).await;
    assert_eq!(team_one.decision.id, DecisionId::service(1));
    assert_eq!(service.decisions().len(), 1);

    // Each call goes to the store the id names.
    let local_id = local_one.decision.id.clone();
    let team_id = team_one.decision.id.clone();
    for id in [&local_id, &team_id] {
        let read = hub.read(id).await.unwrap().decision.decision;
        assert_eq!(&read.id, id);
        let changed = hub
            .update(
                id,
                UpdateDecisionRequest {
                    expected_version: read.version,
                    changes: vec![FieldChange::Area(Some("deploy".to_owned()))],
                },
            )
            .await
            .unwrap()
            .decision
            .decision;
        assert_eq!(changed.area.as_deref(), Some("deploy"));
        let with_option = hub
            .add_option(
                id,
                AddOptionRequest {
                    expected_version: changed.version,
                    option: option("C"),
                },
            )
            .await
            .unwrap();
        assert_eq!(with_option.decision.decision.options.len(), 3);
        let comment = hub
            .comment(
                id,
                AddCommentRequest {
                    kind: Default::default(),
                    text: "Measured: 40 ms.".to_owned(),
                },
            )
            .await
            .unwrap();
        assert_eq!(&comment.event.decision, id);
        let history = hub
            .events(ListEventsQuery {
                decision: Some(id.clone()),
                ..ListEventsQuery::default()
            })
            .await
            .unwrap();
        assert!(
            history
                .value
                .items
                .iter()
                .all(|entry| &entry.event.decision == id)
        );
        assert!(!history.value.items.is_empty());
    }

    // The service was never asked about the local decision, and never
    // sent a word of it.
    for (_, path) in service.seen() {
        assert!(!path.contains("L-"), "{path}");
    }
    let held = service.decisions();
    assert_eq!(held.len(), 1);
    assert!(
        !serde_json::to_string(&held)
            .unwrap()
            .contains("unannounced")
    );
}

#[tokio::test]
async fn should_ask_and_answer_a_question_in_the_teams_service_only() {
    use decisions_core::api::{
        FileQuestionRequest, ListQuestionsQuery, MoveQuestionRequest, QuestionFilter,
    };
    use decisions_core::expectation::NewParty;
    use decisions_core::question::{Move, NewQuestion};

    let service = TestService::new(&["sam", "ana"]);
    let sam = hub_of(&service, "sam", DeviceKind::Person);
    let ana = hub_of(&service, "ana", DeviceKind::Person);
    let asking = || FileQuestionRequest {
        key: key("question"),
        question: NewQuestion {
            question: "Are we using ML-DSA-44 for voting keys?".to_owned(),
            context: String::new(),
            asked_of: NewParty::Person {
                login: login("ana"),
            },
            choices: vec!["Yes".to_owned(), "No".to_owned()],
            project: None,
            blocks: Vec::new(),
            threads: vec![thread("thr_wallet")],
        },
    };
    let asked = sam.file_question(asking()).await.unwrap().question;
    let id = asked.question.id.clone();
    assert_eq!(id.as_str(), "Q-1");
    assert_eq!(asked.waits_on, Some(login("ana")));
    assert_eq!(
        ana.questions(ListQuestionsQuery {
            waits_on: Some(login("ana")),
            ..Default::default()
        })
        .await
        .unwrap()
        .items
        .len(),
        1
    );
    let answered = ana
        .move_question(
            &id,
            MoveQuestionRequest {
                version: 1,
                movement: Move::Answer {
                    choice: Some(0),
                    text: None,
                },
            },
        )
        .await
        .unwrap()
        .question;
    assert_eq!(answered.question.answers, 1);
    assert_eq!(sam.question(&id).await.unwrap().question, {
        let mut for_sam = answered.clone();
        for_sam.moves = Vec::new();
        for_sam
    });

    // Sam's computer takes the answer to tell the thread, and gives it
    // back; ana's is refused.
    let error = api(ana.claim_question_notice(&id).await.unwrap_err());
    assert_eq!(error.code, ErrorCode::NotAllowed);
    let claimed = sam.claim_question_notice(&id).await.unwrap();
    assert!(claimed.message.contains("Answer: Yes"));
    assert_eq!(claimed.question.question.told.as_ref().unwrap().answer, 1);
    let back = sam.release_question_notice(&id).await.unwrap();
    assert_eq!(back.question.question.told, None);

    // Every one of these went to the service, and none to this computer.
    let calls = service.calls();
    for call in [
        "fileQuestion",
        "listQuestions",
        "moveQuestion",
        "readQuestion",
        "claimQuestionNotice",
        "releaseQuestionNotice",
    ] {
        assert!(calls.contains(&call), "{call} did not reach the service");
    }

    // A tool for agents reads a question and can neither ask nor answer.
    let tool = hub_of(&service, "ana", DeviceKind::Agent);
    assert_eq!(
        tool.questions(ListQuestionsQuery {
            show: Some(QuestionFilter::All),
            ..Default::default()
        })
        .await
        .unwrap()
        .items
        .len(),
        1
    );
    let error = api(tool.file_question(asking()).await.unwrap_err());
    assert_eq!(error.code, ErrorCode::NotAllowed);
    assert!(error.message.starts_with("An agent's token cannot"));
    let error = api(tool
        .move_question(
            &id,
            MoveQuestionRequest {
                version: 2,
                movement: Move::Answer {
                    choice: Some(1),
                    text: None,
                },
            },
        )
        .await
        .unwrap_err());
    assert!(error.message.starts_with("An agent's token cannot"));

    // Without the service there is no question at all: nothing of one is
    // kept on this computer or waits in the outbox.
    service.set_reachable(false);
    unavailable(sam.question(&id).await.unwrap_err());
    unavailable(sam.file_question(asking()).await.unwrap_err());
    assert_eq!(sam.outbox().count().await.unwrap(), 0);
    let alone = Hub::new(
        Service::NotSetUp,
        Some(LocalRegister::in_memory(login("sam"), DeviceKind::Person).unwrap()),
        Outbox::in_memory().unwrap(),
        login("sam"),
    );
    unavailable(
        alone
            .questions(ListQuestionsQuery::default())
            .await
            .unwrap_err(),
    );
}

#[tokio::test]
async fn should_read_the_feed_from_the_teams_service_only() {
    use decisions_core::api::ReadFeedQuery;

    let service = TestService::new(&["sam", "ana"]);
    let sam = hub_of(&service, "sam", DeviceKind::Person);
    let team = waiting(&service, &sam, "team", filing_for("sam")).await;
    let kept_here = file(&sam, "here", kept_local(filing_for("sam"))).await;
    assert_eq!(kept_here.decision.id.store(), StoreKind::Local);

    let page = sam.feed(ReadFeedQuery::default()).await.unwrap();
    let ids: Vec<&str> = page.items.iter().map(|item| item.id.as_str()).collect();
    // What is kept on this computer never reaches the feed.
    assert_eq!(ids, vec![team.decision.id.as_str()]);
    assert_eq!(page.items[0].waits_on, Some(login("sam")));
    // This computer's register has no feed to ask: `readFeed` is not a
    // call it answers (`local::NOT_LOCAL`), so there is no way to try.

    // The token of a tool that reads the feed, sam's, reads the same
    // page and nothing else.
    let token = service.token("sam", "Roadmap tool", DeviceKind::Feed);
    let tool = Hub::new(
        Service::Ready(service.client(&token)),
        None,
        Outbox::in_memory().unwrap(),
        login("sam"),
    );
    assert_eq!(
        tool.feed(ReadFeedQuery::default()).await.unwrap().items,
        page.items
    );
    let refused = tool.who_am_i().await.unwrap_err();
    assert!(
        matches!(&refused, HubError::Api(error) if error.code == ErrorCode::NotAllowed),
        "{refused:?}"
    );
}

#[tokio::test]
async fn should_keep_the_roadmap_in_the_teams_service_only() {
    use decisions_core::api::{
        CreateEpicRequest, EpicFilter, EpicIssueReport, EpicItemReport, JoinEpicRequest,
        LeaveEpicRequest, PutCategoryRequest, ReadRoadmapQuery, ReportEpicIssuesRequest,
        ReportEpicItemsRequest, UpdateEpicRequest,
    };
    use decisions_core::ids::CategoryName;
    use decisions_core::roadmap::{Area, EpicChange, GithubState, Item, NewEpic, Source};

    let service = TestService::new(&["sam", "ana"]);
    let sam = hub_of(&service, "sam", DeviceKind::Person);
    let ana = hub_of(&service, "ana", DeviceKind::Person);
    let pqai = CategoryName::parse("pqai").unwrap();
    let making = || CreateEpicRequest {
        key: key("epic"),
        epic: NewEpic {
            title: "Segwit".to_owned(),
            summary: None,
            category: Some(pqai.clone()),
            project: None,
            anchor: None,
            areas: Vec::new(),
            release: None,
        },
    };
    let seen = || ReportEpicIssuesRequest {
        issues: vec![EpicIssueReport {
            repo: "dashpay/platform".parse().unwrap(),
            number: 7012,
            title: "Epic: post-quantum identity keys".to_owned(),
            open: true,
            milestone: None,
            sub_issues: None,
            url: "https://github.com/dashpay/platform/issues/7012".to_owned(),
            observed_at: at(0),
        }],
    };

    let category = sam
        .put_category(
            &pqai,
            PutCategoryRequest {
                title: "PQAI".to_owned(),
                summary: None,
            },
        )
        .await
        .unwrap()
        .category;
    assert_eq!(category.title, "PQAI");
    let made = sam.create_epic(making()).await.unwrap().epic;
    let id = made.epic.id.clone();
    assert_eq!(id.as_str(), "R-1");
    // Ana's app reports an epic issue, and it is imported.
    let imported = ana.report_epic_issues(seen()).await.unwrap();
    assert_eq!(imported.created.len(), 1);

    // Ana changes Sam's epic: the roadmap is the team's.
    let renamed = ana
        .update_epic(
            &id,
            UpdateEpicRequest {
                version: 1,
                changes: vec![EpicChange::Title("Segregated witness".to_owned())],
            },
        )
        .await
        .unwrap();
    assert!(renamed.skipped.is_empty());
    let issue = Item::Issue {
        repo: "dashpay/platform".parse().unwrap(),
        number: 7100,
    };
    let joined = ana
        .join_epic(
            &id,
            JoinEpicRequest {
                version: 2,
                item: issue.clone(),
                move_here: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(joined.epic.counts.issues, 1);
    // Ana's app reports what it saw of the issue on GitHub: noted on the
    // epic, which stays at its version.
    let seen_items = || ReportEpicItemsRequest {
        items: vec![EpicItemReport {
            item: Item::Issue {
                repo: "dashpay/platform".parse().unwrap(),
                number: 7100,
            },
            title: "Key rotation".to_owned(),
            state: GithubState::Completed,
            closed_at: None,
            observed_at: chrono::Utc::now(),
        }],
    };
    let noted = ana.report_epic_items(seen_items()).await.unwrap();
    assert_eq!(noted.changed, vec![id.clone()]);
    let after = sam.epic(&id).await.unwrap().epic;
    assert_eq!(after.epic.version, 3);
    assert_eq!(after.progress.all.done, 1);
    assert_eq!(
        joined.epic.epic.items[0].by,
        Source::Person {
            login: login("ana")
        }
    );
    let left = sam
        .leave_epic(
            &id,
            LeaveEpicRequest {
                version: 3,
                item: issue,
            },
        )
        .await
        .unwrap()
        .epic;
    assert!(left.epic.items.is_empty());
    assert_eq!(sam.epic(&id).await.unwrap().epic, left);

    let roadmap = sam
        .roadmap(ReadRoadmapQuery {
            show: Some(EpicFilter::All),
            area: None,
            detail: None,
            releases: None,
            category: None,
        })
        .await
        .unwrap();
    assert_eq!(roadmap.categories[0].epics.len(), 1);
    assert_eq!(roadmap.uncategorized.len(), 1);
    // The area travels in the query: no epic here is guessed Core.
    let core = sam
        .roadmap(ReadRoadmapQuery {
            show: Some(EpicFilter::All),
            area: Some(Area::Core),
            detail: None,
            releases: None,
            category: None,
        })
        .await
        .unwrap();
    assert!(core.categories.is_empty() && core.uncategorized.is_empty());
    // So do the layout by version and its category: one epic is in PQAI,
    // and neither has a version.
    let by_version = sam
        .roadmap(ReadRoadmapQuery {
            show: Some(EpicFilter::All),
            area: None,
            detail: None,
            releases: Some(true),
            category: Some(pqai.clone()),
        })
        .await
        .unwrap();
    let releases = by_version.releases.unwrap();
    assert_eq!(releases.len(), 1);
    assert_eq!(releases[0].release, None);
    assert_eq!(releases[0].epics.len(), 1);
    assert_eq!(by_version.uncategorized.len(), 1);
    assert_eq!(roadmap.releases, None);
    sam.remove_category(&pqai).await.unwrap();
    assert!(
        sam.roadmap(ReadRoadmapQuery::default())
            .await
            .unwrap()
            .categories
            .is_empty()
    );

    // Every one of these went to the service, and none to this computer.
    let calls = service.calls();
    for call in [
        "putCategory",
        "createEpic",
        "reportEpicIssues",
        "reportEpicItems",
        "updateEpic",
        "joinEpic",
        "leaveEpic",
        "readEpic",
        "readRoadmap",
        "removeCategory",
    ] {
        assert!(calls.contains(&call), "{call} did not reach the service");
    }

    // A tool for agents reads the roadmap and can change nothing of it.
    let tool = hub_of(&service, "ana", DeviceKind::Agent);
    assert_eq!(
        tool.roadmap(ReadRoadmapQuery::default())
            .await
            .unwrap()
            .uncategorized
            .len(),
        2
    );
    assert_eq!(tool.epic(&id).await.unwrap().epic.epic.id, id);
    let error = api(tool.create_epic(making()).await.unwrap_err());
    assert_eq!(error.code, ErrorCode::NotAllowed);
    assert!(error.message.starts_with("An agent's token cannot"));
    let error = api(tool.report_epic_issues(seen()).await.unwrap_err());
    assert!(error.message.starts_with("An agent's token cannot"));
    let error = api(tool.report_epic_items(seen_items()).await.unwrap_err());
    assert!(error.message.starts_with("An agent's token cannot"));
    let error = api(tool.remove_category(&pqai).await.unwrap_err());
    assert!(error.message.starts_with("An agent's token cannot"));

    // The automatic grouping goes to the team's service too: a run is
    // claimed with what the app read from GitHub, and handed in.
    use decisions_core::api::{ClaimGroupingRequest, CompleteGroupingRequest, FailGroupingRequest};
    use decisions_core::roadmap::grouping::{GithubCandidate, GithubKind, JoinEntry};
    use decisions_core::roadmap::{GroupingReport, GroupingState};
    let claiming = || ClaimGroupingRequest {
        key: key("grouping"),
        candidates: vec![GithubCandidate {
            repo: "dashpay/platform".parse().unwrap(),
            number: 7200,
            kind: GithubKind::Issue,
            title: "Segwit: witness commitment".to_owned(),
            labels: Vec::new(),
            milestone: None,
            updated_at: at(0),
        }],
        untrusted_count: 0,
        left_out_count: 0,
        requested_by_person: true,
    };
    let handing_in = |item: &str| CompleteGroupingRequest {
        report: GroupingReport {
            new_categories: Vec::new(),
            new_epics: Vec::new(),
            joins: vec![JoinEntry {
                epic: "R-1".to_owned(),
                item: item.to_owned(),
            }],
            categories_set: Vec::new(),
            left_alone: 0,
            notes: String::new(),
            areas_set: Vec::new(),
        },
        thread: "thr_grouping".parse().unwrap(),
        model: "claude-fable-5-2".to_owned(),
    };
    // A tool for agents can take no run and hand none in.
    let error = api(tool.claim_grouping(claiming()).await.unwrap_err());
    assert!(error.message.starts_with("An agent's token cannot"));
    let claimed = sam.claim_grouping(claiming()).await.unwrap();
    assert_eq!(claimed.input.candidates.len(), 1);
    let error = api(tool
        .complete_grouping(&claimed.run, handing_in("dashpay/platform#7200"))
        .await
        .unwrap_err());
    assert!(error.message.starts_with("An agent's token cannot"));
    let error = api(tool
        .fail_grouping(
            &claimed.run,
            FailGroupingRequest {
                error: "No.".to_owned(),
                thread: None,
                no_thread: false,
            },
        )
        .await
        .unwrap_err());
    assert!(error.message.starts_with("An agent's token cannot"));
    // Ana's computer does not hold it.
    let error = api(ana
        .complete_grouping(&claimed.run, handing_in("dashpay/platform#7200"))
        .await
        .unwrap_err());
    assert_eq!(error.code, ErrorCode::NotAllowed);
    let done = sam
        .complete_grouping(&claimed.run, handing_in("dashpay/platform#7200"))
        .await
        .unwrap();
    assert!(matches!(done.grouping.state, GroupingState::Done { .. }));
    let grouped = sam.epic(&id).await.unwrap().epic.epic;
    assert_eq!(grouped.items.last().unwrap().by, Source::Machine);
    assert!(
        sam.roadmap(ReadRoadmapQuery::default())
            .await
            .unwrap()
            .last_grouping
            .is_some()
    );

    // Without the service there is no roadmap at all: nothing of it is
    // kept on this computer or waits in the outbox.
    service.set_reachable(false);
    unavailable(sam.claim_grouping(claiming()).await.unwrap_err());
    unavailable(sam.epic(&id).await.unwrap_err());
    unavailable(sam.create_epic(making()).await.unwrap_err());
    unavailable(sam.report_epic_issues(seen()).await.unwrap_err());
    unavailable(sam.report_epic_items(seen_items()).await.unwrap_err());
    assert_eq!(sam.outbox().count().await.unwrap(), 0);
    let alone = Hub::new(
        Service::NotSetUp,
        Some(LocalRegister::in_memory(login("sam"), DeviceKind::Person).unwrap()),
        Outbox::in_memory().unwrap(),
        login("sam"),
    );
    unavailable(
        alone
            .roadmap(ReadRoadmapQuery::default())
            .await
            .unwrap_err(),
    );
}

#[tokio::test]
async fn should_ask_the_teams_service_for_the_google_client_and_keep_none_here() {
    use decisions_core::api::GoogleClient;

    let service = TestService::new(&["sam"]);
    let sam = hub_of(&service, "sam", DeviceKind::Person);
    let tool = hub_of(&service, "sam", DeviceKind::Agent);

    // The service was given none: the answer says so, and is no error.
    assert_eq!(sam.google_client().await.unwrap(), None);

    let client = GoogleClient::from_setting(
        "123-abc.apps.googleusercontent.com",
        Some("GOCSPX-not-a-real-secret"),
    );
    service.register().set_google_client(client.clone());
    assert_eq!(sam.google_client().await.unwrap(), client);

    // A tool for agents is never given it.
    let error = api(tool.google_client().await.unwrap_err());
    assert_eq!(error.code, ErrorCode::NotAllowed);

    // It is the team's service's to hand out: nothing of it is on this
    // computer, so without the service there is none to be had.
    service.set_reachable(false);
    unavailable(sam.google_client().await.unwrap_err());
    assert_eq!(sam.outbox().count().await.unwrap(), 0);
}

#[tokio::test]
async fn should_keep_nudge_settings_in_the_teams_service_only() {
    use decisions_core::api::PutNudgeSettingsRequest;
    use decisions_core::nudge::{NudgeChange, QuietHours};

    let service = TestService::new(&["sam"]);
    let sam = hub_of(&service, "sam", DeviceKind::Person);
    let tool = hub_of(&service, "sam", DeviceKind::Agent);
    let read = sam.nudge_settings().await.unwrap();
    assert_eq!(read.settings.version, 0);
    assert!(!read.delivery);
    let changing = || PutNudgeSettingsRequest {
        expected_version: 0,
        change: NudgeChange {
            slack_user: Some("U0SAM".parse().unwrap()),
            on: true,
            time_zone: "Europe/Berlin".to_owned(),
            quiet: QuietHours::default(),
        },
    };
    let put = sam.put_nudge_settings(changing()).await.unwrap();
    assert_eq!(put.settings.version, 1);
    assert_eq!(put.settings.time_zone, "Europe/Berlin");

    // A tool for agents reads and changes nothing of them.
    let error = api(tool.nudge_settings().await.unwrap_err());
    assert_eq!(error.code, ErrorCode::NotAllowed);
    let error = api(tool.put_nudge_settings(changing()).await.unwrap_err());
    assert_eq!(error.code, ErrorCode::NotAllowed);

    // Nothing of them is kept on this computer or waits in the outbox.
    service.set_reachable(false);
    unavailable(sam.nudge_settings().await.unwrap_err());
    unavailable(sam.put_nudge_settings(changing()).await.unwrap_err());
    assert_eq!(sam.outbox().count().await.unwrap(), 0);
}

#[tokio::test]
async fn should_keep_meetings_in_the_teams_service_for_their_owner_alone() {
    use decisions_core::api::{
        ConfirmMeetingDraftRequest, DiscardMeetingDraftRequest, EditMeetingDraftRequest,
        FileMeetingRequest, ListMeetingsQuery, MeetingFilter,
    };
    use decisions_core::expectation::NewParty;
    use decisions_core::meeting::{
        DraftKind, DraftProposal, MeetingDraftState, MeetingSource, NewMeeting, NewMeetingDraft,
        RecordRef,
    };

    let service = TestService::new(&["sam", "ana"]);
    let sam = hub_of(&service, "sam", DeviceKind::Person);
    let ana = hub_of(&service, "ana", DeviceKind::Person);
    let proposal = |kind: DraftKind, text: &str| DraftProposal {
        kind,
        text: text.to_owned(),
        detail: String::new(),
        who: Some(NewParty::Person {
            login: login("ana"),
        }),
        who_named: "Ana".to_owned(),
        // The service runs on the real clock, and a day that has passed
        // is refused: a month from today, whenever this runs.
        due: chrono::Utc::now()
            .date_naive()
            .checked_add_days(chrono::Days::new(30)),
        options: Vec::new(),
        project: None,
    };
    let handing_in = || FileMeetingRequest {
        key: key("meeting"),
        meeting: NewMeeting {
            title: "Platform standup".to_owned(),
            held_at: at(0),
            source: MeetingSource::Pasted,
            notes: String::new(),
            skipped: 0,
            drafts: vec![
                NewMeetingDraft {
                    proposal: proposal(DraftKind::Expectation, "The sync fix is merged"),
                    quote: "Ana: I can have the sync fix merged by Tuesday.".to_owned(),
                    said_by: "Ana".to_owned(),
                },
                NewMeetingDraft {
                    proposal: proposal(DraftKind::Expectation, "The release notes are out"),
                    quote: "Ana: and the release notes after that.".to_owned(),
                    said_by: "Ana".to_owned(),
                },
            ],
        },
    };

    // An agent's token can do nothing with a meeting.
    let tool = hub_of(&service, "sam", DeviceKind::Agent);
    let error = api(tool.file_meeting(handing_in()).await.unwrap_err());
    assert!(error.message.starts_with("An agent's token cannot"));

    let filed = sam.file_meeting(handing_in()).await.unwrap();
    assert!(!filed.already_existed);
    let id = filed.meeting.meeting.id.clone();
    assert_eq!(id.as_str(), "M-1");
    let again = sam.file_meeting(handing_in()).await.unwrap();
    assert!(again.already_existed, "a retry hands it in once");
    assert_eq!(again.meeting.meeting.id, id);
    let error = api(tool
        .meetings(ListMeetingsQuery::default())
        .await
        .unwrap_err());
    assert!(error.message.starts_with("An agent's token cannot"));

    // Only Sam sees it.
    assert_eq!(
        sam.meetings(ListMeetingsQuery::default())
            .await
            .unwrap()
            .items
            .len(),
        1
    );
    assert!(
        ana.meetings(ListMeetingsQuery {
            show: Some(MeetingFilter::All),
            ..Default::default()
        })
        .await
        .unwrap()
        .items
        .is_empty()
    );
    assert_eq!(
        api(ana.meeting(&id).await.unwrap_err()).code,
        ErrorCode::NotFound
    );

    let d1 = filed.meeting.meeting.drafts[0].id.clone();
    let d2 = filed.meeting.meeting.drafts[1].id.clone();
    let mut edited = proposal(
        DraftKind::Expectation,
        "The sync fix is merged and released",
    );
    edited.detail = "Done means it is in a release.".to_owned();
    let after_edit = sam
        .edit_meeting_draft(
            &id,
            &d1,
            EditMeetingDraftRequest {
                expected_version: 1,
                proposal: edited,
            },
        )
        .await
        .unwrap()
        .meeting;
    assert_eq!(after_edit.meeting.version, 2);
    let confirmed = sam
        .confirm_meeting_draft(
            &id,
            &d1,
            ConfirmMeetingDraftRequest {
                expected_version: 2,
                filing: None,
            },
        )
        .await
        .unwrap();
    let RecordRef::Expectation { id: expectation } = &confirmed.record else {
        panic!("not an expectation: {:?}", confirmed.record);
    };
    assert_eq!(
        sam.expectation(expectation)
            .await
            .unwrap()
            .expectation
            .expectation
            .what,
        "The sync fix is merged and released"
    );
    let discarded = sam
        .discard_meeting_draft(
            &id,
            &d2,
            DiscardMeetingDraftRequest {
                expected_version: 3,
            },
        )
        .await
        .unwrap()
        .meeting;
    assert_eq!(discarded.new_drafts, 0);
    assert!(
        discarded
            .meeting
            .drafts
            .iter()
            .all(|d| d.content.is_none() && d.state != MeetingDraftState::New)
    );

    // Every one of these went to the service, and none to this computer.
    let calls = service.calls();
    for call in [
        "fileMeeting",
        "listMeetings",
        "readMeeting",
        "editMeetingDraft",
        "confirmMeetingDraft",
        "discardMeetingDraft",
    ] {
        assert!(calls.contains(&call), "{call} did not reach the service");
    }

    // Without the service there are no meetings, and nothing waits in the
    // outbox.
    service.set_reachable(false);
    unavailable(sam.file_meeting(handing_in()).await.unwrap_err());
    unavailable(sam.meeting(&id).await.unwrap_err());
    assert_eq!(sam.outbox().count().await.unwrap(), 0);
}

#[tokio::test]
async fn should_refuse_a_local_decision_where_there_is_no_register_for_it() {
    let service = TestService::new(&["sam"]);
    let token = service.token("sam", "phone", DeviceKind::Person);
    // A phone: the service, and no local register.
    let phone = Hub::new(
        Service::Ready(service.client(&token)),
        None,
        Outbox::in_memory().unwrap(),
        login("sam"),
    );
    assert!(!phone.has_local());
    let error = api(phone.read(&DecisionId::local(1)).await.unwrap_err());
    assert_eq!(error.code, ErrorCode::NotFound);
    let error = api(phone
        .file(file_request("local", kept_local(filing_for("sam"))))
        .await
        .unwrap_err());
    assert_eq!(error.code, ErrorCode::NotFound);
    assert!(service.seen().is_empty());
    // Team decisions work as anywhere.
    let filed = file(&phone, "team", filing_for("sam")).await;
    assert_eq!(filed.decision.id, DecisionId::service(1));
    assert_eq!(
        ids(&phone
            .list(ListDecisionsQuery::default())
            .await
            .unwrap()
            .value
            .items),
        vec!["D-1"]
    );
    assert_eq!(phone.tick_local().await.unwrap(), None);
}

#[tokio::test]
async fn should_bring_back_a_deferred_local_decision_when_its_date_comes() {
    // The hub passes its clock to this computer's register, and runs the
    // register's periodic step when asked.
    let minutes = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(0));
    let clock = minutes.clone();
    let hub = Hub::with_clock(
        Service::NotSetUp,
        Some(LocalRegister::in_memory(login("sam"), DeviceKind::Person).unwrap()),
        Outbox::in_memory().unwrap(),
        login("sam"),
        move || at(clock.load(std::sync::atomic::Ordering::SeqCst)),
    );
    let filed = file(&hub, "local", kept_local(filing_for("sam"))).await;
    assert_eq!(filed.decision.created_at, at(0));
    let deferred = hub
        .defer(
            &filed.decision.id,
            decisions_core::api::DeferRequest {
                expected_version: filed.decision.version,
                until: decisions_core::status::DeferUntil::Date { at: at(60) },
            },
        )
        .await
        .unwrap();
    assert_eq!(
        deferred.decision.decision.status.kind(),
        StatusKind::Deferred
    );
    minutes.store(30, std::sync::atomic::Ordering::SeqCst);
    assert!(hub.tick_local().await.unwrap().unwrap().resumed.is_empty());
    minutes.store(61, std::sync::atomic::Ordering::SeqCst);
    let report = hub.tick_local().await.unwrap().unwrap();
    assert_eq!(report.resumed, vec![filed.decision.id.clone()]);
    assert_eq!(
        hub.read(&filed.decision.id)
            .await
            .unwrap()
            .decision
            .decision
            .status,
        Status::NeedsYou
    );
}

// ----------------------------------------------------------------------
// Lists from both stores.

#[tokio::test]
async fn should_order_needs_me_across_both_stores_as_core_does() {
    let service = TestService::new(&["sam", "ana"]);
    let hub = hub_of(&service, "sam", DeviceKind::Person);

    // The team's first, whatever a local one holds up or however
    // old it is; within each store the higher level, then the lower number.
    let low_local = waiting(&service, &hub, "low-local", kept_local(filing_for("sam"))).await;
    let low_team = waiting(&service, &hub, "low-team", filing_for("sam")).await;
    // A team decision that holds up two pull requests: High.
    let mut high = asking(
        filing_for("sam"),
        "Which key type should the SDK default to?",
    );
    high.links = blocking_pull_requests(2);
    let high_team = waiting(&service, &hub, "high-team", high).await;
    // A local one that holds up five: Critical.
    let mut critical = asking(
        kept_local(filing_for("sam")),
        "Should the finding be fixed before the release?",
    );
    critical.links = blocking_pull_requests(5);
    let critical_local = waiting(&service, &hub, "critical-local", critical).await;
    // Not sam's to answer: not in "Needs me". One of sam's that nobody
    // asked to have graded is, as it was filed.
    waiting(
        &service,
        &hub,
        "anas",
        asking(filing_for("ana"), "Which CI runner?"),
    )
    .await;
    let ungraded = file(&hub, "ungraded", asking(filing_for("sam"), "Which region?")).await;

    assert_eq!(critical_local.level, Level::Critical);
    assert_eq!(high_team.level, Level::High);
    let needs_me = hub.needs_me().await.unwrap();
    assert_eq!(needs_me.team_missing, None);
    assert_eq!(
        ids(&needs_me.value),
        vec![
            high_team.decision.id.as_str(),
            low_team.decision.id.as_str(),
            ungraded.decision.id.as_str(),
            critical_local.decision.id.as_str(),
            low_local.decision.id.as_str(),
        ]
    );
    // Exactly the order core's own function gives the merged views.
    let mut by_core = needs_me.value.clone();
    by_core.reverse();
    by_core.sort_by(|a, b| ListOrder::Importance.compare(a, b));
    assert_eq!(ids(&by_core), ids(&needs_me.value));
    assert!(
        needs_me
            .value
            .iter()
            .all(|view| view.decision.status == Status::NeedsYou)
    );
}

#[tokio::test]
async fn should_list_both_stores_a_page_at_a_time() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Person);
    for index in 0..4 {
        let question = format!("Which host for part {index}?");
        file(
            &hub,
            &format!("team-{index}"),
            asking(filing_for("sam"), &question),
        )
        .await;
        file(
            &hub,
            &format!("local-{index}"),
            asking(kept_local(filing_for("sam")), &question),
        )
        .await;
    }
    let query = |cursor: Option<String>, order: ListOrder| ListDecisionsQuery {
        status: Some(StatusFilter::open()),
        order: Some(order),
        cursor,
        limit: Some(3),
        ..ListDecisionsQuery::default()
    };
    for order in [ListOrder::Importance, ListOrder::Recent] {
        let mut seen: Vec<DecisionView> = Vec::new();
        let mut cursor = None;
        let mut pages = 0;
        loop {
            let page = hub.list(query(cursor, order)).await.unwrap().value;
            assert!(page.items.len() <= 3);
            seen.extend(page.items);
            pages += 1;
            match page.next_cursor {
                Some(next) => {
                    assert!(next.starts_with("m1."), "{next}");
                    cursor = Some(next);
                }
                None => break,
            }
        }
        assert_eq!(pages, 3, "{order:?}");
        assert_eq!(seen.len(), 8, "{order:?}");
        // Every decision once, in the order core gives the whole list.
        let mut sorted = seen.clone();
        sorted.sort_by(|a, b| order.compare(a, b));
        assert_eq!(ids(&seen), ids(&sorted), "{order:?}");
        let mut unique = ids(&seen);
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), 8);
    }
    // A filter goes to both stores.
    let only = hub
        .list(ListDecisionsQuery {
            text: Some("part 2".to_owned()),
            ..ListDecisionsQuery::default()
        })
        .await
        .unwrap()
        .value;
    let mut found = ids(&only.items);
    found.sort_unstable();
    assert_eq!(found, vec!["D-3", "L-3"]);
    // A cursor from somewhere else is refused.
    let error = api(hub
        .list(ListDecisionsQuery {
            cursor: Some("abc".to_owned()),
            ..ListDecisionsQuery::default()
        })
        .await
        .unwrap_err());
    assert_eq!(error.code, ErrorCode::InvalidInput);
}

#[tokio::test]
async fn should_find_in_both_stores_before_filing() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Person);
    file(
        &hub,
        "team",
        asking(filing_for("sam"), "Which cache should the SDK use?"),
    )
    .await;
    file(
        &hub,
        "local",
        asking(
            kept_local(filing_for("sam")),
            "Should the cache finding be disclosed?",
        ),
    )
    .await;
    file(&hub, "other", asking(filing_for("sam"), "Which region?")).await;
    let found = hub
        .find(FindDecisionsQuery {
            text: "cache".to_owned(),
            ..FindDecisionsQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(found.team_missing, None);
    assert_eq!(ids(&found.value.decisions), vec!["D-1", "L-1"]);
    let one = hub
        .find(FindDecisionsQuery {
            text: "cache".to_owned(),
            limit: Some(1),
            ..FindDecisionsQuery::default()
        })
        .await
        .unwrap();
    assert_eq!(one.value.decisions.len(), 1);
}

#[tokio::test]
async fn should_merge_the_log_and_the_inbox_of_both_stores() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Person);
    file(&hub, "team", filing_for("sam")).await;
    file(&hub, "local", kept_local(filing_for("sam"))).await;
    let log = hub
        .events(ListEventsQuery {
            limit: Some(1),
            ..ListEventsQuery::default()
        })
        .await
        .unwrap()
        .value;
    assert_eq!(log.items.len(), 1);
    let mut all = log.items;
    let mut cursor = log.next_cursor;
    while let Some(next) = cursor {
        let page = hub
            .events(ListEventsQuery {
                cursor: Some(next),
                limit: Some(1),
                ..ListEventsQuery::default()
            })
            .await
            .unwrap()
            .value;
        all.extend(page.items);
        cursor = page.next_cursor;
    }
    // Both stores' events, newest first: one filing line each.
    assert_eq!(all.len(), 2);
    assert!(
        all.iter()
            .any(|entry| entry.event.decision == DecisionId::service(1))
    );
    assert!(
        all.iter()
            .any(|entry| entry.event.decision == DecisionId::local(1))
    );
    assert!(
        all.windows(2)
            .all(|pair| pair[0].event.at >= pair[1].event.at)
    );

    // Drafts go where their decision would live, and the inbox shows both.
    let draft = |name: &str, filing: NewDecision| FileDraftRequest {
        key: key(name),
        filing,
        source_thread: thread("t-swept"),
        quote: "Should this run on a plain server?".to_owned(),
    };
    let Filed::Done(team_draft) = hub
        .file_draft(draft("team-draft", filing_for("sam")))
        .await
        .unwrap()
    else {
        panic!("queued");
    };
    let Filed::Done(local_draft) = hub
        .file_draft(draft("local-draft", kept_local(filing_for("sam"))))
        .await
        .unwrap()
    else {
        panic!("queued");
    };
    assert_eq!(team_draft.draft.id.as_str(), "i_1");
    assert_eq!(local_draft.draft.id.as_str(), "li_1");
    let inbox = hub.inbox(ListDraftsQuery::default()).await.unwrap().value;
    assert_eq!(inbox.items.len(), 2);
    assert_eq!(inbox.next_cursor, None);

    // Settling a draft goes to the store the draft is in.
    let dismissed = hub
        .dismiss_draft(
            &local_draft.draft.id,
            decisions_core::api::DismissDraftRequest {
                reason: "Inside the agent's own remit.".to_owned(),
            },
        )
        .await
        .unwrap();
    assert_eq!(dismissed.draft.id, local_draft.draft.id);
    let confirmed = hub
        .confirm_draft(
            &team_draft.draft.id,
            decisions_core::api::ConfirmDraftRequest { filing: None },
        )
        .await
        .unwrap();
    assert_eq!(confirmed.decision.decision.id.store(), StoreKind::Service);
    let left = hub.inbox(ListDraftsQuery::default()).await.unwrap().value;
    assert!(left.items.is_empty());
    let gone = hub
        .inbox(ListDraftsQuery {
            state: Some(DraftFilter::Dismissed),
            ..ListDraftsQuery::default()
        })
        .await
        .unwrap()
        .value;
    assert_eq!(gone.items.len(), 1);
}

// ----------------------------------------------------------------------
// Answering, and the runner's calls.

#[tokio::test]
async fn should_answer_and_run_work_in_the_store_each_thing_belongs_to() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Person);
    let mut with_thread = kept_local(filing_for("sam"));
    with_thread.links = vec![NewLink::blocks(LinkTarget::Thread {
        thread: thread("t-waiting"),
    })];
    let filed_local = file(&hub, "local", with_thread.clone()).await;
    let filed_team = file(
        &hub,
        "team",
        NewDecision {
            visibility: Visibility::Team,
            ..with_thread
        },
    )
    .await;

    // Nothing is queued until someone asks. Asked for, each store has a
    // grading job for this person's computers; the prefix of its id says
    // where each belongs.
    assert!(hub.list_jobs(false).await.unwrap().value.jobs.is_empty());
    for filed in [&filed_local, &filed_team] {
        let asked = hub
            .request_regrade(&filed.decision.id, RegradeRequest::default())
            .await
            .unwrap();
        assert_eq!(asked.decision.decision.status, Status::NeedsYou);
    }
    let jobs = hub.list_jobs(false).await.unwrap().value.jobs;
    let mut job_ids: Vec<&str> = jobs.iter().map(|job| job.id.as_str()).collect();
    job_ids.sort_unstable();
    assert_eq!(job_ids, vec!["j_1", "lj_1"]);
    for job in &jobs {
        let claimed = hub
            .claim_job(&job.id, ClaimRequest::default())
            .await
            .unwrap();
        let decision = hub.read(&job.decision).await.unwrap().decision.decision;
        let graded = hub
            .complete_job(
                &job.id,
                CompleteJobRequest {
                    report: report_for(&decision),
                    model: "claude-fable-5-2".to_owned(),
                    read_at: claimed.input.read_at,
                    thread: thread("t-grader"),
                },
            )
            .await
            .unwrap();
        assert_eq!(graded.decision.decision.status, Status::NeedsYou);
        assert_eq!(graded.decision.decision.id, job.decision);
    }

    for filed in [&filed_local, &filed_team] {
        let id = &filed.decision.id;
        let held = hub.read(id).await.unwrap().decision.decision;
        let preview = hub
            .preview_plan(
                id,
                decisions_core::api::PreviewPlanRequest {
                    answer: Answer::option(option_id("A")),
                    note: None,
                },
            )
            .await
            .unwrap();
        assert_eq!(preview.plan.actions.len(), 1);
        let decided = hub
            .record_outcome(
                id,
                RecordOutcomeRequest {
                    expected_version: held.version,
                    answer: Answer::option(option_id("A")),
                    note: Some("Go ahead.".to_owned()),
                    person_said: None,
                    thread: None,
                    trusted_grading: false,
                },
            )
            .await
            .unwrap();
        assert_eq!(decided.decision.decision.status, Status::Decided);
        hub.confirm_plan(
            id,
            decisions_core::api::ConfirmPlanRequest {
                expected_version: decided.decision.decision.version,
            },
        )
        .await
        .unwrap();
        assert_eq!(hub.actions(id).await.unwrap().actions.len(), 1);
    }

    let actions = hub.list_actions(true).await.unwrap().value.actions;
    let mut action_ids: Vec<&str> = actions.iter().map(|action| action.id.as_str()).collect();
    action_ids.sort_unstable();
    assert_eq!(action_ids, vec!["a_1", "la_1"]);
    for action in &actions {
        hub.claim_action(&action.id, ClaimRequest::default())
            .await
            .unwrap();
        let done = hub
            .complete_action(
                &action.id,
                decisions_core::api::CompleteActionRequest {
                    result: decisions_core::ActionResult::Sent,
                },
            )
            .await
            .unwrap();
        assert_eq!(done.action.decision, action.decision);
    }
    for filed in [&filed_local, &filed_team] {
        let held = hub
            .read(&filed.decision.id)
            .await
            .unwrap()
            .decision
            .decision;
        assert_eq!(held.status.kind(), StatusKind::Done);
    }

    // What the app saw of a pull request is told to both stores.
    let report = hub
        .report_pull_requests(ReportPullRequestsRequest {
            pull_requests: vec![decisions_core::api::PullRequestReport {
                repo: "dashpay/platform".parse().unwrap(),
                number: 7,
                state: PullRequestState::Open,
                head: None,
                observed_at: at(0),
            }],
        })
        .await
        .unwrap();
    assert_eq!(report.team_missing, None);
    assert!(report.value.changed.is_empty());
    let calls = service.calls();
    assert!(calls.contains(&"reportPullRequests"));
    assert!(hub.calls_made().contains(&"reportPullRequests"));
}

#[tokio::test]
async fn should_let_a_tool_for_agents_file_and_answer_nothing_without_its_persons_words() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Agent);
    for (name, filing) in [
        ("team", filing_for("sam")),
        ("local", kept_local(filing_for("sam"))),
    ] {
        let graded = waiting(&service, &hub, name, filing).await;
        let id = &graded.decision.id;
        let error = api(hub
            .record_outcome(
                id,
                RecordOutcomeRequest {
                    expected_version: graded.decision.version,
                    answer: Answer::option(option_id("A")),
                    note: None,
                    person_said: None,
                    thread: None,
                    trusted_grading: false,
                },
            )
            .await
            .unwrap_err());
        match id.store() {
            // A decision other people read is never an agent's to answer.
            StoreKind::Service => {
                assert_eq!(error.code, ErrorCode::NotAllowed, "{id}");
                assert!(
                    error
                        .message
                        .starts_with("An agent can record an answer only on a local decision"),
                    "{}",
                    error.message
                );
            }
            // One only its person reads takes the person's own words.
            StoreKind::Local => {
                assert_eq!(error.code, ErrorCode::InvalidInput, "{id}");
                assert_eq!(error.problems[0].field, "personSaid", "{id}");
            }
        }
        // Closing one takes a reason.
        let error = api(hub
            .withdraw(
                id,
                WithdrawRequest {
                    expected_version: graded.decision.version,
                    reason: None,
                    thread: None,
                },
            )
            .await
            .unwrap_err());
        assert_eq!(error.code, ErrorCode::InvalidInput, "{id}");
        let error = api(hub
            .update(
                id,
                UpdateDecisionRequest {
                    expected_version: graded.decision.version,
                    changes: vec![FieldChange::Level(Some(Level::Critical))],
                },
            )
            .await
            .unwrap_err());
        assert_eq!(error.code, ErrorCode::NotAllowed, "{id}");
        assert_eq!(
            hub.read(id).await.unwrap().decision.decision.status,
            Status::NeedsYou
        );
    }
    // The person's own way to move a local decision to the team is
    // closed to it, although an agent may file and may say that one was
    // replaced: refused before a word of it is sent. Its own way is held to
    // core's limits (`move_to_team_by_agent`, below).
    let local = hub
        .read(&DecisionId::local(1))
        .await
        .unwrap()
        .decision
        .decision;
    service.forget_seen();
    let error = api(hub
        .move_to_team(&local.id, local.version, Visibility::Team)
        .await
        .unwrap_err());
    assert_eq!(error.code, ErrorCode::NotAllowed);
    assert!(error.message.starts_with("An agent's token cannot"));
    assert!(service.seen().is_empty(), "{:?}", service.seen());
    assert_eq!(service.decisions().len(), 1);
    assert_eq!(
        hub.read(&local.id).await.unwrap().decision.decision.status,
        Status::NeedsYou
    );
}

#[tokio::test]
async fn should_let_a_tool_for_agents_record_its_persons_answer_on_a_local_decision_only() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Agent);
    let said = |version: u64| RecordOutcomeRequest {
        expected_version: version,
        answer: Answer::option(option_id("B")),
        note: None,
        person_said: Some("L-1 B".to_owned()),
        thread: Some("thr_1".parse().unwrap()),
        trusted_grading: false,
    };
    // With the person's words too, a team decision stays the person's.
    let team = waiting(&service, &hub, "team", filing_for("sam")).await;
    let error = api(hub
        .record_outcome(&team.decision.id, said(team.decision.version))
        .await
        .unwrap_err());
    assert_eq!(error.code, ErrorCode::NotAllowed);
    assert_eq!(
        hub.read(&team.decision.id)
            .await
            .unwrap()
            .decision
            .decision
            .outcome,
        None
    );
    // A local one is answered, and says who recorded it and on what words.
    let local = waiting(&service, &hub, "local", kept_local(filing_for("sam"))).await;
    let recorded = hub
        .record_outcome(&local.decision.id, said(local.decision.version))
        .await
        .unwrap();
    let held = recorded.decision.decision;
    assert_eq!(held.status, Status::Decided);
    let outcome = held.outcome.unwrap();
    assert_eq!(outcome.answer, Answer::option(option_id("B")));
    assert_eq!(outcome.decided_by.as_str(), "sam");
    let mark = outcome.recorded_by_agent.unwrap();
    assert_eq!(mark.person_said, "L-1 B");
    assert_eq!(mark.thread, Some("thr_1".parse().unwrap()));
    // What it plans is not the agent's to let run.
    let error = api(hub
        .confirm_plan(
            &held.id,
            decisions_core::api::ConfirmPlanRequest {
                expected_version: held.version,
            },
        )
        .await
        .unwrap_err());
    assert_eq!(error.code, ErrorCode::NotAllowed);
    assert!(error.message.starts_with("An agent's token cannot"));
}

#[tokio::test]
async fn should_let_a_tool_for_agents_close_in_the_store_a_decision_lives_in() {
    let service = TestService::new(&["sam", "ana"]);
    let hub = hub_of(&service, "sam", DeviceKind::Agent);
    let team = file(&hub, "team", filing_for("sam")).await;
    let local = file(&hub, "local", kept_local(filing_for("sam"))).await;
    let reason = Some("Finding 12 was fixed.".to_owned());

    // The one on this computer: not a word of it goes to the service.
    service.forget_seen();
    let closed = hub
        .not_a_decision(
            &local.decision.id,
            NotADecisionRequest {
                expected_version: local.decision.version,
                reason: reason.clone(),
                thread: None,
            },
        )
        .await
        .unwrap()
        .decision
        .decision;
    assert_eq!(closed.status, Status::NotADecision);
    assert!(closed.closed_by_agent.is_some());
    assert!(service.seen().is_empty(), "{:?}", service.seen());

    // The team's is closed in the service, with the mark.
    let withdrawn = hub
        .withdraw(
            &team.decision.id,
            WithdrawRequest {
                expected_version: team.decision.version,
                reason,
                thread: None,
            },
        )
        .await
        .unwrap()
        .decision
        .decision;
    assert_eq!(withdrawn.status, Status::Withdrawn);
    assert_eq!(service.calls(), vec!["withdraw"]);
    assert_eq!(service.decisions()[0], withdrawn);

    // One ana decides stays open.
    let anas = file(&hub, "anas", filing_for("ana")).await;
    let error = api(hub
        .replace(
            &anas.decision.id,
            ReplaceRequest {
                expected_version: anas.decision.version,
                by: team.decision.id.clone(),
                reason: Some("Settled there.".to_owned()),
                thread: None,
            },
        )
        .await
        .unwrap_err());
    assert_eq!(error.code, ErrorCode::NotTheDecider);
    assert!(service.decisions()[1].is_open());
}

// ----------------------------------------------------------------------
// Moving a local decision to the team.

async fn local_with_everything(service: &TestService, hub: &Hub) -> DecisionView {
    // Another local decision it is linked to, which stays behind.
    file(
        hub,
        "other",
        asking(kept_local(filing_for("sam")), "A second local question?"),
    )
    .await;
    let mut filing = asking(
        kept_local(filing_for("sam")),
        "Should the fee change go into this release?",
    );
    filing.links = vec![
        NewLink::blocks(LinkTarget::pull_request(
            "dashpay/platform".parse().unwrap(),
            7041,
        )),
        NewLink::blocked_by(LinkTarget::Decision {
            decision: DecisionId::local(1),
        }),
    ];
    filing.linked_decisions = vec![DecisionId::local(1)];
    filing.read_at = vec![ReadAt::Commit {
        repo: "dashpay/platform".parse().unwrap(),
        commit: "a".repeat(40).parse().unwrap(),
    }];
    filing.cannot_be_undone = true;
    filing.grading_depth = GradingDepth::Simple;
    waiting(service, hub, "fee", filing).await
}

#[tokio::test]
async fn should_move_a_local_decision_to_the_team_register() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Person);
    let local = local_with_everything(&service, &hub).await;
    let local_id = local.decision.id.clone();
    assert_eq!(local_id, DecisionId::local(2));

    let moved = hub
        .move_to_team(&local_id, local.decision.version, Visibility::Team)
        .await
        .unwrap()
        .decision
        .decision;
    assert_eq!(moved.id, DecisionId::service(1));
    assert_eq!(moved.visibility, Visibility::Team);
    assert_eq!(moved.question, local.decision.question);
    assert_eq!(moved.decider, login("sam"));
    assert!(moved.cannot_be_undone);
    assert_eq!(moved.grading_depth, GradingDepth::Simple);
    // Its options, picks and "read at" references went with it.
    assert_eq!(moved.options, local.decision.options);
    assert_eq!(moved.author_pick, local.decision.author_pick);
    assert_eq!(moved.read_at, local.decision.read_at);
    // So did the link to the pull request. What names the other local
    // decision stayed behind: a team decision may not point at one.
    assert_eq!(moved.links.len(), 1);
    assert!(matches!(
        moved.links[0].target,
        LinkTarget::PullRequest { number: 7041, .. }
    ));
    assert!(moved.linked_decisions.is_empty());
    // Its grading stayed behind: in the team register it waits for its
    // decider as filed, and is graded there only when someone asks.
    assert_eq!(moved.grading, None);
    assert_eq!(moved.status, Status::NeedsYou);

    // The one on this computer is replaced by it, and says so.
    let left = hub.read(&local_id).await.unwrap().decision.decision;
    assert_eq!(
        left.status,
        Status::Replaced {
            by: DecisionId::service(1)
        }
    );
    // The team decision's history says where it came from, in one line.
    let history = hub
        .events(ListEventsQuery {
            decision: Some(moved.id.clone()),
            ..ListEventsQuery::default()
        })
        .await
        .unwrap()
        .value
        .items;
    assert!(
        history.iter().any(|entry| entry
            .event
            .summary
            .contains("Moved here from a local decision")),
        "{history:?}"
    );

    // Asked again, with the version the person had: the same team
    // decision, and nothing new anywhere.
    let again = hub
        .move_to_team(&local_id, local.decision.version, Visibility::Team)
        .await
        .unwrap();
    assert_eq!(again.decision.decision.id, DecisionId::service(1));
    assert_eq!(service.decisions().len(), 1);
}

#[tokio::test]
async fn should_file_once_when_a_move_is_tried_again_after_it_stopped_half_way() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Person);
    let local = local_with_everything(&service, &hub).await;
    let local_id = local.decision.id.clone();

    // The first try got as far as filing in the service, and then the
    // program stopped: the local decision was never marked.
    let key = move_key(&local.decision).unwrap();
    assert!(key.as_str().starts_with("move:L-2:"), "{key}");
    let filed = hub
        .team::<port::FileDecision>(
            &(),
            &FileDecisionRequest {
                key: key.clone(),
                filing: team_filing(&local.decision),
                thread: local.decision.filed_by.thread.clone(),
                moved: None,
            },
        )
        .await
        .unwrap();
    assert!(!filed.already_existed);
    assert_eq!(
        hub.read(&local_id).await.unwrap().decision.decision.status,
        Status::NeedsYou
    );

    // Tried again: the same team decision, not a second one.
    let moved = hub
        .move_to_team(&local_id, local.decision.version, Visibility::Team)
        .await
        .unwrap();
    assert_eq!(moved.decision.decision.id, filed.decision.decision.id);
    assert_eq!(service.decisions().len(), 1);
    assert_eq!(
        hub.read(&local_id).await.unwrap().decision.decision.status,
        Status::Replaced {
            by: filed.decision.decision.id.clone()
        }
    );
    // The key never changes for one decision, and differs for another,
    // also for one with the same id on another computer.
    assert_eq!(move_key(&local.decision).unwrap(), key);
    let mut twin = local.decision.clone();
    twin.created_at = at(1);
    assert_ne!(move_key(&twin).unwrap(), key);
    let mut edited = local.decision.clone();
    edited.question = "Reworded since the first try?".to_owned();
    edited.version += 1;
    assert_eq!(move_key(&edited).unwrap(), key);
}

fn change(expected_version: u64, visibility: Visibility) -> ChangeTypeRequest {
    ChangeTypeRequest {
        expected_version,
        visibility,
    }
}

#[tokio::test]
async fn should_move_a_local_decision_to_its_readers_only() {
    let service = TestService::new(&["sam", "ana"]);
    let hub = hub_of(&service, "sam", DeviceKind::Person);
    // Another restricted one, which this one may go on naming.
    let mut other = filing_for("sam");
    other.visibility = Visibility::Restricted;
    let other = file(&hub, "other", other).await.decision.id;
    let here = file(&hub, "here", kept_local(filing_for("sam"))).await;
    let mut filing = kept_local(filing_for("sam"));
    filing.linked_decisions = vec![other.clone(), here.decision.id.clone()];
    let local = waiting(&service, &hub, "local", filing).await.decision;

    let moved = hub
        .change_decision_type(&local.id, change(local.version, Visibility::Restricted))
        .await
        .unwrap()
        .decision
        .decision;
    assert_eq!(moved.id.as_str(), "S-2");
    assert_eq!(moved.visibility, Visibility::Restricted);
    assert_eq!(moved.linked_decisions, vec![other]);
    assert_eq!(
        hub.read(&local.id).await.unwrap().decision.decision.status,
        Status::Replaced {
            by: moved.id.clone()
        }
    );
    // Ana is not one of its readers.
    let ana = hub_of(&service, "ana", DeviceKind::Person);
    assert_eq!(
        api(ana.read(&moved.id).await.unwrap_err()).code,
        ErrorCode::NotFound
    );
}

#[tokio::test]
async fn should_file_it_for_the_readers_named_last_when_a_move_stopped_half_way() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Person);
    let local = waiting(&service, &hub, "local", kept_local(filing_for("sam"))).await;
    let held = &local.decision;
    // The first try filed it for the whole team and got no further.
    let first = FileDecisionRequest {
        key: move_key(held).unwrap(),
        filing: team_filing(held),
        thread: None,
        moved: None,
    };
    hub.team::<port::FileDecision>(&(), &first).await.unwrap();
    let moved = hub
        .change_decision_type(&held.id, change(held.version, Visibility::Restricted))
        .await
        .unwrap()
        .decision
        .decision;
    assert_eq!(moved.id.as_str(), "S-1");
    assert_eq!(service.decisions().len(), 1);
    assert_eq!(service.decisions()[0].visibility, Visibility::Restricted);
}

#[tokio::test]
async fn should_take_a_decision_off_the_teams_register_and_erase_nothing_there() {
    let service = TestService::new(&["sam", "ana"]);
    let hub = hub_of(&service, "sam", DeviceKind::Person);
    let ana = hub_of(&service, "ana", DeviceKind::Person);
    let mut filing = filing_for("sam");
    filing.links = blocking_pull_requests(1);
    filing.links.push(NewLink::blocks(LinkTarget::Thread {
        thread: thread("t-ana"),
    }));
    // Ana filed it for sam, so its links are hers: her thread is on her
    // computer.
    let team = file(&ana, "team", filing).await.decision;
    let kept = hub
        .change_decision_type(&team.id, change(team.version, Visibility::Local))
        .await
        .unwrap()
        .decision
        .decision;
    assert_eq!(kept.id, DecisionId::local(1));
    assert_eq!(kept.visibility, Visibility::Local);
    assert_eq!(kept.status, Status::NeedsYou);
    assert_eq!(kept.question, team.question);
    assert_eq!(kept.options, team.options);
    assert_eq!(kept.links.len(), 1);
    assert!(matches!(
        kept.links[0].target,
        LinkTarget::PullRequest { .. }
    ));
    // Whoever could read the other one still can. It is closed, and says why.
    let left = ana.read(&team.id).await.unwrap().decision.decision;
    assert_eq!(left.status, Status::Withdrawn);
    assert_eq!(left.question, team.question);
    assert_eq!(service.decisions().len(), 1);

    // And back again: it is a decision of its own by now.
    let back = hub
        .change_decision_type(&kept.id, change(kept.version, Visibility::Restricted))
        .await
        .unwrap()
        .decision
        .decision;
    assert_eq!(back.id.as_str(), "S-2");
}

#[tokio::test]
async fn should_never_leave_two_open_ones_when_the_service_refuses_to_close_its_own() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Person);
    let team = file(&hub, "team", filing_for("sam")).await.decision;
    let request = || change(team.version, Visibility::Local);
    let open_here = || async {
        let mut open = Vec::new();
        for view in hub.needs_me().await.unwrap().value {
            if view.decision.store() == StoreKind::Local {
                open.push(view.decision.id);
            }
        }
        open
    };

    // Lost on its way back: it was closed, and the hub finds that out.
    service.lose_answers_of(&["withdraw"]);
    let kept = hub.change_decision_type(&team.id, request()).await.unwrap();
    service.lose_answers_of(&[]);
    assert_eq!(kept.decision.decision.id, DecisionId::local(1));
    assert_eq!(open_here().await, vec![DecisionId::local(1)]);

    // The service cannot answer just now: the copy stays, and the same step
    // made again finishes with that one.
    let team = file(&hub, "second", filing_for("sam")).await.decision;
    let request = || change(team.version, Visibility::Local);
    service.set_busy(&["withdraw"]);
    assert!(hub.change_decision_type(&team.id, request()).await.is_err());
    service.set_busy(&[]);
    let kept = hub.change_decision_type(&team.id, request()).await.unwrap();
    assert_eq!(kept.decision.decision.id, DecisionId::local(2));
    assert_eq!(
        open_here().await,
        vec![DecisionId::local(1), DecisionId::local(2)]
    );
}

#[tokio::test]
async fn should_close_its_copy_when_the_service_refuses_and_make_a_new_one_next_time() {
    // A decision as the service would answer with it.
    let service = TestService::new(&["sam"]);
    let real = hub_of(&service, "sam", DeviceKind::Person);
    let team = file(&real, "team", filing_for("sam")).await;
    let (id, version) = (team.decision.id.clone(), team.decision.version);
    let read = serde_json::to_string(&DecisionResponse { decision: team }).unwrap();

    // It lets the decision be read, and refuses to close it.
    let answer = |status: u16, body: String| {
        move |_: &HttpRequest| {
            Ok(HttpResponse {
                status,
                body: body.clone(),
            })
        }
    };
    let refusal = ApiError::new(ErrorCode::VersionConflict, "It changed meanwhile.");
    let refusal = serde_json::to_string(&refusal).unwrap();
    let fake = Arc::new(FakeTransport::new());
    let path = port::ReadDecision::path(&id);
    fake.on(Method::Get, &path, answer(200, read));
    fake.on(
        Method::Post,
        &port::Withdraw::path(&id),
        answer(409, refusal),
    );
    let client = ServiceClient::with_transport(
        ServiceAddress::parse("https://decisions.example.org").unwrap(),
        DeviceToken::new("dcs_test-token-0123456789".to_owned()),
        fake.clone(),
    )
    .unwrap();
    let hub = Hub::new(
        Service::Ready(client),
        Some(LocalRegister::in_memory(login("sam"), DeviceKind::Person).unwrap()),
        Outbox::in_memory().unwrap(),
        login("sam"),
    );
    // Each try leaves its copy closed, and the next one makes its own: one
    // that found the closed copy again would keep nothing open here.
    for number in 1..=2 {
        let request = change(version, Visibility::Local);
        let error = api(hub.change_decision_type(&id, request).await.unwrap_err());
        assert_eq!(error.code, ErrorCode::VersionConflict);
        let copy = hub.read(&DecisionId::local(number)).await.unwrap();
        assert_eq!(copy.decision.decision.status, Status::Withdrawn);
    }
}

#[tokio::test]
async fn should_refuse_to_take_off_the_register_what_is_not_the_persons_to_take() {
    let service = TestService::new(&["sam", "ana"]);
    let sam = hub_of(&service, "sam", DeviceKind::Person);
    let ana = hub_of(&service, "ana", DeviceKind::Person);
    let agent = hub_of(&service, "sam", DeviceKind::Agent);
    // Filed by ana, for sam to decide.
    let team = file(&ana, "team", filing_for("sam")).await.decision;
    let refused = |hub: Hub, version: u64| {
        let id = team.id.clone();
        async move {
            let request = change(version, Visibility::Local);
            api(hub.change_decision_type(&id, request).await.unwrap_err()).code
        }
    };
    assert_eq!(
        refused(ana.clone(), team.version).await,
        ErrorCode::NotTheDecider
    );
    assert_eq!(refused(agent, team.version).await, ErrorCode::NotAllowed);
    assert_eq!(refused(sam.clone(), 9).await, ErrorCode::VersionConflict);
    // Once closed there is nothing to take.
    let closed = sam.withdraw(&team.id, withdrawal(team.version)).await;
    let version = closed.unwrap().decision.decision.version;
    assert_eq!(
        refused(sam.clone(), version).await,
        ErrorCode::InvalidTransition
    );
    for hub in [&sam, &ana] {
        let query = ListDecisionsQuery::default();
        let all = hub.list(query).await.unwrap().value.items;
        assert_eq!(ids(&all), vec!["D-1"], "nothing was copied");
    }
}

fn withdrawal(expected_version: u64) -> WithdrawRequest {
    WithdrawRequest {
        expected_version,
        reason: None,
        thread: None,
    }
}

#[tokio::test]
async fn should_change_nothing_when_a_move_cannot_go_through() {
    let service = TestService::new(&["sam", "ana"]);
    let hub = hub_of(&service, "sam", DeviceKind::Person);
    let local = waiting(&service, &hub, "local", kept_local(filing_for("sam"))).await;
    let id = local.decision.id.clone();
    let untouched = |hub: Hub, id: DecisionId| async move {
        hub.read(&id).await.unwrap().decision.decision.status
    };

    // A team decision is already where it would go.
    let team = file(&hub, "team", filing_for("sam")).await;
    let error = api(hub
        .move_to_team(&team.decision.id, 1, Visibility::Team)
        .await
        .unwrap_err());
    assert_eq!(error.code, ErrorCode::InvalidTransition);
    let before = service.decisions().len();

    // The version the person was looking at is no longer the latest.
    let error = api(hub
        .move_to_team(&id, 1, Visibility::Team)
        .await
        .unwrap_err());
    assert_eq!(error.code, ErrorCode::VersionConflict);
    assert_eq!(error.current_version, Some(local.decision.version));

    // The service cannot be reached: nothing is queued, nothing changes.
    service.set_reachable(false);
    let missing = unavailable(
        hub.move_to_team(&id, local.decision.version, Visibility::Team)
            .await
            .unwrap_err(),
    );
    assert_eq!(missing.state, ConnectionState::Unreachable);
    assert_eq!(hub.outbox().count().await.unwrap(), 0);
    service.set_reachable(true);
    assert_eq!(untouched(hub.clone(), id.clone()).await, Status::NeedsYou);
    assert_eq!(service.decisions().len(), before);

    // Not the decider: refused before anything leaves this computer.
    let anas = file(&hub, "anas", kept_local(filing_for("ana"))).await;
    service.forget_seen();
    let error = api(hub
        .move_to_team(&anas.decision.id, anas.decision.version, Visibility::Team)
        .await
        .unwrap_err());
    assert_eq!(error.code, ErrorCode::NotTheDecider);
    assert!(service.seen().is_empty());
    assert_eq!(service.decisions().len(), before);

    // A local decision that is already closed stays closed.
    let closed = file(
        &hub,
        "closed",
        asking(kept_local(filing_for("sam")), "Closed already?"),
    )
    .await;
    let withdrawn = hub
        .withdraw(
            &closed.decision.id,
            WithdrawRequest {
                expected_version: closed.decision.version,
                reason: Some("Filed by mistake.".to_owned()),
                thread: None,
            },
        )
        .await
        .unwrap();
    let error = api(hub
        .move_to_team(
            &closed.decision.id,
            withdrawn.decision.decision.version,
            Visibility::Team,
        )
        .await
        .unwrap_err());
    assert_eq!(error.code, ErrorCode::InvalidTransition);
    assert_eq!(service.decisions().len(), before);
}

// ----------------------------------------------------------------------
// An agent moves one for its person.

fn as_agent() -> AgentMove {
    AgentMove {
        to: Visibility::Team,
        thread: Some(thread("thr_mover")),
        person_said: None,
    }
}

fn saying(words: &str) -> AgentMove {
    AgentMove {
        person_said: Some(words.to_owned()),
        ..as_agent()
    }
}

/// Every grading job that is not finished, in either register.
async fn unfinished_gradings(service: &TestService, hub: &Hub) -> usize {
    let everywhere = ListJobsQuery {
        claimable: Some(false),
    };
    let mut count = 0;
    for register in [service.register(), local_of(hub).register()] {
        for who in ["sam", "ana"] {
            let caller = decisions_register::Caller::on_device(
                login(who),
                DeviceId::parse("looking").unwrap(),
                "Looking",
            );
            let jobs = register
                .list_jobs(&caller, everywhere, Utc::now())
                .unwrap()
                .jobs;
            count += jobs.iter().filter(|job| !job.is_finished()).count();
        }
    }
    count
}

async fn is_open_here(hub: &Hub, id: &DecisionId) -> bool {
    hub.read(id).await.unwrap().decision.decision.is_open()
}

#[tokio::test]
async fn should_let_an_agent_move_its_persons_decision_and_mark_both() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Agent);
    let local = local_with_everything(&service, &hub).await;
    let id = local.decision.id.clone();
    // Someone asked for another grading, which no computer has made yet.
    hub.request_regrade(&id, RegradeRequest::default())
        .await
        .unwrap();
    assert_eq!(unfinished_gradings(&service, &hub).await, 1);
    let version = hub.read(&id).await.unwrap().decision.decision.version;

    service.forget_seen();
    let moved = hub
        .move_to_team_by_agent(&id, version, as_agent())
        .await
        .unwrap();
    assert_eq!(moved.id, DecisionId::service(1));
    assert!(!moved.already_moved && !moved.text_differs);
    assert!(
        moved
            .stays_behind
            .iter()
            .any(|one| matches!(one, StaysBehind::Grading { .. }))
    );
    // Who it is was asked before a word of it was sent.
    assert_eq!(
        service.calls(),
        vec!["whoAmI", "fileDecision", "addComment", "readDecision"]
    );

    // The team's says so, with the device the service knows and the thread.
    let team = moved.decision.unwrap().decision;
    let mark = team.moved_by_agent.clone().unwrap();
    assert_eq!(mark.from, id);
    assert_eq!(mark.computer.as_deref(), Some("this computer"));
    assert_eq!(mark.thread, Some(thread("thr_mover")));
    assert_eq!(team.grading, None);
    assert_eq!(team.status, Status::NeedsYou);
    // So does the one here.
    let left = hub.read(&id).await.unwrap().decision.decision;
    assert_eq!(
        left.status,
        Status::Replaced {
            by: team.id.clone()
        }
    );
    assert!(left.grading.is_some());
    let mark = left.closed_by_agent.unwrap();
    assert_eq!(mark.computer.as_deref(), Some("This computer"));
    assert_eq!(mark.thread, Some(thread("thr_mover")));
    assert_eq!(mark.reason, "Moved to the team's register as D-1.");

    // No grading was asked for there, and none waits here any more.
    assert_eq!(unfinished_gradings(&service, &hub).await, 0);

    // Its history says it in words too, for a service that keeps no mark.
    let history = hub
        .events(ListEventsQuery {
            decision: Some(team.id.clone()),
            ..ListEventsQuery::default()
        })
        .await
        .unwrap()
        .value
        .items;
    assert!(
        history.iter().any(|entry| entry
            .event
            .summary
            .ends_with("by an agent on this computer (thread thr_mover).")),
        "{history:?}"
    );

    // Asked again, with the version it had: the same one, and nothing new.
    service.forget_seen();
    let again = hub
        .move_to_team_by_agent(&id, version, as_agent())
        .await
        .unwrap();
    assert!(again.already_moved);
    assert_eq!(again.id, team.id);
    assert_eq!(service.calls(), vec!["readDecision"]);
    // Also while the service is away: there is nothing left to send.
    service.set_reachable(false);
    let away = hub
        .move_to_team_by_agent(&id, version, as_agent())
        .await
        .unwrap();
    assert!(away.already_moved);
    assert_eq!((away.id, away.decision), (team.id, None));
    service.set_reachable(true);
    assert_eq!(service.decisions().len(), 1);
}

#[tokio::test]
async fn should_refuse_an_agent_a_move_before_a_word_of_it_is_sent() {
    let service = TestService::new(&["sam", "ana"]);
    let hub = hub_of(&service, "sam", DeviceKind::Agent);
    // One sam's agent filed for ana, one that is closed, one that changed
    // after it was read, and one that may not be public.
    let anas = file(&hub, "anas", kept_local(filing_for("ana"))).await;
    let closed = file(&hub, "closed", kept_local(filing_for("sam"))).await;
    hub.withdraw(
        &closed.decision.id,
        WithdrawRequest {
            expected_version: closed.decision.version,
            reason: Some("Filed by mistake.".to_owned()),
            thread: None,
        },
    )
    .await
    .unwrap();
    let changed = file(&hub, "changed", kept_local(filing_for("sam"))).await;
    hub.update(
        &changed.decision.id,
        UpdateDecisionRequest {
            expected_version: changed.decision.version,
            changes: vec![FieldChange::CannotBeUndone(true)],
        },
    )
    .await
    .unwrap();
    let mut finding = kept_local(filing_for("sam"));
    finding.why_it_matters = "The vulnerability is not public.".to_owned();
    let finding = file(&hub, "finding", finding).await;
    // One sam answered, which only sam's own device can do.
    let answered = file(&hub, "answered", kept_local(filing_for("sam"))).await;
    let sams_mac = decisions_register::Caller::on_device(
        login("sam"),
        DeviceId::parse("sams-mac").unwrap(),
        "Sam's Mac",
    );
    let answered = local_of(&hub)
        .register()
        .record_outcome(
            &sams_mac,
            &answered.decision.id,
            RecordOutcomeRequest {
                expected_version: answered.decision.version,
                answer: Answer::option(option_id("A")),
                note: None,
                person_said: None,
                thread: None,
                trusted_grading: false,
            },
            Utc::now(),
        )
        .unwrap()
        .decision;

    service.forget_seen();
    let yes = "Yes, move it.";
    for (view, by, code) in [
        (&anas, as_agent(), ErrorCode::NotTheDecider),
        (&closed, as_agent(), ErrorCode::InvalidTransition),
        (&answered, as_agent(), ErrorCode::InvalidTransition),
        (&changed, as_agent(), ErrorCode::VersionConflict),
        (&finding, as_agent(), ErrorCode::InvalidInput),
        (&finding, saying(yes), ErrorCode::InvalidInput),
        (&finding, saying("Move L-1."), ErrorCode::InvalidInput),
    ] {
        let id = &view.decision.id;
        let stopped = hub
            .move_to_team_by_agent(id, view.decision.version, by)
            .await
            .unwrap_err();
        assert_eq!(stopped.reach, MoveReach::Nothing, "{id}");
        assert_eq!(api(stopped.error).code, code, "{id}");
    }
    let stopped = hub
        .move_to_team_by_agent(&DecisionId::service(1), 1, as_agent())
        .await
        .unwrap_err();
    assert_eq!(api(stopped.error).code, ErrorCode::InvalidTransition);
    assert!(service.seen().is_empty(), "{:?}", service.seen());
    assert!(service.decisions().is_empty());

    // The last one moves once sam confirmed it by name. The words stay on
    // this computer.
    let moved = hub
        .move_to_team_by_agent(
            &finding.decision.id,
            finding.decision.version,
            saying("L-4 is fine to share, the fix shipped in May"),
        )
        .await
        .unwrap();
    let left = hub
        .read(&finding.decision.id)
        .await
        .unwrap()
        .decision
        .decision;
    assert_eq!(
        left.closed_by_agent.unwrap().reason,
        "Moved to the team's register as D-1. The agent says sam confirmed it: \"L-4 is fine to share, the fix shipped in May\""
    );
    let there = service.register().operator_export(Utc::now()).unwrap();
    assert!(
        !serde_json::to_string(&there)
            .unwrap()
            .contains("shipped in May")
    );
    assert_eq!(moved.id, DecisionId::service(1));
}

#[tokio::test]
async fn should_check_whose_token_it_is_before_an_agent_moves_one() {
    for (owner, kind, phrase) in [
        ("sam", DeviceKind::Person, "is not an agent's"),
        ("ana", DeviceKind::Agent, "belongs to ana"),
    ] {
        let service = TestService::new(&["sam", "ana"]);
        let token = service.token(owner, "other", kind);
        let hub = Hub::new(
            Service::Ready(service.client(&token)),
            Some(LocalRegister::in_memory(login("sam"), DeviceKind::Agent).unwrap()),
            Outbox::in_memory().unwrap(),
            login("sam"),
        );
        let held = file(&hub, "held", kept_local(filing_for("sam"))).await;
        let stopped = hub
            .move_to_team_by_agent(&held.decision.id, held.decision.version, as_agent())
            .await
            .unwrap_err();
        assert_eq!(stopped.reach, MoveReach::Nothing);
        let error = api(stopped.error);
        assert_eq!(error.code, ErrorCode::NotAllowed);
        assert!(error.message.contains(phrase), "{}", error.message);
        assert_eq!(service.calls(), vec!["whoAmI"]);
        assert!(is_open_here(&hub, &held.decision.id).await);
    }
    // A person's own hub has its own way.
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Person);
    let held = file(&hub, "held", kept_local(filing_for("sam"))).await;
    let stopped = hub
        .move_to_team_by_agent(&held.decision.id, held.decision.version, as_agent())
        .await
        .unwrap_err();
    assert_eq!(api(stopped.error).code, ErrorCode::NotAllowed);
    assert!(service.seen().len() <= 1 && service.decisions().is_empty());
}

#[tokio::test]
async fn should_queue_and_change_nothing_when_an_agents_move_reaches_no_service() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Agent);
    let held = file(&hub, "held", kept_local(filing_for("sam"))).await;
    let (id, version) = (held.decision.id.clone(), held.decision.version);
    service.set_reachable(false);
    let stopped = hub
        .move_to_team_by_agent(&id, version, as_agent())
        .await
        .unwrap_err();
    assert_eq!(stopped.reach, MoveReach::Nothing);
    assert_eq!(
        unavailable(stopped.error).state,
        ConnectionState::Unreachable
    );
    service.set_reachable(true);
    assert_eq!(hub.outbox().count().await.unwrap(), 0);
    assert_eq!(
        hub.read(&id).await.unwrap().decision.decision,
        held.decision
    );
    assert!(service.decisions().is_empty());
}

#[tokio::test]
async fn should_finish_an_agents_move_that_stopped_after_the_team_filing() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Agent);
    let held = file(&hub, "held", kept_local(filing_for("sam"))).await;
    let (id, version) = (held.decision.id.clone(), held.decision.version);

    // The service files it and its answer is lost on the way back.
    service.lose_answers_of(&["fileDecision"]);
    let stopped = hub
        .move_to_team_by_agent(&id, version, as_agent())
        .await
        .unwrap_err();
    assert_eq!(stopped.reach, MoveReach::Unknown);
    assert_eq!(service.decisions().len(), 1);
    assert!(is_open_here(&hub, &id).await);
    service.lose_answers_of(&[]);

    // Made again: the same team decision, with its mark, and it is closed
    // here.
    let moved = hub
        .move_to_team_by_agent(&id, version, as_agent())
        .await
        .unwrap();
    assert_eq!(moved.id, DecisionId::service(1));
    assert!(!moved.already_moved && !moved.text_differs);
    assert!(moved.decision.unwrap().decision.moved_by_agent.is_some());
    assert_eq!(service.decisions().len(), 1);
    assert!(!is_open_here(&hub, &id).await);

    // One that was edited here between the two tries: the team's keeps the
    // words of the first, and whoever asked is told.
    let other = file(
        &hub,
        "other",
        kept_local(asking(filing_for("sam"), "Which region?")),
    )
    .await;
    let id = other.decision.id.clone();
    service.lose_answers_of(&["fileDecision"]);
    hub.move_to_team_by_agent(&id, other.decision.version, as_agent())
        .await
        .unwrap_err();
    service.lose_answers_of(&[]);
    let edited = hub
        .update(
            &id,
            UpdateDecisionRequest {
                expected_version: other.decision.version,
                changes: vec![FieldChange::Question("Which region first?".to_owned())],
            },
        )
        .await
        .unwrap()
        .decision
        .decision;
    let moved = hub
        .move_to_team_by_agent(&id, edited.version, as_agent())
        .await
        .unwrap();
    assert!(moved.text_differs);
    assert_eq!(moved.decision.unwrap().decision.question, "Which region?");
    assert_eq!(service.decisions().len(), 2);
}

#[tokio::test]
async fn should_say_where_it_is_when_the_one_here_could_not_be_marked() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Agent);
    let held = file(&hub, "held", kept_local(filing_for("sam"))).await;
    // Sam edits it in the app between the look and the mark.
    let edited = hub
        .update(
            &held.decision.id,
            UpdateDecisionRequest {
                expected_version: held.decision.version,
                changes: vec![FieldChange::CannotBeUndone(true)],
            },
        )
        .await
        .unwrap()
        .decision
        .decision;
    let stopped = hub
        .carry_to_team(
            &held.decision,
            Visibility::Team,
            Some((&as_agent(), "this computer")),
        )
        .await
        .unwrap_err();
    assert_eq!(stopped.reach, MoveReach::Filed(DecisionId::service(1)));
    assert_eq!(api(stopped.error).code, ErrorCode::VersionConflict);
    assert!(is_open_here(&hub, &edited.id).await);
    // Tried at the old version, it is refused before anything is filed. That
    // says nothing about the first try, which did file it.
    let refused = hub
        .move_to_team_by_agent(&edited.id, held.decision.version, as_agent())
        .await
        .unwrap_err();
    assert_eq!(refused.reach, MoveReach::Nothing);
    assert_eq!(service.decisions().len(), 1);
    // The same move at the version it has now finishes it, and says that
    // the two do not read the same.
    let moved = hub
        .move_to_team_by_agent(&edited.id, edited.version, as_agent())
        .await
        .unwrap();
    assert_eq!(moved.id, DecisionId::service(1));
    assert!(moved.text_differs);
    assert_eq!(service.decisions().len(), 1);
    assert!(!is_open_here(&hub, &edited.id).await);
}

#[tokio::test]
async fn should_say_that_a_move_is_done_when_only_the_last_look_fails() {
    let service = TestService::new(&["sam"]);
    for kind in [DeviceKind::Agent, DeviceKind::Person] {
        let hub = hub_of(&service, "sam", kind);
        let held = file(&hub, kind_name(kind), kept_local(filing_for("sam"))).await;
        let (id, version) = (held.decision.id.clone(), held.decision.version);
        service.set_busy(&["readDecision", "addComment"]);
        let there = match kind {
            DeviceKind::Agent => hub
                .move_to_team_by_agent(&id, version, as_agent())
                .await
                .unwrap()
                .decision
                .unwrap(),
            _ => {
                hub.move_to_team(&id, version, Visibility::Team)
                    .await
                    .unwrap()
                    .decision
            }
        };
        service.set_busy(&[]);
        assert_eq!(there.decision.question, held.decision.question);
        assert!(!is_open_here(&hub, &id).await);
    }
}

fn kind_name(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Agent => "agent",
        _ => "person",
    }
}

#[tokio::test]
async fn should_move_one_to_its_readers_for_an_agent_without_the_whole_team_seeing_it() {
    let service = TestService::new(&["sam", "ana"]);
    let hub = hub_of(&service, "sam", DeviceKind::Agent);
    let mut filing = kept_local(filing_for("sam"));
    filing.why_it_matters = "The vulnerability is not public.".to_owned();
    let held = file(&hub, "finding", filing).await.decision;
    // For the whole team it needs the person's words. Nothing was sent.
    service.forget_seen();
    let stopped = hub
        .move_to_team_by_agent(&held.id, held.version, as_agent())
        .await
        .unwrap_err();
    assert_eq!(api(stopped.error).code, ErrorCode::InvalidInput);
    assert!(service.seen().is_empty());

    let restricted = AgentMove {
        to: Visibility::Restricted,
        ..as_agent()
    };
    let moved = hub
        .move_to_team_by_agent(&held.id, held.version, restricted)
        .await
        .unwrap();
    assert!(moved.id.says_restricted());
    let there = moved.decision.unwrap().decision;
    assert_eq!(there.visibility, Visibility::Restricted);
    assert!(there.moved_by_agent.is_some());
    assert!(!is_open_here(&hub, &held.id).await);
    // Ana is no DCG team member, so to her there is none.
    let anas = hub_of(&service, "ana", DeviceKind::Person);
    assert_eq!(
        api(anas.read(&moved.id).await.unwrap_err()).code,
        ErrorCode::NotFound
    );
}

#[tokio::test]
async fn should_preview_a_move_without_asking_the_service_anything() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Agent);
    let local = local_with_everything(&service, &hub).await;
    service.forget_seen();
    let (held, preview) = hub
        .preview_move(&local.decision.id, Visibility::Team)
        .await
        .unwrap();
    assert_eq!(held, local.decision);
    assert_eq!(preview.filing, team_filing(&held));
    assert!(service.seen().is_empty());
    // For either kind of readers, and never for this computer.
    for to in [Visibility::Team, Visibility::Restricted] {
        let (_, preview) = hub.preview_move(&held.id, to).await.unwrap();
        assert_eq!(preview.filing, service_filing(&held, to));
    }
    assert_eq!(
        api(hub
            .preview_move(&held.id, Visibility::Local)
            .await
            .unwrap_err())
        .code,
        ErrorCode::InvalidTransition
    );
    assert!(service.seen().is_empty());
    // It is what is filed, word for word.
    let moved = hub
        .move_to_team_by_agent(&held.id, held.version, as_agent())
        .await
        .unwrap()
        .decision
        .unwrap()
        .decision;
    let mut filed = team_filing(&moved);
    filed.visibility = preview.filing.visibility;
    assert_eq!(filed, preview.filing);
    let error = api(hub
        .preview_move(&DecisionId::service(1), Visibility::Team)
        .await
        .unwrap_err());
    assert_eq!(error.code, ErrorCode::InvalidTransition);
}

#[tokio::test]
async fn should_let_core_decide_a_replacement_across_stores() {
    // What `move_to_team` relies on: a local decision may be replaced
    // by a team one, and never the other way round.
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Person);
    let local = file(&hub, "local", kept_local(filing_for("sam"))).await;
    let team = file(&hub, "team", filing_for("sam")).await;
    let error = api(hub
        .replace(
            &team.decision.id,
            ReplaceRequest {
                expected_version: team.decision.version,
                by: local.decision.id.clone(),
                reason: None,
                thread: None,
            },
        )
        .await
        .unwrap_err());
    assert_eq!(error.code, ErrorCode::InvalidTransition);
    let replaced = hub
        .replace(
            &local.decision.id,
            ReplaceRequest {
                expected_version: local.decision.version,
                by: team.decision.id.clone(),
                reason: None,
                thread: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        replaced.decision.decision.status,
        Status::Replaced {
            by: team.decision.id.clone()
        }
    );
}

// ----------------------------------------------------------------------
// When the service cannot be used.

#[tokio::test]
async fn should_keep_this_computer_working_whatever_the_service_does() {
    let service = TestService::new(&["sam"]);
    let token = service.token("sam", "Mac", DeviceKind::Person);
    let revoked = DeviceToken::new("dcs_a-token-the-service-never-made-000000000000".to_owned());
    let cases = [
        (Service::NotSetUp, ConnectionState::NotSetUp, true),
        (Service::SignedOut, ConnectionState::SignedOut, true),
        (
            Service::Ready(service.client(&revoked)),
            ConnectionState::SignedOut,
            true,
        ),
        (
            Service::Ready(service.client(&token)),
            ConnectionState::Unreachable,
            false,
        ),
    ];
    for (way, expected, reachable) in cases {
        service.set_reachable(reachable);
        let hub = Hub::new(
            way,
            Some(LocalRegister::in_memory(login("sam"), DeviceKind::Person).unwrap()),
            Outbox::in_memory().unwrap(),
            login("sam"),
        );

        // Local decisions work.
        let filed = file(&hub, "local", kept_local(filing_for("sam"))).await;
        assert_eq!(filed.decision.id, DecisionId::local(1));
        assert_eq!(
            hub.read(&filed.decision.id)
                .await
                .unwrap()
                .decision
                .decision
                .id,
            filed.decision.id
        );

        // A call that needs the service says which of the three it is.
        let missing = unavailable(hub.read(&DecisionId::service(1)).await.unwrap_err());
        assert_eq!(missing.state, expected, "{expected:?}");
        assert!(!missing.message.is_empty());
        assert_eq!(hub.connection_state(), expected);
        let checked = hub.check_connection().await;
        assert_eq!(checked.state, expected);
        assert_eq!(checked.me, None);
        assert_eq!(checked.message.as_deref(), Some(missing.message.as_str()));
        assert_eq!(
            checked.address.is_some(),
            matches!(hub.inner.service, Service::Ready(_))
        );
        let error = unavailable(hub.people().await.unwrap_err());
        assert_eq!(error.state, expected);

        // Lists show this computer's part and say the team's is missing.
        let needs_me = hub.needs_me().await.unwrap();
        assert_eq!(
            needs_me.team_missing.as_ref().map(|m| m.state),
            Some(expected)
        );
        let listed = hub.list(ListDecisionsQuery::default()).await.unwrap();
        assert_eq!(ids(&listed.value.items), vec!["L-1"]);
        assert_eq!(
            listed.team_missing.as_ref().map(|m| m.state),
            Some(expected)
        );
        let found = hub
            .find(FindDecisionsQuery {
                text: "host".to_owned(),
                ..FindDecisionsQuery::default()
            })
            .await
            .unwrap();
        assert_eq!(ids(&found.value.decisions), vec!["L-1"]);
        assert_eq!(found.team_missing.map(|m| m.state), Some(expected));
        assert!(
            hub.events(ListEventsQuery::default())
                .await
                .unwrap()
                .team_missing
                .is_some()
        );
        assert!(hub.list_jobs(true).await.unwrap().team_missing.is_some());

        // "Who am I" answers with the person the hub was opened for.
        let me = hub.who_am_i().await.unwrap();
        assert_eq!(me.login, login("sam"));
        assert!(!me.admin);
        assert_eq!(me.device, None);

        // As the contract's error body, for the UI.
        let body = HubError::Unavailable(missing).into_api_error();
        let code = if expected == ConnectionState::SignedOut {
            ErrorCode::Unauthorized
        } else {
            ErrorCode::Unavailable
        };
        assert_eq!(body.code, code);
    }
    service.set_reachable(true);
    assert_eq!(
        serde_json::to_string(&[
            ConnectionState::Connected,
            ConnectionState::SignedOut,
            ConnectionState::Unreachable,
            ConnectionState::NotSetUp
        ])
        .unwrap(),
        r#"["connected","signedOut","unreachable","notSetUp"]"#
    );
}

#[tokio::test]
async fn should_fail_a_merged_read_on_a_device_with_nothing_to_show() {
    let phone = Hub::new(
        Service::NotSetUp,
        None,
        Outbox::in_memory().unwrap(),
        login("sam"),
    );
    assert_eq!(
        unavailable(phone.needs_me().await.unwrap_err()).state,
        ConnectionState::NotSetUp
    );
    assert_eq!(
        unavailable(phone.list(ListDecisionsQuery::default()).await.unwrap_err()).state,
        ConnectionState::NotSetUp
    );
    assert_eq!(
        unavailable(
            phone
                .find(FindDecisionsQuery {
                    text: "host".to_owned(),
                    ..FindDecisionsQuery::default()
                })
                .await
                .unwrap_err()
        )
        .state,
        ConnectionState::NotSetUp
    );
}

#[tokio::test]
async fn should_say_connected_once_the_service_answers_again() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Person);
    assert_eq!(hub.connection_state(), ConnectionState::Connected);
    service.set_reachable(false);
    hub.people().await.unwrap_err();
    assert_eq!(hub.connection_state(), ConnectionState::Unreachable);
    service.set_reachable(true);
    let checked = hub.check_connection().await;
    assert_eq!(checked.state, ConnectionState::Connected);
    assert_eq!(checked.message, None);
    let me = checked.me.unwrap();
    assert_eq!(me.login, login("sam"));
    assert_eq!(me.device.unwrap().kind, DeviceKind::Person);
    assert_eq!(checked.address.as_deref(), Some(testing::TEST_ADDRESS));
    // A refusal is an answer: the service is there.
    api(hub.read(&DecisionId::service(99)).await.unwrap_err());
    assert_eq!(hub.connection_state(), ConnectionState::Connected);
}

// ----------------------------------------------------------------------
// Failures that pass by themselves.

#[test]
fn should_say_which_failures_pass_by_themselves() {
    // The service gave no answer.
    assert!(can_wait(&HubError::Unavailable(Unavailable::unreachable())));
    // It answered that it cannot answer right now, or asked for a pause.
    assert!(can_wait(&HubError::Api(ApiError::new(
        ErrorCode::Unavailable,
        "The register cannot answer right now.",
    ))));
    assert!(can_wait(&HubError::Api(ApiError::rate_limited(30))));
    // Every other answer is the register's word on what was asked.
    for code in [
        ErrorCode::NotFound,
        ErrorCode::VersionConflict,
        ErrorCode::NotAllowed,
        ErrorCode::NotTheDecider,
        ErrorCode::InvalidTransition,
        ErrorCode::InvalidInput,
        ErrorCode::Unauthorized,
    ] {
        assert!(
            !can_wait(&HubError::Api(ApiError::new(code, "No."))),
            "{code}"
        );
    }
    // Not signed in and not set up do not pass by waiting, and neither
    // does a failure nobody can name.
    for missing in [
        Unavailable::not_set_up(),
        Unavailable::no_token(),
        Unavailable::token_refused(),
    ] {
        assert!(!can_wait(&HubError::Unavailable(missing)));
    }
    assert!(!can_wait(&HubError::Failed("broken".to_owned())));
}

#[tokio::test]
async fn should_read_a_busy_service_as_a_failure_that_passes() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Person);
    // The service answers 503 with its own error body, as it does when
    // its database is busy.
    service.set_busy(&["listPeople"]);
    let busy = hub.people().await.unwrap_err();
    assert_eq!(api(busy.clone()).code, ErrorCode::Unavailable);
    assert!(can_wait(&busy));
    // A plain refusal does not pass.
    let refused = hub.read(&DecisionId::service(99)).await.unwrap_err();
    assert!(!can_wait(&refused));
    service.set_busy(&[]);
    hub.people().await.unwrap();
}

// ----------------------------------------------------------------------
// The outbox, through the hub.

#[tokio::test(start_paused = true)]
async fn should_queue_a_filing_the_service_cannot_be_reached_for_and_send_it_later() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Agent);
    service.set_reachable(false);

    let queued = hub
        .file(file_request("first", filing_for("sam")))
        .await
        .unwrap();
    assert_eq!(queued, Filed::Queued { key: key("first") });
    // The same filing again, as an agent that retries: still one.
    let again = hub
        .file(file_request("first", filing_for("sam")))
        .await
        .unwrap();
    assert_eq!(again, Filed::Queued { key: key("first") });
    let draft = hub
        .file_draft(FileDraftRequest {
            key: key("draft"),
            filing: filing_for("sam"),
            source_thread: thread("t-swept"),
            quote: "Should this run on a plain server?".to_owned(),
        })
        .await
        .unwrap();
    assert_eq!(draft, Filed::Queued { key: key("draft") });
    assert_eq!(hub.outbox().count().await.unwrap(), 2);
    // A local filing never waits for the service: it is filed here.
    let local = hub
        .file(file_request("local", kept_local(filing_for("sam"))))
        .await
        .unwrap();
    assert!(matches!(local, Filed::Done(_)));

    // The service is back. The next call that reaches it, thirty seconds
    // or more after the last attempt, sends what waits first.
    service.set_reachable(true);
    hub.who_am_i().await.unwrap();
    assert_eq!(
        hub.outbox().count().await.unwrap(),
        2,
        "too soon to flush again"
    );
    tokio::time::advance(crate::outbox::FLUSH_EVERY).await;
    let later = file(&hub, "second", asking(filing_for("sam"), "Which region?")).await;
    assert_eq!(hub.outbox().count().await.unwrap(), 0);
    // The queued filing was sent before the new one: it has the lower id.
    assert_eq!(later.decision.id, DecisionId::service(2));
    let held = service.decisions();
    assert_eq!(held.len(), 2);
    assert_eq!(held[0].question, "Which host should the service run on?");
    assert_eq!(held[0].filed_by.thread, Some(thread("t-filer")));
    let drafts = hub.inbox(ListDraftsQuery::default()).await.unwrap().value;
    assert_eq!(drafts.items.len(), 1);
}

#[tokio::test]
async fn should_refuse_a_filing_the_service_asks_to_wait_with_and_queue_nothing() {
    // One filing an hour, for this test.
    let mut options = testing::roomy();
    options.rates.filings.max = 1;
    let service = TestService::with_options(&["sam"], options);
    let hub = hub_of(&service, "sam", DeviceKind::Agent);
    file(&hub, "first", filing_for("sam")).await;
    // The second is one too many. Whoever filed is told so, as before:
    // it is not kept to be sent later behind their back.
    let second = hub
        .file(file_request(
            "second",
            asking(filing_for("sam"), "Which region?"),
        ))
        .await;
    match second {
        Err(HubError::Api(refused)) => assert_eq!(refused.code, ErrorCode::RateLimited),
        other => panic!("expected the service's refusal, got {other:?}"),
    }
    assert_eq!(hub.outbox().count().await.unwrap(), 0);
    assert_eq!(service.decisions().len(), 1);
}

#[tokio::test]
async fn should_flush_on_request_and_keep_what_the_service_refuses() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Agent);
    service.set_reachable(false);
    hub.file(file_request("good", filing_for("sam")))
        .await
        .unwrap();
    hub.file(file_request(
        "bad",
        asking(filing_for("nobody-here"), "Who decides this?"),
    ))
    .await
    .unwrap();
    let stopped = hub.flush().await.unwrap();
    assert!(stopped.sent.is_empty());
    assert_eq!(stopped.waiting, 2);
    assert!(matches!(stopped.stopped, Some(ClientError::Unreachable(_))));
    assert_eq!(hub.connection_state(), ConnectionState::Unreachable);

    service.set_reachable(true);
    let report = hub.flush().await.unwrap();
    assert_eq!(report.sent.len(), 1);
    assert_eq!(report.sent[0].id, "D-1");
    assert_eq!(report.refused.len(), 1);
    assert_eq!(report.waiting, 0);
    assert_eq!(hub.connection_state(), ConnectionState::Connected);
    // The refused one is not lost: it is kept, with the reason.
    let refused = hub.outbox().refused().await.unwrap();
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0].request.question(), "Who decides this?");
    assert_eq!(refused[0].error.code, ErrorCode::InvalidInput);

    // With no service to send to, there is nothing a flush can do.
    let nowhere = Hub::new(
        Service::NotSetUp,
        None,
        Outbox::in_memory().unwrap(),
        login("sam"),
    );
    assert_eq!(
        unavailable(nowhere.flush().await.unwrap_err()).state,
        ConnectionState::NotSetUp
    );
    // A team filing with no service set up is refused, not kept: there
    // is no address it could ever be sent to.
    let error = unavailable(
        nowhere
            .file(file_request("team", filing_for("sam")))
            .await
            .unwrap_err(),
    );
    assert_eq!(error.state, ConnectionState::NotSetUp);
    assert_eq!(nowhere.outbox().count().await.unwrap(), 0);
}

#[tokio::test]
async fn should_not_queue_what_the_service_refuses_outright() {
    let service = TestService::new(&["sam"]);
    let hub = hub_of(&service, "sam", DeviceKind::Agent);
    let error = api(hub
        .file(file_request(
            "bad",
            asking(filing_for("nobody-here"), "Who decides this?"),
        ))
        .await
        .unwrap_err());
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert_eq!(hub.outbox().count().await.unwrap(), 0);
}

// ----------------------------------------------------------------------
// Changes.

async fn next_change(feed: &mut ChangeFeed) -> HubChange {
    tokio::time::timeout(Duration::from_secs(20), feed.next())
        .await
        .expect("a change in time")
        .expect("the feed is open")
}

#[tokio::test(start_paused = true)]
async fn should_see_changes_another_program_makes_to_this_computers_register() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("local.sqlite3");
    // The app: no service, the local register in a file.
    let app = Hub::new(
        Service::NotSetUp,
        Some(LocalRegister::open(&path, login("sam"), DeviceKind::Person).unwrap()),
        Outbox::in_memory().unwrap(),
        login("sam"),
    );
    // Something filed before the app started following is not reported.
    file(&app, "before", kept_local(filing_for("sam"))).await;
    let mut feed = app.changes().await;

    // The tool, another process: its own engine on the same file. The app
    // is told nothing of it, and finds it by asking the file.
    let tool = Hub::new(
        Service::NotSetUp,
        Some(LocalRegister::open(&path, login("sam"), DeviceKind::Agent).unwrap()),
        Outbox::in_memory().unwrap(),
        login("sam"),
    );
    let started = tokio::time::Instant::now();
    let filed = file(
        &tool,
        "from-the-tool",
        asking(kept_local(filing_for("sam")), "Filed by the tool?"),
    )
    .await;
    assert_eq!(filed.decision.id, DecisionId::local(2));
    let change = next_change(&mut feed).await;
    assert!(started.elapsed() <= LOCAL_POLL + Duration::from_secs(1));
    match change {
        HubChange::Change {
            store: StoreKind::Local,
            event: ChangeEvent::Decision {
                decision, change, ..
            },
        } => {
            assert_eq!(decision, DecisionId::local(2));
            assert_eq!(change, ChangeKind::Filed);
        }
        other => panic!("{other:?}"),
    }
    // Every change is reported once, in order, and only for L-2.
    let mut last = 0;
    let mut seen = 1;
    while let Ok(Some(HubChange::Change { event, .. })) =
        tokio::time::timeout(Duration::from_secs(5), feed.next()).await
    {
        assert!(event.seq() > last);
        last = event.seq();
        assert!(
            matches!(&event, ChangeEvent::Decision { decision, .. } if decision == &DecisionId::local(2))
        );
        seen += 1;
    }
    assert_eq!(
        seen, 1,
        "the filing, and no grading job: nobody asked for one"
    );

    // A change the app makes itself is reported without waiting.
    let before = tokio::time::Instant::now();
    app.comment(
        &DecisionId::local(1),
        AddCommentRequest {
            kind: Default::default(),
            text: "Seen.".to_owned(),
        },
    )
    .await
    .unwrap();
    let change = next_change(&mut feed).await;
    assert!(before.elapsed() < LOCAL_POLL);
    assert!(matches!(
        change,
        HubChange::Change {
            store: StoreKind::Local,
            event: ChangeEvent::Decision {
                change: ChangeKind::Commented,
                ..
            }
        }
    ));
}

#[tokio::test]
async fn should_report_the_services_changes_and_how_reaching_it_goes() {
    let service = TestService::new(&["sam", "ana"]);
    let hub = hub_of(&service, "sam", DeviceKind::Person);
    let mut feed = hub.changes().await;
    // The stream is open once the service has been asked for it.
    tokio::time::timeout(Duration::from_secs(10), async {
        while !service.calls().contains(&"changeStream") {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the stream was opened");
    tokio::time::sleep(Duration::from_millis(200)).await;

    // Someone else files in the team register.
    let anas = hub_of(&service, "ana", DeviceKind::Person);
    let filed = file(&anas, "anas", filing_for("sam")).await;
    let change = next_change(&mut feed).await;
    match change {
        HubChange::Change {
            store: StoreKind::Service,
            event: ChangeEvent::Decision {
                decision, change, ..
            },
        } => {
            assert_eq!(decision, filed.decision.id);
            assert_eq!(change, ChangeKind::Filed);
        }
        other => panic!("{other:?}"),
    }

    // The network goes: the feed says so, once.
    service.set_reachable(false);
    loop {
        match next_change(&mut feed).await {
            HubChange::Connection(state) => {
                assert_eq!(state, ConnectionState::Unreachable);
                break;
            }
            HubChange::Change { .. } => {}
        }
    }
    assert_eq!(hub.connection_state(), ConnectionState::Unreachable);
    // And comes back: the feed says that too, and changes arrive again.
    service.set_reachable(true);
    loop {
        match next_change(&mut feed).await {
            HubChange::Connection(state) => {
                assert_eq!(state, ConnectionState::Connected);
                break;
            }
            HubChange::Change { .. } => {}
        }
    }
    file(&anas, "second", asking(filing_for("sam"), "Which region?")).await;
    loop {
        if let HubChange::Change {
            event: ChangeEvent::Decision { decision, .. },
            ..
        } = next_change(&mut feed).await
            && decision == DecisionId::service(2)
        {
            break;
        }
    }
    // Dropping the feed ends the stream: no further request is made.
    drop(feed);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let opened = service
        .seen()
        .iter()
        .filter(|(method, path)| *method == Method::Get && path == "/api/v1/stream")
        .count();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let after = service
        .seen()
        .iter()
        .filter(|(method, path)| *method == Method::Get && path == "/api/v1/stream")
        .count();
    assert_eq!(opened, after);
}
