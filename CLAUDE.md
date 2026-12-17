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
local T3 Code (`NoLocalT3`), no decisions runner (`decisions/runner/` is not
compiled, and the permit an acting `t3` call needs has no value there) and
no `gh`. The UI's phone layout is keyed on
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
parallel, with a timeout. `cli::run` is the ONE function that starts the
`t3` command, and `cli::ALLOWED_SUBCOMMANDS` is everything it can be asked
for: `thread list` and `thread show` to read, `thread start` and
`thread send` to act. The CLI has no project list, so the project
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
error dialog.

Reading T3 Code is as it always was: the sync engine runs `thread list`
and nothing else, and T3 Code on another computer is only ever read.
Acting in T3 Code happens in exactly one place, the decisions runner
(`decisions/runner/`), and only like this:

- Only while the person has turned on "This computer carries out
  decisions" (`RunnerConfig::enabled`, off by default). With it off the
  runner does nothing at all.
- Only through `t3 thread start` and `t3 thread send`, on this computer's
  own T3 Code. `cli::run` refuses an acting subcommand without an
  `ActPermit`, and only the runner can make one, from settings that have
  the switch on (`runner/permit.rs`). Do not add another way to make one,
  and do not keep one: it is made right before each acting call.
- Never from tests, examples, scripts or by hand. A real `t3 thread start`
  or `t3 thread send` starts an agent thread and costs money. Everything
  that acts is behind `t3::actions::T3Actions` and runs on fakes; the gate
  itself is tested against a shell script that stands in for the command.
- Never on a phone, never on T3 Code on another computer, and nothing ever
  writes to T3 Code's files.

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
ignores them in a member's. The app depends on `decisions-core` and
`decisions-client` (and on `decisions-client`'s `testing` feature in its
tests only).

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
- **The schemas** (`schema.rs`): `schemas/decision.schema.json`,
  `schemas/grading.schema.json` and `schemas/filing.schema.json` are
  generated from the types and committed. A test fails when they differ;
  regenerate them with
  `cargo run -p decisions-core --example write_schemas`. The grading schema
  is what a grading agent is held to, so the doc comments on `GradingReport`
  and the types inside it are that agent's instructions: write them to the
  agent, and keep every field required. The filing schema is what an agent
  reads before it files (`decide schema filing`), so the doc comments on
  `NewDecision` and the types inside it are instructions too: every field
  has a description.
- **Agent devices** (`agent.rs`): a device is a person's own or an agent's
  (`DeviceKind`). `AGENT_ACCESS` is the one table of what a token of an
  agent's device may do with each call: file and describe, take work, and
  never answer, close, settle a draft, manage people or devices, or
  export. A call that is added must get a row; tests in core and in the
  register fail until it has one.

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
- **Every call begins with `caller.gate(<the endpoint's name>)`.** That is
  where a caller on an agent's device (`Caller::kind`) is refused what
  core's `agent::AGENT_ACCESS` denies. `update_decision` also calls
  `agent::check_changes`. The engine holds no list of its own: a new call
  gets its row in core's table and its arm in `engine/tests/agent.rs`,
  which walks every endpoint.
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
  commands, `config.rs` the `DECISIONS_*` settings. `device create --agent`
  makes the token the `decide` tool holds.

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
builds this binary and copies in the prebuilt Decisions web page: run
`npm run build:decisions-web` before `docker build`, from the top of the
repository.

- `deploy/` is how the decisions service runs: `deploy/local/` (launchd on one Mac) and `deploy/ec2/` (one EC2 instance). No real names, account ids, bucket names or secrets in it; use the placeholders already there (`decisions.example.org`, `EXAMPLE_BUCKET`, `CHANGE_ME`). Scripts use `set -euo pipefail` and must pass `shellcheck`; the local ones must run on macOS's bash 3.2.
- A change to the service's settings, port, paths or commands updates `deploy/` in the same pull request. The service is released with the app, under the same version: `release.yml` refuses a tag that does not match both. Publishing a release is the deploy. A Mac's `deploy/local/update.sh` installs the release's `decisions-service-<tag>-macos-arm64.tar.gz` (made by `deploy/package-service.sh`), and servers pull `ghcr.io/dashpay/decisions-service:stable`, which `decisions-service-image.yml` publishes when a release is published, or by hand on a release's tag. Releases are arm64 only (Apple silicon Macs, arm64 Linux, the `linux/arm64` image), and CI's Linux jobs run on an arm64 runner to match; do not add an Intel or x64 build without being asked. CI never holds a credential for a server. After changing `deploy/local/`, run `deploy/local/test-update.sh` by hand; CI does not.

## `decisions-client`

`crates/decisions-client` is the client side of the register, shared by
the app and by the `decide` tool so the two cannot drift apart. It owns:

- `client.rs`, `transport.rs`, `stream.rs`, `sse.rs`: the team's service
  over HTTP. `ServiceClient::call::<E>` is the one call, for every
  endpoint of `decisions_core::port` (the query string of a GET or DELETE,
  JSON otherwise), with the bearer token, a timeout, a bounded answer and
  no redirect followed. Failures are `ClientError`: the service's own
  `ApiError`, `Unauthorized`, `Unreachable` or `Failed`. `changes()` reads
  the change stream, resumes with `Last-Event-ID`, reconnects with backoff
  and ends when dropped.
- `address.rs`: the address rule. `https://` to any host; `http://` only
  to this computer, a `.local` name or a Tailscale address. It is a copy
  of the rule in `src-tauri/src/t3/remote/address.rs`, without the private
  LAN ranges.
- `local.rs`: `LocalRegister`, the restricted register on this computer:
  `decisions_register::Register` with `StoreKind::Local`, each call on a
  blocking thread. It acts as one login, on a device of one kind.
- `outbox.rs`: `Outbox`, a SQLite file of the filings the service could
  not be reached for. `flush` sends them oldest first.
- `hub/`: `Hub`, the one object the app and the tool use. It routes by id
  and visibility (`L-` and `restricted` to this computer, `D-` and `team`
  to the service; job, action and draft ids that start with `lj_`, `la_`,
  `li_` to this computer), merges lists from both stores (`hub/merge.rs`
  documents the cursor of a merged list), follows changes in both
  (`hub/changes.rs`), and moves a restricted decision to the team
  (`hub/team.rs`).
- `paths.rs`: where the files are (`decisions/` in the app's config
  folder: `local.sqlite3`, `outbox.sqlite3`, `settings.json`,
  `agent-token`) and how the address and the token are found
  (`DECISIONS_URL`, `DECISIONS_TOKEN`, then the files).
- `fake.rs`, `fixtures.rs`, `testing.rs` (tests, and the `testing`
  feature for the tests of crates that build on this one): a scripted
  transport, and the real service run in process behind the transport.

Rules that must not be broken:

- **The text of a restricted decision never reaches the service.** A
  filing goes where its visibility says, an `L-` id is only ever asked of
  this computer's register, and the one way out is `Hub::move_to_team`,
  which only a person's hub may run.
- **Nothing is sent before the address is checked**, and no redirect is
  followed: a token is never carried to an address the person did not
  give, or in the clear across a network.
- **This crate never reads the system keychain** and does not link
  `keyring`. The app keeps its own token there and hands it in. The tool's
  token comes from `DECISIONS_TOKEN` or the file `agent-token`, which is
  refused when its group or others can read it.
- **A token is never logged or printed.** `ServiceClient` and
  `HttpRequest` write their `Debug` forms by hand.
- **A filing is never dropped silently.** It leaves the outbox when the
  service accepted it, or refused it for good, and then the refusal is
  kept in the `refused` list. Every filing carries its idempotency key, so
  two programs flushing at once file it once.
- **Every rule about a decision is core's.** The merged "Needs me" is
  ordered by `ListOrder::compare`, which is core's `compare_ranked`. Do
  not write a second ordering here.
- **Every call the hub makes on a store goes through `Hub::send` or
  `Hub::here`** (the outbox sends its own filings). A hub opened as an
  agent's device is refused by both registers what core's table denies.
- The network is behind `transport::Transport`. Unit tests use the fake
  or the service in process and never open a socket; `tests/loopback.rs`
  runs the real transport against servers on this computer's loopback
  address only. Never call a real decisions service from a test.
- No `unwrap`, `expect` or `panic!` outside tests and the test support
  modules. It builds for the phone
  (`cargo check -p decisions-client --target aarch64-apple-ios-sim`),
  where the hub has no local register.

## `decide`

`crates/decide` is the command line tool, and MCP server, that agents use
to put a decision in the register instead of leaving it as prose. It is a
front on `decisions_client::Hub` and holds no rule about decisions.

- `cli.rs` is the command line, `app.rs` each command, `mcp.rs` the same
  commands as MCP tools on standard input and output (JSON-RPC 2.0,
  written by hand), `links.rs` how a link is written, `keys.rs` the key a
  filing is made with, `guide.rs` what an agent is told and a filing to
  copy, `output.rs` what is printed and the exit codes, `reach.rs` every
  call of the contract the tool makes.

Rules that must not be broken:

- **The tool cannot decide.** There is no command, no MCP tool and no
  code path for recording an outcome, confirming a plan, deferring,
  resuming, withdrawing, replacing, "not a decision", or settling an inbox
  draft, and none may be added. It opens the hub as an agent's device
  (`DeviceKind::Agent`), and `decide setup` refuses to store a token of a
  person's device. `reach::REACHES` lists every call it makes; a test runs
  every command and every tool and fails when the tool reaches a call that
  is not listed, or one core's table denies an agent.
- **Unsure means restricted.** `--team` and `--restricted` win; without
  them the filing's own `visibility` is used; a filing that does not say
  is restricted, which is `NewDecision`'s own default. Do not add a
  default that sends a filing to the team.
- **A retry files nothing new.** The key is worked out from the thread
  (`T3CODE_THREAD_ID`) and the question unless `--key` is given.
- **The token is read from standard input, the environment or its file,
  never from an argument**, and never printed.
- With `--json` every command prints exactly one JSON document on
  standard output, also for a failure (`{"error": {...}}`). The exit codes
  are in `output.rs` and in `decide --help`: keep the three in step with
  the README.
- A command and the MCP tool of the same name run the same function in
  `app.rs`. Add a command there first.
- `decide mcp` writes only protocol messages to standard output.
- `tests/binary.rs` runs the built program against the real service on a
  loopback port. Never point a test at a real decisions service.

## The Decisions backend (`src-tauri/src/decisions/`)

What the UI in `src/decisions/` reaches through its `decisions_*` commands.
The app holds no rule about a decision: every rule is core's, applied by
the register a decision lives in, and `decisions_client::Hub` routes each
call and merges the two registers.

- `commands.rs` and `api.rs`: one Tauri command per entry of
  `TAURI_CONTRACT` in `src/decisions/api.ts`, each a thin wrapper of the
  method of the same name. Arguments and results are core's types
  unchanged; a failure rejects with core's `ApiError` body, never an
  `AppError` string. A test compares the command list with the TypeScript
  table and with the handler list in `lib.rs`: add a command in all three.
  The four desktop-only commands answer `not_allowed` on a phone.
- `types.rs`: the types the UI defines itself (`ActionView`, `GoalsView`,
  `DecisionsConnection`, `RunnerSettings`, the `decisions-changed`
  payload). They mirror "Defined by the UI" in `src/decisions/types.ts`.
- `service.rs`: the connection. The address is in the config
  (`Config::decisions`, checked by `decisions-client`'s address rule). The
  device token is in the system keychain (`secrets.rs`; service
  `org.dash.prstatus`, account `decisions:<address>`), read once per run
  and after a sign-in, never in the config, an event or the log. A token is
  kept only after the service said, through `whoAmI`, that it is a
  person's device of the viewer's: a refused token, an agent's token and
  another person's token are kept nowhere. The hub is built from the
  address, the token, the viewer's GitHub login (the snapshot's viewer;
  without one every command answers `unavailable`) and, on a desktop only,
  the register in the decisions folder the `decide` tool shares. It is
  rebuilt when any of them changes. One task per hub turns its change feed
  into `decisions-changed`; it ends when the hub is replaced. A read of
  both registers answers this computer's part when the service is away,
  and the connection event says why.
- `goals.rs`: `build_goals`, a pure function from the open decisions, the
  snapshot and the epics' titles.
- `observe.rs`: after each snapshot, reports the state and head commit of
  the pull requests decisions link to. A linked pull request the snapshot
  does not hold is read from GitHub in ONE small query
  (`github/decisions.rs`), each at most every five minutes and never again
  once seen merged or closed. Watch the rate limit when touching it.
- `source.rs`: the seams (`AppSide`, `HubBuilder`, `DecisionsEvents`,
  `RunnerSide`), as `sync/source.rs` is for the engine.
- `runner/` (desktop only, off by default): takes grading jobs and the
  actions of confirmed answers and carries them out. `grading.rs` starts a
  grading thread with the brief in `grader_brief.md` and the grading schema,
  follows it and hands in its report; `actions.rs` sends messages, starts
  prepared threads (after the five-slot rule and the daily cap) and posts
  comments; `state.rs` is its state file (`decisions-runner.json` in the
  app's data folder). `grader_brief.md` is the instruction a model follows:
  write it to the grader, keep it read-only, and keep its score scales
  word for word as the schema has them (a test compares them).
  How a report is obtained: `t3 thread show` never prints what a thread
  handed in, so the runner first reads the finished thread's last message
  and uses the JSON object in it when that reads as a grading report and
  passes core's check against the decision. Otherwise it asks the thread
  ONCE to hand the report in again, through
  `t3 thread send --output-schema --wait` (`T3Actions::request_output`,
  run as a task of its own so that a pass never waits for it, and noted in
  the state file before it is sent so that a restart never asks twice).
  When that gives no report either, the job fails with a sentence saying
  so.

Rules that must not be broken:

- **Never log a token**, and never put one in the config or an event.
- **The runner is the only code that acts in T3 Code**, under the rules in
  the T3 Code section above. It also posts the comments of a confirmed
  plan, through `Engine::comment_as_user`: never send that mutation from
  tests, examples, scripts or by hand.
- **Nothing runs twice because of this computer.** An action that ran is
  noted in the state file before the register is told, and is reported,
  not run again. One that may have run although it looks failed (no clear
  answer from T3 Code or GitHub) is left alone until the person asks for
  a retry. A failed action or grading is tried three times in all.
- **Every step of the runner is one plain line in the log**: ids only,
  never a message, a prompt, a report or a token.
- **A phone keeps no register and writes no file for decisions.**
- Tests build the hub over the real service run in process
  (`decisions::testing::FakeHubs`, on `decisions-client`'s `testing`
  feature) and fake the rest. They never reach a real decisions service,
  GitHub or T3 Code.

## The Decisions area (`src/decisions/`)

- `types.ts` mirrors `crates/decisions-core` field for field. Types marked "Defined by the UI" have no core counterpart yet. Change core first.
- `api.ts` is the only file in the area that talks to a backend. It holds `DecisionsApi`, the Tauri command contract table (`TAURI_CONTRACT`, one `decisions_*` command per method, plus the `decisions-changed` event), the Tauri implementation, and the HTTP implementation for the web page (core's routes under `/api/v1` on the same origin, the cookie session, `EventSource` on the stream). `ROUTES` copies core's `api/routes.rs`; a test reads that file and fails when they differ. `backend.ts` chooses Tauri or the mock; `web/main.tsx` builds the HTTP backend.
- The mock (`mock/`) is the backend in a browser and in tests. Its `engine.ts` copies core's rules; only the mock may use it. The UI shows what the backend's `DecisionView` says and never works out importance, order, letters, next statuses or a plan's summary itself.
- State lives in `state/store.ts` (`useDecisions`); without a `DecisionsProvider` the hooks read an inert store, so screens and tests that do not wire the area in see nothing of it. Every edit passes the version the person was looking at; on `version_conflict` the store reads the decision again and keeps one sentence in `notices`.
- Navigation is `decisionScreen` in the app store (`nav.ts`); the web page mirrors it into the hash (`#/needs-me`, `#/d/D-12`, `#/log`, `#/inbox`).
- Pull request lists: `lib/prLinks.ts` builds the index of open decisions per pull request; the app store puts the viewer's into the snapshot. It is a no-op without decisions.
- `L-` ids and `visibility: "restricted"` are "Only on this Mac": never offered for sharing, except "Move to the team register" on the desktop.
- On a phone, hide whatever acts in T3 Code or needs the desktop: the runner switch, the box to ask the grader, "Only on this Mac", moving to the team.
- "Ask the grader" (`components/Questions.tsx`) is read from the history: a comment whose `detail.kind` is `question` or `reply` (core's `CommentKind`). The runner sends the question to the grading's thread and then records it; the grader replies with `decide comment <id> --reply -`. A register refuses a `question` from an agent's tool, and `decide` has no way to post one. The history shows one line for each and keeps their text in the panel.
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
cargo test -p decisions-client -p decide                # the client library and the decide tool
cargo check -p decisions-client --target aarch64-apple-ios-sim   # the client, for the phone
cargo run -p decide -- guide                            # the decide tool (see the README)
```

Run `cargo` at the top of the repository: it is one Cargo workspace, and the
build folder is `target/` there.

In a browser, `?snapshot=<url>` loads a captured snapshot instead of the mock
data (see the README).

## Conventions

- Rust: no `unwrap`/`expect` outside tests; return `AppResult<T>` (the
  `decisions_*` commands return core's `ApiError` instead). Network
  code never runs in tests; parse functions are pure and tested on fixtures in
  `src-tauri/tests/fixtures/`. Never log a token.
- UI: plain CSS using the tokens, one `.css` file beside the component that
  owns it. No colour, radius or font literals outside `tokens.css`. Status is
  never shown by colour alone: every state has a text label.
- User-facing text is sentence case, plain, and names the thing ("Add
  project", not "Submit").
- Tests sit beside the code: `foo.test.ts(x)` in the UI, `#[cfg(test)]` in Rust.
