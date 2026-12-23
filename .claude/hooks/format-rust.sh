#!/usr/bin/env bash
# PostToolUse (Edit|Write): formats the edited .rs file with rustfmt (fast, silent).
# Reads rustfmt.toml (edition 2024). Never fails: a syntax error is reported by the Stop hook
# (cargo check), not here.
set -uo pipefail

input="$(cat)"
if command -v jq >/dev/null 2>&1; then
  file="$(printf '%s' "$input" | jq -r '.tool_input.file_path // empty' 2>/dev/null)"
else
  file="$(printf '%s' "$input" | tr -d '\n' | sed -n 's/.*"file_path"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)"
fi
file="$(printf '%s' "${file:-}" | sed 's#\\\\#/#g')"

case "$file" in
  *.rs) ;;
  *) exit 0 ;;
esac
[ -f "$file" ] || exit 0
command -v rustfmt >/dev/null 2>&1 || exit 0

rustfmt --edition 2024 "$file" >/dev/null 2>&1 || true
exit 0
