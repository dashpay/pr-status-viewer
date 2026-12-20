//! The connection to the decisions registers: where the service is, the
//! device token, the hub built from them, and the change feed.
//!
//! The hub is built from four things, and rebuilt when any of them changes:
//! the service's address (the config), this device's token (the system
//! keychain, read once per run and after a sign-in), the viewer's GitHub
//! login (the sync engine's snapshot) and, on a desktop only, the register
//! kept on this computer. Until GitHub has said who the viewer is there is
//! no hub, and every command that needs one answers `unavailable`.
//!
//! One task per hub reads its change feed and emits `decisions-changed`.
//! It ends when the hub is replaced or the area is dropped, and so does the
//! desktop's once-a-minute step of this computer's register.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::Duration;

use decisions_client::{
    ClientError, ConnectionState, Hub, HubChange, HubError, HubSetup, Merged, ServiceAddress,
    Unavailable,
};
use decisions_core::api::{ApiError, ChangeEvent, DeviceKind, DeviceToken, ErrorCode, MeResponse};
use decisions_core::ids::Login;
use decisions_core::validate::Problem;
use tokio::sync::watch;

use super::items::ItemWatcher;
use super::observe::Observer;
use super::roadmap::EpicImporter;
use super::source::{AppSide, DecisionsEvents, HubBuilder, RunnerSide};
use super::types::{DecisionsChange, DecisionsConnection};
use crate::error::AppError;
use crate::platform::IS_PHONE;
use crate::secrets::SecretStore;

/// The keychain account of the token for the service at `address`, under
/// the app's service name (`secrets::SERVICE`).
pub fn token_account(address: &ServiceAddress) -> String {
    format!("decisions:{}", address.as_str())
}

/// How often this computer's register takes its periodic step: deferred
/// decisions whose date has come are brought back.
pub const LOCAL_TICK: Duration = Duration::from_secs(60);

pub(crate) const MSG_NO_LOGIN: &str = "PR Status does not know your GitHub login yet. Sign in to GitHub, wait for the pull requests to load, then try again.";
const MSG_NOT_SET_UP: &str = "Set the address of your team's decisions service.";
const MSG_NOT_SET_UP_DESKTOP: &str = "Set the address of your team's decisions service. Decisions kept only on this computer still work.";
const MSG_NO_TOKEN: &str = "Sign in with a device token made on the service's page.";
const MSG_TOKEN_REFUSED: &str =
    "The decisions service did not accept this device's token. Sign in again.";
const MSG_UNREACHABLE: &str =
    "The decisions service could not be reached. Check your connection and try again.";
const MSG_FEED_TOKEN: &str = "That token belongs to a tool that reads the feed, and can do nothing else. PR Status must hold a person's token: make one for this computer on the service's page.";

/// An error body with a code and one sentence.
pub(crate) fn refusal(code: ErrorCode, message: impl Into<String>) -> ApiError {
    ApiError::new(code, message)
}

/// `invalid_input` about one field of what was sent.
pub(crate) fn invalid(field: &str, message: impl Into<String>) -> ApiError {
    ApiError::invalid(vec![Problem::new(field, message)])
}

/// A failure of the hub as the UI reads it.
pub(crate) fn api(error: HubError) -> ApiError {
    if let HubError::Failed(detail) = &error {
        log::warn!("decisions: a call failed: {detail}");
    }
    error.into_api_error()
}

/// A failure of the rest of the app (the config file, GitHub) as the UI
/// reads it.
pub(crate) fn app_error(error: AppError) -> ApiError {
    match error {
        AppError::InvalidInput(message) => refusal(ErrorCode::InvalidInput, message),
        other => refusal(ErrorCode::Unavailable, sentence(&other.to_string())),
    }
}

/// Starts with a capital letter and ends with a full stop.
pub(crate) fn sentence(text: &str) -> String {
    let text = text.trim();
    let mut chars = text.chars();
    let mut out: String = match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    };
    if !out.ends_with(['.', '?', '!']) {
        out.push('.');
    }
    out
}

/// What a hub was built from. A hub is kept for as long as this holds.
#[derive(Debug, Clone, PartialEq, Eq)]
struct HubKey {
    address: Option<String>,
    /// Lower case: GitHub logins differ only in letter case.
    login: String,
    /// Which read or save of the token it was built with.
    token_generation: u64,
}

struct Live {
    key: HubKey,
    hub: Hub,
    /// Dropped with the hub: its tasks end when this goes.
    _stop: watch::Sender<()>,
}

#[derive(Default)]
struct Tokens {
    /// The address the token below was read for.
    address: Option<String>,
    token: Option<DeviceToken>,
    /// Goes up whenever `token` or `address` changes.
    generation: u64,
}

/// The Decisions area's backend: the connection, and every command (in
/// `api.rs`). Always held in an `Arc`.
pub struct Decisions<A: AppSide, B: HubBuilder> {
    pub(crate) app: Arc<A>,
    keychain: Arc<dyn SecretStore>,
    hubs: Arc<B>,
    events: Arc<dyn DecisionsEvents>,
    live: tokio::sync::Mutex<Option<Live>>,
    tokens: Mutex<Tokens>,
    /// Serialises keychain reads and writes, so a slow first read cannot
    /// land over a sign-in saved meanwhile.
    token_io: tokio::sync::Mutex<()>,
    /// The connection the UI was last told of, so the same news is told
    /// once.
    announced: Mutex<Option<DecisionsConnection>>,
    pub(crate) observer: Observer,
    pub(crate) importer: EpicImporter,
    pub(crate) items: ItemWatcher,
    runner: OnceLock<Arc<dyn RunnerSide>>,
    /// False on a phone: no register is kept there, and nothing acts.
    pub(crate) desktop: bool,
    me: Weak<Self>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl<A: AppSide, B: HubBuilder> Decisions<A, B> {
    /// The area for this build: with a register on this computer on a
    /// desktop, without one on a phone.
    pub fn new(
        app: Arc<A>,
        keychain: Arc<dyn SecretStore>,
        hubs: B,
        events: Arc<dyn DecisionsEvents>,
    ) -> Arc<Self> {
        Self::for_platform(app, keychain, hubs, events, !IS_PHONE)
    }

    /// The same, saying which kind of device this is.
    pub fn for_platform(
        app: Arc<A>,
        keychain: Arc<dyn SecretStore>,
        hubs: B,
        events: Arc<dyn DecisionsEvents>,
        desktop: bool,
    ) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            app,
            keychain,
            hubs: Arc::new(hubs),
            events,
            live: tokio::sync::Mutex::new(None),
            tokens: Mutex::new(Tokens::default()),
            token_io: tokio::sync::Mutex::new(()),
            announced: Mutex::new(None),
            observer: Observer::default(),
            importer: EpicImporter::default(),
            items: ItemWatcher::default(),
            runner: OnceLock::new(),
            desktop,
            me: me.clone(),
        })
    }

    /// Gives the area its runner. Once, at start-up, on a desktop.
    pub fn set_runner(&self, runner: Arc<dyn RunnerSide>) {
        if self.runner.set(runner).is_err() {
            log::warn!("decisions: the runner was set twice; the first one stays");
        }
    }

    pub(crate) fn runner(&self) -> Option<&Arc<dyn RunnerSide>> {
        self.runner.get()
    }

    /// The hub builder, for a test to look at what it was asked for.
    #[cfg(test)]
    pub(crate) fn test_hubs(&self) -> &B {
        &self.hubs
    }

    // ---- What the hub is built from ----

    /// The viewer's GitHub login, once the sync engine knows it.
    pub(crate) fn viewer(&self) -> Option<Login> {
        let login = self.app.snapshot()?.viewer?.login;
        Login::parse(login.trim()).ok()
    }

    /// The service's address from the config. One that no longer passes
    /// the address rule (edited by hand) counts as not set up.
    pub(crate) fn address(&self) -> Option<ServiceAddress> {
        let held = self.app.settings().address?;
        match ServiceAddress::parse(&held) {
            Ok(address) => Some(address),
            Err(error) => {
                log::warn!("decisions: the address in the config is not used: {error}");
                None
            }
        }
    }

    /// This device's token for `address`, and which read or save it is.
    /// The keychain is read at most once per run for an address, off the
    /// async threads: on macOS each read of an item can ask the person's
    /// permission. A keychain that cannot be read counts as no token for
    /// the rest of the run (logged), so they are not asked again by every
    /// command; signing in again puts it right.
    async fn token(&self, address: Option<&ServiceAddress>) -> (Option<DeviceToken>, u64) {
        let wanted = address.map(|a| a.as_str().to_owned());
        // One read at a time: two commands at start-up read it once.
        let _io = self.token_io.lock().await;
        {
            let mut held = lock(&self.tokens);
            if held.address == wanted {
                return (held.token.clone(), held.generation);
            }
            if wanted.is_none() {
                held.address = None;
                held.token = None;
                held.generation += 1;
                return (None, held.generation);
            }
        }
        let token = match address {
            Some(address) => {
                let keychain = Arc::clone(&self.keychain);
                let account = token_account(address);
                match tokio::task::spawn_blocking(move || keychain.get(&account)).await {
                    Ok(Ok(found)) => found
                        .map(|secret| secret.trim().to_owned())
                        .filter(|secret| !secret.is_empty())
                        .map(DeviceToken::new),
                    Ok(Err(error)) => {
                        log::warn!("decisions: the device token could not be read: {error}");
                        None
                    }
                    Err(error) => {
                        log::warn!("decisions: reading the device token did not finish: {error}");
                        None
                    }
                }
            }
            None => None,
        };
        let mut held = lock(&self.tokens);
        held.address = wanted;
        held.token = token;
        held.generation += 1;
        (held.token.clone(), held.generation)
    }

    fn remember_token(&self, address: &ServiceAddress, token: Option<DeviceToken>) {
        let mut held = lock(&self.tokens);
        held.address = Some(address.as_str().to_owned());
        held.token = token;
        held.generation += 1;
    }

    fn holds_token(&self) -> bool {
        lock(&self.tokens).token.is_some()
    }

    // ---- The hub ----

    /// The hub, built now when there is none or what it was built from has
    /// changed. `unavailable` until GitHub has said who the viewer is.
    pub async fn hub(&self) -> Result<Hub, ApiError> {
        let login = self
            .viewer()
            .ok_or_else(|| refusal(ErrorCode::Unavailable, MSG_NO_LOGIN))?;
        let address = self.address();
        let (token, token_generation) = self.token(address.as_ref()).await;
        let key = HubKey {
            address: address.as_ref().map(|a| a.as_str().to_owned()),
            login: login.as_str().to_ascii_lowercase(),
            token_generation,
        };
        let mut live = self.live.lock().await;
        if let Some(held) = live.as_ref()
            && held.key == key
        {
            return Ok(held.hub.clone());
        }
        // The old hub's tasks end as its stop signal is dropped.
        *live = None;
        let hubs = Arc::clone(&self.hubs);
        let setup = HubSetup {
            address,
            token,
            login,
            kind: DeviceKind::Person,
            with_local: self.desktop,
        };
        let built = tokio::task::spawn_blocking(move || hubs.build(setup))
            .await
            .map_err(|e| e.to_string())
            .and_then(|built| built);
        let hub = built.map_err(|error| {
            log::error!("decisions: the registers could not be opened: {error}");
            refusal(
                ErrorCode::Unavailable,
                format!(
                    "The decisions register could not be opened: {}",
                    sentence(&error)
                ),
            )
        })?;
        let (stop, stopped) = watch::channel(());
        self.follow(&hub, stopped);
        self.observer.forget_links();
        self.importer.forget();
        self.items.forget();
        *live = Some(Live {
            key,
            hub: hub.clone(),
            _stop: stop,
        });
        Ok(hub)
    }

    /// Starts the tasks of a new hub: its change feed and, where there is
    /// a register on this computer, that register's periodic step. Each
    /// ends when `stopped`'s sender is dropped.
    fn follow(&self, hub: &Hub, stopped: watch::Receiver<()>) {
        let me = self.me.clone();
        let followed = hub.clone();
        let mut stop = stopped.clone();
        tokio::spawn(async move {
            let mut feed = followed.changes().await;
            loop {
                let change = tokio::select! {
                    // The sender never sends: this ends when it is dropped.
                    _ = stop.changed() => break,
                    change = feed.next() => change,
                };
                let (Some(change), Some(this)) = (change, me.upgrade()) else {
                    break;
                };
                this.on_change(&followed, change).await;
            }
        });
        if hub.has_local() {
            let ticked = hub.clone();
            let mut stop = stopped;
            tokio::spawn(async move {
                loop {
                    tokio::select! {
                        _ = stop.changed() => break,
                        () = tokio::time::sleep(LOCAL_TICK) => {}
                    }
                    if let Err(error) = ticked.tick_local().await {
                        log::debug!("decisions: this computer's register did not tick: {error}");
                    }
                }
            });
        }
    }

    async fn on_change(&self, hub: &Hub, change: HubChange) {
        match change {
            HubChange::Change { event, .. } => {
                // A decision may link other pull requests now, and there
                // may be work for the runner. A run of a roadmap job the
                // runner holds may have been stopped or have ended.
                self.observer.forget_links();
                if let (Some(runner), ChangeEvent::RoadmapRun { run, .. }) = (self.runner(), &event)
                {
                    runner.roadmap_run_changed(run);
                }
                self.events.changed(&DecisionsChange::Register(event));
                if let Some(runner) = self.runner() {
                    runner.wake();
                }
            }
            HubChange::Connection(ConnectionState::Connected) => {
                // Ask who the service knows this device as, to say so.
                let checked = hub.check_connection().await;
                let login = checked.me.map(|me| me.login);
                self.announce(self.describe(checked.state, login));
            }
            HubChange::Connection(state) => self.announce(self.describe(state, None)),
        }
    }

    // ---- The connection ----

    /// The connection in `state`, worded for the person.
    fn describe(&self, state: ConnectionState, login: Option<Login>) -> DecisionsConnection {
        let address = self.address().map(|a| a.as_str().to_owned());
        let message = match state {
            ConnectionState::Connected => None,
            ConnectionState::NotSetUp if self.desktop => Some(MSG_NOT_SET_UP_DESKTOP),
            ConnectionState::NotSetUp => Some(MSG_NOT_SET_UP),
            ConnectionState::SignedOut if self.holds_token() => Some(MSG_TOKEN_REFUSED),
            ConnectionState::SignedOut => Some(MSG_NO_TOKEN),
            ConnectionState::Unreachable => Some(MSG_UNREACHABLE),
        };
        DecisionsConnection {
            address,
            login: login.filter(|_| state == ConnectionState::Connected),
            state,
            message: message.map(str::to_owned),
        }
    }

    /// Tells the UI of the connection, unless it was told the same already.
    fn announce(&self, connection: DecisionsConnection) {
        {
            let mut announced = lock(&self.announced);
            if announced.as_ref() == Some(&connection) {
                return;
            }
            *announced = Some(connection.clone());
        }
        self.events
            .changed(&DecisionsChange::connection(connection));
    }

    /// The value of a read of both registers. When the team's part is
    /// missing, this computer's part is answered all the same and the
    /// connection says why the rest is not there.
    pub(crate) fn part<T>(&self, merged: Merged<T>) -> T {
        if let Some(Unavailable { state, .. }) = merged.team_missing {
            self.announce(self.describe(state, None));
        }
        merged.value
    }

    /// How reaching the service goes, asked now.
    pub async fn connection(&self) -> DecisionsConnection {
        let connection = self.check().await;
        self.announce(connection.clone());
        connection
    }

    async fn check(&self) -> DecisionsConnection {
        let Some(address) = self.address() else {
            return self.describe(ConnectionState::NotSetUp, None);
        };
        let (token, _) = self.token(Some(&address)).await;
        let Some(token) = token else {
            return self.describe(ConnectionState::SignedOut, None);
        };
        // Through the hub when there is one, so that it learns of the
        // answer too. Without a GitHub login there is none: ask directly.
        let asked: Result<MeResponse, ConnectionState> = match self.hub().await {
            Ok(hub) => {
                let checked = hub.check_connection().await;
                checked.me.ok_or(checked.state)
            }
            Err(_) => self
                .hubs
                .who_is(&address, &token)
                .await
                .map_err(|error| match error {
                    ClientError::Unauthorized => ConnectionState::SignedOut,
                    _ => ConnectionState::Unreachable,
                }),
        };
        match asked {
            Ok(me) => self.describe(ConnectionState::Connected, Some(me.login)),
            // A hub cannot say "connected" without saying who.
            Err(ConnectionState::Connected) => self.describe(ConnectionState::Unreachable, None),
            Err(state) => self.describe(state, None),
        }
    }

    /// Builds the hub again if what it is built from changed, and says how
    /// the connection stands.
    async fn settle(&self) -> DecisionsConnection {
        if let Err(error) = self.hub().await
            && error.message != MSG_NO_LOGIN
        {
            log::warn!("decisions: {}", error.message);
        }
        self.connection().await
    }

    /// Saves the service's address (`None` or nothing forgets it). An
    /// address the address rule refuses is `invalid_input`. The token kept
    /// for an address that is replaced or forgotten is deleted.
    pub async fn set_address(
        &self,
        address: Option<String>,
    ) -> Result<DecisionsConnection, ApiError> {
        let wanted = address
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty());
        let next = match wanted {
            None => None,
            Some(text) => {
                Some(ServiceAddress::parse(text).map_err(|e| invalid("address", e.to_string()))?)
            }
        };
        let previous = self.address();
        let saved = next.as_ref().map(|a| a.as_str().to_owned());
        self.app
            .change_settings(&mut |settings| settings.address.clone_from(&saved))
            .map_err(app_error)?;
        if let Some(old) = previous.filter(|old| Some(old) != next.as_ref()) {
            self.delete_token(&old).await.unwrap_or_else(|error| {
                log::warn!("decisions: the token of the address replaced was not removed: {error}");
            });
        }
        log::info!(
            "decisions: the service's address is now {}",
            saved.as_deref().unwrap_or("not set")
        );
        Ok(self.settle().await)
    }

    async fn delete_token(&self, address: &ServiceAddress) -> Result<(), String> {
        let keychain = Arc::clone(&self.keychain);
        let account = token_account(address);
        tokio::task::spawn_blocking(move || keychain.delete(&account))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())
    }

    /// Signs in with a device token pasted once. The service is asked who
    /// the token belongs to before anything is kept: a token it refuses, a
    /// token of an agent's device, and a token of another person than the
    /// viewer are kept nowhere. An accepted one goes to the system keychain
    /// and nowhere else.
    pub async fn sign_in(&self, token: String) -> Result<DecisionsConnection, ApiError> {
        let address = self.address().ok_or_else(|| {
            refusal(
                ErrorCode::InvalidInput,
                "Set the service's address first, then sign in.",
            )
        })?;
        let pasted = token.trim();
        if pasted.is_empty() {
            return Err(invalid("token", "Paste the device token."));
        }
        if !pasted.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(invalid(
                "token",
                "That is not a device token: a token has no spaces or line breaks in it.",
            ));
        }
        let token = DeviceToken::new(pasted.to_owned());
        let me = self
            .hubs
            .who_is(&address, &token)
            .await
            .map_err(|error| match error {
                ClientError::Unauthorized => refusal(
                    ErrorCode::Unauthorized,
                    "The service did not accept that token. Make a new one and try again.",
                ),
                // Only a feed token is refused `whoAmI` itself.
                ClientError::Api(error) if error.code == ErrorCode::NotAllowed => {
                    invalid("token", MSG_FEED_TOKEN)
                }
                ClientError::Api(error) => error,
                ClientError::Unreachable(_) => refusal(ErrorCode::Unavailable, MSG_UNREACHABLE),
                ClientError::Failed(detail) => {
                    log::warn!("decisions: checking a token failed: {detail}");
                    refusal(
                        ErrorCode::Unavailable,
                        "The token could not be checked with the service. Try again.",
                    )
                }
            })?;
        match me.device.as_ref().map(|d| d.kind) {
            None | Some(DeviceKind::Person) => {}
            Some(DeviceKind::Agent) => {
                return Err(invalid(
                    "token",
                    "That token belongs to an agent's device, which can file decisions but never answer one. PR Status must hold a person's token: make one for this computer on the service's page.",
                ));
            }
            Some(DeviceKind::Feed) => return Err(invalid("token", MSG_FEED_TOKEN)),
        }
        if let Some(viewer) = self.viewer()
            && viewer != me.login
        {
            return Err(invalid(
                "token",
                format!(
                    "That token belongs to {}, but PR Status is signed in to GitHub as {viewer}. Use a token of your own.",
                    me.login
                ),
            ));
        }
        {
            let _io = self.token_io.lock().await;
            let keychain = Arc::clone(&self.keychain);
            let account = token_account(&address);
            let secret = pasted.to_owned();
            tokio::task::spawn_blocking(move || keychain.set(&account, &secret))
                .await
                .map_err(|e| AppError::Other(e.to_string()))
                .and_then(|kept| kept)
                .map_err(|error| {
                    refusal(
                        ErrorCode::Unavailable,
                        format!(
                            "The token could not be kept, so you are not signed in. {}",
                            sentence(&error.to_string())
                        ),
                    )
                })?;
            self.remember_token(&address, Some(token));
        }
        log::info!("decisions: signed in to the service as {}", me.login);
        Ok(self.settle().await)
    }

    /// Deletes this device's token. The device stays on the service's list
    /// until it is revoked there.
    pub async fn sign_out(&self) -> Result<DecisionsConnection, ApiError> {
        let Some(address) = self.address() else {
            return Ok(self.settle().await);
        };
        let deleted = {
            let _io = self.token_io.lock().await;
            let deleted = self.delete_token(&address).await;
            self.remember_token(&address, None);
            deleted
        };
        log::info!("decisions: signed out of the service");
        let connection = self.settle().await;
        match deleted {
            Ok(()) => Ok(connection),
            Err(error) => Err(refusal(
                ErrorCode::Unavailable,
                format!(
                    "Signed out, but the token could not be removed from the system keychain, so it will be back when PR Status restarts. {}",
                    sentence(&error)
                ),
            )),
        }
    }
}
