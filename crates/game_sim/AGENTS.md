# game_sim : règles locales

Simulation partagée : le serveur l'exécute pour faire autorité, le client l'exécute pour prédire le joueur local. Une divergence entre les deux se traduit par des corrections visibles (rubber-banding).

- **Déterminisme** : même état + mêmes inputs + même seed = même état suivant.
  - Pas de `Instant::now`/`SystemTime::now`, ni de `HashMap`/`HashSet` std, ni de fonctions flottantes transcendantes (`sin`, `cos`, `atan2`, `powf`, `exp`, `ln`…, et `mul_add`) : leur résultat dépend de la libm de la plateforme. `sqrt` reste permis (arrondi exact IEEE). Ces règles sont appliquées par `crates/game_sim/clippy.toml` (`disallowed-methods`/`disallowed-types`).
  - Le monde vu par la simulation est la ressource `VoxelWorld` : `block()` renvoie `None` pour un chunk non chargé, qui veut dire « inconnu », jamais « air ».
  - Le temps, c'est le `Tick` et le `dt` fixe de `Time<Fixed>`. Le hasard vient d'une ressource RNG seedée (ChaCha) et jamais de `thread_rng`.
  - Itérer dans un ordre stable (tri par identifiant) quand l'ordre influe sur le résultat.
- Tous les systèmes de gameplay tournent en `FixedUpdate`, groupés dans des `SystemSet` (`SimSet::Input`, `SimSet::Movement`, `SimSet::Combat`, …). L'ordre est **explicite** (`.chain()`, `.after()`). Bevy 0.20 utilise un ordre « faible » dans certains schedules intégrés.
- Pas de réseau, de rendu, d'I/O ni de base de données ici : `game_net`, `game_server` et `game_client` s'y branchent par des plugins.
- Éditions de blocs : toutes les règles (appui, case libre, chunk chargé, dans le monde, joueur dedans, cassable, posable, cooldown en ticks) passent par `edit::try_edit`, fonction pure appelée à l'identique par la prédiction client et par le serveur. Ne pas dupliquer ces règles ailleurs. La portée et la ligne de vue n'y sont **pas** : l'appelant les vérifie (le serveur depuis l'œil serveur).
- La logique qui ne doit **pas** être prédite (loot, dégâts finaux, économie) va dans `game_server`, pas ici.
- Un système peut retourner `Result`, et c'est préférable à `unwrap`. `Query::single()` retourne un `Result` : gérer le cas vide.
- Tests : App headless via `test_app::sim_app()` (`MinimalPlugins` + `SimPlugin`, `TimeUpdateStrategy::FixedTimesteps(1)` : un `app.update()` = exactement un tick), N appels à `app.update()`, assertions sur l'état. Vérifier aussi l'ordre avec `test_app::sim_app_shuffled(seed)` sur plusieurs seeds (feature `debug` de Bevy, activée en dev-dependency).

Procédure : skill `add-gameplay-system`.
