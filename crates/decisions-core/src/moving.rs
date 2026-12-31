//! Moving a decision from the register on one computer to the team's.
//!
//! A local decision (`L-3`) is kept on its decider's computer, and its
//! text never reaches the team's service by itself. Moving it files a copy
//! there (`D-7`) and closes the one on the computer as replaced by it. It
//! cannot be taken back: someone may have read it before anyone notices.
//!
//! This module says what goes along ([`team_filing`]), what does not or
//! will not make sense there ([`MovePreview`]), and which decisions an
//! agent may move in its person's name ([`check_move_by_agent`]). The
//! service cannot hold an agent to that last rule: to it, a move is a
//! filing like any other. So the program that holds both registers asks
//! here before it sends a word.

use serde::{Deserialize, Serialize};

use crate::api::{ApiError, ErrorCode};
use crate::decision::{Decision, Level, Visibility};
use crate::edit::RuleError;
use crate::filing::NewDecision;
use crate::ids::{DecisionId, Login, Repo, StoreKind, ThreadId};
use crate::limits::{MAX_PERSON_SAID_CHARS, chars};
use crate::link::{Direction, Effect, LinkTarget, NewLink, WorkBrief};
use crate::status::{DeferUntil, Status};
use crate::together::TogetherError;
use crate::validate::Problem;

/// The local decision as a team filing: its question, options (each
/// kept as it stands), links, picks and "read at" references. What a
/// store gives is left behind (the id, the status, the grading, the
/// history), and so is everything that names a decision the whole team may
/// not read ([`is_not_the_teams`]), which a team decision may not point at.
pub fn team_filing(decision: &Decision) -> NewDecision {
    service_filing(decision, Visibility::Team)
}

/// The local decision as a filing for the team's register, for the whole
/// team ([`team_filing`]) or as a restricted one, which may name other
/// restricted decisions and never a local one.
pub fn service_filing(decision: &Decision, to: Visibility) -> NewDecision {
    copy_of(decision, to, |id| may_name(id, to))
}

/// A decision of the team's register as a filing for its decider's own
/// computer. It may name any decision. A thread, a question card or work
/// that somebody else linked is left out: it is on that person's computer,
/// and a local decision is answered on this one alone.
pub fn local_filing(decision: &Decision) -> NewDecision {
    let mut mine = decision.clone();
    mine.links.retain(|link| {
        link.added_by == decision.decider
            || !matches!(
                link.target,
                LinkTarget::Thread { .. }
                    | LinkTarget::QuestionCard { .. }
                    | LinkTarget::Work { .. }
            )
    });
    copy_of(&mine, Visibility::Local, |_| true)
}

/// Decides whether `who` may take `decision` off the team's register and
/// keep it on their own computer: only its decider, and only while it is
/// open and has no answer. What was answered stays where people can look it
/// up.
pub fn check_keep_locally(
    decision: &Decision,
    who: &Login,
    expected_version: u64,
) -> Result<(), ApiError> {
    let id = &decision.id;
    if id.store() == StoreKind::Local {
        return Err(ApiError::new(
            ErrorCode::InvalidTransition,
            format!("{id} is on this computer already."),
        ));
    }
    decision.check_version(expected_version)?;
    if !decision.is_decider(who) {
        return Err(ApiError::new(
            ErrorCode::NotTheDecider,
            format!("Only the decider, {}, may do this.", decision.decider),
        ));
    }
    if decision.together.is_some() {
        return Err(RuleError::from(TogetherError::CannotKeepLocally).into());
    }
    if !decision.is_open() || decision.outcome.is_some() {
        return Err(ApiError::new(
            ErrorCode::InvalidTransition,
            format!(
                "{id} is \"{}\". Only an open decision can be taken off the team's register.",
                decision.status.kind()
            ),
        ));
    }
    Ok(())
}

/// Why the one in the team's register was closed, for whoever can read it.
pub const KEPT_LOCALLY_REASON: &str = "Its decider keeps it on their own computer from now on.";

/// The comment on the local decision that says where it came from.
pub fn kept_locally_note(decision: &Decision) -> String {
    format!(
        "Kept here instead of in the team's register, where it was {}, first filed on {} by {}. Its grading, comments and history are there.",
        decision.id,
        decision.created_at.format("%Y-%m-%d"),
        decision.filed_by.login
    )
}

/// `decision` as a filing for `visibility`, with the decisions it may
/// `name` there.
fn copy_of(
    decision: &Decision,
    visibility: Visibility,
    may_name: impl Fn(&DecisionId) -> bool,
) -> NewDecision {
    NewDecision {
        question: decision.question.clone(),
        why_it_matters: decision.why_it_matters.clone(),
        decider: Some(decision.decider.clone()),
        project: decision.project.clone(),
        area: decision.area.clone(),
        cannot_be_undone: decision.cannot_be_undone,
        grading_depth: decision.grading_depth,
        options: decision.options.clone(),
        author_pick: decision.author_pick.clone(),
        links: decision
            .links
            .iter()
            .filter(|link| match &link.target {
                LinkTarget::Decision { decision } => may_name(decision),
                _ => true,
            })
            .map(|link| NewLink {
                target: link.target.clone(),
                direction: link.direction,
                on_choice: link.on_choice.clone(),
            })
            .collect(),
        linked_decisions: decision
            .linked_decisions
            .iter()
            .filter(|id| may_name(id))
            .cloned()
            .collect(),
        read_at: decision.read_at.clone(),
        due_at: decision.due_at,
        visibility,
    }
}

/// Whether a decision of the team's register for the readers `to` names may
/// point at `id`: never at a local one, and at a restricted one only when it
/// is restricted itself.
fn may_name(id: &DecisionId, to: Visibility) -> bool {
    match to {
        Visibility::Restricted => id.store() == StoreKind::Service,
        _ => !is_not_the_teams(id),
    }
}

/// True for the id of a decision the whole team may not read, as far as the
/// id says: a local one (`L-4`), and a restricted one (`S-13`), which the
/// team's register shows to some people only. One written `D-13` may have
/// become restricted since: the register looks, and refuses the filing.
fn is_not_the_teams(id: &DecisionId) -> bool {
    id.store() == StoreKind::Local || id.says_restricted()
}

/// One text of a filing and where it stands, in words: "option B, what it
/// means".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilingText<'a> {
    /// Where it stands.
    pub place: String,
    /// The text, as it is.
    pub text: &'a str,
}

/// Every text of a filing that somebody wrote: all of it can be read by
/// whoever can read the decision, the prompts of work not started and the
/// lines for waiting threads included. In the order a preview shows them.
pub fn texts(filing: &NewDecision) -> Vec<FilingText<'_>> {
    // Taken apart by name, so that a field added to a filing has to be
    // looked at here.
    let NewDecision {
        question,
        why_it_matters,
        decider: _,
        project: _,
        area,
        cannot_be_undone: _,
        grading_depth: _,
        options,
        author_pick,
        links,
        linked_decisions: _,
        read_at: _,
        due_at: _,
        visibility: _,
    } = filing;
    let mut all = Vec::new();
    let mut add = |place: String, text| all.push(FilingText { place, text });
    add("the question".to_owned(), question.as_str());
    add("why it matters".to_owned(), why_it_matters.as_str());
    if let Some(area) = area {
        add("the area".to_owned(), area);
    }
    for option in options {
        let id = &option.id;
        add(format!("option {id}, its title"), &option.title);
        add(format!("option {id}, what it means"), &option.what_it_means);
        for (number, pro) in (1..).zip(&option.pros) {
            add(format!("option {id}, pro {number}"), pro);
        }
        for (number, con) in (1..).zip(&option.cons) {
            add(format!("option {id}, con {number}"), con);
        }
        add(
            format!("option {id}, what happens next"),
            &option.what_happens_next,
        );
    }
    if let Some(pick) = author_pick {
        add(
            "the reason for the author's pick".to_owned(),
            pick.reason.as_str(),
        );
    }
    for (number, link) in (1..).zip(links) {
        if let LinkTarget::Work { brief, .. } = &link.target {
            let WorkBrief {
                title,
                t3_project,
                base_branch,
                provider: _,
                model: _,
                effort: _,
                prompt,
            } = brief;
            add(format!("link {number}, the title of its brief"), title);
            add(
                format!("link {number}, the project of its brief"),
                t3_project,
            );
            add(
                format!("link {number}, the branch of its brief"),
                base_branch,
            );
            add(format!("link {number}, the prompt of its brief"), prompt);
        }
        for entry in &link.on_choice {
            if let Effect::Run { text: Some(text) } = &entry.effect {
                add(
                    format!("link {number}, its text for option {}", entry.option),
                    text,
                );
            }
        }
    }
    all
}

/// The repositories a filing names, and where. A private fork that GitHub
/// makes for an advisory says so in its name.
fn repositories(filing: &NewDecision) -> Vec<(String, &Repo)> {
    use crate::decision::ReadAt;
    let mut all = Vec::new();
    if let Some(project) = &filing.project {
        all.push(("the project".to_owned(), project));
    }
    for (number, link) in (1..).zip(&filing.links) {
        if let LinkTarget::PullRequest { repo, .. }
        | LinkTarget::Issue { repo, .. }
        | LinkTarget::Epic { repo, .. } = &link.target
        {
            all.push((format!("link {number}"), repo));
        }
    }
    for read_at in &filing.read_at {
        let (ReadAt::Commit { repo, .. } | ReadAt::PullRequest { repo, .. }) = read_at;
        all.push(("where it was read".to_owned(), repo));
    }
    all
}

/// Something of a local decision that a move leaves on its computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum StaysBehind {
    /// Its grading. None is asked for in the team's register.
    Grading {
        /// The model that graded it.
        model: String,
    },
    /// The importance its decider set by hand.
    Importance {
        /// The level they chose.
        level: Level,
    },
    /// That it is put aside.
    PutAside {
        /// What it waits for.
        until: DeferUntil,
    },
    /// A link to a decision the whole team may not read: a local or a
    /// restricted one.
    Link {
        /// That decision.
        decision: DecisionId,
        /// Which of the two waits on the other.
        direction: Direction,
    },
    /// That its answer must agree with such a decision's.
    MustAgree {
        /// That decision.
        decision: DecisionId,
    },
    /// Its history, with every comment. It always stays.
    History,
}

impl StaysBehind {
    /// What stays, and what that means in the team's register, as one
    /// sentence or two.
    pub fn describe(&self) -> String {
        match self {
            StaysBehind::Grading { model } => {
                format!("Its grading by {model}. No grading is asked for in the team's register.")
            }
            StaysBehind::Importance { level } => format!(
                "The importance set by hand ({}). The team's register works it out from the links.",
                level.label()
            ),
            StaysBehind::PutAside { until } => {
                let until = match until {
                    DeferUntil::Date { at } => at.format("%Y-%m-%d").to_string(),
                    DeferUntil::Event { name } => name.trim().to_owned(),
                };
                format!(
                    "That it is put aside until {until}. In the team's register it waits for its decider at once."
                )
            }
            StaysBehind::Link {
                decision,
                direction,
            } => match direction {
                Direction::Blocks => format!("The link that it blocks {decision}."),
                Direction::BlockedBy => format!("The link that it is blocked by {decision}."),
            },
            StaysBehind::MustAgree { decision } => {
                format!("That its answer must agree with {decision}'s.")
            }
            StaysBehind::History => "Its history and its comments.".to_owned(),
        }
    }
}

/// What a move of `decision` for the readers `to` names would leave on its
/// computer. A restricted one may name other restricted decisions, so what
/// points at those goes along ([`service_filing`]).
pub fn stays_behind(decision: &Decision, to: Visibility) -> Vec<StaysBehind> {
    let mut stays = Vec::new();
    if let Some(grading) = &decision.grading {
        stays.push(StaysBehind::Grading {
            model: grading.model.clone(),
        });
    }
    if let Some(overridden) = &decision.importance.overridden {
        stays.push(StaysBehind::Importance {
            level: overridden.level,
        });
    }
    if let Status::Deferred { until, .. } = &decision.status {
        stays.push(StaysBehind::PutAside {
            until: until.clone(),
        });
    }
    for link in &decision.links {
        if let LinkTarget::Decision { decision: other } = &link.target
            && !may_name(other, to)
        {
            stays.push(StaysBehind::Link {
                decision: other.clone(),
                direction: link.direction,
            });
        }
    }
    for other in &decision.linked_decisions {
        if !may_name(other, to) {
            stays.push(StaysBehind::MustAgree {
                decision: other.clone(),
            });
        }
    }
    stays.push(StaysBehind::History);
    stays
}

/// A local or restricted decision that the text of a filing names. Not
/// everyone on the team can open it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mention {
    /// Where the text stands: "option B, con 1".
    pub place: String,
    /// The decision it names.
    pub decision: DecisionId,
}

/// The local and restricted decisions `text` names, each once: `L-3` and
/// `S-13`, and not the start of `L-30` or the end of `XL-3`.
fn hidden_ids(text: &str) -> Vec<DecisionId> {
    let mut found: Vec<DecisionId> = Vec::new();
    for (start, letter) in text.match_indices(['L', 'l', 'S']) {
        let before = text[..start].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '-' || c == '_') {
            continue;
        }
        let Some(rest) = text[start + 1..].strip_prefix('-') else {
            continue;
        };
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        let (digits, after) = rest.split_at(end);
        if after
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
        {
            continue;
        }
        if let Ok(id) = DecisionId::parse(&format!("{}-{digits}", letter.to_uppercase()))
            && !found.contains(&id)
        {
            found.push(id);
        }
    }
    found
}

/// Every mention of a local or restricted decision in the texts of a
/// filing.
pub fn mentions(filing: &NewDecision) -> Vec<Mention> {
    texts(filing)
        .into_iter()
        .flat_map(|held| {
            hidden_ids(held.text)
                .into_iter()
                .map(move |decision| Mention {
                    place: held.place.clone(),
                    decision,
                })
        })
        .collect()
}

/// Wording that suggests a decision holds something that is not public.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecuritySign {
    /// Where it stands: "why it matters".
    pub place: String,
    /// The words found, in lower case: "vulnerability".
    pub words: String,
}

/// What [`security_signs`] looks for: the start of a word, or of the last
/// word of a phrase, in lower case, with one space for anything between
/// two words (so `zero day` is also "zero-day").
///
/// Wide on purpose. A word too many costs one question to the person; a
/// word too few can show the team a finding nobody has fixed. What is left
/// out are words that ordinary decisions here hold ("private key", "double
/// spend", "public interface"): a check that stops everything is soon
/// waved through.
const SIGNS: &[&str] = &[
    "security",
    "insecure",
    "vulnerab",
    "exploit",
    "attack",
    "malicious",
    "finding",
    "audit",
    "pentest",
    "penetration test",
    "cve",
    "ghsa",
    "advisory",
    "advisories",
    "zero day",
    "0 day",
    "0day",
    "unpatched",
    "denial of service",
    "steal",
    "stolen",
    "theft",
    "leak",
    "secret",
    "confidential",
    "embargo",
    "disclos",
    "undisclos",
    "nonpublic",
    "non public",
    "not public",
    "isnt public",
    "not yet public",
    "not made public",
    "not been made public",
    "before it is public",
    "until it is public",
    "keep private",
    "keep this private",
    "do not share",
    "dont share",
];

/// `text` as its words in lower case, with one space before each and one
/// at the end: "Zero-day, isn't it?" is " zero day isnt it ".
fn as_words(text: &str) -> String {
    let mut words = String::with_capacity(text.len() + 2);
    words.push(' ');
    for c in text.chars() {
        match c {
            // An apostrophe joins, and so does what a reader cannot see.
            '\'' | '\u{2019}' | '\u{ad}' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}' => {}
            c if c.is_alphanumeric() => words.extend(c.to_lowercase()),
            _ if words.ends_with(' ') => {}
            _ => words.push(' '),
        }
    }
    if !words.ends_with(' ') {
        words.push(' ');
    }
    words
}

/// The wording in a filing that suggests it holds something that is not
/// public, such as a security finding: in its area, its texts and the names
/// of its repositories.
///
/// It looks for words. It does not understand the text, so it misses a
/// finding that is described without any of them, or in another language.
/// Whoever moves a decision still has to read it.
pub fn security_signs(filing: &NewDecision) -> Vec<SecuritySign> {
    let mut found: Vec<SecuritySign> = Vec::new();
    let named = repositories(filing)
        .into_iter()
        .map(|(place, repo)| (place, as_words(repo.as_str())));
    let written = texts(filing)
        .into_iter()
        .map(|held| (held.place, as_words(held.text)));
    for (place, words) in written.chain(named) {
        for sign in SIGNS {
            let Some(start) = words.find(&format!(" {sign}")) else {
                continue;
            };
            // From the start of the first word to the end of the last.
            let rest = &words[start + 1..];
            let end = sign.len() + rest[sign.len()..].find(' ').unwrap_or(0);
            let sign = SecuritySign {
                place: place.clone(),
                words: rest[..end].to_owned(),
            };
            if !found.contains(&sign) {
                found.push(sign);
            }
        }
    }
    found
}

/// What moving a decision to the team's register would show, leave behind
/// and break, worked out without sending anything.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MovePreview {
    /// The local decision.
    pub id: DecisionId,
    /// Its version now.
    pub version: u64,
    /// Everything of it that its readers there could read, exactly as it is
    /// sent.
    pub filing: NewDecision,
    /// What stays on its computer.
    pub stays_behind: Vec<StaysBehind>,
    /// Decisions its text names that its readers there cannot all open: local
    /// ones, and restricted ones too when the whole team reads it.
    pub mentions: Vec<Mention>,
    /// Wording that suggests it holds something that is not public.
    pub security_signs: Vec<SecuritySign>,
}

impl MovePreview {
    /// The preview of moving `decision` as it stands, for the whole team to
    /// read.
    pub fn of(decision: &Decision) -> Self {
        Self::for_readers(decision, Visibility::Team)
    }

    /// The preview of moving `decision` as it stands for the readers `to`
    /// names.
    pub fn for_readers(decision: &Decision, to: Visibility) -> Self {
        let filing = service_filing(decision, to);
        let mut mentions = mentions(&filing);
        mentions.retain(|one| !may_name(&one.decision, to));
        Self {
            id: decision.id.clone(),
            version: decision.version,
            stays_behind: stays_behind(decision, to),
            mentions,
            security_signs: security_signs(&filing),
            filing,
        }
    }
}

/// The decision in the team's register that took this one's place, when a
/// move (or a person who said so) already put one there. Moving it again
/// sends nothing.
pub fn already_moved(decision: &Decision) -> Option<&DecisionId> {
    match &decision.status {
        Status::Replaced { by } if by.store() == StoreKind::Service => Some(by),
        _ => None,
    }
}

/// Decides whether an agent of `who` may move `decision` to the team's
/// register for the readers `to` names, the whole team or a restricted
/// decision's, at the version it read. A person moves one within the rules
/// of replacing it; this is narrower:
///
/// - `who` decides it. Whoever only filed it may not move it.
/// - It is open and has no answer.
/// - It is still at `expected_version`, the text the agent read.
/// - When the whole team is to read it and its wording suggests that it holds
///   something that is not public ([`security_signs`]), `person_said` holds the person's own words, and
///   they name this decision. The words are kept on the decision
///   ([`moved_reason`]), so the person can see what was said in their name.
///   That does not prove they said it. It means an agent cannot pass by
///   accident, by repeating the call, or with one answer for a whole list.
///   A restricted decision is where such a thing belongs, and an agent files
///   one there by itself, so moving it there needs no more than the person
///   asking for it.
pub fn check_move_by_agent(
    decision: &Decision,
    who: &Login,
    to: Visibility,
    expected_version: u64,
    person_said: Option<&str>,
) -> Result<(), ApiError> {
    let id = &decision.id;
    if id.store() != StoreKind::Local {
        return Err(ApiError::new(
            ErrorCode::InvalidTransition,
            format!("{id} is already in the team register."),
        ));
    }
    if to == Visibility::Local {
        return Err(ApiError::new(
            ErrorCode::InvalidTransition,
            format!("{id} is on this computer already."),
        ));
    }
    if !decision.is_decider(who) {
        return Err(ApiError::new(
            ErrorCode::NotTheDecider,
            format!(
                "An agent can move only a decision that is its own person's to answer, and this one is {}'s.",
                decision.decider
            ),
        ));
    }
    let status = decision.status.kind();
    if status.is_final() {
        return Err(ApiError::new(
            ErrorCode::InvalidTransition,
            format!("{id} is closed (\"{status}\"), so there is nothing to move."),
        ));
    }
    if !decision.is_open() || decision.outcome.is_some() {
        return Err(ApiError::new(
            ErrorCode::InvalidTransition,
            format!(
                "An agent cannot move a decision that has been answered: {id} is \"{status}\"."
            ),
        ));
    }
    decision.check_version(expected_version)?;
    decision.check_move(
        &Status::Replaced {
            // It only stands for "a team decision".
            by: DecisionId::service(1),
        },
        who,
    )?;
    if let Some(problem) = person_said.and_then(|said| said_problem(id, said)) {
        return Err(ApiError::invalid(vec![problem]));
    }
    let signs = security_signs(&service_filing(decision, to));
    if to == Visibility::Team && person_said.is_none() && !signs.is_empty() {
        return Err(needs_the_person(decision, &signs));
    }
    Ok(())
}

/// What is wrong with the words an agent says its person confirmed a move
/// with, if anything.
fn said_problem(id: &DecisionId, said: &str) -> Option<Problem> {
    let length = chars(said.trim());
    if length > MAX_PERSON_SAID_CHARS {
        return Some(Problem::new(
            "personSaid",
            format!(
                "The person's words are {length} characters long; the most is {MAX_PERSON_SAID_CHARS}."
            ),
        ));
    }
    (!hidden_ids(said).contains(id)).then(|| {
        Problem::new(
            "personSaid",
            format!(
                "The person's words have to name {id}. Ask them about it, and give what they wrote."
            ),
        )
    })
}

fn needs_the_person(decision: &Decision, signs: &[SecuritySign]) -> ApiError {
    let (id, decider) = (&decision.id, &decision.decider);
    let mut problems = vec![Problem::new(
        "personSaid",
        format!("{decider}'s own words are missing, in which they confirm {id} by name."),
    )];
    problems.extend(
        signs
            .iter()
            .map(|sign| Problem::new(&sign.place, format!("It says \"{}\".", sign.words))),
    );
    ApiError {
        problems,
        ..ApiError::new(
            ErrorCode::InvalidInput,
            format!(
                "{id} may hold something that is not public. Read it in full. Tell {decider} what in it may not be public, and move it only after they confirm {id} by name. Nothing was sent."
            ),
        )
    }
}

/// Why the decision on the computer was closed, as the mark on it says
/// ([`crate::decision::ClosedByAgent::reason`]): where it went, and the
/// words the person confirmed it with when the agent gave them. Only the
/// decision on the computer keeps those words.
pub fn moved_reason(to: &DecisionId, who: &Login, person_said: Option<&str>) -> String {
    let moved = format!("Moved to the team's register as {to}.");
    match person_said.map(str::trim).filter(|said| !said.is_empty()) {
        Some(said) => format!("{moved} The agent says {who} confirmed it: \"{said}\""),
        None => moved,
    }
}

/// The comment on the team decision that says where it came from. `agent`
/// is the name of the device and the thread, when an agent moved it: a
/// service from before agents could move one keeps no other word of that.
pub fn moved_note(decision: &Decision, agent: Option<(&str, Option<&ThreadId>)>) -> String {
    let by = match agent {
        None => String::new(),
        Some((computer, None)) => format!(", by an agent on {computer}"),
        Some((computer, Some(thread))) => {
            format!(", by an agent on {computer} (thread {thread})")
        }
    };
    format!(
        "Moved here from a local decision on {}'s computer ({}), first filed on {}{by}.",
        decision.decider,
        decision.id,
        decision.created_at.format("%Y-%m-%d")
    )
}

/// Where a filing was moved from, as the program that moves it says. The
/// register keeps it only when an agent's device makes the call, as
/// [`crate::decision::MovedByAgent`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MovedFrom {
    /// The local decision it is a copy of.
    pub from: DecisionId,
    /// The T3 Code thread that moves it.
    #[serde(default)]
    pub thread: Option<ThreadId>,
}

impl MovedFrom {
    /// Refuses what is not a move from a computer to the team: `store` is
    /// the kind of register that is asked to file it.
    pub fn check(&self, store: StoreKind) -> Result<(), ApiError> {
        if store == StoreKind::Service && self.from.store() == StoreKind::Local {
            return Ok(());
        }
        Err(ApiError::invalid(vec![Problem::new(
            "moved.from",
            "Only a decision on a person's computer is moved, and only to the team's register.",
        )]))
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::decision::{ClosedByAgent, LevelOverride, Pick, ReadAt};
    use crate::link::{OnChoice, ThreadEffort};
    use crate::status::ResumeStatus;
    use crate::testing::{at, decision, graded, login, option_id, repo, sha, thread};
    use crate::validate::validate_filing;

    /// `L-3` for sam to answer, with nothing in it that is not public.
    fn kept_local() -> Decision {
        let mut held = decision(3);
        held.id = DecisionId::local(3);
        held.visibility = Visibility::Local;
        held.links.clear();
        held.linked_decisions.clear();
        held.read_at.clear();
        held.status = Status::NeedsYou;
        held
    }

    fn sam() -> Login {
        login("sam")
    }

    fn allowed(held: &Decision, said: Option<&str>) -> Result<(), ApiError> {
        check_move_by_agent(held, &sam(), Visibility::Team, held.version, said)
    }

    /// One with a text in every place a filing has one, each its own.
    fn with_every_text() -> (Decision, Vec<&'static str>) {
        let mut held = kept_local();
        held.question = "The question text?".to_owned();
        held.why_it_matters = "The why text.".to_owned();
        held.area = Some("the-area-text".to_owned());
        let first = &mut held.options[0];
        first.title = "The title text".to_owned();
        first.what_it_means = "The meaning text.".to_owned();
        first.pros = vec!["The pro text.".to_owned()];
        first.cons = vec!["A con.".to_owned(), "The second con text.".to_owned()];
        first.what_happens_next = "The next text.".to_owned();
        held.author_pick = Some(Pick {
            option: option_id("A"),
            reason: "The reason text.".to_owned(),
        });
        held.links = vec![
            NewLink {
                target: LinkTarget::Thread {
                    thread: thread("thr_waiting"),
                },
                direction: Direction::Blocks,
                on_choice: vec![OnChoice {
                    option: option_id("A"),
                    effect: Effect::Run {
                        text: Some("The thread text.".to_owned()),
                    },
                }],
            },
            NewLink::blocks(LinkTarget::Work {
                brief: WorkBrief {
                    title: "The brief title".to_owned(),
                    t3_project: "/the/project/text".to_owned(),
                    base_branch: "the-branch-text".to_owned(),
                    provider: "claude".to_owned(),
                    model: "a-model".to_owned(),
                    effort: ThreadEffort::High,
                    prompt: "The prompt text.".to_owned(),
                },
                started: None,
            }),
        ]
        .into_iter()
        .zip(1..)
        .map(|(link, number)| link.into_link(crate::ids::LinkId::numbered(number), sam()))
        .collect();
        (
            held,
            vec![
                "The question text?",
                "The why text.",
                "the-area-text",
                "The title text",
                "The meaning text.",
                "The pro text.",
                "The second con text.",
                "The next text.",
                "The reason text.",
                "The thread text.",
                "The brief title",
                "/the/project/text",
                "the-branch-text",
                "The prompt text.",
            ],
        )
    }

    #[test]
    fn should_file_a_copy_for_the_team_without_what_names_a_local_one() {
        let mut held = graded(kept_local());
        held.links = [
            LinkTarget::pull_request(repo("dashpay/platform"), 7),
            LinkTarget::Decision {
                decision: DecisionId::local(4),
            },
            LinkTarget::Decision {
                decision: DecisionId::service(5),
            },
            LinkTarget::Decision {
                decision: DecisionId::restricted(13),
            },
        ]
        .into_iter()
        .zip(1..)
        .map(|(target, number)| {
            NewLink::blocked_by(target).into_link(crate::ids::LinkId::numbered(number), sam())
        })
        .collect();
        held.linked_decisions = vec![
            DecisionId::local(6),
            DecisionId::service(7),
            DecisionId::restricted(14),
        ];
        held.importance.overridden = Some(LevelOverride {
            level: Level::Critical,
            by: sam(),
            at: at(1),
        });
        held.status = Status::Deferred {
            until: DeferUntil::Event {
                name: "the 5.2 release".to_owned(),
            },
            return_to: ResumeStatus::NeedsYou,
        };
        let preview = MovePreview::of(&held);
        let filing = &preview.filing;
        assert_eq!(filing.visibility, Visibility::Team);
        assert_eq!(filing.question, held.question);
        assert_eq!(filing.options, held.options);
        assert_eq!(filing.links.len(), 2);
        assert_eq!(filing.linked_decisions, vec![DecisionId::service(7)]);
        assert_eq!(validate_filing(filing), Vec::new());

        let stays: Vec<String> = preview
            .stays_behind
            .iter()
            .map(StaysBehind::describe)
            .collect();
        assert!(stays[0].starts_with("Its grading by "), "{stays:?}");
        assert!(
            stays[0].ends_with("No grading is asked for in the team's register."),
            "{stays:?}"
        );
        assert_eq!(
            stays[1..],
            [
                "The importance set by hand (Critical). The team's register works it out from the links.",
                "That it is put aside until the 5.2 release. In the team's register it waits for its decider at once.",
                "The link that it is blocked by L-4.",
                "The link that it is blocked by S-13.",
                "That its answer must agree with L-6's.",
                "That its answer must agree with S-14's.",
                "Its history and its comments.",
            ]
        );
        // One with none of that leaves its history all the same.
        assert_eq!(
            stays_behind(&kept_local(), Visibility::Team),
            vec![StaysBehind::History]
        );

        // A restricted one may name restricted ones, so those go along, and
        // only what names a local one stays.
        held.why_it_matters = "It follows L-6 and S-14.".to_owned();
        let named = |to| -> Vec<DecisionId> {
            MovePreview::for_readers(&held, to)
                .mentions
                .into_iter()
                .map(|one| one.decision)
                .collect()
        };
        assert_eq!(named(Visibility::Restricted), [DecisionId::local(6)]);
        assert_eq!(
            named(Visibility::Team),
            [DecisionId::local(6), DecisionId::restricted(14)]
        );
        let preview = MovePreview::for_readers(&held, Visibility::Restricted);
        assert_eq!(
            preview.filing,
            service_filing(&held, Visibility::Restricted)
        );
        assert_eq!(preview.filing.links.len(), 3);
        let stays: Vec<String> = preview
            .stays_behind
            .iter()
            .map(StaysBehind::describe)
            .collect();
        assert_eq!(
            stays[3..],
            [
                "The link that it is blocked by L-4.",
                "That its answer must agree with L-6's.",
                "Its history and its comments.",
            ]
        );
    }

    #[test]
    fn should_list_every_text_the_team_could_read() {
        let (held, written) = with_every_text();
        let filing = team_filing(&held);
        let listed = texts(&filing);
        for text in &written {
            assert!(listed.iter().any(|held| held.text == *text), "{text}");
        }
        // Each place is named once, so that a warning says which one it is.
        for (index, held) in listed.iter().enumerate() {
            assert!(
                listed[..index]
                    .iter()
                    .all(|other| other.place != held.place),
                "{}",
                held.place
            );
        }
        assert_eq!(listed[0].place, "the question");
        assert_eq!(listed[6].place, "option A, con 1");
    }

    #[test]
    fn should_find_the_local_decisions_a_text_names() {
        assert_eq!(
            hidden_ids("See L-3, (l-12) and L-3 again; L-4. Not D-5, but S-3."),
            vec![
                DecisionId::local(3),
                DecisionId::local(12),
                DecisionId::local(4),
                DecisionId::restricted(3)
            ]
        );
        for text in [
            "XL-3", "L-3b", "L-", "L-0", "L 3", "D-3", "A-L-3", "L-3_x", "s-3", "PS-3", "",
        ] {
            assert_eq!(hidden_ids(text), Vec::new(), "{text}");
        }
        let mut held = kept_local();
        held.options[1].cons = vec!["It undoes L-9.".to_owned()];
        assert_eq!(
            mentions(&team_filing(&held)),
            vec![Mention {
                place: "option B, con 1".to_owned(),
                decision: DecisionId::local(9),
            }]
        );
    }

    #[test]
    fn should_see_wording_that_suggests_something_not_public_in_every_text() {
        assert_eq!(security_signs(&team_filing(&kept_local())), Vec::new());
        // Whatever place it stands in.
        let (plain, written) = with_every_text();
        assert_eq!(security_signs(&team_filing(&plain)), Vec::new());
        for text in written {
            let json = serde_json::to_string(&plain).unwrap();
            let told = text.replacen("text", "vulnerability", 1);
            let told = if told == text {
                format!("{text} vulnerability")
            } else {
                told
            };
            let held: Decision = serde_json::from_str(&json.replace(text, &told)).unwrap();
            let signs = security_signs(&team_filing(&held));
            assert_eq!(signs.len(), 1, "{text}: {signs:?}");
            assert_eq!(signs[0].words, "vulnerability");
        }
        // In the name of a repository too.
        let mut held = kept_local();
        held.read_at = vec![ReadAt::Commit {
            repo: repo("dashpay/platform-ghsa-1a2b-3c4d"),
            commit: sha('a'),
        }];
        let signs = security_signs(&team_filing(&held));
        assert_eq!(signs.len(), 1);
        assert_eq!(signs[0].place, "where it was read");
    }

    #[test]
    fn should_read_words_however_they_are_written() {
        let found = |text: &str| -> Vec<String> {
            let mut held = kept_local();
            held.why_it_matters = text.to_owned();
            security_signs(&team_filing(&held))
                .into_iter()
                .map(|sign| sign.words)
                .collect()
        };
        for (text, words) in [
            ("A SECURITY\u{a0}matter.", "security"),
            ("Two Vulnerabilities are open.", "vulnerabilities"),
            ("It isn\u{2019}t public.", "isnt public"),
            ("It is not *public*.", "not public"),
            ("It is non\u{2011}public.", "non public"),
            ("It is not yet\n  public.", "not yet public"),
            ("A zero-day.", "zero day"),
            ("CVE-2026-1234 covers it.", "cve"),
            ("Known to at\u{200b}tackers.", "attackers"),
            ("From finding_12.", "finding"),
            ("Before responsible disclosure.", "disclosure"),
        ] {
            assert_eq!(found(text), vec![words.to_owned()], "{text}");
        }
        // Everyday words of these projects, and words that only hold one.
        for text in [
            "It changes the public interface, and is not a public key.",
            "The private key never leaves the device.",
            "The same nonce makes a double spend impossible.",
            "In 10 days the counterattack chapter is due.",
            "It is not a breaking change.",
        ] {
            assert_eq!(found(text), Vec::<String>::new(), "{text}");
        }
    }

    #[test]
    fn should_let_an_agent_move_only_its_own_persons_open_decision_as_it_read_it() {
        let held = kept_local();
        assert_eq!(allowed(&held, None), Ok(()));
        // One put aside is open.
        let mut aside = held.clone();
        aside.status = Status::Deferred {
            until: DeferUntil::Event {
                name: "the release".to_owned(),
            },
            return_to: ResumeStatus::NeedsYou,
        };
        assert_eq!(allowed(&aside, None), Ok(()));

        // Whoever filed it may withdraw it. Their agent may not move it.
        let filer = held.filed_by.login.clone();
        assert_ne!(filer, sam());
        let error =
            check_move_by_agent(&held, &filer, Visibility::Team, held.version, None).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotTheDecider);
        assert_eq!(
            error.message,
            "An agent can move only a decision that is its own person's to answer, and this one is sam's."
        );

        let error = check_move_by_agent(&held, &sam(), Visibility::Team, held.version + 1, None)
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::VersionConflict);
        assert_eq!(error.current_version, Some(held.version));

        for (status, phrase) in [
            (Status::Decided, "has been answered: L-3 is \"Decided\""),
            (
                Status::CarriedOut,
                "has been answered: L-3 is \"Carried out\"",
            ),
            (Status::Done, "has been answered: L-3 is \"Done\""),
            (Status::Withdrawn, "L-3 is closed (\"Withdrawn\")"),
            (Status::NotADecision, "L-3 is closed (\"Not a decision\")"),
            (
                Status::Replaced {
                    by: DecisionId::local(4),
                },
                "L-3 is closed (\"Replaced\")",
            ),
        ] {
            let mut held = held.clone();
            held.status = status;
            let error = allowed(&held, None).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidTransition);
            assert!(error.message.contains(phrase), "{}", error.message);
        }

        // One in the team's register is where it would go.
        let mut team = held;
        team.id = DecisionId::service(3);
        assert_eq!(
            allowed(&team, None).unwrap_err().code,
            ErrorCode::InvalidTransition
        );
    }

    #[test]
    fn should_need_the_persons_words_for_one_that_may_not_be_public() {
        let mut held = kept_local();
        held.why_it_matters = "The finding is not public.".to_owned();
        let error = allowed(&held, None).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidInput);
        assert_eq!(
            error.message,
            "L-3 may hold something that is not public. Read it in full. Tell sam what in it may not be public, and move it only after they confirm L-3 by name. Nothing was sent."
        );
        let problems: Vec<(&str, &str)> = error
            .problems
            .iter()
            .map(|problem| (problem.field.as_str(), problem.message.as_str()))
            .collect();
        assert_eq!(
            problems,
            vec![
                (
                    "personSaid",
                    "sam's own words are missing, in which they confirm L-3 by name."
                ),
                ("why it matters", "It says \"finding\"."),
                ("why it matters", "It says \"not public\"."),
            ]
        );
        // Restricted is where such a thing belongs: the person asking for it
        // is enough. Every other rule holds there as well.
        let restricted = |held: &Decision, said| {
            check_move_by_agent(held, &sam(), Visibility::Restricted, held.version, said)
        };
        assert_eq!(restricted(&held, None), Ok(()));
        assert!(restricted(&held, Some("Yes, move it.")).is_err());
        let mut answered = held.clone();
        answered.status = Status::Decided;
        assert_eq!(
            restricted(&answered, None).unwrap_err().code,
            ErrorCode::InvalidTransition
        );
        let filer = held.filed_by.login.clone();
        assert_eq!(
            check_move_by_agent(&held, &filer, Visibility::Restricted, held.version, None)
                .unwrap_err()
                .code,
            ErrorCode::NotTheDecider
        );
        // It is here already.
        assert_eq!(
            check_move_by_agent(&held, &sam(), Visibility::Local, held.version, None)
                .unwrap_err()
                .code,
            ErrorCode::InvalidTransition
        );
        // Words that do not name this one do not count: not an empty text,
        // not a plain yes, not one that names another.
        for said in [
            "",
            "  ",
            "Yes, move it.",
            "Move L-30.",
            "Move D-3.",
            "Move S-3.",
        ] {
            let error = allowed(&held, Some(said)).unwrap_err();
            assert_eq!(error.problems[0].field, "personSaid", "{said}");
        }
        for said in ["Yes, move L-3: it was fixed in May.", "l-3 is fine, go"] {
            assert_eq!(allowed(&held, Some(said)), Ok(()), "{said}");
        }
        let long = format!("L-3 {}", "x".repeat(MAX_PERSON_SAID_CHARS));
        let error = allowed(&held, Some(&long)).unwrap_err();
        assert!(error.message.contains("the most is 300"), "{error}");

        // Given for one with nothing of the kind, they are held to the same.
        let plain = kept_local();
        assert!(allowed(&plain, Some("Yes.")).is_err());
        assert_eq!(allowed(&plain, Some("Yes, L-3.")), Ok(()));
        // The words cannot make up for another refusal.
        held.status = Status::Decided;
        assert_eq!(
            allowed(&held, Some("Move L-3.")).unwrap_err().code,
            ErrorCode::InvalidTransition
        );
    }

    #[test]
    fn should_keep_the_longest_words_within_a_reason() {
        let to = DecisionId::service(1_000_000);
        let who = login(&"a".repeat(39));
        let said = format!("L-3{}", "x".repeat(MAX_PERSON_SAID_CHARS - 3));
        let reason = moved_reason(&to, &who, Some(&said));
        assert!(reason.contains(&said));
        let mut held = kept_local();
        held.decider = who.clone();
        let agent = ClosedByAgent {
            computer: None,
            thread: None,
            reason: reason.clone(),
        };
        let mark = held
            .close_by_agent(Status::Replaced { by: to.clone() }, &who, agent, at(1))
            .unwrap();
        assert_eq!(mark.reason, reason);
        assert_eq!(already_moved(&held), Some(&to));
        assert_eq!(
            moved_reason(&DecisionId::service(7), &sam(), None),
            "Moved to the team's register as D-7."
        );
    }

    #[test]
    fn should_say_on_the_team_decision_where_it_came_from_and_who_moved_it() {
        let held = kept_local();
        let by_a_person = moved_note(&held, None);
        assert!(
            by_a_person.starts_with(
                "Moved here from a local decision on sam's computer (L-3), first filed on "
            ),
            "{by_a_person}"
        );
        assert!(!by_a_person.contains("agent"), "{by_a_person}");
        let thread = thread("thr_1");
        let note = moved_note(&held, Some(("decide on Sam's Mac", Some(&thread))));
        assert!(
            note.ends_with(", by an agent on decide on Sam's Mac (thread thr_1)."),
            "{note}"
        );
    }

    #[test]
    fn should_take_only_a_move_from_a_computer_to_the_team() {
        let from = |id: DecisionId| MovedFrom {
            from: id,
            thread: None,
        };
        assert_eq!(from(DecisionId::local(3)).check(StoreKind::Service), Ok(()));
        for (id, store) in [
            (DecisionId::service(3), StoreKind::Service),
            (DecisionId::local(3), StoreKind::Local),
        ] {
            let error = from(id).check(store).unwrap_err();
            assert_eq!(error.problems[0].field, "moved.from");
        }
        // A filing that says nothing of it reads and writes as before.
        let read: MovedFrom = serde_json::from_str(r#"{"from":"L-3"}"#).unwrap();
        assert_eq!(read, from(DecisionId::local(3)));
    }
}
