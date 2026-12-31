//! What the reads of the runners add up to: pure, no clock and no network.
//!
//! One read shows the jobs of the runs that are active at that moment. The
//! book keeps what later reads no longer show but the view still needs: the
//! last good jobs of a project that could not be read, the machines jobs
//! were seen on, and how long recent jobs waited.

use std::collections::HashMap;

use chrono::{DateTime, TimeDelta, Utc};

use super::{MSG_NOT_READ, MSG_RATE_LIMITED, ProjectJobs, RunnersRead, org_entry, sort_jobs};
use crate::model::{
    RunnerJob, RunnerJobState, RunnerList, RunnerMachine, RunnerOrg, RunnerQueue, Runners,
};

/// A machine no job was seen on for this long is no longer listed.
pub(crate) const MACHINE_KEEP: TimeDelta = TimeDelta::hours(24);
/// The typical wait is taken from jobs that started within this long.
pub(crate) const WAIT_WINDOW: TimeDelta = TimeDelta::hours(1);

/// A job that a self-hosted runner took, running or finished.
#[derive(Debug, Clone, PartialEq)]
pub struct TakenJob {
    pub job_id: u64,
    pub labels: Vec<String>,
    /// The machine (see `parse::machine_of`), when GitHub names the runner.
    pub machine: Option<String>,
    pub queued_at: Option<DateTime<Utc>>,
    pub started_at: Option<DateTime<Utc>>,
    /// `None` while it runs.
    pub finished_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Default)]
struct ProjectBook {
    /// `owner/name`, as last read.
    repo: String,
    jobs: Vec<RunnerJob>,
    /// By machine name.
    machines: HashMap<String, Seen>,
    /// By job id.
    waits: HashMap<u64, Wait>,
    runs_not_read: u32,
    /// Why the last read failed.
    error: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct Seen {
    labels: Vec<String>,
    at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq)]
struct Wait {
    labels: Vec<String>,
    started_at: DateTime<Utc>,
    seconds: u64,
}

/// Everything read of the runners so far, for one token.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RunnerBook {
    read_at: Option<DateTime<Utc>>,
    /// By lower-cased `owner/name`.
    projects: HashMap<String, ProjectBook>,
    /// In the order of the last read.
    orgs: Vec<RunnerOrg>,
    rate_limited: bool,
}

impl RunnerBook {
    /// Adds one read that finished at `at`.
    pub fn note(&mut self, read: RunnersRead, at: DateTime<Utc>) {
        self.read_at = Some(at);
        self.rate_limited = read.rate_limited_until.is_some();
        for (repo, outcome) in read.projects {
            let book = self.projects.entry(repo.to_ascii_lowercase()).or_default();
            book.repo = repo;
            match outcome {
                ProjectJobs::Read(found) => {
                    book.jobs = found.jobs;
                    book.runs_not_read = found.runs_not_read;
                    book.error = None;
                    for job in found.taken {
                        book.note_taken(job, at);
                    }
                }
                ProjectJobs::Failed(why) => book.error = Some(why),
            }
            book.machines
                .retain(|_, seen| at.signed_duration_since(seen.at) < MACHINE_KEEP);
            book.waits
                .retain(|_, wait| at.signed_duration_since(wait.started_at) < WAIT_WINDOW);
        }
        let last = std::mem::take(&mut self.orgs);
        self.orgs = read
            .orgs
            .into_iter()
            .map(|(login, listed)| {
                listed
                    .or_else(|| {
                        last.iter()
                            .find(|o| o.login.eq_ignore_ascii_case(&login))
                            .cloned()
                    })
                    .unwrap_or_else(|| {
                        let why = if self.rate_limited {
                            MSG_RATE_LIMITED
                        } else {
                            MSG_NOT_READ
                        };
                        org_entry(&login, RunnerList::Failed, Some(why.to_owned()), Vec::new())
                    })
            })
            .collect();
    }

    /// What the snapshot shows, for the `projects` tracked now. `None`
    /// before the first read.
    pub fn view(&self, projects: &[String]) -> Option<Runners> {
        let read_at = self.read_at?;
        let books: Vec<&ProjectBook> = projects
            .iter()
            .filter_map(|repo| self.projects.get(&repo.to_ascii_lowercase()))
            .collect();
        let mut jobs: Vec<RunnerJob> = books.iter().flat_map(|b| b.jobs.clone()).collect();
        sort_jobs(&mut jobs);
        Some(Runners {
            read_at,
            queues: queues(&jobs, &books),
            machines: machines(&jobs, &books),
            jobs,
            orgs: self
                .orgs
                .iter()
                .filter(|org| {
                    projects
                        .iter()
                        .any(|repo| owner_of(repo).eq_ignore_ascii_case(&org.login))
                })
                .cloned()
                .collect(),
            runs_not_read: books.iter().map(|b| b.runs_not_read).sum(),
            error: self.error(&books),
        })
    }

    fn error(&self, books: &[&ProjectBook]) -> Option<String> {
        let mut failed = books
            .iter()
            .filter_map(|b| b.error.as_ref().map(|why| (&b.repo, why)));
        let (repo, why) = failed.next()?;
        if self.rate_limited {
            return Some(MSG_RATE_LIMITED.to_owned());
        }
        Some(match failed.count() {
            0 => format!("Could not read the jobs of {repo}. {why}"),
            more => format!("Could not read the jobs of {repo} and {more} more. {why}"),
        })
    }
}

impl ProjectBook {
    /// `at`: when the read finished, which is when a running job was seen.
    fn note_taken(&mut self, job: TakenJob, at: DateTime<Utc>) {
        if let (Some(queued), Some(started)) = (job.queued_at, job.started_at) {
            self.waits.insert(
                job.job_id,
                Wait {
                    labels: job.labels.clone(),
                    started_at: started,
                    seconds: u64::try_from((started - queued).num_seconds()).unwrap_or(0),
                },
            );
        }
        let Some(machine) = job.machine else {
            return;
        };
        let seen_at = job.finished_at.unwrap_or(at);
        let newer = self
            .machines
            .get(&machine)
            .is_none_or(|seen| seen.at < seen_at);
        if newer {
            self.machines.insert(
                machine,
                Seen {
                    labels: job.labels,
                    at: seen_at,
                },
            );
        }
    }
}

fn owner_of(repo: &str) -> &str {
    repo.split_once('/').map_or(repo, |(owner, _)| owner)
}

/// The same labels, whatever their order and case, of the same owner.
pub(super) fn label_key(owner: &str, labels: &[String]) -> (String, Vec<String>) {
    let mut labels: Vec<String> = labels.iter().map(|l| l.to_ascii_lowercase()).collect();
    labels.sort_unstable();
    labels.dedup();
    (owner.to_ascii_lowercase(), labels)
}

fn queues(jobs: &[RunnerJob], books: &[&ProjectBook]) -> Vec<RunnerQueue> {
    type Key = (String, Vec<String>);
    fn at<'a>(
        out: &'a mut HashMap<Key, (RunnerQueue, Vec<u64>)>,
        owner: &str,
        labels: &[String],
    ) -> &'a mut (RunnerQueue, Vec<u64>) {
        out.entry(label_key(owner, labels)).or_insert_with(|| {
            let queue = RunnerQueue {
                owner: owner.to_owned(),
                labels: labels.to_vec(),
                waiting: 0,
                oldest_queued_at: None,
                running: 0,
                typical_wait_seconds: None,
                typical_wait_jobs: 0,
            };
            (queue, Vec::new())
        })
    }
    let mut found: HashMap<Key, (RunnerQueue, Vec<u64>)> = HashMap::new();
    for job in jobs {
        let (queue, _) = at(&mut found, owner_of(&job.repo), &job.labels);
        match job.state {
            RunnerJobState::Running => queue.running += 1,
            RunnerJobState::Queued => {
                queue.waiting += 1;
                queue.oldest_queued_at = match (queue.oldest_queued_at, job.queued_at) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
            }
        }
    }
    for book in books {
        for wait in book.waits.values() {
            at(&mut found, owner_of(&book.repo), &wait.labels)
                .1
                .push(wait.seconds);
        }
    }
    let mut out: Vec<(Key, RunnerQueue)> = found
        .into_iter()
        .map(|(key, (mut queue, mut waits))| {
            waits.sort_unstable();
            queue.typical_wait_seconds = waits.get(waits.len() / 2).copied();
            queue.typical_wait_jobs = u32::try_from(waits.len()).unwrap_or(u32::MAX);
            (key, queue)
        })
        .collect();
    out.sort_by(|(a_key, a), (b_key, b)| {
        let wait = |q: &RunnerQueue| q.oldest_queued_at.unwrap_or(DateTime::<Utc>::MAX_UTC);
        (a.waiting == 0)
            .cmp(&(b.waiting == 0))
            .then_with(|| wait(a).cmp(&wait(b)))
            .then_with(|| b.running.cmp(&a.running))
            .then_with(|| a_key.cmp(b_key))
    });
    out.into_iter().map(|(_, queue)| queue).collect()
}

fn machines(jobs: &[RunnerJob], books: &[&ProjectBook]) -> Vec<RunnerMachine> {
    let mut found: HashMap<(String, String), RunnerMachine> = HashMap::new();
    for book in books {
        let owner = owner_of(&book.repo);
        for (name, seen) in &book.machines {
            let machine = found
                .entry((owner.to_ascii_lowercase(), name.clone()))
                .or_insert_with(|| RunnerMachine {
                    owner: owner.to_owned(),
                    name: name.clone(),
                    labels: seen.labels.clone(),
                    running: 0,
                    last_seen_at: seen.at,
                });
            if machine.last_seen_at < seen.at {
                machine.last_seen_at = seen.at;
                machine.labels.clone_from(&seen.labels);
            }
        }
    }
    for job in jobs.iter().filter(|j| j.state == RunnerJobState::Running) {
        let Some(name) = job.runner_name.as_deref() else {
            continue;
        };
        let key = (
            owner_of(&job.repo).to_ascii_lowercase(),
            super::parse::machine_of(name).to_owned(),
        );
        if let Some(machine) = found.get_mut(&key) {
            machine.running += 1;
        }
    }
    let mut out: Vec<RunnerMachine> = found.into_values().collect();
    out.sort_by(|a, b| {
        (a.running == 0)
            .cmp(&(b.running == 0))
            .then_with(|| match a.running {
                // By name while busy: their times are all "now".
                0 => b.last_seen_at.cmp(&a.last_seen_at),
                _ => std::cmp::Ordering::Equal,
            })
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.owner.cmp(&b.owner))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::super::FoundJobs;
    use super::*;
    use chrono::TimeZone;
    use pretty_assertions::assert_eq;

    fn at(h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 1, h, m, 0).unwrap()
    }

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn queued(repo: &str, id: u64, labels: &[&str], since: DateTime<Utc>) -> RunnerJob {
        RunnerJob {
            repo: repo.into(),
            job_id: id,
            name: "Build".into(),
            workflow: "Tests".into(),
            state: RunnerJobState::Queued,
            labels: strings(labels),
            runner_name: None,
            queued_at: Some(since),
            started_at: None,
            url: String::new(),
            head_branch: None,
            pr_number: None,
        }
    }

    fn running(repo: &str, id: u64, labels: &[&str], runner: &str) -> RunnerJob {
        RunnerJob {
            state: RunnerJobState::Running,
            runner_name: Some(runner.into()),
            started_at: Some(at(10, 0)),
            ..queued(repo, id, labels, at(9, 58))
        }
    }

    fn taken(id: u64, labels: &[&str], machine: &str, waited: i64, end: Option<u32>) -> TakenJob {
        let started = at(10, 0);
        TakenJob {
            job_id: id,
            labels: strings(labels),
            machine: Some(machine.into()),
            queued_at: Some(started - TimeDelta::seconds(waited)),
            started_at: Some(started),
            finished_at: end.map(|m| at(10, m)),
        }
    }

    fn found(jobs: Vec<RunnerJob>, taken: Vec<TakenJob>) -> ProjectJobs {
        ProjectJobs::Read(FoundJobs {
            jobs,
            taken,
            runs_not_read: 0,
        })
    }

    fn read(projects: Vec<(&str, ProjectJobs)>) -> RunnersRead {
        RunnersRead {
            projects: projects
                .into_iter()
                .map(|(repo, outcome)| (repo.to_owned(), outcome))
                .collect(),
            orgs: vec![],
            rate_limited_until: None,
            unreachable: false,
            calls: 1,
            not_modified: 0,
        }
    }

    #[test]
    fn nothing_before_the_first_read() {
        assert_eq!(RunnerBook::default().view(&strings(&["acme/rocket"])), None);
    }

    #[test]
    fn queues_count_by_label_set_whatever_the_order_and_project() {
        let mut book = RunnerBook::default();
        book.note(
            read(vec![
                (
                    "acme/rocket",
                    found(
                        vec![
                            queued("acme/rocket", 1, &["small"], at(10, 5)),
                            queued("acme/rocket", 2, &["self-hosted", "Big"], at(10, 1)),
                            running("acme/rocket", 3, &["small"], "a-small-aaaaaa"),
                        ],
                        vec![
                            taken(3, &["small"], "a-small", 60, None),
                            taken(4, &["small"], "a-small", 10, Some(3)),
                            taken(5, &["small"], "b-small", 300, Some(4)),
                            taken(6, &["idle-label"], "c", 5, Some(4)),
                        ],
                    ),
                ),
                (
                    "acme/lander",
                    found(
                        vec![
                            queued("acme/lander", 7, &["small"], at(10, 2)),
                            queued("acme/lander", 8, &["big", "self-hosted"], at(10, 3)),
                        ],
                        vec![],
                    ),
                ),
            ]),
            at(10, 10),
        );
        let view = book
            .view(&strings(&["acme/rocket", "acme/lander"]))
            .unwrap();
        let shown: Vec<_> = view
            .queues
            .iter()
            .map(|q| {
                (
                    q.labels.join(" "),
                    q.waiting,
                    q.oldest_queued_at,
                    q.running,
                    q.typical_wait_seconds,
                    q.typical_wait_jobs,
                )
            })
            .collect();
        assert_eq!(
            shown,
            vec![
                // The longest wait first.
                ("self-hosted Big".into(), 2, Some(at(10, 1)), 0, None, 0),
                ("small".into(), 2, Some(at(10, 2)), 1, Some(60), 3),
                // Nothing now, but jobs ran in the last hour.
                ("idle-label".into(), 0, None, 0, Some(5), 1),
            ]
        );
    }

    #[test]
    fn machines_stay_known_after_their_last_job_and_only_a_day() {
        let mut book = RunnerBook::default();
        let tracked = strings(&["acme/rocket"]);
        book.note(
            read(vec![(
                "acme/rocket",
                found(
                    vec![
                        running("acme/rocket", 1, &["small"], "a-small-aaaaaa"),
                        running("acme/rocket", 2, &["small"], "a-small-bbbbbb"),
                    ],
                    vec![
                        taken(1, &["small"], "a-small", 1, None),
                        taken(2, &["small"], "a-small", 1, None),
                        taken(3, &["big"], "mac-1", 1, Some(4)),
                    ],
                ),
            )]),
            at(10, 10),
        );
        let seen = |book: &RunnerBook| -> Vec<(String, u32, DateTime<Utc>)> {
            book.view(&tracked)
                .unwrap()
                .machines
                .into_iter()
                .map(|m| (m.name, m.running, m.last_seen_at))
                .collect()
        };
        assert_eq!(
            seen(&book),
            vec![
                ("a-small".into(), 2, at(10, 10)),
                ("mac-1".into(), 0, at(10, 4)),
            ]
        );

        // The runs are over: no job names them, and they stay listed with
        // when they were last seen.
        book.note(
            read(vec![("acme/rocket", found(vec![], vec![]))]),
            at(11, 0),
        );
        assert_eq!(
            seen(&book),
            vec![
                ("a-small".into(), 0, at(10, 10)),
                ("mac-1".into(), 0, at(10, 4)),
            ]
        );
        // The jobs that started over an hour ago no longer say how long a
        // wait is.
        assert!(book.view(&tracked).unwrap().queues.is_empty());

        let next_day = at(10, 5) + TimeDelta::hours(24);
        book.note(read(vec![("acme/rocket", found(vec![], vec![]))]), next_day);
        assert_eq!(seen(&book), vec![("a-small".into(), 0, at(10, 10))]);
    }

    #[test]
    fn a_failed_project_keeps_its_last_good_jobs() {
        let mut book = RunnerBook::default();
        let tracked = strings(&["acme/rocket", "acme/lander"]);
        let job = |repo: &str, id| queued(repo, id, &["small"], at(10, 0));
        book.note(
            read(vec![
                ("acme/rocket", found(vec![job("acme/rocket", 1)], vec![])),
                ("acme/lander", found(vec![job("acme/lander", 2)], vec![])),
            ]),
            at(10, 1),
        );
        book.note(
            read(vec![
                ("acme/rocket", found(vec![job("acme/rocket", 3)], vec![])),
                (
                    "acme/lander",
                    ProjectJobs::Failed("GitHub could not be reached.".into()),
                ),
            ]),
            at(10, 2),
        );
        let view = book.view(&tracked).unwrap();
        let ids: Vec<u64> = view.jobs.iter().map(|j| j.job_id).collect();
        assert_eq!(ids, vec![2, 3]);
        assert_eq!(view.read_at, at(10, 2));
        assert_eq!(
            view.error.as_deref(),
            Some("Could not read the jobs of acme/lander. GitHub could not be reached.")
        );
        // A project no longer tracked takes its jobs and its error with it.
        let view = book.view(&strings(&["acme/rocket"])).unwrap();
        assert_eq!(view.jobs.len(), 1);
        assert_eq!(view.error, None);
    }

    #[test]
    fn a_rate_limit_says_so_once_and_keeps_the_last_list() {
        let listed = org_entry("acme", RunnerList::Listed, None, vec![]);
        let mut book = RunnerBook::default();
        let tracked = strings(&["acme/rocket", "acme/lander"]);
        let limited = || {
            let failed = || ProjectJobs::Failed(MSG_RATE_LIMITED.into());
            RunnersRead {
                orgs: vec![("acme".into(), None)],
                rate_limited_until: Some(at(11, 0)),
                ..read(vec![("acme/rocket", failed()), ("acme/lander", failed())])
            }
        };
        book.note(limited(), at(10, 0));
        let view = book.view(&tracked).unwrap();
        assert_eq!(view.error.as_deref(), Some(MSG_RATE_LIMITED));
        assert_eq!(view.orgs[0].list, RunnerList::Failed);
        assert_eq!(view.orgs[0].message.as_deref(), Some(MSG_RATE_LIMITED));

        book.note(
            RunnersRead {
                orgs: vec![("acme".into(), Some(listed.clone()))],
                ..read(vec![("acme/rocket", found(vec![], vec![]))])
            },
            at(10, 1),
        );
        book.note(limited(), at(10, 2));
        assert_eq!(book.view(&tracked).unwrap().orgs, vec![listed]);
        // An organization that owns no tracked project is not shown.
        assert!(
            book.view(&strings(&["someone/tool"]))
                .unwrap()
                .orgs
                .is_empty()
        );
    }
}
