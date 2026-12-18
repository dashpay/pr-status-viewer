#!/bin/bash
#
# Installs the decisions service on this Mac, or upgrades it: builds it from
# the repository this script is in, installs it under
# ~/Library/Application Support/org.dash.decisions/, and has launchd keep it
# running on this Mac's loopback address. Safe to run again.
#
# See deploy/local/README.md, or run with --help.

set -euo pipefail
umask 077

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=SCRIPTDIR/common.sh
. "$here/common.sh"

usage() {
  cat <<'EOF'
Usage: deploy/local/install.sh [options]

Builds the decisions service and its web page from this repository, installs
them for your user, and starts the service with launchd. Run it again to
upgrade; the database is kept. After that the service follows published
PR Status releases by itself, unless you pass --no-auto-update.

Options:
  --login <login>   Your GitHub login. Needed on the first install only: it
                    is made the first admin of the new database.
  --port <port>     The port to listen on (default 8787, or what the
                    installed service already uses).
  --address <ip>    The address to listen on: 127.0.0.1 (the default), or
                    this Mac's Tailscale address (100.64.0.0/10). See the
                    README before using a Tailscale address.
  --skip-build      Use what is already built (target/release and
                    dist-decisions-web/) instead of building.
  --no-web          Do not build or install the web page.
  --no-backup       Do not install the nightly backup agent.
  --no-auto-update  Do not install the agent that follows PR Status
                    releases (see "Automatic updates" in the README).
  -h, --help        Show this help.
EOF
}

login=""
port=""
address=""
skip_build=0
web=1
backup=1
auto_update=1

while [ $# -gt 0 ]; do
  case "$1" in
    --login)
      [ $# -ge 2 ] || die "--login needs your GitHub login."
      login="$2"
      shift 2
      ;;
    --login=*)
      login="${1#*=}"
      shift
      ;;
    --port)
      [ $# -ge 2 ] || die "--port needs a port number."
      port="$2"
      shift 2
      ;;
    --port=*)
      port="${1#*=}"
      shift
      ;;
    --address)
      [ $# -ge 2 ] || die "--address needs an IPv4 address."
      address="$2"
      shift 2
      ;;
    --address=*)
      address="${1#*=}"
      shift
      ;;
    --skip-build)
      skip_build=1
      shift
      ;;
    --no-web)
      web=0
      shift
      ;;
    --no-backup)
      backup=0
      shift
      ;;
    --no-auto-update)
      auto_update=0
      shift
      ;;
    -h | --help)
      usage
      exit 0
      ;;
    *)
      die "unknown option '$1'. See --help."
      ;;
  esac
done

require_macos_user

# Releases carry a build of the service for Apple silicon only, so there is
# nothing for the update agent to install on an Intel Mac.
if [ "$auto_update" -eq 1 ] && [ "$(uname -m)" != "arm64" ]; then
  say "This is an Intel Mac, and releases are for Apple silicon only: the update agent is not installed. Run this script again to upgrade."
  auto_update=0
fi

# ---- Check everything before changing anything ------------------------------

for tool in launchctl plutil curl; do
  command -v "$tool" >/dev/null 2>&1 || die "'$tool' is missing; it is part of macOS."
done

if [ -n "$login" ]; then
  login_re='^[A-Za-z0-9]([A-Za-z0-9-]{0,37}[A-Za-z0-9])?$'
  [[ "$login" =~ $login_re ]] || die "'$login' is not a GitHub login."
fi

# Keep what the installed service already uses, unless told otherwise.
previous="$(installed_bind)"
if [ -z "$port" ]; then
  if [ -n "$previous" ]; then port="${previous##*:}"; else port=8787; fi
fi
if [ -z "$address" ]; then
  if [ -n "$previous" ]; then address="${previous%:*}"; else address=127.0.0.1; fi
fi

case "$port" in
  '' | *[!0-9]*) die "--port must be a number, not '$port'." ;;
esac
if [ "$port" -lt 1024 ] || [ "$port" -gt 65535 ]; then
  die "--port must be between 1024 and 65535."
fi

# Only loopback, or the Mac's own Tailscale address. Never every address:
# the service speaks plain HTTP, and anyone on the same network could read
# the tokens on the wire.
tailscale_re='^100\.([0-9]{1,3})\.([0-9]{1,3})\.([0-9]{1,3})$'
if [ "$address" != "127.0.0.1" ]; then
  if [[ "$address" =~ $tailscale_re ]] \
    && [ "${BASH_REMATCH[1]}" -ge 64 ] && [ "${BASH_REMATCH[1]}" -le 127 ] \
    && [ "${BASH_REMATCH[2]}" -le 255 ] && [ "${BASH_REMATCH[3]}" -le 255 ]; then
    say "Listening on the Tailscale address $address: only devices on your tailnet can reach it."
  else
    die "--address must be 127.0.0.1 or this Mac's Tailscale address (100.64.0.0 to 100.127.255.255), not '$address'."
  fi
fi
bind="$address:$port"

if [ ! -e "$DB" ] && [ -z "$login" ]; then
  die "there is no database yet at $DB. On the first install, name its first admin: --login <your GitHub login>."
fi

repo="$(cd "$here/../.." && pwd)"
if [ ! -f "$repo/Cargo.toml" ] || [ ! -f "$repo/crates/decisions-service/Cargo.toml" ]; then
  die "$repo does not look like the pr-status-viewer repository. Run the install.sh inside a checkout of it."
fi
target_dir="${CARGO_TARGET_DIR:-$repo/target}"
case "$target_dir" in
  /*) ;;
  *) target_dir="$repo/$target_dir" ;;
esac
built_bin="$target_dir/release/decisions-service"
built_site="$repo/dist-decisions-web"

# ---- Build ------------------------------------------------------------------

if [ "$skip_build" -eq 0 ]; then
  command -v cargo >/dev/null 2>&1 || die "cargo is missing. Install Rust from https://rustup.rs, or use --skip-build."
  say "Building the service: cargo build --release --locked -p decisions-service"
  (cd "$repo" && cargo build --release --locked -p decisions-service)
  if [ "$web" -eq 1 ]; then
    command -v npm >/dev/null 2>&1 || die "npm is missing. Install Node.js 22, or use --no-web."
    say "Building the web page: npm ci && npm run build:decisions-web"
    (cd "$repo" && npm ci && npm run build:decisions-web)
  fi
fi

[ -x "$built_bin" ] || die "there is no built service at $built_bin. Run without --skip-build, or run: cargo build --release -p decisions-service"
if [ "$web" -eq 1 ] && [ ! -f "$built_site/decisions.html" ]; then
  die "there is no built page at $built_site/decisions.html. Run without --skip-build, or run: npm ci && npm run build:decisions-web"
fi

# ---- Put the new files next to the old ones ---------------------------------

mkdir -p "$DATA_DIR" "$BIN_DIR" "$BACKUP_DIR" "$LOG_DIR" "$AGENTS_DIR"
chmod 700 "$DATA_DIR" "$BIN_DIR" "$BACKUP_DIR" "$LOG_DIR"
for file in "$SERVICE_LOG" "$BACKUP_LOG"; do
  [ -e "$file" ] || : >"$file"
  chmod 600 "$file"
done

staged_bin="$BIN_DIR/.decisions-service.new"
cp "$built_bin" "$staged_bin"
chmod 700 "$staged_bin"

staged_site="$DATA_DIR/.site.new"
rm -rf "$staged_site"
if [ "$web" -eq 1 ]; then
  mkdir "$staged_site"
  cp -R "$built_site/." "$staged_site/"
  # The service serves index.html at `/`; the page's entry is decisions.html.
  cp "$staged_site/decisions.html" "$staged_site/index.html"
fi

# Fills in a template from this folder into a staged copy, and checks it.
# Arguments after the two paths: `<keypath> <text>` to set a value,
# `-item <keypath> <text>` to set an array item, `-remove <keypath>`.
render() {
  local template="$1" staged="$2"
  shift 2
  cp "$template" "$staged"
  while [ $# -gt 0 ]; do
    case "$1" in
      -remove)
        plutil -remove "$2" "$staged"
        shift 2
        ;;
      -item)
        # plutil's -replace on an array item inserts, so remove and insert.
        plutil -remove "$2" "$staged"
        plutil -insert "$2" -string "$3" "$staged"
        shift 3
        ;;
      *)
        plutil -replace "$1" -string "$2" "$staged"
        shift 2
        ;;
    esac
  done
  if grep -q '__[A-Z_]*__' "$staged"; then
    die "$template has a value install.sh does not fill in."
  fi
  plutil -lint -s "$staged" >/dev/null || die "the LaunchAgent made from $template is not a valid property list."
  chmod 644 "$staged"
}

if [ "$web" -eq 1 ] || [ -f "$SITE_DIR/index.html" ]; then
  site_args=(EnvironmentVariables.DECISIONS_SITE_DIR "$SITE_DIR")
else
  site_args=(-remove EnvironmentVariables.DECISIONS_SITE_DIR)
  say "No web page is installed; the service runs without one."
fi

# Slack nudges are on when the bot token is in its file. The file is for
# its owner only; the token itself is never put in the LaunchAgent.
if [ -f "$SLACK_TOKEN_FILE" ]; then
  chmod 600 "$SLACK_TOKEN_FILE"
  # The service refuses to start with anything but a bot token, so check
  # it here, without printing it.
  if ! tr -d '[:space:]' <"$SLACK_TOKEN_FILE" | grep -Eq '^xoxb-[A-Za-z0-9-]{10,250}$'; then
    die "$SLACK_TOKEN_FILE does not hold a Slack bot token (xoxb-...). Put the bot token in it, or delete it to leave Slack nudges off."
  fi
  slack_args=(EnvironmentVariables.DECISIONS_SLACK_TOKEN_FILE "$SLACK_TOKEN_FILE")
  say "Slack nudges are on: the service reads the bot token from $SLACK_TOKEN_FILE."
else
  slack_args=(-remove EnvironmentVariables.DECISIONS_SLACK_TOKEN_FILE)
fi

# The team's Google client is handed to people's apps when its client id
# is in its file. Its secret, when Google issued one, is in a file of its
# own, for its owner only: the secret itself is never put in the
# LaunchAgent, only where its file is.
if [ -f "$GOOGLE_CLIENT_SECRET_FILE" ]; then
  # For its owner only, whatever comes of it below.
  chmod 600 "$GOOGLE_CLIENT_SECRET_FILE"
fi
if [ -f "$GOOGLE_CLIENT_ID_FILE" ]; then
  google_client_id="$(tr -d '[:space:]' <"$GOOGLE_CLIENT_ID_FILE")"
  # The service refuses to start with anything that could not be Google's,
  # so check it here.
  if ! grep -Eq '^[A-Za-z0-9][A-Za-z0-9._-]{0,199}$' <<<"$google_client_id"; then
    die "$GOOGLE_CLIENT_ID_FILE does not hold a Google OAuth client id, such as 123456789-abc.apps.googleusercontent.com. Put the client id in it, or delete it to hand out no Google client."
  fi
  if [ -f "$GOOGLE_CLIENT_SECRET_FILE" ]; then
    google_args=(
      EnvironmentVariables.DECISIONS_GOOGLE_CLIENT_ID "$google_client_id"
      EnvironmentVariables.DECISIONS_GOOGLE_CLIENT_SECRET_FILE "$GOOGLE_CLIENT_SECRET_FILE"
    )
    say "The Google client is handed to people's apps, with the secret from $GOOGLE_CLIENT_SECRET_FILE."
  else
    google_args=(
      EnvironmentVariables.DECISIONS_GOOGLE_CLIENT_ID "$google_client_id"
      -remove EnvironmentVariables.DECISIONS_GOOGLE_CLIENT_SECRET_FILE
    )
    say "The Google client is handed to people's apps, without a client secret ($GOOGLE_CLIENT_SECRET_FILE is not there)."
  fi
else
  if [ -f "$GOOGLE_CLIENT_SECRET_FILE" ]; then
    die "$GOOGLE_CLIENT_SECRET_FILE is there without $GOOGLE_CLIENT_ID_FILE: the secret belongs to a client. Add the client id, or delete the secret."
  fi
  google_args=(
    -remove EnvironmentVariables.DECISIONS_GOOGLE_CLIENT_ID
    -remove EnvironmentVariables.DECISIONS_GOOGLE_CLIENT_SECRET_FILE
  )
fi

staged_service_plist="$DATA_DIR/.$LABEL_SERVICE.plist.new"
render "$here/org.dash.decisions.service.plist" "$staged_service_plist" \
  -item ProgramArguments.0 "$BIN" \
  EnvironmentVariables.DECISIONS_BIND "$bind" \
  EnvironmentVariables.DECISIONS_DB "$DB" \
  "${site_args[@]}" \
  "${slack_args[@]}" \
  "${google_args[@]}" \
  WorkingDirectory "$DATA_DIR" \
  StandardOutPath "$SERVICE_LOG" \
  StandardErrorPath "$SERVICE_LOG"

staged_backup_plist="$DATA_DIR/.$LABEL_BACKUP.plist.new"
if [ "$backup" -eq 1 ]; then
  render "$here/org.dash.decisions.backup.plist" "$staged_backup_plist" \
    -item ProgramArguments.1 "$BACKUP_SCRIPT" \
    EnvironmentVariables.DECISIONS_BIN "$BIN" \
    EnvironmentVariables.DECISIONS_DB "$DB" \
    EnvironmentVariables.DECISIONS_BACKUP_DIR "$BACKUP_DIR" \
    EnvironmentVariables.DECISIONS_SERVICE_LOG "$SERVICE_LOG" \
    StandardOutPath "$BACKUP_LOG" \
    StandardErrorPath "$BACKUP_LOG"
  cp "$here/backup.sh" "$BIN_DIR/.backup.sh.new"
  chmod 700 "$BIN_DIR/.backup.sh.new"
fi

staged_update_plist="$DATA_DIR/.$LABEL_UPDATE.plist.new"
if [ "$auto_update" -eq 1 ]; then
  [ -e "$UPDATE_LOG" ] || : >"$UPDATE_LOG"
  chmod 600 "$UPDATE_LOG"
  render "$here/org.dash.decisions.update.plist" "$staged_update_plist" \
    -item ProgramArguments.1 "$UPDATE_SCRIPT" \
    StandardOutPath "$UPDATE_LOG" \
    StandardErrorPath "$UPDATE_LOG"
  cp "$here/update.sh" "$BIN_DIR/.update.sh.new"
  cp "$here/common.sh" "$BIN_DIR/.common.sh.new"
  chmod 700 "$BIN_DIR/.update.sh.new"
  chmod 600 "$BIN_DIR/.common.sh.new"
fi

# ---- Stop, swap, start ------------------------------------------------------
# Everything is built and checked by now, so the service is down only for
# the few seconds this takes.

# The update agent first, so that it cannot swap the same files meanwhile.
update_was_loaded=0
if is_loaded "$LABEL_UPDATE"; then
  update_was_loaded=1
  boot_out "$LABEL_UPDATE"
fi
rm -rf -- "$DATA_DIR/.update.work" "$DATA_DIR/.update.lock"

boot_out "$LABEL_SERVICE"
mv -f "$staged_bin" "$BIN"

if [ "$web" -eq 1 ]; then
  rm -rf "$DATA_DIR/.site.old"
  if [ -d "$SITE_DIR" ]; then mv "$SITE_DIR" "$DATA_DIR/.site.old"; fi
  mv "$staged_site" "$SITE_DIR"
  rm -rf "$DATA_DIR/.site.old"
fi

if [ ! -e "$DB" ]; then
  say "Creating the database with $login as its first admin."
  DECISIONS_DB="$DB" "$BIN" person add "$login" --admin
elif [ -n "$login" ]; then
  say "The database is already there, so --login is not used. To add someone, see the README."
fi

mv -f "$staged_service_plist" "$SERVICE_PLIST"
load "$LABEL_SERVICE" "$SERVICE_PLIST"

if [ "$backup" -eq 1 ]; then
  boot_out "$LABEL_BACKUP"
  mv -f "$BIN_DIR/.backup.sh.new" "$BACKUP_SCRIPT"
  mv -f "$staged_backup_plist" "$BACKUP_PLIST"
  load "$LABEL_BACKUP" "$BACKUP_PLIST"
elif [ -f "$BACKUP_PLIST" ]; then
  say "--no-backup: the nightly backup agent that is already installed is left as it is."
fi

# ---- Check it answers -------------------------------------------------------

health_url="http://$bind/api/v1/health"
say "Waiting for $health_url"
answer=""
tries=0
until answer="$(curl -fsS --max-time 2 "$health_url" 2>/dev/null)"; do
  tries=$((tries + 1))
  if [ "$tries" -ge 30 ]; then
    say "The last lines of $SERVICE_LOG:"
    tail -n 20 "$SERVICE_LOG" >&2 || true
    die "the service did not answer within 30 seconds."
  fi
  sleep 1
done
say "The service answers: $answer"

# Loaded last, and only once the service answers: it looks for a release
# as soon as it is loaded, and may restart the service to install one.
if [ "$auto_update" -eq 1 ]; then
  mv -f "$BIN_DIR/.common.sh.new" "$COMMON_SCRIPT"
  mv -f "$BIN_DIR/.update.sh.new" "$UPDATE_SCRIPT"
  mv -f "$staged_update_plist" "$UPDATE_PLIST"
  load "$LABEL_UPDATE" "$UPDATE_PLIST"
  updates="on: follows published PR Status releases, checked every 15 minutes"
elif [ -f "$UPDATE_PLIST" ]; then
  say "--no-auto-update: the update agent that is already installed is left as it is."
  if [ "$update_was_loaded" -eq 1 ]; then
    load "$LABEL_UPDATE" "$UPDATE_PLIST"
    updates="on (installed earlier)"
  else
    updates="installed earlier, and not loaded"
  fi
else
  updates="off"
fi

who="${login:-<your GitHub login>}"
cat <<EOF

Installed.
  Address:   http://$bind
  Database:  $DB
  Backups:   $BACKUP_DIR
  Logs:      $LOG_DIR
  Updates:   $updates

Next steps (each token is printed once, on its own line; this script makes none):

  A token for the PR Status app on this Mac. In PR Status, open the
  Decisions settings (sidebar or Cmd-K), set the address to
  http://$bind and paste the token. The app keeps it in the keychain.

    DECISIONS_DB="$DB" \\
      "$BIN" device create --login $who --name "PR Status on this Mac"

  An agent token for the decide tool: it can file decisions and can never
  answer one. Give it to \`decide setup\`, which keeps it in its own file,
  readable by you only.

    DECISIONS_DB="$DB" \\
      "$BIN" device create --login $who --name "decide on this Mac" --agent

  Check on the service at any time with deploy/local/status.sh.
EOF
