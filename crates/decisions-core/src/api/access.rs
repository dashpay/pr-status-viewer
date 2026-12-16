//! Calls about who may use the register and from where, and about the
//! service itself: who am I, people, devices, health and export.

use std::fmt;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::action::Action;
use crate::decision::Decision;
use crate::event::Event;
use crate::grading::Grading;
use crate::ids::{DecisionId, DeviceId, Login};
use crate::inbox::InboxDraft;
use crate::job::GradingJob;

/// Who the caller is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeResponse {
    /// The caller's GitHub login.
    pub login: Login,
    /// True when the caller may add and remove people.
    pub admin: bool,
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

/// Lets a person sign in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddPersonRequest {
    /// Their GitHub login.
    pub login: Login,
}

/// One person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonResponse {
    /// The person as listed.
    pub person: Person,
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
        assert_eq!(keys.len(), 6);
    }

    #[test]
    fn should_say_nothing_about_the_register_in_health() {
        let health = HealthResponse {
            ok: true,
            version: "0.1.0".to_owned(),
            schema_version: crate::SCHEMA_VERSION,
        };
        assert_eq!(
            serde_json::to_string(&health).unwrap(),
            r#"{"ok":true,"version":"0.1.0","schemaVersion":1}"#
        );
    }
}
