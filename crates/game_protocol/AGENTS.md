# game_protocol : règles locales

Ce crate décrit le format sur le fil. Il est lu par du code exposé à Internet : chaque octet entrant peut être hostile.

- **Sans Bevy, sans I/O.** Seulement `serde`, `postcard`, `thiserror` et `game_voxel`. Doit rester fuzzable seul.
- **Le décodage ne panique jamais** : pas de `unwrap`, `expect`, `panic!` ni d'indexation `[i]` (`clippy::indexing_slicing` activé). Il retourne `Result<_, DecodeError>`.
- **Tout est borné** : `Vec`/`String` ont une longueur maximale vérifiée au décodage (pas de `Vec<T>` libre). Un message encodé tient en moins de 1200 octets, sauf les données de chunk qui passent par le channel dédié et sont fragmentées.
- **Évolution** : postcard encode l'index de variante et l'ordre des champs. On ajoute les variantes **à la fin**, on ne réordonne rien, on ne supprime rien sans bump. Pas de `#[non_exhaustive]`. `#[serde(default)]` n'apporte **aucune** compatibilité avec postcard.
- **Tout changement de format** : `PROTOCOL_VERSION` + 1, entrée dans `PROTOCOL_CHANGELOG.md`, test golden (`tests/snapshots/`) mis à jour. Vérification : `cargo xtask protocol-check origin/main`.
- Pas de `usize`/`isize` sur le fil (taille dépendante de la plateforme), pas de `f32`/`f64` bruts pour les positions : on les quantifie (voir ADR 0004). Si un flottant est inévitable, on rejette NaN et ±inf.
- Pas de `HashMap` dans un message : ordre non déterministe, donc octets non reproductibles.
- Les identifiants sur le fil sont nos newtypes (`PlayerId`, `NetEntityId`, `ChunkPos`), jamais `Entity`.

Tests obligatoires pour chaque message : aller-retour proptest, golden des octets (insta), taille maximale encodée. Une cible fuzz `decode_*` existe pour chaque enum racine (`fuzz/`, nightly).
Procédure complète : skill `add-network-message`.
