//! People, devices and their tokens, browser sessions, and the export.

use chrono::TimeDelta;
use decisions_core::api::{
    AddPersonRequest, CreateDeviceRequest, DeviceKind, ErrorCode, FileDecisionRequest,
    ListDevicesQuery,
};
use pretty_assertions::assert_eq;

use super::refused;
use crate::testing::*;
use crate::{
    Caller, PRELOGIN_LIFETIME, PreLogin, Register, SESSION_LIFETIME, TOKEN_PREFIX, random_id,
};

fn admin() -> Caller {
    person("sam").with_admin()
}

fn device(register: &Register, who: &str, name: &str) -> (decisions_core::api::Device, String) {
    let made = register
        .create_device(
            &person(who),
            CreateDeviceRequest {
                name: name.to_owned(),
                kind: DeviceKind::Person,
            },
            at(0),
        )
        .unwrap();
    (made.device, made.token.expose().to_owned())
}

#[test]
fn should_make_the_first_person_an_admin_and_keep_one_admin_always() {
    let register = team();
    let people = register.list_people(&person("bob")).unwrap().people;
    let seen: Vec<(&str, bool)> = people
        .iter()
        .map(|person| (person.login.as_str(), person.admin))
        .collect();
    assert_eq!(seen, vec![("sam", true), ("ana", false), ("bob", false)]);
    assert!(people.iter().all(|person| person.added_by.is_none()));

    // Only an admin changes the list.
    let add = |login_text: &str| AddPersonRequest {
        login: login(login_text),
        dcg: None,
        overrides: None,
        cto: None,
    };
    refused(
        register.add_person(&person("ana"), add("eve"), at(1)),
        ErrorCode::NotAllowed,
    );
    refused(
        register.remove_person(&person("ana"), &login("bob"), at(1)),
        ErrorCode::NotAllowed,
    );
    let added = register.add_person(&admin(), add("Eve"), at(2)).unwrap();
    assert_eq!(added.person.login.as_str(), "Eve");
    assert!(!added.person.admin);
    assert_eq!(added.person.added_by, Some(login("sam")));
    assert_eq!(added.person.added_at, at(2));
    // Adding her again, in another letter case, changes nothing.
    let again = register.add_person(&admin(), add("eve"), at(3)).unwrap();
    assert_eq!(again.person, added.person);
    assert_eq!(register.operator_people().unwrap().len(), 4);

    // The last admin stays, whoever asks.
    let error = refused(
        register.remove_person(&admin(), &login("sam"), at(4)),
        ErrorCode::NotAllowed,
    );
    assert_eq!(
        error.message,
        "sam is the only admin, and the last admin cannot be removed."
    );
    refused(
        register.operator_remove_person(&login("sam"), at(4)),
        ErrorCode::NotAllowed,
    );
    refused(
        register.remove_person(&admin(), &login("nobody"), at(4)),
        ErrorCode::NotFound,
    );
    // With a second admin, the first can go.
    let promoted = register
        .operator_add_person(&login("ana"), true, crate::Marks::default(), at(5))
        .unwrap();
    assert!(promoted.admin);
    register
        .remove_person(&admin(), &login("sam"), at(6))
        .unwrap();
    let left: Vec<String> = register
        .operator_people()
        .unwrap()
        .into_iter()
        .map(|person| person.login.to_string())
        .collect();
    assert_eq!(left, vec!["ana", "bob", "Eve"]);
}

#[test]
fn should_refuse_a_decider_who_could_not_sign_in() {
    let register = team();
    let mut filing = filing();
    filing.decider = Some(login("stranger"));
    let error = refused(
        register.file_decision(
            &mac("ana"),
            FileDecisionRequest {
                key: key("stranger-0001"),
                filing,
                thread: None,
                moved: None,
            },
            at(0),
        ),
        ErrorCode::InvalidInput,
    );
    assert_eq!(error.problems[0].field, "decider");
}

#[test]
fn should_hand_out_a_token_once_and_know_its_device_by_it() {
    let register = team();
    let (device, token) = device(&register, "ana", "Ana's Mac Studio");
    assert_eq!(device.id.as_str(), "dev_1");
    assert_eq!(device.owner, login("ana"));
    assert_eq!(device.last_seen_at, None);
    assert!(token.starts_with(TOKEN_PREFIX));
    // 32 random bytes in base64url after the prefix.
    assert_eq!(token.len(), TOKEN_PREFIX.len() + 43);

    let caller = register.authenticate_token(&token, at(1)).unwrap();
    assert_eq!(
        caller,
        Caller {
            login: login("ana"),
            device: Some(device.id.clone()),
            computer: Some("Ana's Mac Studio".to_owned()),
            kind: DeviceKind::Person,
            admin: false,
            dcg: false,
            knows_restricted: true,
        }
    );
    let me = register.who_am_i(&caller).unwrap();
    assert_eq!(me.login, login("ana"));
    assert_eq!(me.device.unwrap().last_seen_at, Some(at(1)));

    // Anything else is nobody: a near miss, another prefix, no token.
    let mut near = token.clone();
    near.pop();
    near.push(if token.ends_with('A') { 'B' } else { 'A' });
    for wrong in [
        near.as_str(),
        "",
        "dcs_",
        &token[4..],
        &token.to_uppercase(),
    ] {
        assert_eq!(register.authenticate_token(wrong, at(1)), None, "{wrong}");
    }
    // Neither the token nor anything made from it is in the listing.
    let listed = register
        .list_devices(&person("ana"), ListDevicesQuery::default())
        .unwrap();
    let json = serde_json::to_string(&listed).unwrap();
    assert!(!json.contains(&token[4..]));
    assert!(!json.to_lowercase().contains("hash"));
}

#[test]
fn should_note_when_a_device_was_last_seen_at_most_once_a_minute() {
    let register = team();
    let (device, token) = device(&register, "ana", "Mac");
    let seen = |register: &Register| {
        register
            .operator_devices()
            .unwrap()
            .into_iter()
            .find(|found| found.id == device.id)
            .unwrap()
            .last_seen_at
    };
    register.authenticate_token(&token, at(1)).unwrap();
    assert_eq!(seen(&register), Some(at(1)));
    register
        .authenticate_token(&token, at(1) + TimeDelta::seconds(59))
        .unwrap();
    assert_eq!(seen(&register), Some(at(1)));
    register.authenticate_token(&token, at(2)).unwrap();
    assert_eq!(seen(&register), Some(at(2)));
}

#[test]
fn should_let_a_person_manage_their_own_devices_and_an_admin_any() {
    let register = team();
    let (hers, her_token) = device(&register, "ana", "Mac");
    let (his, his_token) = device(&register, "bob", "Laptop");
    let own = |who: &Caller| -> Vec<String> {
        register
            .list_devices(who, ListDevicesQuery::default())
            .unwrap()
            .devices
            .into_iter()
            .map(|device| device.id.to_string())
            .collect()
    };
    assert_eq!(own(&person("ana")), vec!["dev_1"]);
    assert_eq!(own(&person("bob")), vec!["dev_2"]);
    // An admin's own list is still their own; everyone's is asked for.
    assert!(own(&admin()).is_empty());
    let everyone = ListDevicesQuery { all: Some(true) };
    assert_eq!(
        register
            .list_devices(&admin(), everyone)
            .unwrap()
            .devices
            .len(),
        2
    );
    refused(
        register.list_devices(&person("ana"), everyone),
        ErrorCode::NotAllowed,
    );

    // Another person's device is as good as not there.
    refused(
        register.revoke_device(&person("ana"), &his.id, at(1)),
        ErrorCode::NotFound,
    );
    assert!(register.authenticate_token(&his_token, at(1)).is_some());
    // An admin revokes any; its token stops working at once.
    register.revoke_device(&admin(), &his.id, at(2)).unwrap();
    assert_eq!(register.authenticate_token(&his_token, at(2)), None);
    let revoked = &register.operator_devices().unwrap()[1];
    assert_eq!(revoked.revoked_at, Some(at(2)));
    // Revoking again is fine and does not move the time.
    register.revoke_device(&admin(), &his.id, at(3)).unwrap();
    assert_eq!(
        register.operator_devices().unwrap()[1].revoked_at,
        Some(at(2))
    );
    // A person revokes their own.
    register
        .revoke_device(&person("ana"), &hers.id, at(4))
        .unwrap();
    assert_eq!(register.authenticate_token(&her_token, at(4)), None);

    // A device cannot make more tokens; a name is needed; a stranger
    // gets none.
    refused(
        register.create_device(
            &mac("ana"),
            CreateDeviceRequest {
                name: "Second".to_owned(),
                kind: DeviceKind::Person,
            },
            at(5),
        ),
        ErrorCode::NotAllowed,
    );
    refused(
        register.create_device(
            &person("ana"),
            CreateDeviceRequest {
                name: "  ".to_owned(),
                kind: DeviceKind::Person,
            },
            at(5),
        ),
        ErrorCode::InvalidInput,
    );
    refused(
        register.operator_create_device(&login("stranger"), "Mac", DeviceKind::Person, at(5)),
        ErrorCode::NotAllowed,
    );
    refused(
        register.operator_revoke_device(&"dev_99".parse().unwrap(), at(5)),
        ErrorCode::NotFound,
    );
}

#[test]
fn should_shut_a_removed_person_out_everywhere_at_once() {
    let register = team();
    let (_, token) = device(&register, "bob", "Laptop");
    let session = random_id().unwrap();
    assert_eq!(
        register
            .create_session(&session, &login("BOB"), None, at(0))
            .unwrap(),
        Some(login("bob"))
    );
    assert!(register.authenticate_token(&token, at(1)).is_some());
    assert!(register.authenticate_session(&session, at(1)).is_some());

    register
        .remove_person(&admin(), &login("bob"), at(2))
        .unwrap();
    assert_eq!(register.authenticate_token(&token, at(3)), None);
    assert_eq!(register.authenticate_session(&session, at(3)), None);
    // Put back on the list, the old token and session stay dead.
    register
        .add_person(
            &admin(),
            AddPersonRequest {
                login: login("bob"),
                dcg: None,
                overrides: None,
                cto: None,
            },
            at(4),
        )
        .unwrap();
    assert_eq!(register.authenticate_token(&token, at(5)), None);
    assert_eq!(register.authenticate_session(&session, at(5)), None);
}

#[test]
fn should_give_a_session_only_to_someone_on_the_list() {
    let register = team();
    let id = random_id().unwrap();
    // Not on the list: no session, and nothing else to learn.
    assert_eq!(
        register
            .create_session(&id, &login("stranger"), None, at(0))
            .unwrap(),
        None
    );
    assert_eq!(register.authenticate_session(&id, at(1)), None);

    let spelled = register
        .create_session(&id, &login("SAM"), None, at(0))
        .unwrap();
    assert_eq!(spelled, Some(login("sam")));
    let caller = register.authenticate_session(&id, at(1)).unwrap();
    assert_eq!(caller, person("sam").with_admin());
    // It lasts thirty days, and not a moment longer.
    let end = at(0) + SESSION_LIFETIME;
    assert!(
        register
            .authenticate_session(&id, end - TimeDelta::seconds(1))
            .is_some()
    );
    assert_eq!(register.authenticate_session(&id, end), None);
    // Signing in again in the same browser ends the session it held.
    let next = random_id().unwrap();
    register
        .create_session(&next, &login("sam"), Some(&id), at(10))
        .unwrap();
    assert_eq!(register.authenticate_session(&id, at(11)), None);
    assert!(register.authenticate_session(&next, at(11)).is_some());
    register.end_session(&next).unwrap();
    assert_eq!(register.authenticate_session(&next, at(12)), None);
    // Text that is not a session id is never looked up.
    assert_eq!(register.authenticate_session("short", at(12)), None);
    // Expired rows go when asked.
    let stale = random_id().unwrap();
    register
        .create_session(&stale, &login("sam"), None, at(0))
        .unwrap();
    assert_eq!(register.purge_sign_ins(end).unwrap(), 1);
}

#[test]
fn should_let_a_sign_in_be_finished_once_and_only_in_time() {
    let register = team();
    let prelogin = PreLogin {
        state: random_id().unwrap(),
        verifier: random_id().unwrap(),
    };
    assert_eq!(format!("{prelogin:?}"), "PreLogin(hidden)");
    let id = random_id().unwrap();
    register.begin_sign_in(&id, &prelogin, at(0)).unwrap();
    assert!(register.has_sign_in(&id));
    assert!(!register.has_sign_in(&random_id().unwrap()));
    assert_eq!(
        register.take_sign_in(&id, at(1)).unwrap(),
        Some(prelogin.clone())
    );
    // Taken once: a second try finds nothing.
    assert_eq!(register.take_sign_in(&id, at(1)).unwrap(), None);
    assert!(!register.has_sign_in(&id));

    // One that took too long is gone as well.
    let slow = random_id().unwrap();
    register.begin_sign_in(&slow, &prelogin, at(0)).unwrap();
    assert_eq!(
        register
            .take_sign_in(&slow, at(0) + PRELOGIN_LIFETIME)
            .unwrap(),
        None
    );
    // Abandoned ones are cleared.
    let abandoned = random_id().unwrap();
    register
        .begin_sign_in(&abandoned, &prelogin, at(0))
        .unwrap();
    assert_eq!(register.purge_sign_ins(at(11)).unwrap(), 1);
    assert!(!register.has_sign_in(&abandoned));
}

#[test]
fn should_export_everything_but_the_secrets() {
    let register = team();
    let (_, token) = device(&register, "ana", "Mac");
    let session = random_id().unwrap();
    register
        .create_session(&session, &login("sam"), None, at(0))
        .unwrap();
    let prelogin = PreLogin {
        state: random_id().unwrap(),
        verifier: random_id().unwrap(),
    };
    register
        .begin_sign_in(&random_id().unwrap(), &prelogin, at(0))
        .unwrap();
    let graded = filed_and_graded(&register, "host", filing());
    decide(&register, &graded, "A", 20);
    register
        .file_draft(
            &mac("ana"),
            decisions_core::api::FileDraftRequest {
                key: key("sweep-0000-1"),
                filing: filing(),
                source_thread: thread("t-swept"),
                quote: "Either way works for me.".to_owned(),
            },
            at(21),
        )
        .unwrap();

    refused(
        register.export(&person("ana"), at(30)),
        ErrorCode::NotAllowed,
    );
    let export = register.export(&admin(), at(30)).unwrap();
    assert_eq!(export.exported_at, at(30));
    assert_eq!(export.schema_version, decisions_core::SCHEMA_VERSION);
    assert_eq!(export.decisions.len(), 1);
    assert_eq!(export.gradings.len(), 1);
    assert_eq!(export.jobs.len(), 1);
    assert_eq!(export.drafts.len(), 1);
    assert_eq!(export.people.len(), 3);
    assert_eq!(export.devices.len(), 1);
    // Filed, a grading asked for, graded, decided.
    assert!(export.events.len() >= 4);
    let json = serde_json::to_string(&export).unwrap();
    for secret in [
        token.as_str(),
        &token[4..],
        session.as_str(),
        prelogin.state.as_str(),
        prelogin.verifier.as_str(),
    ] {
        assert!(!json.contains(secret), "a secret is in the export");
    }
    assert!(!json.to_lowercase().contains("hash"));
    assert!(!json.contains("session"));
    // It reads back as the same document.
    let back: decisions_core::api::ExportResponse = serde_json::from_str(&json).unwrap();
    assert_eq!(back, export);
}

#[test]
fn should_say_it_is_up_without_saying_anything_else() {
    let register = team();
    file(&register, &mac("ana"), "host", filing(), 0);
    let health = register.health("0.1.0");
    assert_eq!(
        serde_json::to_string(&health).unwrap(),
        r#"{"ok":true,"version":"0.1.0","schemaVersion":1}"#
    );
}
