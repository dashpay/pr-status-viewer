//! PR Status: backend for the app (desktop, and a phone build).
//!
//! Data flows one way: `github` and `feed` fetch raw facts, `merge` turns
//! them into a `model::Snapshot`, and `sync` hands that to the UI.
//!
//! A phone build (`cfg(mobile)`, set by Tauri's build script) has no `gh`,
//! no local T3 Code and no example-app runner: it signs in with GitHub
//! itself (`github_auth`) and never starts a process.

pub mod commands;
pub mod config;
/// The Decisions area: the register of decisions only a person can take.
pub mod decisions;
pub mod error;
pub mod feed;
pub mod github;
pub mod github_auth;
/// Google Meet: the sign-in and the reading of meetings. Desktop only.
#[cfg(not(mobile))]
pub mod google;
pub mod merge;
pub mod model;
pub mod platform;
/// Builds a PR's code and opens the example apps. Desktop only: compiled
/// everywhere (`t3::cli` shares its git helpers), registered only on a
/// desktop.
pub mod run;
pub mod secrets;
/// T3 Code's approval page in a sheet inside the app. iPhone only.
#[cfg(target_os = "ios")]
pub mod sign_in_sheet;
pub mod sync;
pub mod t3;

use std::sync::Arc;

use tauri::{Manager, WindowEvent};

use commands::{AppEngine, AppGithubSignIns, AppGithubToken, T3SignIns};
use sync::source::{ConfigRules, NotifyingSink, TauriSink, TokenConnector};
use sync::{Deps, Engine};

/// Label of the app's only window (Tauri's default).
const MAIN_WINDOW: &str = "main";

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default().plugin(tauri_plugin_opener::init());
    // The folder picker, for choosing a project's clone to run from.
    #[cfg(not(mobile))]
    let builder = builder.plugin(tauri_plugin_dialog::init());
    let result = builder
        .setup(|app| {
            let config_path = app.path().app_config_dir()?.join("config.json");
            let keychain = Arc::new(secrets::SystemKeychain);
            let github_token: AppGithubToken =
                Arc::new(github_auth::AppToken::new(Arc::clone(&keychain)));
            // Fires after every snapshot, for the Decisions area.
            let snapshots = Arc::new(tokio::sync::Notify::new());
            let engine: Arc<AppEngine> = Arc::new(Engine::new(Deps {
                github: TokenConnector::new(Arc::clone(&github_token)),
                feed: feed::FeedClient::new()?,
                t3: commands::local_t3(),
                t3_remote: t3::remote::RemoteClient::new(
                    t3::remote::ReqwestHttp::new()?,
                    Arc::clone(&keychain),
                ),
                events: NotifyingSink {
                    inner: TauriSink(app.handle().clone()),
                    snapshots: Arc::clone(&snapshots),
                },
                store: config::ConfigStore::new(config_path),
                rules: ConfigRules::REAL,
                merge: merge::build_snapshot,
            }));
            app.manage(Arc::clone(&engine));
            app.manage(T3SignIns::default());
            let sign_ins: AppGithubSignIns = github_auth::GithubSignIns::new(
                t3::remote::ReqwestHttp::new()?,
                Arc::clone(&github_token),
                github_auth::device::client_id(),
            );
            app.manage(sign_ins);
            app.manage(github_token);
            tauri::async_runtime::spawn(Arc::clone(&engine).run());

            // The Google Meet client, for the runner below. Desktop only.
            #[cfg(not(mobile))]
            let google = Arc::new(google::GoogleClient::new(
                google::ReqwestHttp::new()?,
                Arc::clone(&keychain),
            ));

            // The Decisions area. Its hub is built once GitHub has said who
            // the viewer is; nothing is read from the keychain before then.
            let area: Arc<decisions::commands::AppDecisions> = decisions::Decisions::new(
                Arc::clone(&engine),
                keychain,
                decisions::RealHubs,
                Arc::new(decisions::TauriDecisionsEvents(app.handle().clone())),
            );
            app.manage(Arc::clone(&area));
            tauri::async_runtime::spawn(Arc::clone(&area).watch_snapshots(snapshots));

            // The part that carries decisions out through T3 Code. Desktop
            // only, and it does nothing until the person turns on "This
            // computer carries out decisions".
            #[cfg(not(mobile))]
            {
                let runner = decisions::runner::Runner::new(
                    Arc::clone(&area),
                    t3::actions::T3CliActions::new(),
                    decisions::runner::T3Projects::new(),
                    Arc::new(decisions::runner::SystemClock),
                    decisions::runner::RunnerPaths {
                        state_file: app
                            .path()
                            .app_data_dir()?
                            .join(decisions::runner::STATE_FILE),
                        cache_dir: app.path().app_cache_dir()?,
                        meetings_file: app
                            .path()
                            .app_data_dir()?
                            .join(decisions::runner::QUEUE_FILE),
                    },
                );
                // The Google sign-in is read from the keychain once, off
                // the async threads. The runner does not wait for it: a
                // slow keychain must not hold up its other work.
                let preloaded = Arc::clone(&google);
                tauri::async_runtime::spawn(async move { preloaded.preload().await });
                runner.set_google(google);
                area.set_runner(runner.clone());
                tauri::async_runtime::spawn(runner.run());
            }

            #[cfg(not(mobile))]
            {
                let runner: commands::runner::AppRunner = run::Runner::new(run::Deps {
                    host: run::host::RealHost,
                    events: run::source::TauriRunEvents(app.handle().clone()),
                    clock: run::source::SystemClock,
                    lookups: run::source::MachineLookups::default(),
                    paths: run::RunPaths {
                        // Not the config dir: its path has a space in it,
                        // which build scripts may not survive.
                        cache_dir: app.path().app_cache_dir()?,
                        settings_file: app.path().app_config_dir()?.join("run.json"),
                    },
                    ios_supported: run::recipes::platform_supported(model::RunPlatform::Ios),
                });
                app.manage(runner);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != MAIN_WINDOW {
                return;
            }
            // Back on screen: the window gains focus (desktop), or the app
            // returns to the foreground (a phone; Tauri's `mobile` events,
            // iOS `applicationWillEnterForeground`).
            let back = match event {
                WindowEvent::Focused(focused) => *focused,
                #[cfg(any(target_os = "ios", target_os = "android"))]
                WindowEvent::Resumed => true,
                _ => false,
            };
            if back && let Some(engine) = window.try_state::<Arc<AppEngine>>() {
                engine.on_focus();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_snapshot,
            commands::get_config,
            commands::refresh,
            commands::runners_refresh,
            commands::add_project,
            commands::remove_project,
            commands::follow_pr,
            commands::unfollow_pr,
            commands::list_open_prs,
            commands::track_contributor,
            commands::untrack_contributor,
            commands::known_contributors,
            commands::merge_check,
            commands::squash_merge,
            commands::self_review_check,
            commands::post_self_review,
            commands::app_info,
            commands::github_sign_in_start,
            commands::github_sign_in_wait,
            commands::github_sign_in_cancel,
            commands::github_sign_out,
            commands::t3_remote_connect,
            commands::t3_remote_cancel,
            commands::t3_remote_disconnect,
            decisions::commands::decisions_who_am_i,
            decisions::commands::decisions_needs_me,
            decisions::commands::decisions_list,
            decisions::commands::decisions_read,
            decisions::commands::decisions_find,
            decisions::commands::decisions_file,
            decisions::commands::decisions_update,
            decisions::commands::decisions_add_option,
            decisions::commands::decisions_edit_option,
            decisions::commands::decisions_remove_option,
            decisions::commands::decisions_add_link,
            decisions::commands::decisions_remove_link,
            decisions::commands::decisions_preview_plan,
            decisions::commands::decisions_record_outcome,
            decisions::commands::decisions_decide_together,
            decisions::commands::decisions_confirm_plan,
            decisions::commands::decisions_actions,
            decisions::commands::decisions_defer,
            decisions::commands::decisions_resume,
            decisions::commands::decisions_withdraw,
            decisions::commands::decisions_replace,
            decisions::commands::decisions_not_a_decision,
            decisions::commands::decisions_request_regrade,
            decisions::commands::decisions_cancel_grading,
            decisions::commands::decisions_change_type,
            decisions::commands::decisions_preview_move,
            decisions::commands::decisions_ask_follow_up,
            decisions::commands::decisions_comment,
            decisions::commands::decisions_events,
            decisions::commands::decisions_inbox,
            decisions::commands::decisions_confirm_draft,
            decisions::commands::decisions_dismiss_draft,
            decisions::commands::decisions_people,
            decisions::commands::decisions_add_person,
            decisions::commands::decisions_remove_person,
            decisions::commands::decisions_devices,
            decisions::commands::decisions_create_device,
            decisions::commands::decisions_revoke_device,
            decisions::commands::decisions_expectations,
            decisions::commands::decisions_expectation,
            decisions::commands::decisions_file_expectation,
            decisions::commands::decisions_move_expectation,
            decisions::commands::decisions_trace_expectation,
            decisions::commands::decisions_teams,
            decisions::commands::decisions_put_team,
            decisions::commands::decisions_remove_team,
            decisions::commands::decisions_questions,
            decisions::commands::decisions_question,
            decisions::commands::decisions_file_question,
            decisions::commands::decisions_move_question,
            decisions::commands::decisions_prepare_question,
            decisions::commands::decisions_expectation_tasking,
            decisions::commands::decisions_task_expectation,
            decisions::commands::decisions_group_roadmap_now,
            decisions::commands::decisions_ask_roadmap_run,
            decisions::commands::decisions_roadmap_runs,
            decisions::commands::decisions_roadmap_run,
            decisions::commands::decisions_stop_roadmap_run,
            decisions::commands::decisions_qa_coverage,
            decisions::commands::decisions_roadmap,
            decisions::commands::decisions_epic,
            decisions::commands::decisions_create_epic,
            decisions::commands::decisions_update_epic,
            decisions::commands::decisions_join_epic,
            decisions::commands::decisions_leave_epic,
            decisions::commands::decisions_put_category,
            decisions::commands::decisions_remove_category,
            decisions::commands::decisions_nudge_settings,
            decisions::commands::decisions_put_nudge_settings,
            decisions::commands::decisions_connection,
            decisions::commands::decisions_set_address,
            decisions::commands::decisions_sign_in,
            decisions::commands::decisions_sign_out,
            decisions::commands::decisions_runner_settings,
            decisions::commands::decisions_set_runner_settings,
            decisions::commands::decisions_meetings,
            decisions::commands::decisions_meeting,
            decisions::commands::decisions_edit_meeting_draft,
            decisions::commands::decisions_confirm_meeting_draft,
            decisions::commands::decisions_discard_meeting_draft,
            decisions::commands::decisions_bring_in_meeting,
            decisions::commands::decisions_meeting_queue,
            decisions::commands::decisions_forget_meeting,
            decisions::commands::decisions_draft_meeting,
            decisions::commands::decisions_google,
            decisions::commands::decisions_google_sign_in,
            decisions::commands::decisions_google_sign_out,
            decisions::commands::decisions_set_google_reading,
            #[cfg(not(mobile))]
            commands::runner::run_targets,
            #[cfg(not(mobile))]
            commands::runner::set_clone,
            #[cfg(not(mobile))]
            commands::runner::run_options,
            #[cfg(not(mobile))]
            commands::runner::run_start,
            #[cfg(not(mobile))]
            commands::runner::run_cancel,
            #[cfg(not(mobile))]
            commands::runner::run_job,
            #[cfg(not(mobile))]
            commands::runner::run_log,
            #[cfg(not(mobile))]
            commands::runner::run_open_log,
        ])
        .build(tauri::generate_context!());
    let app = match result {
        Ok(app) => app,
        Err(e) => {
            eprintln!("error while running PR Status: {e}");
            std::process::exit(1);
        }
    };
    app.run(|handle, event| {
        // A running build is stopped (its whole process tree) before the app
        // goes; an emulator or simulator it started keeps running.
        #[cfg(not(mobile))]
        if let tauri::RunEvent::Exit = event
            && let Some(runner) = handle.try_state::<commands::runner::AppRunner>()
        {
            let runner = runner.inner().clone();
            tauri::async_runtime::block_on(runner.shutdown());
        }
        #[cfg(mobile)]
        let _ = (handle, event);
    });
}
