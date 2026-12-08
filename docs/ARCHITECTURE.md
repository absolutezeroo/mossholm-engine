# Architecture

Ce document décrit le projet à grande échelle : on y trouve la carte du pays, pas l'atlas de chaque région. Il ne change que lorsque la structure change, ce qui devrait arriver une ou deux fois par an.
Les types sont cités **par leur nom**, sans lien : utilise la recherche de symbole (rust-analyzer, `grep`).
Les noms marqués *(prévu)* n'existent pas encore. Ce sont les noms à utiliser quand on les crée.

## Vue d'ensemble

Un MMORPG voxel au style cartoon. Le monde est une grille de blocs découpée en chunks de 32³. Il est édité par les joueurs et simulé par **un serveur autoritaire**.

```
                 inputs (non fiable, numérotés par tick)
   ┌──────────┐  intentions (fiable : casser bloc, utiliser objet)   ┌──────────────┐
   │  client  │ ───────────────────────────────────────────────────▶ │   serveur    │
   │ (Bevy)   │                                                      │ (Bevy        │
   │          │ ◀─────────────────────────────────────────────────── │  headless)   │
   └──────────┘  état répliqué (deltas, AOI), chunks poussés et      └──────┬───────┘
     prédit le joueur local,  éditions (channel `World`, ADR 0014)          │ tâches
     interpole les autres                                                    ▼
                                                              AsyncComputeTaskPool :
                                                              worldgen, compression ;
                                                              tokio : DB
```

Le cycle d'un tick serveur (30 Hz proposé, ADR 0002) :

1. Drainer les messages reçus. Chaque intention est validée ; un rejet est compté.
2. Appliquer les inputs du tick N.
3. Exécuter `SimPlugin` en `FixedUpdate`.
4. Exécuter la logique serveur uniquement (loot, économie).
5. Calculer l'AOI de chaque client.
6. Répliquer les changements visibles et pousser les chunks dans la limite du budget de bande passante.
7. Envoyer les écritures persistantes par channel aux tâches async, sans jamais attendre.

Côté client, `game_sim` tourne sur les mêmes ticks pour **prédire** le joueur local. À la réception de l'état serveur, le client réconcilie en rejouant les inputs non acquittés. Les autres entités sont **interpolées** dans le passé.

## Carte du code

Le workspace est plat, avec un manifeste virtuel ; chaque dossier `crates/<nom>` porte le nom de son crate (ADR 0001). Les dépendances ne vont que dans un sens, vérifié par `cargo xtask deps-check` :

```
game_voxel ◀── game_protocol ◀── game_sim ◀── game_net ◀── game_server, game_client
     ▲               ▲                                          │
     └──────── game_persistence ◀───────────────────────────────┘ (serveur seulement)

game_voxel ◀── game_content ◀── game_sim, game_server, game_client      (ADR 0010)
game_voxel, game_content ◀── game_worldgen ◀── game_server (seulement)  (ADR 0015)
game_client, game_server ◀── game (the only crate that depends on both)  (ADR 0018)
```

### `crates/game_voxel`
Données voxel pures, sans Bevy.
- Coordonnées : `BlockPos`, `ChunkPos`, `LocalPos`. Blocs : `BlockId`.
- Registre de blocs (ADR 0009) : `BlockRegistry` (tables plates indexées par `BlockId`), `BlockDef`, `BlockFlags` (dont `LIQUID` *(prévu, ADR 0017)* pour l'eau statique), `AIR_NAME` (`core:air` = `BlockId::AIR`).
- Stockage : `ChunkStorage` (Uniform / Paletted / Direct) et `ChunkRevision` *(prévu, ADR 0005 et 0014)*.
- Meshing : `mesh_chunk` *(prévu)* prend un `PaddedChunk` 34³ et produit des quads par direction, avec l'AO.
- Format : ADR 0005.

### `crates/game_protocol`
Format sur le fil, sans Bevy ni I/O.
- `ChunkData` portera les ids de biome de sa colonne (`BiomeId` *(prévu)*, plan 32 × 32 à palette, ADR 0019).
- `PROTOCOL_VERSION`, `MoveInput` (input de mouvement d'un tick : `yaw: u16`, `buttons: u8`), `ClientMessage` / `ServerMessage` *(prévu)*, `DecodeError` *(prévu)*.
- Positions sur le fil : les `i32` en 1/4096 de bloc de la simulation, transmis tels quels (ADR 0007). Identifiants réseau : `NetEntityId`, `PlayerId`, `ItemId` *(prévus)*.
- Historique : `PROTOCOL_CHANGELOG.md`.

### `crates/game_content` (ADR 0010)
Logique pure du contenu, sans Bevy ni I/O ; dépend de `game_voxel` seulement.
- Parsing RON des manifestes `pack.ron` et des définitions, validation qui collecte toutes les erreurs (ADR 0009, 0011).
- Ordre de chargement des packs, attribution des ids `assign_ids` *(prévu)*, construction des `BlockDef` (substituts inconnus compris), `content_hash` *(prévu, ADR 0012)*.
- `worldgen.ron` → `WorldgenSettings` (`load_worldgen`) : données simples (bruits, splines, densité, biomes), validées contre le registre ; `game_worldgen` en fait un générateur.
- Les binaires lisent les fichiers et lui passent des `&str`.
- Teinte des biomes (ADR 0019) : champs `tint` / `tint_faces` des blocs, table de couleurs par biome `tints.ron` *(prévus)*, transmise au client dans l'instantané du registre.

### `crates/game_worldgen` (ADR 0015, 0016)
Génération du monde, pure et seedée, sans Bevy ni I/O ; dépend de `game_voxel` et de `game_content`. Seul `game_server` l'utilise : le client ne régénère jamais rien.
- `WorldGenerator::new(seed, &WorldgenSettings, &BlockRegistry)` puis `generate_chunk(ChunkPos) -> ChunkStorage` et `column(x, z)` : même seed + mêmes réglages (`content/core/worldgen.ron`) + même registre (+ même carte globale, ADR 0016) = mêmes octets, quel que soit l'ordre de génération.
- Carte globale grossière (ADR 0016) : `GlobalMap::compute` *(prévu)*, code pur du crate. Grille d'un nœud pour 64 blocs sur tout le monde, hauteurs entières, priority-flood, récepteurs D8, accumulation de flux. Chaque chunk la lit en lecture seule (`Arc<GlobalMap>`) pour les rivières, les lacs et les grands lieux ; le crate ne la lit ni ne l'écrit sur disque.
- Climat 2D par colonne → splines → densité 3D en bande de surface (treillis 4×8×4), `ColumnData` partagée par `Arc` (cache borné), sortie anticipée `Uniform`, features tirées par cellules hashées (splitmix64, sels par nom).
- Bruit : `fastnoise-lite` derrière une façade interne. Réglages et biomes dans `worldgen.ron` du pack `core`.
- Goldens des hashes de chunks (`tests/generate.rs`), calculés sur une copie gelée des réglages (`tests/data/worldgen.ron`).
- Outil de carte : `cargo run --release -p game_worldgen --example worldmap -- --help` (PNG par couche : biomes, altitude ombrée, climat, coupe verticale ; `image` en dépendance de dev seulement).

### `crates/game_sim`
Simulation déterministe partagée.
- Point d'entrée : `SimPlugin` *(prévu)*, qui ajoute les systèmes en `FixedUpdate`, groupés dans les ensembles `SimSet` *(prévu)*.
- Ressources : `Tick` (avec le réseau, recopié depuis `LocalTimeline` de lightyear par `game_net`, ADR 0002), `SimRng` *(prévu)*.
- Contrôleur du joueur (ADR 0008) : fonctions pures `move_aabb` (balayage AABB par axe, `collision.rs`) et `step_player` (`player.rs`, constantes par tick), table de sinus entière (`trig.rs`) ; composants `SimPos`, `PrevSimPos`, `SimVel`, `MoveState`, `PlayerInput` et systèmes en `SimSet::Movement` (`movement.rs`).
- Cœur du code commun client/serveur. Ne connaît ni le réseau ni le rendu.

### `crates/game_net`
Colle avec la bibliothèque réseau.
- `NetClientPlugin` / `NetServerPlugin` : plugins lightyear au pas `TICK_DURATION` puis le protocole (`protocol.rs`) : channel `WorldChannel` (`WorldToClient`), `SimPos`/`SimVel`/`MoveState` répliqués et prédits, input `MoveAction` (enveloppe de `MoveInput`), `authorize_controlled_targets`, `PROTOCOL_ID` pour netcode. Pré-jeu et intentions client *(prévus)* avec leurs messages.
- Recopie `LocalTimeline` → `game_sim::Tick` en `FixedFirst` (`tick.rs`) et `ActionState<MoveAction>` → `PlayerInput` en `FixedPreUpdate` (`input.rs`, ADR 0002). `replicated_player` : composants de réplication d'un joueur (`ControlledBy`), à poser par le serveur.
- Tests client + serveur en mémoire : `tests/client_server.rs`.
- `DEFAULT_SERVER_PORT` et `DEV_PRIVATE_KEY` (clé netcode de développement) : partagés par les deux binaires.
- C'est le seul crate qui définit le protocole lightyear (ou replicon, ADR 0003). Les binaires n'importent lightyear que pour le câblage : transport, netcode, observateurs de lien.

### `crates/game_persistence`
Base de données (ADR 0006) : SQLite, un fichier par monde, pour le solo, le LAN et le serveur dédié (amendement du 2026-12-08) ; écritures sérialisées par une connexion d'écriture.
- `migrations/` (sqlx), `PersistenceHandle` *(prévu)* : façade async appelée par channel.
- Opérations d'objets transactionnelles (`transfer_item` *(prévu)*), table d'audit `item_events`.
- Stockage des chunks modifiés : blobs zstd.

### `crates/game_server`
Binaire headless.
- Library + binary. `main.rs`: settings (`config.rs`, `VOXEL_*` variables, X1 barrier on the address), UDP socket + netcode server. `startup.rs`, shared with the integrated server of `game`: plugins without `LogPlugin` (`add_server_plugins`), `core` pack loading, world generation, `start_netcode` on any transport. The rest is testable in memory (`tests/connection.rs`).
- `ServerPlugin` : `NetServerPlugin`, `SimPlugin` sans `LocalTickPlugin`, cycle de vie client (`session.rs`) : `ReplicationSender` sur chaque nouveau lien, joueur créé et monde entier poussé sur `WorldChannel` à `Connected` (étape N4 ; après `Ready` à l'étape N7), joueur supprimé par lightyear à la déconnexion (`Lifetime::SessionBased`).
- `ServerWorld` (`world.rs`) : petit monde généré au démarrage, de façon synchrone, entouré d'une coquille d'air d'un chunk ; messages `ChunkData` construits une fois ; point d'apparition.
- À venir : validation des intentions, `RateLimiter` *(prévu)*, état de `Session` par lien (pré-jeu, ADR 0012).
- Streaming (ADR 0014) : cylindre d'intérêt avec hystérésis par client, état `queued` / `in_flight` / `sent`, fenêtre en vol réglée par `ChunkAck`, cache des chunks compressés par `(ChunkPos, ChunkRevision)` ; génération (`game_worldgen`) et compression dans `AsyncComputeTaskPool`, DB via tokio.
- Éditions : `EditRequest { seq }` validée, `EditAck`, `BlockChanged` diffusé aux clients qui ont le chunk.
- Contenu : découverte des packs de `content/`, table d'ids du monde, `BlockRegistry`, instantané du registre envoyé aux clients (ADR 0009, 0012).
- Carte globale (ADR 0016) : au démarrage, avant d'ouvrir le socket, charge la carte persistée du monde ou la calcule (`game_worldgen`) puis l'écrit ; refuse de démarrer si la clé (seed, réglages, version) diffère. Jamais envoyée en entier au client.
- Module `mods` *(prévu, ADR 0013)* : scripts Wasm des packs sur wasmtime, côté serveur seulement ; leurs commandes sont validées comme des intentions.

### `crates/game_client`
Bevy library and thin network binary. Always plays through the network stack, the integrated server of `game` included. Library: `build_app(registry)` (windowed app) and `ClientCorePlugin` (network, prediction, chunks, meshing; headless-testable). Binary: UDP client (`cargo run -p game_client --features dev`, after `cargo run -p game_server`), which retries the connection with a capped backoff until the first success:
- `net`: connection (`connection`: a `ServerConnection { auth, transport }` resource starts it, `Transport::Udp` or `Transport::InProcess(CrossbeamIo)`, then `spawn_client(auth, transport)`; `Authentication::Manual` with the dev key only under the `dev` feature, a per-session key in `game`), received chunks (`world_sync`: `WorldToClient` → checked and decoded → `VoxelWorld` → `MeshQueue`), replicated players (`players`: capsule, local player on `Add<Predicted>`).
- `player` : input échantillonné dans `MoveActionState` (set `WriteMoveInput`), caméra, visée, édition (locale seulement jusqu'à N6).
- `terrain` : meshing async et entités de mesh des chunks ; teinte des biomes *(prévue, ADR 0019)* : plan de biomes par colonne, fondu une fois par colonne en treillis de coins 33 × 33, multiplié dans `ATTRIBUTE_COLOR` ; `debug` : overlay F3 (dont l'état de connexion et le RTT).
- `ClientPlugin` *(prévu)* : input, prédiction et interpolation (via `game_net`), meshing async des chunks (seulement quand les 26 voisins sont là, résultats périmés jetés, ADR 0014), `ToonMaterial` *(prévu)* (`ExtendedMaterial<StandardMaterial, ToonExt>`), contours, UI.

### `crates/game`
The player's binary (`cargo run -p game`): the only crate that depends on both `game_client` and `game_server`. `src/integrated.rs`:
- Client `App` on the main thread (built first: it sets the task pools and holds the only `LogPlugin`); server `App` built **inside** its own thread named `server` (`App` is not `Send`), running the dedicated server's plugins at one frame per `TICK_DURATION`, linked to the client by `CrossbeamIo`. The client connects once the server thread reports its netcode server started (world generated); it exits with an error if the thread ends first. Window closed: stop flag, `AppExit` in the server app, `join()` from the client thread.
- Random netcode key per session (`try_generate_key`, never `DEV_PRIVATE_KEY`), kept in memory; `server_addr_check: false` while the server only has the crossbeam link. *(planned)* tokens handed by the host to LAN players.
- *(planned)* "Open to LAN": `ServerUdpIo` bound to the LAN address on the same server entity, multicast announce on `239.255.86.79:45860` with TTL 1; in solo, only the simulation pauses when no LAN player is connected.

### `crates/xtask`
Automatisation : `ci`, `check`, `deps-check`, `sync-skills`, `protocol-check`.

### Hors crates
- `docs/adr/` : les décisions et leur pourquoi.
- `content/` *(prévu)* : les packs de contenu, dont `content/core/` (jeu de base, ADR 0011).
- `wit/` *(prévu)* : le contrat WIT versionné entre le serveur et les mods (ADR 0013).
- `.agents/skills/` : procédures pour les agents IA (copie dans `.claude/skills/`).
- `fuzz/` *(prévu, hors workspace, nightly)* : cibles cargo-fuzz des décodeurs.

## Invariants d'architecture

Liste complète et moyens de vérification : `docs/INVARIANTS.md`. Les plus structurants, souvent formulés comme une **absence** :

- `game_sim` ne dépend **pas** du réseau, du rendu, de l'horloge murale ni de la DB.
- `game_server` ne dépend **pas** de `wgpu`/`bevy_render`. `game_client` ne dépend **pas** de `game_persistence` ni de `game_server` ; seul `game` dépend des deux (ADR 0018).
- `game_protocol`, `game_voxel` et `game_content` ne dépendent **pas** de Bevy ; `game_content` ne fait **pas** d'I/O.
- Le serveur n'envoie **jamais** de code au client ; le code de mod ne tourne **pas** dans `game_sim` ni côté client.
- Le client n'écrit **jamais** l'état autoritaire. Le serveur ne fait **jamais** confiance à une valeur fournie par le client sans validation.
- Aucun `bevy::Entity` ne sort du processus (réseau ou disque).
- Aucun appel bloquant dans un système exécuté pendant le tick.
- Le client ne nomme **jamais** un chunk : le serveur choisit ce qu'il envoie (INV-18). Aucune décompression sans plafond (INV-19).
- `game_worldgen` ne dépend **pas** de Bevy, et `game_client` ne dépend **pas** de `game_worldgen` : le client ne reçoit **jamais** la seed (INV-21).

## Préoccupations transverses

- **Erreurs** :
  - `thiserror` dans les bibliothèques, `anyhow` dans les binaires et `xtask` ;
  - les systèmes Bevy retournent `Result` ;
  - le serveur installe un gestionnaire d'erreurs qui journalise et compte, au lieu de planter.
- **Logs et métriques** :
  - `tracing` avec des champs structurés (`tick`, `player_id`, `chunk`) ;
  - les niveaux `trace`/`debug` sont retirés à la compilation en distribution ;
  - métriques serveur : durée du tick, octets par client, rejets par type.
- **Temps** :
  - la simulation ne connaît que `Tick` et le `dt` fixe ;
  - l'horloge murale ne sert qu'aux timers « réels » (enchères, réinitialisations), côté serveur.
- **Identifiants** : newtypes partout (`PlayerId`, `ItemId`, `ChunkPos`, `Tick`), pour qu'on ne puisse pas mélanger les espaces de coordonnées ou d'identifiants.
- **Tests** : pyramide décrite dans la skill `testing-strategy`.
  - unitaires et proptest dans les crates purs ;
  - App headless pour `game_sim` et le serveur ;
  - client et serveur dans le même processus, sur transport mémoire, pour les tests réseau ;
  - bots et netem pour la charge.
- **Configuration** : fichiers TOML chargés au démarrage, valeurs par défaut sûres. Secrets en variables d'environnement, jamais commités.
- **Montées de version** : Bevy sort une version majeure tous les 3 à 5 mois. Bevy et tout son écosystème montent ensemble, dans une PR dédiée (skill `bevy-upgrade`).
