# PR Status

A desktop app (macOS and Linux) that shows the pull requests you care about:
your own open PRs in the projects you track, plus PRs you follow. For each it
shows the review bot's verdict, the time until its review finishes, human
reviewers, and CI.

Stack: Tauri 2. Rust backend in `src-tauri/`, React 19 + TypeScript UI in `src/`.

## How data flows

```
GitHub GraphQL ──> github::GitHubClient ──┐
                                          ├──> merge::build_snapshot ──> model::Snapshot ──> UI
review feed JSON ─> feed::FeedClient ─────┘         (pure)              (event "snapshot")
```

- `src-tauri/src/model.rs` and `src/types.ts` are the same contract in two
  languages; change them together. JSON is camelCase; timestamps are RFC 3339 UTC strings.
- `src-tauri/src/github/types.rs` is the hand-off from the GitHub client to `merge`.
- `src/api.ts` is the only file that talks to the backend. In a plain browser
  and in tests it is a mock (`src/mock/`), so the UI runs without the backend.
- `src/state/store.ts` holds app state; components read it with `useApp(selector)`.
- `src/lib/select.ts` decides which PRs belong to Mine / Following / Needs me.
- `src/styles/tokens.css` and `base.css` hold every colour and the shared
  primitives (`.pill`, `.ci`, `.meter`, `.kbd`, `.seg`, `.btn`, `.input`).

The engine in `sync/` owns all state and talks to the outside world through
the traits in `sync/source.rs`, so its tests run on fakes and a paused clock.
It publishes nothing until the first GitHub attempt has finished, and it never
saves over a config file it could not read.

The review bot is the GitHub user `thepastaclaw`. Its verdict is the check run
named `PastaClaw review` on each PR head commit; live progress and queue
position come from its public feed (`feed::FEED_URL`), which has no stability
promise and must be parsed tolerantly. A finished check run newer than the
feed beats the feed; a feed older than 30 minutes is not used for live state.

The commit status named `PR Hygiene` is a workflow gate, not CI. It is left
out of the CI state and shown as the PR's "next step" (`merge/next_step.rs`).
GitHub App reviewers (GraphQL type `Bot`) are not listed as human reviewers.

GitHub token: `github/token.rs` finds it, in this order: `GH_TOKEN` /
`GITHUB_TOKEN`, the app's own sign-in, then `gh auth token` (desktop only).
`Snapshot::github_auth` says which. The app's own sign-in
(`github_auth/`) is GitHub's OAuth device flow: `device.rs` builds the
requests and parses the answers (pure), `flow.rs` polls until the user
approves at github.com, `store.rs` keeps the token in the system keychain
(`secrets.rs`; service `org.dash.prstatus`, account `github`), read once
per run, never in the config. A token is kept only when it carries the
`repo` scope and GitHub accepts it. The client ID (`device::CLIENT_ID`, or
`PR_STATUS_GITHUB_CLIENT_ID` at build time) is public; without one the
sign-in is not offered (`AppInfo::github_sign_in`). Never run the device
flow against GitHub from tests, examples or scripts, and never touch the
real keychain there: it is exercised on fakes only.

Phone build: the same crate and UI are built for iOS (Tauri sets
`cfg(mobile)`). `platform.rs` and the `app_info` command tell the UI what
the build is (`AppInfo`). On a phone no process is ever started: there is
no `run/` (its commands, state and the dialog plugin are desktop only), no
local T3 Code (`NoLocalT3`) and no `gh`. The UI's phone layout is keyed on
`appInfo.platform`, which sets `data-layout="phone"` on `<html>`
(`lib/layout.ts`), never on window width: a top bar, bottom tabs for the
three main views, the sidebar as a drawer, PR cards instead of table rows
(`table/PrCard`), the detail as a full screen (`table/PhoneDetail`), and
dialogs, menus and the palette as sheets. Phone styles live under
`:root[data-layout="phone"]` beside each component; the desktop render path
must not change. Running example apps is keyed on `appInfo.canRun`, not on
the layout.

Squash merge: `merge/readiness.rs` is the one place that decides whether a PR
can be merged (every review thread resolved, and GitHub would allow it). It
also owns `has_conflicts` (mergeable CONFLICTING or state DIRTY), which feeds
both its "Merge conflicts" rule and `PullRequest::has_conflicts`, the row's
conflict icon; the flag is set whatever rule comes first. The
`squash_merge` command never trusts the snapshot or the UI: it fetches a fresh
check, refuses if the head moved or the PR is not ready, and only then calls
the mutation. Never run that mutation against GitHub from tests, examples or
scripts; it is exercised on fakes only.

Self-review: the gate's controller (dashpay/stale_prs_are_bad) accepts a
comment that is exactly `/self-reviewed <40-hex head sha>` from the PR's author
or an assignee. `merge/self_review.rs` is the one place that decides whether it
is offered (`SelfReviewState`) and builds that comment. `post_self_review`
works like `squash_merge`: a fresh check, refuse if the head moved or the
viewer does not hold the PR, only then the `addComment` mutation. It is the
user's own statement: never send that mutation to GitHub from tests, examples,
scripts or by hand; it is exercised on fakes only.

Findings cover only the LAST review round of each of two reviewers, the
review bot and CodeRabbit (`github/rounds.rs` picks the rounds:
for the bot, the threads its last full review opened plus the earlier ones
that review links to; for CodeRabbit, the threads its last review opened).
Severity and status are parsed from each thread's first comment
(`github/finding.rs`, `github/coderabbit.rs`: Critical and Major count as
blockers, Minor as suggestions) and counted in `merge/findings.rs`. A
finding that still stands in a thread resolved on GitHub is "not agreed"
only when its reviewer's last round was on the PR's current head; when that
round was on an older commit it is "awaiting" (the author pushed a fix and
resolved the thread, and the reviewer has not re-checked it yet). The row's
"round N" (`PullRequest::rounds`) is how many reviews the bot has posted on
the PR: its reviews whose body carries the round marker (`rounds::is_post`),
not its thread replies or "CI failed after approval" follow-ups. It is
counted in the same follow-up: from the window of latest bot reviews when
that holds them all, else counted on from the cached count, else (first read
or a gap) by reading all the bot's reviews once, page by page. The feed's
`rounds` section is not used. Comment bodies are
expensive to query, so the page queries stay cheap (thread ids and resolved
flags only) and a follow-up query fetches bodies only for PRs that changed or
whose cached copy is five minutes old (`github/finding_cache.rs`). Watch the
rate-limit cost when touching these queries: `examples/findings_cost.rs`.

Traits (`github/traits.rs`): a workflow in dashpay/platform comments on a PR
that changes the described GroveDB structure or a system contract's schemas.
Only comments by the Bot `github-actions` that start with the workflow's
marker count, and a viewer link is kept only when it is on
`dashpay.github.io` under that trait's viewer path, because the app opens it.
Comments are read in the same cached follow-up as findings.

Tracked contributors (`Config::contributors`): the snapshot also carries
their open PRs in the tracked projects. They ride on the viewer's own search
(`github/search.rs` builds it: repeated `author:` qualifiers are ORed, split
across searches when the string gets long), so tracking adds no query per
person. Such a PR has `is_mine` and `is_followed` false; the UI shows it only
in that person's view (`View` kind `contributor`, matched by author) and the
project lists keep to `isListed` PRs (`lib/select.ts`). If the capped combined
search is truncated, the viewer's PRs are fetched again on their own.

Stacked PRs: `merge/stack.rs` sets `PullRequest::stacked_on`, the PR in the
same project whose head branch (not from a fork, per `isCrossRepository`) is
this PR's base branch, among the PRs in the snapshot. No parent when the head
branch is ambiguous, when the branch is the base of more than three PRs (a
shared branch, such as a release PR's head), or in a cycle. The UI
(`lib/stack.ts`, applied in `lib/group.ts`) puts each stacked PR right after
its parent within the same rendered list, with a ↳ and one indent step per
level; a parent outside that list leaves the child at its own place.

List filters, all in the UI and all remembered between runs: a drafts switch,
a "created recently" switch (when on, only PRs created in the last 72 hours)
and milestones (`lib/milestones.ts`), all as chips above the list, and
per-project areas (`lib/areas.ts`, checkboxes in the sidebar; an area is the
scope in the PR title, as in `fix(sdk): ...`). `lib/filters.ts` combines them
with the text filter, checking drafts, then age, then milestone, then area,
and counts each hidden PR once. Sidebar counts are totals and ignore the filters.

`t3/` finds the T3 Code threads tied to a PR through T3 Code's own CLI,
`t3 thread list --json --project <dir>` (`t3/cli.rs`, located through
`PR_STATUS_T3_CLI`, `$T3CODE_HOME/bin/t3` or `~/.t3/bin/t3`, never PATH),
run for each T3 project whose git origin is a tracked or followed repo, in
parallel, with a timeout. The CLI has no project list, so the project
directories still come from one read-only query of T3 Code's SQLite database
(`t3/projects.rs`, cached for five minutes; `run/` uses it too). A thread is
working, waiting (its turn ended while it waits on something it started,
usually a watch on the PR) or idle. The CLI does not list delegated child
threads, and a sub-agent is no thread at all, so a waiting thread whose
`pendingBackgroundTasks` holds a `subagent` entry (either kind) counts as
working (`t3/parse.rs`); unfinished commands and watches do not.

T3 Code on another computer (`t3/remote/`, `Config::t3_remote_url`,
`Snapshot::t3_remote`): PR Status signs in to that T3 Code's server as an
MCP client (OAuth with PKCE, a one-shot `127.0.0.1` redirect listener, the
user approves in their browser) and keeps the token only when its scope is
exactly `orchestration:read`. The token lasts 30 days with no refresh and
lives in the system keychain (`keyring`; service `org.dash.prstatus`,
account `t3-remote:<address>`), read once per run, never in the config.
Each sync it lists every unsettled thread with `t3_thread_list`
(`allProjects`, `includeSubagents`), at most 20 pages of 100 and 15 s;
those links carry the computer's label as `environment`. Every endpoint
must be on the host the user entered, and no redirect is followed. Only the
messages in `mcp::ALLOWED_CALLS` can ever be sent (`initialize`,
`notifications/initialized`, and the read-only tools `t3_thread_list` and
`t3_environment_read`). Never sign in to, register with, or call tools on a
real T3 Code server from tests, examples or scripts: it is exercised on
fakes only (`t3/remote/fake.rs`).

Neither format is ours: any surprise means "unavailable" (for the other
computer, a state and one plain sentence in its sidebar line), never an
error dialog. The only `t3` command the app may run is
`thread list`, and nothing may ever write to T3 Code's files or act in a
T3 Code server.

`run/` builds a pull request's code and opens the project's iOS or Android
example app on a simulator or emulator. It is separate from the sync engine:
the commands look the PR up in the engine's snapshot and hand the runner plain
facts. Recipes are data (`run/recipes.rs`; dashpay/platform is the only entry).
The code comes either from one of the user's worktrees on the PR's branch,
built in place with no git writes at all, or from the PR head in the app's own
checkout (a detached worktree of the user's clone under the app cache dir,
one per project). The only git writes ever made in the user's clone are
`worktree add` for that path. A job runs one step at a time, each command in
its own process group so cancel stops the whole tree; `run_start` re-validates
everything itself. The runner talks to the outside through the traits in
`run/host.rs` and `run/source.rs`, so its tests use fakes; real builds are
only ever started by the user or by `examples/run_smoke.rs`, and never on a
device that holds the user's own data. The step a cancelled job was in goes
back to `pending` with its start time kept; the UI shows that as "Stopped".

## Workspace and `decisions-core`

The repository is one Cargo workspace (the root `Cargo.toml`): the app's
crate in `src-tauri/`, and every crate under `crates/`, which the `crates/*`
glob picks up. There is one `Cargo.lock` and one build folder, `target/`,
both at the top. Release profiles are in the root manifest, because Cargo
ignores them in a member's. The app does not depend on any crate under
`crates/` yet.

`crates/decisions-core` is the shared contract of the decisions register: a
record of the decisions that only a person can take, which a web service, a
command line tool for agents and this app will all build on. Whatever the
three have in common is defined there, once, so they cannot drift apart. It
owns:

- **The record**: `Decision` and its options, links, outcome and latest
  grading (`decision.rs`, `link.rs`, `outcome.rs`, `filing.rs`), and the
  checked ids (`ids.rs`). `D-<number>` is a decision in the team's service,
  `L-<number>` one in a restricted store on one computer; a restricted
  decision never gets a `D-` id and never produces a comment.
- **The status rules**: `status::check_transition` is the one table of
  moves, `Decision::check_move` adds who may make each (only the decider
  records an outcome), and `edit.rs` holds every way a stored decision
  changes. A store changes a decision only through those.
- **Importance and order** (`importance.rs`): what a decision holds up,
  counted through the decisions that wait on it; the level that follows; and
  the order of "Needs me".
- **Grading** (`grading.rs`): the report a grading agent returns, the letter
  (always worked out from the six scores, never stored), the effort (high or
  xhigh, nothing above), when a grading is out of date, and the grader's
  view of a decision, which leaves out the author's pick.
- **What runs after an answer** (`action.rs`, `job.rs`, `claim.rs`): the
  plan with its one-line preview, the wording of every message, and how a
  computer takes an action or a grading job and gives it up.
- **The API types** (`api/`, `port.rs`): the body of every request and
  answer, the paths under `/api/v1`, the one error body with its fixed
  codes, and each call described as a type (`port::Endpoint`).
- **The schemas** (`schema.rs`): `schemas/decision.schema.json` and
  `schemas/grading.schema.json` are generated from the types and committed.
  A test fails when they differ; regenerate them with
  `cargo run -p decisions-core --example write_schemas`. The grading schema
  is what a grading agent is held to, so the doc comments on `GradingReport`
  and the types inside it are that agent's instructions: write them to the
  agent, and keep every field required.

Rules for that crate: no I/O, no network, no async and no clock (the current
time is always a parameter), so it builds for every target the app builds
for. Its errors are its own typed ones, not `AppResult`. Keep its
dependencies to the short list in its manifest. Its JSON is pinned by
`crates/decisions-core/tests/fixtures/`: change those files only together
with the types, and on purpose.

## `decisions-register`

`crates/decisions-register` is the engine of the decisions register: every
call of `decisions_core::port`, over one SQLite file, with no HTTP in it.
Two things use it and so behave the same: the team's web service (ids
`D-<number>`), and a person's own computer for restricted decisions that
never leave it (ids `L-<number>`), where a command line tool and the app
call it directly. One engine, two transports.

- `store.rs` opens the file (`SqliteStore`): write-ahead logging (opening is
  refused when it cannot be turned on, as on a network file system), foreign
  keys, a busy timeout, and the tables. `MIGRATIONS` holds one entry per
  schema version; a released entry is never edited, a change is a new entry
  at the end. A file notes which kind of register it is and never opens as
  the other kind.
- `rows.rs` reads and writes each table and knows no rule. A decision is
  one row: its record as JSON, the columns lists filter and order by, and
  its text in the search table (SQLite FTS5).
- `engine/` is the `Register`: one public method per call, each taking the
  `Caller`, the ids from the path, the request and the current time. A call
  that changes decisions is one transaction (`Register::write`): it loads
  every decision, asks core, stores what core allowed, appends events, and
  only after the commit sends the changes to subscribers.
- `secret.rs` makes device tokens and random ids and hashes them.

Rules that must not be broken:

- **Every rule about a decision is core's.** The engine changes a decision
  only through `decisions_core::edit` and the claim functions of actions and
  jobs, and never decides by itself who may do what. Do not copy a rule
  here: call it.
- **No clock, no HTTP, no async runtime.** The current time is a parameter
  of every call, so tests run on a fixed clock.
- **Each kind of decision stays in its store.** A team register refuses a
  restricted filing, and a restricted draft too, so the text of a
  restricted decision never reaches the service. A local register refuses
  team ones.
- **Events are only ever added.** Every change gets the next number in the
  `events` table; the change stream and paging read from it. A change to a
  decision by a person raises its version; what a machine observes (a pull
  request's state, the level the rules give) does not.
- **Never more than one unfinished grading job per decision**
  (`Ctx::ensure_job`).
- **Secrets are never stored.** A device token, a session id and a sign-in
  id are kept only as their SHA-256 and compared in constant time. The
  token is returned once, by `create_device`. `export` holds no hash.
- No `unwrap`, `expect` or `panic!` outside tests. Its errors are the
  contract's `ApiError` for calls and `StoreError` for opening the file.
- Its tests run against the in-memory store with the fixed clock in
  `testing.rs`. They never touch the network.

## `decisions-service`

`crates/decisions-service` is the team's register as a small web service
(axum), and the operator's command line for its database file. It adds a
transport around the engine and holds no rule about decisions.

- `routes.rs` mounts the calls. Each line of its table names an endpoint
  type from `decisions_core::port` and the engine method that answers it;
  the path, the method and the request and response types come from the
  endpoint. A test compares what is mounted with `port::ENDPOINTS`, so a
  call added to the contract fails there until it is mounted.
- `app.rs` holds the state, decides who is calling (`AppState::authenticate`)
  and writes a refusal as the contract's error body. Engine calls run on a
  blocking thread (`AppState::run`).
- `stream.rs` is the change stream as server-sent events: replay from the
  file after the reader's last number, then changes as they happen.
- `auth.rs` and `github.rs` are "Sign in with GitHub" for browsers, off
  until configured. `limit.rs` is the rate limits, `site.rs` the optional
  static page, `operator.rs` the `person`, `device`, `export` and `backup`
  commands, `config.rs` the `DECISIONS_*` settings.

Rules that must not be broken:

- **Nothing is public.** Only the health call and the sign-in routes answer
  without a sign-in. Every other request under `/api`, whether or not it is
  a call and whether or not the thing exists, gets the same 401 body. Who
  is calling is decided before anything else is read.
- **A browser session that changes something must come from the service's
  own page**: its `Origin` has to equal the configured public origin. A
  device token needs no `Origin`.
- **No repository credential, and nothing is written to GitHub.** The
  sign-in App has no permissions; the service reads the login once and
  revokes the token at once. Only a login on the register's own list gets a
  session; anyone else gets a plain "not on the list" page.
- **It never talks to T3 Code.** Only a person's own computer does.
- **It never calls GitHub in tests.** GitHub is behind the `SignInApi`
  trait and tests use the fake in `tests/common`. The real client is tested
  against a stand-in on a loopback port.
- **Never log a secret**: no `Authorization` or `Cookie` header, token,
  session id, sign-in code, state, verifier or the client secret, and never
  a query string. `tests/logs.rs` captures the log through sign-ins and
  token calls and fails when one appears; add new paths to it.
- The service listens on the loopback address unless told otherwise.

Docker is not needed to work on it. `crates/decisions-service/Dockerfile`
builds only this binary; build it from the top of the repository.

## The Decisions area (`src/decisions/`)

- `types.ts` mirrors `crates/decisions-core` field for field. Types marked "Defined by the UI" have no core counterpart yet. Change core first.
- `api.ts` is the only file in the area that talks to a backend. It holds `DecisionsApi`, the Tauri command contract table (`TAURI_CONTRACT`, one `decisions_*` command per method, plus the `decisions-changed` event), the Tauri implementation, and the HTTP implementation for the web page (core's routes under `/api/v1` on the same origin, the cookie session, `EventSource` on the stream). `ROUTES` copies core's `api/routes.rs`; a test reads that file and fails when they differ. `backend.ts` chooses Tauri or the mock; `web/main.tsx` builds the HTTP backend.
- The mock (`mock/`) is the backend in a browser and in tests. Its `engine.ts` copies core's rules; only the mock may use it. The UI shows what the backend's `DecisionView` says and never works out importance, order, letters, next statuses or a plan's summary itself.
- State lives in `state/store.ts` (`useDecisions`); without a `DecisionsProvider` the hooks read an inert store, so screens and tests that do not wire the area in see nothing of it. Every edit passes the version the person was looking at; on `version_conflict` the store reads the decision again and keeps one sentence in `notices`.
- Navigation is `decisionScreen` in the app store (`nav.ts`); the web page mirrors it into the hash (`#/needs-me`, `#/d/D-12`, `#/log`, `#/inbox`).
- Pull request lists: `lib/prLinks.ts` builds the index of open decisions per pull request; the app store puts the viewer's into the snapshot. It is a no-op without decisions.
- `L-` ids and `visibility: "restricted"` are "Only on this Mac": never offered for sharing, except "Move to the team register" on the desktop.
- On a phone, hide whatever acts in T3 Code or needs the desktop: the runner switch, follow-up, "Only on this Mac", moving to the team.
- The screens and dialogs are loaded lazily from `App.tsx`; keep the main chunk under 500 kB.
- Same UI rules as the rest: tokens only, one `.css` per component, every state in words, sentence case, tests beside the code.

## Commands

```
npm run typecheck        # tsc
npm test                 # vitest, UI unit tests
npm run dev              # UI alone in a browser on :1420, mock data
npm run tauri dev        # the real app
cargo test --workspace                                   # every Rust crate; -p <crate> for one
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
cargo clippy -p pr-status-viewer --target aarch64-apple-ios-sim -- -D warnings   # the phone build
npx tauri ios build --debug --target aarch64-sim   # the iPhone app, for the simulator
cargo run -p pr-status-viewer --example snapshot_dump -- owner/name   # one real sync, printed as JSON
cargo run -p pr-status-viewer --example run_smoke -- 'owner/name#N' --list   # what could be run for a PR (read-only)
cargo run -p decisions-core --example write_schemas     # regenerate schemas/*.schema.json
cargo test -p decisions-register -p decisions-service   # the register's engine and its web service
cargo run -p decisions-service -- serve                 # the decisions service on 127.0.0.1:8787 (see the README)
```

Run `cargo` at the top of the repository: it is one Cargo workspace, and the
build folder is `target/` there.

In a browser, `?snapshot=<url>` loads a captured snapshot instead of the mock
data (see the README).

## Conventions

- Rust: no `unwrap`/`expect` outside tests; return `AppResult<T>`. Network
  code never runs in tests; parse functions are pure and tested on fixtures in
  `src-tauri/tests/fixtures/`. Never log a token.
- UI: plain CSS using the tokens, one `.css` file beside the component that
  owns it. No colour, radius or font literals outside `tokens.css`. Status is
  never shown by colour alone: every state has a text label.
- User-facing text is sentence case, plain, and names the thing ("Add
  project", not "Submit").
- Tests sit beside the code: `foo.test.ts(x)` in the UI, `#[cfg(test)]` in Rust.
