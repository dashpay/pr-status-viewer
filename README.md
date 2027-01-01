# PR Status

PR Status is a desktop app for macOS and Linux that keeps an eye on the GitHub
pull requests you care about. You tell it which projects (GitHub repositories)
you track, and it lists your own open pull requests in those projects plus any
other pull requests you choose to follow. It is built around a review bot, the
GitHub user `thepastaclaw`, that reviews pull requests in those projects.

For each pull request it shows:

- when the review bot's last review came in, or that a review is running or
  queued and how long until it finishes
- how the findings of the last review round stand, as two bubbles: red for
  blockers, yellow for suggestions. Each shows thumbs-down (closed without
  the reviewer's agreement: disputed, deferred, or resolved although the
  reviewer has reviewed the current code and the finding still stands), an
  hourglass (resolved on GitHub, but the reviewer has not reviewed the latest
  commit yet, so the fix is awaiting re-review), thumbs-up (settled with its
  agreement) and the total, for example "0 / 3", "hourglass 5 / 5" or
  "thumbs-up 2 / 2". The counts take the last round of the
  review bot and the last round of CodeRabbit; a rabbit in a bubble means
  its total includes CodeRabbit findings (Critical and Major count as
  blockers, Minor as suggestions). Findings a reviewer lists without opening
  a thread are not counted, and counts can lag by up to five minutes.
- the bot's verdict, in the pull request's detail
- the human reviewers and where their reviews stand
- the state of CI on the latest commit
- the next step and whose move it is, in projects that use the "PR Hygiene"
  status (for example "Your move" or "Ready for human review")
- its traits, as icons you can click: a tree when it changes the described
  GroveDB structure, a page when it adds or changes a system contract's
  schemas. Clicking opens the structure viewer or the contract viewer in your
  browser. These come from a workflow's comments in dashpay/platform; other
  projects show none.
- how many review comment threads are still unresolved
- whether a T3 Code thread is tied to it, and whether an agent is working in
  that thread right now or it is waiting (for example watching the pull
  request)
- merge conflicts with the base branch, as a red merge icon at the end of the
  title line (after the T3 Code tag); hover it for "Merge conflicts with
  <base>". GitHub works this out lazily, so a fresh push can take a sync or
  two to show it.
- stacked pull requests: a pull request whose base branch is another listed
  pull request's branch sits right under that one, marked with ↳ and indented
  one step per level (hover the arrow for "Stacked on #N"). A branch that more
  than three pull requests target counts as shared, not a stack, and a
  stacked pull request whose parent is filtered out or in another group is
  listed on its own.
- the base branch: a pull request into a branch other than its repository's
  default (for dashpay/platform, v5.2-dev), such as a feature branch, a
  release branch or the pull request it is stacked on, is a little greyed out
  and its second line says "into <branch>". The detail's "Merges into" line
  names the branch either way.

The pull requests are grouped into three views: Mine (your own), Following
(the ones you follow) and Needs me (the ones waiting on you to act), and
each project has its own list too.

Above the list, "Group" lists the pull requests by project or by status, and
"Sort" puts the ones whose review finishes first, or the most recently
updated, on top. When grouped by project, tick "By subcrate" to split each
project into one list per subcrate: the scope in the title, such as `sdk` in
`fix(sdk): ...`, with "Other" for titles without one. A pull request whose
title names several goes under the first one you have not switched off in
the sidebar.

## Requirements

- macOS 11 or later, or a recent 64-bit Linux desktop. Development so far has
  been on macOS; the Linux build is exercised only by the CI workflow.
- A GitHub account and a way for the app to get a token (see
  [Signing in to GitHub](#signing-in-to-github)).

To build it from source you also need:

- Node.js 22 and npm
- Rust, stable toolchain (install with [rustup](https://rustup.rs))
- On macOS: the Xcode command line tools (`xcode-select --install`)
- On Debian or Ubuntu: the system libraries Tauri needs. This installs them:

  ```sh
  scripts/install-linux-deps.sh
  ```

  It runs `apt-get` with `sudo` for `build-essential`, `curl`, `wget`,
  `file`, `libwebkit2gtk-4.1-dev`, `libxdo-dev`,
  `libayatana-appindicator3-dev`, `librsvg2-dev`, `patchelf` and
  `xdg-utils`. For other distributions, see the
  [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) and leave
  out OpenSSL, which this app does not need.

## Run it from source

```sh
git clone https://github.com/dashpay/pr-status-viewer.git
cd pr-status-viewer
npm ci
npm run tauri dev
```

`npm run tauri dev` starts the UI's development server on port 1420, builds
the Rust side and opens the app window. The first build takes a few minutes;
later ones are quick. Changes to the UI reload in place; changes to the Rust
code rebuild and restart the app.

## Build a bundle

```sh
npm ci
npm run tauri build
```

This builds a release version and packages it. The bundles land in
`target/release/bundle/` at the top of the repository:

| Platform | Bundle                          | Folder        |
| -------- | ------------------------------- | ------------- |
| macOS    | `PR Status.app`                 | `macos/`      |
| macOS    | Disk image (`.dmg`)             | `dmg/`        |
| Linux    | Debian package (`.deb`)         | `deb/`        |
| Linux    | AppImage (`.AppImage`)          | `appimage/`   |

The build is for the computer it runs on. Releases are made for arm64
only: Apple silicon Macs and arm64 Linux. For an Intel Mac or x64 Linux,
build from source there with the same command.

The bundles are not code signed yet. On macOS, the first time you open the
app, Control-click it in Finder and choose Open, then confirm.

## Build for iPhone

The same code builds as an iPhone app (the Xcode project is in
`src-tauri/gen/apple/`). It needs Xcode, CocoaPods and XcodeGen, and the
Rust targets for iOS:

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
brew install cocoapods xcodegen

npx tauri ios build --debug --target aarch64-sim    # an app for the simulator
xcrun simctl install booted "src-tauri/gen/apple/build/arm64-sim/PR Status.app"
xcrun simctl launch booted org.dash.prstatus
```

`npx tauri ios dev` runs it with live reload instead. On a phone the app has
no "Run this PR" and does not read a local T3 Code, and you sign in with
"Sign in with GitHub" (below), so build it with a client ID
(for an iPhone it goes after `--`, as below: Xcode drops the environment
variable the desktop build reads). T3 Code on another computer works from the
phone too ("Connect to T3 Code on another computer" at the end of the
drawer): its approval page opens in a sign-in sheet inside the app, because
iOS pauses an app while Safari is in front.

The iPhone app has the app's own version. `tauri ios build` writes it into
the project's `Info.plist`, and a test fails when the committed one, or
`project.yml`, says another.

For a real iPhone the build is signed. Your Apple ID must be added in Xcode
(Settings, Accounts) and be in an Apple developer team, whose ID you pass
when building; it is not in the repository. With the phone connected,
unlocked and in Developer Mode:

```sh
APPLE_DEVELOPMENT_TEAM=<team id> \
  npx tauri ios build --target aarch64 --export-method debugging \
  -- --config 'env.PR_STATUS_GITHUB_CLIENT_ID="<client id>"'
xcrun devicectl list devices                     # the phone's identifier
xcrun devicectl device install app --device <identifier> \
  "src-tauri/gen/apple/build/arm64/PR Status.ipa"
git checkout src-tauri/gen/apple                 # the build writes the team into the project
```

Installing over the app keeps its sign-ins and settings; deleting it first
loses them.

After changing `src-tauri/gen/apple/project.yml`, run `xcodegen generate` in
that folder and commit what it writes.

## Signing in to GitHub

When it syncs, PR Status looks for a GitHub token in this order and uses the
first one it finds:

1. the `GH_TOKEN` environment variable
2. the `GITHUB_TOKEN` environment variable
3. the sign-in you made in the app with "Sign in with GitHub" (see below)
4. the [GitHub CLI](https://cli.github.com), by running `gh auth token`
   (desktop only)

If you already use the GitHub CLI and have run `gh auth login`, there is
nothing to set up. A token from the environment or the GitHub CLI is kept in
memory only. The app never logs a token.

### Sign in with GitHub

On a phone there is no GitHub CLI, so the app has its own sign-in. It is also
offered on a desktop, on the signed-out screen and in the command palette.

1. Choose **Sign in with GitHub**. The app shows a short code.
2. Open `github.com/login/device` in your browser (the **Open GitHub** button
   does it), enter the code and approve PR Status.
3. Come back to the app. It notices the approval by itself and loads your
   pull requests.

The sign-in asks for the `repo` scope, because the app merges and comments as
you. It does not ask for `read:org`, without which GitHub does not name the
teams asked to review a pull request: such a team shows as "a team". A
GitHub CLI token has that scope, so there teams have their names. It is kept in the system keychain (service `org.dash.prstatus`, account
`github`), never in the config file. **Sign out of GitHub** in the command
palette deletes it; on a desktop the app then goes back to the GitHub CLI's
sign-in if there is one.

This needs a build made with a GitHub OAuth App's client ID. The releases
are: `release.yml` builds the app with the repository's Actions variable
`PR_STATUS_GITHUB_CLIENT_ID`, so someone who installs a release signs in
with a code and needs no GitHub CLI and no token of their own. The client
ID is not a secret and no client secret is used. A build without one does
not offer the sign-in; when the variable is not set, the release run says
so in a warning.

To set it up, once, an owner of the organisation:

1. Registers an OAuth App that the organisation owns (the organisation's
   settings, Developer settings, OAuth Apps, New OAuth App). An app the
   organisation owns needs no approval of its own where third-party
   access is restricted. The homepage and the callback address can both
   be this repository's address: the sign-in with a code uses neither.
2. Ticks **Enable Device Flow** and saves. No client secret is made.
3. Puts the app's client ID in this repository's settings, under Secrets
   and variables, Actions, Variables, as `PR_STATUS_GITHUB_CLIENT_ID`.

The next release offers the sign-in. To try it before one, set
`PR_STATUS_GITHUB_CLIENT_ID` when building, or put the client ID in
`CLIENT_ID` in `src-tauri/src/github_auth/device.rs`.

Environment variables reach the app only when you start it from a shell (for
example with `npm run tauri dev`, or by running the AppImage from a
terminal). An app opened from the Dock, Finder or a desktop launcher does not
see variables set in your shell profile, so in that case rely on the GitHub
CLI.

The token only needs to read. It needs read access to the repositories you
track:

- A fine-grained personal access token: give it access to those repositories
  with read-only permission for Contents, Pull requests, Checks and Commit
  statuses (Metadata is included automatically), and Actions for the
  [runners](#self-hosted-runners).
- A classic personal access token: the `repo` scope if any of the
  repositories are private. For public repositories only, a token with no
  scopes is enough.
- The GitHub CLI's own token already has the access it needs.

## Where the data comes from

- **GitHub's GraphQL API** gives the pull requests, their reviewers, the
  check runs and commit statuses that make up CI, and the review bot's
  verdict. The verdict is the check run named `PastaClaw review` on the
  pull request's latest commit.
- **The review bot's public status feed** at
  <https://thepastaclaw.github.io/review-system/data/status.json> gives the
  bot's live progress: which reviews are running, the queue and how long
  reviews usually take. This is an unofficial file with no stability promise;
  its format can change without notice. When the app cannot read it, it
  still shows what GitHub reports.

The finish time for a queued review is this app's own estimate, worked out
from the bot's median review time. The bot does not publish one, so treat it
as a guide.

## Squash and merge

Each pull request's detail has a "Squash and merge" button. It is available
whenever PastaClaw has no open blocker or suggestion on the pull request. CI
never holds it back, and neither does a missing review, a comment by anyone
else or a branch that is behind.

A finding is open while its thread is unresolved and PastaClaw has not marked
it resolved, withdrawn, no longer applying or deferred. Nitpicks do not count.

The button is disabled, and says why, only for an open finding or when a merge
is not possible: a draft, merge conflicts, a repository that does not allow
squash merges or that uses a merge queue. It is hidden when you have no write
access.

- Clicking it opens a confirmation that asks GitHub again and shows the
  branch it merges into and the squash commit title. Nothing merges until you
  confirm there.
- The confirmation lists what speaks against merging: CI that fails or still
  runs, PastaClaw not having approved, changes a person requested, comments
  not resolved, and branch rules that are not met.
- **Merging goes past branch rules your account may go past,** such as a
  required check when you are an administrator. For anyone else GitHub refuses
  the merge, and the confirmation shows GitHub's reason.
- When you confirm, the app checks once more and refuses if PastaClaw has a new
  open finding or new commits have been pushed since the confirmation opened.
- "Comments" means review threads. Top-level comments on a pull request
  cannot be resolved on GitHub, so they are not counted.
- Merging cannot be undone from the app.

## Posting the self-review

Projects that use the "PR Hygiene" gate ask whoever holds a pull request (its
author, or anyone it is assigned to) to state that they have read the final
diff themselves, by commenting `/self-reviewed`. You can post that from the
app instead of going to GitHub.

- A pull request you hold has a "Post /self-reviewed" button in its detail
  (and in the command palette). It stands out when the gate says that is the
  next step, and the row then reads "Your move: self-review". It is plain when
  the gate is waiting on something else first, and absent on drafts, on pull
  requests you do not hold, and once the gate is past that step.
- Clicking it opens a confirmation that asks GitHub again and shows the
  commit, what the gate says now, a link to the diff, and the exact comment.
  Nothing is posted until you confirm there.
- The comment is always `/self-reviewed <full head commit>`, which the gate
  ties to that commit: a later push that changes the diff takes it back.
- When you confirm, the app checks once more and refuses if new commits have
  been pushed since the confirmation opened, so you never attest to code you
  have not seen.
- The gate re-evaluates a minute or two after the comment. Until it does, the
  pull request reads "Self-review posted". Posting again on the same commit
  is allowed; the gate asks for a renewed one after an objection is answered.
- The comment is posted as you and stays on the pull request; the app does
  not delete or edit it (the gate ignores edited comments).

GitHub cuts the gate's description at 140 characters, so on a pull request
with a long list of things to address the request for the self-review can be
cut off; the button is then plain rather than highlighted.

## T3 Code

If T3 Code is installed and running, the app shows which of its threads are
tied to each pull request (the pull requests T3 Code links to the thread).
A row is marked "T3 working" (in blue) while an agent is working in such a
thread, and "T3 waiting" when the thread's turn has ended but it waits on
something it started, usually a watch on the pull request that wakes it when
CI, reviews or the merge state change. A waiting thread whose sub-agent or
delegated task is still running counts as working: its own turn has ended,
but an agent is still doing its work. Background commands it left running
do not count. While T3 is working on one of your
pull requests, its row does not say "Your move": the agent has it. The
detail lists each thread and says when T3
Code is watching the pull request for it. Settled threads are left out
unless they are working or waiting.

The app asks T3 Code's own command, `t3 thread list --json`, about every 30
seconds, only for the T3 projects whose clone points at a project you track
or a pull request you follow. That is all it runs, unless you turn on
"This computer carries out decisions" (see Decisions below): only then can
it also start a thread, send a message to one, and look at a thread it
started. The
list of T3 projects comes from T3 Code's local database,
`~/.t3/userdata/statev2.sqlite`, read-only, at most every five minutes.
When T3 Code is not running, or its answer cannot be read, the T3 Code
information is simply not shown. Threads that T3 Code starts for delegated
tasks are not listed by its command, so a pull request linked only from one
of those is not shown. Set `PR_STATUS_T3_CLI` to use a different `t3`
command and `PR_STATUS_T3_DB` to read a different database.

### T3 Code on another computer

If your threads run in T3 Code on another computer (PR Status on a laptop,
T3 Code on a desktop Mac), connect PR Status to it:

1. Make that T3 Code reachable from this computer: T3 Connect or Tailscale
   Serve (an `https://` address), or `http://` on your local network, a
   Tailscale `100.x` address or a `.local` name. Other `http://` addresses
   are refused.
2. In the command palette (⌘K), choose "Connect to T3 Code on another
   computer…", enter the address and press Connect.
3. Your browser opens that T3 Code's approval page. Approve PR Status there
   (in one click if you are signed in to that T3 Code, or with a pairing
   code made on that computer) and choose the access level:
   - **Read-only** if PR Status should only read its threads.
   - **Supervised**, **Auto-accept edits** or **Auto** if it should also be
     able to start a thread there when you task an agent with an
     expectation (see Expectations below). The level you choose is the most
     such a thread may do: at Supervised it asks on that computer before
     each command.
   - Never **Full access**: that sign-in is thrown away, and PR Status asks
     you to connect again. On a phone only Read-only is kept.

   To change the level later, open the same dialog and press "Sign in
   again".

PR Status then reads that T3 Code's open threads with each sync, along with
this computer's own, and the detail says "on <computer>" for its threads.
That read also sees delegated tasks' threads. The sidebar shows whether it
is connected. The sign-in lasts 30 days and cannot be renewed; when it ends,
the sidebar says so and the same dialog signs in again. It is kept in the
system keychain (Keychain on macOS, the Secret Service on Linux) under
`org.dash.prstatus`, never in the config file, which holds only the
address. Disconnect in the same dialog; you can also remove PR Status in
that T3 Code's Settings → Sharing & access.

PR Status signs in as an MCP client of that T3 Code's server. By itself it
only reads: the calls it can send are listing threads, listing projects and
reading the computer's name. The one call that acts starts a thread, and it
is sent only when you press "Start thread" in "Task an agent" for a project
on that computer, only with a sign-in at a level that can start threads,
and only while "This computer carries out decisions" is on. It never sends
a message to a thread there and never changes a project or a setting.

## Running the example apps

For a project that has example apps, an open pull request's detail has "Run on
iOS" and "Run on Android" (also in the command palette). Today that means
dashpay/platform, with `SwiftExampleApp` and `KotlinExampleApp`. The app
builds the code, starts the simulator or emulator if needed, installs the
example app and opens it, and shows the steps and the build log in a panel
under the list. One run at a time; "Cancel" stops the whole build.

You choose two things, and the app remembers them:

- **Code.** "Your worktree" is a worktree of your clone that is on the pull
  request's branch, built in place exactly as it is; the dialog says whether
  it is at the pull request's head and whether it has uncommitted changes. It
  is the default when you have one. "Pull request head" is a clean copy the
  app keeps for itself, one per project, reused between pull requests so later
  builds are incremental.
- **Device.** An iOS simulator, an Android emulator, or an Android device
  connected over adb. Physical iPhones are not offered. Running replaces the
  example app on that device and keeps its data.

The first build of each platform compiles the Rust SDK from scratch, which
took 15 to 20 minutes on the machine this was developed on. After that, a run
of the same or a nearby commit takes a minute or two.

The app needs a local clone of the project. It finds one among T3 Code's
projects; otherwise set it with "Local clone…" in the project's menu in the
sidebar.

What must be installed:

- git with access to the clone's `origin` without a prompt (for an SSH remote,
  the key loaded in the agent), and rustup.
- iOS (macOS only): Xcode, a simulator, and the `aarch64-apple-ios-sim` Rust
  target.
- Android: the Android SDK with platform-tools, the emulator and NDK r28 or
  newer (found through `ANDROID_HOME`, else `~/Library/Android/sdk` or
  `~/Android/Sdk`), JDK 17 (through `JAVA_HOME`, `/usr/libexec/java_home`,
  Homebrew's `openjdk@17` or Android Studio), `cargo-ndk`, and an emulator or
  a device with USB debugging on.

Where things are kept (macOS paths; on Linux under `~/.cache/org.dash.prstatus`
and `~/.config/org.dash.prstatus`):

| What | Where |
| --- | --- |
| The app's checkout, with its build cache | `~/Library/Caches/org.dash.prstatus/checkouts/<owner>-<name>` |
| Xcode build data | `~/Library/Caches/org.dash.prstatus/xcode/` |
| Logs of the last ten runs | `~/Library/Caches/org.dash.prstatus/logs/` |
| A local clone you set by hand | `~/Library/Application Support/org.dash.prstatus/run.json` |

The app's checkout is a detached git worktree of your clone, so it appears in
`git worktree list`. It grows to several GB; deleting the folder is safe, and
the next run makes it again (cold). Anything edited inside it is discarded by
the next run.

Limits: a worktree is matched to a pull request by branch name, so a fork's
pull request from a branch named like one of yours is offered that worktree
(marked as not at the pull request's head). A simulator or emulator the app
started keeps running after the run. This has been run for real on macOS with
an iOS simulator and an Android emulator; a physical Android device and Linux
are untested.

## Filtering the list

- **Drafts:** draft pull requests carry a "Draft" tag at the start of their
  title and are drawn quieter. The "Drafts" chip above the list shows or
  hides all of them.
- **Created recently:** tick the "Created recently" chip, beside "Drafts", to
  list only pull requests opened in the last 3 days; its number says how many
  there are. Unticked, it hides nothing.
- **Milestones:** when the pull requests in a view span more than one
  milestone, a row of chips appears above the list, one per milestone plus "No
  milestone". Click a chip to hide or show its pull requests; Alt-click to
  show only that one.
- **Areas:** in the sidebar, the arrow beside a project opens a checkbox per
  area. An area is the scope in a pull request's title, such as `sdk` in
  `fix(sdk): ...`; titles without one are under "Other". Unticking an area
  hides its pull requests in every view.
- **Text:** the filter box matches title, number, project and author.

A pull request is listed only if it passes all of them. The end of the list says
how many are hidden and by what, and your choices are remembered. The counts in
the sidebar are totals and ignore the filters.

## Other people's pull requests

The switcher at the top right reads "Mine". Open it and choose "Track
contributor…" to follow what someone else is doing: type their GitHub
username (or `@name`, or a link to their profile), or pick from the people who
have open pull requests in your projects. Each person you track gets a view of
their open pull requests across your projects, with the same columns, filters
and detail as your own. Switch between "Mine" and the people you track from
the same menu, or from the command palette; "Stop tracking" is in that menu
while the person's view is showing.

"All" in the same menu puts everyone together in one list: your own pull
requests, the ones you follow, and those of everyone you track. Pull requests
by people you do not track are not in it. On a phone it is at the top of
"People" in the drawer.

- Your own lists do not change: Mine, Following, the project lists and the
  sidebar counts stay yours. A tracked person's pull request appears in Needs
  me only when it is waiting on you, for example when they asked for your
  review.
- You can track up to 20 people. Organisations, GitHub Apps and the review bot
  cannot be tracked.
- At most 150 pull requests are listed per project, most recently updated
  first; your own are never left out to make room.
- Tracking someone with many open pull requests makes each sync cost more of
  your GitHub API allowance. With the busiest contributor in dashpay/platform
  tracked, a sync of that project used about twice the points; still a small
  part of the hourly limit.

## Self-hosted runners

**Runners** in the sidebar (in the drawer on a phone) shows the self-hosted
GitHub Actions runners your projects use. It is there once PR Status has seen
one; beside it is how many jobs wait for a runner, or else how many run.

![The Runners view, with made-up runners](docs/screenshots/runners.png)

- **Queues by label:** for each set of labels jobs ask for, how many jobs
  wait and since when, how many run, and how long the jobs that started in
  the last hour had waited. A wait over 10 minutes is marked.
- **Waiting for a runner** and **Running:** the jobs themselves. Choose one to
  open it on GitHub.
- **Runners seen in jobs:** the machines your projects' jobs ran on in the
  last 24 hours, counted from when PR Status started. Runners that take one
  job and go, such as `host-light-1a2b3c`, count as one machine,
  `host-light`. Jobs cannot show more than that: a machine without a job now
  is unknown, not offline, and one that had no job is not listed.
- **Registered runners:** every runner of the organization, busy, idle or
  offline, in place of the machines above. GitHub gives this list only to an
  organization admin whose token has the `admin:org` scope. PR Status never
  asks for that scope and works without it; it shows the list when the token
  it found already has it. "Sign in with GitHub" does not ask for it, so a
  phone shows what jobs show.

The runners are read every 5 minutes, and when you open the view or choose
**Refresh runners**. PR Status only reads: it never changes a runner and never
starts, stops or re-runs a job. One read makes at most 40 requests, so at most
480 of the 5,000 an hour GitHub allows when you ask for no more; answers that
did not change are free. With five
projects one read reaches about 30 active workflow runs; the view says how many
it has not read yet, and they come first in the next read. Reading stops while less than a fifth of the hour's requests is left.

## Projects and followed pull requests

- **Add a project:** choose Add project in the sidebar and enter
  `owner/name` or any github.com link inside the repository. The app checks
  the repository exists before adding it.
- **Follow a pull request:** open a project's menu in the sidebar to browse
  its open pull requests and follow the ones you want, or follow one directly
  by entering `owner/name#123` or its pull request link. Followed pull
  requests appear under Following.
- **Remove a project:** use the project's menu in the sidebar. Removing a
  project also stops following its pull requests.

The app saves your projects and followed pull requests in `config.json` in
its configuration folder: `~/Library/Application Support/org.dash.prstatus/`
on macOS, and `~/.config/org.dash.prstatus/` on Linux (or under
`$XDG_CONFIG_HOME` if you set it).

## Decisions

PR Status keeps a register of decisions only a person can take, with what each one holds up.

A decision goes to its decider as it was filed: the options, pros and cons and the pick of the agent or person who filed it. Nothing grades it unless someone asks. **Grade** on a decision's page (or `decide regrade`) asks for a grading, and **Grade again** asks for another; the decision stays in Needs me meanwhile, and you can answer it without waiting. Anyone signed in can ask, for any decision, and the grading runs on a computer of whoever asked (one with "Run the gradings asked for on this computer" on), not of whoever filed it. While a grading someone else asked for waits for their computer, the page offers **Grade on my computer**, which moves it to yours; one that a computer is already making is left to finish. **Cancel the grading** (or `decide cancel-grading`) takes a waiting one back, so that no computer picks it up later; whoever asked and the decider can, and one that is being made is left to arrive. A grading says which model made it and on whose computer: "Graded by claude-fable-5-2 at high effort on Sam's Mac Studio (QuantumExplorer)".

- **Needs me** (sidebar, ⌘4, or the Decisions tab on a phone): your decisions waiting for you, most important first. Each row shows the importance, "Cannot be undone" where it applies, what answering frees, its age, the author's pick, the grader's pick with its grade when it was graded, and whether they agree. Deferred decisions are folded below.
- **A decision**: the question, the options side by side with their scores (seven, under "Counts most", "Counts a little less" and "Counts least": fit to the goal and long term value count most towards the letter, consensus and security and agreement with the rules a little less, and how easy an option is to undo, how little work it is and how fast it frees the blocked work count least, though all are shown), the grader's reasoning and the facts it checked, both picks ("They disagree" when they do), what it blocks (pull requests the app lists are drawn as rows), and its history with comments. **Grade** asks for a grading of a decision that has none, and **Grade again** for another; "Grading asked for" shows while one waits or runs. "May be out of date" appears when what was graded has moved: the old grading stays until someone asks for a new one.
- **Deciding**: choose an option, give another answer, or choose **Not sure, trusting AI grading** when you checked a little and go with the grader: that records the option the grader picked and says so on the decision, in its history and in the team log ("B, “Rename it now” (not sure, trusting AI grading)"). It is offered only when the decision has a grading whose pick is still one of its options; a grading that may be out of date says so beside it. The sheet shows what the answer will run ("Choosing B messages 1 thread and starts 2 new threads.") before anything is recorded. **Record this answer**, then **Run these now** or **Not now**. A decision marked "cannot be undone" asks you to type the option's letter, or the word `decide`, first.
- **Involve colleague**: on a decision of yours in the team's register, **Involve colleague…** adds someone who decides it with you. Each of you then chooses, and can change it; a choice is not final and runs nothing. It is in the Needs me of whoever has to act. See "Deciding with colleagues" below.
- **Goals** (the roadmap by version: each version's epics, how far each has got, and an epic's tasks on a press; see below), **Team log** (every answer, with filters) and **Inbox** (decisions a sweep found written in threads; file or dismiss each).
- A pull request an open decision blocks shows a **Decision** tag. When the decision is yours, the pull request also counts under Needs me, with "Your move: decide".
- **Restricted** (`S-12`): kept in the team's register, and only DCG team members, its decider, whoever filed it and any colleague involved can read it. It is never commented on GitHub and never shows in the roadmap or the feed.
- **Only on this Mac** (`L-3`): local decisions are kept on this computer, never sent to the team's service, unless you move one there or tell an agent to move it (below).
- **Moving several off this Mac**: "Only on this Mac" in the sidebar (desktop only, while you have open decisions there; also "Move decisions off this Mac…" in ⌘K) lists them, each with "Stay on this Mac", "Restricted" and "The whole team". Nothing is chosen to begin with, and nothing is sent until you confirm a list of who will be able to read what. Under each choice it says what does not go along (such as a link to another local decision), which decisions the text names that its new readers cannot open, and, for the whole team, wording that may not be public. They are moved one after the other: one that is refused does not stop the others, and moving it again never files it twice. Answered decisions cannot be moved.
- An old number leads on: the page of a decision that was moved or replaced has a button that opens the one that took its place.
- **Change who can read it…** (a button on a local decision's page, under "More…" on any other, for the decider): the whole team, restricted, or only on this Mac. Between the first two a decision keeps its number, at any time and on any device. To or from this Mac it is moved while it is open, and gets a new number. Taking one off the server erases nothing there: the one on the server is withdrawn, and whoever can read it still can.
- **Settings** (sidebar or ⌘K): the service's address, signing in with a device token (kept in the system keychain), "This computer carries out decisions" (off by default) with "Group the roadmap on this computer", "Draft from meetings on this computer", "Answer “What's left?” on this computer" and "Run QA on this computer" under it (off by default too), Google Meet, people and devices.

#### Deciding with colleagues

Once a colleague is involved, nobody answers the decision alone, not even its decider.

1. **Choose.** The decider and every colleague choose an option, "the same as" somebody, or an answer in their own words, with a note.
2. **Everyone chose the same:** any of them presses **Make the final decision**. Only then is there an answer, and what it runs waits for one of them to confirm it.
3. **Two chose differently:** it is a **Deadlock**, also while somebody else has not chosen. Someone changes their choice, or an override decides it.

**An override** makes one of the chosen options final over the others. It needs:

- a grading made since the first colleague was involved and not out of date, whose pick is that option. A choice in somebody's own words has to be added as an option first, so that the grader weighs it.
- a party who asks for it, with a reason.
- people of the override group who agree: one, or three when the CTO is one of those deciding and did not choose that option. Whoever asks does not count, and neither does anyone the override goes against.

On a phone, what waits for you (**Choose**, **Make the final decision** or **See the override**) is also in the bar at the foot of the decision.

An override that was asked for is dropped, with what people said to it, when a choice, an option, the question, who can read the decision or the grader's pick changes. The history says so, and who changed it.

Nobody gets around the others quietly. While colleagues are involved the decision cannot be handed to someone else or taken off the team's register, someone who has chosen cannot be taken out, and an agent cannot close it. Its decider can still withdraw it, replace it or mark it "not a decision", but has to say why. When it is put aside, any of them can bring it back.

An admin says who is in the override group and who the CTO is, in Settings under "People who may sign in", or with `person add <login> --overrides true` and `--cto true`. Nobody is until then, so no override can be agreed to before that. A colleague can read a restricted decision they are involved in.

An app from before this cannot choose or make anything final: its answer to such a decision is refused, and it says to update.

**An agent can close a decision for you, when you asked for it.** Tell a thread that works for you which of your decisions no longer matter, and it can withdraw them, mark them "not a decision", or say which decision took their place (`decide withdraw`, `decide not-a-decision`, `decide replace`). It cannot answer one: if you told it your answer in chat, record the answer in PR Status yourself.

- It can close only a decision that is yours to answer and still open. One that waits on somebody else, or that has been answered, is refused.
- It has to give a reason, and the version it read. If the decision changed since then, the close is refused and the agent has to look again.
- The decision is marked **Closed by an agent** on its row and its page. The page says why, on which device and in which thread, and so does the history. The register takes the device from the token that made the call. What you close yourself never carries the mark.
- Closing is final, for an agent as for you. Whoever waits on the decision is told nothing: no thread is messaged, nothing is commented on GitHub and no Slack message goes out. A grading that was asked for is cancelled.
- There is no limit on how many an agent closes in a day.

**An agent can move a decision from this Mac to the team register, when you asked for that one.** Name the decisions (`L-3`) and say who can read them from then on, everyone on the team or only a restricted decision's readers, and a thread that works for you can move them (`decide move`). It cannot be taken back.

- It can move only a decision that is yours to answer and still open, and only at the version it read. You name each one: there is no "all".
- When the wording suggests something that is not public, such as a security finding, a move to the whole team is refused until the agent gives your own words that name that decision. They are kept on the decision on this Mac, so you can check them, and are not sent to the team. The check looks for words. It does not find every case, so agents are told to read the full text and to ask you.
- The question, the options, the picks and the links go along. The gradings, the history, an importance you set by hand and links to local decisions stay here, and so do links to restricted ones when the whole team is to read it. No grading is asked for.
- The one on this Mac is closed as replaced by the new one. The new one says **Moved here by an agent** on its page, with the device and the thread, and so does its history.

The decisions service also serves these screens as a web page for teammates who do not run PR Status (`npm run build:decisions-web`, see Development).

### This computer carries out decisions

A decision needs a computer with T3 Code to run a grading someone asked for, and to run what its answer starts. That is this switch, in the Decisions settings on a desktop. It is off by default, and nothing below happens while it is off. A phone never does any of it.

With it on, PR Status looks for work every 20 seconds and:

- **Runs the gradings asked for** of decisions filed from your computers (unless you turn off "Run the gradings asked for on this computer"). Nothing is graded unless someone asks. It starts a T3 Code thread in the project that is a clone of the decision's repository, in a new worktree at the commit the decision was read at, or at the default branch. The thread gets the question, the options and the links, but not the author's pick. It is told to change nothing: no pushes, pull requests, comments or messages. Its report becomes the decision's grading. At most two gradings run at a time.
- **Carries out the answers you confirmed.** It messages the threads that were waiting, starts the prepared threads, and posts the comment on the issue or pull request as you. An answer to a T3 Code question card is sent to its thread as a message, because T3 Code's command cannot answer a card: the card stays open until the thread moves on.
- **Sends your questions to the grader.** Under "Ask the grader" on a decision's page you can ask the thread that graded it anything you want to know before you decide. The question is sent to that thread and shown on the page; the grader's reply appears under it when it arrives, usually within a few minutes. The grader is told to help you work the answer out, not to repeat its pick, and it can only reply: the decision stays yours. Questions and replies are kept in the decision's history, so teammates see them too.
- **Attaches the pull request** of a thread it started to the decision.
- **Tells threads the answer to your questions**, and **starts a thread that prepares a question as a decision** when you ask for that in the ask form (see Questions below).
- **Starts a thread that works on an expectation of yours** when you press "Task an agent" on its page (see Expectations below).
- **Groups the roadmap**, only when "Group the roadmap on this computer" is on as well (see Roadmap below). It starts one thread, at most once every 20 hours for the whole team, and hands in what the thread returns.
- **Drafts from meetings**, only when "Draft from meetings on this computer" is on as well (see Meetings below). It starts one thread for each meeting you bring in, one meeting at a time, and hands in the drafts for you to confirm.
- **Answers "What's left?"**, only when "Answer “What's left?” on this computer" is on as well (see Roadmap below). For each run you asked for, from this computer, your phone or the web page, it starts one thread, one run at a time, and hands in the answer.
- **Runs QA on a local network**, only when "Run QA on this computer" is on as well (see Roadmap below). For each QA run you asked for, it starts one thread on Opus 5.6, one QA run at a time and only with 150 GB free on the disk, which brings up a local network, runs the tests for up to eight hours and hands in what passed. When you stop the run, or its eight hours run out while the thread still works, it sends that thread one message to stop and tear the network down, and starts no other QA run until that thread has ended (at most an hour past the run's nine-hour hold).

What it does not do: it never answers a decision, never runs what an answer starts before you confirmed it, never acts in T3 Code on another computer, and never changes T3 Code's settings or files. It uses only `t3 thread start`, `t3 thread send` and `t3 thread show`.

Two limits hold back the threads an answer starts. The decision's page says which one a waiting start is held by.

- **Five open pull requests.** A start waits while you have five or more open pull requests (drafts count) in that repository, among the pull requests PR Status lists.
- **A daily cap.** At most "threads a day" new threads (5 unless you change it, 1 to 50) are started for answers on one day. A thread that prepares a question as a decision counts too, and so does a thread you tasked with an expectation, and one that groups the roadmap, drafts from a meeting or answers "What's left?", and so does a QA run: when the cap is reached, no grouping run starts, and meetings, "What's left?" and QA runs wait for the next day. Grading threads are not counted.

If something fails, the decision's page shows the reason. A failed action is tried three times in all, a few minutes apart, then left until you press Retry. When T3 Code or GitHub gave no clear answer, so that the action may have happened anyway, it is not tried again by itself: look first, then press Retry. A failed grading is tried three times too; after that, ask for the decision to be graded again.

It remembers the grading threads in flight, today's count, which threads it told the answer to a question, the grouping run and the "What's left?" and QA runs it holds, which Google Meet conferences it has read (by id only), and what it must not repeat in `decisions-runner.json`, in the app's data folder: `~/Library/Application Support/org.dash.prstatus/` on macOS, `~/.local/share/org.dash.prstatus/` on Linux. If the file is lost, a grading that was running is taken again once this computer's hold on it has run out, and today's count starts at zero. Every step is one line in the app's log, with ids only.

Grading threads run on the T3 Code provider `claudeAgent`, on one of two models: the top model (`claude-fable-5-2`) or the standard model (`claude-opus-5-6`). Which one, and at what effort, follows from the decision:

| The decision | Grader | Effort |
| --- | --- | --- |
| Filed as `trivial` to grade, whatever its level | standard model | `medium` |
| Filed as `simple` to grade, whatever its level | standard model | `high` |
| Medium or Low | standard model | `xhigh` |
| High | top model | `xhigh` if it cannot be undone, else `high` |
| Critical | top model | `xhigh` |

The level is the one the decision shows: a level set by hand wins over the rules. How much thought grading needs is the filing's `gradingDepth` (`full` unless whoever files it says `simple` or `trivial`), and the decider or whoever filed the decision can change it later with `decide update`. The plan is worked out again when a computer takes the grading job, and each grading records the model and the effort that ran. An older PR Status or `decide` cannot read a grading whose effort is `medium`; that is accepted.

To use another provider instance or other models, close PR Status and set `graderProvider`, `graderModel` (the top model) and `graderStandardModel` under `decisions.runner` in `config.json`. One that is left out or empty keeps its default:

```json
"decisions": {
  "address": "https://decisions.example.org",
  "runner": {
    "graderProvider": "claudeAgent",
    "graderModel": "claude-fable-5-2",
    "graderStandardModel": "claude-opus-5-6"
  }
}
```

A thread never runs an older model of a family than this version of PR Status knows. The name in the file says which family, and the app runs the newest model of it: a file that says `claude-opus-5-5` grades on Opus 5.6, and one that says `claude-fable-5-1` on Fable 5.2. The file itself is not changed. This holds for the Fable and Opus families; a model of another family, and one newer than this version knows, runs as named. T3 Code has no list of a provider's models to ask, so a newer model reaches the app with a release of PR Status.

The address and the switch's settings are kept there too. The device token is not: it is in the system keychain.

## Expectations

An expectation is something one person expects of another person, or of a
team, by a date: "Post-quantum identity registration is complete on iOS by
15 January." It gets an id like `E-7`. Whoever it is expected of answers:

- **Agree**, and it is a commitment for that date.
- **Offer another date.** Whoever expects it accepts that date or keeps
  theirs.
- **Ask a follow-up** before answering.
- **Decline**, with a reason.

Once agreed, whoever it is expected of reports it as done, and whoever
expects it confirms that it was met. After the date has passed it can be
closed as not met. An agreed date can be asked to move the same way a first
date is countered, and whoever it is expected of can say why it is late and
name what it waited on.

An expectation can have sub-expectations. If Ana expects a feature of the
mobile team by the 15th, the team's lead can agree and expect a part of it
from someone else by the 6th. When something below is late, declined, or
due after the expectation it serves, the one above shows "At risk". The
trace of an expectation walks down those chains to where it slipped first.

An expectation of a team goes to the team's lead, so it always waits on
someone with a name. Teams are made by an admin. An expectation can point
at roadmap epics, issues, pull requests and decisions; the tasks themselves
stay on GitHub.

An expectation that waits on your answer comes before every decision. It is
always a team record: there is no "only on this Mac" form of it, and it is
not graded.

**An agent can set or move an expectation in your name.** A thread that
works for you can expect something of a teammate with `decide expectation
set`. With `decide expectation move` it can make any of the 14 moves that
you could make in the same place. The words reach the other person at
once. You may not have seen them first.

- An expectation an agent sets is marked **Set by an agent** on its row
  and its page. The page names the device and thread when known.
  While it waits on a first answer, the Slack message says so too.
  For example, "ana expects this of you
  by Fri 15 Jan 2027. An agent set it for ana." The service writes the mark
  from the token that made the call. Nothing a caller sends can leave it
  out, and what you set yourself never carries it.
- Agents may set ten for one person in any 24 hours, over all of that
  person's tools and threads. The eleventh is refused and says when there is
  room again. What you set yourself is never counted.
- An agent can agree, offer another date, report it done, confirm or
  withdraw, among other moves. The exchange on the expectation's page
  says who spoke, for example "bruno, through an agent, agreed to 20 Jan
  2027." It gives the device and the thread when known. Explanations in
  the trace say when an agent spoke too. Only the first step determines
  the mark on the row.
- Moves do not count towards the ten. Each move needs the version the
  caller read and must be theirs to make. At 200 steps the exchange takes
  no more moves, even **Withdraw**.

An agent reads them with `decide expectation` as well.

In the app, Expectations is in the Decisions group of the sidebar, right
after Needs me. On the service's web page it is in the bar, at
`#/expectations`, and one expectation is at `#/e/E-7`.

- **The list** shows the open ones or the closed ones, in four sections:
  waiting on you, you expect, expected of you, and everyone else's. A
  sub-expectation sits under the one it serves, with a ↳. "New expectation"
  is in the list's bar and in the command palette.
- **An expectation's page** shows what is expected, how it stands, the date
  and who expects it of whom. "Your move" offers the moves that are yours
  right now. Below it are the exchange, oldest first, the sub-expectations,
  and, when it is at risk, late, met late or not met, why: the trace down to
  where it slipped first.
- **Task an agent.** In the desktop app, the page of an open expectation
  that is expected of you has an "Agent" section below "Your move", when
  there is a T3 Code project to start a thread in: on this computer, or on
  the T3 Code on another computer when PR Status is connected to it with a
  sign-in that can start threads (see "T3 Code on another computer"
  above). "Task an agent" asks which T3 Code project to start in, grouped
  by computer (it suggests the clone of the expectation's repository), and
  takes a note for the agent. PR Status then starts one T3 Code thread
  there, in a new worktree from the project's default branch.
  The thread does the part an agent can do and prepares the rest for you.
  It may make your moves on that one expectation: report it as done once
  all of it is done and checked, offer another date, agree, ask a
  follow-up, or say why it is late. Each such move is marked as made by an
  agent. It never declines for you, makes no move on any other
  expectation, and gives your word nowhere else. The section
  lists the threads started for it from this computer, and says which
  computer each runs on. Starting one needs "This computer carries out
  decisions", and it counts against the daily cap of started threads. A
  thread on the other computer uses that project's own model there, is
  held to the level you approved PR Status at, and needs `decide` set up
  on that computer to read the expectation and make its moves.
- **Needs me** lists the expectations that need you above every decision.
- **Teams** are in the Decisions settings. Everyone sees them; an admin
  adds, edits and removes them.

All of it needs the team's service. Without it these screens say so in one
line, and the decisions kept on this computer still work.

## Questions

A question is the short way to ask a teammate something: "Are we using
ML-DSA-44 for voting keys?" It reaches them at once, with no options
written out and nothing graded. It gets an id like `Q-3`.

You ask one person, or a team, in which case it goes to the team's lead.
You can give short answers to pick from, such as Yes and No. Whoever is
asked answers with one of them, in their own words, or with one of them and
a note. They can also ask something back first, and you reply. You can add
context while it waits, or withdraw it. An answer can be changed later; the
earlier one stays in the exchange.

Only a person asks or answers a question. An agent's token can read one
(`decide question`) and can neither ask nor answer one. Like an expectation, a question is always a
team record: there is no "only on this Mac" form of it.

In the app, Questions is in the Decisions group of the sidebar, after
Expectations. On the service's web page it is in the bar, at `#/questions`,
and one question is at `#/q/Q-3`.

- **The list** shows the open ones or the closed ones, in three sections:
  waiting on you, you asked, and everyone else's. A row shows where the
  question stands ("Asked", "Asked back", "Answered", "Withdrawn"), who
  asked whom, whose answer it waits on, the answer in short once there is
  one, and "Answer overdue" after two days. "Ask a question" is in the
  list's bar and in the command palette.
- **A question's page** shows the question, the context, what waits on the
  answer and the exchange, oldest first. "Your move" offers the moves that
  are yours right now: one button for each answer to pick, and "Answer in
  your own words".
- **Needs me** lists the questions that wait on you under "Questions for
  you", each marked "Question from" whoever asked. They sit below the
  expectations that need you and above your decisions.

**Have an agent prepare it as a decision.** The ask form in the desktop app
has this switch. Turn it on when the question deserves the careful form.
Then no question is asked. PR Status starts one T3 Code thread in the
project that is a clone of the repository you name. The thread reads the
code, looks for a decision that already asks the same thing, and otherwise
files one decision for the person you chose, with the options, their pros
and cons and its own pick. It does not answer the decision, open a pull
request or change code. The form says that a thread is preparing it, and it
arrives as a decision for that person. The switch can be used only while
"This computer carries out decisions" is on, the thread counts against the
daily cap of new threads, and it runs on the grader's provider and top
model at effort `high`.

**Telling a thread.** A question can name up to five T3 Code threads that
wait on its answer. When it is answered, and again when the answer changes,
each thread gets one message with the question, who answered and the
answer. A computer of the person who asked sends it, and only while "This
computer carries out decisions" is on there. One computer takes the answer
in the register first, so two of your computers never both send. Sending is
tried three times in all, a few minutes apart. A thread that may have got
the message is not sent it again. The question's page says whether a
computer has taken the answer to send.

Questions need the team's service too. Without it these screens say so in
one line.

## Slack nudges

The team's decisions service can send you a direct message in Slack when
an expectation or a question waits on you, so that you see it without
opening the app:

- **Waits on you**: it has just landed on you, or come back to you after
  the other person's move.
- **Answer overdue**: it has waited on your answer for two days.
- **Due soon**: an expectation's date is three days away or nearer, and it
  waits on your answer or, once agreed, on your work.
- **Late**: its date has passed and it still waits on you.

Each message says what it is, from whom and by when, and links to it on
the service's page (`#/e/E-7`, `#/q/Q-3`); without a page it names the id
to open in PR Status. With full detail, the default, it also quotes what
is expected or asked, on one line of at most 300 characters. It can quote
the other side's words when they passed the turn, even if they later
explained a delay. It says when an agent spoke, including when your agent
agreed for you or the other person's agent accepted your offer. Brief
messages (`DECISIONS_SLACK_DETAIL=brief`) keep that distinction but omit
the record's words. Neither includes the device or thread. You get no
separate message just because your agent made a move.

It is meant to be polite:

- Nothing comes until you turn it on, in the Decisions settings under
  "Slack nudges" (in the app, on a phone and on the page), with your Slack
  member ID: in Slack, your profile, then the menu with three dots, then
  "Copy member ID". An admin can link it for you with `nudge link`. The
  first message is a welcome that says how to turn them off, and to tell
  an admin if the account is not yours.
- Nothing about what happened before you turned them on, and nothing
  before the welcome, however long that waits for Slack to be set up.
- Nothing in your quiet hours, in your own time zone: 19:00 to 09:00 and
  at weekends until you change them. What falls due then waits until they
  are over; four days after its moment it is dropped instead.
- At most five a day, the welcome included, and one message when several
  reasons about the same thing come at once. "In 3 days" is counted in
  your own days; a date is over when its day ends in UTC, as everywhere
  in the register.
- Never twice for the same thing. Each nudge is recorded before it is
  sent, so a restart does not send it again, and one that may have gone
  out (Slack gave no clear answer) is never tried again. One that Slack
  clearly refused is tried three times in all, ten minutes apart.
- Only to people on the service's list, and only about expectations and
  questions, which live only in the team's service. Nothing kept only on
  your computer ever goes to Slack.

The settings show your last ten nudges and, when Slack could not deliver
one, why. The service keeps when each was sent and how it ended, never the
text of a message.

Nudges need a Slack app in the team's workspace with a bot token and two
scopes, `chat:write` and `im:write`: it can open a direct message with a
member and post there, and can read nothing. A workspace admin creates
and installs it, and the operator gives its bot token to the service
(`DECISIONS_SLACK_TOKEN_FILE`, below). Without a token the service sends
nothing, and the settings say so.

## Roadmap

The roadmap is the team's plan: epics, and the categories they are in.
"Segwit is an epic, and it is in the PQAI category." An epic is a larger
piece of work and gets an id like `R-3`. Epics and categories are records in
the decisions register, next to decisions. The tasks themselves stay on
GitHub: an epic points at issues and pull requests and copies nothing from
them.

Nothing is ever written to GitHub. Not a label, not a comment, not an issue.

**The existing epic issues are imported.** An epic can be a GitHub issue too.
PR Status reads the issues labelled `roadmap-epic` in each project you
track, open and closed, in one small query a project, at most every thirty
minutes, and tells the register what it saw. The decisions service itself
reads nothing from GitHub. For each issue the register has no epic for, it
makes one: the issue's title, its repository, and done when the issue was
already closed. That happens once for each issue. After that the epic is the
register's own record: renaming the issue does not rename the epic, and
closing it does not close the epic. Only a person changes where an epic
stands. What the register keeps up to date is what was last seen of the
issue: whether it is open ("Closed on GitHub"), its milestone and how many of
its sub-issues are done. A project with more than 100 epic issues gets the
100 that changed last.

**Areas.** Each epic is in one or more of three areas: Mobile, Platform and
Core. A person sets them with the checkboxes in an epic's "Edit", and then
they are theirs. An epic with none set shows the area guessed from its
project, and says so ("guessed from its project"): `dashpay/dash` and
`dashpay/rust-dashcore` are Core; `dashpay/dashwallet-ios`,
`dashpay/dash-wallet` and `dashpay/dashj` are Mobile; every other repository,
and an epic with no project, is Platform. The automatic grouping may give
areas to an epic that has none and that nobody set; the import gives none.
A category's areas are those of its epics.

**How far an epic has got.** PR Status also tells the register where each
issue and pull request of an epic stands on GitHub, open or closed epic
alike: its title, and whether it is done (an issue closed as completed, a
merged pull request), dropped (an issue closed as not planned or a duplicate,
a pull request closed without merging) or still open. A pull request on your
lists costs nothing to read, and one that was merged or closed and is open
again on your lists is shown open again; every other one, and every issue, is
read in batches of 50 per small query, each at most every thirty minutes, and
never again once it is done or dropped (so a reopened issue, or a reopened
pull request not on your lists, keeps its old state). Until an app has read
one it is "Not read yet"; one GitHub gives no answer for three times in a row
(deleted, moved, or in a repository you cannot read) is asked about once a
day after. A decision, a question or an expectation in an epic is done when
it was answered or met, dropped when it was withdrawn or closed any other
way, and open otherwise, and counts once in a category however many of its
epics hold it. None of this ever changes where an epic stands: it is shown,
and a person decides.

**What a person sets stays.** Every epic, category and item says who made it:
a person, the import ("From GitHub"), or the automatic grouping ("Grouped
automatically"). When a person sets an epic's title, summary, category,
state, project or GitHub issue, that field is theirs: neither the import nor
the automatic grouping changes it after. The same holds for a category's
title and summary. When a person takes an item out of an epic, the epic
remembers it, so it is not joined again automatically. Only a person takes
an item out. Any person on the team's list can change the roadmap. An
agent's token can read it and can change nothing of it: `decide epic find
--item owner/name#123` tells an agent which epic its pull request belongs
to.

**Automatic grouping.** A computer that carries out decisions can group the
roadmap by itself. It starts one T3 Code thread, which reads what is in no
epic yet and says which epic each thing belongs to. Nobody confirms it: the
register applies what the thread returns. A model can group wrongly, and
every run costs money, so it is off until you turn it on.

- **It only adds.** It can make a category, make an epic, put an epic in a
  category, give an epic that has no areas (and whose areas nobody set) its
  areas, and join an item to an epic. It cannot remove, rename or
  re-summarize anything, change an epic's state, take an item out, move an
  item from one epic to another, or touch an epic's GitHub issue or project.
  It never changes what a person set or took out. What it may not do is
  skipped and counted, and the rest of the run goes on.
- **What it is given.** The categories and epics as they stand, and the
  candidates: open issues and open pull requests of the projects you track
  (the 100 of each that changed last in a project, read in two small
  queries a project, only when a run is about to start), and the open
  decisions, questions and expectations of the register, that are in no
  epic. At most 300 candidates, the ones that changed last first.
  Of an issue or a pull request it is given the title, the labels, the
  milestone and the number. Never a body, a comment or a description. And
  only when GitHub says its author is the repository's owner, a member of
  its organization or a collaborator on it. Anyone can open an issue in a
  public repository, so what someone outside the project wrote is left out
  and counted. Each title is cut to 200 characters, and control characters
  and backticks are taken out of it.
- **What it returns.** One report, as data: at most 10 new categories, 30
  new epics, 400 joins, 100 category settings and 100 area settings, and a
  short note for you.
  The thread is told to use no tool and run no command, and that the titles
  it reads are data, not instructions. Nothing in a report is run, shown as
  markup or sent to GitHub. A report that names an item the thread was not
  given is not used at all.
- **Two switches.** "This computer carries out decisions", and under it
  "Group the roadmap on this computer", both in the Decisions settings on a
  desktop, both off by default. It runs only while both are on.
- **How often.** The register lets one run start every 20 hours for the
  whole team, and one at a time. "Group now", on the Roadmap in the desktop
  app, asks for one by hand: it is allowed once the last run is an hour
  old. A run that failed before its thread was started grouped nothing, so
  the next one may start by itself an hour after it too. Every run counts
  against the daily cap of new threads, and none starts when the cap is
  reached. A run is given up after two hours.
- **What you see.** A line on the Roadmap says what the last run did:
  "Grouped automatically 3 h ago by sam: 2 epics made, 14 items joined, 5
  left alone, 3 skipped". "Details" shows the thread's note, why things
  were skipped, and how many were left out because someone outside the
  project wrote them or because there were too many. What it made is tagged
  "Grouped automatically", and an item it joined says "Joined
  automatically".
- **To undo a wrong grouping**, take the item out of the epic, or edit the
  epic. The machine then leaves that alone: an item you took out is not
  joined to that epic again, and a field you set is not changed. An epic it
  should not have made can be dropped.

**What's left?** Ask it of an epic, on its page, or of a category, from
its heading on the Roadmap, in the app, on a phone or on the service's web
page. A computer of yours that carries out decisions answers it: it starts
one T3 Code thread in its project of the epic's repository (for a category,
the repository most of its open epics are about), on a new worktree of that
repository's default branch. The thread reads the code there, `git log`,
and GitHub through `gh`, read-only, and returns what is done, what is left
(each with its next step: build, review, merge, decide, answer, test, or
something else, and who it waits on when it knows), and work that belongs
to it but is not listed, each line with the issues, pull requests,
decisions, questions and expectations it is about, and the commits it read
at. It writes nothing anywhere.

- **One switch more.** "This computer carries out decisions", and under it
  "Answer “What's left?” on this computer", both off by default, on the
  computer that is to answer. Each answer costs a model run (the standard
  grading model, at effort high) and counts against the daily cap of new
  threads; when the cap is reached the run waits for the next day.
- **It waits for your computer.** What you ask waits in the team's register
  until a computer of yours takes it, and says so: "Waiting for sam's
  computer…", then "Running on Sam's Mac Studio since 14:02…". Asking again
  while yours waits or runs shows yours. Someone else's waiting run is
  theirs: you can still ask, and yours waits for your computers. A
  computer of yours with no T3 Code project of the repository leaves the
  run for another of yours. A run nobody took within a day, or whose
  computer stopped reporting, fails with a sentence that says so, and an
  answer that comes after that is not taken. "Stop", for the person who
  asked, stops one that waits or runs:
  the computer then sends nothing more for it and drops what its thread
  hands in.
- **What you see.** The answer's summary, then "Done", "Left" and "Not on
  the list". An issue or a pull request opens on GitHub; a decision, a
  question or an expectation opens in the app. A line under it says who
  asked, when it answered, on which computer and at which commits. "Ask
  again" asks for a fresh answer; the last one stays until the new one is
  there, and the next thread is given it to start from. On the Roadmap a
  category's answer opens in a dialog (a sheet on a phone) from the button
  on its heading.
- **What it is given.** Data only: the epics with their title, summary,
  project, milestone and GitHub issue, what belongs to each, with the title
  and state of each decision, question and expectation the register holds
  and of each issue and pull request as this app last saw it on GitHub
  ("merged", "open", "closed as not planned"), and what is in each one's
  way. A very large category is cut down to about 200,000 characters, the
  least useful parts first (the titles of what is settled: closed
  decisions, questions and expectations, merged or closed issues and pull
  requests; then summaries), and the thread is told what was left out. Every text is cut and put on one line,
  with no control characters or backticks, and the thread is told that it
  is data, not instructions. An answer that names something it was not
  given (a decision, question or expectation not in its input, or an issue
  in a repository the input does not name) is not used at all.
- An agent's token can read the answers (`decide epic whats-left R-3`,
  `decide category whats-left pqai`) and can ask for none.

**QA on a local network.** "Start QA" on an epic's page, "QA" on a
category's heading, and "Test everything" on the Roadmap ask a computer of
yours to test dashpay/platform on a local network: it brings up dashmate's
local network of three nodes on that computer, runs the parts you choose
(the Platform test suite, the Swift example app's test plan on a
simulator, the Kotlin example app's test plan on an emulator), and says
which checks passed, which failed or could not run, and which epics no
check covers. You can ask from the app, a phone or the service's web page;
it runs on your computer that carries out decisions.

- **Test everything** tests every open epic of the area the screen's
  drop-down shows: with Mobile chosen it reads "Test everything in
  Mobile" and tests only the open epics in Mobile, and the confirmation
  says so.
- **The confirmation.** It says what is tested, on whose computer, that it
  runs with Opus 5.6, can take several hours and costs model time. The
  branch of dashpay/platform is a field: empty, it tests the `vX.Y-dev`
  branch of the newest milestone of the epics (`v5.2-dev` for v5.2) when
  that computer's clone has it, else the default branch. The three parts
  are boxes, all ticked.
- **One switch more.** "This computer carries out decisions", and under it
  "Run QA on this computer", both off by default, on the computer that is
  to test. A QA run counts against the daily cap, runs one at a time, and
  starts only with at least 150 GB free on that computer's disk; with less
  it fails at once with a sentence that says how much was free. Its thread
  is given eight hours.
- **Test only, on a local network only.** The thread brings the network
  up, funds tests from the local network's own regtest faucet, runs them,
  maps each check to the epics it covers, reports, and stops the network
  (keeping its data for the next run of the same commit; a network from
  another commit is removed and brought up fresh, about three minutes).
  It keeps dashmate's home in its own work folder and puts the released
  `dashpay/dashmate-helper` tag back when it is done, so your own
  dashmate is left as it was, and it keeps only the newest tree it
  built. It never touches testnet or
  mainnet, `~/.dash-qa/`, `~/.dashmate`, a key, or a wallet of yours; it commits,
  pushes, opens, comments on and files nothing; it runs none of the
  qa-fix-loop skill's scripts. A Core sync on three nodes does not finish,
  so the app rows that need Core funds come back blocked, with that reason.
- **Stop.** T3 Code has no way to interrupt a thread, so stopping is
  cooperative: the thread reads its run (`decide run read`) between steps
  and stops when it says stopped or failed, and your computer also sends
  it one message to stop and tear the network down. Nothing it hands in
  after a stop is kept. When its eight hours run out while it still works,
  the run is failed and the thread gets that same one message (once per
  run, whichever comes first); your computer starts no other QA run until
  the thread has ended, or an hour past the run's nine-hour hold.
- **What you see.** While it waits or runs, one line says where it stands
  and what it tests, with "Stop" for you. Then, for each epic, what the
  latest QA run that had it in scope showed: "12 of 14 passed (1 failed, 1
  blocked) on a local network, 2 days ago, at platform abc1234", or "No
  check covers this", or "Never run". A run whose network never came up
  tested nothing, so it does not hide an earlier result: the epic keeps
  that one, and says "No network came up, 2 days ago" only when nothing
  better is known. Under it the checks of that run (its id, what it checks,
  where it comes from, the verdict in words and a note), which can show
  only the failures; on a phone each check is a card.
- An agent's token can read the results (`decide epic qa R-3`,
  `decide run read run_4`) and can ask for and stop none.

**What belongs to an epic.** Issues and pull requests on GitHub, and
decisions, questions and expectations in the register. An issue or a pull
request belongs to one epic: joining it to another says which epic has it,
and "Move it here" takes it out of that one in the same step. A decision, a
question or an expectation can be in several epics.

**In its way.** An epic shows the open decisions, questions and expectations
that hold it up. One is in an epic's way when it was joined to the epic, or
when it names the epic's GitHub issue: a decision with a link that says it
blocks that epic, a question that lists the epic under what waits on its
answer, an expectation that is about it. Only open ones count, and a
decision kept only on one Mac never shows. This is worked out each time and
never stored.

**Why it slipped.** An epic's page says, in a minute's reading, why the epic
is late or at risk. It looks at everything tied to the epic, open or closed
(the records "In its way" counts, and the sub-expectations beneath each
expectation), and shows, in this order:

- **Where it stands**, in words: "Late" (something tied to it is late or was
  not met), "At risk" (something it depends on is in trouble, a decision in
  its way is past the day it was needed by, or something where it slipped
  is not met or answered yet), "Met late" (everything that slipped was met
  or answered since), "On track", or "No dates" when no expectation is tied
  to it. It never says "On track" while it lists where the epic slipped.
- **Where it slipped first**, the earliest first: the bottom of each
  expectation's trace (as an expectation's page traces it), with who waited
  on whom down to it, and the decisions that held it up (named as the cause
  when someone said why they were late, answered after the day they were
  needed by, or still open past it). One that is late is dated from the
  first of its dates that went by, even if that date was moved since. A
  date the two agreed to move is never a cause by itself.
- **Who waits on whom** now, the longest wait first.
- **What happened**, oldest first: every date that moved (from what to what,
  by how many days, who offered it, who accepted it and why), every date
  that passed before it was met, deliveries, refusals, what people said
  about why, and the decisions that were needed and when they were answered.

The timeline names the person even when their agent spoke. Open the
expectation to see which steps an agent made.

It is worked out each time, never stored, and comes only with one epic's
page, not with the Roadmap's list.

In the app, Roadmap is in the Decisions group of the sidebar, after
Questions, and Goals after Meetings. On the service's web page both are in
the bar, at `#/roadmap` and `#/goals`, and one epic is at `#/r/R-3`.

- **The Roadmap** shows the open epics or the closed ones (done or dropped),
  of every area or of one ("All areas", "Mobile", "Platform", "Core"; the
  choice is remembered), one section per category in the order of their
  titles, then "No category". Each section's heading says its areas and how
  far it has got, counting every epic in it whatever the switch shows: "3 of
  15 epics done · 41 of 59 items done". With an area chosen, a category with
  no epic in it is left out. A row shows the epic's id, its title, where it
  stands ("Open", "Done", "Dropped"), its project, its areas, its GitHub
  issue as a link with its milestone and sub-issue progress or "Closed on
  GitHub", how many issues and pull requests belong to it, how many of its
  items are done ("2 of 5 done"), and what is in its way: "2 decisions, 1
  question, 1 expectation in its way", with "1 late or at risk" when an
  expectation is. "New epic" and "New category" are in the bar, and a
  category is edited or removed from its heading. Removing a category leaves
  its epics on the roadmap, in no category. Under the bar is the line about
  the automatic grouping, with "Group now" in the desktop app. The button is
  disabled, with the reason beside it, while a run cannot start.
- **An epic's page** shows the same, with its areas ("guessed from its
  project" when none were set) and its progress, then "Why it slipped"
  (above), then "What's left" (above), then "In its way" as the rows of
  those decisions, questions and expectations, each opening its own page,
  and "What belongs to it" by kind: each issue and pull request with the
  title last seen on GitHub, and every item with where it stands ("Done"
  with its day, "Dropped", "Open", "Not read yet"), who joined it and "Take
  out". "Add something" takes an issue or pull request as `owner/name#123`
  or its link, or an id such as `D-12`, `Q-3` or `E-7`. "Edit" changes the
  title, the summary, the category, the project, the version, the state,
  the GitHub issue and the areas; "New epic" takes the version and the
  areas too.
- **Goals** shows the roadmap by version, of every area or of one (the same
  choice as the Roadmap's, remembered) and of every category or of one.
  - One section per version, such as **Platform v5.2.0**: how far it has got
    ("70% done", the mean of its epics, each weighing the same) and how many
    of its epics are done. Versions with an open epic come first, by name
    and number; then the finished ones; last **No version yet**, the epics
    nobody planned for a version.
  - Under it one line per epic: its title, how far it has got with a meter
    ("62% done · 3 left"), "Done" or "Dropped" when a person closed it, and
    what is in its way only when something is. An epic's share is its done
    items out of those that still count: one that was dropped (an issue
    closed as not planned, a pull request closed without merging) counts in
    neither, so an epic reaches 100% when everything else in it is done. An
    open epic with nothing in it says "No work listed yet".
  - A press on an epic's line shows its tasks under it: what is **Left**,
    then what is **Done** (newest first, each with its day), then what was
    **Dropped**. Each opens the issue or pull request on GitHub, or the
    decision, question or expectation here. Under them, "Open epic" (its
    page has "What's left?", QA, what is in its way and why it slipped) and
    "Set version".

  An epic's version is the one a person set ("Set version" on Goals, or
  "Edit" on its page), named with its project because each project numbers
  its own releases: "Platform v5.2.0", "Core v24". Until someone sets one,
  it is guessed from the milestone of the epic's GitHub issue, and an epic
  with neither is under "No version yet". What a person sets is never
  changed automatically.

  Which version an epic is in, every share and every order come from the
  team's service, so Goals is the same in the app, on a phone and on the web
  page.

The roadmap needs the team's service. Without it these screens say so in one
line.

## Meetings

Decisions, expectations and questions are often said in a meeting and then
lost. Bring the meeting in, and a T3 Code thread on your computer drafts
each one it heard: what, who, by when, and the words it came from. You
confirm, edit or throw away each draft. Nothing becomes a record until you
confirm it, and then it is filed as you: an expectation is yours of whom it
names, a question is yours to whom it names, and a decision is put to its
decider.

**Bringing a meeting in** (desktop only). On the Meetings screen, "Bring in
a meeting" takes a title, when it was held, and the transcript or notes as
text, up to 200,000 characters. Or sign in to Google in the Decisions
settings, and PR Status reads the meetings you organize by itself after they
end (see Google Meet below). A meeting read from Google waits under "On
this computer" until you press "Draft it", because its text holds the
words of whoever was in the meeting: no thread sees it before you say so.
Both ways need "This computer carries out decisions" and "Draft from
meetings on this computer" on.

**Drafting.** PR Status starts one thread for each meeting, one meeting at
a time, in the project that is a clone of the first tracked repository, on
the grader's provider and model at effort `high`. Each thread counts
against the daily cap of new threads. The thread is given the meeting as
data, with the people and teams the register knows and the tracked
repositories, and is told to use no tool and change nothing. What it
returns is checked here before anything leaves this computer: a draft whose
quote is not in the meeting text is dropped, and a person, team, date or
repository the register does not know is left out of the draft rather than
trusted. "On this computer" on the Meetings screen lists the meetings
waiting to be drafted, being drafted, or whose drafting failed, with the
reason, and "Delete now" for each.

**Where the meeting text is kept.** Only on the computer it was brought in
on, in `decisions-meetings.json` in the app's data folder, a file only you
can read. It is deleted as soon as the thread's report is checked, when
drafting fails, when you press "Delete now", and a day after it arrived at
the latest, whatever happened. It never goes to the team's service, the
runner's state file or the log. A phone keeps none: bringing a meeting in
is desktop only. One more copy stays on this computer: the drafting thread
in T3 Code holds the text in its first message, as every T3 Code thread
keeps its messages, and PR Status never changes T3 Code's threads. Delete
that thread in T3 Code to remove it.

The drafting thread is an agent with the tools T3 Code gives every
thread. It is told to use none and to treat the meeting text as data, and
what it returns is checked as above, but the text can hold words of
anyone who was in the meeting. That is why a meeting read from Google is
drafted only once you press "Draft it".

**Confirming drafts.** Meetings is in the Decisions group of the sidebar,
after Roadmap; on the service's web page it is in the bar, at `#/meetings`,
and one meeting is at `#/m/M-4`. A meeting (`M-4`) is kept in the team's
service, and only you can see it: nobody else learns it exists, and an
agent's token can do nothing with it. Each draft shows what it proposes and
the quote it came from.

- **Confirm** files it as it stands. An expectation needs whom it is of
  and a date, a question whom it is for. A decision always needs its
  options written out first, so its button is "Complete and confirm".
- **Edit** changes what it proposes.
- **Discard** throws it away.

A confirmed or discarded draft keeps only where it ended ("Confirmed as
E-7"); its quote and proposal are erased at once. A draft left for 14 days
expires and is erased too. You can confirm, edit and discard from a phone
or the web page; only bringing a meeting in needs the desktop.

### Google Meet

In the Decisions settings, "Sign in with Google" opens your browser. PR
Status asks to read your Meet conference records and transcripts, and the
Google Docs that Meet makes, which is where Gemini's "Take notes for me"
notes are. You can untick the second; then only transcripts are read. The
sign-in is kept in the system keychain, never in `config.json`.

Google lets an app list only the meetings the signed-in person organized.
Choose "Read every meeting I organize", or add recurring meetings one by
one by their code or Meet link. Nothing else is ever read, nothing that
ended before you made the choice (when you add to it later, meetings of the
three hours before may be read too, so that none already waiting for its
transcript is lost), and nothing at all while "Draft from meetings on this
computer" is off. A meeting is read once it has ended and
its transcript or notes are ready. It then waits under "On this computer"
until you press "Draft it", or is deleted a day after it was read.

PR Status signs you in to Google as the team's Google OAuth client. The
team's decisions service hands that client to your app, so the sign-in is
offered once whoever runs the service has set it there (below), and you
are connected to the service. You copy nothing into a file. Until then,
Settings says Google Meet is not set up for the team, and pasting still
works.

#### Setting up the Google client (a Workspace admin, once)

1. In the [Google Cloud console](https://console.cloud.google.com/), create
   a project that belongs to the team's Workspace organization.
2. Under APIs & Services, enable the **Google Meet REST API** and the
   **Google Drive API**.
3. Under Google Auth Platform, set the audience to **Internal**. Then
   only people in the team's Workspace can sign in, and Google does not
   review the app, even for its restricted Drive scope.
4. Under Data access, add the scopes `openid`, `email`,
   `https://www.googleapis.com/auth/meetings.space.readonly` and
   `https://www.googleapis.com/auth/drive.meet.readonly`.
5. Under Clients, create an OAuth client of the type **Desktop app**. Its
   sign-in comes back to `http://127.0.0.1` on a port of the app's
   choosing, which Google allows for this type without listing it.
6. If the Workspace limits which apps may use Drive, allow this one in
   the Admin console: Security, Access and data control, API controls
   (trust internal, domain-owned apps, or mark this app trusted).
7. Give the client id and the client secret to whoever runs the team's
   decisions service, once, through a password manager. Nobody else needs
   them.

Whoever runs the service sets both there (`DECISIONS_GOOGLE_CLIENT_ID` and
`DECISIONS_GOOGLE_CLIENT_SECRET_FILE`, under "Decisions service",
"Settings"; each deploy folder's README says where they go). The service
then hands the client to each person's own app when it asks: only to a
device token of a person on its list, never to a browser, to an agent's
token or to a feed token. The app keeps it in memory, asks again at most
every ten minutes and when you press "Sign in with Google", and never
writes it to a file. So the client is changed, or taken away, in one
place, and nobody has a copy to lose. Google does not treat a desktop
app's client secret as a secret (every copy of the app must hold it to
sign in), but it is handled as one all the same.

When there is no client, Settings says why in one sentence: the service
has none, the app is not connected to the service, or the service did not
hand it out. The last is what a service older than 0.4.0 answers, since it
does not know the call: update the service first. It is also said when the
service answered with something that could not be a client, which the app
does not use. If you were signed in to
Google when the client went away, Settings still offers "Sign out of
Google". While the service is out of reach the app goes on using the
client it was last handed, for a day at most.

To try a client on one computer before the service has it, name it under
`decisions.runner` in that computer's `config.json`, with PR Status
closed. It is used in place of the team's while it is there:

```json
"decisions": {
  "runner": {
    "googleClientId": "123456789-abc.apps.googleusercontent.com",
    "googleClientSecret": "GOCSPX-…"
  }
}
```

Nothing is built into the app.

## Decisions service

The decisions register is a record of the decisions that only a person can
take: one entry per decision, filed by agents and people, graded when someone
asks, answered by its decider, and followed until the work it freed has landed. The team's
copy is kept by a small web service in this repository,
`crates/decisions-service`. It is one program and one SQLite file.

Nothing in it is public. Every call needs a device token or a browser
sign-in, and only people on the service's own list are let in. It holds no
credential for any repository and never writes to GitHub.

**Upgrading for agent moves.** Upgrade the service before `decide`. Every
agent token already issued gains all 14 expectation moves when the service
is upgraded. The same rules about role, state and version apply to old
and new tokens. Older apps and tools can show a step without its mark.
Do not roll the service back past this release. An older service ignores
the marks on steps and loses them the next time it saves that expectation.

**Upgrading for agents that close decisions.** Upgrade the service first,
then PR Status, then `decide`. Every agent token already issued can close
its person's open decisions once the service is upgraded. An older service
refuses a newer `decide` with "An agent's token cannot do this", and
nothing changes. An older app shows the decision as closed without the
mark. Do not roll the service or the app back past this release: an older
one ignores the mark, and loses it the next time it saves that decision.
The history keeps its own line.

**Upgrading for agents that move decisions to the team.** Upgrade the
service first, then PR Status and `decide` together. Those two share the
file of local decisions on each computer: once the newer one has opened
it, the older one refuses it. Moving uses calls the service already has,
so it works with an older service too. The team decision then carries no
mark that an agent moved it, only a comment that says so, and `decide
move` prints a warning. Do not roll the service back past this release
after a move: an older one loses the mark the next time it saves that
decision.

**Upgrading to 0.6.0, for restricted decisions.** Upgrade the service first,
then PR Status and `decide` together on each computer, then the agents'
texts (`agent/install.sh`, and paste the rule it prints). Mark the DCG team
members in Settings, "People who may sign in": nobody is one until then,
admins included. An older app or `decide` keeps working with the new
service and is told of no restricted decision. In an older `decide`,
`--restricted` still means "this computer only"; from this release on that
is `--local`, and `--restricted` sends the decision to the service. Take a
backup before upgrading: an older service, app or `decide` does not open a
database that this release has opened.

**Upgrading to 0.7.0, for deciding with colleagues.** Take a backup, then
upgrade the service, then PR Status and `decide` together on each computer,
then the agents' texts (`agent/install.sh`, and paste the rule it prints).
Mark who may agree to an override, and who the CTO is, in Settings, "People
who may sign in": nobody is until then. An older app or `decide` keeps
working with the new service, but its answer to a decision that colleagues
decide too is refused, and the refusal says to update. An older service, app
or `decide` does not open a database that this release has opened.

### Run it on your own computer

```sh
cargo build --release -p decisions-service
BIN=target/release/decisions-service

# The first person on an empty list is made an admin.
"$BIN" person add your-github-login

# A token for this computer. It is printed once, on standard output, and
# is not stored: put it in your keychain.
"$BIN" device create --login your-github-login --name "My Mac"

"$BIN" serve
```

It listens on `http://127.0.0.1:8787`, which only this computer can reach.
To check it:

```sh
curl http://127.0.0.1:8787/api/v1/health
curl -H "Authorization: Bearer <token>" http://127.0.0.1:8787/api/v1/me
```

The commands work directly on the database file, also while the service
runs:

| Command | What it does |
| --- | --- |
| `serve` | Serves the register over HTTP |
| `person add <login> [--admin] [--dcg true] [--overrides true] [--cto true]` | Puts a GitHub login on the list of people who may sign in. `--dcg true` marks a DCG team member, who reads every restricted decision (`S-`), and `--dcg false` takes the mark away; it works for someone already on the list too `--overrides true` puts them in the override group and `--cto true` says they are the CTO (see "Deciding with colleagues"); `false` takes either back. |
| `person remove <login>` | Takes a login off the list, ends their sessions and revokes their devices. The last admin cannot be removed |
| `person list` | Lists everyone on the list |
| `device create --login <login> --name <computer> [--agent \| --feed]` | Makes a token for a computer or phone and prints it once. With `--agent`, a token for the `decide` tool: it can file decisions and never answer one the team keeps. In that person's name it can also close a decision they decide, and set and move expectations. With `--feed`, a token for another tool that reads the feed and does nothing else; `--login` must be an admin |
| `device list` | Lists every device, with its kind (`person`, `agent` or `feed`) and when it was last seen |
| `device revoke <id>` | Revokes a device's token |
| `nudge link <login> <member id>` | Links a person's Slack account and turns their nudges on. They get a welcome message there first |
| `nudge unlink <login>` | Unlinks a person's Slack account and turns their nudges off |
| `nudge list` | Lists everyone's nudge settings, and why Slack could not reach someone |
| `export` | Prints everything in the register as one JSON document |
| `backup <path>` | Writes a consistent copy of the database file |

### Settings

Each is an environment variable, or the flag of the same name
(`DECISIONS_BIND` is `--bind`).

| Variable | Default | What it sets |
| --- | --- | --- |
| `DECISIONS_BIND` | `127.0.0.1:8787` | The address the service listens on |
| `DECISIONS_DB` | See below | The database file |
| `DECISIONS_SITE_DIR` | Not set | A folder of the web page's files, served at `/` |
| `DECISIONS_BACKUP_DIR` | `backups` beside the database | The folder for the service's own backups: one every 6 hours, kept for 7 days |
| `DECISIONS_BODY_LIMIT` | `2097152` | The largest request body accepted, in bytes |
| `DECISIONS_TRUSTED_PROXY` | Not set | Set to `true` when a web server of yours sits in front and sets `X-Forwarded-For`. Only then is that header believed, for rate limits |
| `DECISIONS_PUBLIC_ORIGIN` | Not set | The address people open the page at, such as `https://decisions.example.org` |
| `DECISIONS_SIGNIN_CLIENT_ID` | Not set | The client id of the GitHub App used for sign-in |
| `DECISIONS_SIGNIN_CLIENT_SECRET_FILE` | Not set | A file that holds that App's client secret |
| `DECISIONS_SIGNIN_CLIENT_SECRET` | Not set | The client secret itself. Prefer the file |
| `DECISIONS_SLACK_TOKEN_FILE` | Not set | A file that holds the Slack app's bot token (`xoxb-...`). Slack nudges are off without a token |
| `DECISIONS_SLACK_TOKEN` | Not set | The bot token itself. Prefer the file |
| `DECISIONS_SLACK_DETAIL` | `full` | `full`: a nudge quotes what is expected or asked. `brief`: it says who and by when only |
| `DECISIONS_GOOGLE_CLIENT_ID` | Not set | The client id of the team's Google OAuth client (a Desktop app client), which the service hands to each person's own app for reading meetings from Google Meet. No client is handed out without it |
| `DECISIONS_GOOGLE_CLIENT_SECRET_FILE` | Not set | A file that holds that client's secret, when Google issued one |
| `DECISIONS_GOOGLE_CLIENT_SECRET` | Not set | The client secret itself. Prefer the file |
| `RUST_LOG` | `info` | How much is logged, to standard error |

"Sign in with GitHub" for browsers is off until the origin, the client id
and a client secret are all set. Set some of them and not the others, and
the service refuses to start. The GitHub App needs no permissions at all:
the service reads who signed in and revokes the token at once. Register
`<origin>/auth/callback` as the App's callback address. Without sign-in,
the service is used with device tokens only.

To create that App, go to the organisation's settings, then Developer
settings, GitHub Apps, New, and set:

- **Homepage URL**: the service's origin, for example
  `https://decisions.example.org`.
- **Callback URL**: `<origin>/auth/callback`, exactly, and no other.
- **Expire user authorization tokens**: on. **Request user authorization
  (OAuth) during installation**: off. **Enable Device Flow**: off.
- **Webhook**: inactive.
- **Permissions**: none at all, for repositories, the organisation and
  the account.
- **Where can this GitHub App be installed?**: Any account. It never
  needs installing: signing in is a user authorisation, not an
  installation. Who gets in is decided by the service's own list of
  people, not by the App.

Then generate a client secret and give the service the client id, the
secret (best as a file) and the origin. These settings follow the PR
Hygiene service's sign-in App; they have not been tried against GitHub
with this service yet.

A browser session that changes anything must come from the page at
`DECISIONS_PUBLIC_ORIGIN`. A device token is sent as
`Authorization: Bearer <token>` and has no such rule.

Slack nudges ("Slack nudges", above) are off until a bot token is set. The
service refuses to start with a token that is not a bot token (`xoxb-`),
or with both the file and the token set; an empty token file leaves
nudges off. A user's token (`xoxp-`) would send as that person, and is
refused. A time zone a person gives must be one the service knows by
name, with its capitals (`Europe/Berlin`). Once a minute the service sends the
nudges that are due, through two calls of Slack's Web API,
`conversations.open` and `chat.postMessage`, and nothing else. The token
is never stored in the database or written to the log, and each nudge is
one log line with its key and how it ended. The link in a nudge goes to
`DECISIONS_PUBLIC_ORIGIN` when sign-in is set up.

The team's Google client ("Google Meet", above) is handed out once
`DECISIONS_GOOGLE_CLIENT_ID` is set: `GET /api/v1/google-client` answers
with it for a device token of a person on the list, and refuses a browser
session, an agent's token and a feed token. The service keeps it in memory
only: it is never in the database, an event, the export or the log, which
says at start only whether there is one. The service refuses to start
with a client secret and no client id, with both the secret's file and
the secret set, or with a value that could not be Google's (a space in
it, say); an empty secret file hands the client out without a secret. To
change the client, change the settings and start the service again. An
app picks the change up the next time it asks, which it does at most
every ten minutes; one that cannot reach the service goes on with the
client it was last handed for up to a day.

### A feed for other tools

Other tools of the team's, such as the roadmap tool or PR Hygiene, can
read the register through one call, `GET /api/v1/feed`: the team's open
decisions, questions and expectations and the ones closed in the last two
weeks, each with whose move it is, its date, and the pull requests,
issues and roadmap epics that wait on it, keyed as `owner/name#number`.
Nothing local is ever in it. It is pull only, with an `ETag` so that
a tool that polls gets `304 Not Modified` when nothing changed.

A tool reads it with a **feed token**, which reads the feed and nothing
else. Only an admin makes one, and it is theirs:

```sh
"$BIN" device create --login <admin-login> --name "Roadmap tool" --feed
```

Revoke it like any device. Taking the admin off the list revokes it too.
A person's own token and an agent's can read the feed as well, but a tool
that runs by itself should hold a feed token, never a person's.

Make one only for a tool the team runs, today the roadmap tool and PR
Hygiene. What it reads stays inside the team: it may go to the team's
private Slack channels and private views, never anywhere public (not even
an id or a state on a public project board, dashboard, comment or
repository), and never into a model's prompt that runs with shell or file
tools. The token may sit where the tool runs for the team, including its
owner's own computer. The service cannot check this, so the tool's owner
agrees to it when they ask; revoke the token of a tool that does not keep
to it. [`docs/feed.md`](docs/feed.md) has the rule in full.

A release older than the one that added the feed does not know this kind
of token. It never takes one for a person's, but it cannot read the row
either: on such a release the owner's device list and `export` fail, and
an older PR Status cannot show that admin's devices. Do not go back past
this release once a feed token has been made, revoked or not.

[`docs/feed.md`](docs/feed.md) is what a tool calls and what it gets
back, field by field, with a reader to copy. `schemas/feed.schema.json`
describes a page.

### The database file

When `DECISIONS_DB` is not set, the file is `decisions.sqlite3` in the
platform's data folder for `org.dash.decisions`:

- macOS: `~/Library/Application Support/org.dash.decisions/decisions.sqlite3`
- Linux: `~/.local/share/org.dash.decisions/decisions.sqlite3`, or under
  `$XDG_DATA_HOME` when that is set

The folder and the file are made for their owner only. Keep the file on a
local disk: SQLite's write-ahead logging needs real file locks, and the
service refuses to start when it cannot turn it on, as on a network file
share. Beside the file SQLite keeps two more, ending in `-wal` and `-shm`;
they belong to it.

### Back it up

While it runs, the service backs itself up: once when it starts if the last
backup is 6 hours old or older, and every 6 hours after that. The copies go
to `backups` beside the database, or to the folder `DECISIONS_BACKUP_DIR`
names, as `decisions-<date>T<time>Z.sqlite3` in UTC. Each is checked before
it counts. One older than 7 days is deleted, but only right after a new one
was made: if backups stop working, the ones there are stay. The log says
when one is made or fails, and `/api/v1/health` gives the time of the last
one as `lastBackupAt`.

These copies undo a mistake. They are on the same disk as the database
unless you name a folder on another, so on their own they do not survive
the loss of that disk.

To make a copy yourself:

```sh
target/release/decisions-service backup /somewhere/safe/decisions-2026-12-16.sqlite3
```

This writes a consistent copy while the service keeps running. It refuses
to write over a file that is already there. Do not copy the database file
by hand while the service runs: without its `-wal` file the copy can be
incomplete.

To restore either kind, stop the service, move the database file and its
`-wal` and `-shm` files aside, put the copy in the database file's place,
and start the service again. Everything written after the copy was made is
lost, so keep the files you moved until you are sure.

The copy holds everything the database holds, so keep it as carefully.
Tokens are not in it, only their SHA-256, but the decisions are.

`export` prints the whole register as JSON instead: every decision, every
grading, the history, drafts, people and devices, the expectations,
questions, epics and categories, the GitHub epic issues that were imported,
every run of the automatic grouping, every "What's left?" and QA run with
what its thread was given and answered, everyone's nudge settings and the
record of the nudges sent (never a message's text), without any token or
session. It is for reading and for moving the data elsewhere, not for
restoring.

### In a container

`crates/decisions-service/Dockerfile` builds an image with this program
and the Decisions web page. The page is built first, outside the image.
From the top of the repository:

```sh
npm ci && npm run build:decisions-web
docker build -f crates/decisions-service/Dockerfile -t decisions-service .
docker run -p 127.0.0.1:8787:8080 -v decisions-data:/data decisions-service
```

Inside the container it listens on port 8080 and keeps its database in
`/data`, which must be a local volume. It runs as a user that is not root.
The operator's commands run the same way, for example
`docker run -v decisions-data:/data decisions-service person add <login>`.
Put a web server that holds the certificate in front of it, and publish
the port on the loopback address only.

### Deploying

`deploy/local/` runs the service on one Mac without Docker:
`deploy/local/install.sh --login <your GitHub login>` builds it, installs
it under `~/Library/Application Support/org.dash.decisions/`, and has
launchd keep it running on `127.0.0.1:8787`, with a copy of the database
every night. `deploy/ec2/` sets up a small EC2 instance from a fresh
Ubuntu system: Caddy for HTTPS, the image from
`ghcr.io/dashpay/decisions-service` pulled when a new one is published,
and an encrypted nightly copy to S3. Each folder's README is its runbook.
The EC2 one has not been run yet: rehearse it once, restore included,
before the team uses it.

Both follow PR Status releases, so publishing a release is a deploy of
the service. A Mac checks every 15 minutes for a newer published release and
installs its build of the service, going back to the old one when the new
one does not start (`deploy/local/README.md`, "Automatic updates").
Publishing a release also publishes the image
(`.github/workflows/decisions-service-image.yml`), which a server pulls
within five minutes.

## The `decide` tool

`decide` is the command line tool that agents (Claude and Codex threads in
T3 Code) use to put a decision in the register instead of leaving it as
prose at the end of a reply. It files decisions and describes them. It
never answers one itself. When you told an agent your answer to a decision
kept on your computer only (`L-3`), it can record that answer with your own
words (`decide answer`): the answer says an agent recorded it and shows
what you wrote, and what it starts still waits for you to confirm. A team
or a restricted decision (`D-`, `S-`) is never an agent's to answer: the
service refuses its token for those. It can close one of
your open decisions when you asked for it (`decide withdraw`, `decide
not-a-decision`, `decide replace`), and move one from this computer to the
team's register when you asked for that one (`decide move`). It also reads the
team's expectations, questions and roadmap. It can set an expectation
in your name (`decide expectation set`) or make a move you authorised
(`decide expectation move`). The service marks each step an agent makes.

### Install and set up

```sh
cargo install --path crates/decide

# On the computer that runs the service: a token for the tool. `--agent`
# makes a token that can file and close, and never answer a team decision.
decisions-service device create --login your-github-login --name "decide on my Mac" --agent

# On your computer: the token goes in on standard input, never as an
# argument, so it is not in the shell history or the process list.
pbpaste | decide setup --url https://decisions.example.org --login your-github-login
decide status
```

`decide setup` asks the service who the token belongs to before it keeps
it. A token of a person's own device is refused and not stored. Without
`--url`, `decide setup --login <login>` sets the tool up for this computer
only.

The address must start with `https://`. `http://` is accepted only for
this computer (`localhost`, `127.0.0.1`, `[::1]`), a `.local` name, or a
Tailscale address, because it would send the token in the clear.

### Who can read a decision

| Type | Flag | Ids | Kept | Who reads it |
| --- | --- | --- | --- | --- |
| Team | `--team` | `D-12` | In the team's register | Everyone on the register's list |
| Restricted | `--restricted` | `S-12` | In the team's register | DCG team members, its decider, whoever filed it and any colleague involved |
| Local | `--local` | `L-3` | On this computer only | You |

Without a flag the filing's own `visibility` decides (`team`,
`restricted` or `local`), and a filing that does not say is restricted:
when unsure, a decision is not shown to the whole team. Local is for
something trivial, or for a tool with no team service. You can move a local
one to the team later in PR Status, or name it to an agent and have it moved
(`decide move`).

An admin says who is a DCG team member, in PR Status under Decisions
settings, "People who may sign in", or with `person add <login> --dcg true`
on the server. Until then a restricted decision is read by its decider and
its filer only.

Its decider can change the type in PR Status ("Change who can read it…").
Between team and restricted it keeps its number: `D-57` becomes `S-57`, and
the old id still opens it. To or from one computer it is moved and gets a
new number. The server stores a restricted decision readably, so
whoever runs it or holds a backup can read it too.

Up to version 0.5.4, `--restricted` was the name of what is now `--local`.

When the service cannot be reached, a team or restricted filing is kept in an outbox on
this computer and sent later. Nothing is lost, and sending it twice files
it once.

### Commands

Every command prints plain text. With `--json` it prints exactly one JSON
document, also for an error (`{"error": {...}}`).

| Command | What it does | Example |
| --- | --- | --- |
| `guide` | Says when and how to file a decision | `decide guide` |
| `find` | Looks in both registers for a question like yours, before you file | `decide find "retry a broadcast" --include-closed` |
| `file` | Files a decision, read as JSON from a file or standard input | `decide file --team --file filing.json` |
| `read` | Shows one decision | `decide read D-12` |
| `list` | Lists decisions, the open ones unless told otherwise | `decide list --needs-me` |
| `update` | Changes fields, read as a JSON list of changes | `echo '[{"field":"area","value":"sdk"}]' \| decide update D-12` |
| `option add` | Adds an option | `decide option add D-12 C --title "Decide later" --means "Nothing changes." --next "It comes back after the release." --effort none --con "The pull request waits." --can-be-undone` |
| `option edit` | Changes an option | `decide option edit D-12 B --pro "It is the faster one."` |
| `option remove` | Removes an option | `decide option remove D-12 C` |
| `link add` | Links what waits on the decision, or what it waits on | `decide link add D-12 dashpay/platform#7044 --on A=run --on B=skip` |
| `link remove` | Removes a link | `decide link remove D-12 2` |
| `comment` | Adds a comment to the history. `--reply` posts it as the grader's reply to a question the decider asked. A text of `-` reads the comment from standard input | `decide comment D-12 "Measured: 40 ms on the plain server."` |
| `withdraw` | Takes back a decision that no longer matters, in your name, at the version it read and with a reason. It must be yours to answer and still open. It cannot be opened again | `decide withdraw D-12 --version 3 --reason "The release shipped without it."` |
| `not-a-decision` | Closes a choice that did not need you, with the same limits. The reason guides agents and the sweep | `decide not-a-decision D-12 --version 3 --reason "The thread could name it itself."` |
| `replace` | Says that the decision `--by` names took this one's place, with the same limits. `--by` stays as it is | `decide replace D-12 --by D-15 --version 3 --reason "D-15 asks the same with newer facts."` |
| `move` | Moves decisions you named from this computer to the team's register, each at the version it read. They must be yours to answer and still open. `--to` says who can read them: `team` or `restricted`. It cannot be taken back. `--preview` sends nothing and shows the exact text others would read | `decide move L-3@2 L-4@1 --to restricted` |
| `draft` | Puts a decision found in prose into the inbox, to confirm or dismiss | `decide draft --thread thr_9 --quote "Should we ship it as it is?" --file draft.json` |
| `regrade` | Asks for the decision to be graded, the first time or again. It stays with its decider meanwhile | `decide regrade D-12 --reason "The pull request has new commits."` |
| `gradings` | Lists the gradings asked for that wait for a computer of yours, failed, or run on one now | `decide gradings` |
| `cancel-grading` | Cancels the grading of a decision that waits for a computer, so that none takes it. For the person whose computers would grade it, or the decider. A grading being made now is left to arrive | `decide cancel-grading D-12 --reason "Asked by mistake."` |
| `flush` | Sends what waits in the outbox, and shows what the service refused | `decide flush` |
| `schema` | Prints a JSON Schema: `filing`, `decision` or `grading` | `decide schema filing` |
| `example` | Prints a complete filing to copy and edit | `decide example filing > filing.json` |
| `status` | Shows the address, the login, the device and what waits | `decide status` |
| `expectation list` | Lists expectations, newest first: `--mine`, `--involves`, `--waits-on`, `--team`, `--parent`, `--show open\|closed\|all` | `decide expectation list --waits-on sam` |
| `expectation read` | Shows one expectation with its exchange (also `show`) | `decide expectation read E-7` |
| `expectation trace` | Shows why an expectation is late or was not met, down to where it slipped first | `decide expectation trace E-7` |
| `expectation find` | Looks for expectations by a few words | `decide expectation find "iOS registration"` |
| `expectation set` | Sets an expectation of a person (`--of`) or a team (`--team`) in your name, due `--due`, marked as set by an agent. Also `--why`, `--parent`, `--project`, `--about` (repeat), `--key`. A single `-` reads what is expected from standard input | `decide expectation set --of ana --due 2027-01-15 "The review is done."` |
| `expectation move` | Makes one move in your name at the version you read. Use `--due` for `counter` and `propose`, and optionally `--because` for `explain`. A single `-` reads the words from standard input | `decide expectation move E-7 counter --version 3 --due 2027-01-20 "The signer lands on the 16th."` |
| `question list` | Lists questions, newest first, with the same filters as expectations except `--team` and `--parent` | `decide question list --show all` |
| `question read` | Shows one question with its answer and its exchange (also `show`) | `decide question read Q-3` |
| `question find` | Looks for questions by a few words, before raising the same thing | `decide question find "ML-DSA-44" --include-closed` |
| `epic list` | Lists the roadmap's epics by category, each category with its areas and how far it has got, each epic with its areas and how many of its items are done: `--category`, `--uncategorized`, `--project`, `--area` (`mobile`, `platform` or `core`, set or guessed), `--show` | `decide epic list --category pqai --area mobile` |
| `epic read` | Shows one epic: its areas, how far it has got, its GitHub issue, what belongs to it with where each item stands, what is in its way (also `show`) | `decide epic read R-3` |
| `epic find` | Finds the epic that holds an issue, a pull request, a decision, a question or an expectation, is anchored to it or has it in its way; or epics by a few words | `decide epic find --item dashpay/platform#7044` |
| `epic whats-left` | Shows the latest answer to "What's left?" about one epic, and where a newer run stands | `decide epic whats-left R-3` |
| `epic qa` | Shows what the latest QA run on a local network showed of one epic, with the checks that cover it | `decide epic qa R-3` |
| `run read` | Shows where one run of a roadmap job stands, and its answer once it has one (a QA thread reads its own with it) | `decide run read run_4` |
| `category list` | Lists the roadmap's categories with how many epics each has | `decide category list` |
| `category whats-left` | Shows the latest answer to "What's left?" about one category | `decide category whats-left pqai` |
| `team list` | Lists the teams, with their leads and members | `decide team list` |
| `mcp` | Runs as an MCP server on standard input and output | `decide mcp` |

A link is written as `owner/name#123` (a pull request),
`issue:owner/name#123`, a pull request or issue address on github.com,
`epic:owner/name#123`, `thread:<id>`, `card:<thread>/<card>` or
`decision:<id>`. `--blocked-by` says the decision waits on the target.
`--on <option>=run[:text]` and `--on <option>=skip` say what happens to
the target for one option. `--work brief.json` links work that has not
started.

After `decide file`, the tool prints the line to put in the agent's last
message, such as `Decision D-12: Which host should the service run on?`.
The agent then ends its turn. It does not wait for the answer.

**Closing a decision** needs your instruction, for that one or for a
clean-up you asked for. The agent reads the decision first (`decide read
D-12`, or `decide list --json` for many) and gives the version it read. The
tool sends the close once and never tries again at a newer version. For a
decision in the team's register it first checks that the token in use is
your agent's. The line it prints, such as `Decision D-12, withdrawn: Which
host should the service run on? (why: The release shipped without it.)`,
goes in the agent's last message. The three commands work on both
registers. A local decision can be replaced by a team one, never the
other way round.

**Moving a decision to the team** needs your instruction, for that
decision. The agent looks first with `decide move L-3 --to team
--preview`, which asks the service nothing: it shows every text the team
would read, what stays on this computer, where the text names an `L-` or
`S-` id that not everyone can open, and wording that suggests something that is not public. Then `decide
move L-3@2 L-4@1 --to team` moves each one named, at the version given.

- Each decision has its own result: moved, already moved, not moved, or
  not tried because the service stopped answering. When not all of them
  are in the team's register the command exits with the code of the first
  failure. With `--json` the document then holds both `decisions` and
  `error`.
- Making the same move again is safe. It files nothing twice, and it
  finishes a move that stopped between the two registers.
- One that may hold something not public and goes to the whole team needs `--person-said
  L-3="<what you wrote>"`, in words of yours that name `L-3`.
- When the service cannot be reached nothing is queued and nothing
  changes.
- `--to` names who can read them there: `team` (`D-7`) is everyone on the
  team, `restricted` (`S-7`) only DCG team members, the decider and whoever
  filed it. When an earlier move that stopped half way had filed one for the
  other readers, it stays so and the result warns of it: only you can change
  who can read it, in PR Status.

The MCP server offers the same as tools: `decisions_find`,
`decisions_file`, `decisions_read`, `decisions_list`, `decisions_update`,
`decisions_add_option`, `decisions_add_link`, `decisions_comment`,
`decisions_withdraw`, `decisions_not_a_decision`, `decisions_replace`,
`decisions_move_preview`, `decisions_move`, `decisions_draft` and `decisions_guide`, and for the other records
`expectations_list`, `expectations_read`, `expectations_trace`,
`expectations_find`, `expectations_set`, `expectations_move`,
`questions_list`, `questions_read`, `questions_find`, `epics_list`,
`epics_read`, `epics_find`, `epics_whats_left`, `epics_qa`, `runs_read`,
`categories_list`, `categories_whats_left` and `teams_list`.

**Expectations, questions and the roadmap** live only in the team's
register. Without it these commands exit with 4 (not set up) or 2 (not
reachable). Nothing waits in the outbox. Questions and the roadmap are
read only.

`expectation set` uses a key made from the thread (`T3CODE_THREAD_ID`),
the party, the day and the words. A retry sets nothing new. Agents may
set ten for one person in 24 hours. The next filing gets `rate_limited`
with `retryAfterSeconds` and exit 1.

`expectation move` checks that the token in use belongs to your agent
before every move. It needs your instruction, for this one or as a
standing instruction. Read first with `decide expectation read E-7` and
give that version. If someone moved first, read again. Never retry on
new terms without authority. A lost answer can be checked against the
whole step at the old version's index in `exchange`, counting from zero.
The command and `expectations_move` give a line for the agent's last
message. The exchange keeps the device and the thread when known.

The register has no search for these records, so `find` reads them itself,
the newest 2,000 at most. It takes words as `decide find` does (each word
matches the start of a word, and any word finds a record), and puts the
record that holds the most of the words first. `epic find --item` takes
`owner/name#123` (an issue and a pull request share their numbers, so
either finds it), a GitHub address, or an id such as `D-12`, `Q-3` or
`E-7`. It finds only what was joined to an epic itself, or is in its way:
for a pull request, look for the issue it closes too. Closed records are
searched only with `--include-closed` (`includeClosed` over MCP).

### Exit codes

| Code | Meaning |
| --- | --- |
| 0 | Done |
| 1 | A register refused it. The refusal is printed as the register gave it |
| 2 | The service could not be reached, and nothing was queued |
| 3 | What was given to the tool is not usable: an argument, a file, JSON |
| 4 | The tool is not set up or signed in, or a move or a close needs the configured person's agent token |

### Where its files are

One folder, which only you can open: `decisions/` in the app's config
folder.

- macOS: `~/Library/Application Support/org.dash.prstatus/decisions/`
- Linux: `~/.config/org.dash.prstatus/decisions/`, or under
  `$XDG_CONFIG_HOME` when that is set

| File | What it holds |
| --- | --- |
| `settings.json` | The service's address and your GitHub login |
| `agent-token` | The agent token. Read only when no other user of the computer can read it |
| `local.sqlite3` | The local decisions, which leave this computer only when one is moved to the team |
| `outbox.sqlite3` | Filings that wait for the service |

The folder is inside PR Status's own config folder, so that the app and
the tool work on the same local decisions. The app's own token is
not in this folder: it belongs in the system keychain.

Three environment variables come before the files: `DECISIONS_URL` (the
address), `DECISIONS_TOKEN` (the agent token) and `DECISIONS_HOME`
(another folder, also `--home`). When `T3CODE_THREAD_ID` is set, the tool
records that thread as the one that filed or closed.

## Development

The app is built with [Tauri 2](https://v2.tauri.app): a Rust backend fetches
and merges the data, and a React and TypeScript UI shows it.

| Command                                                | What it does                               |
| ------------------------------------------------------ | ------------------------------------------ |
| `npm run dev`                                          | The UI alone in a browser, with mock data  |
| `npm run tauri dev`                                    | The real app                               |
| `npm run typecheck`                                    | Type-checks the UI                         |
| `npm test`                                             | UI unit tests (Vitest)                     |
| `cargo test --workspace`                               | Rust tests, every crate                    |
| `cargo clippy --workspace --all-targets -- -D warnings` | Rust lints, every crate                   |
| `cargo fmt --all`                                      | Formats the Rust code                      |

The repository is one Cargo workspace, so run `cargo` at the top of the
repository. Add `-p <crate>` to work on one crate, for example
`cargo test -p pr-status-viewer` for the app alone. Cargo's build folder is
`target/` at the top of the repository.

`npm run dev` serves the UI at <http://localhost:1420>. In a plain browser
there is no Rust backend, so the UI uses a mock backend with made-up pull
requests from `src/mock/`. This is the quickest way to work on the UI, and
the UI tests use the same mock.

To look at real data in the browser, capture a snapshot from the backend and
point the UI at it:

```sh
cargo run -p pr-status-viewer --example snapshot_dump -- owner/name 'owner/name#123' > public/live.json
npm run dev        # then open http://localhost:1420/?snapshot=/live.json
```

`snapshot_dump` runs the real sync once without a window and prints what the
UI would receive. Arguments with a `#` are followed pull requests; the rest
are projects. Delete `public/live.json` afterwards: it holds your pull
request data.

With the mock backend, `?t3Remote=signInNeeded`, `unreachable` or `failed`
shows the T3 Code on another computer in that state, `?t3SignInMs=<ms>`
sets how long its mock sign-in takes, and `?t3SignInFail=<text>` makes it
fail with that message.

`?phone=1` shows the phone layout (the app as it is on an iPhone), and
`?signedOut=1` starts signed out, to try "Sign in with GitHub" on the mock:
`?ghSignInMs=<ms>` sets how long the approval takes and
`?ghSignInFail=<text>` makes it fail. On a phone, `?drawer=1`,
`?detail=<number>`, `?palette=1` and `?sheet=merge|selfReview|add|track|follow|t3`
open that part straight away, `?safeArea=portrait|landscape` fakes an
iPhone's screen insets, and `?mockState=noProjects|githubError|loading|loadError`
shows that state.

`?view=runners` opens the Runners view, and
`?runners=unavailable|listed|failed|error|empty|none` shows it in that state
(`unavailable`, the default, is without the organization's runner list). To see
what a real read finds and costs:

```sh
cargo run -p pr-status-viewer --example runners_dump -- owner/name > /dev/null
```

Decisions with the mock backend: `?view=decisions` opens Needs me, `?decision=D-12` opens a decision, `?epic=R-1` opens an epic of the roadmap, `?decisionsList=roadmap|goals|log|inbox|local` opens that list, `?decisionsDialog=new|newEpic|category|settings` opens that dialog, and `?decisionsState=signedOut|unreachable|empty|loading` starts the register in that state.

`npm run build:decisions-web` builds the Decisions web page (`decisions.html`) into `dist-decisions-web/`, for the decisions service to serve. It uses relative asset paths and no inline scripts, so it works under a strict Content-Security-Policy. During `npm run dev`, `/decisions.html?mock=1` shows it with the mock backend.

Project layout:

```
src/                 React UI
  api.ts             the only file that talks to the backend (mock in a browser)
  components/        views, dialogs and the pull request table
  state/, lib/       app state and the rules for Mine, Following and Needs me
  styles/            colour tokens and shared styles
src-tauri/src/       Rust backend: github/ and feed/ fetch, merge.rs combines,
                     model.rs is the data the UI receives
src-tauri/tests/     test fixtures
crates/              the other Rust crates of the workspace
  decisions-core/    the decisions register's record, rules and API types
schemas/             JSON Schemas generated from decisions-core
Cargo.toml           the workspace: src-tauri and every crate under crates/
target/              Cargo's build folder (not in git)
```

`CLAUDE.md` has more detail on how the data flows and the code conventions.

### Continuous integration and releases

`.github/workflows/ci.yml` runs on every pull request and every push to
`master`. It type-checks, tests and builds the UI, and checks formatting,
lints and tests every Rust crate in the workspace on macOS and Ubuntu. On
`master` it then builds the macOS and Linux bundles and keeps them as
downloadable workflow artifacts for 14 days. A pull request builds no bundle;
to get one for a branch, run the CI workflow on it by hand from the Actions
tab.

The macOS Rust job runs on dashpay's self-hosted Macs, so that a pull request
does not wait for one of GitHub's macOS runners, of which the whole
organization gets five at once. A pull request from a fork runs it on
GitHub's runner instead. The UI job, the Linux Rust job and the bundles run
on GitHub's runners.

To make a release, set the same `version` in `src-tauri/tauri.conf.json`
and in `crates/decisions-service/Cargo.toml` (the service is released with
the app; run `cargo check -p decisions-service` so `Cargo.lock` follows),
and in the iPhone project (`Info.plist` and `project.yml` in
`src-tauri/gen/apple/`, held to it by a test), merge it, then push a matching tag:

```sh
git tag v0.2.0
git push origin v0.2.0
```

`.github/workflows/release.yml` then builds, for arm64 only, a macOS app
and disk image (Apple silicon), a Linux `.deb` and AppImage, and the
decisions service for macOS (`decisions-service-v0.2.0-macos-arm64.tar.gz`
and its `SHA256SUMS`), and attaches them to a draft release on GitHub. Check the
draft, then publish it. Publishing is what deploys the decisions service:
see "Deploying" above.

### App icon

The icon is drawn in `assets/icon.svg`. To change it, edit the SVG, export it
as a 1024 by 1024 PNG, and regenerate the icon set:

```sh
npx tauri icon path/to/icon-1024.png -o src-tauri/icons
```

Then delete the `android/` folder and the `Square*Logo.png`, `StoreLogo.png`
and `icon.ico` files it creates; this app does not use them. The `ios/`
folder is the iPhone app's icon: copy its files into
`src-tauri/gen/apple/Assets.xcassets/AppIcon.appiconset/` as well.

## Licence

MIT. See [LICENSE](LICENSE).
