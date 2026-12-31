//! Whether a PR can be squash-merged from the app, and if not, why.
//!
//! One rule list serves both the snapshot (from the facts of the last sync)
//! and the merge confirmation (from a fresh `merge_check`). First match wins.

use crate::github::types::{
    GhFinding, GhFindingReviewer, GhFindingStatus, GhMergeCheck, GhMergeFacts, GhMergeable,
    GhSeverity,
};
use crate::model::{MergeCheck, MergeReadiness};

/// Shown when a fresh check finds the PR merged or closed.
pub const CLOSED_REASON: &str = "This pull request is already merged or closed.";

/// The first thing in the way of a squash merge, or ready. In order:
///
/// 1. the viewer lacks write access;
/// 2. the repo does not allow squash merges;
/// 3. the PR is a draft;
/// 4. the review bot still holds a blocker or a suggestion ([`holds`]);
/// 5. merge conflicts;
/// 6. the repo uses a merge queue (merging must go through it, on GitHub);
/// 7. otherwise ready.
///
/// CI, a missing review, other unresolved comments, a branch that is behind
/// and a merge state GitHub has not worked out never stop the merge here:
/// the confirmation names them ([`warnings`]) and GitHub has the last word.
/// GitHub calls all of the first two BLOCKED without saying whether the
/// viewer may go past the rule (`viewerCanMergeAsAdmin` is false for people
/// a ruleset lets through), so the app offers the merge and shows GitHub's
/// own refusal when there is one.
pub fn readiness(facts: &GhMergeFacts, findings: &[GhFinding], is_draft: bool) -> MergeReadiness {
    let reason = if !facts.viewer_can_merge {
        "You do not have permission to merge in this repository.".to_owned()
    } else if !facts.squash_allowed {
        "This repository does not allow squash merges.".to_owned()
    } else if is_draft || facts.merge_state == "DRAFT" {
        "Draft pull requests cannot be merged.".to_owned()
    } else if let Some(held) = held_by_bot(findings) {
        held
    } else if has_conflicts(facts) {
        format!("Merge conflicts with {}.", base(facts))
    } else if facts.merge_queue {
        "This repository uses a merge queue. Merge it on GitHub.".to_owned()
    } else {
        return MergeReadiness {
            ready: true,
            reason: None,
        };
    };
    MergeReadiness {
        ready: false,
        reason: Some(reason),
    }
}

/// What the confirmation says about a merge that is offered although GitHub
/// may object to it. These inform; they do not stop the merge.
fn warnings(facts: &GhMergeFacts) -> Vec<String> {
    let mut out = Vec::new();
    if facts.unresolved_threads > 0 {
        out.push(format!(
            "{} not resolved.",
            counted(facts.unresolved_threads, "comment is", "comments are")
        ));
    }
    match facts.merge_state.as_str() {
        "BLOCKED" => out.push(
            "GitHub's branch rules are not met: a required check or review is missing. \
             Merging goes past them if your account may; otherwise GitHub refuses."
                .to_owned(),
        ),
        "BEHIND" => out.push(format!(
            "The branch is behind {}. Merging goes past that rule if your account may; otherwise GitHub refuses.",
            base(facts)
        )),
        "CLEAN" | "HAS_HOOKS" | "UNSTABLE" if facts.mergeable == GhMergeable::Mergeable => {}
        _ => out.push(
            "GitHub is still working out whether this can merge. It refuses if there are conflicts."
                .to_owned(),
        ),
    }
    out
}

/// Whether the review bot still holds `f` against the merge: a blocker or a
/// suggestion of its last round that it did not lift, or defer, in a thread
/// nobody has resolved.
fn holds(f: &GhFinding) -> bool {
    f.reviewer == GhFindingReviewer::ReviewBot
        && matches!(f.severity, GhSeverity::Blocking | GhSeverity::Suggestion)
        && matches!(
            f.status,
            GhFindingStatus::Stands | GhFindingStatus::Disputed
        )
        && !f.thread_resolved
}

/// "PastaClaw has 1 blocker and 2 suggestions open.", or `None`.
fn held_by_bot(findings: &[GhFinding]) -> Option<String> {
    let count = |severity: GhSeverity| {
        let n = findings
            .iter()
            .filter(|f| f.severity == severity && holds(f))
            .count();
        u32::try_from(n).unwrap_or(u32::MAX)
    };
    let parts: Vec<String> = [
        (count(GhSeverity::Blocking), "blocker", "blockers"),
        (count(GhSeverity::Suggestion), "suggestion", "suggestions"),
    ]
    .into_iter()
    .filter(|(n, ..)| *n > 0)
    .map(|(n, one, many)| counted(n, one, many))
    .collect();
    (!parts.is_empty()).then(|| format!("PastaClaw has {} open.", parts.join(" and ")))
}

fn counted(n: u32, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn base(facts: &GhMergeFacts) -> &str {
    if facts.base_branch.is_empty() {
        "the base branch"
    } else {
        &facts.base_branch
    }
}

/// GitHub reports merge conflicts with the base branch: `mergeable` is
/// CONFLICTING or the merge state is DIRTY. False while GitHub has not
/// worked it out (UNKNOWN), whatever comes before it in `readiness`.
pub(crate) fn has_conflicts(facts: &GhMergeFacts) -> bool {
    facts.mergeable == GhMergeable::Conflicting || facts.merge_state == "DIRTY"
}

/// The answer to the merge confirmation's "can this merge now?". A PR that
/// is no longer open is never ready.
pub fn merge_check(id: String, check: &GhMergeCheck) -> MergeCheck {
    let merge = if check.is_open {
        readiness(&check.facts, &check.findings, check.is_draft)
    } else {
        MergeReadiness {
            ready: false,
            reason: Some(CLOSED_REASON.to_owned()),
        }
    };
    MergeCheck {
        id,
        head_sha: check.head_sha.clone(),
        base_branch: check.facts.base_branch.clone(),
        commit_title: check.commit_title.clone(),
        unresolved_threads: check.facts.unresolved_threads,
        warnings: if merge.ready {
            warnings(&check.facts)
        } else {
            Vec::new()
        },
        merge,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use GhFindingReviewer::*;
    use GhFindingStatus::*;
    use GhSeverity::*;
    use pretty_assertions::assert_eq;

    /// A PR GitHub would merge right now.
    fn clean() -> GhMergeFacts {
        GhMergeFacts {
            node_id: "PR_1".into(),
            base_branch: "main".into(),
            review_threads: 3,
            unresolved_threads: 0,
            mergeable: GhMergeable::Mergeable,
            merge_state: "CLEAN".into(),
            squash_allowed: true,
            viewer_can_merge: true,
            merge_queue: false,
        }
    }

    fn with(f: impl FnOnce(&mut GhMergeFacts)) -> GhMergeFacts {
        let mut facts = clean();
        f(&mut facts);
        facts
    }

    fn reason(facts: &GhMergeFacts, findings: &[GhFinding], draft: bool) -> Option<String> {
        let r = readiness(facts, findings, draft);
        assert_eq!(r.ready, r.reason.is_none(), "{facts:?}");
        r.reason
    }

    /// A finding of the review bot that stands in an open thread.
    fn open(severity: GhSeverity) -> GhFinding {
        GhFinding {
            reviewer: ReviewBot,
            severity,
            status: Stands,
            thread_resolved: false,
        }
    }

    #[test]
    fn ci_reviews_and_other_comments_never_stop_the_merge() {
        for state in [
            "CLEAN",
            "HAS_HOOKS",
            "UNSTABLE",
            "BLOCKED",
            "BEHIND",
            "UNKNOWN",
            "SOMETHING_NEW",
            "",
        ] {
            for mergeable in [GhMergeable::Mergeable, GhMergeable::Unknown] {
                let facts = with(|f| {
                    f.merge_state = state.into();
                    f.mergeable = mergeable;
                    f.unresolved_threads = 3;
                });
                assert_eq!(reason(&facts, &[], false), None, "{facts:?}");
            }
        }
    }

    #[test]
    fn an_open_blocker_or_suggestion_of_the_bot_stops_it() {
        let says = |findings: &[GhFinding]| reason(&clean(), findings, false);
        let (b, s) = (open(Blocking), open(Suggestion));
        assert_eq!(says(&[b]).unwrap(), "PastaClaw has 1 blocker open.");
        assert_eq!(says(&[s, s]).unwrap(), "PastaClaw has 2 suggestions open.");
        assert_eq!(
            says(&[s, b, b]).unwrap(),
            "PastaClaw has 2 blockers and 1 suggestion open."
        );
        // Whatever GitHub says about the branch rules.
        let blocked = with(|f| f.merge_state = "BLOCKED".into());
        assert!(reason(&blocked, &[s], false).is_some());
    }

    #[test]
    fn what_the_bot_no_longer_holds_does_not() {
        for severity in [Blocking, Suggestion] {
            for (status, held) in [
                (Stands, true),
                (Disputed, true),
                (Resolved, false),
                (Withdrawn, false),
                (NoLongerApplies, false),
                (Deferred, false),
            ] {
                let f = GhFinding {
                    status,
                    ..open(severity)
                };
                assert_eq!(
                    reason(&clean(), &[f], false).is_some(),
                    held,
                    "{severity:?} {status:?}"
                );
                // A resolved thread is settled, whatever the bot says.
                let settled = GhFinding {
                    thread_resolved: true,
                    ..f
                };
                assert_eq!(reason(&clean(), &[settled], false), None, "{settled:?}");
            }
        }
        // Nitpicks, and everything CodeRabbit says.
        let coderabbit = GhFinding {
            reviewer: CodeRabbit,
            ..open(Blocking)
        };
        assert_eq!(reason(&clean(), &[open(Nitpick), coderabbit], false), None);
    }

    #[test]
    fn conflicts_whatever_comes_first() {
        assert!(!has_conflicts(&clean()));
        assert!(has_conflicts(&with(
            |f| f.mergeable = GhMergeable::Conflicting
        )));
        assert!(has_conflicts(&with(|f| {
            f.mergeable = GhMergeable::Unknown;
            f.merge_state = "DIRTY".into();
        })));
        // Not worked out yet, or in the way for another reason: no conflicts.
        assert!(!has_conflicts(&with(|f| {
            f.mergeable = GhMergeable::Unknown;
            f.merge_state = "UNKNOWN".into();
        })));
        assert!(!has_conflicts(&with(|f| f.merge_state = "BEHIND".into())));
        // The merge reason names the first rule; the flag still says it.
        let both = with(|f| f.mergeable = GhMergeable::Conflicting);
        assert_eq!(
            reason(&both, &[open(Blocking)], false).as_deref(),
            Some("PastaClaw has 1 blocker open.")
        );
        assert!(has_conflicts(&both));
    }

    #[test]
    fn rules_apply_in_order() {
        // Everything wrong at once: each fix reveals the next rule.
        let mut facts = GhMergeFacts {
            node_id: "PR_1".into(),
            base_branch: String::new(),
            review_threads: 4,
            unresolved_threads: 2,
            mergeable: GhMergeable::Unknown,
            merge_state: "DRAFT".into(),
            squash_allowed: false,
            viewer_can_merge: false,
            merge_queue: true,
        };
        let held = [open(Suggestion)];
        let mut seen = vec![reason(&facts, &held, true)];
        facts.viewer_can_merge = true;
        seen.push(reason(&facts, &held, true));
        facts.squash_allowed = true;
        seen.push(reason(&facts, &held, true));
        // GitHub's own word on a draft counts too.
        seen.push(reason(&facts, &held, false));
        facts.merge_state = "DIRTY".into();
        seen.push(reason(&facts, &held, false));
        seen.push(reason(&facts, &[], false));
        facts.base_branch = "v5.2-dev".into();
        seen.push(reason(&facts, &[], false));
        facts.merge_state = "BLOCKED".into();
        seen.push(reason(&facts, &[], false));
        facts.merge_queue = false;
        seen.push(reason(&facts, &[], false));
        let seen: Vec<String> = seen
            .into_iter()
            .map(|r| r.unwrap_or_else(|| "ready".into()))
            .collect();
        assert_eq!(
            seen,
            vec![
                "You do not have permission to merge in this repository.",
                "This repository does not allow squash merges.",
                "Draft pull requests cannot be merged.",
                "Draft pull requests cannot be merged.",
                "PastaClaw has 1 suggestion open.",
                "Merge conflicts with the base branch.",
                "Merge conflicts with v5.2-dev.",
                "This repository uses a merge queue. Merge it on GitHub.",
                "ready",
            ]
        );
    }

    #[test]
    fn the_confirmation_warns_of_what_github_may_refuse() {
        let first = |f: fn(&mut GhMergeFacts)| warnings(&with(f)).join(" | ");
        for state in ["CLEAN", "HAS_HOOKS", "UNSTABLE"] {
            let facts = with(|f| f.merge_state = state.into());
            assert_eq!(warnings(&facts), Vec::<String>::new(), "{state}");
        }
        assert!(
            first(|f| f.merge_state = "BLOCKED".into())
                .starts_with("GitHub's branch rules are not met")
        );
        assert!(
            first(|f| f.merge_state = "BEHIND".into()).starts_with("The branch is behind main.")
        );
        let unknown = "GitHub is still working out whether this can merge.";
        assert!(first(|f| f.merge_state = "UNKNOWN".into()).starts_with(unknown));
        assert!(first(|f| f.mergeable = GhMergeable::Unknown).starts_with(unknown));
        assert_eq!(
            first(|f| f.unresolved_threads = 1),
            "1 comment is not resolved."
        );
        let both = warnings(&with(|f| {
            f.unresolved_threads = 3;
            f.merge_state = "BLOCKED".into();
        }));
        assert_eq!(both.len(), 2);
        assert_eq!(both[0], "3 comments are not resolved.");
    }

    fn gh_check(is_open: bool) -> GhMergeCheck {
        GhMergeCheck {
            head_sha: "abc123".into(),
            is_draft: false,
            is_open,
            commit_title: "feat: thing (#7)".into(),
            facts: with(|f| f.unresolved_threads = 1),
            findings: Vec::new(),
        }
    }

    #[test]
    fn merge_check_carries_the_facts() {
        let mut gh = gh_check(true);
        assert_eq!(
            merge_check("o/r#7".into(), &gh),
            MergeCheck {
                id: "o/r#7".into(),
                head_sha: "abc123".into(),
                base_branch: "main".into(),
                commit_title: "feat: thing (#7)".into(),
                unresolved_threads: 1,
                warnings: vec!["1 comment is not resolved.".into()],
                merge: MergeReadiness {
                    ready: true,
                    reason: None
                },
            }
        );
        // One that is not ready has its reason, and no warnings beside it.
        gh.findings = vec![open(Blocking)];
        let held = merge_check("o/r#7".into(), &gh);
        assert_eq!(
            held.merge.reason.as_deref(),
            Some("PastaClaw has 1 blocker open.")
        );
        assert!(held.warnings.is_empty());
    }

    #[test]
    fn a_closed_pr_is_never_ready() {
        let mut gh = gh_check(false);
        // Even with every other fact in order, and before the permission rule.
        gh.facts.viewer_can_merge = false;
        let check = merge_check("o/r#7".into(), &gh);
        assert!(!check.merge.ready);
        assert_eq!(check.merge.reason.as_deref(), Some(CLOSED_REASON));
    }
}
