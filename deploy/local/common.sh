# shellcheck shell=bash disable=SC2034  # the names here are used by the scripts that source it
#
# Shared by install.sh, uninstall.sh, status.sh and update.sh in this folder.
# It is sourced, never run on its own. install.sh also puts a copy next to
# the installed update.sh. Written for macOS's own /bin/bash (3.2).

if [ -z "${HOME:-}" ]; then
  printf 'error: HOME is not set.\n' >&2
  exit 1
fi

readonly LABEL_SERVICE="org.dash.decisions.service"
readonly LABEL_BACKUP="org.dash.decisions.backup"
readonly LABEL_UPDATE="org.dash.decisions.update"

# Everything the service keeps lives here. The service itself uses the same
# folder for its database when DECISIONS_DB is not set.
readonly DATA_DIR="$HOME/Library/Application Support/org.dash.decisions"
readonly BIN_DIR="$DATA_DIR/bin"
readonly BIN="$BIN_DIR/decisions-service"
readonly BACKUP_SCRIPT="$BIN_DIR/backup.sh"
readonly UPDATE_SCRIPT="$BIN_DIR/update.sh"
readonly COMMON_SCRIPT="$BIN_DIR/common.sh"
readonly SITE_DIR="$DATA_DIR/site"
# The Slack app's bot token, for nudges, when there is one: one line, for
# its owner only. Slack nudges are off without it.
readonly SLACK_TOKEN_FILE="$DATA_DIR/slack-bot-token"
# The team's Google OAuth client, which the service hands to each person's
# own app, when there is one: its client id in one file, and its client
# secret, when Google issued one, in another, for its owner only. Without
# the first the service hands out none.
readonly GOOGLE_CLIENT_ID_FILE="$DATA_DIR/google-client-id"
readonly GOOGLE_CLIENT_SECRET_FILE="$DATA_DIR/google-client-secret"
readonly DB="$DATA_DIR/decisions.sqlite3"
readonly BACKUP_DIR="$DATA_DIR/backups"
# One line: when update.sh last looked for a release, and what it found.
readonly UPDATE_LAST_CHECK="$DATA_DIR/update-last-check"
# The release update.sh could not install, so it does not try it on every run.
readonly UPDATE_SKIPPED="$DATA_DIR/update-skipped-release"

readonly LOG_DIR="$HOME/Library/Logs/org.dash.decisions"
readonly SERVICE_LOG="$LOG_DIR/service.log"
readonly BACKUP_LOG="$LOG_DIR/backup.log"
readonly UPDATE_LOG="$LOG_DIR/update.log"

readonly AGENTS_DIR="$HOME/Library/LaunchAgents"
readonly SERVICE_PLIST="$AGENTS_DIR/$LABEL_SERVICE.plist"
readonly BACKUP_PLIST="$AGENTS_DIR/$LABEL_BACKUP.plist"
readonly UPDATE_PLIST="$AGENTS_DIR/$LABEL_UPDATE.plist"

GUI_DOMAIN="gui/$(id -u)"
readonly GUI_DOMAIN

die() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

say() {
  printf '%s\n' "$*"
}

# Refuses anything but macOS, and refuses root: the agents run as the
# person who installs them, in their own desktop session.
require_macos_user() {
  if [ "$(uname -s)" != "Darwin" ]; then
    die "this script is for macOS only. To run the service on a Linux server, see deploy/ec2/."
  fi
  if [ "$(id -u)" -eq 0 ]; then
    die "do not run this as root or with sudo. Run it as yourself: the service runs as your own user."
  fi
}

# True when launchd has the agent loaded in this person's desktop session.
is_loaded() {
  launchctl print "$GUI_DOMAIN/$1" >/dev/null 2>&1
}

# Stops and unloads an agent when it is loaded, and waits until launchd has
# let go of it, so that loading it again right after does not fail.
boot_out() {
  local label="$1"
  local tries=0
  if ! is_loaded "$label"; then
    return 0
  fi
  launchctl bootout "$GUI_DOMAIN/$label" >/dev/null 2>&1 || true
  while is_loaded "$label"; do
    tries=$((tries + 1))
    if [ "$tries" -gt 20 ]; then
      die "launchd did not unload $label within 10 seconds. Try: launchctl bootout $GUI_DOMAIN/$label"
    fi
    sleep 0.5
  done
}

# The address the installed service listens on, from its LaunchAgent, or
# nothing when it is not installed.
installed_bind() {
  if [ -f "$SERVICE_PLIST" ]; then
    plutil -extract EnvironmentVariables.DECISIONS_BIND raw -o - "$SERVICE_PLIST" 2>/dev/null || true
  fi
}

# Loads an agent, retrying briefly: right after an unload, launchd can
# refuse with "Input/output error" for a moment.
load() {
  local label="$1" plist="$2" tries=0
  launchctl enable "$GUI_DOMAIN/$label" >/dev/null 2>&1 || true
  until launchctl bootstrap "$GUI_DOMAIN" "$plist" 2>/dev/null; do
    tries=$((tries + 1))
    if [ "$tries" -ge 5 ]; then
      die "launchd would not load $plist. Are you logged in to this Mac's desktop? LaunchAgents run in your desktop session. To see why, run: launchctl bootstrap $GUI_DOMAIN \"$plist\""
    fi
    sleep 1
  done
}

# The version the installed service's program reports, such as 0.2.0, or
# nothing when it is not installed or does not say.
installed_version() {
  if [ -x "$BIN" ]; then
    "$BIN" --version 2>/dev/null | sed -n 's/^decisions-service \([0-9][0-9.]*\)$/\1/p' | head -n 1
  fi
}
