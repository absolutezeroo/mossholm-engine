# game_sim : règles locales

Simulation partagée : le serveur l'exécute pour faire autorité, le client l'exécute pour prédire le joueur local. Une divergence entre les deux se traduit par des corrections visibles (rubber-banding).

- **Déterminisme** : même état + mêmes inputs + même seed = même état suivant.
  - Pas de `Instant::now`/`SystemTime::now`, ni de `HashMap`/`HashSet` std. Ces règles sont appliquées par `crates/game_sim/clippy.toml` (`disallowed-methods`/`disallowed-types`).
  - Le temps, c'est le `Tick` et le `dt` fixe de `Time<Fixed>`. Le hasard vient d'une ressource RNG seedée (ChaCha) et jamais de `thread_rng`.
  - Itérer dans un ordre stable (tri par identifiant) quand l'ordre influe sur le résultat.
- Tous les systèmes de gameplay tournent en `FixedUpdate`, groupés dans des `SystemSet` (`SimSet::Input`, `SimSet::Movement`, `SimSet::Combat`, …). L'ordre est **explicite** (`.chain()`, `.after()`). Bevy 0.20 utilise un ordre « faible » dans certains schedules intégrés.
- Pas de réseau, de rendu, d'I/O ni de base de données ici : `game_net`, `game_server` et `game_client` s'y branchent par des plugins.
- La logique qui ne doit **pas** être prédite (loot, dégâts finaux, économie) va dans `game_server`, pas ici.
- Un système peut retourner `Result`, et c'est préférable à `unwrap`. `Query::single()` retourne un `Result` : gérer le cas vide.
- Tests : App headless (`MinimalPlugins`), pas fixe manuel, N appels à `app.update()`, assertions sur l'état. Lancer aussi avec plusieurs seeds de mélange du schedule (feature `debug` de Bevy).

Procédure : skill `add-gameplay-system`.
