---
status: Proposé
date: 2026-12-07
decision-makers: <toi>
consulted: agent Claude (rapport `reports/Contenu modulaire et mods voxel.md`)
---

# ADR-0010 : Crate `game_content`, pur et sans Bevy, pour les packs, les ids et le hash de contenu

> Direction approuvée par l'utilisateur le 2026-12-07. Statut laissé à « Proposé » : à passer en « Accepté » après relecture.

## Contexte et problème

L'ADR 0009 fait venir le contenu de packs RON. Quelqu'un doit lire les manifestes, résoudre les dépendances, valider les définitions, attribuer les ids de la table du monde et calculer le hash de contenu. Cette logique est pure et partagée : le serveur l'exécute au démarrage, le client en a besoin pour vérifier l'instantané reçu (ADR 0012) et pour la boucle locale de démo. Les types du registre de blocs vivent déjà dans `game_voxel` (le mesher en a besoin), mais les objets et recettes à venir n'y ont pas leur place. La carte des crates de l'ADR 0001 ne prévoit aucun endroit pour ce code.

## Facteurs de décision

- Logique testable sans Bevy ni fichiers (tests en quelques secondes).
- Respect de la carte : `game_voxel` sans Bevy, `game_sim` sans I/O, `game_protocol` limité au format sur le fil.
- Partage exact entre client et serveur (même hash, même validation).
- Peu de crates de plus pour un développeur solo.

## Options envisagées

1. Tout mettre dans `game_voxel`.
2. Mettre le chargement dans `game_server` (et le dupliquer côté client).
3. **Nouveau crate `game_content`, sans Bevy ni I/O, qui dépend de `game_voxel` seulement.**

## Décision

Option retenue : **3**.

- `crates/game_content` contient :
  - le parsing RON des manifestes `pack.ron` et des définitions (`blocks.ron`, plus tard `items.ron`, `recipes.ron`, mobs) ;
  - la validation qui collecte toutes les erreurs (ADR 0009) ;
  - la résolution des dépendances et l'ordre de chargement (ADR 0011) ;
  - l'attribution des ids, fonction pure `assign_ids(table_existante, définitions) -> table` (ADR 0009) et la construction de la liste `Vec<BlockDef>` passée à `BlockRegistry::new`, substituts inconnus compris ;
  - le calcul du **hash de contenu** sur l'encodage canonique des définitions (ADR 0012).
- **Dépendances autorisées** : `game_voxel` seulement, parmi les crates internes. Externes prévues : `serde`, `ron`, `semver`, `thiserror`, `postcard` et un crate de hash (ADR 0012), déclarées dans `[workspace.dependencies]` au moment de l'usage (INV-14).
- **Interdits** : Bevy, toute I/O (fichiers, réseau, horloge). Les binaires (`game_server`, `game_client`) lisent les fichiers et passent des `&str` (ou des octets) aux fonctions pures.
- **Peuvent dépendre de `game_content`** : `game_sim`, `game_server`, `game_client`. Pas `game_protocol` (le format sur le fil ne connaît pas les packs), ni `game_persistence` (elle stocke la table nom→id sans avoir besoin de la logique des packs).
- Les **types** du registre de blocs (`BlockRegistry`, `BlockFlags`, `BlockDef`, `AIR_NAME`) restent dans `game_voxel`, car le mesher les lit et `game_voxel` ne dépend de rien.
- Création du crate : à l'étape A4 du plan (premier parsing de `blocks.ron`), pas avant. La règle de `cargo xtask deps-check` (`FORBIDDEN_DEPS` dans `crates/xtask`) est mise à jour dans l'étape qui crée le crate, pas par cet ADR.

> Résumé : dans le contexte d'un contenu chargé depuis des packs par le serveur et vérifié par le client, face à une carte des crates qui n'a pas de place pour une logique pure de contenu, nous créons `game_content`, sans Bevy ni I/O, dépendant de `game_voxel` seulement, pour obtenir un chargement identique et testable des deux côtés, en acceptant un crate de plus.

### Conséquences

- Positif : la validation, l'ordre de chargement et le hash sont testés par des tests unitaires et proptest rapides, sans Bevy.
- Positif : client et serveur partagent le même code pour le hash : un écart est un bug, pas une divergence d'implémentation.
- Négatif : un crate de plus à compiler et à tenir dans la carte.
- **ADR 0001** : la liste des crates gagne `game_content`. Note ajoutée dans l'ADR 0001.
- Code et agents : `AGENTS.md` (carte du workspace) et `docs/ARCHITECTURE.md` (carte du code) sont mis à jour par cet ADR ; `crates/xtask` (`deps-check`) et `Cargo.toml` le seront à la création du crate. Le crate aura son `AGENTS.md` (règles : pas d'I/O, `deny_unknown_fields`, erreurs collectées, pas d'itération de `HashMap`).

### Confirmation

- `cargo xtask deps-check` (une fois mis à jour) refuse Bevy dans `game_content` et toute dépendance de `game_content` vers un crate interne autre que `game_voxel`.
- Revue : aucun `std::fs`, `std::net` ni horloge dans `game_content`.
- À remettre en cause si `game_content` reste limité aux blocs après l'arrivée de l'inventaire : il pourrait alors être refondu dans `game_voxel`.

## Avantages et inconvénients des options

### 1. Tout dans `game_voxel`
- Pour : aucun crate de plus.
- Contre : `game_voxel` (coordonnées, chunks, meshing) se charge de RON, de semver, de manifestes, puis d'objets et de recettes qui n'ont rien de voxel.

### 2. Chargement dans `game_server`
- Pour : la lecture des fichiers et le parsing au même endroit.
- Contre : le client a besoin du même hash et de la même validation ; il faudrait dupliquer le code ou faire dépendre le client du serveur (interdit).

## Points à confirmer et références

- Nom du crate : `game_content` proposé (cohérent avec `game_*`).
- `semver` 1.0.28, `ron` 0.12.3 : vérifiés sur crates.io le 2026-12-07.
- Rapport `reports/Contenu modulaire et mods voxel.md`, section « Où vit chaque morceau dans la carte des crates ».
