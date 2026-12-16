#!/bin/bash
#
# Shows how the decisions service on this Mac is doing: whether its agents
# are loaded, its process, its health answer, its version and the last
# check for a release, the database's size, the newest backup and the last
# lines of its log. Changes nothing.
#
# Exits 0 when the service is loaded and answers, 1 otherwise.

set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=SCRIPTDIR/common.sh
. "$here/common.sh"

case "${1:-}" in
  '') ;;
  -h | --help)
    say "Usage: deploy/local/status.sh"
    say "Shows how the decisions service on this Mac is doing. Changes nothing."
    exit 0
    ;;
  *) die "unknown option '$1'. See --help." ;;
esac

require_macos_user

healthy=1

# One line per agent: loaded or not, its state, its process and how its
# last run ended.
agent_line() {
  local label="$1" info state pid last_exit
  if ! info="$(launchctl print "$GUI_DOMAIN/$label" 2>/dev/null)"; then
    say "  $label: not loaded"
    return 1
  fi
  state="$(printf '%s\n' "$info" | sed -n 's/^[[:space:]]*state = //p' | head -n 1)"
  pid="$(printf '%s\n' "$info" | sed -n 's/^[[:space:]]*pid = //p' | head -n 1)"
  last_exit="$(printf '%s\n' "$info" | sed -n 's/^[[:space:]]*last exit code = //p' | head -n 1)"
  say "  $label: loaded, ${state:-state unknown}, pid ${pid:-none}, last exit ${last_exit:-unknown}"
}

say "Agents"
agent_line "$LABEL_SERVICE" || healthy=0
if [ -f "$BACKUP_PLIST" ]; then
  agent_line "$LABEL_BACKUP" || true
else
  say "  $LABEL_BACKUP: not installed"
fi
if [ -f "$UPDATE_PLIST" ]; then
  agent_line "$LABEL_UPDATE" || true
else
  say "  $LABEL_UPDATE: not installed"
fi

say ""
say "Health"
bind="$(installed_bind)"
if [ -z "$bind" ]; then
  say "  not installed (no $SERVICE_PLIST)"
  healthy=0
elif answer="$(curl -fsS --max-time 3 "http://$bind/api/v1/health" 2>&1)"; then
  say "  http://$bind/api/v1/health: $answer"
else
  say "  http://$bind/api/v1/health did not answer: $answer"
  healthy=0
fi

say ""
say "Updates"
say "  installed version: $(installed_version || true)"
if [ ! -f "$UPDATE_PLIST" ]; then
  say "  automatic updates are off (run install.sh without --no-auto-update to turn them on)"
elif [ -f "$UPDATE_LAST_CHECK" ]; then
  say "  last check: $(head -n 1 "$UPDATE_LAST_CHECK")"
else
  say "  no check has run yet"
fi
if [ -f "$UPDATE_SKIPPED" ]; then
  say "  skipped after a failed install: $(head -n 1 "$UPDATE_SKIPPED") (see $UPDATE_LOG)"
fi

say ""
say "Database"
if [ -f "$DB" ]; then
  for file in "$DB" "$DB-wal" "$DB-shm"; do
    if [ -f "$file" ]; then
      say "  $(du -h "$file" | cut -f 1)	$file"
    fi
  done
else
  say "  no database at $DB"
fi

say ""
say "Backups"
shopt -s nullglob
copies=("$BACKUP_DIR"/decisions-*.sqlite3)
if [ ${#copies[@]} -eq 0 ]; then
  say "  none in $BACKUP_DIR"
else
  newest="${copies[${#copies[@]} - 1]}"
  say "  ${#copies[@]} in $BACKUP_DIR"
  say "  newest: $(basename "$newest"), $(du -h "$newest" | cut -f 1), made $(stat -f '%Sm' -t '%Y-%m-%d %H:%M' "$newest")"
fi
if [ -f "$BACKUP_LOG" ] && [ -s "$BACKUP_LOG" ]; then
  say "  last backup log line: $(tail -n 1 "$BACKUP_LOG")"
fi

say ""
say "Last 20 lines of $SERVICE_LOG"
if [ -f "$SERVICE_LOG" ]; then
  tail -n 20 "$SERVICE_LOG"
else
  say "  no log yet"
fi

if [ "$healthy" -eq 1 ]; then
  exit 0
fi
exit 1
