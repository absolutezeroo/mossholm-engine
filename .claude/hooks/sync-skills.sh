#!/usr/bin/env bash
# PostToolUse (Edit|Write): after a change under .agents/skills/ (source of truth),
# regenerate the .claude/skills/ copy with `cargo xtask sync-skills`, so the CI check
# `sync-skills --check` never fails because the copy was forgotten.
# Semantics: exit 0 = nothing to report; exit 2 = stderr is shown to Claude.
# The repository root is derived from the edited path, so it also works in a worktree.
# Not covered: deletions done through Bash (no Edit/Write event); CI still catches them.
set -uo pipefail

input="$(cat)"
if command -v jq >/dev/null 2>&1; then
  file="$(printf '%s' "$input" | jq -r '.tool_input.file_path // empty' 2>/dev/null)"
else
  file="$(printf '%s' "$input" | tr -d '\n' | sed -n 's/.*"file_path"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)"
fi
[ -z "${file:-}" ] && exit 0

# Windows backslashes (octal 134) -> slashes, repeated slashes squeezed.
path="$(printf '%s' "$file" | tr '\134' '/' | sed 's#//*#/#g')"

case "$path" in
  */.agents/skills/*) root="${path%%/.agents/skills/*}" ;;
  *) exit 0 ;;
esac

if ! out="$(cd "$root" 2>&1 && cargo xtask sync-skills 2>&1)"; then
  printf 'cargo xtask sync-skills failed in %s:\n%s\n' "$root" "$out" >&2
  exit 2
fi
exit 0
