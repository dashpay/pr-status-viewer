//! The team's Google OAuth client, which the team's service hands to a
//! person's own app.
//!
//! Nothing of it is stored: the service is given the client when it starts
//! ([`Register::set_google_client`]) and the register holds it in memory,
//! so it is in no table, no event and no export. A restricted store on one
//! computer has none and refuses the call.

use std::sync::PoisonError;

use decisions_core::api::{ApiError, ErrorCode, GoogleClient, GoogleClientView};
use decisions_core::ids::StoreKind;
use decisions_core::port::{self, Endpoint};

use super::{Caller, Register};

impl Register {
    /// Gives the register the team's Google OAuth client, or takes it
    /// away. The service sets it once, when it starts, from its settings.
    pub fn set_google_client(&self, client: Option<GoogleClient>) {
        *self
            .google_client
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = client;
    }

    /// True when the register holds a Google client to hand out. For this
    /// crate's own tests: the service knows what it set.
    #[cfg(test)]
    pub(crate) fn has_google_client(&self) -> bool {
        self.google_client
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    /// The team's Google OAuth client, for the caller's own app to sign
    /// them in to Google with. Only a person's own device is given it: not
    /// an agent's device or a feed token (core's table), and not a browser
    /// session, which has no use for it.
    pub fn read_google_client(&self, caller: &Caller) -> Result<GoogleClientView, ApiError> {
        caller.gate(port::ReadGoogleClient::NAME)?;
        if self.kind == StoreKind::Local {
            return Err(ApiError::new(
                ErrorCode::NotAllowed,
                "The Google client is the team's register's to hand out, not one computer's.",
            ));
        }
        if caller.device.is_none() {
            return Err(ApiError::new(
                ErrorCode::NotAllowed,
                "The Google client is handed to a person's own app, not to a browser.",
            ));
        }
        Ok(GoogleClientView {
            client: self
                .google_client
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
        })
    }
}
