//! The team's Google OAuth client: who the register hands it to, and that
//! nothing of it is stored.

use decisions_core::api::{DeviceKind, ErrorCode, GoogleClient};
use pretty_assertions::assert_eq;

use super::refused;
use crate::testing::*;

fn client() -> GoogleClient {
    GoogleClient::from_setting(
        "123-abc.apps.googleusercontent.com",
        Some("GOCSPX-not-a-real-secret"),
    )
    .unwrap()
}

#[test]
fn should_hand_the_client_to_a_persons_own_device_and_to_nobody_else() {
    let register = team();
    register.set_google_client(Some(client()));
    assert!(register.has_google_client());

    let view = register.read_google_client(&mac("bob")).unwrap();
    assert_eq!(view.client, Some(client()));

    // A browser session has no use for it.
    let error = refused(
        register.read_google_client(&person("bob")),
        ErrorCode::NotAllowed,
    );
    assert!(error.message.contains("not to a browser"), "{error:?}");

    // Nor has an agent's device, or a feed token.
    for kind in [DeviceKind::Agent, DeviceKind::Feed] {
        refused(
            register.read_google_client(&mac("sam").with_kind(kind)),
            ErrorCode::NotAllowed,
        );
    }
}

#[test]
fn should_answer_with_no_client_when_the_service_was_given_none() {
    let register = team();
    assert!(!register.has_google_client());
    assert_eq!(
        register.read_google_client(&mac("bob")).unwrap().client,
        None
    );

    // Given one and then none again: it is handed out no longer.
    register.set_google_client(Some(client()));
    register.set_google_client(None);
    assert_eq!(
        register.read_google_client(&mac("bob")).unwrap().client,
        None
    );
}

#[test]
fn should_refuse_the_call_on_a_restricted_local_register() {
    let register = local();
    register.set_google_client(Some(client()));
    refused(
        register.read_google_client(&mac("sam")),
        ErrorCode::NotAllowed,
    );
}

#[test]
fn should_keep_the_client_out_of_the_export_and_out_of_debug_output() {
    let register = team();
    register.set_google_client(Some(client()));
    let export = register.operator_export(at(0)).unwrap();
    let written = serde_json::to_string(&export).unwrap();
    assert!(!written.contains("GOCSPX"), "the export holds the secret");
    assert!(!written.contains("googleusercontent"));
    let shown = format!("{register:?}");
    assert!(!shown.contains("GOCSPX"), "Debug shows the secret");
}
