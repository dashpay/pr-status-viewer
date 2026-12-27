//! Moving a restricted decision to the team's register.
//!
//! It is the one way the text of a restricted decision leaves this
//! computer, and it is only ever a person's step: nothing calls it by
//! itself, and nothing moves a decision the other way.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use decisions_core::agent::check_person;
use decisions_core::api::{
    AddCommentRequest, ApiError, DecisionResponse, Empty, ErrorCode, FileDecisionRequest,
    ReplaceRequest,
};
use decisions_core::decision::{Decision, Visibility};
use decisions_core::filing::NewDecision;
use decisions_core::ids::{DecisionId, IdempotencyKey, StoreKind};
use decisions_core::link::NewLink;
use decisions_core::port;
use decisions_core::status::Status;
use sha2::{Digest, Sha256};

use super::{Hub, HubError};

/// What an agent's hub is told it cannot do when it tries this.
const MOVE_TO_TEAM: &str = "moveToTeam";

/// The key the team filing of a restricted decision is made with: the
/// same for every retry of the same move, and different for any other
/// decision, also one with the same `L-` id on another computer. It is
/// made from what never changes about the decision: its id, the moment it
/// was filed, and who filed it.
pub(crate) fn move_key(decision: &Decision) -> Result<IdempotencyKey, HubError> {
    let mut hash = Sha256::new();
    hash.update(decision.id.as_str().as_bytes());
    hash.update([0]);
    hash.update(decision.created_at.to_rfc3339().as_bytes());
    hash.update([0]);
    hash.update(
        decision
            .filed_by
            .login
            .as_str()
            .to_ascii_lowercase()
            .as_bytes(),
    );
    hash.update([0]);
    if let Some(thread) = &decision.filed_by.thread {
        hash.update(thread.as_str().as_bytes());
    }
    let digest = URL_SAFE_NO_PAD.encode(&hash.finalize()[..18]);
    IdempotencyKey::parse(&format!("move:{}:{digest}", decision.id))
        .map_err(|error| HubError::Failed(error.to_string()))
}

/// The restricted decision as a team filing: its question, options (each
/// kept as it stands), links, picks and "read at" references. What a
/// store gives is left behind (the id, the status, the grading, the
/// history), and so is everything that names another restricted
/// decision, which a team decision may not point at.
pub(crate) fn team_filing(decision: &Decision) -> NewDecision {
    let stays_here = |id: &DecisionId| id.store() == StoreKind::Local;
    NewDecision {
        question: decision.question.clone(),
        why_it_matters: decision.why_it_matters.clone(),
        decider: Some(decision.decider.clone()),
        project: decision.project.clone(),
        area: decision.area.clone(),
        cannot_be_undone: decision.cannot_be_undone,
        grading_depth: decision.grading_depth,
        options: decision.options.clone(),
        author_pick: decision.author_pick.clone(),
        links: decision
            .links
            .iter()
            .filter(|link| {
                !matches!(&link.target,
                    decisions_core::link::LinkTarget::Decision { decision } if stays_here(decision))
            })
            .map(|link| NewLink {
                target: link.target.clone(),
                direction: link.direction,
                on_choice: link.on_choice.clone(),
            })
            .collect(),
        linked_decisions: decision
            .linked_decisions
            .iter()
            .filter(|id| !stays_here(id))
            .cloned()
            .collect(),
        read_at: decision.read_at.clone(),
        due_at: decision.due_at,
        visibility: Visibility::Team,
    }
}

impl Hub {
    /// Moves the restricted decision `id` to the team's register: files
    /// it in the service as a team decision (a new `D-` id, graded there
    /// afresh), then marks the one on this computer as replaced by it.
    /// Answers with the team decision.
    ///
    /// Only the decider may, as for any replacement. `expected_version`
    /// is the version of the restricted decision the person was looking
    /// at. The step can be tried again after any failure: the team filing
    /// carries a key made from the restricted decision, so it is filed
    /// once however often this runs, and a move that already finished
    /// answers with the same team decision. When the service cannot be
    /// reached nothing is queued and nothing changes.
    pub async fn move_to_team(
        &self,
        id: &DecisionId,
        expected_version: u64,
    ) -> Result<DecisionResponse, HubError> {
        if id.store() != StoreKind::Local {
            return Err(HubError::Api(ApiError::new(
                ErrorCode::InvalidTransition,
                format!("{id} is already in the team register."),
            )));
        }
        // A person's step: it is the one way the text of a restricted
        // decision leaves this computer. A hub opened for a tool for agents
        // is refused before anything is read or sent. The table of calls
        // does not say so by itself, because an agent may file and may say
        // that another decision replaced one.
        check_person(self.local()?.kind(), MOVE_TO_TEAM)?;
        let held = self
            .here::<port::ReadDecision>(id.clone(), Empty {})
            .await?
            .decision
            .decision;
        // A move that already finished: answer with where it went.
        if let Status::Replaced { by } = &held.status
            && by.store() == StoreKind::Service
        {
            return self.team::<port::ReadDecision>(by, &Empty {}).await;
        }
        held.check_version(expected_version)
            .map_err(|error| HubError::Api(error.into()))?;
        // Core decides whether this person may replace it, before anything
        // is sent anywhere. The id asked about only stands for "a team
        // decision".
        held.check_move(
            &Status::Replaced {
                by: DecisionId::service(1),
            },
            self.login(),
        )
        .map_err(|error| HubError::Api(error.into()))?;

        let filed = self
            .team::<port::FileDecision>(
                &(),
                &FileDecisionRequest {
                    key: move_key(&held)?,
                    filing: team_filing(&held),
                    thread: held.filed_by.thread.clone(),
                },
            )
            .await?;
        let team_id = filed.decision.decision.id.clone();
        if !filed.already_existed {
            // Its history on this computer, as one line on the team
            // decision. Best effort: the move does not fail for it.
            let _ = self
                .team::<port::AddComment>(
                    &team_id,
                    &AddCommentRequest {
kind: Default::default(),
                        text: format!(
                            "Moved here from a restricted decision on {}'s computer ({id}), first filed on {}.",
                            held.decider,
                            held.created_at.format("%Y-%m-%d")
                        ),
                    },
                )
                .await;
        }
        self.here::<port::Replace>(
            id.clone(),
            ReplaceRequest {
                expected_version,
                by: team_id.clone(),
                reason: None,
                thread: None,
            },
        )
        .await?;
        self.team::<port::ReadDecision>(&team_id, &Empty {}).await
    }
}
