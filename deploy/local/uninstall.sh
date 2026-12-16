#!/bin/bash
#
# Stops the decisions service on this Mac and removes what install.sh put
# in place: the LaunchAgents, the binary, the backup and update scripts and
# the web page. It never deletes the database, the backups or the logs; it says
# where they are.

set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=SCRIPTDIR/common.sh
. "$here/common.sh"

case "${1:-}" in
  '') ;;
  -h | --help)
    say "Usage: deploy/local/uninstall.sh"
    say "Stops the service and removes its agents, binary, scripts and page. Keeps the database, the backups and the logs."
    exit 0
    ;;
  *) die "unknown option '$1'. See --help." ;;
esac

require_macos_user

for label in "$LABEL_UPDATE" "$LABEL_SERVICE" "$LABEL_BACKUP"; do
  if is_loaded "$label"; then
    boot_out "$label"
    say "Stopped and unloaded $label."
  fi
done

for file in "$UPDATE_PLIST" "$SERVICE_PLIST" "$BACKUP_PLIST" "$BIN" "$BACKUP_SCRIPT" \
  "$UPDATE_SCRIPT" "$COMMON_SCRIPT" "$UPDATE_LAST_CHECK" "$UPDATE_SKIPPED"; do
  if [ -e "$file" ]; then
    rm -f -- "$file"
    say "Removed $file"
  fi
done

if [ -d "$SITE_DIR" ]; then
  rm -rf -- "$SITE_DIR"
  say "Removed $SITE_DIR"
fi

# What an install that stopped halfway may have left behind.
rm -f -- "$BIN_DIR/.decisions-service.new" "$BIN_DIR/.backup.sh.new" \
  "$BIN_DIR/.update.sh.new" "$BIN_DIR/.common.sh.new" \
  "$DATA_DIR/.$LABEL_SERVICE.plist.new" "$DATA_DIR/.$LABEL_BACKUP.plist.new" \
  "$DATA_DIR/.$LABEL_UPDATE.plist.new"
# And what an update keeps to go back to, or left half done.
rm -f -- "$BIN_DIR/decisions-service.previous"
rm -rf -- "$DATA_DIR/.site.new" "$DATA_DIR/.site.old" "$DATA_DIR/site.previous" \
  "$DATA_DIR/.update.work" "$DATA_DIR/.update.lock"
rmdir "$BIN_DIR" 2>/dev/null || true

say ""
say "Kept, and never deleted by this script:"
say "  the database: $DB (with its -wal and -shm files when present)"
say "  the backups:  $BACKUP_DIR"
say "  the logs:     $LOG_DIR"
say "Delete them yourself once you are sure you no longer need them."
say "Running install.sh again picks up the same database."
