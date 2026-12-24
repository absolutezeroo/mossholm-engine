#!/usr/bin/env bash
# Stop: before Claude hands back, checks that the workspace compiles.
# Semantics: exit 2 = the stop is blocked and stderr is shown to Claude, who must fix it.
# Claude Code gives up after 8 blocks in a row without a tool call (CLAUDE_CODE_STOP_HOOK_BLOCK_CAP).
#
# Fast by construction:
#   - nothing to do if no .rs/.toml/Cargo.lock is modified in the working tree;
#   - an incremental cargo check (no tests here: they are in the CI and the definition of done).
# Skip it once (human): CLAUDE_SKIP_STOP_CHECK=1
set -uo pipefail

[ "${CLAUDE_SKIP_STOP_CHECK:-0}" = "1" ] && exit 0
input="$(cat)"

# The working tree the session is in: a worktree when it works in one, else the project's folder.
if command -v jq >/dev/null 2>&1; then
  cwd="$(printf '%s' "$input" | jq -r '.cwd // empty' 2>/dev/null)"
else
  cwd="$(printf '%s' "$input" | tr -d '\n' | sed -n 's/.*"cwd"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)"
fi
cwd="$(printf '%s' "${cwd:-}" | tr '\134' '/' | sed 's#//*#/#g')"
project="${CLAUDE_PROJECT_DIR:-.}"
# Only a tree of this repository: the session may stand anywhere.
common() { (cd "$1" 2>/dev/null && cd "$(git rev-parse --git-common-dir 2>/dev/null || echo /nowhere)" 2>/dev/null && pwd -P); }
root="$project"
if [ -n "$cwd" ] && [ -n "$(common "$cwd")" ] && [ "$(common "$cwd")" = "$(common "$project")" ]; then
  root="$(git -C "$cwd" rev-parse --show-toplevel 2>/dev/null || printf '%s' "$project")"
fi
cd "$root" 2>/dev/null || exit 0
command -v cargo >/dev/null 2>&1 || exit 0
[ -f Cargo.toml ] || exit 0

if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  changed="$(git status --porcelain --untracked-files=all -- '*.rs' '*.toml' 'Cargo.lock' 2>/dev/null | head -n 1)"
  [ -z "$changed" ] && exit 0
fi
# A build already runs (another session, tests, IDE): do not add one.
if pgrep -x 'rustc|clippy-driver|cargo-nextest' >/dev/null 2>&1; then
  exit 0
fi
# Windows (Git Bash): no pgrep.
if MSYS_NO_PATHCONV=1 tasklist /NH /FO CSV 2>/dev/null \
  | grep -iE '^"(rustc|clippy-driver|cargo-nextest)\.exe"' >/dev/null; then
  exit 0
fi
out="$(cargo check --workspace --all-targets --quiet --message-format=short 2>&1)"
status=$?
if [ "$status" -ne 0 ]; then
  {
    echo "The Stop hook ran 'cargo check --workspace --all-targets' in $PWD: it does not compile."
    echo "Fix these errors before finishing (first 60 lines):"
    printf '%s\n' "$out" | head -n 60
  } >&2
  exit 2
fi
exit 0
