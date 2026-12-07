---
status: Proposé
date: 2026-12-07
decision-makers: <toi>
consulted: agent Claude (rapport `reports/Contenu modulaire et mods voxel.md`)
---

# ADR-0009 : Contenu piloté par les données, `BlockId` = id de la table nom→id du monde

> Direction approuvée par l'utilisateur le 2026-12-07. Statut laissé à « Proposé » : à passer en « Accepté » après relecture.

## Contexte et problème

Le jeu doit être moddable : blocs, puis objets, recettes et mobs doivent venir de fichiers, pas du code. Aujourd'hui, ce que « est » un bloc est éparpillé dans des placeholders : `BEDROCK = BlockId(u16::MAX)`, `is_breakable` et `is_placeable` dans `game_sim/src/edit.rs`, `is_solid` (« non-air ») dans `collision.rs`, `is_opaque` dans le mesher, `block_color` et `GRASS`/`DIRT`/`STONE`/`SAND = BlockId(1..4)` dans `game_client`. L'ADR 0005 écrit « `BlockId(u16)` : registre global » sans dire d'où viennent les ids ni comment ils survivent à l'ajout ou au retrait d'un pack. Il faut fixer cette sémantique avant d'écrire le premier monde sauvegardé, car elle fige le format disque.

## Facteurs de décision

- Stabilité du format disque : un chunk sauvegardé doit rester lisible quand des packs sont ajoutés, retirés ou remis.
- Vitesse : `game_sim` et le mesher testent un drapeau de bloc dans leurs boucles internes.
- Aucune perte de contenu quand un pack disparaît.
- Déterminisme (INV-05) : même ensemble de packs, mêmes ids.
- Simplicité pour un développeur solo : pas de remappage à maintenir si on peut l'éviter.

## Options envisagées

1. Ids globaux compilés (enum `#[repr(u8)]`, façon Veloren).
2. Noms dans la palette de chaque chunk (façon Minecraft) : change le format de chunk de l'ADR 0005.
3. Ids d'exécution éphémères + table nom→id par monde, palettes remappées au chargement (façon Luanti).
4. **Table nom→id par monde, en ajout seulement, dont l'id est directement le `BlockId` d'exécution.**

## Décision

Option retenue : **4**.

- **Trois identités par bloc.**
  - Le **nom namespacé** `namespace:path` (`core:stone`) : identité stable dans les fichiers de contenu et en base. Règle actuelle de `is_valid_name` (`game_voxel`) : deux parties non vides en `[a-z0-9_]`. Le namespace est l'id du pack (ADR 0011). Le `/` dans le chemin, proposé par le rapport, n'est pas accepté pour l'instant ; l'ajouter plus tard est compatible (la règle s'élargit).
  - L'**id du monde** : un `BlockId(u16)`, attribué une fois pour toutes dans une **table nom→id persistée par monde**.
  - Les **drapeaux** `BlockFlags(u8)` (`SOLID`, `OPAQUE`, `BREAKABLE`, `PLACEABLE`, `UNKNOWN`), en table plate indexée par `BlockId` : seuls lus par `game_sim` et le mesher.
    - Complété par l'ADR 0017 (2026-12-07) : drapeau `LIQUID` (bit 5), pour l'eau statique : non solide, non opaque, rendu translucide, traversé par la visée.
- **La table du monde est l'espace des `BlockId`.** Au démarrage, le serveur lit la table persistée, garde chaque id existant, ajoute les noms nouveaux **à la fin** dans un ordre déterministe (ordre de chargement des packs, puis tri par nom, jamais l'ordre d'une `HashMap`), et **ne réutilise jamais un id**. Aucune palette de chunk n'est remappée : le codec de l'ADR 0005 et ses goldens ne changent pas.
- **`BlockId::AIR = 0` est le seul id figé**, réservé à `core:air` (`AIR_NAME`). C'est la seule constante de bloc autorisée dans le code hors tests.
- **Types existants** (`crates/game_voxel/src/registry.rs`, étape A1) : `BlockDef { name, flags, color }` ; `BlockRegistry::new(defs)` donne `BlockId(i)` à `defs[i]` et refuse une liste vide, un premier bloc autre que `core:air`, un doublon, un nom invalide ou plus de 65 536 entrées (ids 0 à 65 535). Le registre est immuable après construction. `flags(id)` renvoie `BlockFlags::UNKNOWN_BLOCK` pour un id hors table ; `name(id)`, `color(id)` et `id_of(name)` renvoient `Option`. Le chargeur (ADR 0010) construit `defs` **dans l'ordre de la table du monde**, si bien que les ids du registre sont ceux de la table.
- **Substitut « bloc inconnu ».** Un nom de la table dont le pack a disparu garde son id ; le chargeur lui donne une définition substitut : drapeaux `UNKNOWN_BLOCK` (solide, opaque, `UNKNOWN`, ni cassable ni plaçable), couleur magenta, **même nom**. Le joueur ne tombe pas à travers, le bloc d'origine n'est ni cassé ni dupliqué, et remettre le pack restaure le contenu sans migration (modèle `CONTENT_UNKNOWN` de Luanti).
- **Alias (plus tard, étape B2)** : `"ancien:nom" -> "nouveau:nom"` dans les données ; au démarrage, le nouveau nom reprend l'id de l'ancien. Pas implémenté tant qu'aucun renommage ne l'exige.
- **Format des fichiers : RON.** Toutes les structs de contenu portent `#[serde(deny_unknown_fields)]` (une faute de frappe est une erreur, pas une valeur par défaut) ; `#[serde(default)]` donne les valeurs d'un cube plein standard. Validation en deux passes : serde (syntaxe et types, avec ligne et colonne) puis une passe écrite à la main (noms, namespace, doublons, plafond, références croisées) qui **collecte toutes les erreurs** dans une erreur `thiserror`. Pas de variantes ni d'héritage `parent` au départ.
- **Le jeu de base est le pack `core`** (`content/core/pack.ron`, `blocks.ron`), chargé par exactement le même code que les mods.
- **Objets en base SQL : stockés par nom.** Une ligne d'objet stocke le nom de son type (`text`), jamais un id numérique. Les ids numériques ne servent que là où la taille compte : blobs de chunk et réseau.
- **Persistance de la table** (étape C1, skill `persistence-change`, relève de cet ADR) : `block_names(id integer PRIMARY KEY CHECK (id BETWEEN 0 AND 65535), name text UNIQUE NOT NULL)` (`integer` car `smallint` est signé et trop petit pour un `u16`) et `world_packs(pack_id, version, hash)`. Chargement et insertion des noms nouveaux dans une seule transaction, au démarrage, hors tick.
- **Pas de rechargement à chaud des données de gameplay** : il changerait les `BlockId` et la prédiction sous les pieds du client. Le hot reload Bevy reste réservé aux visuels du client, en dev.

> Résumé : dans le contexte d'un jeu voxel moddable dont les chunks sont déjà sauvegardés en ids numériques, face au risque de perdre ou de corrompre des blocs quand des packs changent, nous choisissons une table nom→id par monde, en ajout seulement, qui fournit directement les `BlockId`, plus un substitut « inconnu » qui garde le nom, pour obtenir un format de chunk inchangé et aucune perte de contenu, en acceptant un monde par processus serveur et un plafond de 65 536 ids sur toute la vie du monde.

### Conséquences

- Positif : codec de chunk, palettes et goldens de l'ADR 0005 inchangés ; aucun remappage au chargement ; retirer puis remettre un pack est sans perte.
- Positif : un test de drapeau coûte un accès indexé et un masque, comme un enum `#[repr(u8)]`.
- Négatif : un seul monde par processus serveur (deux mondes auraient deux tables).
- Négatif : 65 536 ids sur toute la vie du monde, air compris, puisqu'aucun id n'est réutilisé (estimation : largement suffisant pour ce projet ; à surveiller si des mods tiers arrivent en masse).
- **ADR 0005** : « `BlockId(u16)` : registre global » signifie désormais « id dans la table nom→id du monde (cet ADR) ». Note ajoutée dans l'ADR 0005.
- **ADR 0006** : le type d'un objet est stocké par nom. Note ajoutée dans l'ADR 0006.
- Code et agents :
  - les placeholders listés au contexte disparaissent (étapes A2, A3, A5) ; `game_sim` reçoit le registre en `Resource` et ne fait que le lire ; le mesher reçoit `&BlockRegistry` (snapshots insta éventuellement modifiés : revue humaine) ;
  - un `BlockId` venu du réseau ou d'un mod est validé par le registre (`name(id)` / `flags(id)`), jamais indexé directement (INV-03) ; un id inconnu donne une erreur typée ;
  - nouvel invariant INV-16 (contenu en données, ids jamais réutilisés) dans `docs/INVARIANTS.md` ; termes ajoutés dans `docs/GLOSSARY.md`.

### Confirmation

- Tests unitaires et proptest de `registry.rs` (air en 0, id hors table → `UNKNOWN_BLOCK`, aller-retour nom/id, refus des registres invalides) : en place.
- Proptest de l'attribution (étape C1) : les ids existants ne changent jamais, aucun id n'est réutilisé, `core:air` reste 0, même entrée ⇒ même table.
- Test serveur (étape C2) : retirer un pack garde les ids et produit des substituts ; le remettre restaure les blocs.
- Revue : aucune constante `BlockId(n)` hors `BlockId::AIR` en dehors des tests (contrôle mécanique à ajouter à `cargo xtask`).
- À remettre en cause si un serveur doit héberger plusieurs mondes dans un même processus, ou si la table approche 65 536 ids.

## Avantages et inconvénients des options

### 1. Ids globaux compilés
- Pour : le plus rapide et le plus simple, aucun fichier à charger.
- Contre : aucun mod possible sans recompiler ; tout ajout de bloc est un changement de code.

### 2. Noms dans la palette de chaque chunk
- Pour : chunks auto-descriptifs, aucune table globale.
- Contre : change le format de chunk et ses goldens (ADR 0005), chunks plus gros, résolution des noms à chaque chargement.

### 3. Ids éphémères + remappage au chargement
- Pour : modèle éprouvé (Luanti), plusieurs mondes par processus possibles.
- Contre : réécriture de chaque palette au chargement et à la sauvegarde ; deux espaces d'ids à ne jamais confondre.

### 4. Table du monde = espace des `BlockId`
- Pour : aucun remappage, format de chunk inchangé, contenu inconnu préservé gratuitement.
- Contre : un monde par processus, plafond de 65 536 ids sur toute la vie du monde.

## Points à confirmer et références

- Couleur exacte et rendu du substitut inconnu côté client (magenta proposé).
- Autoriser `/` dans le chemin des noms (`core:wood/oak`) : à trancher quand une famille de blocs le justifiera.
- Rapport `reports/Contenu modulaire et mods voxel.md` et notes `research_notes/Contenu modulaire et mods voxel/` ; minecraft.wiki (*Chunk format*, *Registry data*, *Data component format*) ; Luanti `lua_api.md`, `world_format.md`, `mapblock.cpp` ; Veloren `block.rs`.
- `ron` 0.12.3 : vérifié sur crates.io le 2026-12-07 (pas encore dans `[workspace.dependencies]`).
