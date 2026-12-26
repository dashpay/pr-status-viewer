//! The wording of every nudge.
//!
//! A message is at most three lines: what it is about and why it comes
//! now, then (with [`Detail::Full`]) the words of the record itself, then
//! where to open it. Text a person typed is cut to one line of at most
//! [`MAX_NUDGE_QUOTE_CHARS`] and has Slack's three control characters
//! escaped, so it can mention nobody and cannot hide a link behind other
//! words (Slack still shows a bare web address as a link). No message
//! names a channel or asks Slack to notify anyone but its reader.

use chrono::{DateTime, NaiveDate, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{NudgeKind, NudgeSettings};
use crate::expectation::{self, Expectation, Party};
use crate::ids::Login;
use crate::limits::MAX_NUDGE_QUOTE_CHARS;
use crate::question::{self, Question};

/// How much of a record a message carries. The service's operator sets it
/// for everyone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Detail {
    /// Who, the date, and the words of the expectation or the question.
    #[default]
    Full,
    /// Who and the date only: no words of the record leave the service.
    Brief,
}

impl Detail {
    /// Reads `full` or `brief`.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "full" => Some(Detail::Full),
            "brief" => Some(Detail::Brief),
            _ => None,
        }
    }

    /// The name [`Detail::parse`] reads.
    pub fn as_str(self) -> &'static str {
        match self {
            Detail::Full => "full",
            Detail::Brief => "brief",
        }
    }
}

/// What a message is about.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Source<'a> {
    /// Nudges were turned on; the settings say how.
    Welcome(&'a NudgeSettings),
    /// An expectation.
    Expectation(&'a Expectation),
    /// A question.
    Question(&'a Question),
}

/// Escapes the three characters Slack reads as markup, `&`, `<` and `>`,
/// so that text is shown as it was typed and can mention nobody.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            other => out.push(other),
        }
    }
    out
}

/// Text a person typed, as one escaped line of at most
/// [`MAX_NUDGE_QUOTE_CHARS`] characters.
fn quote(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = line.chars().take(MAX_NUDGE_QUOTE_CHARS).collect();
    if cut.chars().count() < line.chars().count() {
        escape(&format!("{}…", cut.trim_end()))
    } else {
        escape(&cut)
    }
}

/// A date as people read it: `Fri 15 Jan 2027`.
pub fn date(day: NaiveDate) -> String {
    day.format("%a %-d %b %Y").to_string()
}

/// How far `day` is from `today`: `today`, `tomorrow`, `in 3 days`,
/// `yesterday`, `3 days ago`.
fn relative(day: NaiveDate, today: NaiveDate) -> String {
    match (day - today).num_days() {
        0 => "today".to_owned(),
        1 => "tomorrow".to_owned(),
        -1 => "yesterday".to_owned(),
        days if days > 1 => format!("in {days} days"),
        days => format!("{} days ago", -days),
    }
}

fn days(count: i64) -> String {
    if count == 1 {
        "1 day".to_owned()
    } else {
        format!("{count} days")
    }
}

/// The last line: where to open it.
fn open(origin: Option<&str>, route: &str, id: &str) -> String {
    match origin {
        Some(origin) => format!("Open it: {origin}/#/{route}/{id}"),
        None => format!("Open {id} in PR Status."),
    }
}

/// Whom the reader answers for, in a sentence: "you", or "the mobile
/// team, which you answer for".
fn you_or_team(party: &Party) -> String {
    match party {
        Party::Person { .. } => "you".to_owned(),
        Party::Team { team, .. } => format!("the {team} team, which you answer for"),
    }
}

/// The message for a nudge of `kind` about `source`, to `to`, at `now`,
/// when it is `today` where the reader is: "in 3 days" is counted in their
/// own days.
pub(crate) fn text(
    kind: NudgeKind,
    source: Source<'_>,
    to: &Login,
    detail: Detail,
    origin: Option<&str>,
    now: DateTime<Utc>,
    today: NaiveDate,
) -> String {
    match source {
        Source::Welcome(settings) => welcome(settings, origin),
        Source::Expectation(expectation) => {
            expectation_text(kind, expectation, to, detail, origin, now, today)
        }
        Source::Question(question) => question_text(kind, question, detail, origin, now),
    }
}

fn welcome(settings: &NudgeSettings, origin: Option<&str>) -> String {
    let page = match origin {
        Some(origin) => format!(" or on {origin}"),
        None => String::new(),
    };
    format!(
        "You will get a message here when an expectation or a question in the team's decisions \
         register waits on you, and as its date nears.\nQuiet hours: {} ({}). Turn these \
         messages off, or change when they come, in the Decisions settings of PR Status{page}. \
         If this is not your Slack account, tell an admin of the register.",
        settings.quiet.describe(),
        escape(&settings.time_zone),
    )
}

/// When the other side accepted a date, the reader gave their word
/// in the offer that came before it.
fn agreed_by_agent(e: &Expectation) -> bool {
    use expectation::StepKind::{Accepted, Agreed, Countered};
    let mut steps = e.exchange.iter().enumerate().rev();
    let Some((at, step)) = steps.find(|(_, step)| matches!(step.kind, Agreed | Accepted)) else {
        return false;
    };
    if step.kind == Agreed {
        return e.agent_at(at).is_some();
    }
    steps
        .find(|(_, step)| step.kind == Countered)
        .is_some_and(|(at, _)| e.agent_at(at).is_some())
}

fn expectation_text(
    kind: NudgeKind,
    expectation: &Expectation,
    to: &Login,
    detail: Detail,
    origin: Option<&str>,
    now: DateTime<Utc>,
    today: NaiveDate,
) -> String {
    let by = &expectation.expected_by;
    let them = expectation.expected_of.answers();
    let due = date(expectation.due);
    use expectation::StepKind;
    let turn = super::plan::turn_step(expectation);
    let marked = turn
        .filter(|(at, _)| expectation.agent_at(*at).is_some())
        .map(|(_, step)| step.kind);
    let speaker = if marked.is_some() {
        format!("{},", expectation::SetByAgent::through(them))
    } else {
        them.to_string()
    };
    let set_by = match marked {
        Some(StepKind::Answered) => format!(" An agent replied for {by}."),
        Some(StepKind::Held) => format!(" An agent kept the date for {by}."),
        Some(StepKind::Proposed) if matches!(turn, Some((1.., _))) => {
            format!(" An agent asked again for {by}.")
        }
        _ if expectation.set_by_agent.is_some() => format!(" An agent set it for {by}."),
        _ => String::new(),
    };
    let situation = match &expectation.state {
        expectation::State::Proposed => format!(
            "{by} expects this of {} by {due}.{set_by}",
            you_or_team(&expectation.expected_of)
        ),
        expectation::State::Asked => {
            format!("{speaker} asked a follow-up about what you expect of them by {due}.")
        }
        expectation::State::Countered {
            due: offered,
            agreed,
        } => {
            let verb = if *agreed {
                "asked to move the agreed date"
            } else {
                "offered another date"
            };
            format!(
                "{speaker} {verb} for what you expect of them: {} instead of {due}.",
                date(*offered)
            )
        }
        expectation::State::Agreed if them == to => {
            let who = if agreed_by_agent(expectation) {
                "An agent agreed for you"
            } else {
                "You agreed"
            };
            let back = match marked {
                Some(StepKind::Accepted) => format!(" {by}'s agent accepted the date you offered."),
                Some(StepKind::Held) => format!(" {by}'s agent kept this date."),
                Some(StepKind::NotYet) => format!(" {by}'s agent said it is not done yet."),
                _ => String::new(),
            };
            format!("{who} to deliver this to {by} by {due}.{back}")
        }
        expectation::State::Delivered => {
            format!("{speaker} reports done what you expected of them by {due}.")
        }
        _ => format!(
            "{by} expects this of {} by {due}.",
            expectation.expected_of.describe()
        ),
    };
    let waits_on_answer = expectation.waits_on() == Some(to);
    let reminder = match kind {
        NudgeKind::Arrived => match expectation.state {
            expectation::State::Proposed => {
                "Agree, offer another date, ask, or decline.".to_owned()
            }
            expectation::State::Asked => "Reply to it.".to_owned(),
            expectation::State::Countered { .. } => "Accept that date or keep yours.".to_owned(),
            expectation::State::Delivered => "Confirm it was met.".to_owned(),
            _ => String::new(),
        },
        NudgeKind::AnswerOverdue => format!(
            "It has waited on your answer for {}.",
            days((now - turn.map_or(expectation.created_at, |(_, step)| step.at)).num_days())
        ),
        NudgeKind::DueSoon if waits_on_answer => format!(
            "It is due {} and still waits on your answer.",
            relative(expectation.due, today)
        ),
        NudgeKind::DueSoon => format!("It is due {}.", relative(expectation.due, today)),
        NudgeKind::Overdue if waits_on_answer => {
            "It is late, and still waits on your answer.".to_owned()
        }
        // A date is over when its day ends in UTC, which can still be that
        // day where the reader is: the date is in the first sentence.
        NudgeKind::Overdue => "It is late.".to_owned(),
        NudgeKind::Welcome => String::new(),
    };
    let mut lines = vec![
        format!("*{}* · {situation} {reminder}", expectation.id)
            .trim_end()
            .to_owned(),
    ];
    if detail == Detail::Full {
        lines.push(quote(&expectation.what));
        let said = turn.map(|(_, step)| step).filter(|step| {
            &step.by != to
                && matches!(
                    step.kind,
                    expectation::StepKind::Asked
                        | expectation::StepKind::Countered
                        | expectation::StepKind::Delivered
                        | expectation::StepKind::Answered
                        | expectation::StepKind::Held
                )
        });
        if let Some(step) = said
            && let Some(note) = step.note.as_deref()
            && !note.trim().is_empty()
        {
            lines.push(format!(
                "{}{} wrote: \"{}\"",
                step.by,
                if marked.is_some() { "'s agent" } else { "" },
                quote(note)
            ));
        }
    }
    lines.push(open(origin, "e", expectation.id.as_str()));
    lines.join("\n")
}

fn question_text(
    kind: NudgeKind,
    question: &Question,
    detail: Detail,
    origin: Option<&str>,
    now: DateTime<Utc>,
) -> String {
    let asker = &question.asked_by;
    let answerer = question.asked_of.answers();
    let (situation, wait) = match question.state {
        question::State::Clarifying => (
            format!("{answerer} asked something back about your question."),
            "reply",
        ),
        _ => (
            match &question.asked_of {
                Party::Person { .. } => format!("{asker} asks you a question."),
                Party::Team { team, .. } => {
                    format!("{asker} asks the {team} team a question, which you answer for.")
                }
            },
            "answer",
        ),
    };
    let reminder = match kind {
        NudgeKind::AnswerOverdue => format!(
            " It has waited on your {wait} for {}.",
            days((now - question.waiting_since()).num_days())
        ),
        _ => String::new(),
    };
    let mut lines = vec![format!("*{}* · {situation}{reminder}", question.id)];
    if detail == Detail::Full {
        lines.push(quote(&question.question));
        if question.state == question::State::Clarifying
            && let Some(asked) = question
                .exchange
                .iter()
                .rev()
                .find(|step| step.kind == question::StepKind::AskedBack)
                .and_then(|step| step.text.as_deref())
        {
            lines.push(format!("{answerer} asked: \"{}\"", quote(asked)));
        }
    }
    lines.push(open(origin, "q", question.id.as_str()));
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::expectation::testing::{day, expectation};
    use crate::expectation::{Move, MoveContext};
    use crate::nudge::testing::{on, utc};
    use crate::question::testing::question;
    use crate::testing::login;

    const NO_CONTEXT: MoveContext<'static> = MoveContext {
        cause: None,
        decision_exists: false,
    };
    const ORIGIN: Option<&str> = Some("https://decisions.example.org");

    /// The message for a reader in UTC.
    fn text(
        kind: NudgeKind,
        source: Source<'_>,
        to: &Login,
        detail: Detail,
        origin: Option<&str>,
        now: DateTime<Utc>,
    ) -> String {
        super::text(kind, source, to, detail, origin, now, now.date_naive())
    }

    #[test]
    fn should_escape_what_slack_reads_as_markup() {
        assert_eq!(
            escape("<!channel> & <@U012AB3CD> <https://x.example|y>"),
            "&lt;!channel&gt; &amp; &lt;@U012AB3CD&gt; &lt;https://x.example|y&gt;"
        );
        assert_eq!(quote("two\nlines  here"), "two lines here");
        let long = "a".repeat(MAX_NUDGE_QUOTE_CHARS + 10);
        assert_eq!(quote(&long).chars().count(), MAX_NUDGE_QUOTE_CHARS + 1);
        assert!(quote(&long).ends_with('…'));
    }

    #[test]
    fn should_tell_whom_an_expectation_landed_on_what_it_is_and_where_to_open_it() {
        let e7 = expectation(7, "ana", "bruno", day(2027, 1, 15));
        let now = utc(2026, 12, 17, 13, 0);
        let full = text(
            NudgeKind::Arrived,
            Source::Expectation(&e7),
            &login("bruno"),
            Detail::Full,
            ORIGIN,
            now,
        );
        assert_eq!(
            full,
            "*E-7* · ana expects this of you by Fri 15 Jan 2027. Agree, offer another date, ask, or decline.\n\
             Post-quantum identity registration is complete on iOS.\n\
             Open it: https://decisions.example.org/#/e/E-7"
        );
        let brief = text(
            NudgeKind::Arrived,
            Source::Expectation(&e7),
            &login("bruno"),
            Detail::Brief,
            None,
            now,
        );
        assert_eq!(
            brief,
            "*E-7* · ana expects this of you by Fri 15 Jan 2027. Agree, offer another date, ask, or decline.\n\
             Open E-7 in PR Status."
        );
    }

    #[test]
    fn should_say_that_an_agent_set_it_while_it_waits_on_a_first_answer() {
        let mut e7 = expectation(7, "ana", "bruno", day(2027, 1, 15));
        e7.set_by_agent = Some(expectation::SetByAgent {
            computer: Some("decide on Ana's Mac".to_owned()),
            thread: None,
        });
        let now = utc(2026, 12, 17, 13, 0);
        // With the words of the record or without: the mark is not the
        // record's words.
        for (detail, origin, rest) in [
            (
                Detail::Full,
                ORIGIN,
                "Post-quantum identity registration is complete on iOS.\n\
                 Open it: https://decisions.example.org/#/e/E-7",
            ),
            (Detail::Brief, None, "Open E-7 in PR Status."),
        ] {
            assert_eq!(
                text(
                    NudgeKind::Arrived,
                    Source::Expectation(&e7),
                    &login("bruno"),
                    detail,
                    origin,
                    now,
                ),
                format!(
                    "*E-7* · ana expects this of you by Fri 15 Jan 2027. An agent set it for \
                     ana. Agree, offer another date, ask, or decline.\n{rest}"
                )
            );
        }
        // Once bruno has answered it is between the two of them: the mark
        // stays on the record and leaves the messages.
        let version = e7.version;
        e7.apply(
            Move::Agree,
            &login("bruno"),
            version,
            &NO_CONTEXT,
            utc(2026, 12, 17, 14, 0),
        )
        .unwrap();
        let later = text(
            NudgeKind::DueSoon,
            Source::Expectation(&e7),
            &login("bruno"),
            Detail::Brief,
            None,
            utc(2027, 1, 13, 9, 0),
        );
        assert!(!later.contains("agent"), "{later}");
    }

    #[test]
    fn should_quote_what_the_other_side_wrote_when_the_turn_comes_back() {
        let mut e7 = expectation(7, "ana", "bruno", day(2027, 1, 15));
        e7.apply(
            Move::Counter {
                due: day(2027, 1, 20),
                reason: Some("The SDK <release> moved.".to_owned()),
            },
            &login("bruno"),
            1,
            &NO_CONTEXT,
            utc(2026, 12, 17, 14, 0),
        )
        .unwrap();
        let full = text(
            NudgeKind::Arrived,
            Source::Expectation(&e7),
            &login("ana"),
            Detail::Full,
            ORIGIN,
            utc(2026, 12, 17, 14, 1),
        );
        assert_eq!(
            full,
            "*E-7* · bruno offered another date for what you expect of them: Wed 20 Jan 2027 instead of Fri 15 Jan 2027. Accept that date or keep yours.\n\
             Post-quantum identity registration is complete on iOS.\n\
             bruno wrote: \"The SDK &lt;release&gt; moved.\"\n\
             Open it: https://decisions.example.org/#/e/E-7"
        );
    }

    #[test]
    fn should_remind_of_the_date_in_words() {
        let mut e7 = expectation(7, "ana", "bruno", day(2027, 1, 8));
        e7.apply(
            Move::Agree,
            &login("bruno"),
            1,
            &NO_CONTEXT,
            utc(2026, 12, 18, 10, 0),
        )
        .unwrap();
        let soon = text(
            NudgeKind::DueSoon,
            Source::Expectation(&e7),
            &login("bruno"),
            Detail::Brief,
            ORIGIN,
            utc(2027, 1, 5, 9, 0),
        );
        assert_eq!(
            soon,
            "*E-7* · You agreed to deliver this to ana by Fri 8 Jan 2027. It is due in 3 days.\n\
             Open it: https://decisions.example.org/#/e/E-7"
        );
        let late = text(
            NudgeKind::Overdue,
            Source::Expectation(&e7),
            &login("bruno"),
            Detail::Brief,
            ORIGIN,
            utc(2027, 1, 11, 9, 0),
        );
        assert!(
            late.starts_with(
                "*E-7* · You agreed to deliver this to ana by Fri 8 Jan 2027. It is late."
            ),
            "{late}"
        );
        let waiting = expectation(8, "ana", "bruno", day(2026, 12, 18));
        let overdue = text(
            NudgeKind::AnswerOverdue,
            Source::Expectation(&waiting),
            &login("bruno"),
            Detail::Brief,
            None,
            utc(2026, 12, 19, 13, 0),
        );
        assert!(
            overdue.contains("It has waited on your answer for 2 days."),
            "{overdue}"
        );
        // Where the reader's day is still the 4th, it is due in 4 days.
        let west = super::text(
            NudgeKind::DueSoon,
            Source::Expectation(&e7),
            &login("bruno"),
            Detail::Brief,
            ORIGIN,
            utc(2027, 1, 5, 2, 0),
            day(2027, 1, 4),
        );
        assert!(west.contains("It is due in 4 days."), "{west}");
        assert_eq!(relative(day(2027, 1, 8), day(2027, 1, 8)), "today");
        assert_eq!(relative(day(2027, 1, 9), day(2027, 1, 8)), "tomorrow");
        assert_eq!(relative(day(2027, 1, 7), day(2027, 1, 8)), "yesterday");
        assert_eq!(days(1), "1 day");
    }

    #[test]
    fn should_ask_a_question_and_say_what_was_asked_back() {
        let mut q3 = question(3, "ana", "bruno");
        let asked = text(
            NudgeKind::Arrived,
            Source::Question(&q3),
            &login("bruno"),
            Detail::Full,
            ORIGIN,
            utc(2026, 12, 17, 13, 0),
        );
        assert_eq!(
            asked,
            "*Q-3* · ana asks you a question.\n\
             Are we using ML-DSA-44 for voting keys?\n\
             Open it: https://decisions.example.org/#/q/Q-3"
        );
        q3.apply(
            question::Move::AskBack {
                question: "For which network?".to_owned(),
            },
            &login("bruno"),
            1,
            utc(2026, 12, 17, 14, 0),
        )
        .unwrap();
        let back = text(
            NudgeKind::AnswerOverdue,
            Source::Question(&q3),
            &login("ana"),
            Detail::Full,
            None,
            utc(2026, 12, 19, 15, 0),
        );
        assert_eq!(
            back,
            "*Q-3* · bruno asked something back about your question. It has waited on your reply for 2 days.\n\
             Are we using ML-DSA-44 for voting keys?\n\
             bruno asked: \"For which network?\"\n\
             Open Q-3 in PR Status."
        );
    }

    #[test]
    fn should_welcome_with_the_quiet_hours_and_how_to_stop() {
        let settings = on("bruno", "U0BRUNO", utc(2026, 12, 16, 9, 0));
        let welcome = text(
            NudgeKind::Welcome,
            Source::Welcome(&settings),
            &login("bruno"),
            Detail::Full,
            ORIGIN,
            utc(2026, 12, 16, 10, 0),
        );
        assert!(welcome.contains("Quiet hours: 19:00 to 09:00, and at weekends (UTC)."));
        assert!(welcome.contains("Turn these messages off"));
        assert!(welcome.contains("tell an admin"));
        assert!(welcome.contains("https://decisions.example.org"));
    }

    #[test]
    fn should_read_the_detail_setting() {
        assert_eq!(Detail::parse("full"), Some(Detail::Full));
        assert_eq!(Detail::parse(" brief "), Some(Detail::Brief));
        assert_eq!(Detail::parse("everything"), None);
        assert_eq!(Detail::default(), Detail::Full);
        assert_eq!(Detail::Brief.as_str(), "brief");
    }

    fn moved(mut e: Expectation, movement: Move, agent: bool) -> Expectation {
        let now = utc(2027, 1, 12, 9, 0);
        let who = e.person(movement.kind().role()).clone();
        if agent {
            let mark = expectation::SetByAgent {
                computer: Some("private device".into()),
                thread: Some(crate::ids::ThreadId::parse("private-thread").unwrap()),
            };
            e.apply_by_agent(movement, &who, mark, e.version, &NO_CONTEXT, now)
                .unwrap();
        } else {
            e.apply(movement, &who, e.version, &NO_CONTEXT, now)
                .unwrap();
        }
        e
    }

    fn check(e: &Expectation, to: &str, situation: &str, words: &str) {
        let kind = if e.state == expectation::State::Agreed {
            NudgeKind::DueSoon
        } else {
            NudgeKind::Arrived
        };
        for detail in [Detail::Brief, Detail::Full] {
            let message = text(
                kind,
                Source::Expectation(e),
                &login(to),
                detail,
                None,
                utc(2027, 1, 12, 9, 0),
            );
            let body = match detail {
                Detail::Full => format!("{}\n{words}", e.what),
                Detail::Brief => String::new(),
            };
            assert_eq!(
                message,
                format!("*E-7* · {situation}\n{body}Open E-7 in PR Status.")
            );
        }
    }

    #[test]
    fn should_name_the_agent_that_passed_the_turn() {
        let mut e = expectation(7, "ana", "bruno", day(2027, 1, 15));
        e.set_by_agent = Some(expectation::SetByAgent {
            computer: Some("private".into()),
            thread: None,
        });
        let proposed = |e: &Expectation, action: &str, words: &str| {
            check(
                e,
                "bruno",
                &format!(
                    "ana expects this of you by Fri 15 Jan 2027. An agent {action} for ana. Agree, offer another date, ask, or decline."
                ),
                words,
            );
        };
        let asked = moved(
            e.clone(),
            Move::Ask {
                question: "When?".into(),
            },
            true,
        );
        check(
            &asked,
            "ana",
            "bruno, through an agent, asked a follow-up about what you expect of them by Fri 15 Jan 2027. Reply to it.",
            "bruno's agent wrote: \"When?\"\n",
        );
        let answer = Move::Answer {
            text: "Now.".into(),
        };
        proposed(
            &moved(asked.clone(), answer.clone(), true),
            "replied",
            "ana's agent wrote: \"Now.\"\n",
        );
        proposed(
            &moved(asked.clone(), answer, false),
            "set it",
            "ana wrote: \"Now.\"\n",
        );
        proposed(
            &moved(
                asked,
                Move::Propose {
                    due: e.due,
                    note: None,
                },
                true,
            ),
            "asked again",
            "",
        );
        let counter = moved(
            e.clone(),
            Move::Counter {
                due: day(2027, 1, 20),
                reason: None,
            },
            true,
        );
        check(
            &counter,
            "ana",
            "bruno, through an agent, offered another date for what you expect of them: Wed 20 Jan 2027 instead of Fri 15 Jan 2027. Accept that date or keep yours.",
            "",
        );
        proposed(
            &moved(
                counter,
                Move::Hold {
                    reason: Some("Too late.".into()),
                },
                true,
            ),
            "kept the date",
            "ana's agent wrote: \"Too late.\"\n",
        );
        let agreed = moved(e, Move::Agree, false);
        let done = moved(
            agreed,
            Move::Deliver {
                note: Some("Ready.".into()),
            },
            true,
        );
        check(
            &done,
            "ana",
            "bruno, through an agent, reports done what you expected of them by Fri 15 Jan 2027. Confirm it was met.",
            "bruno's agent wrote: \"Ready.\"\n",
        );
    }

    #[test]
    fn should_distinguish_who_committed_to_the_date_and_who_handed_it_back() {
        let e = expectation(7, "ana", "bruno", day(2027, 1, 15));
        let counter = |e, agent| {
            moved(
                e,
                Move::Counter {
                    due: day(2027, 1, 16),
                    reason: Some("Waiting.".into()),
                },
                agent,
            )
        };
        let explain = |e| {
            moved(
                e,
                Move::Explain {
                    note: "More.".into(),
                    because: None,
                },
                false,
            )
        };
        for (agent, who) in [(false, "You agreed"), (true, "An agent agreed for you")] {
            let agreed = moved(e.clone(), Move::Agree, agent);
            let first = format!("{who} to deliver this to ana by Fri 15 Jan 2027.");
            check(
                &agreed,
                "bruno",
                &format!("{first} It is due in 3 days."),
                "",
            );
            for (accept, extra) in [
                (false, ""),
                (true, " ana's agent accepted the date you offered."),
            ] {
                let accepted = moved(counter(e.clone(), agent), Move::Accept, accept);
                let line = format!(
                    "{who} to deliver this to ana by Sat 16 Jan 2027.{extra} It is due in 4 days."
                );
                check(&accepted, "bruno", &line, "");
                check(&explain(accepted), "bruno", &line, "");
            }
            let offered = counter(agreed.clone(), agent);
            let (name, writer) = if agent {
                ("bruno, through an agent,", "bruno's agent")
            } else {
                ("bruno", "bruno")
            };
            let line = format!(
                "{name} asked to move the agreed date for what you expect of them: Sat 16 Jan 2027 instead of Fri 15 Jan 2027. Accept that date or keep yours."
            );
            let words = format!("{writer} wrote: \"Waiting.\"\n");
            check(&offered, "ana", &line, &words);
            check(&explain(offered.clone()), "ana", &line, &words);
            let held = moved(
                offered,
                Move::Hold {
                    reason: Some("Sorry.".into()),
                },
                true,
            );
            let done = moved(agreed, Move::Deliver { note: None }, false);
            let back = moved(
                done,
                Move::NotYet {
                    reason: "Tests.".into(),
                },
                true,
            );
            for (e, action, words) in [
                (held, "kept this date", "ana's agent wrote: \"Sorry.\"\n"),
                (back, "said it is not done yet", ""),
            ] {
                let line = format!("{first} ana's agent {action}. It is due in 3 days.");
                check(&e, "bruno", &line, words);
                check(&explain(e), "bruno", &line, words);
            }
        }
    }
}
