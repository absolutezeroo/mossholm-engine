#!/usr/bin/env bash
# PostToolUse (Edit|Write) : formate le fichier .rs modifié avec rustfmt (rapide, silencieux).
# Lit rustfmt.toml (edition 2024). N'échoue jamais : une erreur de syntaxe sera signalée
# par le hook Stop (cargo check), pas ici.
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
