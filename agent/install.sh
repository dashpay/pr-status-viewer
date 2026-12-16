#!/usr/bin/env bash
# Installs the agent side of the decisions register for the current user:
# the `decide` skill for Claude Code, and for Codex when ~/.codex/skills
# exists. It prints the standing rule for CLAUDE.md and AGENTS.md but never
# edits either file, and it does not install the `decide` tool itself.
#
#   agent/install.sh              install, or bring an earlier install up to date
#   agent/install.sh --dry-run    print what it would do and change nothing
#   agent/install.sh --uninstall  remove what it installed
#
# Running it twice changes nothing the second time.

set -euo pipefail

usage() {
  cat <<'EOF'
Usage: agent/install.sh [--dry-run] [--uninstall]

  --dry-run    Print what would be done, and change nothing.
  --uninstall  Remove the decide skill this script installed.
  -h, --help   Print this help.
EOF
}

DRY_RUN=0
UNINSTALL=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    --dry-run) DRY_RUN=1 ;;
    --uninstall) UNINSTALL=1 ;;
    -h | --help)
      usage
      exit 0
      ;;
    *)
      printf 'Unknown option: %s\n\n' "$1" >&2
      usage >&2
      exit 2
      ;;
  esac
  shift
done

: "${HOME:?HOME is not set}"

AGENT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
REPO_DIR=$(cd "$AGENT_DIR/.." && pwd)
SKILL_SRC="$AGENT_DIR/skills/decide"
RULE_FILE="$AGENT_DIR/rules/decisions.md"
STAMP=$(date +%Y%m%d-%H%M%S)

if [ ! -f "$SKILL_SRC/SKILL.md" ] || [ ! -f "$RULE_FILE" ]; then
  printf 'This script must run from its own folder in the repository: %s is incomplete.\n' "$AGENT_DIR" >&2
  exit 1
fi

# The first line of the rule file is its heading; it tells whether the rule
# was already pasted somewhere.
RULE_HEADING=$(head -n 1 "$RULE_FILE")
RULE_NAME=$(printf '%s\n' "$RULE_HEADING" | sed 's/^#* *//')

# Prints a command, and runs it unless this is a dry run.
run() {
  if [ "$DRY_RUN" -eq 1 ]; then
    printf '  would run:'
    printf ' %q' "$@"
    printf '\n'
  else
    "$@"
  fi
}

say() {
  printf '%s\n' "$*"
}

# True when the two folders hold the same files with the same contents.
same_tree() {
  diff -r "$1" "$2" >/dev/null 2>&1
}

# A free backup path under $1. Backups live outside the skills folder on
# purpose: a copy inside it would load as a second skill named `decide`.
backup_path() {
  local path="$1/decide.$STAMP"
  if [ -e "$path" ]; then
    path="$path.$$"
  fi
  printf '%s\n' "$path"
}

list_backups() {
  local root="$1" found=0 entry
  for entry in "$root"/decide.*; do
    if [ -e "$entry" ]; then
      if [ "$found" -eq 0 ]; then
        say "  Earlier copies are kept in $root. Move one back by hand to restore it."
        found=1
      fi
    fi
  done
}

install_to() {
  local skills_dir="$1" backup_root="$2"
  local dest="$skills_dir/decide" backup
  if [ -e "$dest" ] || [ -L "$dest" ]; then
    if same_tree "$SKILL_SRC" "$dest"; then
      say "Up to date: $dest"
      return 0
    fi
    backup=$(backup_path "$backup_root")
    say "A different copy is at $dest. Moving it to $backup"
    run mkdir -p "$backup_root"
    run mv "$dest" "$backup"
  fi
  say "Installing the skill to $dest"
  run mkdir -p "$skills_dir"
  run cp -R "$SKILL_SRC" "$dest"
}

uninstall_from() {
  local skills_dir="$1" backup_root="$2"
  local dest="$skills_dir/decide" backup
  if [ ! -e "$dest" ] && [ ! -L "$dest" ]; then
    say "Nothing to remove at $dest"
  elif same_tree "$SKILL_SRC" "$dest"; then
    say "Removing $dest"
    run rm -rf "$dest"
  else
    backup=$(backup_path "$backup_root")
    say "$dest differs from this repository's copy (edited, or from another version)."
    say "Moving it to $backup instead of deleting it"
    run mkdir -p "$backup_root"
    run mv "$dest" "$backup"
  fi
  list_backups "$backup_root"
}

# Says whether the rule's heading is already in a file.
rule_state() {
  local file="$1"
  if [ -f "$file" ] && grep -qF -- "$RULE_HEADING" "$file"; then
    say "  $file: the rule is there."
  else
    say "  $file: the rule is not there."
  fi
}

CLAUDE_SKILLS="$HOME/.claude/skills"
CLAUDE_BACKUPS="$HOME/.claude/skill-backups"
CODEX_SKILLS="$HOME/.codex/skills"
CODEX_BACKUPS="$HOME/.codex/skill-backups"

if [ "$DRY_RUN" -eq 1 ]; then
  say "Dry run: nothing is changed."
  say ""
fi

if [ "$UNINSTALL" -eq 1 ]; then
  uninstall_from "$CLAUDE_SKILLS" "$CLAUDE_BACKUPS"
  uninstall_from "$CODEX_SKILLS" "$CODEX_BACKUPS"
  say ""
  say "If you pasted the standing rule (\"$RULE_NAME\"), remove that section by hand:"
  rule_state "$HOME/.claude/CLAUDE.md"
  rule_state "$HOME/.codex/AGENTS.md"
  say ""
  say "The decide tool itself is not removed. To remove it: cargo uninstall decide"
  exit 0
fi

install_to "$CLAUDE_SKILLS" "$CLAUDE_BACKUPS"
if [ -d "$CODEX_SKILLS" ]; then
  install_to "$CODEX_SKILLS" "$CODEX_BACKUPS"
else
  say "Skipped Codex: $CODEX_SKILLS does not exist."
fi

say ""
if command -v decide >/dev/null 2>&1; then
  say "decide is on PATH: $(command -v decide)"
else
  say "decide is not on PATH. Install it from the top of this repository:"
  say "  cd $(printf '%q' "$REPO_DIR") && cargo install --path crates/decide"
  say "Cargo puts it in ~/.cargo/bin, which must be on PATH. Then set it up as the"
  say "README's section \"The decide tool\" says (decide setup)."
fi

say ""
say "The standing rule. This script does not edit the files below: paste the"
say "text between the lines into the first (Claude Code) and the second (Codex)."
rule_state "$HOME/.claude/CLAUDE.md"
rule_state "$HOME/.codex/AGENTS.md"
say "------------------------------------------------------------------------"
cat "$RULE_FILE"
say "------------------------------------------------------------------------"
say ""
say "Not installed by this script: the scheduled sweep (agent/sweeper/README.md)"
say "and the one-time backfill (agent/backfill/prompt.md)."
