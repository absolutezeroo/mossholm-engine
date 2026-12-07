#!/usr/bin/env bash
# PreToolUse (Edit|Write) : bloque l'écriture de fichiers protégés.
# Sémantique Claude Code : exit 0 = pas d'objection ; exit 2 = blocage, stderr renvoyé à Claude.
#
# Dérogation (décidée par l'humain, jamais par l'agent) : lancer Claude Code avec
#   CLAUDE_ALLOW_PROTECTED="lock,workflows,migrations,agent-config"   (sous-ensemble au choix)
# Les secrets (.env*, secrets/) ne sont jamais dérogeables.
# Rappel : ce hook ne voit pas les commandes Bash ; les règles "deny" de settings.json complètent.
set -uo pipefail

input="$(cat)"

# Extraction de tool_input.file_path : jq si présent, sinon sed (Git Bash sous Windows n'a pas jq).
if command -v jq >/dev/null 2>&1; then
  file="$(printf '%s' "$input" | jq -r '.tool_input.file_path // empty' 2>/dev/null)"
else
  file="$(printf '%s' "$input" | tr -d '\n' | sed -n 's/.*"file_path"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)"
fi
[ -z "${file:-}" ] && exit 0

# Normalisation : antislashs Windows -> slashs, slashs multiples écrasés.
norm() { printf '%s' "$1" | tr '\\' '/' | sed 's#//*#/#g'; }
path="$(norm "$file")"
root="$(norm "${CLAUDE_PROJECT_DIR:-$PWD}")"
rel="${path#"$root"/}"
allow="${CLAUDE_ALLOW_PROTECTED:-}"

allowed() { case ",$allow," in *",$1,"*) return 0 ;; *) return 1 ;; esac; }
block() {
  printf 'Fichier protégé : %s\n%s\n' "$rel" "$1" >&2
  exit 2
}

case "/$rel" in
  */.env.example) ;;  # modèle sans secret, modifiable
  */.env|*/.env.*|*/secrets/*)
    block "Les secrets ne se lisent ni ne s'écrivent par un agent. Demande à l'utilisateur de faire la modification." ;;
  */Cargo.lock)
    allowed lock || block "Ne modifie pas Cargo.lock à la main : utilise 'cargo add', 'cargo update -p <crate>' ou laisse cargo le régénérer." ;;
  */.github/workflows/*)
    allowed workflows || block "Les workflows CI ne se modifient que sur demande explicite de l'utilisateur (il peut relancer avec CLAUDE_ALLOW_PROTECTED=workflows)." ;;
  */.claude/settings.json|*/.claude/hooks/*)
    allowed agent-config || block "La configuration des hooks et permissions est réservée à l'humain (CLAUDE_ALLOW_PROTECTED=agent-config)." ;;
  */.claude/skills/*)
    block "'.claude/skills' est une copie générée : modifie '.agents/skills/' puis lance 'cargo xtask sync-skills'." ;;
  */migrations/*.sql)
    if ! allowed migrations; then
      # Une migration déjà commitée est réputée appliquée : on en crée une nouvelle à la place.
      if git -C "$root" cat-file -e "HEAD:$rel" 2>/dev/null; then
        block "Cette migration est déjà commitée (donc potentiellement appliquée). Crée une nouvelle migration avec 'sqlx migrate add -r <nom>' (voir skill persistence-change)."
      elif [ "$rel" = "$path" ] && [ -e "$path" ]; then
        # Chemin hors du projet ou non résolu : prudence, on bloque la modification d'un fichier existant.
        block "Impossible de vérifier si cette migration est commitée ; crée plutôt une nouvelle migration."
      fi
    fi ;;
esac
exit 0
