@AGENTS.md

<!-- Claude Code lit CLAUDE.md et non AGENTS.md quand les deux existent : l'import ci-dessus évite
toute duplication. Pas de lien symbolique (Windows). Garder ce fichier court. -->

## Spécifique à Claude Code

- Skills : `.claude/skills/`, qui est une copie de `.agents/skills/` (la source de vérité). Modifie `.agents/skills/` puis lance `cargo xtask sync-skills`. La CI vérifie que les deux sont identiques.
- Hooks (`.claude/settings.json`) :
  - après chaque Edit/Write d'un `.rs`, `rustfmt` est lancé automatiquement ;
  - avant Edit/Write, `protect-files` bloque `Cargo.lock`, les migrations déjà commitées, `.github/workflows/`, `.env*`/`secrets/`, la config `.claude/` et la copie `.claude/skills/`. Si la tâche l'exige vraiment, demande à l'utilisateur ;
  - en fin de tour, le hook Stop lance `cargo check --workspace --all-targets`. S'il te bloque, corrige l'erreur affichée au lieu de contourner le hook.
- Les règles par crate sont dans `crates/<crate>/AGENTS.md`, importées par `crates/<crate>/CLAUDE.md` (chargé quand tu touches un fichier du crate).
- Avant de déclarer terminé un changement qui touche un message client, un handler serveur ou la persistance, lance le sous-agent `reviewer` (`.claude/agents/reviewer.md`) pour une revue à froid.
- Gros chantier (nouveau module : inventaire, échange, combat, streaming de chunks…) : commence par une recherche approfondie (skill `anthropic-skills:deep-research`) sur les bonnes pratiques et l'état de l'écosystème, présente la synthèse sourcée, puis passe en mode plan, écris le plan dans la PR ou dans un `SPEC.md`, puis implémente crate par crate. Si le contexte a été compacté, la tâche était probablement trop grosse : découpe-la.
