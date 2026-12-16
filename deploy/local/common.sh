# shellcheck shell=bash disable=SC2034  # the names here are used by the scripts that source it
#
# Shared by install.sh, uninstall.sh and status.sh in this folder. It is
# sourced, never run on its own. Written for macOS's own /bin/bash (3.2).

if [ -z "${HOME:-}" ]; then
  printf 'error: HOME is not set.\n' >&2
  exit 1
fi

readonly LABEL_SERVICE="org.dash.decisions.service"
readonly LABEL_BACKUP="org.dash.decisions.backup"

# Everything the service keeps lives here. The service itself uses the same
# folder for its database when DECISIONS_DB is not set.
readonly DATA_DIR="$HOME/Library/Application Support/org.dash.decisions"
readonly BIN_DIR="$DATA_DIR/bin"
readonly BIN="$BIN_DIR/decisions-service"
readonly BACKUP_SCRIPT="$BIN_DIR/backup.sh"
readonly SITE_DIR="$DATA_DIR/site"
readonly DB="$DATA_DIR/decisions.sqlite3"
readonly BACKUP_DIR="$DATA_DIR/backups"

readonly LOG_DIR="$HOME/Library/Logs/org.dash.decisions"
readonly SERVICE_LOG="$LOG_DIR/service.log"
readonly BACKUP_LOG="$LOG_DIR/backup.log"

readonly AGENTS_DIR="$HOME/Library/LaunchAgents"
readonly SERVICE_PLIST="$AGENTS_DIR/$LABEL_SERVICE.plist"
readonly BACKUP_PLIST="$AGENTS_DIR/$LABEL_BACKUP.plist"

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
