#!/bin/bash
#
# A copy of the decisions database, made by the service's own `backup`
# command while it keeps running. The LaunchAgent org.dash.decisions.backup
# runs this every night; install.sh puts a copy of it next to the service.
#
# Keeps the newest DECISIONS_BACKUP_KEEP copies (14 unless set) and deletes
# older ones. Each copy is named by the date and time it was made, in UTC,
# because `backup` refuses to write over a file that is already there.
# Also trims the service's log when it passes 20 MB.
#
# Settings (the LaunchAgent sets all of them):
#   DECISIONS_BIN          the service's binary
#   DECISIONS_DB           the database file
#   DECISIONS_BACKUP_DIR   where the copies go
#   DECISIONS_BACKUP_KEEP  how many copies to keep
#   DECISIONS_SERVICE_LOG  the service's log file

set -euo pipefail
umask 077

if [ -z "${HOME:-}" ]; then
  printf 'error: HOME is not set.\n' >&2
  exit 1
fi

data_dir="$HOME/Library/Application Support/org.dash.decisions"
bin="${DECISIONS_BIN:-$data_dir/bin/decisions-service}"
db="${DECISIONS_DB:-$data_dir/decisions.sqlite3}"
dir="${DECISIONS_BACKUP_DIR:-$data_dir/backups}"
keep="${DECISIONS_BACKUP_KEEP:-14}"
service_log="${DECISIONS_SERVICE_LOG:-$HOME/Library/Logs/org.dash.decisions/service.log}"
log_limit=$((20 * 1024 * 1024))

log() {
  printf '%s %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$*"
}

fail() {
  log "error: $*"
  exit 1
}

case "$keep" in
  '' | *[!0-9]*) fail "DECISIONS_BACKUP_KEEP must be a whole number, not '$keep'." ;;
esac
if [ "$keep" -lt 1 ]; then
  fail "DECISIONS_BACKUP_KEEP must be at least 1."
fi
if [ ! -x "$bin" ]; then
  fail "there is no service binary at $bin. Run deploy/local/install.sh again."
fi
if [ ! -f "$db" ]; then
  fail "there is no database at $db, so there is nothing to copy."
fi

mkdir -p "$dir"
chmod 700 "$dir"

stamp="$(date -u +%Y%m%dT%H%M%SZ)"
final="$dir/decisions-$stamp.sqlite3"
# Written under another name first, so that a copy cut short is never
# mistaken for a whole one. It does not match the pattern pruned below.
partial="$dir/.partial-decisions-$stamp.sqlite3"
if [ -e "$final" ] || [ -e "$partial" ]; then
  fail "$final is already there. Is another backup running?"
fi

trap 'rm -f "$partial"' EXIT
if ! DECISIONS_DB="$db" "$bin" backup "$partial"; then
  fail "the service's backup command failed; the lines above say why."
fi

# A quick check that the copy is a sound SQLite file, with macOS's own
# sqlite3, when it is there.
if [ -x /usr/bin/sqlite3 ]; then
  if ! check="$(/usr/bin/sqlite3 -readonly "$partial" 'PRAGMA quick_check;' 2>&1)"; then
    fail "could not check the copy: $check"
  fi
  if [ "$check" != "ok" ]; then
    fail "the copy failed SQLite's check: $check"
  fi
fi

mv "$partial" "$final"
trap - EXIT
log "wrote $final"

# Keep the newest copies. Names sort by time, so the oldest come first.
shopt -s nullglob
copies=("$dir"/decisions-*.sqlite3)
count=${#copies[@]}
if [ "$count" -gt "$keep" ]; then
  i=0
  while [ "$i" -lt $((count - keep)) ]; do
    rm -f -- "${copies[$i]}"
    log "deleted the older copy ${copies[$i]}"
    i=$((i + 1))
  done
fi

# The service's log has no rotation of its own. Keep one older part.
if [ -f "$service_log" ]; then
  size="$(stat -f %z "$service_log")"
  if [ "$size" -gt "$log_limit" ]; then
    cp -p "$service_log" "$service_log.1"
    : >"$service_log"
    log "moved $service_log to $service_log.1 ($size bytes)"
  fi
fi
