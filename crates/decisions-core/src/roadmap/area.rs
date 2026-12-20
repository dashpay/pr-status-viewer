//! Areas: the three parts of the team's work an epic can be in, Mobile,
//! Platform and Core.
//!
//! An epic stores zero or more areas ([`super::Epic::areas`]), a set. A
//! person sets them, and then holds them; the automatic grouping may set
//! them on an epic that has none and that nobody holds; the import sets
//! none. What a screen shows is the epic's effective areas
//! ([`super::Epic::effective_areas`]): the stored ones, or, when there
//! are none, the one guessed from its project by the one table here
//! ([`Area::of_project`]). Worked out, never stored.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::Repo;

/// One of the three areas of the team's work. In JSON it is one word:
/// `mobile`, `platform` or `core`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Area {
    /// The wallets on phones and the libraries they are built on.
    Mobile,
    /// Dash Platform: the chain, its SDKs and its tools.
    Platform,
    /// Dash Core: the node and the libraries close to it.
    Core,
}

/// The repositories whose epics are guessed to be Core.
const CORE_REPOSITORIES: [&str; 2] = ["dashpay/dash", "dashpay/rust-dashcore"];

/// The repositories whose epics are guessed to be Mobile.
const MOBILE_REPOSITORIES: [&str; 3] = [
    "dashpay/dashwallet-ios",
    "dashpay/dash-wallet",
    "dashpay/dashj",
];

impl Area {
    /// Every area, in the order they are listed to people.
    pub const ALL: [Area; 3] = [Area::Mobile, Area::Platform, Area::Core];

    /// The word shown to people.
    pub fn label(self) -> &'static str {
        match self {
            Area::Mobile => "Mobile",
            Area::Platform => "Platform",
            Area::Core => "Core",
        }
    }

    /// The word in JSON and in a query string, such as `mobile`.
    pub fn as_str(self) -> &'static str {
        match self {
            Area::Mobile => "mobile",
            Area::Platform => "platform",
            Area::Core => "core",
        }
    }

    /// Reads the JSON word of an area, as [`Area::as_str`] writes it, in
    /// any case and with spaces around it. `None` for anything else.
    pub fn parse(text: &str) -> Option<Area> {
        let text = text.trim();
        Area::ALL
            .into_iter()
            .find(|area| area.as_str().eq_ignore_ascii_case(text))
    }

    /// The area guessed from the repository an epic is about: the one
    /// fixed table. `dashpay/dash` and `dashpay/rust-dashcore` are Core;
    /// `dashpay/dashwallet-ios`, `dashpay/dash-wallet` and `dashpay/dashj`
    /// are Mobile; every other repository, and no repository at all, is
    /// Platform. Names compare without regard to case.
    pub fn of_project(project: Option<&Repo>) -> Area {
        let Some(project) = project else {
            return Area::Platform;
        };
        let name = project.as_str();
        if CORE_REPOSITORIES
            .iter()
            .any(|known| known.eq_ignore_ascii_case(name))
        {
            Area::Core
        } else if MOBILE_REPOSITORIES
            .iter()
            .any(|known| known.eq_ignore_ascii_case(name))
        {
            Area::Mobile
        } else {
            Area::Platform
        }
    }
}

/// `areas` as a set is kept: each area once, in the order of
/// [`Area::ALL`].
pub fn area_set(areas: &[Area]) -> Vec<Area> {
    Area::ALL
        .into_iter()
        .filter(|area| areas.contains(area))
        .collect()
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::testing::repo;

    #[test]
    fn should_guess_the_area_of_a_project_from_the_one_table() {
        for (name, area) in [
            ("dashpay/dash", Area::Core),
            ("dashpay/rust-dashcore", Area::Core),
            ("DashPay/Rust-DashCore", Area::Core),
            ("dashpay/dashwallet-ios", Area::Mobile),
            ("dashpay/dash-wallet", Area::Mobile),
            ("dashpay/dashj", Area::Mobile),
            ("dashpay/platform", Area::Platform),
            ("dashpay/grovedb", Area::Platform),
            ("someone/dash", Area::Platform),
        ] {
            assert_eq!(Area::of_project(Some(&repo(name))), area, "{name}");
        }
        assert_eq!(Area::of_project(None), Area::Platform);
    }

    #[test]
    fn should_keep_areas_as_a_set_in_the_listed_order() {
        assert_eq!(
            area_set(&[Area::Core, Area::Mobile, Area::Core]),
            vec![Area::Mobile, Area::Core]
        );
        assert_eq!(area_set(&[]), Vec::<Area>::new());
    }

    #[test]
    fn should_write_each_area_as_one_word_and_say_it_in_words() {
        assert_eq!(
            serde_json::to_value(Area::ALL).unwrap(),
            serde_json::json!(["mobile", "platform", "core"])
        );
        let labels: Vec<&str> = Area::ALL.into_iter().map(Area::label).collect();
        assert_eq!(labels, ["Mobile", "Platform", "Core"]);
        for area in Area::ALL {
            assert_eq!(Area::parse(area.as_str()), Some(area));
            assert_eq!(
                serde_json::to_value(area).unwrap(),
                serde_json::json!(area.as_str())
            );
        }
        assert_eq!(Area::parse(" Mobile "), Some(Area::Mobile));
        assert_eq!(Area::parse("wallet"), None);
    }
}
