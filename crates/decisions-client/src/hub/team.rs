//! Moving a decision between this computer and the team's register.
//!
//! It is the one way the text of a local decision leaves this
//! computer. A person takes the step in the app ([`Hub::move_to_team`]). A
//! tool for agents takes it for its person, who asked for that decision to
//! be moved ([`Hub::move_to_team_by_agent`]), within the limits core sets
//! ([`check_move_by_agent`]). Nothing calls either by itself.
//!
//! The other way ([`Hub::keep_locally`]) is a person's step only. It copies
//! the decision here and closes the one in the service, which whoever could
//! read it can go on reading: nothing is ever erased there.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use decisions_core::agent::check_person;
use decisions_core::api::{
    AddCommentRequest, ApiError, ChangeTypeRequest, DecisionResponse, DecisionView, DeviceKind,
    Empty, ErrorCode, FileDecisionRequest, ReplaceRequest, WithdrawRequest,
};
use decisions_core::decision::{Decision, Visibility};
use decisions_core::ids::{DecisionId, IdempotencyKey, StoreKind, ThreadId};
use decisions_core::link::LinkTarget;
use decisions_core::moving::{
    KEPT_LOCALLY_REASON, MovePreview, MovedFrom, StaysBehind, already_moved, check_keep_locally,
    check_move_by_agent, kept_locally_note, local_filing, moved_note, moved_reason, service_filing,
    stays_behind, team_filing,
};
use decisions_core::port;
use decisions_core::status::Status;
use sha2::{Digest, Sha256};

use super::{ConnectionState, Hub, HubError};

/// What an agent's hub is told it cannot do when it takes the person's
/// step.
const MOVE_TO_TEAM: &str = "moveToTeam";

/// The same for taking one off the team's register.
const KEEP_LOCALLY: &str = "keepLocally";

/// The key the team filing of a local decision is made with: the
/// same for every retry of the same move, and different for any other
/// decision, also one with the same `L-` id on another computer. It is
/// made from what never changes about the decision: its id, the moment it
/// was filed, and who filed it.
pub(crate) fn move_key(decision: &Decision) -> Result<IdempotencyKey, HubError> {
    let mut hash = Sha256::new();
    // As its store files it: a decision of the service can change its letter.
    hash.update(decision.id.key().as_bytes());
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
    IdempotencyKey::parse(&format!("move:{}:{digest}", decision.id.key()))
        .map_err(|error| HubError::Failed(error.to_string()))
}

/// The key the copy on this computer is filed with: [`move_key`], and after
/// a copy that was closed again another one, made from that copy's id.
fn keep_key(
    decision: &Decision,
    closed_before: Option<&DecisionId>,
) -> Result<IdempotencyKey, HubError> {
    let key = move_key(decision)?;
    match closed_before {
        None => Ok(key),
        Some(copy) => IdempotencyKey::parse(&format!("{key}:after:{copy}"))
            .map_err(|error| HubError::Failed(error.to_string())),
    }
}

/// What an agent says when it moves a decision for its person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentMove {
    /// Who can read it from now on: the whole team, or a restricted
    /// decision's readers.
    pub to: Visibility,
    /// The T3 Code thread it runs in, when it runs in one.
    pub thread: Option<ThreadId>,
    /// The person's own words that confirm this one by name. Needed when
    /// its wording suggests that it holds something that is not public.
    pub person_said: Option<String>,
}

/// A decision that is in the team's register now.
#[derive(Debug, Clone, PartialEq)]
pub struct MovedToTeam {
    /// The team decision's id.
    pub id: DecisionId,
    /// The team decision. `None` only when the one on this computer had
    /// already been replaced by it and the service could not say more.
    pub decision: Option<DecisionView>,
    /// True when the one on this computer had already been replaced by it.
    /// This call sent and changed nothing.
    pub already_moved: bool,
    /// True when an earlier try had filed it and what it filed is not what
    /// the decision on this computer said now: one of the two was edited in
    /// between. The team's was left as it is.
    pub text_differs: bool,
    /// What stayed on this computer with the decision there.
    pub stays_behind: Vec<StaysBehind>,
}

/// How far a move got before it stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveReach {
    /// This try filed nothing. An earlier one may have: a move that got no
    /// clear answer, was edited and is refused now, for one.
    Nothing,
    /// The service gave no clear answer to the filing. The text may have
    /// arrived. The same move can be made again: it is filed once.
    Unknown,
    /// It is filed as this team decision, and the one on this computer is
    /// not marked yet. The same move, made again, finishes it.
    Filed(DecisionId),
}

/// A move that stopped: why, and how far it got.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{error}")]
pub struct MoveStopped {
    /// Why.
    pub error: HubError,
    /// How far it got.
    pub reach: MoveReach,
}

impl MoveStopped {
    /// Stopped before anything was sent.
    fn before(error: impl Into<HubError>) -> Self {
        Self {
            error: error.into(),
            reach: MoveReach::Nothing,
        }
    }

    /// The filing failed: whether it may have arrived is read from how.
    fn at_filing(error: HubError) -> Self {
        let refused = match &error {
            // The service said no. "Cannot answer right now" is no answer.
            HubError::Api(error) => error.code != ErrorCode::Unavailable,
            // No token, or one the service does not know: it read nothing.
            HubError::Unavailable(missing) => missing.state != ConnectionState::Unreachable,
            HubError::Failed(_) => false,
        };
        Self {
            error,
            reach: if refused {
                MoveReach::Nothing
            } else {
                MoveReach::Unknown
            },
        }
    }
}

/// True when the team decision an earlier try filed no longer says what a
/// move of `held` would file now. What apps note on links by themselves is
/// left aside, and so is who added an option: a filing makes every one the
/// filer's.
fn text_differs(held: &Decision, filed: &Decision) -> bool {
    let plain = |decision: &Decision| {
        let mut filing = team_filing(decision);
        for option in &mut filing.options {
            option.source = Default::default();
        }
        for link in &mut filing.links {
            match &mut link.target {
                LinkTarget::PullRequest { observed, .. } => *observed = None,
                LinkTarget::Work { started, .. } => *started = None,
                _ => {}
            }
        }
        filing
    };
    plain(held) != plain(filed)
}

impl Hub {
    /// Changes who can read a decision: the whole team, DCG team members and
    /// the two it is between, or nobody but its decider, on this computer.
    /// Within the team's register it keeps its number. To or from this
    /// computer it is moved, and gets a new one ([`Hub::move_to_team`],
    /// [`Hub::keep_locally`]). Answers with the decision as it is now.
    pub async fn change_decision_type(
        &self,
        id: &DecisionId,
        request: ChangeTypeRequest,
    ) -> Result<DecisionResponse, HubError> {
        match (id.store(), request.visibility) {
            (StoreKind::Service, Visibility::Local) => {
                self.keep_locally(id, request.expected_version).await
            }
            (StoreKind::Local, to @ (Visibility::Team | Visibility::Restricted)) => {
                self.move_to_team(id, request.expected_version, to).await
            }
            (StoreKind::Local, Visibility::Local) => Err(HubError::Api(ApiError::new(
                ErrorCode::InvalidTransition,
                format!("{id} is on this computer already."),
            ))),
            (StoreKind::Service, _) => self.team::<port::ChangeDecisionType>(id, &request).await,
        }
    }

    /// Takes the decision `id` off the team's register and keeps it on this
    /// computer: files a copy here (a new `L-` id), then withdraws the one in
    /// the service. Answers with the one here.
    ///
    /// Only its decider may, on a device of their own, while it is open. The
    /// one in the service stays readable for whoever can read it now, with
    /// its grading, comments and history. When the service refuses to close
    /// it, the copy here is closed again. When it gives no clear answer the
    /// copy stays, and the same step made again finishes it.
    pub async fn keep_locally(
        &self,
        id: &DecisionId,
        expected_version: u64,
    ) -> Result<DecisionResponse, HubError> {
        check_person(self.local()?.kind(), KEEP_LOCALLY)?;
        let held = self
            .team::<port::ReadDecision>(id, &Empty {})
            .await?
            .decision
            .decision;
        check_keep_locally(&held, self.login(), expected_version)?;
        // The same step made again finds the copy it made before by its key.
        // One that was closed since (the service had refused to close its
        // own) is not used again: the next is filed under a key of its own.
        let mut closed_before = None;
        let filed = loop {
            let filed = self
                .here::<port::FileDecision>(
                    (),
                    FileDecisionRequest {
                        key: keep_key(&held, closed_before.as_ref())?,
                        filing: local_filing(&held),
                        thread: held.filed_by.thread.clone(),
                        moved: None,
                    },
                )
                .await?;
            if filed.decision.decision.status != Status::Withdrawn {
                break filed;
            }
            closed_before = Some(filed.decision.decision.id);
        };
        let copy = filed.decision.decision;
        if !filed.already_existed {
            let _ = self
                .here::<port::AddComment>(
                    copy.id.clone(),
                    AddCommentRequest {
                        kind: Default::default(),
                        text: kept_locally_note(&held),
                    },
                )
                .await;
        }
        let closed = self
            .team::<port::Withdraw>(
                id,
                &WithdrawRequest {
                    expected_version,
                    reason: Some(KEPT_LOCALLY_REASON.to_owned()),
                    thread: None,
                },
            )
            .await;
        if let Err(error) = closed {
            if MoveStopped::at_filing(error.clone()).reach == MoveReach::Nothing {
                // It is still the team's, so there must not be a second one.
                let _ = self
                    .here::<port::Withdraw>(
                        copy.id.clone(),
                        WithdrawRequest {
                            expected_version: copy.version,
                            reason: Some(format!("{} stays in the team's register.", held.id)),
                            thread: None,
                        },
                    )
                    .await;
                return Err(error);
            }
            // The answer may have been lost on its way back: look once.
            let now = self.team::<port::ReadDecision>(id, &Empty {}).await;
            if !now.is_ok_and(|now| now.decision.decision.status == Status::Withdrawn) {
                return Err(error);
            }
        }
        self.here::<port::ReadDecision>(copy.id, Empty {}).await
    }

    /// Moves the local decision `id` to the team's register: files
    /// it in the service for the readers `to` names (a new `D-` or `S-` id),
    /// then marks the one on this computer as replaced by it. Answers with
    /// the one in the service. Its grading stays on this computer, and none is asked for
    /// in the service.
    ///
    /// This is the person's own step: a hub opened for a tool for agents is
    /// refused, and has [`Hub::move_to_team_by_agent`].
    ///
    /// Only the decider may, as for any replacement. `expected_version`
    /// is the version of the local decision the person was looking
    /// at. The step can be tried again after any failure: the team filing
    /// carries a key made from the local decision, so it is filed
    /// once however often this runs, and a move that already finished
    /// answers with the same team decision. When the service cannot be
    /// reached nothing is queued and nothing changes.
    pub async fn move_to_team(
        &self,
        id: &DecisionId,
        expected_version: u64,
        to: Visibility,
    ) -> Result<DecisionResponse, HubError> {
        self.is_on_this_computer(id)?;
        // Refused before anything is read or sent. The table of calls does
        // not say so by itself, because an agent may file and may say that
        // another decision replaced one.
        check_person(self.local()?.kind(), MOVE_TO_TEAM)?;
        let held = self.held_here(id).await?;
        // A move that already finished: answer with where it went.
        if let Some(by) = already_moved(&held) {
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
        let moved = self
            .carry_to_team(&held, to, None)
            .await
            .map_err(|stopped| stopped.error)?;
        // An earlier try that stopped half way may have filed it for other
        // readers than the person names now.
        if let Some(decision) = &moved.decision
            && decision.decision.visibility != to
        {
            let request = ChangeTypeRequest {
                expected_version: decision.decision.version,
                visibility: to,
            };
            return self
                .team::<port::ChangeDecisionType>(&moved.id, &request)
                .await;
        }
        match moved.decision {
            Some(decision) => Ok(DecisionResponse { decision }),
            None => self.team::<port::ReadDecision>(&moved.id, &Empty {}).await,
        }
    }

    /// Moves the local decision `id` to the team's register for the
    /// person an agent works for, who asked for this one to be moved. It
    /// does what [`Hub::move_to_team`] does, can be made again in the same
    /// way, and both decisions say that an agent did it, with the device
    /// and the thread.
    ///
    /// Core says which ones an agent may move ([`check_move_by_agent`]).
    /// That is asked here, before a word is sent, because to the service a
    /// move is a filing like any other. The service is asked who the token
    /// belongs to as well: with a person's own token the team decision
    /// would not say that an agent moved it, and with another person's it
    /// would be filed in their name.
    ///
    /// An earlier try that stopped half way may have filed it for other
    /// readers than `by` names now. Changing that is the person's step, so it
    /// stays as it was filed, and [`MovedToTeam::id`] says which it is.
    pub async fn move_to_team_by_agent(
        &self,
        id: &DecisionId,
        expected_version: u64,
        by: AgentMove,
    ) -> Result<MovedToTeam, MoveStopped> {
        self.is_on_this_computer(id).map_err(MoveStopped::before)?;
        let kind = self.local().map_err(MoveStopped::before)?.kind();
        if kind != DeviceKind::Agent {
            return Err(MoveStopped::before(ApiError::new(
                ErrorCode::NotAllowed,
                "This is how a tool for agents moves a decision. A person moves it themselves.",
            )));
        }
        let held = self.held_here(id).await.map_err(MoveStopped::before)?;
        if let Some(to) = already_moved(&held) {
            // Done before, so nothing is left to do. What the service can
            // say about it is only worth having.
            let read = self.team::<port::ReadDecision>(to, &Empty {}).await;
            return Ok(MovedToTeam {
                id: to.clone(),
                decision: read.ok().map(|read| read.decision),
                already_moved: true,
                text_differs: false,
                stays_behind: Vec::new(),
            });
        }
        check_move_by_agent(
            &held,
            self.login(),
            by.to,
            expected_version,
            by.person_said.as_deref(),
        )
        .map_err(MoveStopped::before)?;
        let computer = self
            .agents_device_on_the_service()
            .await
            .map_err(MoveStopped::before)?;
        self.carry_to_team(&held, by.to, Some((&by, &computer)))
            .await
    }

    /// What moving `id` to the team's register for the readers `to` names
    /// would show there, leave behind and break. Read from this computer's
    /// register alone: nothing is sent. The decision is handed back beside
    /// it, for whoever says what would be refused.
    pub async fn preview_move(
        &self,
        id: &DecisionId,
        to: Visibility,
    ) -> Result<(Decision, MovePreview), HubError> {
        self.is_on_this_computer(id)?;
        if to == Visibility::Local {
            return Err(HubError::Api(ApiError::new(
                ErrorCode::InvalidTransition,
                format!("{id} is on this computer already."),
            )));
        }
        let held = self.held_here(id).await?;
        let preview = MovePreview::for_readers(&held, to);
        Ok((held, preview))
    }

    fn is_on_this_computer(&self, id: &DecisionId) -> Result<(), HubError> {
        if id.store() == StoreKind::Local {
            return Ok(());
        }
        Err(HubError::Api(ApiError::new(
            ErrorCode::InvalidTransition,
            format!("{id} is already in the team register."),
        )))
    }

    async fn held_here(&self, id: &DecisionId) -> Result<Decision, HubError> {
        Ok(self
            .here::<port::ReadDecision>(id.clone(), Empty {})
            .await?
            .decision
            .decision)
    }

    /// The name of the device the service knows this program as, once it
    /// said that the token is an agent's and this person's.
    async fn agents_device_on_the_service(&self) -> Result<String, HubError> {
        let me = self.team::<port::WhoAmI>(&(), &Empty {}).await?;
        let refuse = |why: String| HubError::Api(ApiError::new(ErrorCode::NotAllowed, why));
        match me.device {
            Some(device) if device.kind == DeviceKind::Agent => {
                if &me.login == self.login() {
                    Ok(device.name)
                } else {
                    Err(refuse(format!(
                        "The token in use belongs to {}, and this decision is {}'s. Nothing was sent.",
                        me.login,
                        self.login()
                    )))
                }
            }
            _ => Err(refuse(
                "The token in use is not an agent's, so the team decision would not say that an agent moved it. Nothing was sent."
                    .to_owned(),
            )),
        }
    }

    /// Files the team's copy of `held` and marks the one here as replaced
    /// by it. Whether it may be done has been decided. `agent` is what the
    /// agent said and the name of its device, when an agent does it.
    pub(super) async fn carry_to_team(
        &self,
        held: &Decision,
        to: Visibility,
        agent: Option<(&AgentMove, &str)>,
    ) -> Result<MovedToTeam, MoveStopped> {
        let filed = self
            .team::<port::FileDecision>(
                &(),
                &FileDecisionRequest {
                    key: move_key(held).map_err(MoveStopped::before)?,
                    filing: service_filing(held, to),
                    thread: held.filed_by.thread.clone(),
                    moved: agent.map(|(by, _)| MovedFrom {
                        from: held.id.clone(),
                        thread: by.thread.clone(),
                    }),
                },
            )
            .await
            .map_err(MoveStopped::at_filing)?;
        let id = filed.decision.decision.id.clone();
        if !filed.already_existed {
            // Its history on this computer, as one line on the team
            // decision. Best effort: the move does not fail for it.
            let by = agent.map(|(by, computer)| (computer, by.thread.as_ref()));
            let _ = self
                .team::<port::AddComment>(
                    &id,
                    &AddCommentRequest {
                        kind: Default::default(),
                        text: moved_note(held, by),
                    },
                )
                .await;
        }
        let replaced = self
            .here::<port::Replace>(
                held.id.clone(),
                ReplaceRequest {
                    expected_version: held.version,
                    by: id.clone(),
                    reason: agent
                        .map(|(by, _)| moved_reason(&id, self.login(), by.person_said.as_deref())),
                    thread: agent.and_then(|(by, _)| by.thread.clone()),
                },
            )
            .await;
        if let Err(error) = replaced {
            return Err(MoveStopped {
                error,
                reach: MoveReach::Filed(id),
            });
        }
        // It is done, whether or not the service still answers.
        let decision = match self.team::<port::ReadDecision>(&id, &Empty {}).await {
            Ok(read) => read.decision,
            Err(_) => filed.decision.clone(),
        };
        Ok(MovedToTeam {
            id,
            decision: Some(decision),
            already_moved: false,
            text_differs: filed.already_existed && text_differs(held, &filed.decision.decision),
            stays_behind: stays_behind(held, to),
        })
    }
}
