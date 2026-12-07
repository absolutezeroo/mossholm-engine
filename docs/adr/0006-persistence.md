---
status: Proposé
date: 2026-12-07
decision-makers: <toi>
---

# ADR-0006 : PostgreSQL via sqlx, transactions pour les objets, write-behind pour le reste

## Contexte et problème

Il faut persister les comptes, les personnages, les inventaires, la monnaie et les chunks modifiés, sans duplication d'objets (« dupes ») ni perte importante en cas de crash, et sans jamais bloquer le tick.

## Facteurs de décision

- Intégrité de l'économie : transactions, contraintes.
- Simplicité d'exploitation pour un dev solo (Windows en dev).
- Pas de blocage du tick.
- Possibilité d'évoluer vers plusieurs processus serveur.

## Options envisagées

1. **PostgreSQL via `sqlx`** (async, requêtes vérifiées à la compilation, migrations).
2. SQLite (via `sqlx` ou `rusqlite`) : c'est ce qu'utilise Veloren (rusqlite + refinery). Un seul fichier, zéro serveur.
3. SpacetimeDB : base et logique serveur fusionnées, réducteurs transactionnels (BitCraft). Modèle très différent, adéquation au volume de chunks et à la physique par tick à évaluer.
4. Stockage clé-valeur embarqué (redb, RocksDB) pour les chunks.

## Décision

Option retenue : **PostgreSQL via sqlx** pour les données relationnelles. **SQLite reste une alternative acceptable pour démarrer**, à trancher par l'utilisateur. sqlx supporte les deux, mais les différences de SQL (`FOR UPDATE`, types) rendent une migration ultérieure coûteuse. Mieux vaut choisir tôt.

- **Immédiatement, en transaction** : échanges, hôtel des ventes, courrier avec objets, craft qui consomme des objets rares, tout transfert de monnaie, tout ce qui traverse une frontière de propriété. Une seule transaction contient les verrous, les vérifications, l'écriture et une ligne d'audit `item_events`.
- **Write-behind** (toutes les 30 à 120 s, plus à la déconnexion ou au changement de zone) : position, stats, instantané d'inventaire.
- **Chunks** : chaque chunk modifié est marqué comme sale et écrit en arrière-plan, par intervalle et au déchargement (blob zstd au format de l'ADR 0005). Seuls les chunks modifiés sont stockés : le reste se régénère depuis la seed.
- **Non persisté** : PNJ et mobs (régénérés).
- Objets : `ItemId` unique (séquence ou UUID). Le **type** d'un objet est stocké par son nom namespacé (`text`, par exemple `core:stone`), jamais par un id numérique (précisé par l'ADR 0009, 2026-12-07). Les objets ne sont **pas** stockés dans les blobs de chunk (un objet au sol est une ligne SQL), pour éviter les dupes entre deux sauvegardes faites à des moments différents.
- Accès : `game_persistence` expose une façade async. Le serveur lui parle par channels (tâches tokio), jamais depuis un système du tick.

> Résumé : dans le contexte d'une économie de MMO gérée par un dev solo, face au risque de dupes et de blocage du tick, nous choisissons PostgreSQL et des transactions strictes pour les objets, plus du write-behind pour le reste, afin d'obtenir intégrité et fluidité, en acceptant un serveur de base de données à faire tourner (Docker en dev).

### Conséquences

- Migrations versionnées par `sqlx migrate`. Elles ne sont jamais modifiées une fois commitées (INV-12, hook `protect-files`).
- La CI compile avec `SQLX_OFFLINE=true` : le dossier `.sqlx/` est régénéré par `cargo sqlx prepare --workspace` à chaque changement de requête.
- Tests : `#[sqlx::test]` (base de test par test) et tests de concurrence obligatoires pour les opérations d'objets.
- Perte maximale en cas de crash : la fenêtre de write-behind (60 s visées) pour la position et les stats, zéro pour l'économie.

### Confirmation

- Test « deux échanges concurrents sur le même objet » : exactement un succès.
- Test « crash simulé entre deux étapes » : aucune modification partielle visible.
- Revue de chaque nouvelle opération d'objet (skill `persistence-change`).

## Avantages et inconvénients des options

### PostgreSQL
- Pour : transactions et verrous de ligne robustes, plusieurs processus serveur possibles, outillage riche.
- Contre : un serveur à installer (Docker) et à sauvegarder.

### SQLite
- Pour : zéro installation, utilisé par Veloren, parfait pour un prototype.
- Contre : un seul écrivain (`BEGIN IMMEDIATE`), pas de `FOR UPDATE`, ne passe pas à plusieurs processus.

### SpacetimeDB
- Pour : transactions et réplication intégrées.
- Contre : réécrit tout le modèle serveur, adéquation aux chunks et à la physique non prouvée.

## Points à confirmer et références

- **Postgres ou SQLite pour démarrer ?** À décider par l'utilisateur.
- Version de `sqlx` (0.8 dans `Cargo.toml`) **non vérifiée** par la veille : contrôler sur crates.io.
- Conteneur des chunks : fichiers de régions ou table SQL ? Proposition : table SQL au début, fichiers de régions si le volume l'exige.
- Notes de veille `mmorpg_architecture.md` (Veloren, format de régions Minecraft, BitCraft/SpacetimeDB).
