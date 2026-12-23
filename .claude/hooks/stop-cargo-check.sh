#!/usr/bin/env bash
# Stop : avant que Claude rende la main, vérifie que le workspace compile.
# Sémantique : exit 2 = l'arrêt est bloqué et stderr est renvoyé à Claude, qui doit corriger.
# Claude Code abandonne après 8 blocages consécutifs sans appel d'outil (CLAUDE_CODE_STOP_HOOK_BLOCK_CAP).
#
# Rapide par construction :
#   - rien à faire si aucun .rs/.toml/Cargo.lock n'est modifié dans l'arbre de travail ;
#   - cargo check incrémental (pas de tests ici : ils sont dans la CI et la definition of done).
# Désactivation ponctuelle (humain) : CLAUDE_SKIP_STOP_CHECK=1
set -uo pipefail

[ "${CLAUDE_SKIP_STOP_CHECK:-0}" = "1" ] && exit 0
cd "${CLAUDE_PROJECT_DIR:-.}" 2>/dev/null || exit 0
command -v cargo >/dev/null 2>&1 || exit 0
[ -f Cargo.toml ] || exit 0

if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  changed="$(git status --porcelain --untracked-files=all -- '*.rs' '*.toml' 'Cargo.lock' 2>/dev/null | head -n 1)"
  [ -z "$changed" ] && exit 0
fi
# Une compilation tourne déjà (autre session, tests, IDE) : ne pas en ajouter une.
if pgrep -x 'rustc|clippy-driver|cargo-nextest' >/dev/null 2>&1; then
  exit 0
fi
# Windows (Git Bash) : pas de pgrep.
if MSYS_NO_PATHCONV=1 tasklist /NH /FO CSV 2>/dev/null \
  | grep -iE '^"(rustc|clippy-driver|cargo-nextest)\.exe"' >/dev/null; then
  exit 0
fi
out="$(cargo check --workspace --all-targets --quiet --message-format=short 2>&1)"
status=$?
if [ "$status" -ne 0 ]; then
  {
    echo "Le hook Stop a lancé 'cargo check --workspace --all-targets' : la compilation échoue."
    echo "Corrige ces erreurs avant de terminer (extrait, 60 premières lignes) :"
    printf '%s\n' "$out" | head -n 60
  } >&2
  exit 2
fi
exit 0
