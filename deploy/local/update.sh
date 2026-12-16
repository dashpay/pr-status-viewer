#!/bin/bash
#
# Keeps the decisions service on this Mac at the newest published PR Status
# release. The LaunchAgent org.dash.decisions.update runs this every 15
# minutes; install.sh puts a copy of it, and of common.sh, next to the
# service.
#
# What one run does:
#   1. Asks GitHub for the newest published release (drafts and prereleases
#      do not count) and stops there unless it is newer than what is
#      installed. It never goes back to an older version.
#   2. Downloads that release's build of the service (Apple silicon), checks it
#      against the release's list of SHA-256 sums, and checks that the
#      program in it runs and reports the release's version.
#   3. Stops the service, copies the database, swaps the program and the web
#      page, starts the service and waits for it to answer with the new
#      version.
#   4. When it does not answer, puts the old program and page back (and the
#      database copy, when the old program can no longer open the database),
#      and does not try that release again until `update.sh --retry`.
#
# It does not change the LaunchAgents. A release that needs that says so in
# its notes; run deploy/local/install.sh from a checkout of it then.
#
# Settings, all optional:
#   DECISIONS_UPDATE_REPO       the repository whose releases to follow
#                               (dashpay/pr-status-viewer)
#   DECISIONS_UPDATE_API        where GitHub's API is (https://api.github.com)
#   DECISIONS_UPDATE_DOWNLOADS  where release files are (https://github.com)
# The last two are for trying the script against a stand-in on this Mac:
# anything but HTTPS is refused unless it is on 127.0.0.1.

set -euo pipefail
umask 077

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=SCRIPTDIR/common.sh
. "$here/common.sh"

usage() {
  cat <<'EOF'
Usage: update.sh [--check | --retry]

Installs the newest published PR Status release's build of the decisions
service, when it is newer than the one installed. With no option it does
that now, the same as the agent that runs every 15 minutes.

Options:
  --check     Say what a run would do, and change nothing.
  --retry     Forget that a release failed to install, and try it again.
  -h, --help  Show this help.
EOF
}

check_only=0
retry=0
case "${1:-}" in
  '') ;;
  --check) check_only=1 ;;
  --retry) retry=1 ;;
  -h | --help)
    usage
    exit 0
    ;;
  *) die "unknown option '$1'. See --help." ;;
esac
[ $# -le 1 ] || die "one option at a time. See --help."

require_macos_user

repo="${DECISIONS_UPDATE_REPO:-dashpay/pr-status-viewer}"
api="${DECISIONS_UPDATE_API:-https://api.github.com}"
downloads="${DECISIONS_UPDATE_DOWNLOADS:-https://github.com}"

log() {
  printf '%s %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$*"
}

# The one line status.sh shows: when this last looked, and what it found.
record() {
  if [ "$check_only" -eq 0 ] && [ -d "$DATA_DIR" ]; then
    printf '%s %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$*" >"$UPDATE_LAST_CHECK"
  fi
}

fail() {
  log "error: $*"
  record "failed: $*"
  exit 1
}

# A notice on the desktop, when there is one to show it on. The text is
# always made here from checked version numbers, never from the network.
notify() {
  osascript -e "display notification \"$1\" with title \"Decisions service\"" >/dev/null 2>&1 || true
}

# Fetches a URL into a file. HTTPS only, redirects included, except for a
# stand-in on this Mac. Prints the HTTP status; fails when nothing answers.
fetch() {
  local url="$1" out="$2" limit="$3"
  local -a proto
  case "$url" in
    https://*) proto=(--proto '=https' --proto-redir '=https') ;;
    http://127.0.0.1:*) proto=(--proto '=http,https') ;;
    *)
      log "error: refusing to fetch $url: it is not HTTPS." >&2
      return 1
      ;;
  esac
  curl -sS -L "${proto[@]}" --max-time "$limit" \
    -H 'User-Agent: decisions-service-updater' \
    -o "$out" -w '%{http_code}' "$url"
}

# True when version $1 is newer than version $2. Both are three numbers.
is_newer() {
  local a1 a2 a3 b1 b2 b3
  IFS=. read -r a1 a2 a3 <<<"$1"
  IFS=. read -r b1 b2 b3 <<<"$2"
  if [ "$((10#$a1))" -ne "$((10#$b1))" ]; then
    [ "$((10#$a1))" -gt "$((10#$b1))" ]
  elif [ "$((10#$a2))" -ne "$((10#$b2))" ]; then
    [ "$((10#$a2))" -gt "$((10#$b2))" ]
  else
    [ "$((10#$a3))" -gt "$((10#$b3))" ]
  fi
}

# Waits up to 30 seconds for the service to answer its health call with
# the version given.
answers_as() {
  local want="$1" tries=0 answer got
  while [ "$tries" -lt 30 ]; do
    if answer="$(curl -fsS --max-time 2 "http://$bind/api/v1/health" 2>/dev/null)"; then
      got="$(printf '%s' "$answer" | plutil -extract version raw -o - - 2>/dev/null || true)"
      if [ "$got" = "$want" ]; then
        return 0
      fi
    fi
    tries=$((tries + 1))
    sleep 1
  done
  return 1
}

# ---- What is installed ------------------------------------------------------

for tool in launchctl plutil curl tar shasum; do
  command -v "$tool" >/dev/null 2>&1 || fail "'$tool' is missing; it is part of macOS."
done

version_re='^[0-9]+\.[0-9]+\.[0-9]+$'
installed="$(installed_version || true)"
if ! [[ "$installed" =~ $version_re ]]; then
  fail "the decisions service is not installed at $BIN. Run deploy/local/install.sh first."
fi
bind="$(installed_bind)"
[ -n "$bind" ] || fail "there is no $SERVICE_PLIST. Run deploy/local/install.sh again."

# Releases carry a build for Apple silicon only.
if [ "$(uname -m)" != "arm64" ]; then
  fail "releases have no build of the service for an Intel Mac. Build it from a checkout with deploy/local/install.sh, and turn this agent off (see the README)."
fi

if [ "$retry" -eq 1 ] && [ -f "$UPDATE_SKIPPED" ]; then
  log "forgetting that $(head -n 1 "$UPDATE_SKIPPED") failed to install."
  rm -f -- "$UPDATE_SKIPPED"
fi

# ---- One run at a time ------------------------------------------------------

lock="$DATA_DIR/.update.lock"
work="$DATA_DIR/.update.work"
if [ "$check_only" -eq 0 ]; then
  # A lock left by a run that was killed is taken over after half an hour,
  # which is longer than the slowest run can take.
  if [ -d "$lock" ] && [ -n "$(find "$lock" -maxdepth 0 -mmin +30 2>/dev/null)" ]; then
    rmdir "$lock" 2>/dev/null || true
  fi
  if ! mkdir "$lock" 2>/dev/null; then
    log "another update is running ($lock is there); leaving it to it."
    exit 0
  fi
  trap 'rm -rf -- "$work"; rmdir "$lock" 2>/dev/null || true' EXIT
else
  work="$(mktemp -d "${TMPDIR:-/tmp}/decisions-update-check.XXXXXX")"
  trap 'rm -rf -- "$work"' EXIT
fi
rm -rf -- "$work"
mkdir -p "$work"

# ---- The newest published release -------------------------------------------

latest="$work/latest.json"
if ! status="$(fetch "$api/repos/$repo/releases/latest" "$latest" 30)"; then
  fail "could not reach $api to look for a release."
fi
case "$status" in
  200) ;;
  404)
    record "version $installed is installed; $repo has no published release yet"
    [ "$check_only" -eq 0 ] || say "Version $installed is installed. $repo has no published release yet."
    exit 0
    ;;
  *) fail "$api answered $status when asked for the newest release of $repo." ;;
esac

tag="$(plutil -extract tag_name raw -o - "$latest" 2>/dev/null || true)"
tag_re='^v[0-9]+\.[0-9]+\.[0-9]+$'
if ! [[ "$tag" =~ $tag_re ]]; then
  record "version $installed is installed; the newest release is not named like v1.2.3, so it is left alone"
  [ "$check_only" -eq 0 ] || say "The newest release is not named like v1.2.3, so it is left alone."
  exit 0
fi
release="${tag#v}"

if ! is_newer "$release" "$installed"; then
  record "version $installed is installed; the newest release is $tag, so there is nothing to do"
  [ "$check_only" -eq 0 ] || say "Version $installed is installed. The newest release is $tag, so there is nothing to do."
  exit 0
fi

if [ -f "$UPDATE_SKIPPED" ] && [ "$(head -n 1 "$UPDATE_SKIPPED")" = "$tag" ]; then
  record "version $installed is installed; $tag failed to install before and is skipped (update.sh --retry tries it again)"
  [ "$check_only" -eq 0 ] || say "Version $installed is installed. $tag failed to install before and is skipped; update.sh --retry tries it again."
  exit 0
fi

asset="decisions-service-$tag-macos-arm64.tar.gz"
sums="decisions-service-$tag-SHA256SUMS"
from="$downloads/$repo/releases/download/$tag"

if [ "$check_only" -eq 1 ]; then
  say "Version $installed is installed. A run would install $tag from $from/$asset"
  exit 0
fi

# ---- Download and check, before touching anything ---------------------------

log "version $installed is installed and $tag is published; fetching $asset"

if ! status="$(fetch "$from/$sums" "$work/$sums" 60)"; then
  fail "could not download $sums of $tag."
fi
if [ "$status" = "404" ]; then
  # A release published before its service build was attached, or one made
  # without it. Looked at again on the next run.
  record "version $installed is installed; $tag has no build of the service attached (yet)"
  log "$tag has no $sums attached; nothing to install."
  exit 0
fi
[ "$status" = "200" ] || fail "downloading $sums of $tag answered $status."

if ! status="$(fetch "$from/$asset" "$work/$asset" 900)"; then
  fail "could not download $asset."
fi
if [ "$status" = "404" ]; then
  record "version $installed is installed; $tag has no build of the service attached ($asset)"
  log "$tag has no $asset attached; nothing to install."
  exit 0
fi
[ "$status" = "200" ] || fail "downloading $asset answered $status."

expected="$(awk -v name="$asset" '$2 == name { print $1 }' "$work/$sums" | head -n 1)"
sha_re='^[0-9a-f]{64}$'
[[ "$expected" =~ $sha_re ]] || fail "$sums does not list $asset."
actual="$(shasum -a 256 "$work/$asset" | awk '{ print $1 }')"
if [ "$actual" != "$expected" ]; then
  fail "$asset does not match its SHA-256 sum in $sums. Nothing was installed."
fi

# Nothing in the archive may land outside the folder it is unpacked in.
if tar -tzf "$work/$asset" | grep -E -q '^/|(^|/)\.\.(/|$)'; then
  fail "$asset holds a path that leaves its folder. Nothing was installed."
fi
unpacked="$work/unpacked"
mkdir "$unpacked"
tar -xzf "$work/$asset" -C "$unpacked" --no-same-owner
if [ -n "$(find "$unpacked" -type l -print -quit)" ]; then
  fail "$asset holds a link. Nothing was installed."
fi

new_bin="$unpacked/decisions-service"
new_site="$unpacked/site"
[ -f "$new_bin" ] || fail "$asset holds no decisions-service program."
chmod 700 "$new_bin"
reported="$("$new_bin" --version 2>/dev/null | sed -n 's/^decisions-service \([0-9][0-9.]*\)$/\1/p' | head -n 1 || true)"
if [ "$reported" != "$release" ]; then
  fail "the program in $asset reports version '${reported:-nothing}', not $release. Nothing was installed."
fi

# The page is replaced only where one is installed.
with_site=0
if [ -f "$SITE_DIR/index.html" ]; then
  [ -f "$new_site/decisions.html" ] || fail "$asset holds no web page."
  cp "$new_site/decisions.html" "$new_site/index.html"
  with_site=1
fi

# ---- Stop, copy the database, swap, start -----------------------------------

previous_bin="$BIN_DIR/decisions-service.previous"
previous_site="$DATA_DIR/site.previous"
was_loaded=0
if is_loaded "$LABEL_SERVICE"; then
  was_loaded=1
fi

boot_out "$LABEL_SERVICE"

# Made with the service stopped, by the program that wrote the database, so
# it holds everything up to this moment.
db_copy=""
if [ -f "$DB" ]; then
  mkdir -p "$BACKUP_DIR"
  chmod 700 "$BACKUP_DIR"
  db_copy="$BACKUP_DIR/before-update-$(date -u +%Y%m%dT%H%M%SZ)-$tag.sqlite3"
  if ! DECISIONS_DB="$DB" "$BIN" backup "$db_copy"; then
    if [ "$was_loaded" -eq 1 ]; then
      load "$LABEL_SERVICE" "$SERVICE_PLIST"
    fi
    fail "could not copy the database before the update, so nothing was changed."
  fi
fi

rm -f -- "$previous_bin"
mv "$BIN" "$previous_bin"
mv "$new_bin" "$BIN"
if [ "$with_site" -eq 1 ]; then
  rm -rf -- "$previous_site"
  mv "$SITE_DIR" "$previous_site"
  mv "$new_site" "$SITE_DIR"
fi

# Puts the old program and page back and starts them. When the old program
# no longer answers, the new one has changed the database, so the copy made
# above goes back too, and the changed file is kept beside it.
put_back() {
  boot_out "$LABEL_SERVICE"
  mv -f "$previous_bin" "$BIN"
  if [ "$with_site" -eq 1 ]; then
    rm -rf -- "$SITE_DIR"
    mv "$previous_site" "$SITE_DIR"
  fi
  load "$LABEL_SERVICE" "$SERVICE_PLIST"
  if answers_as "$installed"; then
    return 0
  fi
  if [ -z "$db_copy" ]; then
    return 1
  fi
  log "version $installed does not answer either; putting the database copy back."
  boot_out "$LABEL_SERVICE"
  local stamp suffix
  stamp="$(date -u +%Y%m%dT%H%M%SZ)"
  for suffix in "" -wal -shm; do
    if [ -e "$DB$suffix" ]; then
      mv "$DB$suffix" "$DB.failed-update-$stamp$suffix"
    fi
  done
  cp "$db_copy" "$DB"
  chmod 600 "$DB"
  load "$LABEL_SERVICE" "$SERVICE_PLIST"
  answers_as "$installed"
}

if [ "$was_loaded" -eq 1 ]; then
  load "$LABEL_SERVICE" "$SERVICE_PLIST"
  if ! answers_as "$release"; then
    log "error: version $release did not answer within 30 seconds. The last lines of $SERVICE_LOG:"
    tail -n 20 "$SERVICE_LOG" 2>/dev/null || true
    printf '%s\n' "$tag" >"$UPDATE_SKIPPED"
    if put_back; then
      log "version $installed is running again. $tag is skipped until: update.sh --retry"
      record "failed: $tag did not start, so version $installed was put back; $tag is skipped (update.sh --retry tries it again)"
      notify "Update to $release failed. Version $installed is running again."
    else
      log "error: version $installed did not start again either. See $SERVICE_LOG. The database copy is $db_copy"
      record "failed: $tag did not start, and version $installed did not start again either; see $UPDATE_LOG"
      notify "Update to $release failed, and the service is down. See the update log."
    fi
    exit 1
  fi
else
  log "the service was not loaded, so it is left stopped; the new version starts when it is loaded."
fi

# ---- Done -------------------------------------------------------------------

# The release's own copies of the scripts that live next to the service,
# this one included. Each is replaced as a whole, so a script that is
# running is not changed under it.
for script in update.sh common.sh backup.sh; do
  if [ -f "$unpacked/scripts/$script" ] && [ -f "$BIN_DIR/$script" ]; then
    cp "$unpacked/scripts/$script" "$BIN_DIR/.$script.new"
    if [ "$script" = "common.sh" ]; then
      chmod 600 "$BIN_DIR/.$script.new"
    else
      chmod 700 "$BIN_DIR/.$script.new"
    fi
    mv -f "$BIN_DIR/.$script.new" "$BIN_DIR/$script"
  fi
done

# Keep the copies from the last three updates. Names sort by time, so the
# oldest come first.
shopt -s nullglob
copies=("$BACKUP_DIR"/before-update-*.sqlite3)
count=${#copies[@]}
i=0
while [ "$i" -lt $((count - 3)) ]; do
  rm -f -- "${copies[$i]}"
  i=$((i + 1))
done

rm -f -- "$UPDATE_SKIPPED"
log "updated from version $installed to $release. The old program is kept at $previous_bin; the database copy from before is $db_copy"
record "updated from version $installed to $release"
notify "Updated from version $installed to $release."
