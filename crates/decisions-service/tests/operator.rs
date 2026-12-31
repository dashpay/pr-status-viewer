//! The operator's commands, against a database file in a temporary folder.

mod common;

use chrono::Utc;
use common::login;
use decisions_core::api::ExportResponse;
use decisions_register::TOKEN_PREFIX;
use decisions_service::open_register;
use decisions_service::operator::{DeviceCommand, Operator, PersonCommand, run};
use pretty_assertions::assert_eq;

/// Runs a command on the database at `path`, as the binary does: the
/// file is opened, the command runs, the file is closed. Returns what was
/// written to standard output and to standard error.
fn command(path: &std::path::Path, command: Operator) -> Result<(String, String), String> {
    let register = open_register(path).map_err(|error| error.to_string())?;
    let (mut out, mut notes) = (Vec::new(), Vec::new());
    run(&register, command, Utc::now(), &mut out, &mut notes).map_err(|error| error.to_string())?;
    Ok((
        String::from_utf8(out).unwrap(),
        String::from_utf8(notes).unwrap(),
    ))
}

fn add(name: &str, admin: bool) -> Operator {
    Operator::Person(PersonCommand::Add {
        login: login(name),
        admin,
        dcg: None,
        overrides: None,
        cto: None,
    })
}

#[test]
fn should_manage_people_from_the_command_line() {
    let folder = tempfile::tempdir().unwrap();
    let db = folder.path().join("decisions.sqlite3");

    // The first person on an empty list is an admin, asked for or not.
    let (out, notes) = command(&db, add("sam", false)).unwrap();
    assert_eq!(out, "");
    assert_eq!(notes, "sam is an admin.\n");
    let (_, notes) = command(&db, add("ana", false)).unwrap();
    assert_eq!(notes, "ana is on the list.\n");
    // Adding again changes nothing; `--admin` makes an admin.
    let (_, notes) = command(&db, add("ANA", false)).unwrap();
    assert_eq!(notes, "ana is on the list.\n");

    let (out, _) = command(&db, Operator::Person(PersonCommand::List)).unwrap();
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("sam\tadmin\t-\tadded "), "{out}");
    assert!(lines[1].starts_with("ana\tmember\t-\tadded "), "{out}");

    // Who reads every restricted decision is said for each person, and
    // stays as it was said until it is said again.
    let dcg = |dcg| {
        Operator::Person(PersonCommand::Add {
            login: login("ana"),
            admin: false,
            dcg,
            overrides: None,
            cto: None,
        })
    };
    for asked in [Some(true), None] {
        let (_, notes) = command(&db, dcg(asked)).unwrap();
        assert_eq!(
            notes,
            "ana is on the list and a DCG team member, who reads every restricted decision.\n"
        );
    }
    let (out, _) = command(&db, Operator::Person(PersonCommand::List)).unwrap();
    assert!(out.contains("ana\tmember\tdcg\tadded "), "{out}");
    let (_, notes) = command(&db, dcg(Some(false))).unwrap();
    assert_eq!(notes, "ana is on the list.\n");

    // So is who may agree to an override, and who the CTO is.
    let role = |overrides, cto| {
        Operator::Person(PersonCommand::Add {
            login: login("ana"),
            admin: false,
            dcg: None,
            overrides,
            cto,
        })
    };
    let (_, notes) = command(&db, role(Some(true), Some(true))).unwrap();
    assert_eq!(
        notes,
        "ana is on the list.\nThey may agree to override a deadlock.\nThey are the CTO.\n"
    );
    let (out, _) = command(&db, Operator::Person(PersonCommand::List)).unwrap();
    assert!(out.trim_end().ends_with("\toverrides\tcto"), "{out}");
    let (_, notes) = command(&db, role(Some(false), Some(false))).unwrap();
    assert_eq!(notes, "ana is on the list.\n");

    // The last admin stays.
    let error = command(
        &db,
        Operator::Person(PersonCommand::Remove {
            login: login("sam"),
        }),
    )
    .unwrap_err();
    assert_eq!(
        error,
        "sam is the only admin, and the last admin cannot be removed."
    );
    let (_, notes) = command(&db, add("ana", true)).unwrap();
    assert_eq!(notes, "ana is an admin.\n");
    command(
        &db,
        Operator::Person(PersonCommand::Remove {
            login: login("sam"),
        }),
    )
    .unwrap();
    let (out, _) = command(&db, Operator::Person(PersonCommand::List)).unwrap();
    assert_eq!(out.lines().count(), 1);
    assert!(
        command(
            &db,
            Operator::Person(PersonCommand::Remove {
                login: login("nobody"),
            }),
        )
        .is_err()
    );
}

#[test]
fn should_print_a_device_token_once_and_alone() {
    let folder = tempfile::tempdir().unwrap();
    let db = folder.path().join("decisions.sqlite3");
    command(&db, add("sam", false)).unwrap();

    let create = |name: &str| {
        Operator::Device(DeviceCommand::Create {
            login: login("sam"),
            name: name.to_owned(),
            agent: false,
            feed: false,
        })
    };
    let (out, notes) = command(&db, create("Sam's Mac Studio")).unwrap();
    // Standard output is the token and a line end, nothing else, so it
    // can be piped straight into a keychain.
    let token = out.strip_suffix('\n').unwrap();
    assert!(token.starts_with(TOKEN_PREFIX));
    assert_eq!(token.len(), TOKEN_PREFIX.len() + 43);
    assert!(!token.contains(char::is_whitespace));
    assert!(notes.starts_with("Made device dev_1 for sam (Sam's Mac Studio)."));
    assert!(!notes.contains(token));

    // It works, after the file was closed and opened again.
    let register = open_register(&db).unwrap();
    let caller = register.authenticate_token(token, Utc::now()).unwrap();
    assert_eq!(caller.login, login("sam"));
    assert_eq!(caller.computer.as_deref(), Some("Sam's Mac Studio"));
    assert!(caller.admin);
    drop(register);

    // Nobody who is not on the list gets one.
    let error = command(
        &db,
        Operator::Device(DeviceCommand::Create {
            login: login("stranger"),
            name: "Mac".to_owned(),
            agent: false,
            feed: false,
        }),
    )
    .unwrap_err();
    assert_eq!(
        error,
        "stranger is not on the list of people who may sign in."
    );

    let (out, _) = command(&db, Operator::Device(DeviceCommand::List)).unwrap();
    assert_eq!(out.lines().count(), 1);
    assert!(
        out.starts_with("dev_1\tsam\tperson\tSam's Mac Studio\tmade "),
        "{out}"
    );
    assert!(out.contains("last seen "), "{out}");
    assert!(!out.contains(token));

    let (_, notes) = command(
        &db,
        Operator::Device(DeviceCommand::Revoke {
            id: "dev_1".parse().unwrap(),
        }),
    )
    .unwrap();
    assert_eq!(
        notes,
        "Device dev_1 is revoked. Its token no longer works.\n"
    );
    let register = open_register(&db).unwrap();
    assert!(register.authenticate_token(token, Utc::now()).is_none());
    drop(register);
    let (out, _) = command(&db, Operator::Device(DeviceCommand::List)).unwrap();
    assert!(out.contains("\trevoked "), "{out}");
    assert!(
        command(
            &db,
            Operator::Device(DeviceCommand::Revoke {
                id: "dev_7".parse().unwrap(),
            }),
        )
        .is_err()
    );
}

#[test]
fn should_make_a_token_for_the_tool_agents_use_and_list_its_kind() {
    let folder = tempfile::tempdir().unwrap();
    let db = folder.path().join("decisions.sqlite3");
    command(&db, add("sam", false)).unwrap();
    let create = |name: &str, agent: bool| {
        Operator::Device(DeviceCommand::Create {
            login: login("sam"),
            name: name.to_owned(),
            agent,
            feed: false,
        })
    };
    command(&db, create("Sam's Mac Studio", false)).unwrap();
    let (out, notes) = command(&db, create("decide on the Mac Studio", true)).unwrap();
    let token = out.strip_suffix('\n').unwrap();
    assert!(token.starts_with(TOKEN_PREFIX));
    assert_eq!(
        notes,
        "Made agent device dev_2 for sam (decide on the Mac Studio). This is its token, shown once: give it to `decide setup`. It can file decisions and never answer one. In that person's name it can also close a decision they decide, and set and move expectations.\n"
    );
    assert!(!notes.contains(token));

    let register = open_register(&db).unwrap();
    let caller = register.authenticate_token(token, Utc::now()).unwrap();
    assert!(caller.is_agent());
    assert_eq!(caller.login, login("sam"));
    drop(register);

    let (out, _) = command(&db, Operator::Device(DeviceCommand::List)).unwrap();
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(
        lines[0].starts_with("dev_1\tsam\tperson\tSam's Mac Studio\tmade "),
        "{out}"
    );
    assert!(
        lines[1].starts_with("dev_2\tsam\tagent\tdecide on the Mac Studio\tmade "),
        "{out}"
    );
}

#[test]
fn should_make_a_feed_token_only_for_an_admin_and_list_its_kind() {
    let folder = tempfile::tempdir().unwrap();
    let db = folder.path().join("decisions.sqlite3");
    command(&db, add("sam", false)).unwrap();
    command(&db, add("ana", false)).unwrap();
    let create = |who: &str| {
        Operator::Device(DeviceCommand::Create {
            login: login(who),
            name: "Roadmap tool".to_owned(),
            agent: false,
            feed: true,
        })
    };
    // ana is on the list, and not an admin.
    let error = command(&db, create("ana")).unwrap_err();
    assert_eq!(
        error,
        "Only an admin may make a feed token, and ana is not one."
    );
    let (out, notes) = command(&db, create("sam")).unwrap();
    let token = out.strip_suffix('\n').unwrap();
    assert!(token.starts_with(TOKEN_PREFIX));
    assert_eq!(
        notes,
        "Made feed token dev_1 for sam (Roadmap tool). This is its token, shown once: give it to the tool that reads the feed, which sends it as `Authorization: Bearer <token>`. It reads the feed and nothing else.\n"
    );
    assert!(!notes.contains(token));

    let register = open_register(&db).unwrap();
    let caller = register.authenticate_token(token, Utc::now()).unwrap();
    assert_eq!(caller.kind, decisions_core::api::DeviceKind::Feed);
    drop(register);
    let (out, _) = command(&db, Operator::Device(DeviceCommand::List)).unwrap();
    assert!(
        out.starts_with("dev_1\tsam\tfeed\tRoadmap tool\tmade "),
        "{out}"
    );
}

#[test]
fn should_export_and_back_up_the_database() {
    let folder = tempfile::tempdir().unwrap();
    let db = folder.path().join("decisions.sqlite3");
    command(&db, add("sam", false)).unwrap();
    let (token, _) = command(
        &db,
        Operator::Device(DeviceCommand::Create {
            login: login("sam"),
            name: "Mac".to_owned(),
            agent: false,
            feed: false,
        }),
    )
    .unwrap();

    let (out, notes) = command(&db, Operator::Export).unwrap();
    assert_eq!(notes, "");
    let export: ExportResponse = serde_json::from_str(&out).unwrap();
    assert_eq!(export.people.len(), 1);
    assert_eq!(export.devices.len(), 1);
    assert!(export.decisions.is_empty());
    assert!(!out.contains(token.trim()));
    assert!(!out.to_lowercase().contains("hash"));

    let copy = folder.path().join("copy.sqlite3");
    let (out, notes) = command(&db, Operator::Backup(copy.clone())).unwrap();
    assert_eq!(out, "");
    assert!(notes.starts_with("Wrote a copy of the database to "));
    // The copy is a register of its own, with the same people in it, and
    // the token works against it too: it is a full copy.
    let (people, _) = command(&copy, Operator::Person(PersonCommand::List)).unwrap();
    assert!(people.starts_with("sam\tadmin"));
    let restored = open_register(&copy).unwrap();
    assert!(
        restored
            .authenticate_token(token.trim(), Utc::now())
            .is_some()
    );
    // A copy is never written over a file.
    let error = command(&db, Operator::Backup(copy.clone())).unwrap_err();
    assert!(
        error.ends_with("already exists; a copy is never written over a file"),
        "{error}"
    );
}
