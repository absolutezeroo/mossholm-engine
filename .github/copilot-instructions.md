<!-- Pour les surfaces Copilot qui ne lisent pas AGENTS.md (chat sur GitHub.com, Visual Studio).
L'agent cloud Copilot, Copilot CLI et VS Code lisent déjà AGENTS.md : ce fichier n'en est qu'un résumé. -->

# Instructions Copilot

La source de vérité est `AGENTS.md` à la racine, avec les `AGENTS.md` de chaque crate. Résumé :

- MMORPG voxel en Rust 2024 : client Bevy 0.20, serveur Bevy headless **autoritaire**, simulation partagée `game_sim` **déterministe**.
- Vérifier avec `cargo clippy --workspace --all-targets -- -D warnings` et `cargo nextest run --workspace`.
- Ne jamais faire confiance au client : chaque message est borné, limité en débit et validé côté serveur.
- Pas de `unwrap`/`expect`/`panic!` dans `game_protocol`, `game_server`, `game_persistence` hors tests. Pas de `unsafe`.
- Tout changement de format réseau : `PROTOCOL_VERSION` + 1, `PROTOCOL_CHANGELOG.md`, test golden. Variantes ajoutées à la fin.
- Transferts d'objets ou de monnaie : une seule transaction SQL. Migrations commitées jamais modifiées.
- Procédures détaillées : `.agents/skills/*/SKILL.md`. Décisions : `docs/adr/`.
- Répondre en français. Identifiants de code en anglais.
