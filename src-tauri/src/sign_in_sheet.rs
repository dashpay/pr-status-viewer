//! iPhone only: the approval page of T3 Code on another computer opens in
//! iOS's sign-in sheet inside the app instead of in Safari.
//!
//! The sign-in ends on PR Status's one-shot `127.0.0.1` listener
//! (`t3/remote/callback.rs`). In Safari, iOS pauses PR Status and the
//! approval page hangs; with the sheet the app stays on screen and answers.
//! The sheet itself is Swift, a small package in `ios/sign-in-sheet` that
//! `build.rs` builds and links into this library on iOS, reached through
//! three C functions: two Swift ones called from here, and
//! [`prs_sign_in_sheet_closed`], which Swift calls when the user closes it.

use std::ffi::{CString, c_char};
use std::sync::{Mutex, MutexGuard};

use crate::error::{AppError, AppResult};

/// What to do when the user closes the sheet: stop the sign-in.
type OnClosed = Box<dyn FnOnce() + Send>;

static ON_CLOSED: Mutex<Option<OnClosed>> = Mutex::new(None);

fn on_closed() -> MutexGuard<'static, Option<OnClosed>> {
    ON_CLOSED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

unsafe extern "C" {
    fn prs_sign_in_sheet_open(url: *const c_char);
    fn prs_sign_in_sheet_close();
}

/// Shows `link` in the sheet, replacing any open one. `closed` runs if the
/// user closes the sheet before [`close`] is called.
pub fn open(link: &str, closed: OnClosed) -> AppResult<()> {
    let url = CString::new(link)
        .map_err(|_| AppError::Other("The sign-in page's address is not valid.".into()))?;
    *on_closed() = Some(closed);
    // SAFETY: `url` is a NUL-terminated string that lives until the call
    // returns, and Swift copies it before returning.
    unsafe { prs_sign_in_sheet_open(url.as_ptr()) };
    Ok(())
}

/// Closes the sheet when the sign-in is over, whatever the outcome.
pub fn close() {
    on_closed().take();
    // SAFETY: takes no arguments; Swift hops to the main thread itself.
    unsafe { prs_sign_in_sheet_close() };
}

/// Called by Swift on the main thread when the user closed the sheet (or it
/// could not be shown).
#[unsafe(no_mangle)]
pub extern "C" fn prs_sign_in_sheet_closed() {
    let closed = on_closed().take();
    if let Some(closed) = closed {
        closed();
    }
}
