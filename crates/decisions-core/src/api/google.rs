//! The team's Google OAuth client, which the team's service hands to a
//! person's own app.
//!
//! An app that reads a person's meetings from Google Meet signs them in to
//! Google as the team's OAuth client (a Desktop app client of the team's
//! Google Workspace). The operator sets that client once, on the team's
//! service, and each app asks for it: nobody copies it into a file on
//! their own computer, and it is changed in one place.

use serde::{Deserialize, Serialize};

/// The longest client id and client secret a service hands out.
pub const MAX_GOOGLE_CLIENT_CHARS: usize = 300;

/// A Google OAuth client for installed apps.
///
/// Google does not treat an installed app's client secret as a secret
/// (every copy of the app holds it), but it is handled as one here all the
/// same: it is written to no log, and `Debug` leaves it out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleClient {
    /// The client id, such as `123456789-abc.apps.googleusercontent.com`.
    pub client_id: String,
    /// The client secret, when Google issued one for the client.
    pub client_secret: Option<String>,
}

impl GoogleClient {
    /// A client from what an operator set. `None` when the id is blank; a
    /// blank secret counts as none. Both are trimmed.
    pub fn from_setting(client_id: &str, client_secret: Option<&str>) -> Option<Self> {
        let client_id = client_id.trim();
        if client_id.is_empty() {
            return None;
        }
        Some(Self {
            client_id: client_id.to_owned(),
            client_secret: client_secret
                .map(str::trim)
                .filter(|secret| !secret.is_empty())
                .map(str::to_owned),
        })
    }

    /// True when both values could be a client's: printable ASCII with no
    /// space, and not longer than [`MAX_GOOGLE_CLIENT_CHARS`]. Google's
    /// are; anything else is a mistake in a setting.
    pub fn is_well_formed(&self) -> bool {
        fn plain(text: &str) -> bool {
            !text.is_empty()
                && text.len() <= MAX_GOOGLE_CLIENT_CHARS
                && text.bytes().all(|b| b.is_ascii_graphic())
        }
        plain(&self.client_id) && self.client_secret.as_deref().is_none_or(plain)
    }
}

impl std::fmt::Debug for GoogleClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoogleClient")
            .field("client_id", &self.client_id)
            .field(
                "client_secret",
                &self.client_secret.as_ref().map(|_| "(hidden)"),
            )
            .finish()
    }
}

/// Answer of `readGoogleClient`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleClientView {
    /// The team's Google OAuth client, or nothing when the service was
    /// given none: reading meetings from Google Meet is then not set up
    /// for the team.
    pub client: Option<GoogleClient>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn should_write_the_view_in_camel_case_and_null_when_there_is_no_client() {
        let view = GoogleClientView {
            client: GoogleClient::from_setting(" id.apps ", Some(" GOCSPX-x\n")),
        };
        assert_eq!(
            serde_json::to_value(&view).unwrap(),
            serde_json::json!({"client": {"clientId": "id.apps", "clientSecret": "GOCSPX-x"}})
        );
        let none = GoogleClientView { client: None };
        assert_eq!(
            serde_json::to_value(&none).unwrap(),
            serde_json::json!({"client": null})
        );
        assert_eq!(
            serde_json::from_str::<GoogleClientView>(r#"{"client":null}"#).unwrap(),
            none
        );
    }

    #[test]
    fn should_take_a_blank_id_as_no_client_and_a_blank_secret_as_none() {
        assert_eq!(GoogleClient::from_setting("  ", Some("secret")), None);
        assert_eq!(
            GoogleClient::from_setting("id.apps", Some("  ")),
            Some(GoogleClient {
                client_id: "id.apps".to_owned(),
                client_secret: None,
            })
        );
    }

    #[test]
    fn should_never_show_the_secret_in_debug_output() {
        let client = GoogleClient::from_setting("id.apps", Some("GOCSPX-very-secret")).unwrap();
        let shown = format!("{client:?}");
        assert!(shown.contains("id.apps"));
        assert!(!shown.contains("GOCSPX"));
    }

    #[test]
    fn should_tell_a_plain_value_from_a_mistake() {
        let client = |id: &str, secret: Option<&str>| GoogleClient {
            client_id: id.to_owned(),
            client_secret: secret.map(str::to_owned),
        };
        assert!(
            client("123-abc.apps.googleusercontent.com", Some("GOCSPX-a_b-c")).is_well_formed()
        );
        assert!(client("123-abc.apps.googleusercontent.com", None).is_well_formed());
        assert!(!client("two words", None).is_well_formed());
        assert!(!client("id", Some("line\nbreak")).is_well_formed());
        assert!(!client(&"a".repeat(MAX_GOOGLE_CLIENT_CHARS + 1), None).is_well_formed());
    }
}
