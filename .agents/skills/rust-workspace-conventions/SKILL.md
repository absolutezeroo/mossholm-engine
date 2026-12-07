---
name: rust-workspace-conventions
description: Fournit les conventions Rust du workspace du MMO voxel. Couvre la création de crate, l'ajout de dépendance via workspace.dependencies, les features additives de Bevy, la gestion d'erreurs (thiserror, anyhow, Result dans les systèmes Bevy), les lints (unwrap_used, unsafe_code forbid, expect avec reason), les newtypes et l'edition 2024, avec des repères pour un développeur venant de C#/.NET. À utiliser pour créer ou modifier un Cargo.toml, ajouter une dépendance ou un crate, traiter une erreur clippy, choisir un type d'erreur, ou quand on se demande comment faire en Rust idiomatique ce qu'on ferait en C#.
---

# Conventions du workspace Rust

Le workspace est plat (`crates/*`), avec un manifeste virtuel, `resolver = "3"` et `edition = "2024"` (ADR 0001). Les règles de dépendances entre crates sont dans `AGENTS.md` et sont vérifiées par `cargo xtask deps-check`.

## 1. Ajouter une dépendance externe

1. Vérifie qu'elle n'est pas déjà dans `[workspace.dependencies]` du `Cargo.toml` racine.
2. Si elle est absente :
   - vérifie sur crates.io la date de la dernière version, la compatibilité Bevy (plage `bevy ^0.20` dans ses dépendances) et la licence (liste autorisée dans `deny.toml`) ;
   - écarte les crates abandonnés (exemples connus : `bincode`, `laminar`, `simdnoise`, `building-blocks`).
3. Déclare-la **une seule fois** à la racine :
   ```toml
   [workspace.dependencies]
   foo = { version = "1.2", default-features = false }
   ```
4. Hérite-la dans le crate qui l'utilise, en n'ajoutant que les features nécessaires :
   ```toml
   [dependencies]
   foo = { workspace = true, features = ["bar"] }
   ```
5. Vérifie :
   ```sh
   cargo check -p <crate>
   cargo tree -p <crate> -i foo        # qui tire foo, et quelle version
   cargo deny check                     # licences, CVE, doublons, crates interdits
   cargo xtask deps-check               # règles de couches
   ```
6. Si la commande `cargo add` doit être lancée, elle demande confirmation (règle `ask`). Ne modifie jamais `Cargo.lock` à la main.

Pièges :
- **Les features sont additives** à l'échelle de tout le graphe. Une feature activée par un seul crate l'est partout où ce crate est compilé avec les autres. C'est pourquoi Bevy est déclaré `default-features = false` à la racine : le serveur ne doit jamais tirer `bevy_render`.
- Une dépendance de workspace **ne peut pas** être `optional = true` à la racine. On met `optional` côté crate.
- Rust 1.100 active `cargo::unused_dependencies` (warn) : une dépendance déclarée mais inutilisée donne un avertissement. Ne déclare qu'au moment d'utiliser.
- `[dev-dependencies]` pour les crates de test (proptest, insta, divan) : ils n'entrent pas dans les binaires.

## 2. Créer un crate

1. Avant d'en créer un, demande-toi s'il est vraiment nécessaire. Un module dans un crate existant suffit souvent. Un nouveau crate se justifie par une frontière de dépendance (par exemple « sans Bevy ») ou par le temps de compilation.
2. Crée `crates/<nom>/` (dossier = nom exact du crate, préfixe `game_`) avec `src/lib.rs` ou `src/main.rs`.
3. `Cargo.toml` minimal :
   ```toml
   [package]
   name = "game_xxx"
   description = "Une phrase."
   version.workspace = true
   edition.workspace = true
   rust-version.workspace = true
   license.workspace = true
   publish.workspace = true

   [lints]
   workspace = true
   ```
4. Ajoute-le à `[workspace.dependencies]` (`game_xxx = { path = "crates/game_xxx" }`) s'il est utilisé par d'autres crates.
5. Mets à jour la carte du code dans `AGENTS.md` et `docs/ARCHITECTURE.md`, et les règles `FORBIDDEN_DEPS` dans `crates/xtask/src/main.rs`.
6. Crée `crates/<nom>/AGENTS.md` (règles locales, court) et `crates/<nom>/CLAUDE.md` contenant `@AGENTS.md`.
7. Vérifie : `cargo check --workspace && cargo xtask deps-check`.

## 3. Erreurs : pas d'exceptions, des `Result`

| Contexte | Outil | Exemple |
|---|---|---|
| Bibliothèque (`game_protocol`, `game_voxel`, `game_persistence`) | `thiserror` : enum d'erreur typé | `DecodeError::TooLong { max, got }` |
| Binaire, `xtask`, tests | `anyhow::Result` + `.context("…")` | `load_config().context("lecture de server.toml")?` |
| Système Bevy | le système retourne `Result` | `fn sys(q: Query<…>) -> Result { let x = q.single()?; Ok(()) }` |

Règles :
- Pas de `unwrap()`/`expect()`/`panic!` dans `game_protocol`, `game_server`, `game_persistence` (lints `clippy::unwrap_used`/`expect_used`/`panic`, en avertissement local et bloquants en CI). Les tests en sont exemptés via `clippy.toml`.
- Idiomes de remplacement :
  ```rust
  let Some(player) = players.get(id) else {
      return Err(ActionError::UnknownPlayer);
  };
  let slot = inventory.slots.get(index).ok_or(ActionError::BadSlot)?;
  let n: u8 = u8::try_from(len).map_err(|_| DecodeError::TooLong { max: 255, got: len })?;
  ```
- Un `unwrap` est acceptable seulement si l'invariant est prouvé localement et documenté, et seulement hors des crates ci-dessus. Il prend alors la forme `#[expect(clippy::unwrap_used, reason = "…")]`. `#[expect]` avertit le jour où il devient inutile, ce que ne fait pas `#[allow]`.
- Depuis Bevy 0.20, une panique dans un système passe par le gestionnaire d'erreurs au lieu de planter. Ce n'est pas une raison pour paniquer : le serveur configure un gestionnaire qui journalise et compte.

## 4. Lints

- La configuration est dans `[workspace.lints]` du `Cargo.toml` racine. Les tolérances de test sont dans `clippy.toml`.
- **Attention** : un `clippy.toml` dans un crate (par exemple `crates/game_sim/clippy.toml`) **remplace** celui de la racine au lieu de le compléter. Recopie les clés racine.
- `unsafe_code = "forbid"` ne se surcharge pas avec `#[allow]`. Pour l'exception, voir INV-07 dans `docs/INVARIANTS.md` (crate dédié, ADR).
- Pour désactiver un lint localement : `#[expect(clippy::xxx, reason = "pourquoi")]`, au plus près du code concerné, jamais au niveau du crate sans ADR.
- Avertissements Bevy courants déjà autorisés : `type_complexity`, `too_many_arguments`.

## 5. Types : faire échouer la compilation plutôt que l'exécution

- **Newtypes** pour chaque espace de valeurs : `struct ChunkPos(IVec3)`, `struct Tick(u32)`, `struct PlayerId(u64)`, `struct ItemId(u64)`. Mélanger une position de chunk et une position de bloc devient une erreur de compilation.
- Constructeurs privés + `fn new(…) -> Result<Self, _>` pour garantir un invariant (exemple : `BoundedString<const N: usize>`).
- `#[must_use]` sur les fonctions dont ignorer le résultat est un bug.
- `match` exhaustif sur les enums du protocole, **sans** bras `_ =>` et **sans** `#[non_exhaustive]` : ajouter une variante doit casser la compilation de chaque handler.
- `BTreeMap` plutôt que `HashMap` quand l'ordre d'itération influe sur un résultat (obligatoire dans `game_sim`).

## 6. Edition 2024 : ce qui surprend

- `std::env::set_var`/`remove_var` sont `unsafe`, donc interdits chez nous. Passe la configuration explicitement.
- Les temporaires d'un `if let` sont libérés plus tôt, et `impl Trait` en retour capture toutes les durées de vie en portée (contrôle avec `use<..>`).
- `gen` est un mot réservé. Les blocs `unsafe extern` et les attributs `#[unsafe(no_mangle)]` sont la nouvelle forme.
- Rust 1.100 : le type `!` est utilisable partout (`Result<T, !>` pour un chemin infaillible), et `core::mem::DropGuard` exécute du code de nettoyage à la sortie de portée.

## 7. Repères pour un développeur C#/.NET

| C# | Rust ici |
|---|---|
| `class` avec méthodes | `struct` + `impl` ; le comportement partagé passe par un `trait` (≈ interface) |
| Exceptions | `Result<T, E>` + `?` ; `panic!` = bug, pas un flux de contrôle |
| `null` | `Option<T>` ; `let Some(x) = … else { … }` |
| GC, références partout | propriété : une valeur a un propriétaire, on prête avec `&` (lecture) ou `&mut` (écriture exclusive) |
| `async/await` + `Task` | `async` + tokio côté services (DB, login) ; **jamais** dans les systèmes Bevy du tick |
| Grains Orleans | entités non spatiales (profil, guilde, chat) = tâches tokio + channels ; monde spatial = ECS Bevy dans un seul processus |
| DI container | plugins Bevy + `Resource` |
| `.csproj` / `.sln` | crate / workspace |
| NuGet `PackageReference` | `[workspace.dependencies]` + `dep.workspace = true` |
| xUnit / FsCheck / Verify | `#[test]` + nextest / proptest / insta |

Quand tu utilises un idiome non évident (durée de vie explicite, `Arc<Mutex<_>>`, trait générique, `impl Trait`), explique-le en une ou deux phrases dans la PR.

## Vérification finale

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo nextest run --workspace --locked
cargo xtask deps-check
cargo deny check
```
