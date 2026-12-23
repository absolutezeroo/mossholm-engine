#!/usr/bin/env bash
# PreToolUse (Edit|Write): blocks writes to protected files.
# Claude Code semantics: exit 0 = no objection; exit 2 = blocked, stderr is shown to Claude.
#
# Exemption (decided by the human, never by the agent): start Claude Code with
#   CLAUDE_ALLOW_PROTECTED="lock,workflows,migrations,agent-config"   (any subset)
# Secrets (.env*, secrets/) are never exempted.
# This hook does not see Bash commands; the "deny" rules of settings.json complete it.
set -uo pipefail

input="$(cat)"

# tool_input.file_path: with jq if present, else sed (Git Bash on Windows has no jq).
if command -v jq >/dev/null 2>&1; then
  file="$(printf '%s' "$input" | jq -r '.tool_input.file_path // empty' 2>/dev/null)"
else
  file="$(printf '%s' "$input" | tr -d '\n' | sed -n 's/.*"file_path"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)"
fi
[ -z "${file:-}" ] && exit 0

# Windows backslashes (octal 134) -> slashes, repeated slashes squeezed.
path="$(printf '%s' "$file" | tr '\134' '/' | sed 's#//*#/#g')"

# The file's path in the working tree that holds it, which may be a worktree and not
# $CLAUDE_PROJECT_DIR: git is asked from the nearest folder that exists. Outside any
# repository, `rel` stays the whole path and `tree` empty.
dir="$(dirname "$path")"
rest="$(basename "$path")"
while [ ! -d "$dir" ] && [ "$dir" != "/" ] && [ "$dir" != "." ]; do
  rest="$(basename "$dir")/$rest"
  dir="$(dirname "$dir")"
done
rel="$path"
tree="$(git -C "$dir" rev-parse --show-toplevel 2>/dev/null || true)"
[ -n "$tree" ] && rel="$(git -C "$dir" rev-parse --show-prefix 2>/dev/null)$rest"
allow="${CLAUDE_ALLOW_PROTECTED:-}"

allowed() { case ",$allow," in *",$1,"*) return 0 ;; *) return 1 ;; esac; }
block() {
  printf 'Protected file: %s\n%s\n' "$rel" "$1" >&2
  exit 2
}

case "/$rel" in
  */.env.example) ;;  # a template without secrets: may be edited
  */.env|*/.env.*|*/secrets/*)
    block "An agent neither reads nor writes secrets. Ask the user to make the change." ;;
  */Cargo.lock)
    allowed lock || block "Do not edit Cargo.lock by hand: use 'cargo add', 'cargo update -p <crate>', or let cargo regenerate it." ;;
  */.github/workflows/*)
    allowed workflows || block "The CI workflows change only on the user's explicit request (they can restart with CLAUDE_ALLOW_PROTECTED=workflows)." ;;
  */.claude/settings.json|*/.claude/hooks/*)
    allowed agent-config || block "The hooks' and permissions' configuration is the human's (CLAUDE_ALLOW_PROTECTED=agent-config)." ;;
  */.claude/skills/*)
    block "'.claude/skills' is a generated copy: edit '.agents/skills/', then run 'cargo xtask sync-skills'." ;;
  */migrations/*.sql)
    if ! allowed migrations; then
      # A committed migration may already be applied to a world: a new one is created instead.
      if [ -n "$tree" ] && git -C "$tree" cat-file -e "HEAD:$rel" 2>/dev/null; then
        block "This migration is already committed (so perhaps applied). Create a new one with 'sqlx migrate add -r <name>' (skill persistence-change)."
      elif [ -z "$tree" ] && [ -e "$path" ]; then
        # Outside any repository: when in doubt, an existing file is not changed.
        block "Cannot tell whether this migration is committed; create a new migration instead."
      fi
    fi ;;
esac
exit 0
