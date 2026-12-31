//! Calls about who may use the register and from where, and about the
//! service itself: who am I, people, devices, health and export.

use std::fmt;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::action::Action;
use crate::decision::Decision;
use crate::event::Event;
use crate::expectation::{Expectation, Team};
use crate::grading::Grading;
use crate::ids::{DecisionId, DeviceId, Login};
use crate::inbox::InboxDraft;
use crate::job::GradingJob;
use crate::nudge::{NudgeRecord, NudgeSettings};
use crate::question::Question;
use crate::roadmap::runs::RoadmapRun;
use crate::roadmap::{Category, Epic, GroupingRun, IssueRef};

/// The header in which a program with a token says which types of decision
/// it can read, as the letters of their ids. A program from before there
/// were restricted decisions does not send it, and could not read a list
/// with one in it, so it is answered as if there were none.
pub const TYPES_HEADER: &str = "x-decisions-types";
/// What this version sends in [`TYPES_HEADER`].
pub const TYPES: &str = "DSL";

/// True when what a program sent in [`TYPES_HEADER`] says it can read a
/// restricted decision.
pub fn knows_restricted(types: Option<&str>) -> bool {
    types.is_some_and(|types| types.contains('S'))
}

/// Who the caller is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeResponse {
    /// The caller's GitHub login.
    pub login: Login,
    /// True when the caller may add and remove people.
    pub admin: bool,
    /// True when the caller is a DCG team member, who reads every
    /// restricted decision. A service from before there were any says
    /// nothing, which is no.
    #[serde(default)]
    pub dcg: bool,
    /// The device whose token made the call. `None` for a person signed in
    /// through a browser.
    pub device: Option<Device>,
}

/// Someone who may sign in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    /// Their GitHub login.
    pub login: Login,
    /// True when they may add and remove people.
    pub admin: bool,
    /// True when they are a DCG team member, who reads every restricted
    /// decision. An admin says so for each person: nobody is one until
    /// then, admins included.
    #[serde(default)]
    pub dcg: bool,
    /// True when they are in the override group: they may agree to override
    /// a deadlock between the people who decide together
    /// ([`crate::together`]). An admin says so for each person.
    #[serde(default)]
    pub overrides: bool,
    /// True for the CTO: overriding their choice takes more people to
    /// agree. An admin says so.
    #[serde(default)]
    pub cto: bool,
    /// Who added them. `None` for the first person, set when the service
    /// was installed.
    pub added_by: Option<Login>,
    /// When they were added.
    pub added_at: DateTime<Utc>,
}

/// The people who may sign in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeopleResponse {
    /// Everyone on the list.
    pub people: Vec<Person>,
}

/// Lets a person sign in, or changes what is said of someone on the list:
/// whether they are a DCG team member, may agree to an override, or are the
/// CTO.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddPersonRequest {
    /// Their GitHub login.
    pub login: Login,
    /// Whether they are a DCG team member, who reads every restricted
    /// decision. Not given: as they are, and no for someone new.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dcg: Option<bool>,
    /// Whether they may agree to override a deadlock. Not given: as they
    /// are, and no for someone new.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overrides: Option<bool>,
    /// Whether they are the CTO. Not given: as they are, and no for someone
    /// new.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cto: Option<bool>,
}

/// One person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonResponse {
    /// The person as listed.
    pub person: Person,
}

/// What holds a device's token, which decides what the token may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeviceKind {
    /// A person's own computer or phone. Its token is kept in the system
    /// keychain and may do whatever the person may. This is the default, so
    /// a device recorded before kinds existed reads as a person's.
    #[default]
    Person,
    /// A command line tool that agents use, which keeps its token in a
    /// file. Its token can file decisions and describe them, and never
    /// answer one: see [`crate::agent`].
    Agent,
    /// Another tool of the team's that reads the feed, such as a roadmap
    /// tool or a dashboard of pull requests, on a machine that is no
    /// person's own. Its token reads the feed ([`crate::feed`]) and does
    /// nothing else. Only an admin makes one, and it is the admin's.
    Feed,
}

impl DeviceKind {
    /// The kind as it is written in JSON: `person` or `agent`.
    pub fn as_str(self) -> &'static str {
        match self {
            DeviceKind::Person => "person",
            DeviceKind::Agent => "agent",
            DeviceKind::Feed => "feed",
        }
    }

    /// Reads the JSON form. `None` for anything else.
    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "person" => Some(DeviceKind::Person),
            "agent" => Some(DeviceKind::Agent),
            "feed" => Some(DeviceKind::Feed),
            _ => None,
        }
    }
}

impl fmt::Display for DeviceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A computer or phone that holds a token. The token itself is never part
/// of this.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    /// Its id.
    pub id: DeviceId,
    /// The name its owner gave it, such as "Sam's Mac Studio".
    pub name: String,
    /// What holds its token: a person's own device, or a tool for agents.
    /// A device written before kinds existed is a person's.
    #[serde(default)]
    pub kind: DeviceKind,
    /// Whose it is. It acts as this person.
    pub owner: Login,
    /// When its token was made.
    pub created_at: DateTime<Utc>,
    /// When it last called.
    pub last_seen_at: Option<DateTime<Utc>>,
    /// When its token was revoked. `None` while the token works.
    pub revoked_at: Option<DateTime<Utc>>,
}

/// Makes a token for a computer or phone of the caller's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateDeviceRequest {
    /// A name to know it by, such as "Sam's Mac Studio".
    pub name: String,
    /// What will hold the token. A person's own device when not given.
    /// Say `agent` for a token that a tool for agents keeps in a file: it
    /// can file decisions and never answer one. Say `feed` for a token
    /// that another tool reads the feed with and does nothing else: only
    /// an admin may make one.
    #[serde(default)]
    pub kind: DeviceKind,
}

/// The answer to making a token. This is the only time the token is ever
/// sent: keep it in the system keychain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateDeviceResponse {
    /// The new device.
    pub device: Device,
    /// Its token.
    pub token: DeviceToken,
}

/// A device's token. It is a secret, so it does not print: its `Debug`
/// form hides the value, and it has no `Display` at all.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DeviceToken(String);

impl DeviceToken {
    /// Wraps a token value.
    pub fn new(value: String) -> Self {
        Self(value)
    }

    /// The token value, to send as a bearer token or to store in the
    /// keychain. Never log it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for DeviceToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DeviceToken(hidden)")
    }
}

/// Which devices to list. Sent as a query string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListDevicesQuery {
    /// True: every person's devices, which only an admin may ask for.
    /// False (the default): the caller's own.
    pub all: Option<bool>,
}

/// A list of devices: the caller's own, or everyone's for an admin who
/// asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevicesResponse {
    /// The devices, revoked ones included.
    pub devices: Vec<Device>,
}

/// Whether the service is up. The only answer given without a sign-in, so
/// it says nothing about the register.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthResponse {
    /// True when the service can reach its database.
    pub ok: bool,
    /// The version of the service that answered.
    pub version: String,
    /// The version of this contract it speaks ([`crate::SCHEMA_VERSION`]).
    pub schema_version: u32,
    /// When the service last backed up its database, so that anyone can
    /// see that backups are made. Left out before the first one, and by a
    /// service older than 0.6.1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_backup_at: Option<DateTime<Utc>>,
}

/// Everything in the register, as one document. Tokens and sign-in
/// sessions are not part of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResponse {
    /// When the export was made.
    pub exported_at: DateTime<Utc>,
    /// The version of this contract the export is written in.
    pub schema_version: u32,
    /// Every decision.
    pub decisions: Vec<Decision>,
    /// Every grading ever received, the replaced ones included.
    pub gradings: Vec<GradingRecord>,
    /// Every action.
    pub actions: Vec<Action>,
    /// Every grading job.
    pub jobs: Vec<GradingJob>,
    /// The whole history.
    pub events: Vec<Event>,
    /// Every inbox draft.
    pub drafts: Vec<InboxDraft>,
    /// Everyone who may sign in.
    pub people: Vec<Person>,
    /// Every device, without its token.
    pub devices: Vec<Device>,
    /// Every expectation, with its whole exchange.
    #[serde(default)]
    pub expectations: Vec<Expectation>,
    /// Every team.
    #[serde(default)]
    pub teams: Vec<Team>,
    /// Every question one person asked another, with its whole exchange.
    #[serde(default)]
    pub questions: Vec<Question>,
    /// Every epic of the roadmap, with what belongs to it.
    #[serde(default)]
    pub epics: Vec<Epic>,
    /// Every category of the roadmap.
    #[serde(default)]
    pub categories: Vec<Category>,
    /// Every GitHub epic issue an app has reported, with when it first
    /// did. An issue in here never makes a second epic.
    #[serde(default)]
    pub epic_imports: Vec<EpicImport>,
    /// Every run of the roadmap's automatic grouping, with what its
    /// thread was given and what it did.
    #[serde(default)]
    pub grouping_runs: Vec<GroupingRun>,
    /// Every run of a roadmap job ("What's left?"), with what its thread
    /// was given and what it answered.
    #[serde(default)]
    pub roadmap_runs: Vec<RoadmapRun>,
    /// Everyone's Slack nudge settings. A Slack member ID is not a
    /// secret: it only names an account.
    #[serde(default)]
    pub nudge_settings: Vec<NudgeSettings>,
    /// Every nudge the service sent or set out to send. The text of a
    /// message is never kept.
    #[serde(default)]
    pub nudges: Vec<NudgeRecord>,
}

/// One GitHub epic issue an app has reported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EpicImport {
    /// The issue.
    pub anchor: IssueRef,
    /// When it was first reported.
    pub at: DateTime<Utc>,
}

/// One grading in an export, with the decision it is of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GradingRecord {
    /// The decision graded.
    pub decision: DecisionId,
    /// The grading.
    pub grading: Grading,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{at, device, login};

    #[test]
    fn should_never_print_a_token() {
        let token = DeviceToken::new("dt_live_SECRETVALUE".to_owned());
        assert_eq!(format!("{token:?}"), "DeviceToken(hidden)");
        let response = CreateDeviceResponse {
            device: Device {
                id: device("mac"),
                name: "Sam's Mac Studio".to_owned(),
                kind: DeviceKind::Person,
                owner: login("sam"),
                created_at: at(0),
                last_seen_at: None,
                revoked_at: None,
            },
            token,
        };
        assert!(!format!("{response:?}").contains("SECRETVALUE"));
        assert!(!format!("{response:#?}").contains("SECRETVALUE"));
    }

    #[test]
    fn should_send_the_token_once_in_the_answer_to_creating_a_device() {
        let token = DeviceToken::new("dt_live_SECRETVALUE".to_owned());
        assert_eq!(token.expose(), "dt_live_SECRETVALUE");
        assert_eq!(
            serde_json::to_string(&token).unwrap(),
            "\"dt_live_SECRETVALUE\""
        );
        // A listed device has no field a token could be in.
        let listed = serde_json::to_value(Device {
            id: device("mac"),
            name: "Mac".to_owned(),
            kind: DeviceKind::Agent,
            owner: login("sam"),
            created_at: at(0),
            last_seen_at: Some(at(5)),
            revoked_at: None,
        })
        .unwrap();
        let keys: Vec<&str> = listed
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert!(!keys.iter().any(|key| key.to_lowercase().contains("token")));
        assert_eq!(keys.len(), 7);
        assert_eq!(listed["kind"], "agent");
    }

    #[test]
    fn should_read_a_device_without_a_kind_as_a_persons() {
        // What a store wrote, and a client sent, before kinds existed.
        let old: Device = serde_json::from_value(serde_json::json!({
            "id": "dev_1",
            "name": "Mac",
            "owner": "sam",
            "createdAt": "2026-12-16T12:00:00Z",
            "lastSeenAt": null,
            "revokedAt": null
        }))
        .unwrap();
        assert_eq!(old.kind, DeviceKind::Person);
        let request: CreateDeviceRequest =
            serde_json::from_value(serde_json::json!({"name": "Mac"})).unwrap();
        assert_eq!(request.kind, DeviceKind::Person);
        let request: CreateDeviceRequest =
            serde_json::from_value(serde_json::json!({"name": "decide", "kind": "agent"})).unwrap();
        assert_eq!(request.kind, DeviceKind::Agent);
        assert!(
            serde_json::from_value::<CreateDeviceRequest>(
                serde_json::json!({"name": "x", "kind": "robot"})
            )
            .is_err()
        );
        assert_eq!(DeviceKind::Agent.to_string(), "agent");
        assert_eq!(DeviceKind::from_key("person"), Some(DeviceKind::Person));
        assert_eq!(DeviceKind::from_key("Agent"), None);
    }

    #[test]
    fn should_show_the_kind_of_the_calling_device_in_who_am_i() {
        let me = MeResponse {
            login: login("sam"),
            admin: false,
            dcg: false,
            device: Some(Device {
                id: device("tool"),
                name: "decide on the Mac Studio".to_owned(),
                kind: DeviceKind::Agent,
                owner: login("sam"),
                created_at: at(0),
                last_seen_at: None,
                revoked_at: None,
            }),
        };
        let json = serde_json::to_value(&me).unwrap();
        assert_eq!(json["device"]["kind"], "agent");
        assert_eq!(serde_json::from_value::<MeResponse>(json).unwrap(), me);
    }

    #[test]
    fn should_say_nothing_about_the_register_in_health() {
        let health = HealthResponse {
            ok: true,
            version: "0.1.0".to_owned(),
            schema_version: crate::SCHEMA_VERSION,
            last_backup_at: None,
        };
        assert_eq!(
            serde_json::to_string(&health).unwrap(),
            r#"{"ok":true,"version":"0.1.0","schemaVersion":1}"#
        );
    }
}
