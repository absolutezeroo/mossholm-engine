---
name: bevy-upgrade
description: Décrit le déroulé d'une montée de version de Bevy (par exemple 0.20 vers 0.21) et de tout son écosystème dans le workspace du MMO. Couvre la vérification que lightyear/replicon, bevy_mod_outline, bevy_vox_scene et les autres crates sont compatibles, le bump groupé dans workspace.dependencies et rust-toolchain.toml, la checklist tirée du guide de migration officiel, la correction crate par crate de bas en haut, les tests avec mélange du schedule, la vérification visuelle et la mise à jour des docs et des skills qui citent des API. À utiliser quand l'utilisateur demande de passer à une nouvelle version de Bevy ou de l'écosystème, de mettre à jour les dépendances Bevy, ou quand une dépendance exige une version de Bevy plus récente.
---

# Monter de version Bevy

Bevy sort une version majeure tous les 3 à 5 mois environ, chacune avec à peu près 80 points de migration (0.18 en janvier 2026, 0.19 vers juin 2026, 0.20 le 2026-10-08). Bevy suit la dernière version stable de Rust. Une montée de version se fait **dans une PR dédiée**, sans aucun changement fonctionnel.

## 1. Pré-requis : l'écosystème est-il prêt ?

Pour chaque dépendance Bevy du `Cargo.toml` racine, vérifie sur crates.io (onglet *Dependencies* de la dernière version) qu'elle accepte la nouvelle version :

| Crate | Pourquoi c'est bloquant |
|---|---|
| `lightyear` (ou `bevy_replicon` + backend) | réseau : pas de jeu sans lui |
| `bevy_mod_outline` | contours |
| `bevy_vox_scene` | modèles MagicaVoxel |
| tout autre crate `bevy_*` ajouté depuis | — |

Si un crate bloquant n'est pas prêt : **on attend**. Note la date dans la PR ou une issue, et ne fork pas sans ADR. Le réseau décide souvent du moment de la montée.

## 2. Préparer

1. Branche dédiée `chore/bevy-0.XX`, arbre propre, CI verte au départ.
2. Lis les notes de version et le guide de migration officiel : `https://bevy.org/learn/migration-guides/0-AA-to-0-BB/`.
3. Crée `docs/upgrades/bevy-0.BB.md` avec la liste des points du guide qui **nous concernent**. Pour chacun : `grep` dans le code (types renommés, méthodes supprimées), case à cocher, crate touché.
4. Repère les changements de comportement silencieux (qui compilent mais changent le résultat), les plus dangereux. Exemples de la 0.20 : ordre faible dans des schedules intégrés, paniques routées vers le gestionnaire d'erreurs, shaders WESL.

## 3. Faire le bump

1. Dans `[workspace.dependencies]`, monte **ensemble** `bevy` et tous les crates de l'écosystème.
2. Monte `rust-toolchain.toml` si la nouvelle version de Bevy exige un Rust plus récent.
3. `cargo update -p bevy` (et les autres) : la commande demande confirmation. Ne touche jamais `Cargo.lock` à la main.
4. `cargo tree -d | head -50` : vérifie qu'il ne reste pas deux versions de Bevy, ce qui est le signe d'un crate de l'écosystème pas encore à jour.

## 4. Corriger de bas en haut

Ordre : `game_sim`, puis `game_net`, puis `game_server`, puis `game_client`. `game_voxel`, `game_protocol` et `game_persistence` sont sans Bevy et ne devraient pas bouger.

Pour chaque crate :
```sh
cargo check -p game_sim --all-targets 2>&1 | head -60
```
- Corrige en suivant le guide, coche la checklist, commit par crate ou par thème.
- Pas de refactor opportuniste, pas de `#[allow(deprecated)]` sans note dans la checklist.
- Un nom d'API introuvable : cherche dans la doc locale (`cargo doc -p bevy --no-deps --open`) ou dans les exemples du dépôt Bevy au nouveau tag, pas de mémoire.

## 5. Vérifier

```sh
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo nextest run --workspace --locked
cargo test --doc --workspace
cargo xtask deps-check            # le serveur n'a pas récupéré de feature de rendu
```
- Tests de `game_sim` avec plusieurs seeds de mélange du schedule (feature `debug`) : la montée change souvent l'ordre implicite.
- Lancement réel : `cargo run -p game_server`, puis `cargo run -p game_client --features dev`, connexion, déplacement, édition d'un bloc, contours, brouillard. Lis les logs du client : les erreurs de shader n'apparaissent qu'à l'exécution.
- Comparatif de performance rapide (skill `performance-profiling`) : durée du tick serveur et temps de frame client, avant et après.

## 6. Mettre à jour les connaissances

- `grep -rn "0\.20" AGENTS.md crates/*/AGENTS.md docs .agents/skills` : mets à jour les versions et les API citées.
- Les skills qui nomment des API Bevy (`add-gameplay-system`, `toon-rendering`, `netcode-prediction`, `testing-strategy`) : corrige les noms, puis lance `cargo xtask sync-skills`.
- ADR seulement si la montée impose un changement de décision (par exemple changer de bibliothèque réseau parce que lightyear ne suit pas).

## Pièges

- Monter Bevy sans attendre la bibliothèque réseau : deux versions de Bevy dans le graphe, erreurs de types incompréhensibles (« expected `bevy_ecs::Entity`, found `bevy_ecs::Entity` »).
- Mélanger la montée avec des fonctionnalités : la PR devient impossible à relire et à annuler.
- Se fier à un tutoriel ou à sa mémoire pour les noms d'API : ils changent à chaque version.
- Oublier `rust-toolchain.toml` : la CI échoue sur une version de Rust trop ancienne.
- Ne pas lancer le client : shaders cassés, matériau toon noir, alors que `cargo check` est vert.
