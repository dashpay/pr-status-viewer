//! Tests of the engine, against a store in memory and a fixed clock.

mod access;
mod agent;
mod closing;
pub(crate) mod expectations;
mod feed;
mod google;
mod grading;
mod grouping;
mod inbox;
mod life;
mod lists;
mod meetings;
mod moving;
mod nudges;
pub(crate) mod questions;
mod restricted;
pub(crate) mod roadmap;
mod runs;
mod stream;
mod together;
mod work;

use decisions_core::api::{ApiError, ErrorCode};

/// Asserts that a call was refused with this code, and returns the error.
fn refused<T: std::fmt::Debug>(result: Result<T, ApiError>, code: ErrorCode) -> ApiError {
    let error = result.expect_err("the call should have been refused");
    assert_eq!(error.code, code, "{error:?}");
    error
}
