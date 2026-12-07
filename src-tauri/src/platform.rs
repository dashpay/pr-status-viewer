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
}
