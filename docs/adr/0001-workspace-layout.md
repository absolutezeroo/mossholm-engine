---
status: Proposé
date: 2026-12-07
decision-makers: <toi>
---

# ADR-0001 : Workspace Cargo plat à manifeste virtuel, crates séparés par couche

## Contexte et problème

Le jeu comporte un client, un serveur et du code partagé : simulation, protocole, voxels. Il faut un découpage qui garde la compilation rapide (Bevy est lourd), rende les frontières vérifiables et reste simple pour un dev solo qui débute en Rust.

## Facteurs de décision

- Temps de compilation de la boucle courante (`cargo check -p …`).
- Frontières de couches vérifiables par le compilateur et la CI plutôt que par la discipline.
- Peu de maintenance de la structure.
- Montée de Bevy en une fois.

## Options envisagées

1. Un seul crate avec des modules `client/`, `server/`, `shared/`, et des features.
2. Workspace hiérarchique (`crates/shared/net/…`).
3. **Workspace plat `crates/*` à manifeste virtuel** (recommandation de matklad, auteur de rust-analyzer).

## Décision

Option retenue : **3**.
- Manifeste virtuel, `resolver = "3"`, `edition = "2024"`.
- Versions centralisées dans `[workspace.dependencies]`, lints dans `[workspace.lints]`, métadonnées dans `[workspace.package]`.
- Chaque dossier porte le nom exact de son crate. Crates internes en `version = "0.0.0"`, `publish = false`.
- Automatisation dans un crate `xtask`.

Crates :
- `game_voxel`, `game_protocol` (sans Bevy) ;
- `game_content` (sans Bevy ni I/O, dépend de `game_voxel` seulement) : ajouté par l'ADR 0010 (2026-12-07) ;
- `game_sim` (Bevy ECS sans rendu) ;
- `game_net` (colle réseau) ;
- `game_persistence` (sans Bevy) ;
- `game_server`, `game_client` (binaires) ;
- `game` (binaire du joueur, client + serveur intégré ; `game_client` et `game_server` deviennent aussi des bibliothèques) : ajouté par l'ADR 0018 (2026-12-08) ;
- `xtask`.

> Résumé : dans le contexte d'un MMO client/serveur en Bevy, face au coût de compilation et au risque de couplage, nous choisissons un workspace plat à couches pour obtenir des frontières vérifiées et des itérations rapides, en acceptant un peu de cérémonie (un `Cargo.toml` par crate).

### Conséquences

- Positif :
  - les crates purs se compilent et se testent en quelques secondes ;
  - les dépendances interdites sont détectées par `cargo xtask deps-check` ;
  - changer de bibliothèque réseau ne touche que `game_net`.
- Négatif :
  - plus de fichiers ;
  - un type partagé doit vivre dans le bon crate (souvent `game_protocol` ou `game_voxel`).
- Bevy est déclaré `default-features = false` au niveau workspace. Les features sont additives et une dépendance de workspace ne peut pas être optionnelle, donc chaque crate active les siennes.
- `unsafe_code = "forbid"` au niveau workspace. Un crate qui aurait besoin de `unsafe` ne peut pas le surcharger : voir INV-07.
- Rust 1.100 active le lint `cargo::unused_dependencies` (warn) : ne déclarer une dépendance qu'au moment de l'utiliser.

### Confirmation

`cargo xtask deps-check` en CI. Tout nouveau crate passe par une mise à jour de ce fichier et de `ARCHITECTURE.md`.

## Avantages et inconvénients des options

### 1. Crate unique
- Pour : simple au début.
- Contre : chaque modification recompile tout, Bevy avec rendu se retrouve dans le serveur, les frontières ne sont vérifiées par rien.

### 2. Hiérarchique
- Pour : regroupement visuel.
- Contre : l'arbre se dégrade avec le temps, les chemins deviennent longs.

## Points à confirmer et références

- Faut-il séparer `game_worldgen` de `game_server` dès le départ ? Proposition : non, on le fait quand la worldgen dépasse quelques milliers de lignes.
- Faut-il un `default-members` pour exclure le client des jobs CI serveur ? À voir selon le temps de CI.
- matklad, *Large Rust Workspaces* (2021) ; Cargo Book, *Workspaces*.
