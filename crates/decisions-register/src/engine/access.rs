//! Calls about who may use the register and from where: people, devices
//! and their tokens, browser sessions, and the export of everything.
//!
//! A token, a session id and a sign-in id are never stored: only their
//! SHA-256 is, and a lookup compares hashes in constant time.

use std::collections::HashSet;
use std::fmt;

use chrono::{DateTime, TimeDelta, Utc};
use decisions_core::api::{
    AddPersonRequest, ApiError, CreateDeviceRequest, CreateDeviceResponse, Device, DeviceKind,
    DevicesResponse, Empty, ErrorCode, ExportResponse, HealthResponse, ListDevicesQuery,
    MeResponse, PeopleResponse, Person, PersonResponse,
};
use decisions_core::ids::{DecisionId, DeviceId, Login, StoreKind};
use decisions_core::limits::{MAX_DEVICES_PER_PERSON, MAX_NAME_CHARS, chars};
use decisions_core::port::{self, Endpoint};
use rusqlite::Connection;

use super::{Caller, Register};
use crate::fail::{Fail, Run};
use crate::rows::{self, Numbered};
use crate::secret;

/// How long a browser session lasts from sign-in.
pub const SESSION_LIFETIME: TimeDelta = TimeDelta::days(30);

/// How long a sign-in may take between leaving for GitHub and coming back.
pub const PRELOGIN_LIFETIME: TimeDelta = TimeDelta::minutes(10);

/// The most sign-ins under way at once. Starting one needs no account, so
/// without a limit anyone could fill the disk; past it, the oldest go.
const MAX_PRELOGINS: u32 = 10_000;

/// Sessions kept per person: about one per browser they use. A sign-in
/// past this ends their oldest session.
const MAX_SESSIONS_PER_PERSON: u32 = 10;

/// A device's "last seen" time is written at most this often.
const LAST_SEEN_STEP: TimeDelta = TimeDelta::minutes(1);

/// A sign-in under way: what was sent to GitHub with it. Both values are
/// secrets until the sign-in ends, so they do not print.
#[derive(Clone, PartialEq, Eq)]
pub struct PreLogin {
    /// The `state` value GitHub must send back unchanged.
    pub state: String,
    /// The PKCE verifier the challenge was made from.
    pub verifier: String,
}

impl fmt::Debug for PreLogin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PreLogin(hidden)")
    }
}

fn last_admin(conn: &Connection, login: &Login) -> Run<bool> {
    let people = rows::people(conn)?;
    let is_admin = people
        .iter()
        .any(|person| &person.login == login && person.admin);
    Ok(is_admin && people.iter().filter(|person| person.admin).count() == 1)
}

fn remove(conn: &Connection, login: &Login, now: DateTime<Utc>) -> Run<()> {
    if rows::person(conn, login)?.is_none() {
        return Err(Fail::not_found(format!("person {login} on the list")));
    }
    if last_admin(conn, login)? {
        return Err(Fail::refused(
            ErrorCode::NotAllowed,
            format!("{login} is the only admin, and the last admin cannot be removed."),
        ));
    }
    rows::remove_person(conn, login, now)
}

/// What an admin says of a person. What is `None` stays as it is, and is no
/// for someone new.
#[derive(Debug, Clone, Copy, Default)]
pub struct Marks {
    /// Whether they are a DCG team member, who reads every restricted
    /// decision.
    pub dcg: Option<bool>,
    /// Whether they may agree to override a deadlock.
    pub overrides: Option<bool>,
    /// Whether they are the CTO.
    pub cto: Option<bool>,
}

fn add(
    conn: &Connection,
    login: &Login,
    admin: bool,
    marks: Marks,
    added_by: Option<&Login>,
    now: DateTime<Utc>,
) -> Run<Person> {
    if let Some(mut person) = rows::person(conn, login)? {
        if admin && !person.admin {
            rows::set_admin(conn, login, true)?;
            person.admin = true;
        }
        let marked = Person {
            dcg: marks.dcg.unwrap_or(person.dcg),
            overrides: marks.overrides.unwrap_or(person.overrides),
            cto: marks.cto.unwrap_or(person.cto),
            ..person.clone()
        };
        if marked != person {
            rows::set_marks(conn, &marked)?;
        }
        return Ok(marked);
    }
    let person = Person {
        login: login.clone(),
        admin,
        dcg: marks.dcg.unwrap_or(false),
        overrides: marks.overrides.unwrap_or(false),
        cto: marks.cto.unwrap_or(false),
        added_by: added_by.cloned(),
        added_at: now,
    };
    rows::insert_person(conn, &person)?;
    Ok(person)
}

fn create_device(
    conn: &Connection,
    kind: StoreKind,
    owner: &Login,
    name: &str,
    holder: DeviceKind,
    now: DateTime<Utc>,
) -> Run<CreateDeviceResponse> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Fail::invalid("name", "The device's name is empty."));
    }
    if chars(name) > MAX_NAME_CHARS {
        return Err(Fail::invalid(
            "name",
            format!(
                "The device's name is {} characters long; the most is {MAX_NAME_CHARS}.",
                chars(name)
            ),
        ));
    }
    // In the team's register a token only ever works for a person on the
    // list, so none is made for anyone else.
    let person = rows::person(conn, owner)?;
    // A feed token is for another tool of the team's to read the feed
    // with: only the team's register has a feed, and only an admin makes
    // one, which stays the admin's.
    if holder == DeviceKind::Feed {
        if kind == StoreKind::Local {
            return Err(Fail::refused(
                ErrorCode::NotAllowed,
                "A feed token reads the team's register; this computer's register has no feed.",
            ));
        }
        if person.as_ref().is_some_and(|person| !person.admin) {
            return Err(Fail::refused(
                ErrorCode::NotAllowed,
                format!("Only an admin may make a feed token, and {owner} is not one."),
            ));
        }
    }
    let owner = match (kind, person) {
        (_, Some(person)) => person.login,
        (StoreKind::Local, None) => owner.clone(),
        (StoreKind::Service, None) => {
            return Err(Fail::refused(
                ErrorCode::NotAllowed,
                format!("{owner} is not on the list of people who may sign in."),
            ));
        }
    };
    let active = rows::devices(conn, Some(&owner))?
        .iter()
        .filter(|device| device.revoked_at.is_none())
        .count();
    if active >= MAX_DEVICES_PER_PERSON {
        return Err(Fail::refused(
            ErrorCode::NotAllowed,
            format!(
                "{owner} already has {active} devices; the most is {MAX_DEVICES_PER_PERSON}. Revoke one first."
            ),
        ));
    }
    let number = rows::next_number(conn, Numbered::Devices)?;
    let token = secret::new_token()?;
    let device = Device {
        id: DeviceId::parse(&format!("dev_{number}"))?,
        name: name.to_owned(),
        kind: holder,
        owner,
        created_at: now,
        last_seen_at: None,
        revoked_at: None,
    };
    rows::insert_device(conn, number, &device, &secret::hash(token.expose()))?;
    Ok(CreateDeviceResponse { device, token })
}

impl Register {
    /// Says whether the register can reach its database. It says nothing
    /// about what the register holds.
    pub fn health(&self, version: &str) -> HealthResponse {
        let ok = self
            .plain_read(|conn| Ok(conn.query_row("SELECT 1", [], |row| row.get::<_, i64>(0))?))
            .is_ok();
        HealthResponse {
            ok,
            version: version.to_owned(),
            schema_version: decisions_core::SCHEMA_VERSION,
            // The service makes the backups, and fills this in.
            last_backup_at: None,
        }
    }

    /// Says who the caller is.
    pub fn who_am_i(&self, caller: &Caller) -> Result<MeResponse, ApiError> {
        caller.gate(port::WhoAmI::NAME)?;
        self.plain_read(|conn| {
            let device = match &caller.device {
                Some(id) => rows::device(conn, id)?,
                None => None,
            };
            Ok(MeResponse {
                login: caller.login.clone(),
                admin: caller.admin,
                dcg: caller.dcg,
                device,
            })
        })
    }

    /// Lists the people who may sign in. Any person signed in may read the
    /// list: it is who a decision can be handed to.
    pub fn list_people(&self, caller: &Caller) -> Result<PeopleResponse, ApiError> {
        caller.gate(port::ListPeople::NAME)?;
        self.plain_read(|conn| {
            Ok(PeopleResponse {
                people: rows::people(conn)?,
            })
        })
    }

    /// Lets a person sign in, and says whether they are a DCG team member,
    /// may agree to override a deadlock, and are the CTO.
    /// Admins only. Adding someone who is already on the list changes only
    /// what the request says about that, and answers with them.
    pub fn add_person(
        &self,
        caller: &Caller,
        request: AddPersonRequest,
        now: DateTime<Utc>,
    ) -> Result<PersonResponse, ApiError> {
        caller.gate(port::AddPerson::NAME)?;
        self.plain_write(|conn| {
            caller.require_admin()?;
            Ok(PersonResponse {
                person: add(
                    conn,
                    &request.login,
                    false,
                    Marks {
                        dcg: request.dcg,
                        overrides: request.overrides,
                        cto: request.cto,
                    },
                    Some(&caller.login),
                    now,
                )?,
            })
        })
    }

    /// Takes a person off the list. Admins only, and never the last admin.
    /// Their sessions end and their devices are revoked in the same step.
    pub fn remove_person(
        &self,
        caller: &Caller,
        login: &Login,
        now: DateTime<Utc>,
    ) -> Result<Empty, ApiError> {
        caller.gate(port::RemovePerson::NAME)?;
        self.plain_write(|conn| {
            caller.require_admin()?;
            remove(conn, login, now)?;
            Ok(Empty {})
        })
    }

    /// Lists the caller's devices, or everyone's for an admin who asks.
    pub fn list_devices(
        &self,
        caller: &Caller,
        query: ListDevicesQuery,
    ) -> Result<DevicesResponse, ApiError> {
        caller.gate(port::ListDevices::NAME)?;
        self.plain_read(|conn| {
            let devices = if query.all.unwrap_or(false) {
                caller.require_admin()?;
                rows::devices(conn, None)?
            } else {
                rows::devices(conn, Some(&caller.login))?
            };
            Ok(DevicesResponse { devices })
        })
    }

    /// Makes a token for a new device of the caller's, of the kind asked
    /// for. The token is in this answer and nowhere else, ever: only its
    /// SHA-256 is stored. A caller that is itself a device may not: a
    /// token is given after a sign-in, so one that leaks cannot be used to
    /// make more. Only an admin may make a feed token.
    pub fn create_device(
        &self,
        caller: &Caller,
        request: CreateDeviceRequest,
        now: DateTime<Utc>,
    ) -> Result<CreateDeviceResponse, ApiError> {
        caller.gate(port::CreateDevice::NAME)?;
        let kind = self.kind;
        self.plain_write(|conn| {
            if caller.device.is_some() {
                return Err(Fail::refused(
                    ErrorCode::NotAllowed,
                    "A device cannot make tokens. Sign in in a browser to add a device.",
                ));
            }
            create_device(conn, kind, &caller.login, &request.name, request.kind, now)
        })
    }

    /// Revokes a device's token. A person may revoke their own devices,
    /// an admin anyone's. Nobody else learns that the device exists.
    pub fn revoke_device(
        &self,
        caller: &Caller,
        device: &DeviceId,
        now: DateTime<Utc>,
    ) -> Result<Empty, ApiError> {
        caller.gate(port::RevokeDevice::NAME)?;
        self.plain_write(|conn| {
            let found = rows::device(conn, device)?
                .filter(|found| caller.admin || found.owner == caller.login)
                .ok_or_else(|| Fail::not_found(format!("device {device}")))?;
            rows::revoke_device(conn, &found.id, now)?;
            Ok(Empty {})
        })
    }

    /// The caller a device token stands for, or `None`: when the text is
    /// not a token, no device has it, the device is revoked, or its owner
    /// is no longer on the list. The stored hash is compared in constant
    /// time. The device's "last seen" time is written at most once a
    /// minute.
    pub fn authenticate_token(&self, token: &str, now: DateTime<Utc>) -> Option<Caller> {
        if !secret::is_token(token) {
            return None;
        }
        let hash = secret::hash(token);
        let store = self.lock();
        let conn = &store.conn;
        let (device, stored) = rows::device_by_hash(conn, &hash).ok()??;
        if !secret::same_hash(&stored, &hash) || device.revoked_at.is_some() {
            return None;
        }
        let person = rows::person(conn, &device.owner).ok()??;
        let stale = device
            .last_seen_at
            .is_none_or(|seen| now.signed_duration_since(seen) >= LAST_SEEN_STEP);
        if stale {
            // Best effort: a call is not refused because this could not
            // be noted.
            let _ = rows::touch_device(conn, &device.id, now);
        }
        Some(Caller {
            login: person.login,
            device: Some(device.id),
            computer: Some(device.name),
            kind: device.kind,
            admin: person.admin,
            dcg: person.dcg,
            knows_restricted: true,
        })
    }

    /// Remembers a sign-in under way under the random id its cookie
    /// carries, clearing the ones past their lifetime and, past the limit,
    /// the oldest.
    pub fn begin_sign_in(
        &self,
        id: &str,
        prelogin: &PreLogin,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        self.plain_write(|conn| {
            rows::trim_prelogins(conn, now - PRELOGIN_LIFETIME, MAX_PRELOGINS - 1)?;
            rows::insert_prelogin(
                conn,
                &secret::hash(id),
                &prelogin.state,
                &prelogin.verifier,
                now,
            )
        })
    }

    /// True when a sign-in is under way under this id. A read, so a
    /// made-up cookie costs no write.
    pub fn has_sign_in(&self, id: &str) -> bool {
        self.plain_read(|conn| rows::has_prelogin(conn, &secret::hash(id)))
            .unwrap_or(false)
    }

    /// The sign-in under way that `id` names, removed whatever comes of
    /// it: each can be finished, or fail, once. `None` when there is none
    /// or it outlived its lifetime.
    pub fn take_sign_in(&self, id: &str, now: DateTime<Utc>) -> Result<Option<PreLogin>, ApiError> {
        self.plain_write(|conn| {
            Ok(rows::take_prelogin(conn, &secret::hash(id))?
                .filter(|(_, _, created_at)| *created_at + PRELOGIN_LIFETIME > now)
                .map(|(state, verifier, _)| PreLogin { state, verifier }))
        })
    }

    /// Starts a browser session for `login` under the random id its
    /// cookie carries, and answers with the login as the list spells it.
    /// `None`, and no session, when the login is not on the list.
    /// `replacing` is the session the same browser held before, if any:
    /// its cookie is about to be overwritten, so nothing could end it
    /// later.
    pub fn create_session(
        &self,
        id: &str,
        login: &Login,
        replacing: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<Option<Login>, ApiError> {
        self.plain_write(|conn| {
            let Some(person) = rows::person(conn, login)? else {
                return Ok(None);
            };
            if let Some(old) = replacing {
                rows::delete_session(conn, &secret::hash(old))?;
            }
            rows::insert_session(
                conn,
                &secret::hash(id),
                &person.login,
                now,
                now + SESSION_LIFETIME,
            )?;
            rows::trim_sessions(conn, &person.login, MAX_SESSIONS_PER_PERSON)?;
            Ok(Some(person.login))
        })
    }

    /// The caller a session id stands for, or `None`: when there is no
    /// such session, it has expired, or the person is no longer on the
    /// list.
    pub fn authenticate_session(&self, id: &str, now: DateTime<Utc>) -> Option<Caller> {
        if !secret::is_random_id(id) {
            return None;
        }
        let hash = secret::hash(id);
        self.plain_read(|conn| {
            let Some(session) = rows::session(conn, &hash)? else {
                return Ok(None);
            };
            if !secret::same_hash(&session.id_hash, &hash) || session.expires_at <= now {
                return Ok(None);
            }
            let Ok(login) = Login::parse(&session.login) else {
                return Ok(None);
            };
            Ok(rows::person(conn, &login)?.map(|person| Caller {
                login: person.login,
                device: None,
                computer: None,
                kind: DeviceKind::Person,
                admin: person.admin,
                dcg: person.dcg,
                knows_restricted: true,
            }))
        })
        .ok()
        .flatten()
    }

    /// Ends the session `id` names, if there is one.
    pub fn end_session(&self, id: &str) -> Result<(), ApiError> {
        self.plain_write(|conn| rows::delete_session(conn, &secret::hash(id)))
    }

    /// Removes the sessions that have expired and the sign-ins that were
    /// abandoned. Answers with how many rows went.
    pub fn purge_sign_ins(&self, now: DateTime<Utc>) -> Result<usize, ApiError> {
        self.plain_write(|conn| {
            Ok(rows::delete_expired_sessions(conn, now)?
                + rows::trim_prelogins(conn, now - PRELOGIN_LIFETIME, MAX_PRELOGINS)?)
        })
    }

    /// Everything in the register as one document, for an admin. Tokens,
    /// their hashes, sessions and sign-ins under way are not part of it, nor
    /// are the restricted decisions the admin may not read.
    pub fn export(&self, caller: &Caller, now: DateTime<Utc>) -> Result<ExportResponse, ApiError> {
        caller.gate(port::Export::NAME)?;
        caller.require_admin().map_err(ApiError::from)?;
        let mut all = self.export_with(now, caller.knows_restricted && caller.dcg)?;
        let hidden: HashSet<DecisionId> = all
            .decisions
            .iter()
            .filter(|decision| !caller.may_read(decision))
            .map(|decision| decision.id.clone())
            .collect();
        all.decisions.retain(|held| !hidden.contains(&held.id));
        all.gradings.retain(|held| !hidden.contains(&held.decision));
        all.actions.retain(|held| !hidden.contains(&held.decision));
        all.jobs.retain(|held| !hidden.contains(&held.decision));
        all.events.retain(|held| !hidden.contains(&held.decision));
        Ok(all)
    }

    // ------------------------------------------------------------------
    // For a program that works directly on the database file, such as the
    // service's own command line. These skip the caller checks: whoever
    // can run them can already read and write the file.

    /// Adds a person, as the operator: `added_by` stays empty. The first
    /// person on an empty list is made an admin whatever `admin` says.
    /// Adding with `admin` set makes an existing person an admin, and
    /// `marks` says the rest of them.
    pub fn operator_add_person(
        &self,
        login: &Login,
        admin: bool,
        marks: Marks,
        now: DateTime<Utc>,
    ) -> Result<Person, ApiError> {
        self.plain_write(|conn| {
            let first = rows::people(conn)?.is_empty();
            add(conn, login, admin || first, marks, None, now)
        })
    }

    /// Removes a person, as the operator. Never the last admin.
    pub fn operator_remove_person(
        &self,
        login: &Login,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        self.plain_write(|conn| remove(conn, login, now))
    }

    /// Everyone on the list.
    pub fn operator_people(&self) -> Result<Vec<Person>, ApiError> {
        self.plain_read(rows::people)
    }

    /// Makes a token for a new device of `owner`'s, as the operator.
    /// `holder` says what will keep the token: a person's own device, a
    /// tool for agents, whose token can never answer a decision, or a tool
    /// that reads the feed, whose token does nothing else and which only
    /// an admin may hold.
    pub fn operator_create_device(
        &self,
        owner: &Login,
        name: &str,
        holder: DeviceKind,
        now: DateTime<Utc>,
    ) -> Result<CreateDeviceResponse, ApiError> {
        let kind = self.kind;
        self.plain_write(|conn| create_device(conn, kind, owner, name, holder, now))
    }

    /// Every device, revoked ones included.
    pub fn operator_devices(&self) -> Result<Vec<Device>, ApiError> {
        self.plain_read(|conn| rows::devices(conn, None))
    }

    /// Revokes any device's token, as the operator.
    pub fn operator_revoke_device(
        &self,
        device: &DeviceId,
        now: DateTime<Utc>,
    ) -> Result<(), ApiError> {
        self.plain_write(|conn| {
            if rows::device(conn, device)?.is_none() {
                return Err(Fail::not_found(format!("device {device}")));
            }
            rows::revoke_device(conn, device, now)
        })
    }

    /// Everything in the register as one document, as the operator.
    pub fn operator_export(&self, now: DateTime<Utc>) -> Result<ExportResponse, ApiError> {
        self.export_with(now, true)
    }

    /// The export, with or without the lines of history from when a
    /// decision was restricted.
    fn export_with(
        &self,
        now: DateTime<Utc>,
        restricted_lines: bool,
    ) -> Result<ExportResponse, ApiError> {
        self.plain_read(|conn| {
            Ok(ExportResponse {
                exported_at: now,
                schema_version: decisions_core::SCHEMA_VERSION,
                decisions: rows::load_decisions(conn)?,
                gradings: rows::all_gradings(conn)?,
                actions: rows::all_work(conn)?,
                jobs: rows::all_work(conn)?,
                events: rows::all_events(conn, restricted_lines)?,
                drafts: rows::all_drafts(conn)?,
                people: rows::people(conn)?,
                devices: rows::devices(conn, None)?,
                expectations: rows::load_expectations(conn)?,
                teams: rows::teams(conn)?,
                questions: rows::load_questions(conn)?,
                epics: rows::load_epics(conn)?,
                categories: rows::categories(conn)?,
                epic_imports: rows::all_epic_imports(conn)?,
                grouping_runs: rows::all_grouping_runs(conn)?,
                roadmap_runs: rows::load_roadmap_runs(conn)?,
                nudge_settings: rows::all_nudge_settings(conn)?,
                nudges: rows::all_nudges(conn)?,
            })
        })
    }
}
