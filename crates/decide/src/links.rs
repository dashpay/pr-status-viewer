//! How a link is written on the command line.
//!
//! - `owner/name#123` or `pr:owner/name#123`: a pull request.
//! - `issue:owner/name#123`: an issue.
//! - A pull request or issue address on github.com.
//! - `epic:owner/name#123`: a roadmap epic.
//! - `thread:<id>`: a T3 Code thread that waits for the answer.
//! - `card:<thread>/<card>`: a T3 Code question card.
//! - `decision:<id>`, or the id alone (`D-12`): another decision.
//!
//! Work that has not started is not written this way: it is a brief in a
//! JSON file.

use decisions_core::expectation::{About, Cause};
use decisions_core::ids::{
    CardId, DecisionId, ExpectationId, OptionId, QuestionId, Repo, ThreadId,
};
use decisions_core::link::{Effect, LinkTarget, OnChoice};

/// What an explanation says it was waiting on.
pub(crate) fn parse_cause(text: &str) -> Result<Cause, String> {
    if let Ok(expectation) = text.parse() {
        return Ok(Cause::Expectation { expectation });
    }
    text.parse()
        .map(|decision| Cause::Decision { decision })
        .map_err(|_| {
            "Give --because a sub-expectation such as E-9 or a decision such as D-15.".into()
        })
}

/// What an epic link says beyond its number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EpicFlags {
    /// It is a release epic.
    pub release: bool,
    /// The decision holds up the epic's next step.
    pub next_step: bool,
}

const FORMS: &str = "Write a link as owner/name#123 (a pull request), issue:owner/name#123, a GitHub address, epic:owner/name#123, thread:<id>, card:<thread>/<card>, or decision:<id>.";

/// `owner/name#123` as a repository and a number.
fn numbered(text: &str) -> Result<(Repo, u64), String> {
    let (repo, number) = text
        .split_once('#')
        .ok_or_else(|| format!("\"{text}\" is not owner/name#number."))?;
    let repo = Repo::parse(repo).map_err(|error| format!("{error}."))?;
    let number = number
        .parse::<u64>()
        .ok()
        .filter(|number| *number > 0)
        .ok_or_else(|| format!("\"{number}\" is not an issue or pull request number."))?;
    Ok((repo, number))
}

/// A pull request or issue address on github.com.
fn from_address(text: &str) -> Option<Result<LinkTarget, String>> {
    let rest = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))?;
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let Some(path) = rest.strip_prefix("github.com/") else {
        return Some(Err(format!(
            "\"{text}\" is not an address on github.com. {FORMS}"
        )));
    };
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let parsed = match parts.as_slice() {
        [owner, name, kind @ ("pull" | "issues"), number, ..] => {
            numbered(&format!("{owner}/{name}#{number}")).map(|(repo, number)| {
                if *kind == "pull" {
                    LinkTarget::pull_request(repo, number)
                } else {
                    LinkTarget::Issue { repo, number }
                }
            })
        }
        _ => Err(format!(
            "\"{text}\" is not the address of a pull request or an issue."
        )),
    };
    Some(parsed)
}

/// Reads a link target as it is written on the command line.
pub fn parse_target(text: &str, epic: EpicFlags) -> Result<LinkTarget, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(format!("The link is empty. {FORMS}"));
    }
    if let Some(parsed) = from_address(text) {
        return parsed;
    }
    if let Ok(decision) = DecisionId::parse(text) {
        return Ok(LinkTarget::Decision { decision });
    }
    let Some((kind, rest)) = text.split_once(':') else {
        return numbered(text)
            .map(|(repo, number)| LinkTarget::pull_request(repo, number))
            .map_err(|error| format!("{error} {FORMS}"));
    };
    match kind {
        "pr" | "pull" => {
            numbered(rest).map(|(repo, number)| LinkTarget::pull_request(repo, number))
        }
        "issue" => numbered(rest).map(|(repo, number)| LinkTarget::Issue { repo, number }),
        "epic" => numbered(rest).map(|(repo, number)| LinkTarget::Epic {
            repo,
            number,
            release: epic.release,
            next_step: epic.next_step,
        }),
        "thread" => ThreadId::parse(rest)
            .map(|thread| LinkTarget::Thread { thread })
            .map_err(|error| format!("{error}.")),
        "card" => {
            let (thread, card) = rest
                .split_once('/')
                .ok_or_else(|| format!("\"{rest}\" is not <thread>/<card>."))?;
            Ok(LinkTarget::QuestionCard {
                thread: ThreadId::parse(thread).map_err(|error| format!("{error}."))?,
                card: CardId::parse(card).map_err(|error| format!("{error}."))?,
            })
        }
        "decision" => DecisionId::parse(rest)
            .map(|decision| LinkTarget::Decision { decision })
            .map_err(|error| format!("{error}.")),
        other => Err(format!("\"{other}:\" is not a kind of link. {FORMS}")),
    }
}

/// Reads `--on <option>=run[:text]` or `--on <option>=skip`: what happens
/// to the link's target when that option is chosen.
pub fn parse_on(text: &str) -> Result<OnChoice, String> {
    let form = "Write it as <option>=run, <option>=run:<text> or <option>=skip.";
    let (option, effect) = text
        .split_once('=')
        .ok_or_else(|| format!("\"{text}\" has no \"=\". {form}"))?;
    let option = OptionId::parse(option.trim()).map_err(|error| format!("{error}. {form}"))?;
    let effect = effect.trim();
    let effect = match effect.split_once(':') {
        Some(("run", text)) if !text.trim().is_empty() => Effect::Run {
            text: Some(text.trim().to_owned()),
        },
        None if effect == "run" => Effect::Run { text: None },
        None if effect == "skip" => Effect::Skip,
        _ => {
            return Err(format!(
                "\"{effect}\" is not run, run:<text> or skip. {form}"
            ));
        }
    };
    Ok(OnChoice { option, effect })
}

/// A link target in words, for a line of text: "pull request
/// dashpay/platform#7".
pub fn describe(target: &LinkTarget) -> String {
    match target {
        LinkTarget::PullRequest { repo, number, .. } => format!("pull request {repo}#{number}"),
        LinkTarget::Issue { repo, number } => format!("issue {repo}#{number}"),
        LinkTarget::Epic { repo, number, .. } => format!("epic {repo}#{number}"),
        LinkTarget::Thread { thread } => format!("thread {thread}"),
        LinkTarget::QuestionCard { thread, card } => {
            format!("question card {card} of thread {thread}")
        }
        LinkTarget::Work { brief, started } => match started {
            Some(thread) => format!("work \"{}\", started as thread {thread}", brief.title),
            None => format!("work not started, \"{}\"", brief.title),
        },
        LinkTarget::Decision { decision } => format!("decision {decision}"),
    }
}

const ABOUT_FORMS: &str = "Write it as owner/name#123 (a pull request), issue:owner/name#123, epic:owner/name#123, a GitHub address, or a decision such as D-12.";

/// Reads what an expectation is about, as `decide expectation set --about`
/// takes it: a pull request, an issue, an epic's issue or a decision in
/// the team's register.
pub fn parse_about(text: &str) -> Result<About, String> {
    match parse_target(text, EpicFlags::default()) {
        Ok(LinkTarget::PullRequest { repo, number, .. }) => Ok(About::PullRequest { repo, number }),
        Ok(LinkTarget::Issue { repo, number }) => Ok(About::Issue { repo, number }),
        Ok(LinkTarget::Epic { repo, number, .. }) => Ok(About::Epic { repo, number }),
        Ok(LinkTarget::Decision { decision }) => Ok(About::Decision { decision }),
        Ok(
            LinkTarget::Thread { .. } | LinkTarget::QuestionCard { .. } | LinkTarget::Work { .. },
        ) => Err(format!(
            "An expectation is not about a thread: name its pull request. {ABOUT_FORMS}"
        )),
        Err(_) => Err(format!(
            "\"{}\" is not something an expectation can be about. {ABOUT_FORMS}",
            text.trim()
        )),
    }
}

/// What `decide epic find --item` looks for: something that can belong to
/// an epic, or be in its way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted {
    /// An issue or a pull request. GitHub numbers both from one count in a
    /// repository, so the number alone says which one it is, and either
    /// way of writing it finds it.
    GitHub {
        /// The repository.
        repo: Repo,
        /// The issue's or pull request's number.
        number: u64,
    },
    /// A decision.
    Decision(DecisionId),
    /// A question.
    Question(QuestionId),
    /// An expectation.
    Expectation(ExpectationId),
}

impl Wanted {
    /// The thing in words: "dashpay/platform#7044", "decision D-12".
    pub fn describe(&self) -> String {
        match self {
            Wanted::GitHub { repo, number } => format!("{repo}#{number}"),
            Wanted::Decision(id) => format!("decision {id}"),
            Wanted::Question(id) => format!("question {id}"),
            Wanted::Expectation(id) => format!("expectation {id}"),
        }
    }
}

const ITEM_FORMS: &str = "Write it as owner/name#123 (an issue or a pull request), a GitHub address, or an id such as D-12, Q-3 or E-7.";

/// Reads what `decide epic find --item` looks for: `owner/name#123` (with
/// `pr:`, `issue:` or `epic:` in front, or none), a pull request or issue
/// address on github.com, or the id of a decision, a question or an
/// expectation (alone, or after `decision:`, `question:`, `expectation:`).
pub fn parse_wanted(text: &str) -> Result<Wanted, String> {
    let text = text.trim();
    let (kind, rest) = text.split_once(':').unwrap_or(("", text));
    // An address has a colon too: it is read below, as a link is.
    if !text.starts_with("http") {
        match kind {
            "" | "question" if QuestionId::parse(rest).is_ok() => {
                return QuestionId::parse(rest)
                    .map(Wanted::Question)
                    .map_err(|error| format!("{error}."));
            }
            "" | "expectation" if ExpectationId::parse(rest).is_ok() => {
                return ExpectationId::parse(rest)
                    .map(Wanted::Expectation)
                    .map_err(|error| format!("{error}."));
            }
            "question" => {
                return Err(format!("\"{rest}\" is not a question's id. {ITEM_FORMS}"));
            }
            "expectation" => {
                return Err(format!(
                    "\"{rest}\" is not an expectation's id. {ITEM_FORMS}"
                ));
            }
            _ => {}
        }
    }
    match parse_target(text, EpicFlags::default()) {
        Ok(
            LinkTarget::PullRequest { repo, number, .. }
            | LinkTarget::Issue { repo, number }
            | LinkTarget::Epic { repo, number, .. },
        ) => Ok(Wanted::GitHub { repo, number }),
        Ok(LinkTarget::Decision { decision }) => Ok(Wanted::Decision(decision)),
        Ok(
            LinkTarget::Thread { .. } | LinkTarget::QuestionCard { .. } | LinkTarget::Work { .. },
        ) => Err(format!(
            "A thread never belongs to an epic: look for its pull request. {ITEM_FORMS}"
        )),
        Err(_) => Err(format!(
            "\"{text}\" is not something an epic holds. {ITEM_FORMS}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn repo(text: &str) -> Repo {
        Repo::parse(text).unwrap()
    }

    fn target(text: &str) -> LinkTarget {
        parse_target(text, EpicFlags::default()).unwrap_or_else(|error| panic!("{text}: {error}"))
    }

    #[test]
    fn should_read_what_an_expectation_is_about() {
        let platform = repo("dashpay/platform");
        assert_eq!(
            parse_about("dashpay/platform#7044"),
            Ok(About::PullRequest {
                repo: platform.clone(),
                number: 7044
            })
        );
        assert_eq!(
            parse_about("https://github.com/dashpay/platform/pull/7044"),
            Ok(About::PullRequest {
                repo: platform.clone(),
                number: 7044
            })
        );
        assert_eq!(
            parse_about("issue:dashpay/platform#7041"),
            Ok(About::Issue {
                repo: platform.clone(),
                number: 7041
            })
        );
        assert_eq!(
            parse_about("epic:dashpay/platform#7012"),
            Ok(About::Epic {
                repo: platform,
                number: 7012
            })
        );
        assert_eq!(
            parse_about(" D-12 "),
            Ok(About::Decision {
                decision: "D-12".parse().unwrap()
            })
        );
        let thread = parse_about("thread:thr_1").unwrap_err();
        assert!(
            thread.starts_with("An expectation is not about a thread"),
            "{thread}"
        );
        let nothing = parse_about("the review").unwrap_err();
        assert!(
            nothing.starts_with("\"the review\" is not something an expectation can be about."),
            "{nothing}"
        );
    }

    #[test]
    fn should_read_a_pull_request_in_its_short_form() {
        let expected = LinkTarget::pull_request(repo("dashpay/platform"), 7041);
        assert_eq!(target("dashpay/platform#7041"), expected);
        assert_eq!(target("pr:dashpay/platform#7041"), expected);
        assert_eq!(target("pull:dashpay/platform#7041"), expected);
        assert_eq!(target("  dashpay/platform#7041 "), expected);
        assert_eq!(
            target("issue:dashpay/platform#6617"),
            LinkTarget::Issue {
                repo: repo("dashpay/platform"),
                number: 6617
            }
        );
    }

    #[test]
    fn should_read_a_github_address() {
        let pull = LinkTarget::pull_request(repo("dashpay/platform"), 7041);
        for text in [
            "https://github.com/dashpay/platform/pull/7041",
            "https://github.com/dashpay/platform/pull/7041/files",
            "https://github.com/dashpay/platform/pull/7041#discussion_r1",
            "https://www.github.com/dashpay/platform/pull/7041?diff=split",
            "http://github.com/dashpay/platform/pull/7041/",
        ] {
            assert_eq!(target(text), pull, "{text}");
        }
        assert_eq!(
            target("https://github.com/dashpay/platform/issues/6617#issuecomment-1"),
            LinkTarget::Issue {
                repo: repo("dashpay/platform"),
                number: 6617
            }
        );
        for bad in [
            "https://github.com/dashpay/platform",
            "https://github.com/dashpay/platform/tree/master",
            "https://github.com/dashpay/platform/pull/abc",
            "https://gitlab.com/dashpay/platform/pull/1",
            "https://example.org/x",
        ] {
            assert!(parse_target(bad, EpicFlags::default()).is_err(), "{bad}");
        }
    }

    #[test]
    fn should_read_an_epic_with_what_it_is() {
        assert_eq!(
            target("epic:dashpay/platform#7016"),
            LinkTarget::Epic {
                repo: repo("dashpay/platform"),
                number: 7016,
                release: false,
                next_step: false
            }
        );
        assert_eq!(
            parse_target(
                "epic:dashpay/platform#7016",
                EpicFlags {
                    release: true,
                    next_step: true
                }
            )
            .unwrap(),
            LinkTarget::Epic {
                repo: repo("dashpay/platform"),
                number: 7016,
                release: true,
                next_step: true
            }
        );
    }

    #[test]
    fn should_read_threads_cards_and_decisions() {
        assert_eq!(
            target("thread:thr_abc-1"),
            LinkTarget::Thread {
                thread: ThreadId::parse("thr_abc-1").unwrap()
            }
        );
        assert_eq!(
            target("card:thr_abc/req_9"),
            LinkTarget::QuestionCard {
                thread: ThreadId::parse("thr_abc").unwrap(),
                card: CardId::parse("req_9").unwrap()
            }
        );
        let decision = LinkTarget::Decision {
            decision: DecisionId::service(12),
        };
        assert_eq!(target("decision:D-12"), decision);
        assert_eq!(target("D-12"), decision);
        assert_eq!(
            target("L-3"),
            LinkTarget::Decision {
                decision: DecisionId::local(3)
            }
        );
    }

    #[test]
    fn should_refuse_what_is_not_a_link_and_say_how_one_is_written() {
        for bad in [
            "",
            "   ",
            "dashpay/platform",
            "dashpay/platform#",
            "dashpay/platform#0",
            "dashpay/platform#-1",
            "platform#7",
            "not a repo#7",
            "epic:dashpay/platform",
            "thread:",
            "thread:has space",
            "card:only-a-thread",
            "decision:D-0",
            "decision:12",
            "work:brief.json",
            "widget:x",
        ] {
            let error = parse_target(bad, EpicFlags::default()).unwrap_err();
            assert!(!error.is_empty(), "{bad}");
        }
        let error = parse_target("widget:x", EpicFlags::default()).unwrap_err();
        assert!(error.contains("owner/name#123"), "{error}");
        assert!(error.contains("decision:<id>"), "{error}");
    }

    #[test]
    fn should_read_what_happens_per_option() {
        let option = |id: &str| OptionId::parse(id).unwrap();
        assert_eq!(
            parse_on("A=run").unwrap(),
            OnChoice {
                option: option("A"),
                effect: Effect::Run { text: None }
            }
        );
        assert_eq!(
            parse_on("B=run:Use the plain server: it is ready.").unwrap(),
            OnChoice {
                option: option("B"),
                effect: Effect::Run {
                    text: Some("Use the plain server: it is ready.".to_owned())
                }
            }
        );
        assert_eq!(
            parse_on(" C = skip ").unwrap(),
            OnChoice {
                option: option("C"),
                effect: Effect::Skip
            }
        );
        for bad in [
            "A",
            "A=",
            "A=maybe",
            "=run",
            "A=run:",
            "A=skip:now",
            "has space=run",
        ] {
            assert!(parse_on(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn should_say_what_a_link_points_at() {
        assert_eq!(
            describe(&target("dashpay/platform#7")),
            "pull request dashpay/platform#7"
        );
        assert_eq!(
            describe(&target("issue:dashpay/platform#7")),
            "issue dashpay/platform#7"
        );
        assert_eq!(
            describe(&target("epic:dashpay/platform#7")),
            "epic dashpay/platform#7"
        );
        assert_eq!(describe(&target("thread:thr_1")), "thread thr_1");
        assert_eq!(describe(&target("D-12")), "decision D-12");
        assert_eq!(
            describe(&target("card:thr_1/req_2")),
            "question card req_2 of thread thr_1"
        );
    }

    #[test]
    fn should_read_what_an_epic_can_hold_however_it_is_written() {
        let github = Wanted::GitHub {
            repo: repo("dashpay/platform"),
            number: 7044,
        };
        for text in [
            "dashpay/platform#7044",
            " pr:dashpay/platform#7044 ",
            "issue:dashpay/platform#7044",
            "epic:dashpay/platform#7044",
            "https://github.com/dashpay/platform/pull/7044",
            "https://github.com/dashpay/platform/issues/7044#issuecomment-1",
        ] {
            assert_eq!(parse_wanted(text), Ok(github.clone()), "{text}");
        }
        assert_eq!(github.describe(), "dashpay/platform#7044");
        let decision = parse_wanted("D-12").unwrap();
        assert_eq!(decision, parse_wanted("decision:D-12").unwrap());
        assert_eq!(decision.describe(), "decision D-12");
        let question = parse_wanted("Q-3").unwrap();
        assert_eq!(question, parse_wanted("question:Q-3").unwrap());
        assert_eq!(question.describe(), "question Q-3");
        let expectation = parse_wanted("E-7").unwrap();
        assert_eq!(expectation, parse_wanted("expectation:E-7").unwrap());
        assert_eq!(expectation.describe(), "expectation E-7");
    }

    #[test]
    fn should_say_what_an_epic_cannot_hold() {
        for (text, says) in [
            ("thread:thr_1", "A thread never belongs to an epic"),
            ("card:thr_1/req_2", "A thread never belongs to an epic"),
            ("question:D-3", "is not a question's id"),
            ("expectation:Q-3", "is not an expectation's id"),
            ("R-3", "is not something an epic holds"),
            ("dashpay/platform", "is not something an epic holds"),
            ("", "is not something an epic holds"),
        ] {
            let error = parse_wanted(text).unwrap_err();
            assert!(error.contains(says), "{text}: {error}");
            assert!(error.contains("Q-3 or E-7"), "{text}: {error}");
        }
    }
}
