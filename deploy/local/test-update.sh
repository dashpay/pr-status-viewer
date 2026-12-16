#!/bin/bash
# shellcheck disable=SC2016  # the `bash -c` bodies below take their arguments as $0
#
# Tries install.sh and update.sh end to end in a scratch home folder,
# without touching the service that is really installed on this Mac:
#   - launchctl and osascript are stand-ins that this script writes; the
#     launchctl one starts and stops the real service program itself;
#   - GitHub is a stand-in on 127.0.0.1 that serves "the newest release" and
#     its files from a scratch folder.
#
# It needs two builds of the service that report different versions, the
# built page, and python3:
#
#   deploy/local/test-update.sh <older program> <newer program> <page folder>
#
# For the newer one, set a higher `version` in
# crates/decisions-service/Cargo.toml for one `cargo build -p
# decisions-service`, copy the program away, and put the version back.
# Nothing in CI runs this; run it by hand after changing these scripts.

set -euo pipefail
umask 077

[ $# -eq 3 ] || {
  printf 'usage: deploy/local/test-update.sh <older program> <newer program> <page folder>\n' >&2
  exit 2
}
old_program="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
new_program="$(cd "$(dirname "$2")" && pwd)/$(basename "$2")"
page="$(cd "$3" && pwd)"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo_dir="$(cd "$here/../.." && pwd)"

version_of() {
  "$1" --version | sed -n 's/^decisions-service \([0-9][0-9.]*\)$/\1/p'
}
old="$(version_of "$old_program")"
new="$(version_of "$new_program")"
[ -n "$old" ] && [ -n "$new" ] && [ "$old" != "$new" ] || {
  printf 'error: the two programs must report two different versions (got "%s" and "%s").\n' "$old" "$new" >&2
  exit 2
}
[ -f "$page/decisions.html" ] || {
  printf 'error: there is no built page at %s/decisions.html.\n' "$page" >&2
  exit 2
}

port=18787
github_port=18788
scratch="$(mktemp -d "${TMPDIR:-/tmp}/decisions-update-test.XXXXXX")"
home="$scratch/home"
stubs="$scratch/stubs"
state="$scratch/launchd"
github="$scratch/github"
mkdir -p "$home" "$stubs" "$state" "$github/download"

passed=0
failed=0
ok() {
  passed=$((passed + 1))
  printf '  ok    %s\n' "$1"
}
not_ok() {
  failed=$((failed + 1))
  printf '  FAIL  %s\n' "$1"
}
check() {
  local what="$1"
  shift
  if "$@" >/dev/null 2>&1; then ok "$what"; else not_ok "$what"; fi
}
step() {
  printf '\n%s\n' "$1"
}

# ---- The stand-ins ----------------------------------------------------------

cat >"$stubs/launchctl" <<'EOF'
#!/bin/bash
# A stand-in for launchctl: keeps "loaded" agents as files, and runs the
# service agent's program itself. Other agents are loaded and never run.
set -euo pipefail
state="$LAUNCHD_STATE"
case "$1" in
  enable) exit 0 ;;
  print)
    [ -f "$state/${2##*/}.loaded" ]
    ;;
  bootstrap)
    plist="$3"
    label="$(plutil -extract Label raw -o - "$plist")"
    [ ! -f "$state/$label.loaded" ] || exit 5
    if [ "$label" = "org.dash.decisions.service" ]; then
      program="$(plutil -extract ProgramArguments.0 raw -o - "$plist")"
      log="$(plutil -extract StandardOutPath raw -o - "$plist")"
      site="$(plutil -extract EnvironmentVariables.DECISIONS_SITE_DIR raw -o - "$plist" 2>/dev/null || true)"
      (
        export DECISIONS_BIND DECISIONS_DB
        DECISIONS_BIND="$(plutil -extract EnvironmentVariables.DECISIONS_BIND raw -o - "$plist")"
        DECISIONS_DB="$(plutil -extract EnvironmentVariables.DECISIONS_DB raw -o - "$plist")"
        if [ -n "$site" ]; then export DECISIONS_SITE_DIR="$site"; fi
        nohup "$program" serve >>"$log" 2>&1 &
        echo $! >"$state/$label.pid"
      )
    fi
    : >"$state/$label.loaded"
    ;;
  bootout)
    label="${2##*/}"
    if [ -f "$state/$label.pid" ]; then
      pid="$(cat "$state/$label.pid")"
      kill "$pid" 2>/dev/null || true
      for _ in 1 2 3 4 5 6 7 8 9 10; do
        kill -0 "$pid" 2>/dev/null || break
        sleep 0.3
      done
      kill -9 "$pid" 2>/dev/null || true
      rm -f "$state/$label.pid"
    fi
    rm -f "$state/$label.loaded"
    ;;
  *) exit 64 ;;
esac
EOF

cat >"$stubs/osascript" <<'EOF'
#!/bin/bash
printf '%s\n' "$*" >>"$LAUNCHD_STATE/notices"
EOF
chmod 755 "$stubs/launchctl" "$stubs/osascript"

cat >"$scratch/github.py" <<'EOF'
import http.server, os, sys

root, port = sys.argv[1], int(sys.argv[2])

class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def answer(self, status, body, kind="application/octet-stream"):
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        parts = self.path.strip("/").split("/")
        if parts[:1] == ["repos"] and parts[3:] == ["releases", "latest"]:
            path = os.path.join(root, "latest")
            if os.path.isfile(path):
                tag = open(path).read().strip()
                return self.answer(200, ('{"tag_name": "%s", "draft": false}' % tag).encode(), "application/json")
            return self.answer(404, b'{"message": "Not Found"}', "application/json")
        if len(parts) == 6 and parts[2:4] == ["releases", "download"]:
            path = os.path.join(root, "download", os.path.basename(parts[4]), os.path.basename(parts[5]))
            if os.path.isfile(path):
                return self.answer(200, open(path, "rb").read())
        return self.answer(404, b"Not Found")

http.server.HTTPServer(("127.0.0.1", port), Handler).serve_forever()
EOF

python3 "$scratch/github.py" "$github" "$github_port" &
github_pid=$!

finish() {
  kill "$github_pid" 2>/dev/null || true
  wait "$github_pid" 2>/dev/null || true
  if [ -f "$state/org.dash.decisions.service.pid" ]; then
    kill "$(cat "$state/org.dash.decisions.service.pid")" 2>/dev/null || true
  fi
  if [ "$failed" -eq 0 ]; then
    rm -rf -- "$scratch"
  else
    printf '\nKept for a look: %s\n' "$scratch"
  fi
}
trap finish EXIT

export HOME="$home"
export LAUNCHD_STATE="$state"
export PATH="$stubs:$PATH"
export DECISIONS_UPDATE_REPO="example/pr-status-viewer"
export DECISIONS_UPDATE_API="http://127.0.0.1:$github_port"
export DECISIONS_UPDATE_DOWNLOADS="http://127.0.0.1:$github_port"

data="$home/Library/Application Support/org.dash.decisions"
bin="$data/bin/decisions-service"
db="$data/decisions.sqlite3"
update="$data/bin/update.sh"
health="http://127.0.0.1:$port/api/v1/health"

running_version() {
  curl -fsS --max-time 2 "$health" | plutil -extract version raw -o - -
}
last_check() {
  cat "$data/update-last-check"
}
service_pid() {
  cat "$state/org.dash.decisions.service.pid"
}

# Puts a release in the stand-in: <tag> <program, or "none"> [bad-sum].
publish() {
  local tag="$1" program="$2" how="${3:-}" dir="$github/download/$1" out
  rm -rf -- "$dir"
  mkdir -p "$dir"
  printf '%s\n' "$tag" >"$github/latest"
  if [ "$program" = "none" ]; then
    return 0
  fi
  out="$("$repo_dir/deploy/package-service.sh" "$tag" arm64 "$program" "$page" "$dir")"
  cp "$out" "$dir/decisions-service-$tag-macos-x64.tar.gz"
  (cd "$dir" && shasum -a 256 decisions-service-*.tar.gz >"decisions-service-$tag-SHA256SUMS")
  if [ "$how" = "bad-sum" ]; then
    printf 'changed' >>"$out"
  fi
}

# A program that says it is the version given and cannot serve. With
# "spoil" it first marks the database as written by a far newer build.
broken_program() {
  local version="$1" how="${2:-}" path="$scratch/broken-$1"
  cat >"$path" <<EOF
#!/bin/bash
if [ "\${1:-}" = "--version" ]; then
  echo "decisions-service $version"
  exit 0
fi
if [ "$how" = "spoil" ]; then
  /usr/bin/sqlite3 "\$DECISIONS_DB" "INSERT INTO schema_version (version) VALUES (9999);"
fi
echo "this build cannot serve" >&2
exit 1
EOF
  chmod 755 "$path"
  printf '%s\n' "$path"
}

# ---- Install ----------------------------------------------------------------

step "Install version $old in the scratch home"
mkdir -p "$scratch/repo/deploy" "$scratch/repo/crates/decisions-service" "$scratch/repo/target/release"
cp -R "$here" "$scratch/repo/deploy/local"
: >"$scratch/repo/Cargo.toml"
: >"$scratch/repo/crates/decisions-service/Cargo.toml"
cp "$old_program" "$scratch/repo/target/release/decisions-service"
cp -R "$page" "$scratch/repo/dist-decisions-web"
if "$scratch/repo/deploy/local/install.sh" --skip-build --login octocat --port "$port" >"$scratch/install.log" 2>&1; then
  ok "install.sh finishes"
else
  not_ok "install.sh finishes (see $scratch/install.log)"
fi
check "the service answers as $old" test "$(running_version)" = "$old"
check "the update agent is installed and loaded" test -f "$state/org.dash.decisions.update.loaded"
check "update.sh and common.sh are next to the service" test -x "$update" -a -f "$data/bin/common.sh"
token="$(DECISIONS_DB="$db" "$bin" device create --login octocat --name test 2>/dev/null | tail -n 1)"
me() {
  curl -fsS --max-time 3 -H "Authorization: Bearer $token" "http://127.0.0.1:$port/api/v1/me"
}
check "a device token works" me

step "No published release"
check "update.sh exits 0" "$update"
check "it says so" grep -q "no published release yet" "$data/update-last-check"

step "The newest release is the installed version"
publish "v$old" "$old_program"
pid_before="$(service_pid)"
check "update.sh exits 0" "$update"
check "it says there is nothing to do" grep -q "nothing to do" "$data/update-last-check"
check "the service was not restarted" test "$(service_pid)" = "$pid_before"

step "A newer release with no service build attached"
publish "v$new" none
check "update.sh exits 0" "$update"
check "it says so" grep -q "no build of the service attached" "$data/update-last-check"
check "the service was not restarted" test "$(service_pid)" = "$pid_before"

step "A newer release whose archive does not match its sum"
publish "v$new" "$new_program" bad-sum
check "update.sh fails" bash -c '! "$0"' "$update"
check "it says why" grep -q "does not match its SHA-256 sum" "$data/update-last-check"
check "the service was not restarted" test "$(service_pid)" = "$pid_before"
check "the installed program is still $old" test "$(version_of "$bin")" = "$old"

step "A newer release whose program reports another version"
publish "v$new" "$old_program"
check "update.sh fails" bash -c '! "$0"' "$update"
check "it says why" grep -q "reports version" "$data/update-last-check"
check "the service was not restarted" test "$(service_pid)" = "$pid_before"

step "A newer release that cannot serve: the old one comes back"
publish "v$new" "$(broken_program "$new")"
check "update.sh fails" bash -c '! "$0"' "$update"
check "version $old answers again" test "$(running_version)" = "$old"
check "the token still works" me
check "the release is marked as skipped" grep -q "^v$new\$" "$data/update-skipped-release"
check "the page is back" test -f "$data/site/index.html"
publish "v$new" "$new_program"
pid_before="$(service_pid)"
check "the next run skips that release" "$update"
check "it says so" grep -q "is skipped" "$data/update-last-check"
check "the service was not restarted" test "$(service_pid)" = "$pid_before"

step "--check changes nothing"
before="$(last_check)"
check "update.sh --check exits 0" "$update" --check
check "the last check is as it was" test "$(last_check)" = "$before"

step "--retry installs the good build of that release"
check "update.sh --retry exits 0" "$update" --retry
check "the service answers as $new" test "$(running_version)" = "$new"
check "the token still works" me
check "the installed program is $new" test "$(version_of "$bin")" = "$new"
check "the old program is kept" test "$(version_of "$data/bin/decisions-service.previous")" = "$old"
check "the skipped mark is gone" test ! -e "$data/update-skipped-release"
check "a copy of the database was made first" bash -c 'ls "$0"/backups/before-update-*.sqlite3' "$data"
check "the page is installed" test -f "$data/site/index.html"
check "a notice was shown" grep -q "Updated from version $old to $new" "$state/notices"
check "nothing is left behind" bash -c '! ls -d "$0"/.update.work "$0"/.update.lock' "$data"

step "A release that changes the database and then cannot serve: the copy goes back"
publish "v9.0.0" "$(broken_program 9.0.0 spoil)"
check "update.sh fails" bash -c '! "$0"' "$update"
check "version $new answers again" test "$(running_version)" = "$new"
check "the token still works" me
check "the changed database is kept beside it" bash -c 'ls "$0".failed-update-*' "$db"

step "An archive with a path that leaves its folder"
dir="$github/download/v9.1.0"
mkdir -p "$dir" "$scratch/evil/inner"
printf 'v9.1.0\n' >"$github/latest"
: >"$scratch/evil/outside"
(cd "$scratch/evil/inner" && tar -czf "$dir/decisions-service-v9.1.0-macos-arm64.tar.gz" ../outside 2>/dev/null)
cp "$dir/decisions-service-v9.1.0-macos-arm64.tar.gz" "$dir/decisions-service-v9.1.0-macos-x64.tar.gz"
(cd "$dir" && shasum -a 256 decisions-service-*.tar.gz >decisions-service-v9.1.0-SHA256SUMS)
pid_before="$(service_pid)"
check "update.sh fails" bash -c '! "$0"' "$update"
check "it says why" grep -q "leaves its folder" "$data/update-last-check"
check "the service was not restarted" test "$(service_pid)" = "$pid_before"

step "A release that is not named like v1.2.3"
printf 'nightly\n' >"$github/latest"
check "update.sh exits 0" "$update"
check "it is left alone" grep -q "left alone" "$data/update-last-check"

step "install.sh again, with the update agent loaded"
check "install.sh finishes" "$scratch/repo/deploy/local/install.sh" --skip-build
check "the service answers as $old, the build in the checkout" test "$(running_version)" = "$old"
check "the update agent is loaded again" test -f "$state/org.dash.decisions.update.loaded"
check "the token still works" me

step "Uninstall"
check "uninstall.sh finishes" "$scratch/repo/deploy/local/uninstall.sh"
check "the update agent is gone" test ! -e "$home/Library/LaunchAgents/org.dash.decisions.update.plist"
check "the scripts are gone" test ! -e "$update" -a ! -e "$data/bin/common.sh"
check "the database is kept" test -f "$db"

printf '\n%s passed, %s failed\n' "$passed" "$failed"
[ "$failed" -eq 0 ]
