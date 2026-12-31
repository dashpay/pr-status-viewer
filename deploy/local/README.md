# The decisions service on your own Mac

This folder runs the decisions service on one Mac, for its owner. There is
no Docker: the service is a native program that launchd keeps running. It
listens on `http://127.0.0.1:8787`, which only this Mac can reach.

The service, its settings and its commands are described in the
repository's `README.md`, section "Decisions service". This page is the
runbook for this one way of running it.

## What is where

| What | Where |
| --- | --- |
| The program | `~/Library/Application Support/org.dash.decisions/bin/decisions-service` |
| The nightly backup script | `~/Library/Application Support/org.dash.decisions/bin/backup.sh` |
| The update script | `~/Library/Application Support/org.dash.decisions/bin/update.sh`, with `common.sh` beside it |
| The web page | `~/Library/Application Support/org.dash.decisions/site/` |
| The database | `~/Library/Application Support/org.dash.decisions/decisions.sqlite3`, with its `-wal` and `-shm` files |
| Backups | `~/Library/Application Support/org.dash.decisions/backups/` |
| Logs | `~/Library/Logs/org.dash.decisions/service.log`, `backup.log` and `update.log` |
| The service's agent | `~/Library/LaunchAgents/org.dash.decisions.service.plist` |
| The backup's agent | `~/Library/LaunchAgents/org.dash.decisions.backup.plist` |
| The update's agent | `~/Library/LaunchAgents/org.dash.decisions.update.plist` |

The data folder and the log folder are for you only (mode 0700), and so
are the files in them.

The agents run in your desktop session. After a restart they start when
you log in, not before.

## Install

From the top of a checkout of this repository, with Rust and Node.js 22
installed:

```sh
deploy/local/install.sh --login <your GitHub login>
```

It builds the service (`cargo build --release -p decisions-service`) and
the web page (`npm ci && npm run build:decisions-web`), installs both,
creates the database with you as its first admin, starts the service and
waits until `/api/v1/health` answers. `--login` is needed on the first
install only.

Options:

| Option | What it does |
| --- | --- |
| `--port <port>` | Listen on another port than 8787 |
| `--address <ip>` | Listen on this Mac's Tailscale address instead of 127.0.0.1 (see below) |
| `--skip-build` | Use what is already built in `target/release/` and `dist-decisions-web/` |
| `--no-web` | Do not build or install the web page |
| `--no-backup` | Do not install the nightly backup agent |

It refuses to run as root, and on anything but macOS.

## Automatic updates

Once installed, the service follows PR Status releases by itself. Every
15 minutes, and at login, the update agent runs `update.sh`, which:

1. Asks GitHub for the newest **published** release of
   `dashpay/pr-status-viewer`. Drafts and prereleases do not count. It
   stops there unless that release is newer than what is installed, so it
   never goes back to an older version, and a build you installed from a
   newer checkout is left alone.
2. Downloads that release's build of the service
   (`decisions-service-v0.2.0-macos-arm64.tar.gz`), checks it
   against the release's `decisions-service-v0.2.0-SHA256SUMS`, and checks
   that the program in it runs and reports the release's version. Up to
   here nothing on the Mac has changed.
3. Stops the service, copies the database to
   `backups/before-update-<time>-v0.2.0.sqlite3`, swaps the program and the
   web page, starts the service and waits up to 30 seconds for it to answer
   with the new version. The service is down for a few seconds; open apps
   reconnect, and `decide` keeps what it could not send and sends it later.
4. When the new version does not answer, puts the old program and page
   back. When the old program can then no longer open the database,
   because the new one changed it, the copy from step 3 goes back too and
   the changed file is kept beside it as
   `decisions.sqlite3.failed-update-<time>`. That release is then skipped
   until you run `update.sh --retry`, or a newer one is published.

A notice on the desktop says when an update was installed or failed. The
copies from the last three updates are kept; the old program stays at
`bin/decisions-service.previous`.

```sh
update="$HOME/Library/Application Support/org.dash.decisions/bin/update.sh"
"$update" --check    # what a run would do; changes nothing
"$update"            # look for a release now
"$update" --retry    # try again a release that failed to install
tail ~/Library/Logs/org.dash.decisions/update.log
```

`status.sh` shows the installed version and what the last check found.

What to know before relying on it:

- **Publishing a release is a deploy.** Whoever can publish a release in
  the repository decides what this Mac runs. The SHA-256 list comes from
  the same release, so it catches a broken download, not a release made by
  the wrong person.
- A release made before this existed, or whose service build failed, has
  no archive attached. The update leaves it alone and looks again on the
  next run.
- An update replaces the program, the page and the three scripts next to
  the program. It does not change the LaunchAgents. A release that needs
  that says so in its notes; run `install.sh` from a checkout of it then.
- Releases are for Apple silicon Macs only. On an Intel Mac `install.sh`
  does not install the update agent; upgrade by hand, as below.
- It reaches GitHub without signing in, four times an hour. GitHub allows
  60 such calls an hour from one network address.

To turn it off, and on again:

```sh
launchctl bootout "gui/$(id -u)/org.dash.decisions.update"
launchctl bootstrap "gui/$(id -u)" ~/Library/LaunchAgents/org.dash.decisions.update.plist
```

To install without it, pass `--no-auto-update` to `install.sh`.

## Upgrade by hand

To run a build that is not a release, pull the code and run the same
script again, without `--login`:

```sh
git pull
deploy/local/install.sh
```

It builds first and stops the service only to swap the files, for a few
seconds. It keeps the port and address the service already uses unless
you give new ones. The database is never touched. The update agent will
replace such a build as soon as a release with a higher version is
published.

## Check on it

```sh
deploy/local/status.sh
```

It shows whether both agents are loaded, the service's process, its health
answer, the database's size, the newest backup and the last 20 lines of
the log. It exits with 1 when the service is not loaded or does not
answer.

## Tokens for the app and the `decide` tool

The service lets a computer in with a device token. `install.sh` makes
none, because a token is printed once and belongs to the person who will
use it. Make one for each program, so each can be revoked alone:

```sh
DB="$HOME/Library/Application Support/org.dash.decisions/decisions.sqlite3"
BIN="$HOME/Library/Application Support/org.dash.decisions/bin/decisions-service"

# For the PR Status app on this Mac.
DECISIONS_DB="$DB" "$BIN" device create --login <your login> --name "PR Status on this Mac"

# For the decide tool: an agent token, which can file decisions and can
# never answer one. For its person it can close one too, and move one here
# from that person's computer.
DECISIONS_DB="$DB" "$BIN" device create --login <your login> --name "decide on this Mac" --agent

# Only if another tool of the team's should read the feed: a feed token,
# which reads the feed and nothing else. The login must be an admin's.
DECISIONS_DB="$DB" "$BIN" device create --login <your login> --name "Roadmap tool" --feed
```

The token is the one line on standard output. Paste the first into PR
Status (the Decisions settings, with the address `http://127.0.0.1:8787`);
the app keeps it in the keychain. Give the second to `decide setup`, which
keeps it in its own file, readable by you only. Do not save a token
anywhere else, or leave it in a chat.

The same commands manage people and devices while the service runs:

```sh
DECISIONS_DB="$DB" "$BIN" person add <login>          # let a teammate in
DECISIONS_DB="$DB" "$BIN" person add <login> --dcg true   # a DCG team member: reads restricted decisions
DECISIONS_DB="$DB" "$BIN" person add <login> --overrides true   # may agree to override a deadlock
DECISIONS_DB="$DB" "$BIN" person add <login> --cto true   # the CTO: overriding their choice takes three people
DECISIONS_DB="$DB" "$BIN" device list                 # every device, with when it was last seen
DECISIONS_DB="$DB" "$BIN" device revoke <device id>   # a token stops working at once
```

The web page needs a browser sign-in through the sign-in GitHub App, and
this install does not set that up. Until it does, the page shows that you
are signed out; use the app with a device token.

## Slack nudges (optional)

The service can send each person a direct message in Slack when an
expectation or a question lands on them, and as its date nears and
passes. It is off until it has the bot token of a Slack app that a
workspace admin made and installed, with the scopes `chat:write` and
`im:write` only (the repository's `README.md`, "Slack nudges"). To turn
it on, put the token in its file, for you only, and run `install.sh`
again, which adds the file to the LaunchAgent:

```sh
DATA="$HOME/Library/Application Support/org.dash.decisions"
(umask 077 && pbpaste >"$DATA/slack-bot-token")   # with the xoxb-... token copied
deploy/local/install.sh --skip-build
```

Paste the token from the clipboard, not on a command line. To turn nudges
off, delete the file and run `install.sh` again. People link their own
Slack accounts in PR Status (Decisions settings, "Slack nudges"); you can
link one for them:

```sh
DECISIONS_DB="$DB" "$BIN" nudge link <github login> <slack member id>
DECISIONS_DB="$DB" "$BIN" nudge list
```

The service sends nudges only while this Mac is awake.

## Reading meetings from Google Meet (optional)

PR Status can read the meetings a person organizes from Google Meet (the
repository's `README.md`, "Google Meet"). It signs them in to Google as
the team's Google OAuth client, and this service hands that client to
each person's own app, so nobody copies it into a file on their own
computer. Once a Workspace admin has made the client, put its client id
and its client secret in their files and run `install.sh` again, which
adds them to the LaunchAgent:

```sh
DATA="$HOME/Library/Application Support/org.dash.decisions"
printf '%s\n' '123456789-abc.apps.googleusercontent.com' >"$DATA/google-client-id"
(umask 077 && pbpaste >"$DATA/google-client-secret")   # with the GOCSPX-... secret copied
deploy/local/install.sh
```

Run `install.sh` the way this install was made: from a checkout of the
version that is installed, and with the same `--no-web`, `--no-backup` and
`--no-auto-update` options, or it turns back on what you had turned off.
Without `--skip-build` it builds that checkout first; `--skip-build`
installs whatever was last built there, which can be older than what an
automatic update has installed since.

Paste the secret from the clipboard, not on a command line. The client id
is not a secret. A client Google issued no secret for needs only the
first file: when you change to such a client, delete `google-client-secret`
too, or the old secret is handed out with the new client. To change
either, change its file and run `install.sh` again. An app picks the
change up the next time it asks, which it does at most every ten minutes;
one that cannot reach the service goes on with the client it was last
handed for up to a day. After a change of client each person signs out of
Google and in again in Settings: a sign-in belongs to the client it was
made with. To hand out none, delete both files and run `install.sh` again.

## Logs

```sh
tail -f ~/Library/Logs/org.dash.decisions/service.log
tail ~/Library/Logs/org.dash.decisions/backup.log
```

The service logs no token, cookie or secret. The nightly backup also trims
`service.log` when it passes 20 MB, keeping one older part as
`service.log.1`.

## Backups

Every night at 03:15 the backup agent runs `decisions-service backup`,
which writes a consistent copy while the service keeps running. Copies are
named by the time they were made, in UTC, such as
`decisions-20261216T031500Z.sqlite3`. The newest 14 are kept and older
ones are deleted. Each copy is checked with SQLite's `quick_check` before
it is kept.

When the Mac sleeps at 03:15, the copy is made when it wakes. When it is
off, that night is skipped.

To make a copy now:

```sh
launchctl kickstart "gui/$(id -u)/org.dash.decisions.backup"
```

The copies are on the same disk as the database. Copy some elsewhere now
and then (Time Machine counts, if it covers that folder). A copy holds
everything the database holds, so keep it as carefully. It holds no token,
only their SHA-256.

## Restore a backup

1. Stop the service:

   ```sh
   launchctl bootout "gui/$(id -u)/org.dash.decisions.service"
   ```

2. Put the copy in the database's place, and remove the old `-wal` and
   `-shm` files, which belong to the old file:

   ```sh
   cd "$HOME/Library/Application Support/org.dash.decisions"
   mv decisions.sqlite3 decisions.sqlite3.before-restore
   rm -f decisions.sqlite3-wal decisions.sqlite3-shm
   cp backups/decisions-<time>.sqlite3 decisions.sqlite3
   chmod 600 decisions.sqlite3
   ```

3. Start it again:

   ```sh
   launchctl bootstrap "gui/$(id -u)" ~/Library/LaunchAgents/org.dash.decisions.service.plist
   deploy/local/status.sh
   ```

Delete `decisions.sqlite3.before-restore` once you are sure. Everything
written after the copy was made is gone, including devices made since:
make those tokens again.

## Reach it from another device over Tailscale

The service listens on 127.0.0.1, so only this Mac can reach it. There are
two ways to reach it from your phone or another computer on your tailnet.

**With `tailscale serve` (preferred).** Tailscale gives this Mac an `https`
address on your tailnet, such as `https://mac-studio.example.ts.net`, with
a real certificate, and passes requests on to the service. The service
keeps listening on 127.0.0.1 only.

```sh
tailscale serve --bg http://127.0.0.1:8787
```

This needs HTTPS certificates turned on for the tailnet in Tailscale's
admin console. Tailscale's command line has changed between versions, so
check `tailscale serve --help` for yours.

**On the Mac's Tailscale address.** Reinstall with that address:

```sh
deploy/local/install.sh --address "$(tailscale ip -4)"
```

The service then listens there instead of on 127.0.0.1, and clients use
`http://100.x.y.z:8787`. Tailscale must be running before the service can
start; until it is, launchd retries every 10 seconds.

Either way, mind the clients' rule: PR Status and the `decide` tool take a
plain `http` address only for this computer itself (loopback), `.local`
names and Tailscale addresses (100.64.0.0/10). Any other address must be
`https`. A `.ts.net` name is not on that list, which is why
`tailscale serve` gives it `https`.

Never make the service listen on every address (`0.0.0.0`): it speaks
plain HTTP, and anyone on the same network could read the tokens.
`install.sh` refuses any address but 127.0.0.1 and a Tailscale one.

## Uninstall

```sh
deploy/local/uninstall.sh
```

It stops the agents and removes them, the program, the backup and update
scripts and the web page. It never deletes the database, the backups or the logs; it
prints where they are. Running `install.sh` again later picks up the same
database.

## What has been checked

The scripts pass `bash -n` (with macOS's own bash 3.2) and `shellcheck`,
and the agent templates pass `plutil -lint`. Filling in the templates and
the backup's naming, checking and pruning were tried in a scratch folder
with a stand-in for the service. The install has been run on one Mac.

`deploy/local/test-update.sh` tries the install, the update and the
uninstall end to end in a scratch home folder: launchd and GitHub are
stand-ins, the service is the real program. It covers no release, an
equal release, a release without a build, a wrong sum, a program that
reports another version, a version that cannot serve (the old one comes
back), a version that changes the database and then cannot serve (the copy
comes back), `--check`, `--retry` and an archive with a path that leaves
its folder. Nothing in CI runs it; run it by hand after changing these
scripts. What it cannot show is the download from a real release: the
first published release with a service build is the test of that.
