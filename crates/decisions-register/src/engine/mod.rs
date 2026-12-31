//! The engine: every call of the contract, over one SQLite file.
//!
//! Each public method is one call of [`decisions_core::port`]. It takes who
//! is calling, the ids from the path, the request and the current time, and
//! answers with the response or the contract's error. Nothing here reads a
//! clock or speaks HTTP, and every rule about a decision is core's: the
//! engine loads, asks core, and stores what core allowed.

mod access;
mod answer;
mod decisions;
mod expectations;
mod feed;
mod google;
mod grading;
mod grouping;
mod inbox;
mod log;
mod meetings;
mod nudges;
mod questions;
mod roadmap;
mod runs;
#[cfg(test)]
mod tests;
mod work;

use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Mutex, MutexGuard, PoisonError};

use chrono::{DateTime, Utc};
use decisions_core::action::Action;
use decisions_core::agent::{check_call, sees_change};
use decisions_core::api::{ApiError, ChangeEvent, ChangeKind, DecisionView, DeviceKind, ErrorCode};
use decisions_core::decision::{
    Actor, ClosedByAgent, Decision, Level, MovedByAgent, ReadAt, Visibility,
};
use decisions_core::edit::FieldChange;
use decisions_core::event::{Event, EventKind};
use decisions_core::expectation::Expectation;
use decisions_core::filing::NewDecision;
use decisions_core::grading::{GradedBy, Grading};
use decisions_core::ids::{
    CommitSha, DecisionId, DeviceId, DraftId, EpicId, EventId, IdError, JobId, Login, MeetingId,
    Repo, RoadmapRunId, StoreKind,
};
use decisions_core::importance::Register as Index;
use decisions_core::job::{GradingJob, JobState};
use decisions_core::limits::MAX_EVENT_SUMMARY_CHARS;
use decisions_core::link::{Direction, Link, LinkTarget};
use decisions_core::question::Question;
use decisions_core::status::Status;
use decisions_core::validate::Problem;
use rusqlite::{Connection, TransactionBehavior};

pub use access::{Marks, PRELOGIN_LIFETIME, PreLogin, SESSION_LIFETIME};

use crate::fail::{Fail, Run};
use crate::rows::{self, NewEvent, Numbered};
use crate::store::{SqliteStore, StoreError};

/// Who is calling. A transport makes one after it has checked a token or a
/// session ([`Register::authenticate_token`],
/// [`Register::authenticate_session`]); a program that uses the engine
/// directly on a person's own computer makes one for that person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    /// The person.
    pub login: Login,
    /// The device whose token made the call. `None` for a person signed in
    /// through a browser. Only a caller with a device can take work.
    pub device: Option<DeviceId>,
    /// That device's name, for people to read.
    pub computer: Option<String>,
    /// What holds the device's token. A person signed in through a browser
    /// has no device and counts as [`DeviceKind::Person`]. A caller on an
    /// [`DeviceKind::Agent`] device can file decisions and describe them,
    /// and is refused everything [`decisions_core::agent`] denies.
    pub kind: DeviceKind,
    /// True when the caller may add and remove people.
    pub admin: bool,
    /// True when the caller is a DCG team member, who reads every
    /// restricted decision.
    pub dcg: bool,
    /// False for a program from before there were restricted decisions: it
    /// could not read one, so it is answered as if there were none, also
    /// about its own person's.
    pub knows_restricted: bool,
}

impl Caller {
    /// A person without a device and without admin rights.
    pub fn person(login: Login) -> Self {
        Self {
            login,
            device: None,
            computer: None,
            kind: DeviceKind::Person,
            admin: false,
            dcg: false,
            knows_restricted: true,
        }
    }

    /// A person on one of their own computers.
    pub fn on_device(login: Login, device: DeviceId, computer: impl Into<String>) -> Self {
        Self {
            login,
            device: Some(device),
            computer: Some(computer.into()),
            kind: DeviceKind::Person,
            admin: false,
            dcg: false,
            knows_restricted: true,
        }
    }

    /// What a grading this caller hands in says about where it came from:
    /// the person, and the name of the computer that made the call.
    pub(crate) fn graded_by(&self) -> GradedBy {
        GradedBy {
            login: self.login.clone(),
            computer: self.computer.clone(),
        }
    }

    /// The same caller on a device of this kind.
    pub fn with_kind(mut self, kind: DeviceKind) -> Self {
        self.kind = kind;
        self
    }

    /// The same caller with admin rights.
    pub fn with_admin(mut self) -> Self {
        self.admin = true;
        self
    }

    /// The same caller as a DCG team member.
    pub fn with_dcg(mut self) -> Self {
        self.dcg = true;
        self
    }

    /// The same caller through a program that can read restricted decisions,
    /// or one that cannot.
    pub fn knowing_restricted(mut self, knows: bool) -> Self {
        self.knows_restricted = knows;
        self
    }

    /// True when the caller may read `decision`, and so learn that it
    /// exists: core's rule ([`Decision::may_read`]), for a program that can
    /// read its type at all.
    pub(crate) fn may_read(&self, decision: &Decision) -> bool {
        (self.knows_restricted || decision.visibility != Visibility::Restricted)
            && decision.may_read(&self.login, self.dcg)
    }

    /// True when the caller is on a device a tool for agents holds.
    pub fn is_agent(&self) -> bool {
        self.kind == DeviceKind::Agent
    }

    /// Refuses the call named `call` (an endpoint's name) to a caller on
    /// an agent's device when core's table denies it. Every call of the
    /// engine begins here, so the table is the one place that decides.
    pub(crate) fn gate(&self, call: &'static str) -> Result<(), ApiError> {
        check_call(self.kind, call)
    }

    pub(crate) fn actor(&self) -> Actor {
        Actor::person(self.login.clone())
    }

    pub(crate) fn require_admin(&self) -> Run<()> {
        if self.admin {
            Ok(())
        } else {
            Err(Fail::refused(
                ErrorCode::NotAllowed,
                "Only an admin may do this.",
            ))
        }
    }

    /// The caller's device and its name, or a refusal: only a computer
    /// with its own token can take work or report on it.
    pub(crate) fn computer(&self) -> Run<(&DeviceId, &str)> {
        match &self.device {
            Some(device) => Ok((
                device,
                self.computer.as_deref().unwrap_or_else(|| device.as_str()),
            )),
            None => Err(Fail::refused(
                ErrorCode::NotAllowed,
                "Only a computer with its own token can take work.",
            )),
        }
    }
}

/// One change, as the change stream sends it, with who may be told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The change.
    pub event: ChangeEvent,
    /// Set for a change to one person's inbox: only they are told.
    pub only_for: Option<Login>,
    /// Set for a change to a restricted decision: everyone who reads it by
    /// name ([`Decision::named_readers`]). They and DCG team members are
    /// told, and nobody else.
    pub restricted_to: Option<Vec<Login>>,
}

/// Who is told of a change to `decision`, when that is not everyone.
fn restricted_to(decision: &Decision) -> Option<Vec<Login>> {
    (decision.visibility == Visibility::Restricted)
        .then(|| decision.named_readers().into_iter().cloned().collect())
}

impl Change {
    /// The number of this change.
    pub fn seq(&self) -> u64 {
        self.event.seq()
    }

    /// True when `login` may be told about this change.
    pub fn visible_to(&self, login: &Login) -> bool {
        self.only_for.as_ref().is_none_or(|owner| owner == login)
    }

    /// True when `caller` may be told about this change: it is for them,
    /// and core lets a caller on their kind of device see it.
    pub fn visible_to_caller(&self, caller: &Caller) -> bool {
        let may_read = self.restricted_to.as_ref().is_none_or(|people| {
            caller.knows_restricted && (caller.dcg || people.contains(&caller.login))
        });
        may_read && self.visible_to(&caller.login) && sees_change(caller.kind, &self.event)
    }
}

/// What a [`Register::tick`] did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TickReport {
    /// The deferred decisions whose date had come, now brought back.
    pub resumed: Vec<DecisionId>,
    /// The decisions still in draft or grading from before decisions went
    /// straight to their deciders, now handed to their deciders.
    pub handed_over: Vec<DecisionId>,
    /// The decisions whose level by the rules changed.
    pub levels_changed: Vec<DecisionId>,
    /// The meetings whose waiting drafts expired, and were erased.
    pub meetings_expired: Vec<MeetingId>,
}

/// The decisions register: every call of the contract over one store.
///
/// It is synchronous and can be shared between threads; calls run one at a
/// time. A web service runs each call on a blocking thread; a program on a
/// person's own computer calls it directly.
#[derive(Debug)]
pub struct Register {
    kind: StoreKind,
    store: Mutex<SqliteStore>,
    subscribers: Mutex<Vec<Sender<Change>>>,
    /// True when the service behind the register sends Slack nudges.
    nudge_delivery: AtomicBool,
    /// The time zones a person's nudge settings may name.
    time_zones: nudges::TimeZones,
    /// The team's Google OAuth client, when the service was given one. In
    /// memory only; its `Debug` form leaves the secret out.
    google_client: Mutex<Option<decisions_core::api::GoogleClient>>,
}

impl Register {
    /// A register over `store`. `kind` says which ids it hands out and
    /// which decisions it takes: [`StoreKind::Service`] is the team's
    /// register (`D-` ids, team decisions only), [`StoreKind::Local`] a
    /// local one on a person's computer (`L-` ids, local
    /// decisions only). The kind is noted in the file the first time, and a
    /// file of the other kind is refused.
    pub fn new(mut store: SqliteStore, kind: StoreKind) -> Result<Self, StoreError> {
        store.pin_kind(kind)?;
        Ok(Self {
            kind,
            store: Mutex::new(store),
            subscribers: Mutex::new(Vec::new()),
            nudge_delivery: AtomicBool::new(false),
            time_zones: nudges::TimeZones::default(),
            google_client: Mutex::new(None),
        })
    }

    /// Which kind of store this is.
    pub fn kind(&self) -> StoreKind {
        self.kind
    }

    /// Changes as they happen in this process, in order. Each receiver
    /// gets every change made after it subscribed; one that is dropped is
    /// forgotten. Changes another process makes to the same file are not
    /// sent here: read them with [`Register::changes_after`].
    pub fn subscribe(&self) -> Receiver<Change> {
        let (sender, receiver) = mpsc::channel();
        self.subscribers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(sender);
        receiver
    }

    /// The changes numbered after `seq`, oldest first, at most `limit`
    /// (never more than 1,000). A reader that lost its place replays from
    /// here.
    pub fn changes_after(&self, seq: u64, limit: u32) -> Result<Vec<Change>, ApiError> {
        self.plain_read(|conn| rows::changes_after(conn, seq, limit.clamp(1, 1_000)))
    }

    /// The number of the newest change; zero when nothing has happened.
    pub fn latest_seq(&self) -> Result<u64, ApiError> {
        self.plain_read(rows::max_seq)
    }

    /// Writes a consistent copy of the whole database to `path` (see
    /// [`SqliteStore::backup_to`]).
    pub fn backup_to(&self, path: &Path) -> Result<(), StoreError> {
        self.lock().backup_to(path)
    }

    fn lock(&self) -> MutexGuard<'_, SqliteStore> {
        self.store.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(&self, changes: Vec<Change>) {
        if changes.is_empty() {
            return;
        }
        let mut subscribers = self
            .subscribers
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        subscribers.retain(|subscriber| {
            changes
                .iter()
                .all(|change| subscriber.send(change.clone()).is_ok())
        });
    }

    /// Runs a change `caller` makes to decisions as one transaction. Either
    /// everything `step` did is kept and its changes are sent to
    /// subscribers, in order, or nothing is. A decision the caller may not
    /// read is not there for them ([`Ctx::find`]), and counts for nothing
    /// in what they are answered.
    fn write<T>(
        &self,
        caller: &Caller,
        now: DateTime<Utc>,
        step: impl FnOnce(&mut Ctx<'_>) -> Run<T>,
    ) -> Result<T, ApiError> {
        self.transact(Eyes::Caller(caller), now, step)
    }

    /// The same for a change to what everyone on the team reads (the
    /// roadmap, expectations, questions): only team decisions are there,
    /// whoever is calling.
    fn write_team<T>(
        &self,
        now: DateTime<Utc>,
        step: impl FnOnce(&mut Ctx<'_>) -> Run<T>,
    ) -> Result<T, ApiError> {
        self.transact(Eyes::Team, now, step)
    }

    /// The same for what the register does by itself, over every decision.
    fn write_as_register<T>(
        &self,
        now: DateTime<Utc>,
        step: impl FnOnce(&mut Ctx<'_>) -> Run<T>,
    ) -> Result<T, ApiError> {
        self.transact(Eyes::Register, now, step)
    }

    fn transact<T>(
        &self,
        eyes: Eyes<'_>,
        now: DateTime<Utc>,
        step: impl FnOnce(&mut Ctx<'_>) -> Run<T>,
    ) -> Result<T, ApiError> {
        let mut store = self.lock();
        let tx = store
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(Fail::from)?;
        let (out, changes) = {
            let mut ctx = Ctx::load(&tx, self.kind, now, eyes)?;
            if matches!(eyes, Eyes::Team) {
                // No such change stores a decision, so none has to be
                // counted, and none can slip into an answer.
                ctx.leave_out_hidden();
            }
            let out = step(&mut ctx)?;
            ctx.refresh_levels(false)?;
            (out, ctx.changes)
        };
        tx.commit().map_err(Fail::from)?;
        // Still under the store's lock, so subscribers see changes in the
        // order of their numbers.
        self.publish(changes);
        Ok(out)
    }

    /// Runs a read over every decision `caller` may read, on one consistent
    /// view of the file. The others are not loaded into it at all.
    fn read<T>(
        &self,
        caller: &Caller,
        now: DateTime<Utc>,
        step: impl FnOnce(&Ctx<'_>) -> Run<T>,
    ) -> Result<T, ApiError> {
        self.look(Eyes::Caller(caller), now, step)
    }

    /// The same for what everyone on the team reads (the roadmap, the
    /// feed): over the team decisions only, whoever is calling.
    fn read_team<T>(
        &self,
        now: DateTime<Utc>,
        step: impl FnOnce(&Ctx<'_>) -> Run<T>,
    ) -> Result<T, ApiError> {
        self.look(Eyes::Team, now, step)
    }

    fn look<T>(
        &self,
        eyes: Eyes<'_>,
        now: DateTime<Utc>,
        step: impl FnOnce(&Ctx<'_>) -> Run<T>,
    ) -> Result<T, ApiError> {
        let store = self.lock();
        let tx = store.conn.unchecked_transaction().map_err(Fail::from)?;
        let mut ctx = Ctx::load(&tx, self.kind, now, eyes)?;
        ctx.leave_out_hidden();
        Ok(step(&ctx)?)
    }

    /// Runs a change that touches no decision, as one transaction.
    fn plain_write<T>(&self, step: impl FnOnce(&Connection) -> Run<T>) -> Result<T, ApiError> {
        let mut store = self.lock();
        let tx = store
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(Fail::from)?;
        let out = step(&tx)?;
        tx.commit().map_err(Fail::from)?;
        Ok(out)
    }

    /// Runs a read that needs no decision, on one consistent view.
    fn plain_read<T>(&self, step: impl FnOnce(&Connection) -> Run<T>) -> Result<T, ApiError> {
        let store = self.lock();
        let tx = store.conn.unchecked_transaction().map_err(Fail::from)?;
        Ok(step(&tx)?)
    }
}

/// Whose view of the decisions a call has.
#[derive(Clone, Copy)]
enum Eyes<'a> {
    /// The register's own: every decision.
    Register,
    /// Everyone's: the team decisions.
    Team,
    /// One caller's: those they may read.
    Caller(&'a Caller),
}

/// One call in progress: the connection (inside a transaction), every
/// decision as it stands, and the changes to announce once it is kept.
pub(crate) struct Ctx<'c> {
    pub(crate) conn: &'c Connection,
    pub(crate) kind: StoreKind,
    pub(crate) now: DateTime<Utc>,
    /// Every decision, as stored plus what this call has changed: only
    /// those the call may see, except in a change a caller makes to
    /// decisions. That one also has those in `hidden`, because the levels
    /// are counted over all of them, so it reads through [`Ctx::find`] and
    /// [`Ctx::index`], never from here, whatever it answers.
    pub(crate) world: Vec<Decision>,
    /// The decisions of `world` that whoever is calling may not read. To
    /// them there are none, so nothing in an answer may come from one.
    hidden: HashSet<DecisionId>,
    /// Who is calling. `None` for the register's own work.
    caller: Option<Login>,
    /// False when the calling program cannot read a restricted decision.
    knows_restricted: bool,
    pub(crate) changes: Vec<Change>,
    next_seq: Option<u64>,
    /// True once this call has stored a decision.
    touched: bool,
}

/// The device the register itself acts as when it carries out a step that
/// needs no computer.
const REGISTER_DEVICE: &str = "register";

impl<'c> Ctx<'c> {
    fn load(
        conn: &'c Connection,
        kind: StoreKind,
        now: DateTime<Utc>,
        eyes: Eyes<'_>,
    ) -> Run<Self> {
        let world = rows::load_decisions(conn)?;
        let sees = |decision: &Decision| match eyes {
            Eyes::Register => true,
            Eyes::Team => decision.is_the_teams(),
            Eyes::Caller(caller) => caller.may_read(decision),
        };
        let hidden = world
            .iter()
            .filter(|decision| !sees(decision))
            .map(|decision| decision.id.clone())
            .collect();
        Ok(Self {
            conn,
            kind,
            now,
            world,
            hidden,
            caller: match eyes {
                Eyes::Caller(caller) => Some(caller.login.clone()),
                Eyes::Register | Eyes::Team => None,
            },
            knows_restricted: match eyes {
                Eyes::Caller(caller) => caller.knows_restricted,
                Eyes::Register | Eyes::Team => true,
            },
            changes: Vec::new(),
            next_seq: None,
            touched: false,
        })
    }

    /// Forgets the decisions the call may not see, as if there were none.
    fn leave_out_hidden(&mut self) {
        let hidden = std::mem::take(&mut self.hidden);
        self.world.retain(|held| !hidden.contains(&held.id));
    }

    /// Every decision the caller may read, indexed for questions across
    /// them.
    pub(crate) fn index(&self) -> Index<'_> {
        Index::of(
            self.world
                .iter()
                .filter(|decision| !self.hidden.contains(&decision.id)),
        )
    }

    /// The index for what is worked out about `decision` and then kept, or
    /// handed to someone else: the plan of its answer, what its grader is
    /// given. More people read those than the one calling now, so only what
    /// all of them may read counts there: around a team decision the other
    /// team decisions, around a restricted one also those that everyone who
    /// reads it by name may read.
    pub(crate) fn index_around(&self, decision: &Decision) -> Index<'_> {
        let owners = decision.named_readers();
        Index::of(self.world.iter().filter(|other| {
            other.is_the_teams()
                || (!decision.is_the_teams()
                    && owners.iter().all(|owner| other.may_read(owner, false)))
        }))
    }

    /// The decision a caller named. One they may not read is not found, in
    /// the same words as one that was never filed.
    pub(crate) fn find(&self, id: &DecisionId) -> Run<&Decision> {
        if self.hidden.contains(id) {
            return Err(Fail::not_found(format!("decision {id}")));
        }
        self.held(id)
    }

    /// A decision by its id, whoever is calling: for the register's own
    /// work, never for an answer.
    pub(crate) fn held(&self, id: &DecisionId) -> Run<&Decision> {
        self.world
            .iter()
            .find(|decision| &decision.id == id)
            .ok_or_else(|| Fail::not_found(format!("decision {id}")))
    }

    pub(crate) fn view(&self, id: &DecisionId) -> Run<DecisionView> {
        Ok(DecisionView::of(self.find(id)?, &self.index(), self.now))
    }

    /// The view of a decision to answer a change with: the levels the
    /// rules give are worked out first, so the record in the answer is the
    /// record as it is kept.
    pub(crate) fn fresh_view(&mut self, id: &DecisionId) -> Run<DecisionView> {
        self.refresh_levels(false)?;
        self.view(id)
    }

    /// Stores a decision as it now is. When the change dropped an override
    /// that was asked for, the history says so, whatever the change was.
    pub(crate) fn put(&mut self, decision: Decision) -> Run<()> {
        rows::save_decision(self.conn, &decision)?;
        self.touched = true;
        let id = decision.id.clone();
        let dropped = match self.world.iter_mut().find(|held| held.id == decision.id) {
            Some(held) => {
                let dropped = decision.dropped_override_of(held);
                *held = decision;
                dropped
            }
            None => {
                self.world.push(decision);
                false
            }
        };
        if dropped {
            let held = self.held(&id)?.clone();
            let actor = Actor::person(self.caller.clone().unwrap_or(held.decider.clone()));
            self.history(&id, ChangeKind::Edited, |event| {
                Event::override_dropped(event, &held, actor)
            })?;
        }
        Ok(())
    }

    /// An id this store hands out: a letter for what it names and a
    /// number. A local store's ids start with `l`, so an id never names
    /// two things on a computer that holds both stores.
    pub(crate) fn new_id<T>(
        &self,
        letter: &str,
        number: u64,
        parse: fn(&str) -> Result<T, IdError>,
    ) -> Run<T> {
        let text = match self.kind {
            StoreKind::Service => format!("{letter}_{number}"),
            StoreKind::Local => format!("l{letter}_{number}"),
        };
        Ok(parse(&text)?)
    }

    fn next_seq(&mut self) -> Run<u64> {
        let seq = match self.next_seq {
            Some(seq) => seq,
            None => rows::max_seq(self.conn)?.saturating_add(1),
        };
        self.next_seq = Some(seq.saturating_add(1));
        Ok(seq)
    }

    /// Adds a line to a decision's history and announces the change.
    pub(crate) fn history(
        &mut self,
        id: &DecisionId,
        change: ChangeKind,
        make: impl FnOnce(EventId) -> Event,
    ) -> Run<Event> {
        let seq = self.next_seq()?;
        let mut event = make(self.new_id("e", seq, EventId::parse)?);
        let held = self.held(id)?;
        let version = held.version;
        let restricted_to = restricted_to(held);
        // As it is written now, however the caller wrote it.
        let id = &held.id.clone();
        event.decision = id.clone();
        rows::insert_event(
            self.conn,
            &NewEvent {
                seq,
                at: event.at,
                decision: Some(id),
                draft: None,
                expectation: None,
                question: None,
                roadmap: false,
                epic: None,
                meeting: None,
                roadmap_run: None,
                restricted: restricted_to.is_some(),
                everyone: false,
                only_for: None,
                version: Some(version),
                change: Some(change),
                event: Some(&event),
            },
        )?;
        self.changes.push(Change {
            event: ChangeEvent::Decision {
                seq,
                at: event.at,
                decision: id.clone(),
                version,
                change,
            },
            only_for: None,
            restricted_to,
        });
        Ok(event)
    }

    /// Announces a change to a decision that is not a line of history.
    pub(crate) fn notify(&mut self, id: &DecisionId, change: ChangeKind) -> Run<()> {
        self.announce(id, change, false)
    }

    /// Tells everyone who could read a decision until now that it changed,
    /// under the id they know it by. Their apps read it again and find it
    /// gone. It says no more than that.
    pub(crate) fn announce_gone(&mut self, id: &DecisionId) -> Run<()> {
        self.announce(id, ChangeKind::Edited, true)
    }

    /// Tells one person who could read a restricted decision until now that
    /// it changed, and nobody else: they were taken out of it, so their app
    /// reads it again and finds it gone.
    pub(crate) fn announce_gone_to(&mut self, id: &DecisionId, who: &Login) -> Run<()> {
        let seq = self.next_seq()?;
        let held = self.held(id)?;
        let version = held.version;
        let id = &held.id.typed(Visibility::Team);
        rows::insert_event(
            self.conn,
            &NewEvent {
                seq,
                at: self.now,
                decision: Some(id),
                draft: None,
                expectation: None,
                question: None,
                roadmap: false,
                epic: None,
                meeting: None,
                roadmap_run: None,
                restricted: false,
                everyone: true,
                only_for: Some(who),
                version: Some(version),
                change: Some(ChangeKind::Edited),
                event: None,
            },
        )?;
        self.changes.push(Change {
            event: ChangeEvent::Decision {
                seq,
                at: self.now,
                decision: id.clone(),
                version,
                change: ChangeKind::Edited,
            },
            only_for: Some(who.clone()),
            restricted_to: None,
        });
        Ok(())
    }

    fn announce(&mut self, id: &DecisionId, change: ChangeKind, everyone: bool) -> Run<()> {
        let seq = self.next_seq()?;
        let held = self.held(id)?;
        let version = held.version;
        let (id, restricted_to) = if everyone {
            (&held.id.typed(Visibility::Team), None)
        } else {
            (&held.id.clone(), restricted_to(held))
        };
        rows::insert_event(
            self.conn,
            &NewEvent {
                seq,
                at: self.now,
                decision: Some(id),
                draft: None,
                expectation: None,
                question: None,
                roadmap: false,
                epic: None,
                meeting: None,
                roadmap_run: None,
                restricted: restricted_to.is_some(),
                everyone,
                only_for: None,
                version: Some(version),
                change: Some(change),
                event: None,
            },
        )?;
        self.changes.push(Change {
            event: ChangeEvent::Decision {
                seq,
                at: self.now,
                decision: id.clone(),
                version,
                change,
            },
            only_for: None,
            restricted_to,
        });
        Ok(())
    }

    /// Announces a change to one person's inbox, to that person only.
    pub(crate) fn notify_inbox(&mut self, draft: &DraftId, owner: &Login) -> Run<()> {
        let seq = self.next_seq()?;
        rows::insert_event(
            self.conn,
            &NewEvent {
                seq,
                at: self.now,
                decision: None,
                draft: Some(draft),
                expectation: None,
                question: None,
                roadmap: false,
                epic: None,
                meeting: None,
                roadmap_run: None,
                restricted: false,
                everyone: false,
                only_for: Some(owner),
                version: None,
                change: None,
                event: None,
            },
        )?;
        self.changes.push(Change {
            event: ChangeEvent::Inbox {
                seq,
                at: self.now,
                draft: draft.clone(),
            },
            only_for: Some(owner.clone()),
            restricted_to: None,
        });
        Ok(())
    }

    /// Announces that an expectation was filed or moved.
    pub(crate) fn notify_expectation(&mut self, expectation: &Expectation) -> Run<()> {
        let seq = self.next_seq()?;
        rows::insert_event(
            self.conn,
            &NewEvent {
                seq,
                at: self.now,
                decision: None,
                draft: None,
                expectation: Some(&expectation.id),
                question: None,
                roadmap: false,
                epic: None,
                meeting: None,
                roadmap_run: None,
                restricted: false,
                everyone: false,
                only_for: None,
                version: Some(expectation.version),
                change: None,
                event: None,
            },
        )?;
        self.changes.push(Change {
            event: ChangeEvent::Expectation {
                seq,
                at: self.now,
                expectation: expectation.id.clone(),
                version: expectation.version,
            },
            only_for: None,
            restricted_to: None,
        });
        Ok(())
    }

    /// Announces that a question was asked or moved, or that a computer
    /// took its answer to tell its threads.
    pub(crate) fn notify_question(&mut self, question: &Question) -> Run<()> {
        let seq = self.next_seq()?;
        rows::insert_event(
            self.conn,
            &NewEvent {
                seq,
                at: self.now,
                decision: None,
                draft: None,
                expectation: None,
                question: Some(&question.id),
                roadmap: false,
                epic: None,
                meeting: None,
                roadmap_run: None,
                restricted: false,
                everyone: false,
                only_for: None,
                version: Some(question.version),
                change: None,
                event: None,
            },
        )?;
        self.changes.push(Change {
            event: ChangeEvent::Question {
                seq,
                at: self.now,
                question: question.id.clone(),
                version: question.version,
            },
            only_for: None,
            restricted_to: None,
        });
        Ok(())
    }

    /// Announces that the roadmap changed: an epic, a category, what
    /// belongs to an epic, or a run of the automatic grouping. One kind
    /// of change for all of them, announced at most once per call. It
    /// names `epic` when the call changed that one epic and nothing else
    /// of the roadmap: a call that announces a second change of another
    /// epic, or of none, leaves the one announcement naming none.
    pub(crate) fn notify_roadmap(&mut self, epic: Option<&EpicId>) -> Run<()> {
        let conn = self.conn;
        for change in &mut self.changes {
            if let ChangeEvent::Roadmap {
                seq, epic: named, ..
            } = &mut change.event
            {
                if named.is_some() && named.as_ref() != epic {
                    *named = None;
                    rows::clear_event_epic(conn, *seq)?;
                }
                return Ok(());
            }
        }
        let seq = self.next_seq()?;
        rows::insert_event(
            self.conn,
            &NewEvent {
                seq,
                at: self.now,
                decision: None,
                draft: None,
                expectation: None,
                question: None,
                roadmap: true,
                epic,
                meeting: None,
                roadmap_run: None,
                restricted: false,
                everyone: false,
                only_for: None,
                version: None,
                change: None,
                event: None,
            },
        )?;
        self.changes.push(Change {
            event: ChangeEvent::Roadmap {
                seq,
                at: self.now,
                epic: epic.cloned(),
            },
            only_for: None,
            restricted_to: None,
        });
        Ok(())
    }

    /// Announces that a run of a roadmap job was asked for, taken,
    /// answered, failed or stopped. Everyone may be told: a run is the
    /// team's, as the roadmap is.
    pub(crate) fn notify_roadmap_run(&mut self, run: &RoadmapRunId) -> Run<()> {
        let seq = self.next_seq()?;
        rows::insert_event(
            self.conn,
            &NewEvent {
                seq,
                at: self.now,
                decision: None,
                draft: None,
                expectation: None,
                question: None,
                roadmap: false,
                epic: None,
                meeting: None,
                roadmap_run: Some(run),
                restricted: false,
                everyone: false,
                only_for: None,
                version: None,
                change: None,
                event: None,
            },
        )?;
        self.changes.push(Change {
            event: ChangeEvent::RoadmapRun {
                seq,
                at: self.now,
                run: run.clone(),
            },
            only_for: None,
            restricted_to: None,
        });
        Ok(())
    }

    /// Announces a change to one of a person's meetings, to that person
    /// only.
    pub(crate) fn notify_meeting(&mut self, meeting: &MeetingId, owner: &Login) -> Run<()> {
        let seq = self.next_seq()?;
        rows::insert_event(
            self.conn,
            &NewEvent {
                seq,
                at: self.now,
                decision: None,
                draft: None,
                expectation: None,
                question: None,
                roadmap: false,
                epic: None,
                meeting: Some(meeting),
                roadmap_run: None,
                restricted: false,
                everyone: false,
                only_for: Some(owner),
                version: None,
                change: None,
                event: None,
            },
        )?;
        self.changes.push(Change {
            event: ChangeEvent::Meeting {
                seq,
                at: self.now,
                meeting: meeting.clone(),
            },
            only_for: Some(owner.clone()),
            restricted_to: None,
        });
        Ok(())
    }

    /// Refuses a decider who could never answer: in the team's register a
    /// decider has to be on the list of people who may sign in.
    pub(crate) fn decider_problem(&self, decider: &Login, field: &str) -> Run<Option<Problem>> {
        if self.kind == StoreKind::Local || rows::person(self.conn, decider)?.is_some() {
            return Ok(None);
        }
        Ok(Some(Problem::new(
            field,
            format!("{decider} is not on the list of people who may sign in, so could not answer."),
        )))
    }

    /// Files a decision: checks it with core, gives it the next id of this
    /// store, and hands it to its decider as filed. Nothing grades it until
    /// someone asks (see [`Ctx::ask_for_grading`]). A filing for the other kind of
    /// store is refused by core's own check of the id against the
    /// visibility.
    pub(crate) fn file(&mut self, filed_by: Actor, filing: NewDecision) -> Run<DecisionId> {
        self.file_moved(filed_by, filing, None)
    }

    /// Files a decision, with the mark of the agent that moved it here from
    /// its decider's computer when one did.
    pub(crate) fn file_moved(
        &mut self,
        filed_by: Actor,
        filing: NewDecision,
        moved: Option<MovedByAgent>,
    ) -> Run<DecisionId> {
        if filing.visibility == Visibility::Restricted && !self.knows_restricted {
            return Err(Fail::refused(
                ErrorCode::NotAllowed,
                "This program is too old to read a restricted decision, so it cannot file one. Update it first.",
            ));
        }
        let number = rows::next_number(self.conn, Numbered::Decisions)?;
        let id = match self.kind {
            StoreKind::Service => DecisionId::service(number),
            StoreKind::Local => DecisionId::local(number),
        };
        let unknown_decider = match &filing.decider {
            Some(decider) => self.decider_problem(decider, "decider")?,
            None => None,
        };
        let mut decision = match Decision::from_filing(filing, id.clone(), filed_by, self.now) {
            Ok(decision) => match unknown_decider {
                None => decision,
                Some(problem) => return Err(ApiError::invalid(vec![problem]).into()),
            },
            Err(mut problems) => {
                problems.extend(unknown_decider);
                return Err(ApiError::invalid(problems).into());
            }
        };
        decision.moved_by_agent = moved;
        self.check_names(&decision)?;
        self.put(decision)?;
        let filed = self.held(&id)?.clone();
        let id = filed.id.clone();
        self.history(&id, ChangeKind::Filed, |event| Event::filed(event, &filed))?;
        // The level counts through every other decision, and the effort of
        // a grading asked for later follows from it.
        self.refresh_levels(true)?;
        Ok(id)
    }

    /// Refuses a team decision that names a restricted one, however its id
    /// is written: the team would learn that there is one. One the caller
    /// may not read is let through as any id that names nothing, so that
    /// nobody finds one by trying numbers.
    pub(crate) fn check_names(&self, decision: &Decision) -> Run<()> {
        if !decision.is_the_teams() {
            return Ok(());
        }
        let linked = decision
            .linked_decisions
            .iter()
            .map(|named| ("linkedDecisions", named));
        let links = decision.links.iter().filter_map(|link| match &link.target {
            LinkTarget::Decision { decision } => Some(("links", decision)),
            _ => None,
        });
        for (field, named) in linked.chain(links) {
            if self
                .find(named)
                .is_ok_and(|held| held.visibility == Visibility::Restricted)
            {
                return Err(Fail::invalid(
                    field,
                    format!("A team decision cannot name the restricted decision {named}."),
                ));
            }
        }
        Ok(())
    }

    /// Moves a decision to another status through core's rules, with a
    /// line of history. `why` is added to that line.
    pub(crate) fn move_status(
        &mut self,
        id: &DecisionId,
        to: Status,
        actor: &Actor,
        why: Option<&str>,
    ) -> Run<()> {
        let now = self.now;
        let mut decision = self.held(id)?.clone();
        let from = decision.status.clone();
        decision.move_to(to.clone(), &actor.login, now)?;
        self.put(decision)?;
        self.history(id, ChangeKind::StatusChanged, |event| {
            let event = Event::status_changed(event, id, actor.clone(), now, &from, &to);
            with_reason(event, why)
        })?;
        if to.is_final() {
            self.cancel_jobs(id, "The decision was closed.")?;
        }
        Ok(())
    }

    /// Closes a decision for an agent of `who`, within core's limits
    /// ([`Decision::close_by_agent`]), with a line of history that says an
    /// agent did it. What else closing does is the same as for a person.
    pub(crate) fn close_by_agent(
        &mut self,
        id: &DecisionId,
        to: Status,
        who: &Login,
        agent: ClosedByAgent,
    ) -> Run<()> {
        let now = self.now;
        let mut decision = self.held(id)?.clone();
        let from = decision.status.clone();
        let agent = decision.close_by_agent(to.clone(), who, agent, now)?;
        self.put(decision)?;
        self.history(id, ChangeKind::StatusChanged, |event| {
            Event::closed_by_agent(event, id, who, now, &from, &to, &agent)
        })?;
        self.cancel_jobs(id, "The decision was closed.")
    }

    /// Asks for a grading, the first or another. The job is for the
    /// computers of whoever asks, whoever filed the decision and whoever
    /// decides it. A grading that a computer is making now is the answer,
    /// whoever asked for it, and so is a job that already waits for the
    /// asker's own computers. Any other unfinished job is replaced by a new
    /// one for the asker: one that failed (computers stop taking a job
    /// after a few failed tries, so asking again is how it is tried again),
    /// and one that waits for somebody else's computers, which may never
    /// take it. The decision stays with its decider, who can answer it
    /// while it is graded. Only a decision that waits for its answer and is
    /// not put aside is graded. The history says who asked, and why when
    /// given.
    pub(crate) fn ask_for_grading(
        &mut self,
        id: &DecisionId,
        actor: &Actor,
        why: Option<&str>,
    ) -> Run<GradingJob> {
        let decision = self.held(id)?;
        match decision.status {
            Status::Draft | Status::Grading | Status::NeedsYou => {}
            Status::Deferred { .. } => {
                return Err(Fail::refused(
                    ErrorCode::InvalidTransition,
                    format!("{id} is put aside. Bring it back before asking for a grading."),
                ));
            }
            _ => {
                return Err(Fail::refused(
                    ErrorCode::InvalidTransition,
                    format!("{id} is no longer waiting for its answer, so it is not graded."),
                ));
            }
        }
        let again = decision.grading.is_some();
        self.hand_to_decider(id, actor)?;
        let now = self.now;
        let jobs: Vec<GradingJob> = rows::work_of(self.conn, id)?;
        if let Some(mut job) = jobs.into_iter().find(|job| !job.is_finished()) {
            let failed = matches!(job.state, JobState::Failed { .. });
            if job.is_running(now) || (job.run_by == actor.login && !failed) {
                return Ok(job);
            }
            let why_replaced = if failed {
                "A grading was asked for again after this one failed."
            } else {
                "Someone else asked for the grading, so it runs on their computer."
            };
            job.cancel(why_replaced, now)?;
            rows::update_work(self.conn, &job)?;
            self.notify(id, ChangeKind::JobsChanged)?;
        }
        self.history(id, ChangeKind::JobsChanged, |event| {
            let summary = if again {
                "Asked for it to be graded again."
            } else {
                "Asked for a grading."
            };
            let event = Event::new(
                event,
                id.clone(),
                actor.clone(),
                now,
                EventKind::GradingRequested,
                summary.to_owned(),
            );
            with_reason(event, why)
        })?;
        self.sync_read_at(id, actor)?;
        let run_by = actor.login.clone();
        self.queue_job(id, &run_by)
    }

    /// Moves a decision that is not with its decider yet on to it: a draft,
    /// or one in "grading". Only decisions from before every decision went
    /// straight to its decider are ever in either. A grading job it has
    /// stays and runs.
    pub(crate) fn hand_to_decider(&mut self, id: &DecisionId, actor: &Actor) -> Run<()> {
        if matches!(self.held(id)?.status, Status::Draft | Status::Grading) {
            self.move_status(id, Status::NeedsYou, actor, None)?;
        }
        Ok(())
    }

    /// The decision's unfinished grading job, queued now for the computers
    /// of `run_by` if it has none. A decision never has two.
    pub(crate) fn queue_job(&mut self, id: &DecisionId, run_by: &Login) -> Run<GradingJob> {
        let jobs: Vec<GradingJob> = rows::work_of(self.conn, id)?;
        if let Some(job) = jobs.into_iter().find(|job| !job.is_finished()) {
            return Ok(job);
        }
        let number = rows::next_number(self.conn, Numbered::Jobs)?;
        let job = GradingJob::for_decision(
            self.new_id("j", number, JobId::parse)?,
            self.held(id)?,
            run_by,
            self.now,
        );
        rows::insert_work(self.conn, number, &job)?;
        self.notify(id, ChangeKind::JobsChanged)?;
        Ok(job)
    }

    /// Cancels a decision's unfinished grading jobs, whoever holds them.
    pub(crate) fn cancel_jobs(&mut self, id: &DecisionId, reason: &str) -> Run<()> {
        let jobs: Vec<GradingJob> = rows::work_of(self.conn, id)?;
        let mut cancelled = false;
        for mut job in jobs.into_iter().filter(|job| !job.is_finished()) {
            job.cancel(reason, self.now)?;
            rows::update_work(self.conn, &job)?;
            cancelled = true;
        }
        if cancelled {
            self.notify(id, ChangeKind::JobsChanged)?;
        }
        Ok(())
    }

    /// Brings the decision's "read at" list up to the pull request heads
    /// that apps have seen since, so the next grading reads the code as it
    /// is now. Returns true when an entry moved. It is an edit like any
    /// other (the version goes up), made by the store as the decider.
    pub(crate) fn sync_read_at(&mut self, id: &DecisionId, actor: &Actor) -> Run<bool> {
        let now = self.now;
        let decision = self.held(id)?;
        if !decision.is_open() {
            return Ok(false);
        }
        let mut read_at: Vec<ReadAt> = Vec::new();
        let mut moved: Vec<String> = Vec::new();
        for entry in &decision.read_at {
            let mut entry = entry.clone();
            if let ReadAt::PullRequest { repo, number, head } = &mut entry
                && let Some(seen) = observed_head(&decision.links, repo, *number)
                && !seen.same_commit(head)
            {
                *head = seen.clone();
                moved.push(format!("{repo}#{number}"));
            }
            if !read_at.contains(&entry) {
                read_at.push(entry);
            }
        }
        if moved.is_empty() {
            return Ok(false);
        }
        let mut decision = decision.clone();
        let decider = decision.decider.clone();
        decision.apply_changes(&[FieldChange::ReadAt(read_at)], &decider, now)?;
        self.put(decision)?;
        self.history(id, ChangeKind::Edited, |event| {
            Event::new(
                event,
                id.clone(),
                actor.clone(),
                now,
                EventKind::Updated,
                format!("Now read at the new head of {}.", moved.join(", ")),
            )
        })?;
        Ok(true)
    }

    /// Puts an open decision where its record says it belongs after a
    /// change: one not with its decider yet goes on to it. Nothing is sent
    /// for grading. A grading that the change put out of date stays, shown
    /// as out of date, until someone asks for another.
    pub(crate) fn settle_open(&mut self, id: &DecisionId, actor: &Actor) -> Run<()> {
        self.hand_to_decider(id, actor)
    }

    /// Keeps a grading: core checks it against the decision and merges the
    /// options the grader added; it becomes the latest, and earlier ones
    /// stay. A decision not with its decider yet goes on to it, and its
    /// other unfinished jobs are cancelled: one grading answers the
    /// request. Nothing is queued again, even when the decision changed
    /// while it was graded; the grading then shows as out of date.
    pub(crate) fn accept_grading(
        &mut self,
        id: &DecisionId,
        grading: Grading,
        actor: &Actor,
    ) -> Run<()> {
        let now = self.now;
        let mut decision = self.held(id)?.clone();
        decision.accept_grading(grading.clone(), now)?;
        self.put(decision)?;
        rows::insert_grading(self.conn, id, &grading)?;
        self.history(id, ChangeKind::Graded, |event| {
            Event::graded(event, id, actor.clone(), &grading)
        })?;
        self.hand_to_decider(id, actor)?;
        self.cancel_jobs(id, "A grading arrived.")?;
        Ok(())
    }

    /// Moves a decided decision to "carried out" once every one of its
    /// actions has run, and on to "done" when nothing it blocks is left.
    /// Called only after the plan was confirmed.
    pub(crate) fn carry_out_if_finished(&mut self, id: &DecisionId, actor: &Actor) -> Run<()> {
        if self.held(id)?.status != Status::Decided {
            return Ok(());
        }
        let actions: Vec<Action> = rows::work_of(self.conn, id)?;
        if actions.iter().all(Action::is_done) {
            self.move_status(id, Status::CarriedOut, actor, None)?;
            self.finish_if_landed(id, actor)?;
        }
        Ok(())
    }

    /// Moves a carried-out decision to "done" when every pull request it
    /// blocks has been seen merged or closed, or it blocks none.
    pub(crate) fn finish_if_landed(&mut self, id: &DecisionId, actor: &Actor) -> Run<()> {
        let decision = self.held(id)?;
        let landed = decision
            .links
            .iter()
            .filter(|link| {
                link.direction == Direction::Blocks
                    && matches!(link.target, LinkTarget::PullRequest { .. })
            })
            .all(|link| link.target.is_settled_pull_request());
        if decision.status == Status::CarriedOut && landed {
            self.move_status(id, Status::Done, actor, None)?;
        }
        Ok(())
    }

    /// Stores the level the rules give each decision now, counted through
    /// every other, and announces the ones that changed. Not an edit: no
    /// version moves. Runs when this call stored a decision, or always
    /// with `force`.
    pub(crate) fn refresh_levels(&mut self, force: bool) -> Run<Vec<DecisionId>> {
        if !self.touched && !force {
            return Ok(Vec::new());
        }
        // Everyone reads a team decision's level, so only team decisions
        // count in it.
        let team = Index::of(self.world.iter().filter(|held| held.is_the_teams()));
        let all = Index::new(&self.world);
        let changed: Vec<(usize, Level)> = self
            .world
            .iter()
            .enumerate()
            .filter_map(|(position, decision)| {
                let index = if decision.is_the_teams() { &team } else { &all };
                let level = index.computed_level(&decision.id, self.now);
                (level != decision.importance.level).then_some((position, level))
            })
            .collect();
        let mut ids = Vec::with_capacity(changed.len());
        for (position, level) in changed {
            let Some(decision) = self.world.get_mut(position) else {
                continue;
            };
            decision.set_computed_level(level);
            let id = decision.id.clone();
            rows::save_decision(self.conn, &self.world[position])?;
            self.notify(&id, ChangeKind::Observed)?;
            ids.push(id);
        }
        self.touched = false;
        Ok(ids)
    }
}

/// The head commit an app last saw for a pull request, read from the links.
fn observed_head<'l>(links: &'l [Link], repo: &Repo, number: u64) -> Option<&'l CommitSha> {
    links.iter().find_map(|link| match &link.target {
        LinkTarget::PullRequest {
            repo: linked,
            number: linked_number,
            observed: Some(observed),
        } if linked == repo && *linked_number == number => observed.head.as_ref(),
        _ => None,
    })
}

/// Cuts a history line to its size limit.
fn cut(summary: String) -> String {
    summary.chars().take(MAX_EVENT_SUMMARY_CHARS).collect()
}

/// Adds a reason to a line of history: after its summary, and as
/// `detail.reason`.
pub(crate) fn with_reason(mut event: Event, why: Option<&str>) -> Event {
    let Some(why) = why.map(str::trim).filter(|why| !why.is_empty()) else {
        return event;
    };
    event.summary = cut(format!("{} {why}", event.summary));
    event.with_detail(serde_json::json!({ "reason": why }))
}

/// The device the register acts as for the steps it carries out itself.
pub(crate) fn register_device() -> Run<DeviceId> {
    Ok(DeviceId::parse(REGISTER_DEVICE)?)
}
