#!/bin/bash
#
# Sets up the decisions service on a fresh Ubuntu 24.04 LTS EC2 instance
# (arm64 only: the image is built for no other): Docker, Caddy, automatic security updates, a system
# user and /var/lib/decisions, the settings, the systemd units, and starts
# everything.
#
# NOT RUN YET. It is written from the service's documented behaviour and
# must be rehearsed once before it is relied on (deploy/ec2/README.md).
#
# Change the settings below, then give this file as the instance's user
# data: cloud-init runs it once, as root, at the first boot. It is safe to
# run again as root, for example through Session Manager, to repair the
# machine or to install newer deploy files:
#
#   sudo /var/lib/cloud/instance/scripts/part-001
#   sudo DEPLOY_REF=<a newer commit> /var/lib/cloud/instance/scripts/part-001
#
# A setting given in the environment wins over the value written below.
#
# The Caddyfile, the units and the helper scripts are not copied into this
# file. It fetches the deploy/ec2 folder of the repository at DEPLOY_REF, a
# full commit id, so what is installed is exactly what was reviewed. For a
# rehearsal from a copy on the machine, set DEPLOY_SOURCE_DIR to that copy
# of deploy/ec2 instead.
#
# User data can be read by anything on the instance that reaches the
# metadata service, so it holds no secret: every secret stays in the
# parameter store.

set -euo pipefail
umask 022

# ---- Settings ---------------------------------------------------------------

# The name people open, without https://. Its DNS record must point at the
# instance's Elastic IP before Caddy can get a certificate.
: "${DOMAIN:=decisions.example.org}"
# The image. `stable` follows each release. A version tag, or a digest
# (image@sha256:...), pins one: that is how to roll back.
: "${IMAGE:=ghcr.io/dashpay/decisions-service:stable}"
# The AWS region of the instance, the parameters and the bucket.
: "${AWS_REGION:=CHANGE_ME}"
# The sign-in GitHub App's client id (not its numeric App id). Not a secret.
: "${SIGNIN_CLIENT_ID:=CHANGE_ME}"
# Parameter store: the App's client secret (SecureString) and the age
# public key backups are encrypted to (String).
: "${SIGNIN_SECRET_PARAMETER:=/decisions/signin-client-secret}"
: "${BACKUP_RECIPIENT_PARAMETER:=/decisions/backup-age-recipient}"
# Slack nudges: the parameter with the Slack app's bot token (SecureString),
# or empty for none. SLACK_DETAIL: full or brief, what a nudge carries. Set
# them here, not only for one run: a run without them turns nudges off.
: "${SLACK_TOKEN_PARAMETER:=}"
: "${SLACK_DETAIL:=full}"
# The team's Google OAuth client, handed to people's apps (README): its
# client id, and the parameter with its secret. Empty for none.
: "${GOOGLE_CLIENT_ID:=}"
: "${GOOGLE_SECRET_PARAMETER:=}"
# Where the encrypted nightly copies go: s3://BACKUP_BUCKET/BACKUP_PREFIX/.
: "${BACKUP_BUCKET:=EXAMPLE_BUCKET}"
: "${BACKUP_PREFIX:=decisions}"
# When automatic updates may restart the machine, as HH:MM in UTC.
: "${REBOOT_TIME:=04:30}"
# Where the deploy files come from.
: "${DEPLOY_REPOSITORY:=dashpay/pr-status-viewer}"
: "${DEPLOY_REF:=CHANGE_ME}"
: "${DEPLOY_SOURCE_DIR:=}"

# -----------------------------------------------------------------------------

log() {
  printf '[decisions setup] %s\n' "$*"
}

die() {
  printf '[decisions setup] error: %s\n' "$*" >&2
  exit 1
}

# Writes standard input to a file in one step, with the given mode.
write_file() {
  local path="$1" mode="$2" tmp
  tmp="$(mktemp "$path.XXXXXX")"
  cat >"$tmp"
  chmod "$mode" "$tmp"
  mv -f "$tmp" "$path"
}

# The container's user: the image runs as uid and gid 65532.
readonly SERVICE_UID=65532

# ---- Check the machine and the settings -------------------------------------

[ "$(id -u)" -eq 0 ] || die "run this as root."
# shellcheck source=/dev/null
. /etc/os-release
if [ "${ID:-}" != "ubuntu" ] || [ "${VERSION_ID:-}" != "24.04" ]; then
  die "this is written for Ubuntu 24.04 LTS; this machine runs ${PRETTY_NAME:-something else}."
fi

is_placeholder() {
  case "$1" in
    '' | CHANGE_ME | *example.org | *example.com | EXAMPLE_BUCKET) return 0 ;;
  esac
  return 1
}
for name in DOMAIN AWS_REGION SIGNIN_CLIENT_ID BACKUP_BUCKET; do
  if is_placeholder "${!name}"; then
    die "set $name at the top of this script; it is still '${!name}'."
  fi
done
if [ -z "$DEPLOY_SOURCE_DIR" ] && is_placeholder "$DEPLOY_REF"; then
  die "set DEPLOY_REF to the full commit id of $DEPLOY_REPOSITORY to install from."
fi

check() {
  local name="$1" pattern="$2" what="$3"
  [[ "${!name}" =~ $pattern ]] || die "$name must be $what; it is '${!name}'."
}
check DOMAIN '^[a-z0-9]([a-z0-9-]*[a-z0-9])?(\.[a-z0-9]([a-z0-9-]*[a-z0-9])?)+$' \
  "a lower-case host name such as decisions.example.org, without https:// or a slash"
check IMAGE '^[A-Za-z0-9._/:@-]+$' "an image reference such as ghcr.io/dashpay/decisions-service:stable"
check AWS_REGION '^[a-z]{2}(-[a-z]+)+-[0-9]+$' "an AWS region such as eu-west-1"
check SIGNIN_CLIENT_ID '^[A-Za-z0-9][A-Za-z0-9._-]{0,99}$' "a GitHub App client id"
check SIGNIN_SECRET_PARAMETER '^/[A-Za-z0-9_./-]+$' "a parameter name starting with /"
check BACKUP_RECIPIENT_PARAMETER '^/[A-Za-z0-9_./-]+$' "a parameter name starting with /"
check SLACK_TOKEN_PARAMETER '^(/[A-Za-z0-9_./-]+)?$' "empty, or a parameter name starting with /"
check SLACK_DETAIL '^(full|brief)$' "full or brief"
check GOOGLE_CLIENT_ID '^[A-Za-z0-9._-]{0,200}$' "empty, or a Google OAuth client id"
check GOOGLE_SECRET_PARAMETER '^(/[A-Za-z0-9_./-]+)?$' "empty, or a parameter name starting with /"
check BACKUP_BUCKET '^[a-z0-9][a-z0-9.-]{1,61}[a-z0-9]$' "an S3 bucket name"
check BACKUP_PREFIX '^[A-Za-z0-9]([A-Za-z0-9._/-]*[A-Za-z0-9])?$' "a key prefix without a slash at either end"
check REBOOT_TIME '^([01][0-9]|2[0-3]):[0-5][0-9]$' "a time such as 04:30"
check DEPLOY_REPOSITORY '^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$' "owner/name"
if [ -z "$DEPLOY_SOURCE_DIR" ]; then
  check DEPLOY_REF '^[0-9a-f]{40}$' "a full commit id (40 hex digits): a branch or tag can move"
fi

# ---- Packages -----------------------------------------------------------------

export DEBIAN_FRONTEND=noninteractive
log "Installing Docker, age and the automatic updates"
apt-get update -q
apt-get install -y -q --no-install-recommends \
  docker.io age unattended-upgrades ca-certificates curl gnupg tar

# Session Manager's agent and the AWS command line. Ubuntu's images on EC2
# carry the agent as a snap already; the CLI is AWS's own snap.
command -v snap >/dev/null 2>&1 || die "snap is missing; Ubuntu's images on EC2 have it."
snap list amazon-ssm-agent >/dev/null 2>&1 || snap install amazon-ssm-agent --classic
snap start --enable amazon-ssm-agent >/dev/null
snap list aws-cli >/dev/null 2>&1 || snap install aws-cli --classic

# Caddy, from Caddy's own repository (Ubuntu's package is years behind).
log "Installing Caddy"
caddy_keyring=/etc/apt/keyrings/caddy-stable.gpg
if [ ! -s "$caddy_keyring" ]; then
  key_tmp="$(mktemp)"
  curl -fsSL --proto '=https' --tlsv1.2 --retry 5 -o "$key_tmp" \
    https://dl.cloudsmith.io/public/caddy/stable/gpg.key \
    || die "could not download Caddy's signing key."
  install -d -m 0755 /etc/apt/keyrings
  gpg --batch --yes --dearmor -o "$caddy_keyring" "$key_tmp"
  rm -f "$key_tmp"
  chmod 0644 "$caddy_keyring"
fi
log "Caddy's signing key has the fingerprint $(gpg --batch --show-keys --with-colons "$caddy_keyring" | awk -F: '$1 == "fpr" { print $10; exit }'). Compare it with caddyserver.com/docs/install."
printf 'deb [signed-by=%s] https://dl.cloudsmith.io/public/caddy/stable/deb/debian any-version main\n' \
  "$caddy_keyring" | write_file /etc/apt/sources.list.d/caddy-stable.list 0644
apt-get update -q
apt-get install -y -q caddy

# ---- Automatic security updates, and the hour they may restart it ----------------

log "Turning on automatic security updates, with restarts at $REBOOT_TIME UTC"
write_file /etc/apt/apt.conf.d/20auto-upgrades 0644 <<'EOF'
APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
EOF
write_file /etc/apt/apt.conf.d/52decisions-unattended-upgrades 0644 <<EOF
// Written by the decisions service's user-data.sh. Ubuntu's security
// updates are on the list in 50unattended-upgrades; Caddy's repository is
// added here.
Unattended-Upgrade::Origins-Pattern {
        "site=dl.cloudsmith.io";
};
Unattended-Upgrade::Automatic-Reboot "true";
Unattended-Upgrade::Automatic-Reboot-WithUsers "true";
Unattended-Upgrade::Automatic-Reboot-Time "$REBOOT_TIME";
Unattended-Upgrade::Remove-Unused-Kernel-Packages "true";
Unattended-Upgrade::Remove-Unused-Dependencies "true";
EOF
systemctl enable --now apt-daily.timer apt-daily-upgrade.timer

# The security group lets no NTP out, so keep time with Amazon's time
# service, which needs no rule.
if systemctl is-active --quiet chrony.service && [ -d /etc/chrony/sources.d ]; then
  printf 'server 169.254.169.123 prefer iburst minpoll 4 maxpoll 4\n' \
    | write_file /etc/chrony/sources.d/amazon-time-sync.sources 0644
  chronyc reload sources >/dev/null 2>&1 || systemctl restart chrony.service
elif systemctl cat systemd-timesyncd.service >/dev/null 2>&1; then
  install -d -m 0755 /etc/systemd/timesyncd.conf.d
  printf '[Time]\nNTP=169.254.169.123\n' \
    | write_file /etc/systemd/timesyncd.conf.d/amazon-time-sync.conf 0644
  systemctl restart systemd-timesyncd.service
fi

# ---- The service's user and its data folder -----------------------------------

if ! getent group decisions >/dev/null; then
  if getent group "$SERVICE_UID" >/dev/null; then
    die "gid $SERVICE_UID is taken by another group; the container runs as $SERVICE_UID."
  fi
  groupadd --system --gid "$SERVICE_UID" decisions
fi
if ! getent passwd decisions >/dev/null; then
  if getent passwd "$SERVICE_UID" >/dev/null; then
    die "uid $SERVICE_UID is taken by another user; the container runs as $SERVICE_UID."
  fi
  useradd --system --uid "$SERVICE_UID" --gid decisions \
    --home-dir /var/lib/decisions --no-create-home --shell /usr/sbin/nologin decisions
fi
[ "$(id -u decisions)" = "$SERVICE_UID" ] || die "the user decisions exists with another uid than $SERVICE_UID."

install -d -o decisions -g decisions -m 0700 /var/lib/decisions
# The database must be on a disk of this machine (its EBS volume). SQLite's
# write-ahead mode needs real file locks, so never EFS or any network share;
# the service refuses to start on one too.
data_fs="$(findmnt --noheadings --output FSTYPE --target /var/lib/decisions)"
case "$data_fs" in
  ext4 | xfs | btrfs) ;;
  *) die "/var/lib/decisions is on a $data_fs file system. Keep it on the instance's own EBS volume, never on EFS or another network share." ;;
esac

# ---- The deploy files ---------------------------------------------------------

if [ -n "$DEPLOY_SOURCE_DIR" ]; then
  src="$DEPLOY_SOURCE_DIR"
  log "Installing the deploy files from $src"
else
  src="/opt/decisions/deploy/$DEPLOY_REF"
  if [ ! -f "$src/.complete" ]; then
    log "Fetching deploy/ec2 of $DEPLOY_REPOSITORY at $DEPLOY_REF"
    fetch_tmp="$(mktemp -d)"
    curl -fsSL --proto '=https' --tlsv1.2 --retry 5 -o "$fetch_tmp/source.tar.gz" \
      "https://codeload.github.com/$DEPLOY_REPOSITORY/tar.gz/$DEPLOY_REF" \
      || die "could not download $DEPLOY_REPOSITORY at $DEPLOY_REF."
    mkdir "$fetch_tmp/source"
    tar -xzf "$fetch_tmp/source.tar.gz" -C "$fetch_tmp/source" --strip-components=1 \
      --wildcards '*/deploy/ec2/*' \
      || die "$DEPLOY_REPOSITORY at $DEPLOY_REF has no deploy/ec2 folder."
    install -d -m 0755 /opt/decisions/deploy
    rm -rf "$src"
    mv "$fetch_tmp/source/deploy/ec2" "$src"
    touch "$src/.complete"
    rm -rf "$fetch_tmp"
  fi
fi

units=(decisions.service decisions-pull.service decisions-pull.timer
  decisions-backup.service decisions-backup.timer)
helpers=(decisions-fetch-secret decisions-pull decisions-backup)
[ -f "$src/Caddyfile" ] || die "$src/Caddyfile is missing."
for unit in "${units[@]}"; do
  [ -f "$src/systemd/$unit" ] || die "$src/systemd/$unit is missing."
done
for helper in "${helpers[@]}"; do
  [ -f "$src/bin/$helper" ] || die "$src/bin/$helper is missing."
done

install -d -m 0755 /usr/local/lib/decisions
for helper in "${helpers[@]}"; do
  install -m 0755 "$src/bin/$helper" "/usr/local/lib/decisions/$helper"
done
for unit in "${units[@]}"; do
  install -m 0644 "$src/systemd/$unit" "/etc/systemd/system/$unit"
done
install -m 0644 "$src/Caddyfile" /etc/caddy/Caddyfile

# ---- Settings, for root's eyes only -------------------------------------------

install -d -m 0700 /etc/decisions
write_file /etc/decisions/deploy.env 0600 <<EOF
# Written by user-data.sh, for the decisions units. Run user-data.sh again
# to change it.
IMAGE=$IMAGE
AWS_REGION=$AWS_REGION
SIGNIN_SECRET_PARAMETER=$SIGNIN_SECRET_PARAMETER
SLACK_TOKEN_PARAMETER=$SLACK_TOKEN_PARAMETER
GOOGLE_SECRET_PARAMETER=$GOOGLE_SECRET_PARAMETER
BACKUP_RECIPIENT_PARAMETER=$BACKUP_RECIPIENT_PARAMETER
BACKUP_BUCKET=$BACKUP_BUCKET
BACKUP_PREFIX=$BACKUP_PREFIX
EOF
# Inside the container. No secret here: the client secret and Slack's
# token are files in memory, mounted by decisions.service. The service
# takes true or false for DECISIONS_TRUSTED_PROXY.
slack_env=""
if [ -n "$SLACK_TOKEN_PARAMETER" ]; then
  slack_env=DECISIONS_SLACK_TOKEN_FILE=/run/secrets/slack-bot-token
  log "Slack nudges: on, with the token in $SLACK_TOKEN_PARAMETER ($SLACK_DETAIL)."
else
  log "Slack nudges: off (SLACK_TOKEN_PARAMETER is empty)."
fi
# The Google client: its id here, its secret a file in memory.
google_env=""
[ -z "$GOOGLE_CLIENT_ID" ] || google_env="DECISIONS_GOOGLE_CLIENT_ID=$GOOGLE_CLIENT_ID
DECISIONS_GOOGLE_CLIENT_SECRET_FILE=/run/secrets/google-client-secret"
log "Google client: ${GOOGLE_CLIENT_ID:-none}."
write_file /etc/decisions/decisions.env 0600 <<EOF
# Written by user-data.sh, for the decisions container. Run user-data.sh
# again to change it.
DECISIONS_PUBLIC_ORIGIN=https://$DOMAIN
DECISIONS_TRUSTED_PROXY=true
DECISIONS_SIGNIN_CLIENT_ID=$SIGNIN_CLIENT_ID
DECISIONS_SIGNIN_CLIENT_SECRET_FILE=/run/secrets/signin-client-secret
DECISIONS_SLACK_DETAIL=$SLACK_DETAIL
$slack_env
$google_env
EOF
# For Caddy, which logs its environment at start: never put a secret here.
write_file /etc/decisions/caddy.env 0600 <<EOF
DECISIONS_DOMAIN=$DOMAIN
EOF
install -d -m 0755 /etc/systemd/system/caddy.service.d
write_file /etc/systemd/system/caddy.service.d/decisions.conf 0644 <<'EOF'
# Written by the decisions service's user-data.sh: the name in the Caddyfile.
[Service]
EnvironmentFile=/etc/decisions/caddy.env
EOF

DECISIONS_DOMAIN="$DOMAIN" caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile >/dev/null \
  || die "Caddy refuses /etc/caddy/Caddyfile. To see why: DECISIONS_DOMAIN=$DOMAIN caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile"

# ---- Start everything -----------------------------------------------------------

systemctl daemon-reload
systemctl enable --now docker.service
log "Pulling $IMAGE"
docker pull --quiet "$IMAGE" >/dev/null \
  || die "could not pull $IMAGE. Is the package public on GitHub, and the name right?"

systemctl enable decisions.service
systemctl restart decisions.service
systemctl enable --now decisions-pull.timer decisions-backup.timer
systemctl enable caddy.service
systemctl restart caddy.service

log "Waiting for the service to answer on 127.0.0.1:8080"
answer=""
for _ in $(seq 1 60); do
  if answer="$(curl -fsS --max-time 2 http://127.0.0.1:8080/api/v1/health 2>/dev/null)"; then
    break
  fi
  answer=""
  sleep 2
done
[ -n "$answer" ] || die "the service did not answer within two minutes. See: journalctl -u decisions --since -10min"
log "The service answers: $answer"

log "Done. Next, through Session Manager, add the first person:"
log "  sudo docker exec decisions decisions-service person add <github login> --admin"
log "From outside, once DNS points here: curl https://$DOMAIN/api/v1/health"
