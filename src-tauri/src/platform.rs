//! What this build is: a desktop (macOS, Linux) or a phone (iOS, Android).
//! Tauri's build script sets `cfg(mobile)` for phone targets.

use crate::github_auth::device;
use crate::model::{AppInfo, AppPlatform};

/// True in a phone build. A phone has no `gh`, no T3 Code and no build
/// tools: the app never starts a process there.
pub const IS_PHONE: bool = cfg!(mobile);

/// What this build is and can do (`app_info`).
pub fn app_info() -> AppInfo {
    AppInfo {
        platform: if IS_PHONE {
            AppPlatform::Phone
        } else {
            AppPlatform::Desktop
        },
        can_run: !IS_PHONE,
        github_sign_in: device::client_id().is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(not(mobile))]
    fn a_desktop_build_can_run_example_apps() {
        let info = app_info();
        assert_eq!(info.platform, AppPlatform::Desktop);
        assert!(info.can_run);
        assert_eq!(info.github_sign_in, device::client_id().is_some());
    }

    /// `tauri ios build` writes the app's version into the iPhone project's
    /// Info.plist, so the committed files have to hold it already: else every
    /// iPhone build leaves a change behind, and the project shows an old
    /// version.
    #[test]
    fn the_iphone_project_has_the_apps_version() {
        let tauri: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let version = tauri["version"].as_str().unwrap();
        let plist = include_str!("../gen/apple/pr-status-viewer_iOS/Info.plist");
        let project = include_str!("../gen/apple/project.yml");
        for key in ["CFBundleShortVersionString", "CFBundleVersion"] {
            let (_, after) = plist.split_once(&format!("<key>{key}</key>")).unwrap();
            let value = after.trim_start().strip_prefix("<string>").unwrap();
            assert_eq!(
                value.split('<').next(),
                Some(version),
                "{key} in Info.plist"
            );
            let (_, after) = project.split_once(&format!("{key}: ")).unwrap();
            let value = after.lines().next().unwrap().trim_matches('"');
            assert_eq!(value, version, "{key} in project.yml");
        }
    }

    /// Without a scene manifest iOS reports the portrait safe areas in
    /// landscape too, and the Dynamic Island covers the page.
    #[test]
    fn the_iphone_project_declares_its_scene() {
        for file in [
            include_str!("../gen/apple/pr-status-viewer_iOS/Info.plist"),
            include_str!("../gen/apple/project.yml"),
        ] {
            assert!(file.contains("UIApplicationSceneManifest"));
            assert!(file.contains("NSLocalNetworkUsageDescription"));
        }
    }
}
