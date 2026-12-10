---
status: Proposé
date: 2026-12-07
decision-makers: <toi>
---

# ADR-0006 : SQLite (un fichier par monde, amendement du 2026-12-08), transactions pour les objets, write-behind pour le reste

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
- *Le choix de PostgreSQL est remplacé par SQLite : voir l'amendement du 2026-12-08 ci-dessous. Le reste de la décision tient.*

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

**Amendment (2026-12-08, English): ADR 0024** replaces the item part of this decision with an ordered item journal (ECS authoritative, one transaction per tick by a single writer, chunk edits that grant items in the same transaction). The "update the ECS only after commit" rule no longer applies to items.

## Amendement du 2026-12-08 : SQLite partout pour l'instant, un fichier par monde

> Décision de l'utilisateur le 2026-12-08 : **SQLite partout pour l'instant** (un fichier par monde ; solo, LAN et petits serveurs dédiés partagent le code) ; PostgreSQL sera réévalué par un nouvel ADR si un serveur MMO à grande échelle l'exige. Statut toujours « Proposé ».

Contexte : le serveur intégré (ADR 0018) tourne chez le joueur, où un PostgreSQL dans Docker n'a pas sa place. Garder deux moteurs (SQLite en solo, PostgreSQL en dédié) doublerait les migrations, les tests et les différences de SQL ; un seul moteur pour tous les modes garde un seul code.

Décision :
- **Moteur : SQLite**, un fichier par monde (par exemple `<dossier du monde>/world.sqlite` *(prévu)*), à côté du fichier de la carte globale (ADR 0016). Le même code sert le solo, le LAN et le serveur dédié. Il n'y a plus de serveur de base à installer en dev.
- **Bibliothèque** : `sqlx` avec la feature `sqlite` est recommandé, parce qu'il garde l'outillage déjà prévu par cet ADR (migrations `sqlx migrate`, requêtes vérifiées à la compilation et cache `.sqlx`, `#[sqlx::test]`, API async adaptée à la façade par channels) et qu'un retour à PostgreSQL resterait proche. Alternative : `rusqlite` (synchrone, utilisé par Veloren avec `refinery`), sur un thread dédié. À confirmer. **Vérifier sur crates.io** la version de `sqlx` (0.8 dans `Cargo.toml`, marquée « VERIFY »), ses features (`sqlite`, bibliothèque C de SQLite embarquée et compilée ou non) et le support de `#[sqlx::test]` sous SQLite : rien de cela n'a été vérifié par la veille, qui ne couvrait pas SQLite.
- **Transactions (INV-08) inchangées** : un transfert d'objet ou de monnaie reste **une seule** transaction (vérifications, écriture et audit `item_events`). SQLite n'a pas de `SELECT … FOR UPDATE` ni de verrou de ligne : une transaction d'écriture prend le verrou d'écriture de toute la base. On ouvre donc les transactions d'écriture en `BEGIN IMMEDIATE` (verrou pris dès le début, pas d'échec de mise à niveau en cours de route), ou, plus simple, toutes les écritures passent par **une seule connexion d'écriture** possédée par la tâche de persistance, les lectures par un petit pool. Les écritures sont alors sérialisées par construction. Support de `BEGIN IMMEDIATE` par l'API de transaction de `sqlx` : **non vérifié**.
- **Réglages** : journal WAL (lectures pendant une écriture), `busy_timeout` explicite, clés étrangères activées par connexion (`PRAGMA foreign_keys`). Niveau de `synchronous` (durabilité de la dernière transaction en cas de coupure de courant) à choisir en connaissance de cause pour l'économie ; valeurs **non vérifiées**, à fixer avec la première migration.
- **Rien de bloquant dans le tick (INV-09) inchangé** : un appel SQLite est une I/O disque bloquante, même derrière une API async. Il ne se fait jamais dans un système du tick : le serveur envoie ses demandes par channel à la tâche de persistance (tokio ou thread dédié) et relève les réponses sans attendre. La sauvegarde du serveur intégré à la pause et à la sortie (ADR 0018) suit la même règle.
- **SQL** : rester sur du SQL simple et portable quand cela ne coûte rien (types `integer`, `text`, `blob`, contraintes `CHECK`), sans couche d'abstraction sur deux moteurs (aucun second moteur n'existe). La table `block_names` de l'ADR 0009 s'écrit telle quelle en SQLite.
- **Limites acceptées** : un seul écrivain à la fois et un seul processus serveur par fichier, ce qui s'accorde avec « un monde par processus serveur » (ADR 0009). Pas de répartition d'un monde sur plusieurs processus tant que ce choix tient.
- **Réévaluation** : un nouvel ADR reconsidérera PostgreSQL si un serveur doit répartir un monde sur plusieurs processus, ou si la latence des écritures (p95 mesurée par la tâche de persistance) ou la contention du verrou d'écriture dépasse un seuil à fixer.

Conséquences :
- Positif : zéro installation pour le joueur et pour le développeur ; un monde se copie ou se sauvegarde en copiant un fichier (serveur arrêté, ou par une copie en ligne de SQLite, à vérifier).
- Négatif : écritures sérialisées ; migration coûteuse si PostgreSQL revient un jour.
- Code et agents : `crates/game_persistence/Cargo.toml` (feature `sqlite`) et `[workspace.dependencies]` par la première PR de persistance ; la skill `persistence-change` (qui parle de verrous de ligne) est à mettre à jour par cette même PR ; `docs/ARCHITECTURE.md` mis à jour avec cet amendement.

Confirmation : les tests de la décision initiale tiennent (« deux échanges concurrents sur le même objet : exactement un succès », « crash simulé entre deux étapes : aucune modification partielle »), exécutés sur SQLite ; test d'un fichier de monde créé, migré, rouvert.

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

- ~~**Postgres ou SQLite pour démarrer ?** À décider par l'utilisateur.~~ Tranché le 2026-12-08 : SQLite (amendement ci-dessus).
- Version de `sqlx` (0.8 dans `Cargo.toml`) **non vérifiée** par la veille : contrôler sur crates.io.
- Conteneur des chunks : fichiers de régions ou table SQL ? Proposition : table SQL au début, fichiers de régions si le volume l'exige.
- Notes de veille `mmorpg_architecture.md` (Veloren, format de régions Minecraft, BitCraft/SpacetimeDB).

## Amendment (2026-12-10): chunks in the world database, every explored chunk saved

Accepted by the owner on 2026-12-10, from `reports/Persistence.md` (research notes in `research_notes/Persistence/`).

- **Chunk container: a table in the world's SQLite file**, not region files, now and later: INV-24 needs a chunk edit and its item operation in one transaction, which only a single store gives. Rows keyed by the packed `ChunkPos` (`INTEGER PRIMARY KEY`), with `format` (chunk codec version), `codec` (compression, zstd level to fix by bench), `raw_len`, `revision` and the blob of `encode()`'s bytes; decompression is bounded before `decode`.
- **Every chunk once sent to a player is saved** (compressed), not only modified chunks: the generator uses floats and a noise library, so an unmodified chunk could regenerate differently after a code change or on another OS; saved worlds stay independent of later generator versions (only new land changes). The disk cost is measured in step S4b.
- sqlx is **0.9.1** (verified 2026-11-18, MIT/Apache, MSRV 1.94), feature `sqlite-bundled`; one writer connection (`BEGIN IMMEDIATE`) and a read-only pool on one dedicated thread with a current-thread tokio runtime; the tick talks to it only through bounded channels (INV-09). PRAGMAs: WAL, `synchronous=NORMAL` by default (`FULL` as a server setting), passive checkpoint every ~10 s, `foreign_keys=ON`, `busy_timeout` 5 s. The bundled SQLite must be newer than 3.51.2.
- World folder: `world.ron` (written once at creation, step C2), `world.sqlite`, `world.lock` (`File::try_lock`), `backups/` made with `VACUUM INTO` (never a file copy of the live database).
- These close the open points above on the chunk container and the sqlx version.
