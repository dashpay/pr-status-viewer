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
`repo` scope and GitHub accepts it. That is the only scope the sign-in asks
for. GitHub refuses a whole query that names teams (`Team.slug`) to a token
without `read:org`, so `GitHubClient::query` then asks again without
`TEAM_NAMES`, remembers it for that token, and such a reviewer is "a team". The client ID (`device::CLIENT_ID`, or
`PR_STATUS_GITHUB_CLIENT_ID` at build time) is public; without one the
sign-in is not offered (`AppInfo::github_sign_in`). `release.yml` builds
the bundles with the repository's Actions variable of that name and warns
when it is not set, so a release offers the sign-in and nobody needs the
GitHub CLI for it. Never run the device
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

The Xcode project is `src-tauri/gen/apple/`, made from its `project.yml` with
`xcodegen generate`. Its `Info.plist` must declare a scene
(`UIApplicationSceneManifest`): without it iOS reports the portrait safe areas
in landscape. `tauri ios build` writes the app's version into the plist, so
the committed plist and `project.yml` hold the same version as
`tauri.conf.json` (a test in `platform.rs`). The Apple team is never
committed: it is passed as `APPLE_DEVELOPMENT_TEAM`, and the build writes it
into `project.pbxproj`, so check that file out again after a signed build.
Swift the app needs is a package under `src-tauri/ios/`, built and linked by
`build.rs`, so regenerating the Xcode project never drops it.

Squash merge: `merge/readiness.rs` is the one place that decides whether a PR
can be merged: the review bot holds no blocker or suggestion of its last round
(standing or disputed, in an unresolved thread), and nothing makes a merge
impossible (no write access, a draft, conflicts, a merge queue). CI, branch
rules (GitHub's BLOCKED and BEHIND), other people's threads and a merge state
GitHub has not worked out never stop it: they are `MergeCheck::warnings` in the
confirmation, and GitHub has the last word. Do not make CI a condition again.
It also owns `has_conflicts` (mergeable CONFLICTING or state DIRTY), which feeds
both its "Merge conflicts" rule and `PullRequest::has_conflicts`, the row's
conflict icon; the flag is set whatever rule comes first. The
`squash_merge` command never trusts the snapshot or the UI: it fetches a fresh
check (with the findings read afresh, not from the cache, when a thread is
unresolved; a failed read refuses), refuses if the head moved or the PR is not
ready, and only then calls the mutation. Never run that mutation against
GitHub from tests, examples or scripts; it is exercised on fakes only.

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

Self-hosted runners (`github/runners/`, `sync/runners.rs`,
`Snapshot::runners`): read over GitHub's REST API, GET only by
construction (`rest.rs`: one `RestGet::get`, addresses only from `RestPath`:
a project's runs, a run's jobs, `/users/{login}`,
`/orgs/{org}/actions/runners`). Never call another Actions endpoint. Everyone
gets what the jobs of the tracked projects' queued and in-progress runs show.
An organization's own runner list needs `admin:org`: the app never asks for
that scope and no text in the app says to get it. It asks for the list only
when the token's `X-OAuth-Scopes` has the scope, or when the token does not say
its scopes; a refusal is `RunnerList::Unavailable`, a normal state, asked again
after an hour. Runner groups, labels and hosts change: never write one into the
code. Whether a job is for a self-hosted runner is `is_self_hosted`: the group
of the runner that took it (GitHub's own is "GitHub Actions"), and for a job
that waits, what jobs with the same labels ran on, because GitHub's own runners
can have any label. A read makes at most `MAX_CALLS` (40) requests, one after
the other, with `If-None-Match` (a 304 is free), the runs never read or read
longest ago first; it stops when less than a fifth of the hour's requests is
left. `RunnerBook` (`book.rs`, pure) adds reads up: the last good jobs of a
project that failed, the queues, the typical wait and the machines (24 hours,
in memory). A machine without a job is unknown, never idle or offline. The
engine reads in a loop of its own, every five minutes and when asked (at most
every 15 s), and it never holds up the PR sync or touches its health. When the
person asks and `gh`'s list was unavailable, `gh` is asked for its token again,
and the client is replaced only when the token is another one. The UI shows
queues, machines and their order as sent. Cost: `examples/runners_dump.rs`.

Tracked contributors (`Config::contributors`): the snapshot also carries
their open PRs in the tracked projects. They ride on the viewer's own search
(`github/search.rs` builds it: repeated `author:` qualifiers are ORed, split
across searches when the string gets long), so tracking adds no query per
person. Such a PR has `is_mine` and `is_followed` false; the UI shows it only
in that person's view (`View` kind `contributor`, matched by author) and in
"All" (kind `all`: every PR in the snapshot, so not untracked people's), and the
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

Base branch: `PullRequest::default_branch` is the default branch of the
repository the PR merges into (`baseRepository.defaultBranchRef` in
`PrFields`; a plain object, so no extra query cost). A PR whose base is any
other branch (feature, release, or the PR it is stacked on) is a little
greyed out (`--quiet-row`, contents only, full again when open) and says
"into <branch>" on its second line (`lib/base.ts`); unknown means not greyed.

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
user approves in their browser and picks the access level there; on an iPhone
in a sign-in sheet inside the app, `sign_in_sheet.rs` with its Swift in
`ios/sign-in-sheet`, because iOS pauses the app while Safari is in front) and keeps
the token only when its scope is exactly `orchestration:read` (Read-only),
or exactly that with `orchestration:operate` (T3 Code's levels Supervised,
Auto-accept edits and Auto: PR Status may then start a thread there, and
the level is the most such a thread may do). `oauth::access_of` is the one
place that decides; Full access, which adds `settings:write` and
`source-control:write`, is never kept, and a phone keeps Read-only alone
(`oauth::refusal_of`). `T3Remote::can_start` says which the sign-in is.
The token lasts 30 days with no refresh and
lives in the system keychain (`keyring`; service `org.dash.prstatus`,
account `t3-remote:<address>`), read once per run, never in the config.
Each sync it lists every unsettled thread with `t3_thread_list`
(`allProjects`, `includeSubagents`), at most 20 pages of 100 and 15 s;
those links carry the computer's label as `environment`. Every endpoint
must be on the host the user entered, and no redirect is followed. Only the
messages in `mcp::ALLOWED_CALLS` can be sent without a permit (`initialize`,
`notifications/initialized`, and the read-only tools `t3_thread_list`,
`t3_environment_read` and `t3_project_list`). One message acts,
`t3_thread_launch` (`mcp::ACTING_CALLS`), and only `mcp::acting_message`
can write it, with the decisions runner's `ActPermit` (see "Acting in T3
Code" below); `t3/remote/act.rs` is the one caller, for "Task an agent".
Never sign in to, register with, or call tools on a real T3 Code server
from tests, examples or scripts, and never start a thread in one: it is
exercised on fakes only (`t3/remote/fake.rs`).

Neither format is ours: any surprise means "unavailable" (for the other
computer, a state and one plain sentence in its sidebar line), never an
error dialog.

Google Meet (`google/`, desktop only, `#[cfg(not(mobile))]`): PR Status
signs a person in to Google (OAuth for an installed app, PKCE, the same
one-shot `127.0.0.1` listener as the T3 Code remote sign-in) and reads the
transcripts and Gemini notes of meetings they organize, for the runner to
draft from. Everything the app does with Google is behind the `GoogleMeet`
trait; `GoogleClient` is the real one. The refresh token, the granted
scopes and the email are one keychain item (service `org.dash.prstatus`,
account `google`), read once per run, never in the config; the access
token is in memory only. A sign-in is kept only when
`meetings.space.readonly` was granted; `drive.meet.readonly` is optional
and only ever used for the notes document. Every request goes over https
to Google's own hosts (`google::net` refuses any other before sending),
follows no redirect, and logs counts only, never a title, a meeting's
text, a URL with a query or a token. Which meetings are read is the
person's choice in Settings (`RunnerConfig::google_reading`: every meeting
they organize, or chosen series by meeting code), from the time they made
it (a choice that grows reaches back at most
`runner::google::GROWN_CHOICE_REACHES_BACK`, so a meeting already waiting
for its files is not lost), and nothing at all while "Draft from meetings
on this computer" is off. A conference read is remembered by its record
id in the runner's state file (`GoogleNote::seen`, ids and times only),
and so is the record of every meeting in the queue, so none is read
twice. The OAuth client is the team's, and the team's decisions service
hands it out: the operator sets it there once (`DECISIONS_GOOGLE_CLIENT_ID`,
`DECISIONS_GOOGLE_CLIENT_SECRET_FILE`), and the runner asks for it
(`readGoogleClient`, `Hub::google_client`, `Runner::ask_team_google`) at
most every `runner::google::TEAM_CLIENT_EVERY`, when Settings shows Google
Meet, on a pass that reads meetings, and at once when the person presses
"Sign in with Google". What the service handed out is kept in memory only
(`TeamGoogle`): never in the config, the state file or the log. A service
that cannot answer just now (`decisions_client::can_wait`, and nothing
else) changes nothing, for `TEAM_CLIENT_KEPT_FOR` (a day) at most; one
that refuses, that answers with something that is not the contract's or
could not be a client (`GoogleClient::is_well_formed`, checked here as
the service checks its setting), that this computer is not signed in to,
or that has none, leaves none, and Settings says which in one sentence.
Settings waits for the asking `decisions::api::GOOGLE_REFRESH_WAIT` at
most; the asking goes on by itself. What was handed out belongs to one
connection (the service's address and the viewer's login): signing out of the
service, or another viewer or address, drops it at the next look, without
asking and without waiting for an asking that is still out. Askings are
one at a time (`team_google_gate`), so a late answer never replaces a
newer one, and an answer to an asking from before the connection changed
is not taken (`TeamGoogle::take`). A sign-in that is still kept while
there is no client (`GoogleMeet::keeps_sign_in`, from memory only, so it
never reads the keychain itself: Settings awaits `GoogleMeet::read_kept`
first, off the async threads; `GoogleMeetStatus::sign_in_kept`) can
always be ended: "Sign out of Google" needs no client and does not ask
the service first. Signing out deletes the keychain item first and
revokes at Google only once it is gone, so a sign-in that could not be
deleted is still a whole one. The config can name
a client of its own
(`googleClientId` and `googleClientSecret` under `decisions.runner`,
`OAuthApp::from_config`), which is then used in its place and is only for
trying one: do not make it the way a team gets its client again. Nothing
is built in. The runner hands the client to the Google client each time
it uses it (`GoogleMeet::use_app`), and without one the sign-in is not
offered. Its secret is never logged. Never run the Google sign-in, call Google, or touch the
real keychain from tests, examples or scripts: it is exercised on fakes
only (`google::fake::FakeGoogle`, and the HTTP fake its own tests use).

Reading T3 Code is as it always was: the sync engine runs `thread list`
and nothing else, and its read of T3 Code on another computer only reads.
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
- On T3 Code on another computer, exactly one thing: starting the thread
  the person asked for with "Task an agent" and chose to run there
  (`t3_thread_launch`, ONE call, with a `clientRequestId` made up for that
  press). It needs the same permit, taken by `mcp::acting_message`, and a
  sign-in the person approved at a level that can start threads. No
  message is ever sent to a thread there, nothing of a project or a
  setting is changed, and no model or runtime mode is asked for: T3 Code
  there holds the thread to the level of the sign-in. The runner reaches
  it through `AppSide::t3_remote_start` (the engine, then
  `T3RemoteSource::start_thread`, then `RemoteClient::start_thread`). A
  start whose answer is lost is unclear and is never sent again.
- Never from tests, examples, scripts or by hand. A real `t3 thread start`
  or `t3 thread send` starts an agent thread and costs money. Everything
  that acts is behind `t3::actions::T3Actions` and runs on fakes; the gate
  itself is tested against a shell script that stands in for the command.
- Never on a phone, and nothing ever writes to T3 Code's files. On a
  phone the permit has no value, so neither gate can be passed there, and
  a phone keeps no sign-in that could start a thread.
- Only for these things, and nothing else: a grading job it claimed (a
  start, and one request to hand the report in again); the actions of an
  answer the person confirmed (a message, a start); the person's follow-up
  question to the grader (a message); a question the person asked to have
  prepared as a decision (ONE start, `runner/questions.rs`); an open
  expectation of the viewer's that the person pressed "Task an agent" on
  (ONE start per press, in the T3 project they chose, on this computer
  or on the T3 Code on another computer,
  `runner/expectations.rs`; that thread may make the person's moves on
  that one expectation); telling the
  threads a question of the viewer's names its answer (one message each,
  after core's claim); and a grouping run of the roadmap it claimed (ONE
  start, and one request to hand the report in again,
  `runner/grouping.rs`), only while "Group the roadmap on this computer"
  (`RunnerConfig::group_roadmap`, off by default) is on as well; and a
  meeting the person pasted, or one read from Google Meet once the person
  pressed "Draft it" (ONE start per meeting, one meeting at a time, and
  one request to hand the report in again, `runner/meetings.rs`), only
  while "Draft from meetings on this computer"
  (`RunnerConfig::draft_meetings`, off by default) is on as well; and a
  run of a roadmap job ("What's left?") its person asked for and it
  claimed (ONE start per run, one run of a kind at a time, and one request
  to hand the report in again, `runner/roadmap_runs.rs`), only while
  "Answer “What's left?” on this computer"
  (`RunnerConfig::answer_whats_left`, off by default) is on as well; and a
  QA run its person asked for and it claimed (ONE `t3 thread start` per
  run, one QA run at a time and only with 150 GB free, one request to hand
  the report in again, and ONE `t3 thread send` per run with the fixed stop
  message, noted before it is sent, when the person stopped the run or this
  computer gave it up after its eight hours, whichever comes first, while
  its thread works, `runner/roadmap_runs.rs`), only while "Run QA on this
  computer"
  (`RunnerConfig::run_qa`, off by default) is on as well. A new reason to
  act is a change to this list.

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
  checked ids (`ids.rs`). The letter says who can read it (`Visibility`):
  `D-<number>` is a team decision and `S-<number>` a restricted one, both
  in the team's service and numbered in one row; `L-<number>` is one in a
  local store on one computer. A decision keeps its number whatever its
  type, so two ids are equal when store and number are (`D-57 == S-57`);
  `DecisionId::typed` writes the letter, and `DecisionId::key` is the one
  spelling a store files its rows under. Only a team decision
  (`Decision::is_the_teams`) ever produces a comment on GitHub or shows in
  the roadmap or the feed, and it never names a restricted or a local one.
- **Who may read a decision**: `Decision::may_read` is the one rule. A
  restricted one is read by DCG team members (`Person::dcg`, which an admin
  sets), its decider, whoever filed it and the colleagues who were involved
  (`Decision::named_readers`). To anyone else there is none:
  every call answers "not found", in the words of one never filed. A
  program says which types it can read in the header `TYPES_HEADER`; one
  that does not send it is answered as if there were no restricted ones.
  `Decision::change_type` changes who can read one, between team and
  restricted, whatever its status: its decider only, never an agent
  (`changeDecisionType` is `Denied`). A local one is moved, not changed.
- **The status rules**: `status::check_transition` is the one table of
  moves, `Decision::check_move` adds who may make each (only the decider
  records an outcome), and `edit.rs` holds every way a stored decision
  changes. A store changes a decision only through those.
- **Deciding with colleagues** (`together.rs`): a decision whose decider
  involved someone (`Decision::together`, absent otherwise). The parties are
  the decider and the colleagues. Each records a `Choice`, which runs
  nothing; `Decision::decide_together` is the one way any of it changes
  (`TogetherStep`: involve, remove, choose, askOverride, answerOverride,
  makeFinal), and `record_outcome` is refused once a colleague is involved,
  whatever program asks. `together_state` is worked out, never stored:
  waiting, agreed, deadlock (as soon as two chose differently, so that
  nobody holds it up by keeping silent), overrideAsked, overrideAgreed. The
  same option, or exactly the same words, is agreement. An override needs a
  grading that holds and picks an option a party chose (`check_override`;
  words of one's own have to be an option first; a text that changed since
  the grading's job was queued, `Grading::asked_at`, puts it out of date),
  and `OVERRIDE_NEEDS` (1) or `OVERRIDE_NEEDS_FOR_CTO` (3) people of the
  override group. Neither whoever asks nor a party it goes against counts,
  and people are asked only when they may read it. Who is in the group and
  who the CTO is are an admin's to say (`Person::overrides`, `Person::cto`):
  never write a login into the code. `settle_together`, inside
  `Decision::commit`, drops an override when what it rests on changes, so
  every edit has to go through `commit`. What would get around the others is
  refused (handing over, taking it to a computer, an agent closing it,
  rewording what someone else chose) or needs a reason
  (`check_close_reason`: withdraw, replace, "not a decision"). Any party may
  bring a deferred one back and confirm the plan; a comment is then posted
  by whoever confirmed (`Action::confirm_as`), never in the decider's name.
  `Decision::waits_on` is a list: whoever has to act. An agent's device can
  make no step of it (`decideTogether` is `Denied`). Never for a local
  decision.
- **An answer that trusted the grading** (`Outcome::trusted_grading`, "Not
  sure, trusting AI grading" in the deciding sheet): the decider checked a
  little and goes with the grader. `RecordOutcomeRequest::trusted_grading`
  asks for it, `Decision::record_trusted_outcome` records it, and
  `validate::trusted_grading_problems` is the one rule: the decision has a
  grading and the answer is the option its grader picked (an out-of-date
  grading still counts; the sheet says so). The field is left out when
  false, so older records and older programs read as before, and it is
  never an answer of its own: what runs is what the option runs. The
  history line and `decide read` say it (`Outcome::describe`,
  `detail.trustedGrading`); the message to a waiting thread, the comment
  on GitHub and the feed do not.
- **Grading is asked for, never automatic.** A filing goes straight to its
  decider (`from_filing` makes it `needsYou`) with the filer's options,
  pros and cons and pick as they are; nothing needs a grading to reach the
  decider. A grading runs only when someone asks (`requestRegrade`, "Grade"
  and "Grade again" in the UI, `decide regrade`), and the decision stays
  with its decider, answerable, while it runs. Anyone signed in may ask,
  and the job is for the asker's computers (`GradingJob::run_by`), not the
  filer's or the decider's: a grading being made (`is_running`) or a job
  already waiting for the asker is the answer, and any other unfinished
  job (failed, or waiting for someone else) is cancelled and replaced by
  one for the asker. A job that waits (queued, failed, or its hold ran
  out) can be cancelled by the person it is for or by the decider
  (`cancelGrading`, "Cancel the grading", `decide cancel-grading`); one
  that is running is refused. The history line for it is a
  `statusChanged` event with `detail.gradingCancelled: true`
  (`Event::grading_cancelled`), not a kind of its own, so that clients
  from before it existed still read the history; the UI's
  `gradingAskedBy` reads it. Anyone may also hand a grading in without a job
  (`submit_grading`). Every grading says who handed it in and from which
  computer (`Grading::graded_by`, a `GradedBy`), filled in by the register
  from the call, never taken from the request; an older grading has none.
  A grading put out of date
  (an option changed, a pull request it read moved, a decision it must
  agree with was answered) stays and shows as out of date; nothing sends a
  decision for grading by itself. `draft` and `grading` remain only for
  older records: the register's tick hands them to their deciders.
- **Importance and order** (`importance.rs`): what a decision holds up,
  counted through the decisions that wait on it; the level that follows; and
  the order of "Needs me". `ListOrder::compare` (`api/decisions.rs`) is
  every order a list of decisions can have: `importance` (Needs me's,
  `compare_ranked`: the team's decisions before the local `L-` ones,
  then the higher level, then the lower number; what a decision frees and
  its date count only through the level),
  `recent`, and `frees` (the most work freed first, then Needs me's). The
  register pages and the hub merges by it; the UI never orders decisions
  itself.
- **Grading** (`grading.rs`): the report a grading agent returns, the letter
  (always worked out from the scores, never stored), when a grading is
  out of date, and the grader's view of a decision, which leaves out the
  author's pick. There are seven scores (`Scores`) and they do not count
  the same (`Weight`, `Scores::weighted`): `fit` and `longTerm` count
  four times, `safety` and `rules` three times, and `undo`, `effort` and
  `speed` once, so what is quick, cheap and easy to take back hardly moves
  the letter; all seven are still shown. `Scores::letter` is the one rule:
  the weighted mean against 8.5, 7.0, 5.5 and 4.0, then the cap for a low
  safety or rules score. The grader is told the same order for its pick
  (`grader_brief.md`, and the doc comment on `GradingReport::pick`). A
  grading from before the long term value has six scores
  (`Scores::long_term` is `None`) and keeps the letters it was shown
  with, the plain mean of the six; the schema a grader is held to
  requires all seven, the register still keeps a report with six (an app
  from before hands those in), and the runner does not take a report with
  a score missing from a thread's last message
  (`GradingReport::has_every_score`). `Scores` takes no unknown field, so
  an app or tool built before the long term value cannot read a decision
  whose grading has it: accepted by the decider on 2026-12-27, as with
  `medium` below, so update apps and the `decide` tool with the release
  that carries it. The UI's copy is `SCORE_NAMES`, `SCORE_WEIGHT` and
  `scoreGroups` (`decisions/lib/text.ts`) and the mock's `letterFor`;
  change them together. `needed_grading` is the one table of which grader
  grades a decision (`GraderTier`: the top model or the standard one) and at what
  effort (`GradingEffort`: medium, high or xhigh, nothing above), from how
  much thought whoever filed it said grading needs
  (`Decision::grading_depth`, a `GradingDepth`; a person can change it
  with `FieldChange::GradingDepth`), its effective level and its "cannot
  be undone" mark: `trivial` is standard at medium and `simple` standard
  at high, whatever the level; otherwise Low and Medium are standard at
  xhigh, High is top at high (xhigh when it cannot be undone) and Critical
  is top at xhigh. A job carries both (`GradingJob::grader`, `effort`),
  set when it is queued and again when a computer takes it. Which model a
  tier is, is each computer's own setting (`RunnerConfig::grader_model`,
  the top one, and `grader_standard_model`; `config::grader`). A thread
  never runs an older model of a family than this version knows:
  `models.rs` holds the newest of each (`LATEST`: Fable and Opus) and
  `models::latest_of`, which `config::grader` applies to whatever the
  settings name, so a file that says `claude-opus-5-5` runs the newest
  Opus, and the file is left as it is. A model of another family, one
  newer than the table's and an id that is not a family's name and a plain
  version run as named. The defaults (`DEFAULT_GRADER_MODEL`,
  `DEFAULT_GRADER_STANDARD_MODEL`) and `QA_MODEL` are the table's, held
  there by tests. T3 Code has no command that lists a provider's models
  (and the app may run only the four `thread` subcommands), so a newer
  model is one line in `LATEST`, `QA_MODEL` and `QA_MODEL_LABEL`, and the
  UI's copies (`lib/qaText.ts`, `mock/qaEngine.ts`, the QA sentence in
  `SettingsDialog`). A reader
  built before `medium` cannot read a grading at that effort: accepted.
- **What runs after an answer** (`action.rs`, `job.rs`, `claim.rs`): the
  plan with its one-line preview, the wording of every message, and how a
  computer takes an action or a grading job and gives it up.
- **The API types** (`api/`, `port.rs`): the body of every request and
  answer, the paths under `/api/v1`, the one error body with its fixed
  codes, and each call described as a type (`port::Endpoint`).
- **The schemas** (`schema.rs`): `schemas/decision.schema.json`,
  `schemas/grading.schema.json`, `schemas/filing.schema.json`,
  `schemas/expectation.schema.json`,
  `schemas/new-expectation.schema.json`, `schemas/question.schema.json`,
  `schemas/new-question.schema.json`, `schemas/epic.schema.json`,
  `schemas/new-epic.schema.json`, `schemas/grouping.schema.json`,
  `schemas/feed.schema.json`, `schemas/meeting.schema.json`,
  `schemas/drafting.schema.json`, `schemas/whats-left.schema.json` and
  `schemas/qa.schema.json` are generated from the types and committed. A test fails when they differ;
  regenerate them with
  `cargo run -p decisions-core --example write_schemas`. The grading schema
  is what a grading agent is held to, so the doc comments on `GradingReport`
  and the types inside it are that agent's instructions: write them to the
  agent, and keep every field required. The filing schema is what an agent
  reads before it files (`decide schema filing`), so the doc comments on
  `NewDecision` and the types inside it are instructions too: every field
  has a description. The grouping schema is what the thread that groups
  the roadmap is held to, in the same narrow form as the grading schema,
  so the doc comments on `GroupingReport` and the types inside it are that
  agent's instructions too. So is the drafting schema, for the thread
  that drafts from a meeting (`DraftingReport`), the "What's left"
  schema, for the thread of a "What's left?" run (`WhatsLeftReport`), and
  the QA schema, for the coordinator thread of a QA run (`QaReport`).
- **Expectations** (`expectation/`): what one person expects of another
  person or of a team by a date (`E-<number>`). `mod.rs` is the record,
  who it is between (`Party`, `Team`), what it is about (`About`: epics,
  issues, pull requests, decisions) and how one is filed; `moves.rs` is
  the one table of moves and whose each is (`Expectation::apply`: agree,
  decline, ask, counter, answer, accept, hold, propose, deliver, not yet,
  confirm, miss, explain, withdraw); `trace.rs` is the tree of
  sub-expectations, "at risk", and the trace from one that is late or was
  not met down to where it slipped first. An expectation is never
  restricted and never graded: it is one person's word to another, so it
  lives only in the team's service. An agent can set one and make all
  14 moves in its person's name. `Expectation::from_filing_by_agent` marks
  the record and first step. `apply_by_agent` calls `apply` and marks the
  new step on success. `Step::by` stays the person. `set_by_agent` keeps
  the device and thread and is absent on a person's step. `agent_at(0)`
  falls back to the record's mark on older filings. Trace explanations
  carry the step's mark. Nudges follow the last step that passed the turn,
  skipping explanations. For an accepted date they distinguish who made
  the offer from who accepted it.
  `agent::check_expectation_budget` holds filings across a person's tools
  to `MAX_AGENT_EXPECTATIONS_PER_DAY` (10) in 24 hours. Moves count only
  towards `MAX_EXPECTATION_STEPS` (200), when even withdrawal is refused.
  Do not open another write on a question or the roadmap without a
  decision of its own. A team expectation is addressed to the
  team's lead at filing and stays with that person. Whose answer one waits
  on comes first, above every decision (`is_critical_for`). Its JSON is
  pinned by `tests/fixtures/expectation.json`, which `expectation/wire.rs`
  builds through the rules, move by move.
- **Questions** (`question/`): a plain question one person asks another
  person or a team (`Q-<number>`), answered with one of its `choices`, in
  the answerer's own words, or both. `mod.rs` is the record and how one is
  asked; it reuses an expectation's `Party` (a team question goes to the
  team's lead and stays there) and `About` (what waits on the answer).
  `moves.rs` is the one table of moves and whose each is
  (`Question::apply`: answer, ask back, clarify, add context, withdraw; a
  changed answer keeps the earlier one in the exchange and raises
  `answers`). `notice.rs` is telling the threads a question names: the
  wording of the message (`answer_message`, which puts what the answerer
  typed in a fenced block it calls data, written so the text cannot end
  the block), and `claim_notice` and
  `release_notice`, by which one computer of the asker takes an answer in
  `told` so that two never both send. Taking and giving back are not moves:
  they leave the version alone. A question is never restricted and never
  graded, it lives only in the team's service, and an agent's device can
  read one but never ask, answer or tell. Its JSON is pinned by
  `tests/fixtures/question.json`, which `question/wire.rs` builds through
  the rules, move by move.
- **The roadmap** (`roadmap/`): the team's epics (`R-<number>`; `E-` is
  an expectation) and the categories they are in. `mod.rs` is the records:
  `Epic`, `Category`, who made each thing (`Source`: a person, the import
  of a GitHub epic issue, or the automatic grouping), what belongs to an
  epic (`Item`: issues and pull requests on GitHub, decisions, questions
  and expectations here; `Join` says who joined each, and for an issue or
  a pull request what an app last saw of it, `Join::seen`, a `Sighting`:
  its title, its `GithubState` (`open`, `completed`, `notPlanned`,
  `duplicate`, `merged`, `closed`), when it was merged or closed, and when
  it was seen), the epic's own GitHub issue (`anchor`) and what an app last
  saw of it (`observed`). Noting either sight never raises the version, an
  older sight is ignored and the same one keeps its first time. The
  register keeps each sight as seen no later than its own clock
  (`Sighting::no_later_than`, `Observed::no_later_than`), so one app whose
  clock runs ahead cannot make every later sight look older. An item's
  title is anyone's on GitHub: `EpicItemReport::sighting` cleans it as the
  grouping's input is (`clean_text`: one line, no control, backtick or
  hidden character, cut to `MAX_OBSERVED_TEXT_CHARS`). `area.rs`
  is the closed set of areas (`Area`: `mobile`, `platform`, `core`) and the
  ONE table that guesses an epic's area from its project
  (`Area::of_project`: `dashpay/dash` and `dashpay/rust-dashcore` are Core,
  `dashpay/dashwallet-ios`, `dashpay/dash-wallet` and `dashpay/dashj` are
  Mobile, anything else and no project is Platform). An epic stores a set
  of areas (`Epic::areas`, possibly empty); `Epic::effective_areas` is what
  a view shows: the stored ones, or the guessed one, with whether it was
  guessed. `change.rs` is every way an epic changes (`Epic::apply`, `join`,
  `leave`, `see`, `see_item`, `category_removed`, and `join_among` for the
  one rule across epics: an issue or a pull request is in one epic only,
  and only a person moves it; a move carries its sighting). Only a person
  changes an epic's state: its GitHub issue closing, or every item in it
  being done, is shown and never acted on (`Epic::see` notes the anchor and
  nothing else; the import still makes a done epic for an issue that was
  already closed). What a person sets is held (`Held`: the title, summary,
  category, state, project, anchor and areas of an epic; `CategoryHeld`:
  the title and summary of a category), and what a person takes out is
  remembered (`left_out`): a change by the import or the machine to either
  is skipped and answered as `Skipped`, never an error. Only a person takes
  an item out: `Epic::leave` by the import or the machine is skipped too.
  `way.rs` is what is in an epic's way: the open decisions, questions and
  expectations joined to it, or naming its anchor. Worked out, never
  stored. `progress.rs` is how far an epic and a category got, worked out,
  never stored: each item's `ItemState` (`done`, `open`, `dropped`,
  `unseen`): an issue or a pull request by its sighting
  (`GithubState::progress`: completed or merged is done; not planned,
  duplicate or closed without merging is dropped; none yet is unseen); a
  decision, question or expectation by the register's own `is_open` (open
  while it is; once closed, done when answered or met, dropped otherwise).
  `EpicProgress` counts an epic's items (`all` and by kind, each a
  `Tally`), and `Rollup` is what a part of the roadmap adds up to (its
  areas, its epics by state, its items each once (an issue or a pull
  request is in one epic only; a decision, question or expectation in
  several of its epics counts once, by id), `empty_open_epics`, and the open
  decisions, questions and expectations in the way of any of its epics,
  each once, in filing order). The roadmap is never restricted, and an
  agent's device can read it and change nothing of it.
  Nothing is ever written to GitHub. Its JSON is pinned by
  `tests/fixtures/epic.json`, which `roadmap/wire.rs` builds through the
  rules, change by change.
- **Why an epic slipped** (`roadmap/slip.rs`): `EpicSlip::of`, worked out
  from every decision, question and expectation the register holds (closed
  ones count) and the current time, never stored. What is tied to an epic
  is `way.rs`'s rule, open or not (`decision_is_tied`, `question_is_tied`,
  `expectation_is_tied`); `in_the_way` is those, open. Beneath each tied
  expectation it follows `Tree::trace` and gives the level (`SlipLevel`),
  the causes the earliest first (the bottom of each trace with its chain
  of who waited on whom, and the decisions that held it up: named as a
  cause, answered after the day they were needed by, or open past it),
  who waits on whose answer now, and the events oldest first (at most
  `MAX_SLIP_EVENTS`). A moved date is never a cause; a cause that is late
  is dated from the first of its dates that passed. The level takes the
  causes into account, so it is never "on track" while there are causes,
  and "met late" when all of them are met or answered. Beneath a tied
  expectation it walks through withdrawn ones, as the trace does. It
  travels as
  `EpicView::slip`, which only `EpicView::one` fills (an answer about one
  epic: reading, making or changing it) and a list leaves out, so it has
  no endpoint, route or table of its own. `EpicView::item_states` (where
  each item stands, with when it was done or dropped) travels the same
  way; `areas`, `areas_guessed` and `progress` are in every `EpicView`, and
  every `CategoryView` has its `rollup` and `RoadmapView` its
  `uncategorized_rollup`. A rollup counts every epic of its part whatever
  `show` lists. `ReadRoadmapQuery::area` lists only the epics whose
  effective areas hold it, counts only those, and leaves out a category
  with none. Its JSON is pinned by
  `tests/fixtures/epic-slip.json` (records in, slip out), which the UI's
  mock replays.
- **An epic's version** (`roadmap/release.rs`; `release` in the records,
  because an epic's `version` counts its changes; "version" to people):
  `Epic::release` is one line a person sets and then holds
  (`EpicChange::Release`, `Held::release`, `NewEpic::release`); the import
  and the automatic grouping set none. A screen shows
  `Epic::effective_release`: the one set, or the one guessed from the
  milestone an app last saw its GitHub issue in (`release::guess`: the
  project's name from the one table `release::label`, then the milestone,
  as in "Platform v5.2.0"). It travels as `EpicView::release` and
  `release_guessed`. `EpicView::percent` is how far an epic has got, 0 to
  100 (`api::percent_done`): 100 for one a person marked done, none for a
  dropped one, and for an open one its done items out of those that still
  count (a dropped item counts in neither), rounded down, none when nothing
  counts. A roadmap read that asks for it (`ReadRoadmapQuery::releases`)
  also carries `RoadmapView::releases`, the same epics by version
  (`ReleaseView`: the name, its epics by id in the order to list them, the
  `rollup` of every epic of it, and `percent`, the mean of its epics'
  shares, an open one with no work listed counting as 0 and a dropped one
  not at all). A version is one whatever its case, written the way that
  sorts first; versions with an open epic come first in `release::order`
  (words without regard to case, numbers as numbers), then the finished
  ones, last the epics with no version. `ReadRoadmapQuery::category` lays
  out only that category's epics by version and leaves the categories of
  the answer alone. An answer about one epic (`EpicView::one`) also carries
  `tasks` (`roadmap::tasks_of`): everything that belongs to it as
  `PartItem`s with their titles, what is left first in the order joined,
  then what is done, newest first, then what was dropped. The Goals screen
  shows all of it as sent.
- **What a part of the roadmap has done and has left** (`roadmap/detail.rs`):
  `PartDetail` is a category's (or "no category"'s) finished
  items, oldest first with those whose day is not known last, from every
  epic of it whatever its state; the open items and those not read yet of
  its open epics, epic by epic; its open epics with nothing in them; and
  `yours`, whether the viewer decides an open decision in its way. Each
  `PartItem` carries its title: the last sighting's for an issue or a pull
  request, the record's own for anything else. A dropped item is in
  neither list, and a decision, a question or an expectation in several
  of the part's epics is listed once, under the first that lists it, as
  the rollup counts it once. Worked out, never stored, and only in a read that asks for
  it (`ReadRoadmapQuery::detail`; `RoadmapView::read`, which takes the
  viewer): it travels as `CategoryView::detail` and
  `RoadmapView::uncategorized_detail`, and the Roadmap screen's list leaves
  it out to stay small. A read of every epic with it is held under a bound
  for a phone (`should_keep_a_read_with_its_detail_small_enough_for_a_phone`:
  about 81 kB without and 105 kB with it, for 32 epics and 130 issues and
  pull requests). Its JSON is pinned by `tests/fixtures/roadmap-detail.json`
  (records in, view out), which the UI's mock replays.
- **The automatic grouping** (`roadmap/grouping.rs`): an agent thread
  groups the roadmap, and nobody confirms it, so every rule about it is
  here. The thread is given data only (`GroupingInput`, built by
  `build_input`: categories, epics, and at most 300 candidates that are in
  no epic) and returns data only (`GroupingReport`). Every text in the
  input went through `clean_text`: one line, cut, no control character,
  no backtick. `is_trusted_author` says whose issues and pull requests an
  app may offer (GitHub's `OWNER`, `MEMBER`, `COLLABORATOR`).
  `GroupingReport::problems` is what makes a whole report unusable; an
  item that was not among the input's candidates is one. `steps` and
  `apply` are everything a report can do, as `Source::Machine`: make a
  category, make an epic, set the category of an epic nobody holds it
  for, give an epic that has no areas stored and whose areas nobody holds
  its areas (`areasSet`, read as empty from an older thread's report but
  required by the schema; anything else is skipped as `SkipKind::AreasSet`),
  join an item. There is no step for anything else, so the machine
  can only add. Do not add a step that removes, renames, closes or moves.
  What is not allowed is skipped and counted (`SkipCounts`), never an
  error that stops the rest: a join to an epic that is not open, a second
  join of one candidate in the same report, and a new epic's project that
  the run's input does not hold are skipped too. `GroupingRun` is one run
  and its lease; `check_start` is when one may start (one at a time, every
  20 hours by itself, once an hour when a person asks). A run that failed
  before any thread was started (`no_thread`) grouped nothing, so the next
  one waits only the hour. A claim carries a key: the same key from the
  same device gets the same run back while its hold lasts
  (`check_claimed_again`), so a lost answer does not block the team. The limits are in `limits.rs` (`MAX_GROUPING_*`). Its JSON is
  pinned by `tests/fixtures/grouping-run.json`.
- **Runs of roadmap jobs** (`roadmap/runs/`): work a person asks a
  computer of theirs to do about one epic, one category or (QA only)
  everything (`RunScope`; `Everything { area }` keeps to the open epics
  in one area when it names one, by `Epic::effective_areas`, and leaves
  `area` out of the JSON when it does not), whose ONE thread does it and
  answers. `mod.rs`
  is what every kind shares: `RoadmapRun` (`run_<n>`, `RoadmapRunId`), its
  `RunKind` (`whatsLeft`, `qa`), what a QA run was asked to test (`qa`,
  left out of the JSON for every other kind), its `RunState` (`asked`, `running`, `done` with
  its `RunAnswer`, `failed` with one sentence, `stopped` with who), who
  asked and when, `run_by` (whose computers may run it: the asker), the
  `claim` (device, computer, lease; kept once over), the thread, the
  model, `ended_at`, and the `RunInput` its thread was given. The moves:
  `ask`, `check_claim` and `claim` (a computer of `run_by` only, while it
  waits), `check_claimed_again` (the same key from the same device while
  the hold lasts), `accept` and `finish` (the holder only; a report of
  another kind, or one the kind's check refuses, is `Invalid`), `fail`,
  `fail_unclaimable` (the register fails a run whose scope is gone when a
  computer comes for it), `stop` (the asker only, while it waits or
  runs), and `give_up_if_expired` (`ROADMAP_RUN_WAIT_HOURS` waiting, or
  the lease run out: `state_at` shows it before a store writes it, and a
  store calls it before it writes anything about the run, so a report
  that comes after the hold ran out is refused). The lease is the kind's
  (`run_lease`: three hours, nine for QA); `scope_target` and
  `build_input` send each kind to its module. `open_run` is the rule
  of one open run per kind, scope and asker: asking again returns the
  asker's own run while it waits or runs, and another person's open run
  does not stop anyone from asking; `last_answer` the run that answered
  last, whoever asked it. `whats_left.rs` is the first kind: `scope_target` (the epic's
  project, or the repository most of a category's open epics are about;
  refused for a scope that is not there, a closed epic, a category with no
  open epic, and no repository), `build_input` (`WhatsLeftInput`, from the
  register's own records, every text through the grouping's
  `clean_text`: each decision, question and expectation with its own
  title and state, each issue and pull request with the title and
  `GithubState::label` of its last sighting (`Join::seen`), the previous
  answer, and at most `MAX_RUN_INPUT_CHARS` of compact JSON: a longer one
  leaves out the titles of settled items (closed records, and issues and
  pull requests last seen merged or closed), then the epics' summaries,
  the other titles,
  the previous answer, the last epics and the last things of the first,
  and says so in `Shortened`), `WhatsLeftReport` (held to the
  "What's left" schema, whose doc comments are that agent's instructions)
  and its check, which makes the whole report unusable on any problem (a
  decision, question or expectation not in the input, an issue or a pull
  request in a repository the input does not name, a bad login, epic,
  a commit id that is not the full 40 hexadecimal digits, or a limit),
  and `WhatsLeftAnswer`, what is kept. An answer
  changes no record. `qa.rs` is the second kind: what the person asks
  (`QaAsk`: a `BranchName` of dashpay/platform or none, and the
  `QaPart`s, at least one; `ask_of` refuses it for any other kind),
  `scope_target` (always dashpay/platform, `QA_REPOSITORY`; an epic needs
  no project; everything needs an open epic, in its area when it names
  one, `NoOpenEpicsIn`; its title is `Everything in Mobile`), `suggested_branch`
  (`vX.Y-dev` for the newest milestone of the scope's epics), `build_input`
  (`QaInput`, every text through `clean_text`, held to
  `MAX_QA_INPUT_CHARS` by dropping items, then summaries, then the epics
  with the highest numbers, counted in `leftOutCount`), `QaReport` (held to the QA
  schema: a summary, the local network with its commits, every check with
  its id, title, `CheckSource`, epics and `Verdict`, the epics no check
  covers and what went wrong bringing the network up) and its strict check
  (a check of a part not asked for, an epic not in the input, a check
  named twice, a commit of another repository, any limit), `QaAnswer`
  with its `VerdictCounts`, and what QA has shown of each epic
  (`QaCoverage`: tested with counts and commit, no check covers it, no
  network came up, or never run). That is the latest finished QA run that
  had the epic in scope (read from its answer, `answered_epics`, never its
  input), except that a run whose network never came up (0 nodes) takes
  the place only of nothing or of another such run
  (`QaCoverage::replaces`): an older real result stays, and "no network
  came up" shows only where nothing better is known. The register keeps
  it per epic as an `EpicQaRecord` (the coverage and the checks of that
  run that cover the epic), which a run that answers changes through
  `record_updates`; `records_of` is the same over every run (for the mock
  and the tests), and `coverage` one epic of it. `QaRollup` is a part's
  epics together (how many tested, not covered, with no network, never
  run; the checks, each check of a run once however many of the part's
  epics it covers; the last run's end). `QA_MODEL` (the
  latest Opus) and `QA_MODEL_LABEL` are the one name of the model every
  QA run runs. `api/runs.rs` is the calls and `RoadmapRunView`,
  `ScopeRuns::list` (for each kind and scope, the caller's own run while
  it waits or runs, else the run asked for last, with the last answer of
  anyone beside it; `waiting` for what waits for the caller's computers),
  and `QaCoverageResponse::of` (`readQaCoverage`: each epic's
  `QaCoverage` for one epic, a category's open epics or every open epic,
  of one area when the query names one, with the suggested branch, the
  `rollup` of them all, and for everything one `CategoryQa` per category
  among them (its rollup, and the branch a QA run of it would test) and
  one for those in none; from the records, never a run).
  Never restricted, never graded, the team's register only; an agent's
  device reads runs and does nothing else with them (`AGENT_ACCESS`). The
  limits are in `limits.rs` (`MAX_RUN_*`, `MAX_WHATS_LEFT_*`,
  `ROADMAP_RUN_*`, `QA_RUN_LEASE_SECONDS`, `MAX_QA_*`). Its JSON is pinned
  by `tests/fixtures/roadmap-run.json` and `tests/fixtures/qa-run.json`,
  which `runs/wire.rs` builds through the rules. A new kind adds a
  `RunKind`, a variant of `RunInput`, `RunReport` and `RunAnswer`, and a
  module beside `whats_left.rs` and `qa.rs`.
- **Slack nudges** (`nudge/`): a direct message in the team's Slack when
  an expectation or a question lands on someone, and while it still waits
  on them as its date nears and when it passes. `mod.rs` is a person's
  `NudgeSettings` (their `SlackUserId`, on or off, time zone, `QuietHours`;
  `NudgeSettings::apply` is the one way a person changes them, at a
  version) and the `NudgeRecord` of each nudge with how a try ended
  (`Outcome`). `plan.rs` is every rule of who is nudged about what and
  when (`plan`): only people on the list with nudges on, nothing from
  before they turned them on, nothing in their quiet hours in their own
  time zone (`Zones`; core has no zone database, and `apply_in` refuses a
  zone the service does not know), nothing stale, at most
  `MAX_NUDGES_PER_DAY` with the welcome counted, one message for several
  reasons about one thing (what it stood for waits with it when it is
  tried again), the welcome before anything else and never stale (a store
  hands `plan` its record however old, `welcome_key`), a turn that an
  explanation does not restart (`turn_since`), and never twice: every
  nudge has a key, and a key that was sent, is being sent or may have
  been is never planned again (`is_settled`). A released try is taken
  back, keeping the tries before it. `message.rs` is the wording, with
  "in 3 days" counted in the reader's own days; what a person typed is
  cut to one line and has Slack's `&`, `<` and `>` escaped, so it can
  mention nobody and hide no link behind other words (a bare web address
  still shows as one). `Detail::Brief` leaves every word of the record
  out. Only the
  team's service sends nudges, and nothing of a local decision is
  ever in one. Its JSON is pinned by `tests/fixtures/nudge-settings.json`,
  which `nudge/wire.rs` builds through the rules.
- **Agent devices** (`agent.rs`): a device is a person's own, an agent's,
  or a feed token (`DeviceKind`). `AGENT_ACCESS` is the one table of what
  a token of an agent's device may do with each call: file and describe,
  take work, set an expectation (`Limited`) and move one (`Allowed`), and
  close a decision (`withdraw`, `replace`, `markNotADecision`, `Limited`).
  `updateDecision` and `recordOutcome` (see "Answering by an agent" below)
  are the other `Limited` calls. Agents cannot answer a decision that
  anyone but its decider reads, confirm what an answer runs, put a decision
  aside or bring it back, settle drafts, manage people or devices, or
  export. A step that is made of open calls and is still a
  person's asks `check_person` (`Hub::move_to_team` does; an agent moves
  one through a way of its own, see "Moving by an agent" below).
  A call that is added must get a row. Tests in core
  and in the register fail until it has one. `FEED_TOKEN_CALLS` is
  everything a feed token may call: `readFeed`, and nothing else (not
  `whoAmI`, not the stream). Do not add to it without a decision.
- **The feed** (`feed/`): a read-only view of the team's register for
  other tools (`readFeed`, `GET /api/v1/feed`). `items` builds one
  `FeedItem` per decision, question and expectation from the records by
  core's own rules (`Decision::waits_on`, `Question::waits_on`,
  `Expectation::waits_on`, `Tree::standing`, `importance::Register::rank`
  for the level as of now, the `closed_at` of a question and of an
  expectation, and `roadmap::way`'s `*_is_tied`, which `in_the_way`
  also uses): open ones, and closed ones
  for `closedWithinDays` (14, at most 90). A local decision is never
  in it, whatever store it is built from. GitHub things are keyed
  `owner/name#number` in lower case, to join with the roadmap tool and PR
  Hygiene. It carries no option, grading, note on an answer, history,
  comment or thread. `FEED_VERSION` is its own version: a field may be
  added within it, never renamed, removed or given another meaning, and
  its lists of values are closed within it (the schema requires every
  field: the feed writes `null`, never leaves one out). Its
  JSON is pinned by `tests/fixtures/feed.json` (`feed/wire.rs`), and
  `docs/feed.md` is what a tool's author reads: change it with the
  types. Who may hold a feed token, and where what it reads may go, is
  the register owner's rule in `docs/feed.md`: tools the team runs
  only, inside the team only, never anywhere public and never into a
  model's prompt with shell or file tools. Do not add a public or
  tokenless view of the feed, or a way to push it out, without a
  decision.
- **Closing by an agent** (`Decision::close_by_agent` in `edit.rs`): the one
  way an agent closes a decision, and the whole limit on those three calls.
  It is narrower than what the person may do: only a decision its own
  person decides (who only filed it is not enough), only an open one with
  no outcome, and only with a reason. The version is checked first, as for
  every edit. It keeps `Decision::closed_by_agent` (a `ClosedByAgent`: the
  device, the thread, the reason), which is absent on a decision a person
  closed and left out of the JSON then, and
  `Event::closed_by_agent` writes the history line. `move_to` never sets
  the mark. There is no daily limit: a clean-up a person asks for can be
  dozens. Closing plans no action, so nothing is messaged, commented or
  started, and there is no nudge about a decision. Closed is final: do not
  add a way back, and do not let an agent defer or resume, without a
  decision of its own.
- **Answering by an agent** (`Decision::record_outcome_by_agent` in
  `edit.rs`): the one way an agent answers a decision, and the whole limit
  on `recordOutcome`. It records an answer the decider gave somewhere
  else, such as in a chat with the agent. Only on a decision that only its
  decider reads (`Visibility::is_the_deciders_alone`: a local one today;
  the person's rule of 2026-12-28 is "only P and L decisions", so a
  personal type joins there when it exists, and a team or a restricted one
  never does), only one its own person decides, only while it waits for
  the answer, and only with the person's own words (`personSaid`, at most
  `MAX_PERSON_SAID_CHARS`). The version is checked first. It keeps
  `Outcome::recorded_by_agent` (a `RecordedByAgent`: the device, the
  thread, the words), absent on an answer a person recorded and left out
  of the JSON then, and `Event::decided` says "recorded by an agent" with
  the words in `detail.recordedByAgent`. The register cannot tell whether
  the words are the person's: that is why it is held to decisions nobody
  else reads, and why `confirmPlan` stays `Denied`, so what the answer
  plans runs only after the person confirmed it themselves. Do not widen
  it to a team or a restricted decision, and do not open `confirmPlan`,
  without a decision of its own.
- **Moving by an agent** (`moving.rs`): a local decision (`L-`) goes
  to the team's register (`D-`) as a copy (`team_filing`), and the one on
  the computer is closed as replaced by it. To the service that is a filing
  like any other, so it cannot hold an agent to a limit: the program that
  holds both registers asks core first. `check_move_by_agent` is the whole
  limit: only a decision its own person decides, only an open one without an
  answer, only at the version that was read, and, when `security_signs`
  finds wording that suggests something not public and the whole team is to
  read it, only with the person's own words that name that decision
  (`personSaid`). To restricted it needs no such words: that is where such a
  thing belongs, and agents file there by default. The list of words
  (`SIGNS`) is wide on purpose and finds only words: say nowhere that it
  finds every case. The words a person said stay on the computer
  (`moved_reason`), never in the team's register. `texts` lists every text a
  filing holds and takes it apart by name, so a field added to `NewDecision`
  has to be placed there; the preview and the signs are built on it.
  `StaysBehind` is what does not go along: among it every link to a decision
  the whole team may not read, a local or a restricted one
  (`is_not_the_teams`), which a team decision may not name. The register marks the copy with
  `Decision::moved_by_agent` (a `MovedByAgent`: the `L-` id, the device, the
  thread) when `FileDecisionRequest::moved` is set and an agent's device
  makes the call; it is left out of the JSON otherwise, and a person's move
  sets none. Moving never asks for a grading. An agent moves one to the whole
  team or to a restricted decision's readers (the owner's choice of
  2027-01-01), as its person said, and nowhere else: do not add another
  destination, the way back, or a way to move all of them for an agent without
  a decision of its own. A move that finds the copy an earlier try filed for
  the other readers leaves it so and says it (`otherReaders`): changing who
  can read one in the register is the person's.
- **Moving by a person** (`moving.rs`, decided by the owner on 2026-12-27:
  the app changes a decision's type, whichever it is): a local one goes to
  the team's register for the whole team or as a restricted one
  (`service_filing`), and an open one of theirs goes from there to their
  own computer (`local_filing`, `check_keep_locally`): it is copied, and
  the one in the service is withdrawn. Nothing is ever erased there, and
  whoever could read it still can.
- **Meetings** (`meeting/`): a meeting someone brought in (`M-<number>`)
  and the drafts a thread made of it (`d<number>` within it). `mod.rs` is
  the record and every way it changes (`Meeting::from_filing`, `edit`,
  `confirm`, `discard`, `expire`), what a draft proposes
  (`DraftProposal`, whose `filing` says whether it can be filed as it
  stands: a decision never can) and what a person files from one
  (`DraftFiling`). A meeting holds no meeting text, only drafts with short
  quotes, and only its owner ever sees it: another person's meeting is
  `not_found`. A settled draft's content is erased at once, and a draft
  left `MEETING_DRAFT_DAYS` days expires and is erased, with the drafting
  thread's notes, also for a meeting handed in with no draft
  (`holds_content`, `expire`, which never raises the version;
  `MeetingView::of` shows it expired before a store has written it). An
  agent's device is not even told that a meeting changed
  (`agent::sees_change`, which the service's change stream asks). `drafting.rs` is the thread that drafts:
  `DraftingInput` (the meeting text as data, with the people, teams and
  repositories a draft may name) and `DraftingReport`, held to the
  drafting schema, whose doc comments are that agent's instructions, in
  the same narrow form as the grading schema. `check_report` is the strict
  check, run where the text is: a draft whose quote is not in the text is
  dropped, and a person, team, date or repository the input does not hold
  is left out, never trusted. Meetings are never restricted (the team's
  service keeps them, for their owner alone), never graded, and an agent's
  device can do nothing with them. Its JSON is pinned by
  `tests/fixtures/meeting.json`, which `meeting/wire.rs` builds through
  the rules, change by change.

Rules for that crate: no I/O, no network, no async and no clock (the current
time is always a parameter), so it builds for every target the app builds
for. Its errors are its own typed ones, not `AppResult`. Keep its
dependencies to the short list in its manifest. Its JSON is pinned by
`crates/decisions-core/tests/fixtures/`: change those files only together
with the types, and on purpose.

## `decisions-seal`

`crates/decisions-seal` seals a text so that only the keys it is sealed to
can open it: the encryption for personal decisions, whose text the team's
service is to keep without being able to read it. Bytes in, bytes out: no
I/O, no network, no clock, and it neither keeps nor finds a key. Nothing
uses it yet.

- It is standard parts only: a random key encrypts the padded text with
  XChaCha20-Poly1305, and that key goes into one X25519 sealed box
  (libsodium's `crypto_box_seal`) per reader. Do not add a construction of
  our own, and keep the dependencies to the list in its manifest.
- `Context` (the owner, the item, which part) and the readers are
  authenticated with the text, never stored by the crate: a text moved to
  another item, or with a reader taken away, does not open.
- What it does not promise is in the crate's own documentation (`lib.rs`):
  it does not say who sealed a text or whether it is the latest, and it
  shows the number of readers, the ids of their keys and the length in
  whole blocks. Code that uses it must not claim more.
- The format is held to `tests/fixtures/libsodium.json`, which libsodium
  made by a script that shares no code with the crate. Never make that file
  again to get a test to pass: a change to the format is a new `v`, and the
  old one must still open.
- A secret key is written `dsk1_...` and a public one `dpk1_...`, so neither
  is ever read as the other. A secret key has no `Clone` and no `Serialize`,
  and is in no error and no `Debug` text. The keys in the fixture are for
  that test only.

## `decisions-register`

`crates/decisions-register` is the engine of the decisions register: every
call of `decisions_core::port`, over one SQLite file, with no HTTP in it.
Two things use it and so behave the same: the team's web service (ids
`D-<number>`), and a person's own computer for local decisions that
never leave it (ids `L-<number>`), where a command line tool and the app
call it directly. One engine, two transports.

- `engine/answer.rs` also has `decide_together`: it hands core the people on
  the list and the decisions around the one asked about, and keeps the final
  decision as an answer is kept (`Ctx::keep_answer`). Every history line that
  an override was dropped comes from `Ctx::put`. `decisions.readers` holds
  who reads a decision by name once a colleague is involved, for the log's
  SQL and the change stream.
- `store.rs` opens the file (`SqliteStore`): write-ahead logging (opening is
  refused when it cannot be turned on, as on a network file system), foreign
  keys, a busy timeout, and the tables. `MIGRATIONS` holds one entry per
  schema version; a released entry is never edited, a change is a new entry
  at the end. A file notes which kind of register it is and never opens as
  the other kind.
- SQLite is bundled and built without its memory statistics
  (`LIBSQLITE3_FLAGS` in `.cargo/config.toml`, for the whole workspace). With
  them on, every allocation in every connection takes one process-wide
  mutex, and tests that each open their own store on many threads spend
  their time in the kernel on it. A test in `store.rs` fails when a build
  lacks either option. Do not read `sqlite3_memory_used` or set a SQLite heap
  limit: both need those statistics.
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
- **A caller sees only what core lets them read.** `Register::read` and
  `write` take the caller, and `Ctx` leaves out what they may not read:
  `Ctx::find` and `Ctx::index` are what an answer is made from. `Ctx::held`
  and `Ctx::world` see everything and are for the register's own work,
  never for an answer. What everyone looks at (the roadmap, the feed,
  expectations, questions, runs) goes through `read_team` and `write_team`,
  where only team decisions exist. What is kept about a decision (its
  level, its plan, what its grader is given) is counted with
  `Ctx::index_around`. A read that goes straight to SQL filters by itself:
  the log (`rows::events`), the change stream (`Change::restricted_to`),
  work and the export. When a decision changes its type
  (`change_decision_type`), a line of history made while it was restricted
  stays with its readers (`events.restricted`), everyone who could read it
  until then is told once that it changed (`events.everyone`,
  `Ctx::announce_gone`), and a comment on GitHub not posted yet is dropped.
  `engine/tests/restricted.rs` makes every call as an
  outsider: add a new call there.
- **Each kind of decision stays in its store.** A team register refuses a
  local filing, and a local draft too, so the text of a
  local decision never reaches the service. A local register refuses
  team ones.
- **Expectations are the team register's only.** `engine/expectations.rs`
  refuses every expectation and team call on a local register
  (`Register::team_only`). The engine looks up what core's rules ask about
  (the parent, the team, the cause an explanation names, whether whoever
  it is expected of can sign in) and changes an expectation only through
  `Expectation::from_filing`, `from_filing_by_agent`, `apply` and
  `apply_by_agent`. For both filings and moves `mark_of` checks
  `Caller::is_agent`. Only an agent's device gets a mark with its name
  and the request's optional `thread`. A person's device gets none,
  whatever the request says. A meeting draft confirmed by its owner
  gets none either. Only filings check the daily budget, after checking
  the key and the filing itself. A filing or a move
  adds a change that names the expectation (`ChangeEvent::Expectation`),
  not a line of the team log: its own `exchange` is its history. Teams are
  an admin's to make and remove.
- **Questions are the team register's only**, as expectations are.
  `engine/questions.rs` refuses every question call on a local register.
  It looks up what core's rules ask about (the team, whether whoever is
  asked can sign in, the decisions that wait on the answer) and changes a
  question only through `Question::from_filing`, `Question::apply`,
  `claim_notice` and `release_notice`. The two notice calls need a caller
  with a device (`Caller::computer`). Each asking, move and notice call
  adds a change that names the question (`ChangeEvent::Question`).
- **The roadmap is the team register's only**, as expectations and
  questions are. `engine/roadmap.rs` refuses every roadmap call on a local
  register. It looks up what core's rules ask about across records
  (whether the category exists, whether another epic has the GitHub issue
  or the item, whether a joined decision, question or expectation exists)
  and changes an epic only through `Epic::from_new`, `Epic::from_issue`,
  `Epic::apply`, `join_among`, `Epic::leave`, `Epic::see`,
  `Epic::see_item` and
  `Epic::category_removed`. Its steps take who is changing as a `Source`;
  every call makes them as the person calling. It reads nothing from
  GitHub: `report_epic_issues` takes what an app saw, makes one epic for
  each issue it has none for, and never a second (`epic_imports`
  remembers every issue reported); `report_epic_items` (`reportEpicItems`,
  at most `MAX_EPIC_ITEM_REPORTS` a call, refused whole on any problem,
  `Denied` to an agent's device) notes what an app saw of the issues and
  pull requests in epics on the epic each is in, passes over one in no
  epic, and never changes a state or a version. Both reports keep what was
  seen as seen no later than the register's own clock. Sightings live in the
  epic's own JSON record (`Join::seen`), so there is no table or migration
  for them. Each call adds ONE change
  (`ChangeEvent::Roadmap`), which names the epic when the call changed
  that one epic and nothing else; a report adds it only when something a
  screen shows is different. An answer about one epic is
  `EpicView::one`, with why it slipped; the roadmap's list uses
  `EpicView::of`, without it, through `RoadmapView::read` with the
  caller's login (for `PartDetail::yours` when the read asks for detail).
- **The automatic grouping is core's too.** `engine/grouping.rs` is three
  calls: `claim_grouping` (core's `check_start`, `build_input` from what
  the app sent and the register's own open records, `GroupingRun::start`),
  `complete_grouping` (core's `GroupingRun::accept` and `apply`, everything
  stored in one transaction, as `Source::Machine`) and `fail_grouping`.
  A claim's key is remembered with the filing keys (`Filed::Grouping`).
  All three need a caller with a device, are `Denied` to an agent's device
  and refused on a local register. The engine never applies part of a
  report core refused, and adds no way for the machine to change the
  roadmap beyond core's four steps. Runs are in the `grouping_runs` table
  and in the export, as are the imported issues (`epic_imports`).
- **Runs of roadmap jobs are the team register's only, and core's.**
  `engine/runs.rs` is eight calls: `ask_roadmap_run` (core's
  `qa::ask_of`, `scope_target` and `open_run`; the caller asking again
  while their own run waits or runs gets that run), `list_roadmap_runs`,
  `read_roadmap_run` and `read_qa_coverage` (anyone signed in, an agent's
  device too; the last is core's `QaCoverageResponse::of` over the epics,
  the categories and the `qa_coverage` table (migration 10: one row per
  epic a QA run that answered had in scope, core's `EpicQaRecord`,
  `rows::qa_records`, one small row per epic asked about; no run and no
  input is read), which `complete_roadmap_run` writes in the same
  transaction from core's `record_updates`; it is worked out from the
  runs, so it is not in the export),
  `claim_roadmap_run` (a key remembered with the filing keys,
  `Filed::RoadmapRun`; the input is built at the claim with core's
  `build_input`, and a scope that is gone fails the run, kept, and refuses
  the claim), `complete_roadmap_run` and `fail_roadmap_run` (the holder
  only, while the hold lasts) and `stop_roadmap_run` (the asker only).
  Each gives up a run that waited or ran too long first. Each adds a
  change that names the run (`ChangeEvent::RoadmapRun`, the `roadmap_run`
  column of `events`). Runs are in the `roadmap_runs` table and in the
  export: the record without the input, which has a column of its own and
  is read only for a claim, a report and the export, and the
  columns the reads filter by in SQL (`kind`, `scope` as `epic:R-3`,
  `category:pqai`, `everything` or `everything:mobile`, `run_by`, the stored `state`,
  `ended_at`). Asking reads the scope's open runs; a list reads, per kind
  and scope, only the run asked for last, the caller's open one and the
  one that answered last (`rows::listed_roadmap_runs`).
- **Nudges are the team register's only**, as expectations are.
  `engine/nudges.rs` refuses every nudge call on a local register. A
  person reads and changes only their own settings (`readNudgeSettings`,
  `putNudgeSettings`, both `Denied` to an agent's device), against the
  time zones the service set (`set_time_zones`). For the service's
  sender, `claim_nudges` loads what core's `plan` looks at (the recent
  records and every current welcome's) and stores every planned nudge as
  "sending" in the same transaction, before anything is sent;
  `finish_nudge` notes how the try ended through core (`finish`, `note`;
  a released first try is deleted). `settle_interrupted_nudges`, run once
  when the sender starts, notes what a stop cut off as possibly sent. The
  text of a message is never stored. Removing a person from the list
  deletes their settings.
- **The team's Google client is held in memory, and handed to a person's
  own device only.** `engine/google.rs`: the service gives the register
  the client when it starts (`set_google_client`), and nothing of it is
  ever stored, so it is in no table, no event and no export.
  `read_google_client` (`readGoogleClient`) refuses a local register, an
  agent's device and a feed token (core's table), and a caller without a
  device: a browser session has no use for it. Do not give it to another
  kind of caller, and do not put it in any other answer (not `whoAmI`).
- **Meetings are the team register's only, and their owner's alone.**
  `engine/meetings.rs` refuses every meeting call on a local register,
  answers another person's meeting as `not_found` (whether or not it
  exists), and changes a meeting only through core's `Meeting` methods. A
  confirmation files the record as the owner through the same code as the
  record's own filing call (`file_decision_in`, `file_expectation_in`,
  `file_question_in`), in the same transaction as `Meeting::confirm`, so
  a refused record leaves the draft as it was. A change adds a change
  event that names the meeting (`ChangeEvent::Meeting`), sent to its owner
  only, and never to an agent's device (`Change::visible_to_caller`).
  What is still to erase (the `erase` column: core's `holds_content`) is
  erased on the service's once-a-minute tick (`expire_meetings`). Meetings are left out of the
  export: what is in them is the owner's.
- **Events are only ever added.** Every change gets the next number in the
  `events` table; the change stream and paging read from it. A change to a
  decision by a person raises its version; what a machine observes (a pull
  request's state, the level the rules give) does not.
- **Never more than one unfinished grading job per decision**
  (`Ctx::queue_job`), and a job is queued only when someone asks
  (`Ctx::ask_for_grading`, behind `request_regrade`): no filing, edit,
  observed pull request, answer or bring-back queues one.
- **Secrets are never stored.** A device token, a session id and a sign-in
  id are kept only as their SHA-256 and compared in constant time. The
  token is returned once, by `create_device`. `export` holds no hash.
- **The feed is the team register's only** (`engine/feed.rs`): a local
  register refuses `read_feed` and a feed token. Only an admin makes a
  feed token (`create_device` checks the owner on the list), and it is
  the admin's: taking them off the list revokes it. The engine loads the
  records and pages core's items; every rule about what is in it is
  core's. No table holds it: a device's `kind` column says `feed`, and an
  older build refuses such a row rather than read it as a person's (so
  on one, that admin's device list and `export` fail: the README says
  not to go back past this release).
- **Every call begins with `caller.gate(<the endpoint's name>)`.** That is
  where a caller on an agent's device or a feed token (`Caller::kind`) is
  refused what core's `agent::check_call` refuses. The `Limited` calls hold
  such a caller to more: `update_decision` calls `agent::check_changes`,
  `file_expectation` calls `agent::check_expectation_budget`, and
  `withdraw`, `replace` and `mark_not_a_decision` go through
  `Ctx::close_by_agent` (core's `Decision::close_by_agent`) instead of
  `move_status`. Whether an agent closes one is read from `Caller::is_agent`
  and its device's name from the caller, never from the request, whose
  `thread` counts for an agent's device only
  (`engine/tests/closing.rs`). The engine holds no list of its own: a new call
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
- `feed.rs` answers `readFeed` (mounted by hand in `routes.rs`): the
  engine's page, each item's address on the web page when sign-in (and so
  `DECISIONS_PUBLIC_ORIGIN`) is set, and a weak `ETag` over everything but
  `generatedAt`, so `If-None-Match` gets a `304`. `stream.rs` checks the
  caller's kind itself (`agent::check_call`), as no engine call answers
  the stream: a feed token is refused it.
- `auth.rs` and `github.rs` are "Sign in with GitHub" for browsers, off
  until configured. `limit.rs` is the rate limits, `site.rs` the optional
  static page, `operator.rs` the `person`, `device`, `nudge`, `export` and
  `backup` commands, `config.rs` the `DECISIONS_*` settings. `device create
  --agent` makes the token the `decide` tool holds.
- `backup.rs` is the service's own backups, always on: a copy every 6 hours
  in `DECISIONS_BACKUP_DIR` (`backups` beside the database when not set),
  written under another name, checked, then renamed. Copies older than 7
  days are deleted only after a new one is in place, and only files with
  exactly its own kind of name. `/api/v1/health` gives `lastBackupAt`.
- `nudge.rs` is the sender of Slack nudges: once a minute it asks the
  register which nudges are due (`claim_nudges`), sends each through
  `slack::SlackApi`, and reports how each try ended (`finish_nudge`).
  Trouble that is not one nudge's (the token, Slack's rate limit, Slack
  out of reach) gives every nudge of the pass back and waits. `slack.rs`
  is Slack's Web API as nudges need it: `conversations.open`, then
  `chat.postMessage`, with the bot token (scopes `chat:write` and
  `im:write`), no redirect followed, and every failure told apart by
  whether the message could have gone out. A post with no clear answer,
  or one Slack says may have partly run (`internal_error`,
  `fatal_error`), is `Unknown` and never tried again. Nudges are off
  until `DECISIONS_SLACK_TOKEN_FILE` (or `DECISIONS_SLACK_TOKEN`) holds a
  bot token (`xoxb-`); an empty token file leaves them off, so that a
  Slack problem never stops the register. `serve` gives the register the
  zone database (`nudge::IanaZones`).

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
- **Never send a real Slack message from tests, examples, scripts or by
  hand.** A nudge lands in a real person's Slack and cannot be taken back.
  Slack is behind the `SlackApi` trait and tests use `FakeSlack` in
  `tests/common`; the real client is tested against a stand-in on a
  loopback port (`slack.rs`), and only `SlackClient::new` can point it at
  Slack. Only the service sends to Slack, only nudges, and only to the
  person a nudge is for.
- **The Slack token is a secret like the sign-in one**: in a file or the
  environment, never in the database, an event, the export or the log.
  Never log a nudge's text either: one line per nudge, with its key, its
  kind and how it ended.
- **The team's Google client's secret is one too** (`config.rs`,
  `GoogleArgs`; `DECISIONS_GOOGLE_CLIENT_ID` and its secret in a file or
  the environment). It goes from the settings to the register's memory
  and from there only into the answer of `readGoogleClient`. The log says
  at start whether there is a client, never its id or its secret, and
  `tests/logs.rs` makes the call and fails if the secret is logged. A
  change to these settings updates `deploy/local/` and `deploy/ec2/`, as
  for the other settings; `deploy/ec2/user-data.sh` has to stay under
  EC2's 16,384 bytes of user data.
- **It reads nothing from GitHub for the roadmap either.** What it knows
  of an epic's issue is what an app reported (`reportEpicIssues`), and so
  is where an epic's issues and pull requests stand (`reportEpicItems`,
  `POST /api/v1/epics/observed/items`). Making
  an epic counts against the filing rate limit. The candidates of a
  grouping run come in with `claimGrouping`, from the app that read them;
  the service starts no thread and talks to no model. It only hands a run
  to one computer at a time and applies the report that comes back. The
  same for a "What's left?" run and a QA run: a person asks (from the app,
  a phone or the web page; it counts against the filing rate limit), the
  run waits in the register for a computer of theirs, and the service
  keeps the answer that comes back. It never starts a network or a test.
- **Never log a secret**: no `Authorization` or `Cookie` header, token,
  session id, sign-in code, state, verifier, the client secret or Slack's
  token, and never a query string. `tests/logs.rs` captures the log
  through sign-ins, token calls and a pass of the nudge sender and fails
  when one appears; add new paths to it.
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
- `local.rs`: `LocalRegister`, the local register on this computer:
  `decisions_register::Register` with `StoreKind::Local`, each call on a
  blocking thread. It acts as one login, on a device of one kind.
- `outbox.rs`: `Outbox`, a SQLite file of the filings the service could
  not be reached for. `flush` sends them oldest first.
- `hub/`: `Hub`, the one object the app and the tool use. It routes by id
  and visibility (`L-` and `local` to this computer, `D-` and `team`
  to the service; job, action and draft ids that start with `lj_`, `la_`,
  `li_` to this computer), merges lists from both stores (`hub/merge.rs`
  documents the cursor of a merged list), follows changes in both
  (`hub/changes.rs`), and moves a local decision to the team
  (`hub/team.rs`).
- `paths.rs`: where the files are (`decisions/` in the app's config
  folder: `local.sqlite3`, `outbox.sqlite3`, `settings.json`,
  `agent-token`) and how the address and the token are found
  (`DECISIONS_URL`, `DECISIONS_TOKEN`, then the files).
- `fake.rs`, `fixtures.rs`, `testing.rs` (tests, and the `testing`
  feature for the tests of crates that build on this one): a scripted
  transport, and the real service run in process behind the transport.

Rules that must not be broken:

- **The text of a local decision never reaches the service.** A
  filing goes where its visibility says, an `L-` id is only ever asked of
  this computer's register, and the one way out is moving it: a person's
  hub runs `Hub::change_decision_type` (`Hub::move_to_team`) (an agent's is refused by `check_person`),
  an agent's runs `Hub::move_to_team_by_agent`, which asks core's
  `check_move_by_agent` and then asks the service whose token it is, both
  before a word is sent. The two share `carry_to_team`: the filing carries a
  key made from the local decision, so a retry files it once and
  finishes one that stopped half way. `MoveStopped::reach` says whether the
  team may be able to read it already: never report a lost answer as "not
  moved", and never say of a refused one that the team cannot read it (an
  earlier try may have filed it). Nothing of a move is ever queued. The other
  way (`Hub::keep_locally`) is a person's only: the copy is filed here first,
  then the service's is withdrawn, and the copy is closed again when the
  service refuses, so that there are never two open ones.
- **Nothing is sent before the address is checked**, and no redirect is
  followed: a token is never carried to an address the person did not
  give, or in the clear across a network.
- **Expectations, questions, the roadmap, the feed and Slack nudge
  settings go to the team's service only** (`Hub::team`): the calls are in
  `local::NOT_LOCAL`, nothing of them is kept on this computer, and none
  waits in the outbox. `Hub::feed` reads the feed; nothing of this
  computer's register is ever in it. `Hub::report_epic_items` is among
  them too. The three grouping calls
  (`claim_grouping`, `complete_grouping`, `fail_grouping`) are among them.
  The `decide` tool makes none of them: an agent's device is refused all
  three, and both nudge settings calls. The eight calls of runs of
  roadmap jobs (`ask_roadmap_run`, `roadmap_runs`, `roadmap_run`,
  `claim_roadmap_run`, `complete_roadmap_run`, `fail_roadmap_run`,
  `stop_roadmap_run`, `qa_coverage`) are the team's service's only too;
  the tool reads them (`roadmap_runs`, `roadmap_run`, `qa_coverage`) and
  makes none of the others. So are the six meeting calls
  (`file_meeting`, `meetings`, `meeting`, `edit_meeting_draft`,
  `confirm_meeting_draft`, `discard_meeting_draft`): a meeting is its
  owner's alone, and an agent's device is refused every one. And so is
  `Hub::google_client` (`readGoogleClient`): the team's Google client is
  the team's service's to hand out, to a person's own device only, and
  whoever calls it keeps the answer in memory, never in a file or a log.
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

- `cli.rs` is the command line, `app.rs` each command (`moving.rs` moving
  one to the team), `mcp.rs` the same
  commands as MCP tools on standard input and output (JSON-RPC 2.0,
  written by hand), `links.rs` how a link is written (and what
  `epic find --item` takes), `keys.rs` the key a filing is made with,
  `guide.rs` what an agent is told and a filing to copy, `render.rs` the
  plain text of every record, `search.rs` how `find` looks among
  expectations, questions and epics, `output.rs` what is printed and the
  exit codes, `reach.rs` every call of the contract the tool makes.
  `src/tests/records.rs` holds the tests of the commands for the other
  records and seeds them as people, never as the tool;
  `src/tests/closing.rs` those of closing a decision.

Rules that must not be broken:

- **The tool cannot decide.** There is no command, no MCP tool and no
  code path for confirming a plan, deferring, resuming, or settling an
  inbox draft, and none may be added. The one answer it records is the one
  its person gave it: `decide answer` (`App::answer`, no MCP tool), for a
  decision kept on this computer only, at the version that was read, with
  `--option` or `--other` and the person's words in `--person-said`. An id
  of the team's register (`D-`, `S-`) is refused before anything is sent,
  so `recordOutcome` never reaches the service from the tool; core holds
  the same limit ("Answering by an agent"). Report the mark from what came
  back (`answer_receipt`). The guide, the skill and the rule in
  `agent/rules/` say: only the person's own answer, in their words, never
  the agent's pick or a guess; a team or restricted decision is recorded
  by the person in PR Status. Keep all of them saying it.
  `reach::RECORDS_AN_ANSWER` is the one name `reach::ANSWERING_WORDS`
  lets through. `src/tests/answering.rs` holds its tests. The tool opens
  the hub as an agent's device
  (`DeviceKind::Agent`), and `decide setup` refuses to store a token of a
  person's device. `reach::REACHES` lists every call it makes; a test runs
  every command and every tool and fails when the tool reaches a call that
  is not listed, or one core's table denies an agent.
- **Agents can close a decision their person asked to have closed.**
  `withdraw`, `not-a-decision` and `replace` (`decisions_withdraw`,
  `decisions_not_a_decision`, `decisions_replace`) share `App::close`, for
  both registers. A version and a reason are required, and the thread is
  sent along. For a team decision check `whoAmI` first, because
  `DECISIONS_TOKEN` can override setup: an agent's device and the
  configured login (`App::check_sender`, which moving an expectation uses
  too). Send one call, never through `edit` and never at a newer version.
  A team decision is never sent with an `L-` id as its replacement, and a
  replacement in the other register is read before the close. Report the
  mark from what came back (`close_receipt`). Which decisions may be closed
  is core's to say, never the tool's. The guide, the skill, the rule in
  `agent/rules/` and the tools' descriptions say: only when the person asked
  for it, never on the agent's own judgment, never as a way to answer one
  or to get around waiting. Keep all of them saying it.
  `reach::ANSWERING_WORDS` no longer holds these three names, and `close`
  stays on it.
- **Agents can move a decision to the team when their person asked for that
  one.** `move` (`decisions_move`) and its preview (`move --preview`,
  `decisions_move_preview`) are `moving.rs`: `App::move_decisions` and
  `App::preview_moves`. Each decision is named by its id and the version
  that was read (`L-3@2`); there is no "all" and no filter, and `--to` is
  required, `team` or `restricted` (`Destination`), with no default. The hub is asked for one at a
  time, and each has a result of its own: `moved`, `alreadyMoved`,
  `notMoved`, `noAnswer`, `notFinished` or `notTried` (after the service
  stopped answering). A command that did part of it is a `Failure` with a
  `report`: both are printed, and with `--json` one document holds
  `decisions` and `error`. The preview asks the service nothing and prints
  every text as it is, each line set off with `|`. The guide, the skill, the
  rule in `agent/rules/` and the tools' descriptions say: only when the
  person asked for that decision to be moved, never on the agent's own
  judgment, after reading the full text; and one that holds, or may hold, a
  security finding that is not public goes to the whole team only after the
  person confirmed that one by name. Keep all of them saying it.
- **Agents can set and move expectations.** `expectation set`
  (`expectations_set`, `App::set_expectation`) sends one `fileExpectation`
  with the thread and a key made from the thread, party, day and words
  (`keys::expectation_key`). Agents may set ten a person a day.
  `expectation move` and `expectations_move` share `App::move_expectation`.
  Require a positive version from the read. Reject local decision causes
  before any call. MCP checks for unused keys even in `because`. Check
  `whoAmI` before every move because `DECISIONS_TOKEN` can override setup.
  Require an agent device and the configured login. Send one
  `moveExpectation`, never through `edit` and never at a newer version.
  Report the mark from the returned step. The guide and skill require
  the person's instruction, for this move or as a standing instruction.
  Otherwise the `expectation`, `question`, `epic`, `category` and `team` commands and
  their MCP tools (`expectations_*`, `questions_*`, `epics_*`,
  `categories_list`, `categories_whats_left`, `teams_list`) only list,
  read, trace and find (`epic list --area` and the `area` of `epics_list`
  only filter a read; `epic list` and `epic read` show each epic's areas,
  its progress and where each item stands), `whats-left`
  (`epics_whats_left`, `categories_whats_left`) reads the latest answer a
  person asked for, and `epic qa` (`epics_qa`) what the latest QA run a
  person asked for showed of an epic. `run read` (`runs_read`) reads one
  run: where it stands and its answer; the coordinator thread of a QA run
  reads its own with it between steps, and stops when it says stopped.
  Nothing in the tool asks for, takes or stops a run.
  `reach::REACHES` names both expectation writes. No command or tool
  writes a question or the roadmap. Do not open another write on a
  question or the roadmap without a decision of its own. These records
  live only in the team's service. Nothing waits in the outbox. The
  register has no search for them, so `find` reads at most
  `app::FIND_PAGES` pages of 200 and matches words as the register's
  `findDecisions` does (`search.rs`), never as a rule about a record.
- **Unsure means restricted.** `--team`, `--restricted` and `--local` win;
  without one the filing's own `visibility` is used; a filing that does not
  say is restricted, which is `NewDecision`'s own default (decided on
  2026-12-27, also for a security finding that is not public). Do not add a
  default that shows a filing to the whole team, and never keep one on this
  computer by itself when there is no service: say so, and let whoever
  files it say `--local`.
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
  The commands whose contract entry says "Desktop only" answer
  `not_allowed` on a phone.
- `types.rs`: the types the UI defines itself (`ActionView`,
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
- Expectations and teams: the eight commands at the end of `api.rs` and
  `commands.rs` (`decisions_expectations`, `decisions_expectation`,
  `decisions_file_expectation`, `decisions_move_expectation`,
  `decisions_trace_expectation`, `decisions_teams`, `decisions_put_team`,
  `decisions_remove_team`). Each is one call on the hub, to the team's
  service only: nothing of an expectation is kept on this computer or
  waits in the outbox. Without the service they answer `unavailable`, or
  `unauthorized` when signed out. Their change events reach the UI through
  the same `decisions-changed` feed. Two more are desktop only and go to
  the runner (below): `decisions_expectation_tasking` reads what "Task an
  agent" has to offer for one expectation (T3 Code's projects on this
  computer, those of the T3 Code on another computer when its sign-in can
  start threads, and the threads this computer started for it), and
  `decisions_task_expectation` starts one thread for it, here or there
  (`TaskTarget`).
- Questions: `decisions_questions`, `decisions_question`,
  `decisions_file_question` and `decisions_move_question` are each one
  call on the hub, to the team's service only, as the expectation commands
  are. `decisions_prepare_question` is the fifth desktop-only command: it
  asks no question, and hands the request to the runner, which starts one
  thread (below). Telling a question's threads the answer is no command at
  all: the runner does it on its pass.
- The roadmap: `decisions_roadmap`, `decisions_epic`,
  `decisions_create_epic`, `decisions_update_epic`, `decisions_join_epic`,
  `decisions_leave_epic`, `decisions_put_category` and
  `decisions_remove_category` are each one call on the hub, to the team's
  service only, as the question commands are.
  `decisions_group_roadmap_now` ("Group now") is the sixth desktop-only
  command: it hands the request to the runner, which claims a grouping run
  and starts its one thread (below). There is no command that hands a
  report in: only the runner does. "What's left?":
  `decisions_ask_roadmap_run`, `decisions_roadmap_runs`,
  `decisions_roadmap_run`, `decisions_stop_roadmap_run` and
  `decisions_qa_coverage` are each one call on the hub, to the team's
  service only, on any device; on a desktop asking also tells the runner
  to look at once (`RunnerSide::look_for_roadmap_runs`). There is no
  command that takes, hands in or fails a run: only the runner does.
- Slack nudges: `decisions_nudge_settings` and
  `decisions_put_nudge_settings` are each one call on the hub, to the
  team's service only, on a desktop and a phone alike. The app sends no
  nudge: the team's service does.
- Meetings: `decisions_meetings`, `decisions_meeting`,
  `decisions_edit_meeting_draft`, `decisions_confirm_meeting_draft` and
  `decisions_discard_meeting_draft` are each one call on the hub, to the
  team's service only, on any device. `decisions_bring_in_meeting`,
  `decisions_meeting_queue`, `decisions_forget_meeting`,
  `decisions_draft_meeting` and the four `decisions_google*` commands are
  desktop only: they hand the request to
  the runner, which keeps the meeting text and the Google sign-in. There
  is no command that hands a meeting in: only the runner does, after its
  thread drafted it.
- `observe.rs`: after each snapshot, reports the state and head commit of
  the pull requests decisions link to. A linked pull request the snapshot
  does not hold is read from GitHub in ONE small query
  (`github/decisions.rs`), each at most every five minutes and never again
  once seen merged or closed. Watch the rate limit when touching it.
- `roadmap.rs`: the import of the roadmap, beside `observe.rs` and run
  after it on each snapshot. For each tracked project it reads the issues
  labelled `model::ROADMAP_EPIC_LABEL`, open and closed, in ONE small
  query (`github/roadmap.rs`: at most 100, the ones that changed last
  first), at most every thirty minutes a project, and five minutes after
  a read or a report that failed. It reports them with
  `Hub::report_epic_issues`. Only while GitHub could be read, the service
  is set up and connected, and the viewer is signed in to it. Read-only
  on GitHub: no command, and nothing in this feature, ever writes there.
  Its one log line holds counts and nothing from an issue. Watch the rate
  limit when touching it.
- `items.rs`: where the issues and pull requests of epics stand, run
  after `roadmap.rs` on each snapshot, under the same conditions. A pass
  runs at most every `ITEMS_EVERY` (five minutes) and reads the whole
  roadmap from the register once (`show: All`: done and dropped epics
  count in a category's progress, so their items are read too). A pull
  request the snapshot holds is open with its title, as of the snapshot's
  own time (`Snapshot::generated_at`), whatever the register holds of it,
  so a reopened one is corrected: no query. Every other issue or pull
  request of any epic that is not known done or dropped is read in batched
  GraphQL queries (`github/roadmap.rs`, `GitHubClient::epic_item_states`:
  an alias per repository and per number, `decisions::BATCH` (50) a query,
  no connection, so each query costs one point of the 5,000 an hour), at
  most `MAX_ITEM_QUERIES` (four) a pass, those of open epics first, each
  item at most every `ITEM_READ_EVERY` (thirty minutes), and never again
  once seen done or dropped. The items of a closed epic cost the same as
  an open one's until each is settled. An item GitHub gave nothing for
  `MISSES_BEFORE_BACKING_OFF` (three) times in a row (deleted, transferred,
  joined as the other kind, or in a repository the viewer cannot read) is
  read at most every `MISSING_ITEM_READ_EVERY` (a day) after, and stays
  "Not read yet". An item counts as asked only once GitHub answered and
  the register took its report; one in a failed query or a refused report
  is asked again on the next pass. A reopened issue, and a reopened pull
  request the snapshot does not hold, keep their done or dropped state.
  Only what differs from what the register holds is sent, with
  `Hub::report_epic_items`, and each entry passes core's check first, so
  one odd answer never refuses a whole report. One GitHub reads as the
  other kind (an issue joined as a pull request) is left out. Its one log
  line holds counts. Read-only on GitHub.
- `github/roadmap.rs` also reads the candidates for a grouping run
  (`GitHubClient::roadmap_candidates`): the open issues and the open pull
  requests of one project, one small query each, at most 100 of each (one
  page), with the title, label names, milestone title,
  `authorAssociation` and `updatedAt`. Never a body, a comment or a
  description: do not add one to the query. `trusted_candidates` keeps
  only what core's `is_trusted_author` allows, counts the rest and drops
  it, title and all, and cleans what it keeps with core's `clean_title`.
  It is read only when the runner is about to claim a grouping run
  (`Engine::roadmap_candidates`), never on a sync.
- `source.rs`: the seams (`AppSide`, `HubBuilder`, `DecisionsEvents`,
  `RunnerSide`), as `sync/source.rs` is for the engine.
- `runner/` (desktop only, off by default): takes the grading jobs someone
  asked for (when "Run the gradings asked for on this computer",
  `gradeNewDecisions`, is on; the key keeps its old name) and the
  actions of confirmed answers and carries them out. `grading.rs` starts a
  grading thread with the brief in `grader_brief.md` and the grading schema,
  on the model of the tier the claimed job names (`config::grader`) and at
  the job's effort, follows it and hands in its report with the model that
  ran; `actions.rs` sends messages, starts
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
  A register that could not answer just now is not a "no":
  `decisions_client::can_wait` is the one place that says which failures
  pass by themselves (no answer, `unavailable`, `rate_limited`), and after
  one the runner keeps what it holds (a report, the note that an action
  ran, a claim) and tries on a later pass. Only another refusal means the
  job, action or run is no longer this computer's.
  A place in the day's cap is taken before a thread is started
  (`RunnerState::take_start`, one step under the state's lock) and given
  back only when the start certainly did not happen, so starts that run
  side by side cannot go over it.
  `expectations.rs` is "Task an agent" (`RunnerSide::task_expectation`,
  when the person asks): the switch, the note's length, then the
  expectation read from the team's service (never what the UI held), which
  must be open and expected of the viewer or of a team they answer for;
  the folder must be one of T3 Code's own project roots, exactly; its
  default base; the daily cap as a prepared question counts it; then ONE
  `start_thread` with the grader's provider and top model at effort `high`,
  no output schema, and the brief in `expectation_brief.md`. What the
  expectation says was written by someone else, so it goes into the brief
  as JSON in the one fenced block the brief calls data, with the person's
  note beside it (`brief::render_expectation`), and a test holds the
  brief's rules: the thread may make its person's moves on that one
  expectation (`deliver` only when all of it is done and verified,
  `counter`, `agree`, `ask`, `explain`; never `decline`) and on no other,
  sets none, and outside those moves never gives its person's word. It
  makes them with `decide`, so the register marks each as an agent's;
  the runner itself writes nothing to the register.
  The thread is noted in the state file (`RunnerState::tasked`, a
  `TaskedExpectation`; without a thread when the start gave no clear
  answer), which is what `RunnerSide::expectation_tasking` lists.
  With `TaskTarget::OtherComputer` the same checks run, then the project
  must be one that T3 Code on the other computer lists, by its id
  (`AppSide::t3_remote_projects`, read with `t3_project_list` each time
  the form opens and again before the start; nothing of it is cached), the
  brief names that computer and says the base is the project's default
  branch (T3 Code there picks it), and the start goes through
  `AppSide::t3_remote_start`. The note keeps the computer's label
  (`TaskedExpectation::environment`).
  `questions.rs` is the two things the runner does for questions.
  Preparing one as a decision (`RunnerSide::prepare_question`, when the
  person asks): core's own checks of the question, the T3 project of the
  repository (none: refused with one sentence), its default base, the
  daily cap of started threads as a prepared-work start counts it, then
  ONE `start_thread` with the grader's provider and top model at effort `high`,
  no output schema, and the brief in `question_brief.md`. That brief is an
  instruction a model follows: what the person typed goes into it as JSON
  in one fenced block the brief calls data (`brief::render_question`
  writes it so that nothing typed can end the block or pass for a
  placeholder), and a test holds its rules. Telling threads the answer
  (`tell_answers`, on every pass): for the viewer's own answered questions
  that name threads, core's claim first, then one `send_message` a thread,
  each noted in the state file before it is sent (`NoticeNote`); the claim
  is given back when nothing went out; `MAX_ATTEMPTS` tries with
  `ACTION_RETRY_AFTER` between; a thread that may have got the message is
  never sent it again. The pass asks the register only for the questions
  whose threads are still to be told (`needsTelling`), and reads by id the
  ones this computer took and has not finished.
  `follow.rs` is how a thread started for a report is followed, for a
  grading, a grouping, a draft and a roadmap run alike: one look
  (`Runner::look`, which gives a thread up after its `Watch::give_up`, as
  `Seen::GaveUp` when it may still be at work),
  and the ONE request to hand the report in again (`Runner::ask_again`),
  the only place `T3Actions::request_output` is called from.
  `grouping.rs` groups the roadmap, only while both
  `RunnerConfig::enabled` and `RunnerConfig::group_roadmap` are on. On a
  pass, with no run of its own in flight and nothing asked in the last
  hour: it notes the time, checks the day's cap of started threads, finds
  the T3 project of the first tracked project that has one, asks the
  register whether a run may start (one read), and only then reads the
  candidates from GitHub and claims the run. "Group now"
  (`RunnerSide::group_roadmap_now`) does the same at once, asked by the
  person. Then ONE `start_thread`: the grader's provider and top model, effort
  `high`, the grouping schema as output schema, and the brief in
  `grouping_brief.md` with core's `GroupingInput` as JSON in one fenced
  block (`brief::render_grouping` writes it so that nothing in a title can
  end the block). The brief is an instruction a model follows: it calls
  the block data, forbids every tool, and a test holds its rules. The run
  is noted in the state file before the start, and that the thread is
  being started is noted before T3 Code is asked, so a run never gets two
  threads: one found after a restart with no thread is failed, not
  started again. The thread is followed through `follow.rs`, given up
  after two hours, and its report is handed in with `complete_grouping`,
  or the run is failed with one plain sentence that holds nothing the
  report said. No `send_message` is ever made for a grouping. The state
  file and the log hold no title and no report.
  `meetings.rs` drafts from meetings, only while both
  `RunnerConfig::enabled` and `RunnerConfig::draft_meetings` are on. A
  meeting arrives pasted (`decisions_bring_in_meeting`) or read from
  Google Meet on a pass. One from Google carries `needs_approval` and is
  not in line at all until the person presses "Draft it"
  (`decisions_draft_meeting`, `Runner::approve`): its text holds the words
  of whoever was in the meeting, and the drafting thread has the tools
  every T3 Code thread has. Each waits in `meeting_queue.rs`: the ONE place a
  meeting's text is kept, `decisions-meetings.json` in the app's data
  folder, written owner-only (0600) under the queue's lock, deleted when
  it cannot be read or written, never the state file, a register or the
  log. (The drafting thread in T3 Code keeps the text in its own history,
  as every thread does; PR Status never changes T3 Code's threads.) On a pass, with no meeting being drafted: the day's cap, the T3
  project of the first tracked project that has one, one cheap read that
  the team's service can take drafts, the people and teams, then ONE
  `start_thread` (the grader's provider and model, effort `high`, the
  drafting schema as output schema, the brief in `meeting_brief.md` with
  core's `DraftingInput` as JSON in one fenced block, written by
  `brief::render_meeting` so that nothing in the text can end it). That
  the thread is being started is noted in the queue file before T3 Code is
  asked; one found after a restart with no thread is failed, never started
  again. A start that certainly did not happen gives its place in the cap
  back and is tried again after `ACTION_RETRY_AFTER`, three times in all.
  The thread is followed through `follow.rs`. Its report is checked with
  core's `check_report`; the text is deleted at that moment, and only the
  checked drafts wait, in the queue file, until `file_meeting` (with the
  meeting's own key, so a retry files it once) is taken, and only as the
  person they were drafted for (`QueuedMeeting::owner`): read GitHub as
  someone else meanwhile, and they are not handed in. A meeting is
  deleted, whatever became of it, `meeting_queue::KEEP_FOR` (a day) after
  it arrived, on every pass, with the switches on or off. Its log lines
  hold ids and counts, never a title, a quote or the text.
  `roadmap_runs.rs` takes runs of roadmap jobs ("What's left?" and QA),
  only while both `RunnerConfig::enabled` and the kind's switch
  (`RunnerConfig::answer_whats_left`, `RunnerConfig::run_qa`) are on; a run held here is followed
  to its end whatever the second switch says. What differs between kinds
  is in `Kind` and the functions beside it (switch, model, effort,
  give-up time, free disk needed, brief, schema, request to hand in again,
  stop message); a new kind adds an arm to each. On a pass, with no run of that kind held here, at most
  once a minute (`RUNS_ASK_EVERY`) or at once after the person asked on
  this computer: one read of the runs that wait for the person's
  computers (`waiting`), then for the oldest this computer can answer:
  the day's cap (a run is not taken while it is used up), T3 Code's
  project of the run's repository and its clone's default branch (a run
  this computer cannot answer is not claimed: it waits for another
  computer of the person's, and the next is looked at), the claim with a
  key noted in the state file first (`RoadmapRunsNote::claim`; while a
  claim has no answer it is the only one made, so its key is never
  replaced), the run noted (`RoadmapRunThread`, `claimed_at` the
  register's `started_at`; no thread is started when less than the
  thread's give-up time is left of the hold, and the run is failed), and
  ONE `start_thread`: the grader's provider and
  STANDARD model, effort `high`, the "What's left" schema as output
  schema, a new worktree of the repository's default branch in its T3
  project, the title `What's left: R-3` (ids only), and the brief in
  `whats_left_brief.md` with core's input as JSON in one fenced block
  (`brief::render_whats_left`). The brief lets the thread read its
  worktree, `git log` and GitHub through `gh` (issue, pull request and
  search views of the input's repositories), and forbids every write, any
  other network call, `decide`, `t3` and sub-agents; a test holds its
  rules. That the thread is being started is noted before T3 Code is
  asked; one found after a restart with no thread is failed. The thread
  is followed through `follow.rs` and given up after two hours. While it
  works the run is read back from the register every
  `RUNS_CHECK_EVERY`, at once after a `roadmapRun` change of it
  (`RunnerSide::roadmap_run_changed`), and before a waiting run of its
  kind is passed over: once it no longer runs there (stopped, given up,
  ended elsewhere) it is dropped, and this computer is free.
  Before asking it again the run is read: one the person stopped is asked
  nothing and dropped, and a report the register refuses because the run
  is over is dropped too. No `send_message` is ever made for a "What's
  left?" run. The state file and the log hold ids only.
  A QA run differs in this. Before the claim, the free space of the
  disk of dashpay/platform's T3 project is read (`ProjectSource::
  free_bytes`); under `QA_MIN_FREE_BYTES` (150 GB) the run is claimed and
  failed with a sentence that says how much was free. Its thread runs
  core's `QA_MODEL` (with the grader's provider), effort `high`, the QA
  schema, the title `QA: R-3` / `QA: pqai` / `QA: everything`, and the
  brief in `qa_brief.md` with core's `QaInput` (`brief::render_qa`, which
  also writes the run's id for `decide run read`), on a worktree of the
  branch the person named (failed when the clone has no such remote
  branch, `ProjectSource::branch_ref`), else core's suggested branch when
  the clone has it, else the default branch. It is given eight hours
  (`QA_GIVE_UP`). Stop is cooperative, because no `t3` subcommand
  interrupts a thread: the brief tells the coordinator to read its run
  between steps and stop when it says stopped or failed; when the runner's
  read-back of a held run (at once on a change of it, else every five
  minutes) finds a QA run stopped, or when its eight hours run out while
  its thread may still work (`follow.rs`'s `Seen::GaveUp`; the run is then
  failed in the register, told again on a later pass when the register
  cannot answer, `RoadmapRunThread::failing`), it marks it
  (`RoadmapRunThread::stopped`) instead of dropping it, sends ONE fixed
  message (`brief::QA_STOP_MESSAGE`, noted as `stop_sent` before it is
  sent, only while both switches are on; once per run, whichever came
  first), keeps the run held so no second QA run starts beside it (the
  read-back before a waiting run is passed over skips a stopped one), and
  drops it, handing nothing in, once the thread is no longer at work, or
  an hour past the run's lease whatever the thread does
  (`STOPPED_HELD_PAST_LEASE`). `qa_brief.md` is an instruction a model follows: a
  local network only, no key but the local network's own, test only (no
  commit, push, pull request, issue, comment, decision, fix thread or QA
  record), not the qa-fix-loop skill's scripts or QA home, sub-agents for
  the devices only, its own dashmate home (`DASHMATE_HOME_DIR`, never
  `~/.dashmate`) and the released helper image's tag put back at teardown,
  a network reused only for the commit it was set up from, debug info off
  and only the current tree kept, Docker quit only with `docker desktop
  stop`, no seed-backup screen read and no Kotlin wallet made; a test
  holds its rules. Its steps follow a trial of
  this recipe on the owner's Mac Studio (CI's images of the commit, the
  branch's own dashmate, three nodes; Core SPV cannot sync on three
  nodes, so rows that need Core funds are blocked).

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
- **A phone keeps no register and writes no file for decisions.** Nor
  any meeting text: bringing a meeting in is desktop only.
- **A meeting's text stays on the computer it was brought in on**, in
  the queue file only, and is deleted within a day whatever happens. Only
  checked drafts, each with its short quote, are ever sent, and only to
  the team's service.
- Tests build the hub over the real service run in process
  (`decisions::testing::FakeHubs`, on `decisions-client`'s `testing`
  feature) and fake the rest. They never reach a real decisions service,
  GitHub or T3 Code.

## The Decisions area (`src/decisions/`)

- `types.ts` mirrors `crates/decisions-core` field for field. Types marked "Defined by the UI" have no core counterpart yet. Change core first.
- `api.ts` is the only file in the area that talks to a backend. It holds `DecisionsApi`, the Tauri command contract table (`TAURI_CONTRACT`, one `decisions_*` command per method, plus the `decisions-changed` event), the Tauri implementation, and the HTTP implementation for the web page (core's routes under `/api/v1` on the same origin, the cookie session, `EventSource` on the stream). `ROUTES` copies core's `api/routes.rs`; a test reads that file and fails when they differ. `backend.ts` chooses Tauri or the mock; `web/main.tsx` builds the HTTP backend.
- The mock (`mock/`) is the backend in a browser and in tests. Its `engine.ts` copies core's rules; only the mock may use it. The UI shows what the backend's `DecisionView` says and never works out importance, order, letters, next statuses or a plan's summary itself.
- State lives in `state/store.ts` (`useDecisions`); without a `DecisionsProvider` the hooks read an inert store, so screens and tests that do not wire the area in see nothing of it. Every edit passes the version the person was looking at; on `version_conflict` the store reads the decision again and keeps one sentence in `notices`.
- Navigation is `decisionScreen` in the app store (`nav.ts`); the web page mirrors it into the hash (`#/needs-me`, `#/expectations`, `#/questions`, `#/roadmap`, `#/meetings`, `#/goals`, `#/d/D-12`, `#/e/E-7`, `#/q/Q-3`, `#/r/R-3`, `#/m/M-4`, `#/log`, `#/inbox`).
- A decision an agent closed (`Decision.closedByAgent`, a `ClosedByAgent`, absent on one a person closed) shows "Closed by an agent" (`ClosedByAgentTag` in `Marks.tsx`, on `DecisionRow` and in the head of `DecisionPage`), and its page has "Why it was closed" with the reason, for whom, the device and the thread. The words are `closedByAgentText` and `closedByAgentSource` in `lib/text.ts`, held to core's `ClosedByAgent::label` by its test. The history line is the backend's own. The app sends no `thread` and no reason for a replacement. The mock's D-7 was closed by an agent.
- A decision an agent moved from its decider's computer (`Decision.movedByAgent`, a `MovedByAgent`, absent otherwise) says so on its page only, as the fact "Moved here" (`movedByAgentText` and `movedByAgentSource` in `lib/text.ts`, held to core's `MovedByAgent::label` by its test): it is still open, and a tag on every row after a clean-up would say little. The app sends no `moved`, so what a person moves carries no mark. The mock's D-23 was moved by an agent.
- Expectations: `types.ts` mirrors core's `expectation/` and `api/expectations.rs` name for name (`Expectation.setByAgent`, a `SetByAgent`, is absent on one a person set). One an agent set shows "Set by an agent" (`SetByAgentTag` in `Marks.tsx`, on `ExpectationRow` and in the head of `ExpectationPage`, whose facts add "Set by" with the device and the thread); the words are `setByAgentText`, `setByAgentTitle` and `setByAgentSource` in `lib/expectationText.ts`, held to core's `SetByAgent::label` by its test. The exchange and trace name the agent with `Step.setByAgent` and `Explanation.setByAgent`. `stepAgent` uses the record's mark for an older first step. `stepAgentTitle` gives the device and thread next to the visible attribution. The app sends no `thread`. The mock's E-4 was set by an agent (`fromFilingByAgent`) and E-5 has an agent's counter (`applyMoveByAgent`). The mock's rules are `mock/expectationEngine.ts`, a port of core's filing, `moves.rs`, `trace.rs` and `ExpectationView::of`; its test replays core's fixture move by move, so change it together with core. `mock/expectations.ts` holds the made-up data (built through those rules) and the calls; `mockApi.ts` loads it on first use, which keeps it out of the main chunk. The screens show the backend's `ExpectationView` as it is sent: `standing`, `waitsOn`, `criticalForMe`, `moves` and the trace are never worked out in the UI.
- Expectation screens: `components/Expectations.tsx` (the list; its sections and the ↳ nesting are `lib/expectationList.ts`), `ExpectationRow.tsx`, `ExpectationPage.tsx`, `ExpectationMoves.tsx` ("Your move" and the form of each move that carries text or a date), `NewExpectationDialog.tsx`, "Expectations that need you" at the top of `NeedsMe.tsx`, and Teams in `SettingsDialog.tsx`. Their words are `lib/expectationText.ts`; a test reads core's `label` functions and fails when they differ. In the store: `expectationList`, `needsMeExpectations`, `expectations`, `subExpectations`, `traces`; an `expectation` change event reads them again. When the team's service does not answer, the screens show the one line `EXPECTATIONS_NEED_SERVICE`, never a dialog.
- "Task an agent" is the section "Agent" on an expectation's page (`components/TaskAgent.tsx`), below "Your move" and never one of its buttons: the moves are core's. It is shown only where `features.taskExpectation` is true, in the app and not on a phone, for an open expectation that is expected of the viewer, and only once `expectationTasking` listed at least one T3 Code project, on this computer or on the other one (`projectOptions`; the list is grouped by computer only when both have projects, and a request names which with `on`). It lists the threads this computer started for it, and its form takes the T3 Code project (started on `suggestedProject`: the clone of the expectation's repository, else of one it is about, else the only one) and a note. The start button is not usable while the runner's switch is off (`TASK_NEEDS_RUNNER`). The list and the form's state are the component's own, not the store's.
- Questions: `types.ts` mirrors core's `question/` and `api/questions.rs`, with `Question` in front of the names an expectation also has (`QuestionState`, `QuestionStep`, `QuestionMove`) and `QuestionAnswer` for core's `question::Answer`. The mock's rules are `mock/questionEngine.ts`, a port of core's asking, `moves.rs`, `notice.rs` and `QuestionView::of`; its test replays core's fixture move by move, so change it together with core. `mock/questions.ts` holds the made-up data and the calls, and `mockApi.ts` loads it on first use. The screens show the backend's `QuestionView` as it is sent: `waitsOn`, `needsMe` and `moves` are never worked out in the UI.
- Question screens: `components/AskedQuestions.tsx` (the list; its sections are `lib/questionList.ts`), `QuestionRow.tsx`, `QuestionPage.tsx`, `QuestionMoves.tsx` ("Your move": one button per choice, and the forms), `AskQuestionDialog.tsx`, and "Questions for you" on `NeedsMe.tsx`, below the expectations and above the decisions. Their words are `lib/questionText.ts`; a test reads core's `label` functions and fails when they differ. In the store: `questionList`, `needsMeQuestions`, `questions`; a `question` change event reads them again. Without the team's service the screens show the one line `QUESTIONS_NEED_SERVICE`. These are not "Ask the grader" (`components/Questions.tsx`, below), which is a question put to a grading thread: do not merge or rename the two.
- "Have an agent prepare it as a decision" is a switch in `AskQuestionDialog.tsx`, offered only where `features.prepareQuestion` is true and the layout is not a phone, and usable only while the runner's switch is on (else disabled, with `PREPARE_NEEDS_RUNNER`). With it on the form calls `prepareQuestion` and files no question. The threads to tell are offered in the desktop app only, too.
- The roadmap: `types.ts` mirrors core's `roadmap/` and `api/roadmap.rs`, with `Epic` or `Roadmap` in front of the names another record also has (`RoadmapSource`, `EpicItem`, `EpicJoin`, `EpicHeld`, `EpicObserved`, `EpicSkipped`, `EpicStateKind`, `RoadmapArea` for core's `Area`, with `ROADMAP_AREAS` its order). The mock's rules are `mock/roadmapEngine.ts`, a port of core's `mod.rs`, `area.rs`, `change.rs`, `way.rs`, `progress.rs`, `detail.rs` and the views; its test replays core's fixture change by change, and lays out `roadmap-detail.json`'s records as that file's view, so change it together with core. The mock's `reportEpicItems` is core's call of that name, for tests. `mock/roadmap.ts` holds the made-up data and the calls; `mockApi.ts` fetches it as a chunk of its own when the mock is made, so the Roadmap screen does not wait on a module the first time it shows. What is in an epic's way there is worked out from the mock's own decisions, questions and expectations. The screens show the backend's `RoadmapView` and `EpicView` as they are sent: which section an epic is in, the order, `inTheWay`, `lateExpectations`, `counts`, `areas`, `areasGuessed`, `progress`, `itemStates`, each `rollup` and each `detail` are never worked out in the UI (the UI never maps a `GithubState` to done or dropped itself, and never decides or orders what is done or left).
- The automatic grouping in the UI: `RoadmapView.lastGrouping` (core's `LastGrouping`) is all a screen knows of a run. `components/Roadmap.tsx` shows it as one line under the bar (`GroupingLine`), with the thread's notes, the skip reasons and the counts left out behind "Details", and "Group now" in the desktop app only (`features.groupRoadmap`, not on a phone), disabled with the reason from `groupNowBlocked` while a run cannot start. The notes are rendered as plain text, never as markup. The words are in `lib/roadmapText.ts`; a test reads core's `SkipKind::label` and fails when they differ. The UI never builds or sends a report: `groupRoadmapNow` only asks the runner to try. The mock's rules are `mock/groupingEngine.ts`, a port of core's `roadmap/grouping.rs`, loaded when a run is first started; its test replays core's `grouping-run.json`, so change it together with core. What the roadmap read needs of a run (`lastGroupingOf`, `allowedAt`) is in `mock/roadmapEngine.ts`.
- Roadmap screens: `components/Roadmap.tsx` (the area drop-down beside Open/Closed, "All areas" or one, remembered between runs in `localStorage` under `ROADMAP_AREA_KEY`; one folding section per category, with Edit and Remove on its heading and under it its areas and one progress line from its `rollup`, "3 of 15 epics done · 41 of 59 items done", then "No category"), `EpicRow.tsx` (the row opens the epic and says its areas and "n of m done"; its GitHub issue is a link beside the row, never inside the button), `EpicPage.tsx` (its areas, "guessed from its project" when guessed, and its progress among the facts; "In its way" as `DecisionRow`, `QuestionRow` and `ExpectationRow`; "What belongs to it" by kind, where an issue or a pull request is its reference, opening on GitHub, with the title last seen, and every item says where it stands from `itemStates` ("Done" with its day, "Dropped", "Open", "Not read yet"); "Add something"; "Move it here" when the refusal has a problem at `move`), and `EpicDialogs.tsx` (New epic, Edit with the Areas checkboxes, and a category's form). Their words are `lib/roadmapText.ts`; a test reads core's `EpicState::label`, `Area::label` and `ItemState::label` and fails when they differ. In the store: `roadmap` (with `roadmap.area`, set by `setRoadmapArea`, which saves it and reads again), `epics`, `epicNotices`, and `roadmapChanges`, which goes up on a `roadmap` change event and on every decision, question and expectation change; the Roadmap screen and an open epic's page read themselves again when it does, and nothing is read while neither shows. Without the team's service the screens show the one line `ROADMAP_NEEDS_SERVICE`.
- Goals (`components/Goals.tsx`, `#/goals`, `?decisionsList=goals`): the roadmap by version, read as `RoadmapView` with `show: "all"` and `releases: true` (store `goals`, `loadGoals`) in the area the Roadmap screen chose (`roadmap.area`, `setRoadmapArea`, which reads nothing itself: the screen on view reads again because its area changed, and one not on view reads when it next opens) and in the category chosen on Goals (`goals.category`, `setGoalsCategory`, sent as the query's `category`; not remembered between runs). One section per `ReleaseView`, in the order sent: its name ("No version yet" for the epics with none), its `percent` (not said for "No version yet") and "2 of 13 epics done" from its `rollup`; then one line per epic it names by id, found among the read's categories and `uncategorized`: the title, where it stands when it is not open, `EpicView.percent` as a `.meter` with the same in words ("62% done · 3 left", "No work listed yet"), and what is in its way only when something is. A press on a line shows the epic's tasks under it (a region named by its line): `EpicView.tasks`, read with `loadEpic` when it opens and again when `roadmapChanges` goes up, in the parts "Left", "Done" and "Dropped" in the order sent; then "Open epic" and "Set version" (`SetVersionDialog` in `EpicDialogs.tsx`, which sends the one `release` change). Nothing else is on the screen: "What's left?", QA, what is in an epic's way as rows and why it slipped are on the epic's page, and a category's on the Roadmap. A service older than versions sends no `releases`, and the screen says so in one line. Both screens read again when `roadmapChanges` goes up. It shows wherever `features.roadmap` is true, the web page too. Its words are `lib/goalText.ts`.
- Why an epic slipped: `components/WhyItSlipped.tsx`, on `EpicPage.tsx` above "In its way", shows `EpicView.slip` as it is sent: the level, the causes and their order, the waits and the events are never worked out in the UI, and the section is not shown when `slip` is absent. Its words are `lib/slipText.ts`; a test reads core's `SlipLevel::label` and `SlipLevel::sentence` and fails when they differ. The mock's rules are `mock/slipEngine.ts`, a port of core's `roadmap/slip.rs` (`oneEpicViewOf` is core's `EpicView::one`); its test replays core's `epic-slip.json`, so change it together with core. The tied rules it shares with "In its way" are `decisionIsTied`, `questionIsTied` and `expectationIsTied` in `mock/roadmapEngine.ts`. On a phone the id of each event keeps its touch height in a column of its own. `WhyItSlipped` is a lazy chunk of its own (it keeps the web page's main chunk under 500 kB), fetched as the page opens; when it cannot be fetched the section shows one line instead and the rest of the page stays (`EpicPage.notLoaded.test.tsx`). Nothing in the main chunk may import `lib/slipText.ts` or `WhyItSlipped.tsx`, or the split is lost.
- "What's left?": `runTypes.ts` (re-exported from `types.ts`) mirrors
  core's `roadmap/runs/` and `api/runs.rs`. `api.ts` has `askRoadmapRun`,
  `roadmapRuns`, `roadmapRun` and `stopRoadmapRun` (the web page asks
  too; the run waits for the person's computer). In the store:
  `roadmapRuns` (by `runScopeKey`: `epic:R-3`, `category:pqai`),
  `roadmapRunChanges` (up on a `roadmapRun` change event and on a
  connection change), `loadRoadmapRuns`, `loadCategoryRuns` (one read for
  every heading, and one more after it when a run changed while it was
  out), `askWhatsLeft`, `stopRoadmapRun`. The screens are
  `components/WhatsLeft.tsx` (the section on an epic's page, between "Why
  it slipped" and "In its way", and the button on each category's heading,
  which opens the category's answer in a dialog, a sheet on a phone, that
  asks as it opens when nothing was asked yet and shows the refusal), a
  chunk of its own put in by `WhatsLeftLazy.tsx` with one line each in
  `EpicPage.tsx` and `Roadmap.tsx`. They show the backend's
  `RoadmapRunView` as sent: which run is the latest and where it stands
  are never worked out in the UI. Another person's run that waits or
  runs shows where it stands with "Ask again", and no Stop. Every text is plain text. Words are in
  `lib/whatsLeftText.ts` (imported only by that chunk); a test reads core's
  `RunStateKind::label`, `NextAction::label` and `RunKind::label`. The
  mock's rules are `mock/roadmapRunEngine.ts`, a port of core's `runs/`;
  its test replays core's `roadmap-run.json`, so change it together with
  core. `mock/roadmapRuns.ts` holds the calls and a made-up answer about
  PQAI, and in a browser a made-up computer takes and answers a run asked
  in the app while both switches are on. The switch is "Answer “What's
  left?” on this computer" in Settings (`RunnerSettings.answerWhatsLeft`).
- QA: `runTypes.ts` mirrors core's `qa.rs` and the QA parts of
  `api/runs.rs` (`QaAsk`, `QaAnswer`, `QaCheck`, `QaCoverage`, `EpicQa`,
  `QaCoverageResponse`, `QaRollup`, `CategoryQa`; `RunScope` has
  `everything` with an optional `area`). `api.ts` has
  `qaCoverage` (`decisions_qa_coverage`, `readQaCoverage`), and QA is asked
  with `askRoadmapRun` and `qa`. In the store: `qaRuns` (by
  `runScopeKey`, which writes `everything` or `everything:mobile` for
  that scope),
  `qaCoverage` (by the scope read), `epicQa` (by epic id, from every
  coverage read), `qaRunViews` (runs read by id), `loadQaRuns`,
  `loadCategoryQaRuns`, `loadQaCoverage`, `askQa`, `stopQaRun`,
  `loadQaRun`. The screens are `components/Qa.tsx`, a chunk of its own put
  in by `QaLazy.tsx`: `QaOnEpic` (the "QA" section on an epic's page, after
  "What's left"), `QaOnCategory` (the "QA" button on each category's
  heading, a dialog), `TestEverythingButton` (in the Roadmap's toolbar,
  open epics only; it passes the area the screen's drop-down shows, and
  the button and the confirmation say it: "Test everything in Mobile").
  Goals has none of them. An
  epic's line names the failed and blocked counts ("12 of 14 passed (1
  failed, 1 blocked) on a local network, …") and says "No network came
  up" for core's `noNetwork`. Each opens `StartQaDialog`: what it tests, on
  whose computer, Opus 5.6, that it takes hours and costs model time, the
  branch (empty: the suggested one, as its placeholder says) and the
  parts. The table of checks shows each verdict in words and can show only
  failures; on a phone each check is a card. What the screens show is the
  backend's: the counts, the latest run and which epic a check covers are
  never worked out in the UI. Words are in `lib/qaText.ts` (imported only
  by that chunk); a test reads core's `Verdict::label`,
  `CheckSource::label`, `QaPart::label`, `QaCoverageKind::label` and
  `QA_MODEL_LABEL`. The mock's rules are `mock/qaEngine.ts`, a port of
  core's `qa.rs`; its test replays core's `qa-run.json`, so change it
  together with core. The mock seeds a made-up QA run of everything. The
  switch is "Run QA on this computer" in Settings (`RunnerSettings.runQa`).
- Slack nudges: `types.ts` mirrors core's `nudge/` and `api/nudges.rs`, with `Nudge` in front of `Subject` (`NudgeSubject`). The viewer's own settings are "Slack nudges" in `SettingsDialog.tsx`, whose body is `components/NudgeSettings.tsx`, loaded as a chunk of its own so the web page stays under 500 kB; it shows on the desktop, a phone and the web page whenever the team's service is connected. It checks a member ID's form before sending (the service cannot read a body with a bad one), saves at the version read and reads the settings again on `version_conflict`. Its words are `lib/nudgeText.ts`; a test reads core's `NudgeKind::label` and `NudgeState::label` and fails when they differ. The mock's rules are `mock/nudges.ts`, a port of core's `NudgeSettings::apply`; its test makes core's fixture again.
- Meetings: `types.ts` mirrors core's `meeting/` and `api/meetings.rs` (with `MeetingDraftState` for core's draft state, `DraftKind`, `DraftProposal`, `DraftFiling`), and defines `BringInMeetingRequest`, `MeetingQueue`, `MeetingQueueEntry`, `GoogleMeetStatus` and `GoogleReadingSettings` under "Defined by the UI" (mirrored in Rust's `types.rs`). The mock's rules are `mock/meetingEngine.ts`, a port of core's `meeting/mod.rs` (`from_filing`, `check_open`, `filing_for`, `edit`, `confirm`, `discard`, `expire`, `DraftProposal::filing`, `MeetingView::of`); its test rebuilds core's `meeting.json` change by change, so change it together with core. `mock/meetings.ts` holds the made-up data and calls, loaded on first use. Words are in `lib/meetingText.ts`; a test reads core's `label` functions of `MeetingSource`, `DraftKind` and `MeetingDraftState`. The screens show the backend's `MeetingView` as sent: whether a draft can be confirmed as it stands is the backend's `invalid_input`, never worked out in the UI, except that a decision always opens the completion form ("Complete and confirm") and is filed with `visibility: "team"`.
- Meeting screens: `components/Meetings.tsx` (the list, "Waiting for you" and all; on the desktop "Bring in a meeting" and "On this computer", the queue in `MeetingQueue.tsx`, read again every 10 seconds while it shows), `MeetingRow.tsx`, `MeetingPage.tsx` (the drafting thread's notes as plain text, never markup), `MeetingDraftCard.tsx` (the kind in words, the proposal, the quote, Confirm or "Complete and confirm", Edit, Discard; a settled draft shows only where it ended), `DraftEditForm.tsx`, `CompleteDraftDialog.tsx` (builds the whole filing from the proposal), `BringInMeetingDialog.tsx`, and `GoogleMeetSettings.tsx` in Settings. Navigation `meetings` and `meeting` (`#/meetings`, `#/m/M-4`). In the store: `meetingList`, `meetingDrafts` (the sidebar count), `meetings`, `meetingNotices`, `meetingQueue`; a `meeting` change event reads them again. `features.meetings` shows the screens; `features.bringInMeeting` (desktop app only, never on a phone or the web page) shows bringing in, the queue and Google. Without the team's service the list shows the one line `MEETINGS_NEED_SERVICE`; on the desktop the queue stays below it, because it is on this computer.
- Who can read a decision: `RestrictedTag` and `LocalTag` in `Marks.tsx`, `READERS_TEXT` in `lib/text.ts`, "Who can read it" in `NewDecisionDialog.tsx` (a draft keeps the type it came with), and `ChangeTypeDialog` in `ActionDialogs.tsx` ("Change who can read it…" under "More…", for the decider: between the team and its readers in any status and on any device; to or from "Only on this Mac" on a desktop, while it is open). One command does all of it (`decisions_change_type`, `Hub::change_decision_type`). Between team and restricted the answer has the decision under its new id (the same number, the other letter), so the store lets the old one go (`letGo`), as it does with one the service says is not there any more. To or from this computer it is moved: the one it was stays, closed, and is read again. An admin marks DCG team members under "People who may sign in" in Settings (`setDcg`).
- Deciding with colleagues: `components/TogetherPanel.tsx` ("Deciding together" on a decision's page, its step dialogs, and `InvolveDialog`, opened by "Involve colleague…" for the decider). Where it stands, who it waits for, what would be final and whether an override can be asked for are the backend's `DecisionView.together` as sent. On a phone the viewer's next step is also in the bar at the foot of the screen (`TogetherBarButton`), because the section is further down the page; an override is only led to from there, never answered from it. Its words are `lib/togetherText.ts`; a test reads core's `TogetherState::label`. The mock's rules are `mock/togetherEngine.ts`, a port of core's `together.rs`: change them together. `decideTogetherAs` and `gradeAs` of the mock act as another person, for tests. An admin marks the override group and the CTO under "People who may sign in" (`setRole`).
- Moving several local decisions at once: `components/LocalDecisions.tsx` (navigation `local`, "Only on this Mac" in the sidebar while `movableLocal` finds one; desktop only), a chunk of its own. Its choices and results are the store's `localMoves` (`chooseLocal`, `moveLocal`), so opening a decision to read it loses neither. Each goes through `changeType`, one after the other; a service that does not answer stops the run. It never preselects a type, because that would put text on the server nobody chose to send, and offers only "Set all to restricted", never the whole team at once. `MOVE_CHOICES` (`lib/localDecisions.ts`) is what is offered: a new type is a line there. `MoveWarnings.tsx` shows what to look at first, here and in `ChangeTypeDialog`, from `decisions_preview_move` (core's `MovePreview::for_readers`, `Hub::preview_move`; sends nothing); the mock's port is `mock/moving.ts`, held to core's `SIGNS` by its test. An answered decision is not offered: moving files a new, open copy, so its answer would be lost. `DecisionPage` of a replaced decision has a button to the one that took its place.
- Pull request lists: `lib/prLinks.ts` builds the index of open decisions per pull request; the app store puts the viewer's into the snapshot. It is a no-op without decisions.
- `L-` ids and `visibility: "local"` are "Only on this Mac": never offered for sharing, except by "Change who can read it…" on the desktop.
- On a phone, hide whatever acts in T3 Code or needs the desktop: the runner switch, the box to ask the grader, "Only on this Mac", moving to the team, the switch to have an agent prepare a question, "Task an agent" on an expectation, a question's threads to tell, "Group now", and bringing a meeting in, the meetings on this computer and Google Meet.
- "Ask the grader" (`components/Questions.tsx`) is read from the history: a comment whose `detail.kind` is `question` or `reply` (core's `CommentKind`). The runner sends the question to the grading's thread and then records it; the grader replies with `decide comment <id> --reply -`. A register refuses a `question` from an agent's tool, and `decide` has no way to post one. The history shows one line for each and keeps their text in the panel.
- The screens and dialogs are loaded lazily from `App.tsx`; keep the main chunk under 500 kB. The web page loads its dialogs the same way (`web/WebApp.tsx`: `DecisionsDialogs` is a chunk of its own, fetched as the page opens, which keeps the page's main chunk under 500 kB); when that chunk cannot be fetched, a dialog that is asked for says so in one line and the rest of the page stays (`WebApp.notLoaded.test.tsx`). The mock is loaded lazily too: `backend.ts` hands the app a stand-in that loads `mock/mockApi.ts` on its first call (`createLazyMockDecisionsApi`), so nothing in the app's own code may import `mock/` directly. Tests build the mock themselves.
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
cargo run -p pr-status-viewer --example runners_dump -- owner/name   # two real runner reads (GET only); their cost on stderr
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
