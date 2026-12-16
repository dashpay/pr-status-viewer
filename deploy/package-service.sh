#!/bin/bash
#
# Packs one build of the decisions service into the archive a PR Status
# release carries, the one deploy/local/update.sh downloads:
#
#   decisions-service-<tag>-macos-<arch>.tar.gz
#     decisions-service      the program
#     site/                  the web page (decisions.html and its assets)
#     scripts/               update.sh, common.sh and backup.sh of this release
#
# It builds nothing: give it the built program and the built page. The
# release workflow runs it once for each kind of Mac, then lists the
# archives' SHA-256 sums in decisions-service-<tag>-SHA256SUMS.
#
# Usage: deploy/package-service.sh <tag> <arm64|x64> <program> <page folder> <out folder>

set -euo pipefail

die() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

[ $# -eq 5 ] || die "usage: deploy/package-service.sh <tag> <arm64|x64> <program> <page folder> <out folder>"
tag="$1"
arch="$2"
program="$3"
page="$4"
out="$5"

tag_re='^v[0-9]+\.[0-9]+\.[0-9]+$'
[[ "$tag" =~ $tag_re ]] || die "the tag must look like v1.2.3, not '$tag'."
case "$arch" in
  arm64 | x64) ;;
  *) die "the architecture must be arm64 or x64, not '$arch'." ;;
esac
[ -f "$program" ] || die "there is no program at $program."
[ -f "$page/decisions.html" ] || die "there is no built page at $page/decisions.html. Run: npm run build:decisions-web"

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
name="decisions-service-$tag-macos-$arch.tar.gz"

stage="$(mktemp -d "${TMPDIR:-/tmp}/decisions-package.XXXXXX")"
trap 'rm -rf -- "$stage"' EXIT

cp "$program" "$stage/decisions-service"
chmod 755 "$stage/decisions-service"
mkdir "$stage/site" "$stage/scripts"
cp -R "$page/." "$stage/site/"
for script in update.sh common.sh backup.sh; do
  cp "$here/local/$script" "$stage/scripts/$script"
done

mkdir -p "$out"
# No extended attributes or resource forks: the archive holds plain files.
COPYFILE_DISABLE=1 tar -czf "$out/$name" -C "$stage" decisions-service site scripts
printf '%s\n' "$out/$name"
