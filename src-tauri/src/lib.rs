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
pub mod error;
pub mod feed;
pub mod github;
pub mod github_auth;
pub mod merge;
pub mod model;
pub mod platform;
/// Builds a PR's code and opens the example apps. Desktop only: compiled
/// everywhere (`t3::cli` shares its git helpers), registered only on a
/// desktop.
pub mod run;
pub mod secrets;
pub mod sync;
pub mod t3;

use std::sync::Arc;

use tauri::{Manager, WindowEvent};

use commands::{AppEngine, AppGithubSignIns, AppGithubToken, T3SignIns};
use sync::source::{ConfigRules, TauriSink, TokenConnector};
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
            let engine: Arc<AppEngine> = Arc::new(Engine::new(Deps {
                github: TokenConnector::new(Arc::clone(&github_token)),
                feed: feed::FeedClient::new()?,
                t3: commands::local_t3(),
                t3_remote: t3::remote::RemoteClient::new(t3::remote::ReqwestHttp::new()?, keychain),
                events: TauriSink(app.handle().clone()),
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
            tauri::async_runtime::spawn(engine.run());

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
