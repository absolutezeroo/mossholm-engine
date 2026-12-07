---
name: testing-strategy
description: Aide à choisir et écrire le bon type de test pour le MMO voxel Rust, et indique comment les lancer. Couvre les tests unitaires, les propriétés avec proptest, les snapshots avec insta (revue humaine obligatoire), les tests ECS sur App Bevy headless à pas fixe, les tests client + serveur dans le même processus sur transport mémoire, le mélange du schedule, le déterminisme par seeds, le fuzzing cargo-fuzz des décodeurs, les bots de charge et la simulation de latence et de perte (tc netem, clumsy). Inclut la politique contre les tests instables et les commandes nextest. À utiliser pour écrire ou corriger un test, reproduire un bug avant de le corriger, choisir comment tester une fonctionnalité, lancer un sous-ensemble de tests, tester le réseau en conditions dégradées ou préparer un test de charge.
---

# Stratégie de test

Règles générales :
- **Bug** : écris d'abord un test qui échoue et montre l'échec, puis corrige. Montre le test qui passe ensuite.
- **Nouvelle logique** : elle arrive avec ses tests dans la même PR.
- **Snapshots** : un agent peut créer ou mettre à jour un snapshot, mais **jamais l'accepter** (`cargo insta accept` et `review` sont soumis à confirmation). Il signale le changement pour une revue humaine.
- **Test instable** : on ne le relance pas jusqu'au vert et on ne l'affaiblit pas. On trouve la cause (presque toujours du temps réel, du hasard ou un ordre implicite) ou on le met en quarantaine (`#[ignore = "instable: #issue"]`) avec une issue.

## 1. Quel test pour quoi ?

| Ce qu'on teste | Type | Où |
|---|---|---|
| Fonction pure (coordonnées, palette, formule de dégâts) | unitaire + **proptest** | module `#[cfg(test)]` du crate |
| Encodage réseau | proptest aller-retour + **golden insta** des octets + taille max | `crates/game_protocol/tests/` |
| Décodeur exposé au réseau | **fuzz** (cargo-fuzz, nightly) | `fuzz/` (hors workspace) |
| Maillage, worldgen d'une seed | **snapshot insta** (nombre de quads, hash de chunk) | `crates/game_voxel/tests/` |
| Système ECS, règle de gameplay | **App headless** + N ticks | `crates/game_sim/tests/` |
| Handler serveur, validation | App serveur headless : cas nominal + **un test par rejet** | `crates/game_server/tests/` |
| Client ↔ serveur (réplication, prédiction) | deux Apps dans un même processus, transport mémoire | `crates/game_server/tests/netcode_*.rs` |
| Persistance, transactions | `#[sqlx::test]`, concurrence, rejeu | `crates/game_persistence/tests/` |
| Charge, bande passante | bots headless + métriques | binaire ou feature dédiés, hors CI rapide |
| Réseau dégradé | netem/clumsy ou conditionneur intégré | manuel, ou job CI planifié |

## 2. Commandes

```sh
cargo nextest run --workspace                     # tout (parallèle, un processus par test)
cargo nextest run -p game_voxel                   # un crate
cargo nextest run -p game_voxel palette::         # un module ou un filtre de nom
cargo nextest run -p game_sim -- --exact sim::tests::jump_once  # un test précis
cargo test --doc --workspace                      # doctests (nextest ne les exécute pas)
cargo insta test -p game_protocol                 # snapshots : crée des .snap.new à faire relire
cargo insta test --check                          # échoue si un snapshot diverge (comme la CI)
```

Profil CI de nextest : `.config/nextest.toml` (`--profile ci`, sans retries).

## 3. Proptest

- Pour toute paire de fonctions inverses (encode/decode, monde/chunk/local, compresser/décompresser) et tout invariant (`get(set(x)) == x`, la compaction ne change aucun bloc).
- Des générateurs qui couvrent les bornes : négatifs, `i32::MIN`/`MAX`, palettes à 1, 2, 256 et 257 entrées.
- Quand proptest trouve un cas, il le réduit et l'enregistre dans `proptest-regressions/` : **committe ce fichier**, c'est un test de non-régression.

## 4. Insta (snapshots)

- Pour les sorties volumineuses ou structurées : octets encodés (hex), maillages (résumé : nombre de quads par direction, AO), hash d'un chunk généré par une seed.
- Le snapshot doit être **déterministe** : pas de `HashMap` dans la sortie, pas d'horodatage, seeds fixes.
- Workflow :
  1. lancer le test et constater l'écart, sans bless ;
  2. lancer `cargo insta test` pour générer le `.snap.new` ;
  3. un **humain** relit le diff et accepte.
- Les `.snap.new` ne sont jamais commités (`.gitignore`).

## 5. App Bevy headless

```rust
let mut app = App::new();
app.add_plugins(MinimalPlugins).add_plugins(SimPlugin);
// pas fixe manuel : TimeUpdateStrategy::ManualDuration(Duration::from_secs_f64(1.0 / 30.0))  (nom à vérifier en 0.20)
for _ in 0..30 { app.update(); }   // environ 1 s de simulation
```

- Pas de `LogPlugin` dans les tests : il ne s'enregistre qu'une fois par processus. nextest isole chaque test dans son propre processus, ce qui aide.
- Seeds fixes pour tout RNG (`SimRng::from_seed(42)`).
- **Mélange du schedule** (Bevy 0.20, feature `debug`) : faire tourner les tests de `game_sim` avec plusieurs valeurs de `shuffle_seed` (`ScheduleBuildSettings`). Un échec révèle une dépendance d'ordre implicite. Corrige-la avec un ordre explicite.
- **Déterminisme** : même scénario rejoué deux fois, puis comparaison de l'état complet (composants sérialisés ou hash).

## 6. Client et serveur dans un même processus

- Deux `App` (serveur et client), reliées par un transport mémoire (canal en mémoire d'aeronet, ou backend d'exemple de replicon : `bevy_replicon_example_backend` ; vérifie ce que lightyear 0.31 propose).
- On fait avancer les deux Apps tick par tick dans la boucle du test.
- On vérifie : handshake, version de protocole refusée si différente, réplication d'un composant, prédiction convergente, rejet d'une intention invalide.

## 7. Réseau dégradé

Détails et commandes : `references/network-conditions.md`. Matrice minimale : 50/100/200 ms de RTT, ±20 ms de gigue, 1/5/10 % de perte, réordonnancement et duplication. À vérifier : l'erreur de prédiction reste bornée, les channels fiables convergent, pas de croissance mémoire.

## 8. Bots et charge

- Un mode bot du client (`--headless-bot`) : plugins client sans rendu, inputs scriptés (marche aléatoire, éditions de blocs, chat), log du RTT, des corrections et des octets.
- Des centaines à des milliers de bots par machine contre un serveur en `--profile profiling`. On observe la durée du tick (p99), les octets par client, la mémoire et la file de chunks.
- Pas dans la CI rapide : job planifié ou manuel, résultats notés dans la PR qui touche aux performances.

## 9. Fuzzing

```sh
cargo install cargo-fuzz               # une fois (nightly requis pour l'exécution)
cargo +nightly fuzz run decode_client_message -- -max_total_time=60
```
Un crash est minimisé dans `fuzz/artifacts/`. Transforme-le en test unitaire de non-régression, puis corrige.

## Pièges

- `std::time::Instant`, `thread::sleep` ou une attente réelle dans un test : lent et instable. Fais avancer le temps manuellement.
- Ordre d'itération de `HashMap` dans une assertion ou un snapshot.
- Tester seulement le cas nominal d'un handler serveur : ce sont les rejets qui protègent le jeu.
- Accepter un snapshot sans le relire.
- Seuils de performance dans des tests unitaires : bruit garanti en CI. Utilise les benchs.
