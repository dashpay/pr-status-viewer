//! The models the threads run on: the newest model of each family this
//! version knows, and the one rule that a thread never runs an older model
//! of a family than that.
//!
//! A computer's settings name a model for each grader tier, and a settings
//! file keeps the name it was written with. So a name alone goes stale: a
//! file written when Opus 5.5 was the newest Opus would keep grading on it
//! after Opus 5.6 came out. [`latest_of`] is applied whenever a thread's
//! model is chosen, so the name in a file says which family, and this table
//! says which model of it.
//!
//! T3 Code has no command that lists the models a provider offers, so the
//! table is here and a new model is a change to it.

/// The newest model of each family: the family's name, as every model id
/// of it starts, and the id of its newest model. Change a line when a
/// newer model of a family is out.
pub const LATEST: &[(&str, &str)] = &[
    ("claude-fable", "claude-fable-5-2"),
    ("claude-opus", "claude-opus-5-6"),
];

/// The newest Fable: the top grading model unless a computer's settings
/// name another.
pub const LATEST_FABLE: &str = "claude-fable-5-2";
/// The newest Opus: the standard grading model unless a computer's
/// settings name another, and the model of every QA run.
pub const LATEST_OPUS: &str = "claude-opus-5-6";

/// The version in a model id of `family`: `(5, 6)` for `claude-opus-5-6`
/// and `(5, 0)` for `claude-opus-5`. `None` for an id of another family,
/// and for one that is not the family's name and a plain version (a date,
/// a suffix, a variant): such an id is never changed.
fn version_in(model: &str, family: &str) -> Option<(u8, u8)> {
    let rest = model.strip_prefix(family)?.strip_prefix('-')?;
    let mut parts = rest.split('-');
    let number = |part: &str| {
        (1..=2)
            .contains(&part.len())
            .then(|| part.parse::<u8>().ok())
            .flatten()
    };
    let major = number(parts.next()?)?;
    let minor = match parts.next() {
        Some(part) => number(part)?,
        None => 0,
    };
    parts.next().is_none().then_some((major, minor))
}

/// The model a thread runs when its settings name `model`: the newest
/// model of the same family when `model` is an older one of a family in
/// [`LATEST`], and `model` itself otherwise.
///
/// So `claude-opus-5-5` gives `claude-opus-5-6`. A model of a family the
/// table does not hold, a model newer than the table's, and an id that is
/// not a family's name and a plain version are returned as they are, with
/// the spaces around them dropped.
pub fn latest_of(model: &str) -> &str {
    let model = model.trim();
    for (family, latest) in LATEST {
        let (Some(named), Some(newest)) = (version_in(model, family), version_in(latest, family))
        else {
            continue;
        };
        return if named < newest { latest } else { model };
    }
    model
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn should_run_the_newest_model_of_the_family_a_name_is_of() {
        assert_eq!(latest_of("claude-opus-5-5"), "claude-opus-5-6");
        assert_eq!(latest_of("claude-opus-5"), "claude-opus-5-6");
        assert_eq!(latest_of("claude-opus-4-8"), "claude-opus-5-6");
        assert_eq!(latest_of("claude-fable-5-1"), "claude-fable-5-2");
        assert_eq!(latest_of("claude-fable-5"), "claude-fable-5-2");
        // The newest stays, with the spaces around a name dropped.
        assert_eq!(latest_of("claude-opus-5-6"), "claude-opus-5-6");
        assert_eq!(latest_of(" claude-fable-5-2 "), "claude-fable-5-2");
        // One family is never changed into another.
        assert!(latest_of("claude-opus-4-5").starts_with("claude-opus-"));
        assert!(latest_of("claude-fable-5-1").starts_with("claude-fable-"));
    }

    #[test]
    fn should_leave_alone_what_it_does_not_know_to_be_older() {
        for model in [
            // Newer than this version knows: someone set it by hand.
            "claude-opus-5-7",
            "claude-opus-6",
            "claude-fable-6-0",
            // Other families.
            "claude-sonnet-5-5",
            "gpt-5.2-codex",
            "my-standard-model",
            // Not a family's name and a plain version.
            "claude-opus-4-20250514",
            "claude-opus-5-5[1m]",
            "claude-opus-5-5-fast",
            "claude-opus",
            "claude-opus-",
            "claude-opus-latest",
            "claude-opusx-5-5",
            "",
        ] {
            assert_eq!(latest_of(model), model, "{model}");
        }
    }

    #[test]
    fn should_keep_the_table_to_one_newest_model_a_family() {
        for (index, (family, latest)) in LATEST.iter().enumerate() {
            // The newest is a model of its family with a plain version,
            // and it is its own newest.
            assert!(version_in(latest, family).is_some(), "{latest}");
            assert_eq!(latest_of(latest), *latest);
            // No family twice, and none that is the start of another, so
            // that a name is of one family only.
            for (other, _) in &LATEST[index + 1..] {
                assert!(!other.starts_with(family) && !family.starts_with(other));
            }
        }
        // The two the defaults name are the table's.
        assert_eq!(latest_of("claude-fable-1"), LATEST_FABLE);
        assert_eq!(latest_of("claude-opus-1"), LATEST_OPUS);
    }
}
