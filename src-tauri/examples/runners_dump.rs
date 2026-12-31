//! One real read of the self-hosted runners, printed as JSON.
//!
//! ```text
//! cargo run --example runners_dump -- owner/name [owner/name ...] > runners.json
//! ```
//!
//! Reads the runners the given repos use exactly as the app does
//! (`GitHubClient::read_runners`: GET requests only), twice on one client:
//! the first read starts cold, the second right after it with the ETags of
//! the first. Prints the result of the second as the snapshot's `runners`
//! JSON on stdout, and on stderr what each read cost (requests, and how
//! many came back "not modified", which GitHub's rate limit does not count)
//! with counts of what was found. The token comes from `GH_TOKEN`,
//! `GITHUB_TOKEN` or `gh auth token`; never the keychain. Touches no config
//! file.

use chrono::Utc;
use pr_status_viewer_lib::error::{AppError, AppResult};
use pr_status_viewer_lib::github::runners::{ProjectJobs, RunnerBook, RunnersRead};
use pr_status_viewer_lib::github::{GitHubClient, resolve_token};
use pr_status_viewer_lib::model::{RunnerJobState, RunnerList, Runners};

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

async fn run() -> AppResult<()> {
    let repos: Vec<String> = std::env::args().skip(1).collect();
    if repos.is_empty() {
        return Err(AppError::InvalidInput(
            "usage: runners_dump owner/name [owner/name ...]".into(),
        ));
    }
    let client = GitHubClient::new(resolve_token().await?)?;

    let cold = client.read_runners(&repos).await;
    report("cold", &cold);
    let mut book = RunnerBook::default();
    book.note(cold, Utc::now());
    let warm = client.read_runners(&repos).await;
    report("warm", &warm);
    book.note(warm, Utc::now());
    let Some(runners) = book.view(&repos) else {
        return Ok(());
    };
    summary(&runners);

    println!("{}", serde_json::to_string_pretty(&runners)?);
    Ok(())
}

fn report(label: &str, read: &RunnersRead) {
    let failed: Vec<String> = read
        .projects
        .iter()
        .filter_map(|(repo, outcome)| match outcome {
            ProjectJobs::Failed(why) => Some(format!("{repo}: {why}")),
            ProjectJobs::Read(_) => None,
        })
        .collect();
    eprintln!(
        "{label}: {} requests ({} not modified){}{}",
        read.calls,
        read.not_modified,
        read.rate_limited_until
            .map(|t| format!(", rate limited until {t}"))
            .unwrap_or_default(),
        if failed.is_empty() {
            String::new()
        } else {
            format!(", failed: {}", failed.join(" | "))
        },
    );
}

fn summary(runners: &Runners) {
    let running = runners
        .jobs
        .iter()
        .filter(|j| j.state == RunnerJobState::Running)
        .count();
    let queued = runners.jobs.len() - running;
    eprintln!("jobs on self-hosted runners: {running} running, {queued} queued");
    eprintln!("runs not read: {}", runners.runs_not_read);
    for q in &runners.queues {
        eprintln!(
            "queue {}: {} waiting, {} running, typical wait {:?} s of {} jobs",
            q.labels.join("+"),
            q.waiting,
            q.running,
            q.typical_wait_seconds,
            q.typical_wait_jobs
        );
    }
    for m in &runners.machines {
        eprintln!(
            "machine {}: {} running, seen {}",
            m.name, m.running, m.last_seen_at
        );
    }
    if let Some(e) = &runners.error {
        eprintln!("error: {e}");
    }
    for org in &runners.orgs {
        let list = match org.list {
            RunnerList::Listed => "listed",
            RunnerList::Unavailable => "not listed for this token",
            RunnerList::Failed => "failed",
        };
        let online = org.runners.iter().filter(|r| r.online).count();
        let busy = org.runners.iter().filter(|r| r.busy).count();
        eprintln!(
            "org {}: {list}; {} runners, {online} online, {busy} busy{}",
            org.login,
            org.runners.len(),
            org.message
                .as_deref()
                .map(|m| format!(" ({m})"))
                .unwrap_or_default()
        );
    }
}
