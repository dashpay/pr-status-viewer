//! Tauri commands the UI calls. Names and argument names match `COMMANDS`
//! in `src/api.ts`; the logic lives in `sync::Engine`.

use std::sync::{Arc, Mutex};

use tauri::State;
use tokio::sync::oneshot;

use crate::config::ConfigStore;
use crate::error::AppError;
use crate::feed::FeedClient;
use crate::github_auth::{AppToken, GithubSignIns};
use crate::model::{
    AppInfo, Config, GithubSignIn, KnownContributor, MergeCheck, PrSummary, SelfReviewCheck,
    Snapshot,
};
use crate::secrets::SystemKeychain;
use crate::sync::Engine;
use crate::sync::source::{NotifyingSink, TauriSink, TokenConnector};
use crate::t3::remote::{OpenBrowser, RemoteClient, ReqwestHttp};

/// The client for T3 Code on another computer as the app builds it.
pub type AppT3Remote = RemoteClient<ReqwestHttp, SystemKeychain>;

/// This computer's T3 Code: its `t3` command on a desktop; on a phone there
/// is none, and nothing is read or run.
#[cfg(not(mobile))]
pub type AppT3Local = crate::t3::T3Cli;
#[cfg(mobile)]
pub type AppT3Local = crate::sync::source::NoLocalT3;

/// This computer's T3 Code source as the app builds it.
#[cfg(not(mobile))]
pub fn local_t3() -> AppT3Local {
    crate::t3::T3Cli::new()
}
#[cfg(mobile)]
pub fn local_t3() -> AppT3Local {
    crate::sync::source::NoLocalT3
}

/// The engine as the app builds it.
pub type AppEngine = Engine<
    TokenConnector<SystemKeychain>,
    FeedClient,
    NotifyingSink<TauriSink>,
    ConfigStore,
    AppT3Local,
    AppT3Remote,
>;

/// The app's own GitHub sign-in token, shared by the engine's connector and
/// the sign-in commands.
pub type AppGithubToken = Arc<AppToken<SystemKeychain>>;

/// "Sign in with GitHub" as the app builds it.
pub type AppGithubSignIns = GithubSignIns<ReqwestHttp, SystemKeychain>;

type EngineState<'a> = State<'a, Arc<AppEngine>>;

#[tauri::command]
pub fn get_snapshot(engine: EngineState<'_>) -> Option<Snapshot> {
    engine.snapshot()
}

#[tauri::command]
pub fn get_config(engine: EngineState<'_>) -> Config {
    engine.config()
}

#[tauri::command]
pub fn refresh(engine: EngineState<'_>) {
    engine.request_sync();
}

/// Reads the self-hosted runners again as soon as allowed (at most once per
/// 15 s; asks in between are merged). The snapshot follows.
#[tauri::command]
pub async fn runners_refresh(engine: EngineState<'_>) -> Result<(), AppError> {
    engine.user_asked_for_runners().await;
    Ok(())
}

#[tauri::command]
pub async fn add_project(engine: EngineState<'_>, input: String) -> Result<Config, AppError> {
    engine.add_project(&input).await
}

#[tauri::command]
pub fn remove_project(engine: EngineState<'_>, repo: String) -> Result<Config, AppError> {
    engine.remove_project(&repo)
}

#[tauri::command]
pub fn follow_pr(engine: EngineState<'_>, input: String) -> Result<Config, AppError> {
    engine.follow_pr(&input)
}

#[tauri::command]
pub fn unfollow_pr(engine: EngineState<'_>, id: String) -> Result<Config, AppError> {
    engine.unfollow_pr(&id)
}

#[tauri::command]
pub async fn list_open_prs(
    engine: EngineState<'_>,
    repo: String,
) -> Result<Vec<PrSummary>, AppError> {
    engine.list_open_prs(&repo).await
}

/// Tracks the contributor named by `input`: a login, `@login` or a GitHub
/// profile link. Checked with GitHub; stored in GitHub's casing.
#[tauri::command]
pub async fn track_contributor(engine: EngineState<'_>, input: String) -> Result<Config, AppError> {
    engine.track_contributor(&input).await
}

#[tauri::command]
pub fn untrack_contributor(engine: EngineState<'_>, login: String) -> Result<Config, AppError> {
    engine.untrack_contributor(&login)
}

/// The authors of open PRs in the tracked projects that could be tracked.
#[tauri::command]
pub async fn known_contributors(
    engine: EngineState<'_>,
) -> Result<Vec<KnownContributor>, AppError> {
    engine.known_contributors().await
}

/// A fresh check of whether the PR `id` can be squash-merged now.
#[tauri::command]
pub async fn merge_check(engine: EngineState<'_>, id: String) -> Result<MergeCheck, AppError> {
    engine.merge_check(&id).await
}

/// Squash-merges the PR `id` if it is still at `expected_head_sha` and ready.
#[tauri::command]
pub async fn squash_merge(
    engine: EngineState<'_>,
    id: String,
    expected_head_sha: String,
) -> Result<(), AppError> {
    engine.squash_merge(&id, &expected_head_sha).await
}

/// A fresh check of whether the user can post the self-review on the PR `id`.
#[tauri::command]
pub async fn self_review_check(
    engine: EngineState<'_>,
    id: String,
) -> Result<SelfReviewCheck, AppError> {
    engine.self_review_check(&id).await
}

/// Posts `/self-reviewed <head>` on the PR `id` as the user, if it is still at
/// `expected_head_sha` and they may. Only after the user confirms.
#[tauri::command]
pub async fn post_self_review(
    engine: EngineState<'_>,
    id: String,
    expected_head_sha: String,
) -> Result<(), AppError> {
    engine.post_self_review(&id, &expected_head_sha).await
}

// ---- This build ----

/// What this build is and can do. Fixed for the life of the process.
#[tauri::command]
pub fn app_info() -> AppInfo {
    crate::platform::app_info()
}

// ---- Sign in with GitHub ----

/// Asks GitHub for a sign-in code and waits for the user to approve it in
/// the background, replacing a sign-in in progress. Once approved, the
/// token is kept (keychain) and a sync starts.
#[tauri::command]
pub async fn github_sign_in_start(
    engine: EngineState<'_>,
    sign_ins: State<'_, AppGithubSignIns>,
) -> Result<GithubSignIn, AppError> {
    let engine = Arc::clone(engine.inner());
    sign_ins
        .start(Box::new(move || engine.github_signed_in()))
        .await
}

/// Resolves once the sign-in in progress has kept its token and a sync has
/// started; rejects with the reason it ended otherwise.
#[tauri::command]
pub async fn github_sign_in_wait(sign_ins: State<'_, AppGithubSignIns>) -> Result<(), AppError> {
    sign_ins.wait().await
}

/// Stops a sign-in that waits for the user.
#[tauri::command]
pub fn github_sign_in_cancel(sign_ins: State<'_, AppGithubSignIns>) {
    sign_ins.cancel();
}

/// Deletes the app's own GitHub sign-in (keychain and memory) and syncs:
/// on a desktop another token may take over, otherwise the user has to
/// sign in.
#[tauri::command]
pub async fn github_sign_out(
    engine: EngineState<'_>,
    token: State<'_, AppGithubToken>,
) -> Result<(), AppError> {
    let deleted = token.delete().await;
    engine.github_signed_out();
    deleted.map_err(|e| {
        AppError::Other(format!(
            "Signed out, but the sign-in could not be removed from the system keychain, so it \
             will be back when PR Status restarts. {e}"
        ))
    })
}

// ---- T3 Code on another computer ----

/// The sign-in waiting for the user's approval, if any: a number for each
/// sign-in, and what stops it.
#[derive(Default)]
pub struct T3SignIns(Mutex<(u64, Option<oneshot::Sender<()>>)>);

impl T3SignIns {
    fn lock(&self) -> std::sync::MutexGuard<'_, (u64, Option<oneshot::Sender<()>>)> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Starts a new sign-in, stopping any earlier one.
    fn start(&self) -> (u64, oneshot::Receiver<()>) {
        let (stop, stopped) = oneshot::channel();
        let mut slot = self.lock();
        slot.0 += 1;
        if let Some(earlier) = slot.1.replace(stop) {
            let _ = earlier.send(());
        }
        (slot.0, stopped)
    }

    fn finish(&self, id: u64) {
        let mut slot = self.lock();
        if slot.0 == id {
            slot.1 = None;
        }
    }

    fn cancel(&self) {
        if let Some(stop) = self.lock().1.take() {
            let _ = stop.send(());
        }
    }
}

/// Signs in to T3 Code at `url` on another computer: opens its approval
/// page in the browser (on an iPhone, in a sign-in sheet inside the app:
/// `sign_in_sheet`) and waits (up to 10 minutes) for the user. Saves the
/// address only when the sign-in is one PR Status keeps: read-only, or (on
/// a desktop) a level that can start threads, never Full access.
#[tauri::command]
pub async fn t3_remote_connect(
    app: tauri::AppHandle,
    engine: EngineState<'_>,
    sign_ins: State<'_, T3SignIns>,
    url: String,
) -> Result<Config, AppError> {
    let (id, stopped) = sign_ins.start();
    let result = engine
        .t3_remote_connect(&url, approval_page_opener(app), stopped)
        .await;
    #[cfg(target_os = "ios")]
    crate::sign_in_sheet::close();
    sign_ins.finish(id);
    result
}

/// Opens the approval page in the user's browser.
#[cfg(not(target_os = "ios"))]
fn approval_page_opener(app: tauri::AppHandle) -> OpenBrowser {
    use tauri_plugin_opener::OpenerExt;
    Box::new(move |link: &str| {
        app.opener()
            .open_url(link, None::<&str>)
            .map_err(|e| AppError::Other(format!("Could not open your browser: {e}")))
    })
}

/// Opens the approval page in the sign-in sheet; closing the sheet stops
/// the sign-in.
#[cfg(target_os = "ios")]
fn approval_page_opener(app: tauri::AppHandle) -> OpenBrowser {
    use tauri::Manager;
    Box::new(move |link: &str| {
        crate::sign_in_sheet::open(link, Box::new(move || app.state::<T3SignIns>().cancel()))
    })
}

/// Stops a sign-in that waits for the user's approval.
#[tauri::command]
pub fn t3_remote_cancel(sign_ins: State<'_, T3SignIns>) {
    sign_ins.cancel();
}

/// Stops reading T3 Code on another computer and deletes the sign-in.
#[tauri::command]
pub async fn t3_remote_disconnect(engine: EngineState<'_>) -> Result<Config, AppError> {
    engine.t3_remote_disconnect().await
}

// ---- Running a project's example apps (desktop only) ----

/// The commands that build a pull request's code and open the example
/// apps. A phone cannot run them: they are not registered there at all.
#[cfg(not(mobile))]
pub mod runner {
    use tauri::State;

    use super::{AppEngine, EngineState};
    use crate::error::AppError;
    use crate::model::{RunJob, RunOptions, RunProject, RunRequest};
    use crate::run::host::RealHost;
    use crate::run::source::{MachineLookups, SystemClock, TauriRunEvents};
    use crate::run::{PrTarget, Runner};

    /// The example-app runner as the app builds it.
    pub type AppRunner = Runner<RealHost, TauriRunEvents, SystemClock, MachineLookups>;

    type RunnerState<'a> = State<'a, AppRunner>;

    /// The PR `id` as it is in the current snapshot. The runner never acts on a
    /// PR the snapshot does not hold.
    fn pr_target(engine: &AppEngine, id: &str) -> Result<PrTarget, AppError> {
        let snapshot = engine.snapshot().ok_or_else(|| {
            AppError::InvalidInput(
                "The pull requests have not loaded yet. Try again in a moment.".into(),
            )
        })?;
        snapshot
            .projects
            .iter()
            .flat_map(|p| &p.prs)
            .find(|pr| pr.id.eq_ignore_ascii_case(id))
            .map(|pr| PrTarget {
                repo: pr.repo.clone(),
                number: pr.number,
                head_sha: pr.head_sha.clone(),
                head_branch: pr.head_branch.clone(),
            })
            .ok_or_else(|| {
                AppError::InvalidInput(format!(
                    "{id} is not in the list of pull requests any more."
                ))
            })
    }

    #[tauri::command]
    pub async fn run_targets(
        engine: EngineState<'_>,
        runner: RunnerState<'_>,
    ) -> Result<Vec<RunProject>, AppError> {
        Ok(runner.targets(&engine.config().projects).await)
    }

    #[tauri::command]
    pub async fn set_clone(
        engine: EngineState<'_>,
        runner: RunnerState<'_>,
        repo: String,
        path: Option<String>,
    ) -> Result<Vec<RunProject>, AppError> {
        runner
            .set_clone(&engine.config().projects, &repo, path.as_deref())
            .await
    }

    #[tauri::command]
    pub async fn run_options(
        engine: EngineState<'_>,
        runner: RunnerState<'_>,
        id: String,
    ) -> Result<RunOptions, AppError> {
        let pr = pr_target(&engine, &id)?;
        runner.options(&pr).await
    }

    #[tauri::command]
    pub async fn run_start(
        engine: EngineState<'_>,
        runner: RunnerState<'_>,
        request: RunRequest,
    ) -> Result<RunJob, AppError> {
        let pr = pr_target(&engine, &request.id)?;
        runner.start(&pr, &request).await
    }

    #[tauri::command]
    pub fn run_cancel(runner: RunnerState<'_>) {
        runner.cancel();
    }

    #[tauri::command]
    pub fn run_job(runner: RunnerState<'_>) -> Option<RunJob> {
        runner.job()
    }

    #[tauri::command]
    pub fn run_log(runner: RunnerState<'_>) -> Vec<String> {
        runner.log()
    }

    /// Opens the current job's log file, and only that file, in the user's
    /// default app for it.
    #[tauri::command]
    pub fn run_open_log(app: tauri::AppHandle, runner: RunnerState<'_>) -> Result<(), AppError> {
        use tauri_plugin_opener::OpenerExt;
        let path = runner
            .log_path()
            .filter(|p| p.is_file())
            .ok_or_else(|| AppError::InvalidInput("There is no log to open.".into()))?;
        app.opener()
            .open_path(path.to_string_lossy(), None::<&str>)
            .map_err(|e| AppError::Other(format!("Could not open the log: {e}")))
    }
}
