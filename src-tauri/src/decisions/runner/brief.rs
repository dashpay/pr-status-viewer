//! What a grading thread is started with: the brief, the schema its answer
//! is held to, and its title.
//!
//! The brief is the template in `grader_brief.md`, written for the model
//! that grades. The decision goes into it as core's `GraderInput` and
//! nothing else, so the author's pick, which that type leaves out, cannot
//! reach the grader through here.

use std::path::{Path, PathBuf};

use decisions_core::decision::ReadAt;
use decisions_core::grading::GraderInput;
use decisions_core::ids::{DecisionId, Repo};

/// The brief's template.
pub const TEMPLATE: &str = include_str!("grader_brief.md");
/// The schema a grading report is held to, generated from core's types
/// and committed at the top of the repository.
pub const GRADING_SCHEMA: &str = include_str!("../../../../schemas/grading.schema.json");
/// The schema's file in the app's cache folder.
pub const SCHEMA_FILE: &str = "decisions-grading.schema.json";
/// What a grading thread is sent, once, when it has finished and its last
/// message holds no usable report. Fixed: nothing of the decision or of
/// what the thread wrote goes into it. It is sent with the grading schema,
/// so the thread's answer is the report, handed in as data.
pub const HAND_IN_AGAIN: &str = "Hand in your final grading report again as the structured output of this turn: the same report you finished with, complete and unchanged. Do nothing else. No new research, no reading or running anything, and no tool other than the one that hands in the output.";
/// The longest title a thread is given.
const TITLE_CHARS: usize = 80;

/// The brief for grading `input`, in a worktree of `repo` based on `base`.
pub fn render(input: &GraderInput, repo: &Repo, base: &str) -> Result<String, String> {
    let json = serde_json::to_string_pretty(input)
        .map_err(|e| format!("The decision could not be written out for the grader: {e}."))?;
    // The decision last, and each placeholder replaced once, so that text
    // inside the decision is never read as a placeholder.
    let (head, tail) = TEMPLATE
        .split_once("{{INPUT}}")
        .ok_or("The grader's brief has no place for the decision.")?;
    let head = head
        .replace("{{DECISION_ID}}", input.id.as_str())
        .replace("{{REPOSITORY}}", repo.as_str())
        .replace("{{BASE}}", base);
    Ok(format!("{head}{json}{tail}"))
}

/// The title of the thread that grades `id`: `Grade D-12: <question>`, cut
/// to what T3 Code shows.
pub fn title(id: &DecisionId, question: &str) -> String {
    let question = question.split_whitespace().collect::<Vec<_>>().join(" ");
    let full = format!("Grade {id}: {question}");
    if full.chars().count() <= TITLE_CHARS {
        return full;
    }
    let mut cut: String = full.chars().take(TITLE_CHARS - 3).collect();
    cut.truncate(cut.trim_end().len());
    cut.push_str("...");
    cut
}

/// The commit the grading's worktree is based on: the first "read at"
/// reference of `repo`, as the commit it names (a pull request's head is
/// one). `None` when the decision names none for that repository.
pub fn first_read_at(read_at: &[ReadAt], repo: &Repo) -> Option<String> {
    read_at.iter().find_map(|entry| match entry {
        ReadAt::Commit { repo: r, commit } if r == repo => Some(commit.as_str().to_owned()),
        ReadAt::PullRequest { repo: r, head, .. } if r == repo => Some(head.as_str().to_owned()),
        _ => None,
    })
}

/// Writes the grading schema into `cache_dir` and answers with its path.
/// Written again only when what is there differs.
pub fn schema_file(cache_dir: &Path) -> Result<PathBuf, String> {
    let path = cache_dir.join(SCHEMA_FILE);
    if std::fs::read_to_string(&path).is_ok_and(|held| held == GRADING_SCHEMA) {
        return Ok(path);
    }
    let failed = |e: std::io::Error| {
        format!(
            "The grading schema could not be written to {}: {e}.",
            path.display()
        )
    };
    std::fs::create_dir_all(cache_dir).map_err(failed)?;
    std::fs::write(&path, GRADING_SCHEMA).map_err(failed)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use decisions_core::grading::GradingReport;
    use pretty_assertions::assert_eq;
    use serde_json::{Value, json};

    use super::*;

    fn input() -> GraderInput {
        serde_json::from_value(json!({
            "id": "D-12",
            "question": "Which host should the service run on?",
            "whyItMatters": "It sets who can reach the register. {{BASE}} is not a placeholder here.",
            "project": "dashpay/platform",
            "area": null,
            "cannotBeUndone": false,
            "dueAt": null,
            "options": [],
            "links": [],
            "readAt": [],
            "linkedDecisions": []
        }))
        .unwrap()
    }

    fn repo() -> Repo {
        Repo::parse("dashpay/platform").unwrap()
    }

    #[test]
    fn should_fill_the_brief_and_leave_the_decisions_own_text_alone() {
        let brief = render(&input(), &repo(), "origin/v5.1-dev").unwrap();
        assert!(brief.contains("The decision is D-12, about the repository dashpay/platform."));
        assert!(brief.contains("based on origin/v5.1-dev."));
        assert!(brief.contains("\"question\": \"Which host should the service run on?\""));
        // Text of the decision that looks like a placeholder stays as it is.
        assert!(brief.contains("{{BASE}} is not a placeholder here."));
        assert_eq!(brief.matches("{{").count(), 1);
    }

    #[test]
    fn should_never_hand_the_grader_the_authors_pick() {
        // The brief is built from core's grader input, which has no place
        // for it; and nothing of the brief asks for it.
        let brief = render(&input(), &repo(), "origin/main").unwrap();
        assert!(!brief.contains("authorPick"));
        let written = serde_json::to_value(input()).unwrap();
        assert!(written.get("authorPick").is_none());
        assert!(written.get("grading").is_none());
        assert!(TEMPLATE.contains("You are not told which option the author prefers."));
        assert!(TEMPLATE.contains("Do not go looking for the author's pick."));
    }

    #[test]
    fn should_tell_the_grader_what_it_must_not_do_and_what_it_must_return() {
        for rule in [
            "Do not push.",
            "Do not open, edit, merge or close a pull request.",
            "Do not comment or review.",
            "Do not create, edit or close an issue.",
            "Do not send a message",
            "Do not edit files outside this worktree.",
            "Check each stated fact in the code at the commits named in `readAt`.",
            "\"do nothing\" and \"decide later\"",
            "at least one of each",
            "Do not give a letter grade.",
            "What would change your mind".to_lowercase().as_str(),
            "linked decision",
            "Propose an importance level",
            "cannot be undone once taken",
            "a reader who has not read the code",
            "and nothing else",
            "the way this session requires",
            "one JSON object",
            "nothing after it",
        ] {
            assert!(
                TEMPLATE.to_lowercase().contains(&rule.to_lowercase()),
                "the brief does not say: {rule}"
            );
        }
        // Plain sentences only.
        assert!(!TEMPLATE.contains('\u{2014}'));
        assert!(!TEMPLATE.contains('\u{2013}'));
    }

    #[test]
    fn should_ask_for_the_same_report_again_and_for_nothing_else() {
        for rule in [
            "again",
            "structured output",
            "unchanged",
            "Do nothing else.",
            "No new research",
            "no tool other than the one that hands in the output",
        ] {
            assert!(HAND_IN_AGAIN.contains(rule), "it does not say: {rule}");
        }
        // Short, fixed, and plain sentences only.
        assert!(HAND_IN_AGAIN.len() < 400);
        assert!(!HAND_IN_AGAIN.contains("{{"));
        assert!(!HAND_IN_AGAIN.contains('\u{2014}'));
        assert!(!HAND_IN_AGAIN.contains('\u{2013}'));
    }

    #[test]
    fn should_give_each_scale_the_meaning_the_schema_gives_it() {
        let schema: Value = serde_json::from_str(GRADING_SCHEMA).unwrap();
        let scales = schema["$defs"]["Scores"]["properties"].as_object().unwrap();
        assert_eq!(scales.len(), 6);
        for (name, scale) in scales {
            let meaning = scale["description"].as_str().unwrap();
            assert!(
                TEMPLATE.contains(&format!("`{name}`: {meaning}")),
                "the brief words `{name}` differently from the schema"
            );
        }
        // The levels too, as the schema's own sentence has them.
        let level = schema["properties"]["proposedLevel"]["description"]
            .as_str()
            .unwrap();
        let rules = level.split_once(": ").unwrap().1;
        assert!(TEMPLATE.contains(rules.trim_end_matches('.')), "{rules}");
    }

    #[test]
    fn should_embed_the_schema_core_generates() {
        let schema: Value = serde_json::from_str(GRADING_SCHEMA).unwrap();
        assert_eq!(schema["type"], "object");
        // It is the schema of the type the runner reads the answer as.
        let required: Vec<&str> = schema["required"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let empty = serde_json::from_value::<GradingReport>(json!({})).unwrap_err();
        assert!(
            required
                .iter()
                .any(|field| empty.to_string().contains(field))
        );
        assert!(required.contains(&"grades") && required.contains(&"pick"));
    }

    #[test]
    fn should_write_the_schema_once() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        let path = schema_file(&cache).unwrap();
        assert_eq!(path, cache.join(SCHEMA_FILE));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), GRADING_SCHEMA);
        let written = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert_eq!(schema_file(&cache).unwrap(), path);
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            written
        );
        // A file someone changed is put right.
        std::fs::write(&path, "{}").unwrap();
        schema_file(&cache).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), GRADING_SCHEMA);
    }

    #[test]
    fn should_title_the_thread_and_cut_a_long_question() {
        let id = DecisionId::service(12);
        assert_eq!(title(&id, "Which host?"), "Grade D-12: Which host?");
        assert_eq!(title(&id, " Which\n  host? "), "Grade D-12: Which host?");
        let long = title(&id, &"word ".repeat(60));
        assert_eq!(long.chars().count(), 79);
        assert!(long.starts_with("Grade D-12: word word"));
        assert!(long.ends_with("word..."));
    }

    #[test]
    fn should_base_the_worktree_on_the_first_commit_read_in_that_repository() {
        let read_at: Vec<ReadAt> = serde_json::from_value(json!([
            {"kind": "commit", "repo": "dashpay/grovedb", "commit": "1111111111111111111111111111111111111111"},
            {"kind": "pullRequest", "repo": "Dashpay/Platform", "number": 7, "head": "2222222222222222222222222222222222222222"},
            {"kind": "commit", "repo": "dashpay/platform", "commit": "3333333333333333333333333333333333333333"}
        ]))
        .unwrap();
        assert_eq!(
            first_read_at(&read_at, &repo()).as_deref(),
            Some("2222222222222222222222222222222222222222")
        );
        assert_eq!(
            first_read_at(&read_at, &Repo::parse("dashpay/tenderdash").unwrap()),
            None
        );
        assert_eq!(first_read_at(&[], &repo()), None);
    }
}
