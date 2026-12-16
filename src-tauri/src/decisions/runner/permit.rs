//! The proof that "This computer carries out decisions" is on.

use crate::model::RunnerConfig;

/// Proof that the person has turned on "This computer carries out
/// decisions". `t3::cli::run` refuses to start a thread or send a message
/// without one.
///
/// Only the runner can make it: the one way is [`ActPermit::when_enabled`],
/// which is visible in this module alone and answers `None` for settings
/// that have the switch off. It is made right before each acting call from
/// the settings as they are then, and never kept: it cannot be copied or
/// cloned.
///
/// The type can be named anywhere, so that a function can ask for one:
///
/// ```
/// use pr_status_viewer_lib::decisions::runner::ActPermit;
/// fn needs_the_switch(_permit: &ActPermit) {}
/// ```
///
/// It cannot be built outside the runner, whatever the settings say:
///
/// ```compile_fail,E0451
/// use pr_status_viewer_lib::decisions::runner::ActPermit;
/// let permit = ActPermit { _only_the_runner: () };
/// ```
///
/// ```compile_fail,E0624
/// use pr_status_viewer_lib::decisions::runner::ActPermit;
/// use pr_status_viewer_lib::model::RunnerConfig;
/// let mut settings = RunnerConfig::default();
/// settings.enabled = true;
/// let permit = ActPermit::when_enabled(&settings);
/// ```
///
/// and it cannot be copied to be kept for later:
///
/// ```compile_fail,E0599
/// use pr_status_viewer_lib::decisions::runner::ActPermit;
/// fn keep(permit: &ActPermit) -> ActPermit {
///     permit.clone()
/// }
/// ```
#[derive(Debug)]
pub struct ActPermit {
    _only_the_runner: (),
}

impl ActPermit {
    /// A permit when, and only when, the switch is on in `settings`.
    pub(super) fn when_enabled(settings: &RunnerConfig) -> Option<Self> {
        settings.enabled.then_some(Self {
            _only_the_runner: (),
        })
    }

    /// A permit for a test of what sits behind the gate, run against a
    /// stand-in for the `t3` command. Not part of any build of the app.
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        Self {
            _only_the_runner: (),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_exist_only_while_the_switch_is_on() {
        let mut settings = RunnerConfig::default();
        assert!(!settings.enabled, "the switch is off by default");
        assert!(ActPermit::when_enabled(&settings).is_none());
        settings.enabled = true;
        assert!(ActPermit::when_enabled(&settings).is_some());
        // Nothing else about the settings can stand in for the switch.
        settings.enabled = false;
        settings.max_starts_per_day = 50;
        settings.grade_new_decisions = true;
        assert!(ActPermit::when_enabled(&settings).is_none());
    }
}
