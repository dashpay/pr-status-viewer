//! What the Decisions area reads from GitHub, and the one thing it writes.
//!
//! Three small reads, each one query however many things it asks about:
//!
//! - the state and head commit of pull requests a decision links to that the
//!   app's own list no longer holds (they merged or closed),
//! - the title and address of the issues decisions link to as epics,
//! - the node id of the issue or pull request a comment goes on.
//!
//! The write is the comment itself, `GitHubClient::post_comment`. Like the
//! squash merge and the self-review, it is never sent from tests, examples
//! or scripts: everything above it runs on fakes.
//!
//! The queries are built with one alias per repository and per number. The
//! owner and name travel as variables; only numbers are written into the
//! query text.

use serde_json::{Map, Value, json};

use super::{GitHubClient, split_repo};
use crate::error::{AppError, AppResult};

/// Most pull requests, or issues, one query asks about. What is asked past
/// it is left out, for the caller to ask again later.
pub const BATCH: usize = 50;

/// One pull request or issue: `owner/name` and its number.
pub type GhRef = (String, u64);

/// Where a pull request stands on GitHub.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GhPrLife {
    Open,
    Merged,
    Closed,
}

/// The state and head commit of one pull request, read by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GhPrObserved {
    /// `owner/name`, as it was asked for.
    pub repo: String,
    pub number: u64,
    pub state: GhPrLife,
    /// Its head commit, when GitHub gave one.
    pub head_sha: Option<String>,
}

/// The title and address of one issue or pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GhIssueTitle {
    /// `owner/name`, as it was asked for.
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub url: String,
}

/// The numbers asked about in one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Group {
    /// `owner/name`, as first spelled.
    pub(crate) repo: String,
    owner: String,
    name: String,
    numbers: Vec<u64>,
}

/// The references grouped by repository (compared without regard to case),
/// each number once, in the order given. Anything that is not `owner/name`
/// with a number above zero is left out, and so is everything past
/// [`BATCH`] references.
pub(crate) fn group(refs: &[GhRef]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut taken = 0;
    for (repo, number) in refs {
        if taken >= BATCH {
            break;
        }
        let Ok((owner, name)) = split_repo(repo.trim()) else {
            continue;
        };
        if *number == 0 {
            continue;
        }
        let at = match groups
            .iter()
            .position(|g| g.repo.eq_ignore_ascii_case(repo.trim()))
        {
            Some(at) => at,
            None => {
                groups.push(Group {
                    repo: repo.trim().to_owned(),
                    owner: owner.to_owned(),
                    name: name.to_owned(),
                    numbers: Vec::new(),
                });
                groups.len() - 1
            }
        };
        if !groups[at].numbers.contains(number) {
            groups[at].numbers.push(*number);
            taken += 1;
        }
    }
    groups
}

/// One query over `groups`: `field` is asked for each number under the
/// alias `prefix<number>`, inside its repository's alias `r<index>`.
pub(crate) fn batched_query(
    operation: &str,
    groups: &[Group],
    prefix: &str,
    field: &str,
) -> (String, Value) {
    let mut variables = Map::new();
    let mut declared = Vec::new();
    let mut body = String::new();
    for (index, group) in groups.iter().enumerate() {
        declared.push(format!("$o{index}: String!, $n{index}: String!"));
        variables.insert(format!("o{index}"), json!(group.owner));
        variables.insert(format!("n{index}"), json!(group.name));
        body.push_str(&format!(
            "  r{index}: repository(owner: $o{index}, name: $n{index}) {{\n"
        ));
        for number in &group.numbers {
            body.push_str(&format!(
                "    {prefix}{number}: {}\n",
                field.replace("{number}", &number.to_string())
            ));
        }
        body.push_str("  }\n");
    }
    let query = format!(
        "query {operation}({}) {{\n  rateLimit {{ cost }}\n{body}}}\n",
        declared.join(", ")
    );
    (query, Value::Object(variables))
}

const STATE_FIELD: &str = "pullRequest(number: {number}) { number state headRefOid }";
const TITLE_FIELD: &str = "issueOrPullRequest(number: {number}) { __typename ... on Issue { number title url } ... on PullRequest { number title url } }";
const SUBJECT_QUERY: &str = "query CommentSubject($owner: String!, $name: String!, $number: Int!) {\n  repository(owner: $owner, name: $name) {\n    issueOrPullRequest(number: $number) { __typename ... on Issue { id } ... on PullRequest { id } }\n  }\n}\n";

pub(crate) fn states_query(groups: &[Group]) -> (String, Value) {
    batched_query("DecisionPullRequests", groups, "p", STATE_FIELD)
}

pub(crate) fn titles_query(groups: &[Group]) -> (String, Value) {
    batched_query("DecisionEpics", groups, "i", TITLE_FIELD)
}

/// What came back under each alias, as `(group, number, value)`. A
/// repository or a number GitHub answered null for is left out.
pub(crate) fn answers<'a>(
    groups: &'a [Group],
    data: &'a Map<String, Value>,
    prefix: &'a str,
) -> impl Iterator<Item = (&'a Group, u64, &'a Map<String, Value>)> {
    groups.iter().enumerate().flat_map(move |(index, group)| {
        let repository = data.get(&format!("r{index}")).and_then(Value::as_object);
        group.numbers.iter().filter_map(move |number| {
            let found = repository?.get(&format!("{prefix}{number}"))?.as_object()?;
            Some((group, *number, found))
        })
    })
}

/// The pull requests in an answer to [`states_query`]. One GitHub did not
/// find, or whose state is not one this build knows, is left out.
pub(crate) fn parse_states(groups: &[Group], data: &Map<String, Value>) -> Vec<GhPrObserved> {
    answers(groups, data, "p")
        .filter_map(|(group, number, found)| {
            let state = match found.get("state")?.as_str()? {
                "OPEN" => GhPrLife::Open,
                "MERGED" => GhPrLife::Merged,
                "CLOSED" => GhPrLife::Closed,
                _ => return None,
            };
            let head_sha = found
                .get("headRefOid")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|sha| !sha.is_empty())
                .map(str::to_owned);
            Some(GhPrObserved {
                repo: group.repo.clone(),
                number,
                state,
                head_sha,
            })
        })
        .collect()
}

/// The issues and pull requests in an answer to [`titles_query`]. A link is
/// kept only when it is an `https://github.com/` address, because the app
/// opens it.
pub(crate) fn parse_titles(groups: &[Group], data: &Map<String, Value>) -> Vec<GhIssueTitle> {
    answers(groups, data, "i")
        .filter_map(|(group, number, found)| {
            let title = found.get("title")?.as_str()?.trim();
            let url = found.get("url")?.as_str()?.trim();
            (!title.is_empty() && url.starts_with("https://github.com/")).then(|| GhIssueTitle {
                repo: group.repo.clone(),
                number,
                title: title.to_owned(),
                url: url.to_owned(),
            })
        })
        .collect()
}

/// The node id in an answer to the comment subject query, when the number
/// is an issue or a pull request the viewer can see.
pub(crate) fn parse_subject(data: &Map<String, Value>) -> Option<String> {
    data.get("repository")?
        .get("issueOrPullRequest")?
        .get("id")?
        .as_str()
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

impl GitHubClient {
    /// The state and head commit of each pull request in `prs`, in one
    /// query. At most [`BATCH`] are asked about; one GitHub does not find is
    /// left out of the answer. Read-only.
    pub async fn pull_request_states(&self, prs: &[GhRef]) -> AppResult<Vec<GhPrObserved>> {
        let groups = group(prs);
        if groups.is_empty() {
            return Ok(Vec::new());
        }
        let (query, variables) = states_query(&groups);
        let answer = self.query::<Map<String, Value>>(&query, variables).await?;
        Ok(parse_states(&groups, &answer.data))
    }

    /// The title and address of each issue (or pull request) in `issues`,
    /// in one query. At most [`BATCH`] are asked about; one the viewer
    /// cannot see is left out of the answer. Read-only.
    pub async fn issue_titles(&self, issues: &[GhRef]) -> AppResult<Vec<GhIssueTitle>> {
        let groups = group(issues);
        if groups.is_empty() {
            return Ok(Vec::new());
        }
        let (query, variables) = titles_query(&groups);
        let answer = self.query::<Map<String, Value>>(&query, variables).await?;
        Ok(parse_titles(&groups, &answer.data))
    }

    /// The node id of the issue or pull request `number` in `repo`, to
    /// comment on. `None` when there is no such thing or the viewer cannot
    /// see it. Read-only.
    pub async fn comment_subject(&self, repo: &str, number: u64) -> AppResult<Option<String>> {
        let (owner, name) = split_repo(repo)?;
        let variables = json!({ "owner": owner, "name": name, "number": number });
        match self
            .query::<Map<String, Value>>(SUBJECT_QUERY, variables)
            .await
        {
            Ok(answer) => Ok(parse_subject(&answer.data)),
            Err(failure) => match AppError::from(failure) {
                AppError::NotFound(_) => Ok(None),
                other => Err(other),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn refs(list: &[(&str, u64)]) -> Vec<GhRef> {
        list.iter()
            .map(|(repo, number)| ((*repo).to_owned(), *number))
            .collect()
    }

    fn data(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap()
    }

    #[test]
    fn should_group_by_repository_without_regard_to_case_and_ask_for_each_number_once() {
        let groups = group(&refs(&[
            ("dashpay/platform", 12),
            ("Dashpay/Platform", 14),
            ("dashpay/grovedb", 3),
            ("dashpay/platform", 12),
            ("not a repo", 4),
            ("dashpay/platform", 0),
        ]));
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].repo, "dashpay/platform");
        assert_eq!(groups[0].numbers, vec![12, 14]);
        assert_eq!(groups[1].numbers, vec![3]);
    }

    #[test]
    fn should_ask_about_no_more_than_one_batch() {
        let many: Vec<GhRef> = (1..=200).map(|n| ("o/r".to_owned(), n)).collect();
        let groups = group(&many);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].numbers.len(), BATCH);
        assert_eq!(groups[0].numbers[BATCH - 1], BATCH as u64);
    }

    #[test]
    fn should_build_one_query_with_an_alias_per_repository_and_number() {
        let groups = group(&refs(&[
            ("dashpay/platform", 12),
            ("dashpay/platform", 14),
            ("dashpay/grovedb", 3),
        ]));
        let (query, variables) = states_query(&groups);
        assert!(query.starts_with(
            "query DecisionPullRequests($o0: String!, $n0: String!, $o1: String!, $n1: String!) {"
        ));
        assert!(query.contains("rateLimit { cost }"));
        assert!(query.contains("r0: repository(owner: $o0, name: $n0) {"));
        assert!(query.contains("p12: pullRequest(number: 12) { number state headRefOid }"));
        assert!(query.contains("p14: pullRequest(number: 14)"));
        assert!(query.contains("r1: repository(owner: $o1, name: $n1) {"));
        assert!(query.contains("p3: pullRequest(number: 3)"));
        // Small: state and head only, nothing of reviews, checks or threads.
        for heavy in ["reviewThreads", "statusCheckRollup", "comments", "body"] {
            assert!(!query.contains(heavy), "{heavy}");
        }
        // Names travel as variables, never in the query text.
        assert!(!query.contains("dashpay"));
        assert_eq!(
            variables,
            json!({"o0": "dashpay", "n0": "platform", "o1": "dashpay", "n1": "grovedb"})
        );

        let (titles, _) = titles_query(&groups);
        assert!(titles.contains("i12: issueOrPullRequest(number: 12)"));
        assert!(titles.contains("... on Issue { number title url }"));
    }

    #[test]
    fn should_read_states_and_leave_out_what_github_did_not_find() {
        let groups = group(&refs(&[
            ("dashpay/platform", 12),
            ("dashpay/platform", 14),
            ("dashpay/platform", 15),
            ("dashpay/platform", 16),
            ("dashpay/gone", 3),
        ]));
        let answer = data(json!({
            "rateLimit": {"cost": 1},
            "r0": {
                "p12": {"number": 12, "state": "MERGED", "headRefOid": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"},
                "p14": {"number": 14, "state": "OPEN", "headRefOid": ""},
                "p15": null,
                "p16": {"number": 16, "state": "SOMETHING_NEW", "headRefOid": "b"}
            },
            "r1": null
        }));
        assert_eq!(
            parse_states(&groups, &answer),
            vec![
                GhPrObserved {
                    repo: "dashpay/platform".into(),
                    number: 12,
                    state: GhPrLife::Merged,
                    head_sha: Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into()),
                },
                GhPrObserved {
                    repo: "dashpay/platform".into(),
                    number: 14,
                    state: GhPrLife::Open,
                    head_sha: None,
                },
            ]
        );
        // Nothing usable at all is an empty answer, not a failure.
        assert_eq!(parse_states(&groups, &Map::new()), Vec::new());
        assert_eq!(
            parse_states(&groups, &data(json!({"r0": "odd", "r1": []}))),
            Vec::new()
        );
    }

    #[test]
    fn should_read_titles_and_keep_only_links_to_github() {
        let groups = group(&refs(&[
            ("dashpay/platform", 7005),
            ("dashpay/platform", 7006),
            ("dashpay/platform", 7007),
        ]));
        let answer = data(json!({
            "r0": {
                "i7005": {"__typename": "Issue", "number": 7005, "title": " 5.2 roadmap: SDK ", "url": "https://github.com/dashpay/platform/issues/7005"},
                "i7006": {"__typename": "Issue", "number": 7006, "title": "Elsewhere", "url": "https://example.org/x"},
                "i7007": {"__typename": "Discussion"}
            }
        }));
        assert_eq!(
            parse_titles(&groups, &answer),
            vec![GhIssueTitle {
                repo: "dashpay/platform".into(),
                number: 7005,
                title: "5.2 roadmap: SDK".into(),
                url: "https://github.com/dashpay/platform/issues/7005".into(),
            }]
        );
    }

    #[test]
    fn should_read_the_node_to_comment_on() {
        let found = data(json!({
            "repository": {"issueOrPullRequest": {"__typename": "PullRequest", "id": "PR_kw1"}}
        }));
        assert_eq!(parse_subject(&found).as_deref(), Some("PR_kw1"));
        for missing in [
            json!({"repository": null}),
            json!({"repository": {"issueOrPullRequest": null}}),
            json!({"repository": {"issueOrPullRequest": {"id": ""}}}),
            json!({}),
        ] {
            assert_eq!(parse_subject(&data(missing)), None);
        }
        assert!(SUBJECT_QUERY.contains("issueOrPullRequest(number: $number)"));
    }
}
