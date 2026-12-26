//! Versions: the release an epic is planned for, such as "Platform
//! v5.2.0" or "Core v24".
//!
//! In the records it is called a release ([`super::Epic::release`]),
//! because an epic's `version` is already the count of its changes. To
//! people it is the epic's version.
//!
//! An epic stores one, or none. A person sets it, and then holds it; the
//! import and the automatic grouping set none. What a screen shows is the
//! epic's effective release ([`super::Epic::effective_release`]): the
//! stored one, or, when there is none, the one guessed from the milestone
//! an app last saw its GitHub issue in ([`guess`]). Worked out, never
//! stored.
//!
//! Each project numbers its own releases, so a release names its project:
//! the guess puts the project's name before the milestone ([`label`]).
//! Releases are listed in the order of [`order`]: by their words without
//! regard to case, and by their numbers as numbers, so "Platform v5.10"
//! comes after "Platform v5.9".

use std::cmp::Ordering;

use crate::ids::Repo;

/// The names people call the projects whose releases the team plans by.
/// Any other repository is called by its own name, the part after the
/// slash.
const PROJECT_LABELS: [(&str, &str); 4] = [
    ("dashpay/platform", "Platform"),
    ("dashpay/dash", "Core"),
    ("dashpay/dash-evo-tool", "Dash Evo Tool"),
    ("dashpay/grovedb", "GroveDB"),
];

/// What people call the project `repo` in a release's name: "Platform"
/// for `dashpay/platform`, "Core" for `dashpay/dash`, and for a
/// repository that is not in the table its own name. Names compare
/// without regard to case.
pub fn label(repo: &Repo) -> String {
    let name = repo.as_str();
    PROJECT_LABELS
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name))
        .map_or_else(
            || name.rsplit('/').next().unwrap_or(name).to_owned(),
            |(_, label)| (*label).to_owned(),
        )
}

/// A release as it is kept: with no space at either end and one space
/// between its words. `None` for nothing but spaces.
pub fn clean(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// The release guessed for an epic whose GitHub issue, in `repo`, was last
/// seen in `milestone`: the project's name and the milestone, as in
/// "Platform v5.2.0". A milestone that already starts with the project's
/// name is kept as it is. `None` for an empty milestone.
pub fn guess(repo: &Repo, milestone: &str) -> Option<String> {
    let milestone = clean(milestone)?;
    let project = label(repo);
    let named = milestone
        .get(..project.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(&project));
    Some(if named {
        milestone
    } else {
        format!("{project} {milestone}")
    })
}

/// One run of a release's name: digits, read as a number, or anything
/// else, compared without regard to case.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Run {
    Number(u128),
    Text(String),
}

fn runs(text: &str) -> Vec<Run> {
    let mut runs = Vec::new();
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let digits = first.is_ascii_digit();
        let end = rest
            .find(|c: char| c.is_ascii_digit() != digits)
            .unwrap_or(rest.len());
        let (run, after) = rest.split_at(end);
        runs.push(if digits {
            // A number too long to hold sorts as the largest.
            Run::Number(run.parse().unwrap_or(u128::MAX))
        } else {
            Run::Text(run.to_lowercase())
        });
        rest = after;
    }
    runs
}

/// The order releases are listed in: words without regard to case,
/// numbers as numbers, and, for two that differ only in case, the text
/// itself, so that the order is always the same.
pub fn order(a: &str, b: &str) -> Ordering {
    runs(a).cmp(&runs(b)).then_with(|| a.cmp(b))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::testing::repo;

    #[test]
    fn should_call_the_known_projects_by_their_names_and_the_others_by_their_own() {
        assert_eq!(label(&repo("dashpay/platform")), "Platform");
        assert_eq!(label(&repo("DashPay/Dash")), "Core");
        assert_eq!(label(&repo("dashpay/dash-evo-tool")), "Dash Evo Tool");
        assert_eq!(label(&repo("dashpay/grovedb")), "GroveDB");
        assert_eq!(label(&repo("dashpay/dashj")), "dashj");
    }

    #[test]
    fn should_keep_a_release_with_one_space_between_its_words() {
        assert_eq!(
            clean("  Platform   v5.2.0 ").as_deref(),
            Some("Platform v5.2.0")
        );
        assert_eq!(clean(" \t "), None);
        assert_eq!(clean(""), None);
    }

    #[test]
    fn should_guess_a_release_from_the_project_and_the_milestone() {
        let platform = repo("dashpay/platform");
        assert_eq!(
            guess(&platform, "v5.2.0").as_deref(),
            Some("Platform v5.2.0")
        );
        assert_eq!(
            guess(&repo("dashpay/dash"), " v24 ").as_deref(),
            Some("Core v24")
        );
        // A milestone that names its project already is kept as it is.
        assert_eq!(
            guess(&platform, "platform v6").as_deref(),
            Some("platform v6")
        );
        assert_eq!(guess(&platform, "  "), None);
    }

    #[test]
    fn should_order_releases_by_their_words_and_their_numbers_as_numbers() {
        let mut releases = vec![
            "Platform v5.10.0",
            "platform v5.9.0",
            "Core v24",
            "Platform v6.0.0",
            "Core v9",
            "Platform v5.2.0",
        ];
        releases.sort_by(|a, b| order(a, b));
        assert_eq!(
            releases,
            [
                "Core v9",
                "Core v24",
                "Platform v5.2.0",
                "platform v5.9.0",
                "Platform v5.10.0",
                "Platform v6.0.0",
            ]
        );
        // Two that differ only in case still have one order.
        assert_eq!(order("core v1", "Core v1"), Ordering::Greater);
        assert_eq!(order("Core v1", "Core v1"), Ordering::Equal);
    }
}
