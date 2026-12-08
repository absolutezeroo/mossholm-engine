---
status: Proposé
date: 2026-12-07
decision-makers: <toi>
consulted: agent Claude (rapport `reports/Serveur réseau et génération procédurale.md`, notes `research_notes/Serveur réseau et génération procédurale/worldgen.md`)
---

# ADR-0015 : Crate `game_worldgen` pur, sans Bevy, déterministe à partir de la seed

> Direction approuvée par l'utilisateur le 2026-12-07 : il a demandé le serveur, le réseau et la génération procédurale, et fait confiance à la recherche. Statut laissé à « Proposé » : à passer en « Accepté » après relecture.

## Contexte et problème

Le terrain de démo est aujourd'hui codé dans le client. Avec un serveur autoritaire (ADR 0002) qui pousse les chunks (ADR 0014), il faut un générateur de monde côté serveur : où vit-il, de quoi dépend-il, quelles garanties de reproductibilité donne-t-il, quelle bibliothèque de bruit utilise-t-il et qu'est-ce qui est ouvert aux packs (ADR 0009) ? Créer un crate et fixer ses dépendances demande un ADR (skill `write-adr`).

## Facteurs de décision

- Testabilité : une fonction pure `(seed, contenu, ChunkPos) → ChunkStorage`, testable sans App Bevy ni réseau.
- Reproductibilité : même seed + même contenu = même monde, quel que soit l'ordre ou le parallélisme de génération.
- Coût : la plupart des 32 couches verticales sont uniformes ; le reste doit tenir dans un budget mesuré.
- Ouverture aux packs, sans figer trop tôt un DSL public.
- Simplicité de build : toolchain stable épinglée, pas de C++.

## Options envisagées

Emplacement :
1. **Nouveau crate `game_worldgen`, pur, sans Bevy ni I/O.**
2. Module de `game_server`.
3. Module de `game_voxel`.

Bibliothèque de bruit (versions vérifiées sur crates.io le 2026-12-07) :
- a. **`fastnoise-lite` 1.1.1** (MIT, sans dépendance, dernière release 2024-03-05), déjà dans `[workspace.dependencies]` : OpenSimplex2, Perlin, cellulaire, fractales, domain warp, feature `f64`.
- b. `noise-functions` 0.8.5 : plus actif, mais son SIMD exige nightly.
- c. `fastnoise2` 0.4.0 : SIMD et graphes de nœuds, mais CMake et un compilateur C++17 dans le build serveur.

Ouverture aux packs :
- i. **Données d'abord** (`worldgen.ron` : biomes, réglages, points de spline), graphe de densité en Rust.
- ii. Graphe de fonctions de densité public, à la Minecraft.

## Décision

Options retenues : **1, a, i**.

**Le crate.**
- `crates/game_worldgen`, bibliothèque pure : ni Bevy, ni I/O, ni horloge, ni réseau.
- Il dépend de `game_voxel` (`ChunkPos`, `ChunkStorage`, `BlockId`) et de `game_content` (données de génération lues dans les packs). Il n'est utilisé **que par `game_server`** : le client reçoit des chunks et ne régénère jamais rien.
- Point d'entrée prévu : un générateur construit depuis la seed et les données (`WorldGen` *(prévu)*), puis `generate_chunk(&WorldGen, ChunkPos) -> ChunkStorage` *(prévu)*. Le serveur l'appelle dans `AsyncComputeTaskPool`, jamais dans le tick (INV-09, ADR 0014).
- `cargo xtask deps-check` : `game_worldgen` ne dépend pas de `bevy`/`bevy_ecs`/`bevy_app`, et `game_client` ne dépend pas de `game_worldgen`. Ces entrées de `FORBIDDEN_DEPS` arrivent avec la PR qui crée le crate.

**Déterminisme.**
- Contrat : **même seed + même contenu = mêmes octets de chunk**, quel que soit l'ordre de génération. L'identité d'un monde comprend donc la seed et les versions des packs ; changer de pack ne modifie que les chunks générés ensuite.
  - Amendé par l'ADR 0016 (2026-12-07) : un chunk est une fonction pure de (seed, position, contenu, **carte globale**). La carte globale grossière est elle-même une fonction pure de la seed et des réglages, calculée au démarrage du serveur, persistée et lue en lecture seule.
- Les flottants sont permis (le serveur seul génère), mais seulement `+ − × ÷` et `sqrt` : pas de fonctions transcendantes (`sin`, `cos`, `powf`, `exp`…), dont la précision « *varies by platform, Rust version, and can even differ within the same execution* » (doc de `f32`). Les splines sont en Hermite cubique (arithmétique de base).
- Hash de position : un splitmix64 écrit dans le crate (une dizaine de lignes, sans dépendance). `std::hash::DefaultHasher` est exclu (algorithme non garanti stable d'une version de Rust à l'autre ; fait connu, **non revérifié**). Pas d'itération de `HashMap`.
- Les sels de hash viennent du **nom** de la feature (`core:oak_tree`), jamais d'un index de registre : ajouter un pack ne rebat pas les autres features.
- `fastnoise-lite` reste derrière une petite façade interne (un trait de quelques lignes) pour pouvoir changer de bibliothèque si le profilage l'exige. Aucune de ces bibliothèques ne garantit une sortie identique d'une plateforme à l'autre : les goldens multi-OS sont le vrai contrôle.

**Pipeline : la 1.18 de Minecraft en réduit.**
- Par colonne de 32×32 : quatre bruits 2D (continentalness, érosion, température, humidité) passent par des **splines** qui donnent une hauteur cible et un facteur d'écrasement.
- Le **biome** est le point climatique le plus proche (Voronoi à la Luanti) et ne choisit que les couches de surface ; la forme du terrain vient de bruits continus, donc sans couture aux frontières de biome.
- Une **densité** 3D, limitée à la bande proche de la surface, ajoute surplombs et falaises (solide si densité > 0). Elle est évaluée sur un treillis grossier de 4×8×4 puis interpolée en trilinéaire (405 échantillons au lieu de 32 768).
- Une `ColumnData` *(prévu)* par colonne (climat, biome, hauteur min/max) est calculée une fois et partagée par `Arc` entre les chunks verticaux, avec un cache LRU indexé par `(cx, cz)`.
- **Sortie anticipée** : `Uniform(air)` si le chunk est entièrement au-dessus du maximum de la colonne plus l'amplitude 3D, `Uniform(pierre)` s'il est entièrement en dessous, sans évaluer de bruit 3D.
- Hors du premier jet : grottes, aquifères, minerais, érosion simulée (une pré-passe globale contredirait « un chunk = une fonction pure »).
  - Levé par l'ADR 0016 (2026-12-07) pour la pré-passe globale : elle devient une entrée en lecture seule de chaque chunk, qui reste indépendant de l'ordre de génération.

**Features tirées, jamais poussées.** Pour une feature de rayon maximal `R`, le monde est découpé en cellules ; le candidat de chaque cellule dérive de `hash(seed, sel(nom), cx, cz)`. Le chunk C parcourt les cellules dont l'empreinte (position ± `R`) le recoupe, recalcule au besoin la hauteur de surface voisine avec les fonctions pures de colonne (jamais en lisant les chunks voisins), puis **n'écrit que ses propres voxels**. Les conflits se règlent par priorité de feature puis par hash, jamais par « qui a généré en premier ».

**Données d'abord.** Un `worldgen.ron` dans le pack `core`, avec `deny_unknown_fields` et une validation qui collecte toutes les erreurs, comme `blocks.ron` : table de biomes (point climatique, couches de surface par **nom** de bloc, bornes verticales), réglages du monde (niveau de la mer, paramètres de bruit, points de spline, en simples nombres), plus tard minerais et décorations. Le graphe de densité reste en Rust. Le crochet de mod viendra plus tard, sur le modèle de Luanti : une post-passe Wasm par chunk qui reçoit son seul tampon et des requêtes pures (climat, hauteur), jamais les voisins (amendement futur de l'ADR 0013).

**Amendement (2026-12-08, étape W4 du rapport « Design génération procédurale voxel », statut Proposé) : format et versionnage de `worldgen.ron`.**
- Fichier `content/<pack>/worldgen.ron`, parsé par `game_content` (`load_worldgen`) en types de données simples (`WorldgenSettings`), sans logique de génération. `WorldGenerator::new(seed, &settings, &registry)` les consomme et rejoue la validation.
- Champs : `version` (u32), `sea_level`, `noises` (continentalness, erosion, temperature, humidity, detail, density : `salt` par nom, `period` en blocs avec fréquence = 1/période, `octaves` de 1 à 16, `gain`, `lacunarity`), `splines` (`base_height`, `roughness` : `input` = valeur climatique, `points` = `(x, y)` à x strictement croissant), `density` (`amplitude_scale`, `y_scale`), `biomes` (`name`, point climatique, `top`/`filler` par nom de bloc). Poids d'octaves, minerais, features : ajoutés quand une étape les utilise.
- Schéma de spline à la Minecraft (`{coordinate, points}`) : l'imbrication (étape C2) élargira `y` en « nombre ou spline » sans casser les fichiers existants.
- Validation qui collecte toutes les erreurs : périodes finies > 0, octaves, gains et lacunarités finis, sels et noms de biome uniques et valides, splines non vides à x strictement croissant, rugosité ≥ 0, table de biomes non vide (256 au plus), blocs connus du registre. `new` refuse aussi un terrain qui sortirait de la hauteur du monde.
- **Amendment (2026-12-08, step C3, ADR 0020)**: the terrain values still in code moved into the file, so the field list above gains four fields: `default_block` (solid terrain below the surface layers, by block name), `shore_block` (top and filler of columns whose top block is at most `sea_level + 1`, by name), `surface_depth` (biome `top` plus `surface_depth - 1` blocks of `filler`, 1 to `MAX_SURFACE_DEPTH` = 32) and `bedrock` (`Option` of `block` by name, `max_layers` 1 to `MAX_BEDROCK_LAYERS` = 32, and the `salt` name hashed into the seed to pick each column's count; `None` = no floor, the floor is then `default_block`). The validation checks these bounds, that the blocks are known to the registry and that the bedrock salt differs from every noise salt. The goldens did not move (the frozen copy received the values the code used to hard-code). Reference: `WorldgenSettings` in `crates/game_content/src/worldgen.rs`.
- **Versionnage** : `version` s'incrémente à chaque changement du fichier qui change les chunks générés. Un chunk persisté n'est jamais régénéré ; la version sera enregistrée avec le monde quand la persistance du monde existera. Les goldens tournent sur une **copie gelée** (`crates/game_worldgen/tests/data/worldgen.ron`) : régler le fichier livré ne les bouge pas, un changement voulu de génération met à jour la copie et les goldens ensemble, en revue humaine.

> Résumé : dans le contexte d'un serveur autoritaire qui doit générer un grand monde voxel sur plusieurs threads, face au risque d'un monde non reproductible ou dépendant de l'ordre de génération, nous choisissons un crate pur `game_worldgen`, sur `fastnoise-lite` derrière une façade, avec un pipeline climat → splines → densité, des features tirées et des hashes de chunks figés en golden, pour obtenir un générateur testable, parallélisable et ouvert aux packs par les données, en acceptant de ne pas exposer tout de suite le graphe de densité.

### Conséquences

- Positif : génération parallèle sans verrou ni dépendance à l'ordre ; tests unitaires et goldens sans App Bevy.
- Positif : les chunks uniformes, majoritaires, ne coûtent presque rien ; le serveur peut régénérer un chunk intact au lieu de le stocker (décision de persistance à venir).
- Négatif : un crate de plus ; la dérive flottante entre plateformes reste possible et n'est détectée que par les goldens.
- Négatif : `fastnoise-lite` n'a pas de release depuis 2024-03 (l'API d'un bruit évolue peu).
- Code et agents : ligne `game_worldgen` dans la carte de `AGENTS.md` et dans `docs/ARCHITECTURE.md` ; `FORBIDDEN_DEPS` de `crates/xtask` étendu par la PR de création du crate ; un `crates/game_worldgen/AGENTS.md` à écrire avec le crate (règles flottantes, splitmix64, sels par nom) ; termes ajoutés à `docs/GLOSSARY.md` (densité, splines, climat, feature tirée, sortie anticipée).

### Confirmation

- `cargo xtask deps-check` : pas de Bevy dans `game_worldgen`, pas de `game_worldgen` dans `game_client`.
- Goldens insta des hashes de chunks sur une liste fixe de positions (surface, profondeur, bordures, coordonnées négatives), acceptés par un humain (INV-15), exécutés sous Linux **et** Windows en CI.
- Test d'ordre-indépendance : un chunk généré seul = le même chunk généré après ses voisins dans un ordre mélangé, octet pour octet.
- Continuité de la hauteur à travers une frontière de biome ; équivalence du treillis grossier au calcul plein dans une tolérance.
- Bench divan : la cible de 1 à 5 ms par chunk non uniforme sur un cœur est **une hypothèse** à confronter à la mesure. À remettre en cause (bruit SIMD, `fastnoise2`) si la génération domine le CPU serveur.

## Avantages et inconvénients des options

### 2. Module de `game_server`
- Pour : pas de crate de plus.
- Contre : tests liés au binaire, tentation d'utiliser l'ECS ou l'I/O, impossible à réutiliser (outil de prévisualisation, bench isolé).

### 3. Module de `game_voxel`
- Pour : proche de `ChunkStorage`.
- Contre : alourdit le crate le plus bas de la pile avec le bruit et la lecture du contenu ; `game_voxel` ne dépend pas de `game_content`.

### b. `noise-functions` / c. `fastnoise2`
- Pour : SIMD.
- Contre : nightly (incompatible avec la toolchain stable épinglée) / CMake et C++17 dans le build, binding jeune.

### ii. Graphe de densité public
- Pour : puissance maximale pour les packs.
- Contre : le format de Minecraft a beaucoup bougé en 2025-2026 (`shifted_noise`, `cache_2d`, `flat_cache` supprimés, `y_clamped_gradient` renommé) : c'est le coût d'un DSL public.

## Points à confirmer et références

- **CI Windows** : la CI actuelle ne tourne que sous `ubuntu-latest`. Ajouter un job Windows pour les goldens touche `.github/workflows/`, ce qui demande l'accord explicite de l'utilisateur.
- **Non vérifié** : `fastnoise-lite` produit la même sortie sur x86_64 et aarch64 ; Rust ne contracte pas `a*b+c` en FMA. Les goldens multi-OS trancheront.
- Feature `f64` de `fastnoise-lite` (exige d'activer `std` explicitement) : utile si la précision `f32` près de |x| = 32 768 (environ 1/256 de bloc) gêne ; sinon décaler les coordonnées.
- Taille du cache LRU de `ColumnData`, rayon maximal des features : à mesurer.
- Sources (consultées le 2026-12-07) : crates.io (`fastnoise-lite`, `noise-functions`, `fastnoise2`) ; docs.rs `fastnoise_lite` ; doc Rust `f32` ; minecraft.wiki *World generation*, *Density function*, *Feature*, *Noise router* ; Luanti `doc/lua_api.md`.
