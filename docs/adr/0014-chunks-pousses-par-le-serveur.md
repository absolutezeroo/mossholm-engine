---
status: Proposé
date: 2026-12-07
decision-makers: <toi>
consulted: agent Claude (rapport `reports/Serveur réseau et génération procédurale.md`, notes `research_notes/Serveur réseau et génération procédurale/chunk_streaming.md` et `lightyear.md`)
---

# ADR-0014 : Chunks poussés par le serveur sur un channel `World` fiable ordonné, éditions acquittées par `seq` et vérifiées par révision

> Direction approuvée par l'utilisateur le 2026-12-07 : il a demandé le serveur, le réseau et la génération procédurale, et fait confiance à la recherche. Statut laissé à « Proposé » : à passer en « Accepté » après relecture.

## Contexte et problème

La boucle réseau (étapes N4 à N6 du plan, puis S1 à S5) oblige le serveur à envoyer le monde au client et à diffuser les éditions de blocs. Les ADR 0003 et 0005 n'en donnaient qu'une esquisse (« channel fiable séparé pour les chunks », « petits messages fiables qui portent la révision »). Il reste à décider qui choisit les chunks envoyés, dans quel ordre et à quel débit, comment une édition se place par rapport au chunk qu'elle touche, comment le client confirme ou annule ses éditions prédites, et comment le client maille sans bloquer. C'est un nouveau channel avec une sémantique nouvelle : un ADR est obligatoire (INV-06).

Les chunks ne sont **pas** des entités répliquées : passer par la réplication de bevy_replicon enverrait un composant de dizaines de Kio par chunk et contournerait le cache d'octets compressés de l'ADR 0005. Ils passent par nos messages (`game_protocol`) et par **notre** AOI ; lightyear ne fournit que la fiabilité, la fragmentation et la priorité.

## Facteurs de décision

- Autorité (INV-01, INV-02) : un client ne doit jamais pouvoir faire travailler le serveur sur un chunk de son choix.
- Travail et mémoire bornés côté serveur, tick jamais bloqué (INV-09).
- Ordre correct entre un chunk et les éditions qui le touchent, sans tampon compliqué côté client.
- Bande passante : la majorité des chunks d'un monde de 32 couches sont uniformes (air ou pierre).
- Simplicité pour un développeur solo : une seule file à raisonner, des règles testables par des fonctions pures.

## Options envisagées

1. **Poussée par le serveur, un seul channel `World` fiable ordonné** (données de chunk, déchargements, changements de bloc, accusés d'édition), fenêtre de chunks en vol réglée par un `ChunkAck` cumulatif.
2. Poussée par le serveur, deux channels (données de chunk d'un côté, éditions de l'autre, comme l'esquisse de l'ADR 0003), le client mettant en tampon les éditions arrivées avant leur chunk, selon la révision.
3. Tirage par le client (modèle Veloren : `TerrainChunkRequest`), le serveur vérifiant la distance puis jetant les demandes hors portée.
4. Chunks comme entités répliquées par lightyear/replicon.

## Décision

Option retenue : **1**.

**Qui choisit : le serveur, toujours.**
- Il n'existe **pas** de message `RequestChunk`. Les seules entrées client du streaming sont la position du joueur, déjà validée par la simulation, et `ChunkAck { count: u16 }`.
- Comme le channel est ordonné, un compteur cumulatif suffit : « j'ai reçu `count` chunks de plus ». Le serveur borne `count` au nombre de chunks réellement en vol, compte l'excédent (comme `m_excess_gotblocks` de Luanti) et limite le débit des accusés. L'accusé ne sert qu'au **contrôle de flux** : la retransmission relève de lightyear.

**Zone d'intérêt : un cylindre avec hystérésis.**
- Ensemble voulu : cylindre de rayon horizontal `R` et de demi-hauteur `H < R` (en chunks) autour du chunk du joueur, coupé aux bornes du monde (Y ∈ [−512, 512), soit 32 couches). Valeurs de départ proposées : `R = 8`, `H = 4`, environ 1 810 chunks contre 4 913 pour le cube équivalent (calcul de l'agent, non sourcé). À régler par la mesure.
- On charge dans le cylindre `(R, H)` et on décharge hors du cylindre `(R + 2, H + 2)`, pour qu'un joueur qui longe une bordure ne provoque pas d'allers-retours.
- L'ensemble voulu n'est recalculé **que lorsque le joueur change de chunk**.
- Ordre d'envoi : du plus proche au plus lointain par distance au carré ; les égalités se départagent par l'ordre de `ChunkPos`. L'ordre est donc déterministe et testable.
- Déchargement : message `ChunkUnload { pos }` explicite et idempotent (décharger un chunk absent n'est pas une erreur).
- État par client côté serveur : `queued` / `in_flight` / `sent`.

**Fenêtre en vol.** Le serveur n'envoie un nouveau chunk que si la fenêtre n'est pas pleine. Départ : fenêtre fixe à la Luanti (par exemple 32 chunks ou 256 Kio en vol, valeurs à mesurer). Le pilotage adaptatif à la Minecraft (débit demandé par le client) viendra seulement si les mesures le demandent.

**Chunks uniformes envoyés presque gratuitement.** Chez nous, un chunk absent signifie « inconnu » et le contrôleur y gèle le joueur (ADR 0008) : on doit donc envoyer aussi les chunks d'air. `ChunkStorage::Uniform(id)` part comme `ChunkPayload::Uniform(BlockId)` (position, révision, deux octets), **sans compression**. Les autres partent en `ChunkPayload::Encoded(..)`, borné (taille et codec : ADR 0005, amendement du 2026-12-07).

**Un seul channel `World`, serveur → client, `OrderedReliable`, priorité basse.** Il transporte `ChunkData { pos, revision, payload }`, `ChunkUnload { pos }`, `BlockChanged { pos, block, revision }` et `EditAck { seq, result }`, dans un enum dédié à ce couple (channel, sens). Le client ne voit donc jamais une édition avant son chunk. On accepte le blocage en tête de file : un accusé d'édition peut attendre derrière les chunks en vol ; la fenêtre borne ce délai et la priorité basse du channel laisse passer les mouvements devant. On ne séparera les channels que si une mesure montre une latence d'édition gênante (un nouvel ADR, alors).
  - Complété par l'ADR 0019 (2026-12-08) : `ChunkData` portera aussi le plan de biomes (ids 32 × 32 à palette) de sa colonne, pour la teinte côté client.

**Éditions : `seq` par joueur, révision par chunk.**
- Le client envoie `EditRequest { seq: u32, edit }` sur le channel d'intentions client (fiable ordonné, ADR 0003). `seq` est local au client et croissant.
- Le serveur valide (seau à jetons, `is_in_world`, chunk chargé, portée mesurée depuis l'œil **serveur** + 1 bloc, `try_edit` avec tous les joueurs, `BlockId` vérifié par le registre), applique, puis répond `EditAck { seq, result }`. En cas de refus, l'accusé porte le **bloc réel**, que le client remet en place.
- Chaque chunk porte une `ChunkRevision(u32)` (prévue par l'ADR 0005, type ajouté dans `game_voxel` à l'étape N2), incrémentée à chaque modification. Chaque `BlockChanged` porte la nouvelle révision.
- Le serveur n'envoie un `BlockChanged` qu'aux clients dont l'ensemble `sent` contient le chunk. Un chunk encore en file sera lu à sa dernière révision au moment de son envoi.
- Côté client, une révision reçue doit valoir `locale + 1`. Grâce au channel unique, un trou est un bug : il est journalisé et entraîne une déconnexion (le client se reconnecte et recharge proprement).
- La prédiction des éditions par le client (éditions en attente jusqu'à l'`EditAck`) vit **hors de `FixedMain`**, car le rollback de lightyear rejoue tout `FixedMain` (ADR 0002, amendement du 2026-12-07).

**Serveur : rien de lourd dans le tick.** Génération, encodage et compression tournent dans `AsyncComputeTaskPool` ; les `Task` sont relevées sans attente par `bevy::tasks::futures::check_ready`. Des plafonds par joueur et un plafond global de tâches empêchent un joueur rapide d'affamer les autres. Les octets compressés sont mis en cache par `(ChunkPos, ChunkRevision)` et partagés par `Arc<[u8]>` entre tous les destinataires. tokio reste réservé aux I/O de `game_persistence`. Tant que la persistance n'existe pas : un chunk de révision 0 se décharge après un délai de grâce (Luanti : 29 s), puisqu'on peut le régénérer ; un chunk modifié reste en mémoire.

**Client : maillage hors du thread principal.**
- The main thread copies the chunk and its 26 neighbours (27 chunks) into a `game_voxel::Neighbourhood`, then starts a meshing task that samples the 34³ padded chunk from it (`PaddedChunk::from_neighbourhood`), meshes it and builds the Bevy `Mesh`; the main thread only inserts the asset and spawns the entity, under a budget of N uploads per frame. A chunk known empty from its uniform storages (all air, buried opaque) gets no task and no neighbour wait. (Corrected 2026-12-09: sampling the 34³ blocks on the main thread cost up to ~190 ms a frame in dev builds, commit 283ca0b; the `Mesh` build and the empty-chunk shortcut moved off the main thread at step P1 of `reports/Rendering performance.md`. Amended 2026-12-09, step P3: `VoxelWorld` holds `Arc<ChunkStorage>`, so the 27 chunks are shared snapshots, not copies (an edit copies a chunk a task still holds, `Arc::make_mut`); the upload budget is main-thread time with a floor and a ceiling of uploads per frame, and both queues favour chunks in front of the camera.)
- Une tâche ne se lance que lorsque **les 26 voisins sont présents ou hors du monde** (sinon AO et faces de bordure fausses). La couronne extérieure de l'AOI sert donc de données sans jamais être maillée.
- Chaque tâche porte la révision de son chunk ; un résultat périmé, ou destiné à un chunk déchargé, est jeté.
- Le remaillage déclenché par une édition reste synchrone, sur au plus 8 chunks (`ChunkPos::chunks_to_remesh`), pour que le chunk et ses voisins changent dans la même frame. (Clarified 2026-12-09, step P1: these chunks are meshed in parallel in a `ComputeTaskPool` scope that the frame waits for, each reading its 27 chunks borrowed from the world, never 34³ `VoxelWorld::block` calls on the main thread.)

> Résumé : dans le contexte d'un serveur autoritaire qui diffuse un monde voxel éditable, face au risque qu'un client fasse travailler le serveur ou voie une édition avant son chunk, nous choisissons de pousser les chunks dans un cylindre d'intérêt avec hystérésis, sur un seul channel fiable ordonné réglé par une fenêtre et un accusé cumulatif, avec des éditions acquittées par `seq` et vérifiées par révision, pour obtenir un streaming borné, déterministe et sans tampon de réordonnancement, en acceptant un blocage en tête de file entre chunks et éditions.

### Conséquences

- Positif : aucun message client ne nomme un chunk ; le travail serveur dépend de la position validée, pas des demandes du client.
- Positif : le client n'a jamais à réordonner chunks et éditions ; la révision ne sert qu'à vérifier et à indexer le cache.
- Positif : les chunks uniformes, majoritaires, coûtent quelques octets.
- Négatif : blocage en tête de file sur le channel `World` (latence d'édition sous fort streaming), à mesurer.
- Négatif : état par client (`queued` / `in_flight` / `sent`) à maintenir côté serveur, et règles de fenêtre à tester.
- Code et agents :
  - nouveaux messages dans `game_protocol` (`WorldToClient`, `ChunkPayload`, `ChunkAck`, `EditRequest`, `EditAck`, `BlockChanged`), chacun avec `PROTOCOL_VERSION` + 1, entrée au changelog, golden, proptest et cible de fuzz (INV-06) ;
  - `ChunkRevision` : ajoutée dans `game_voxel` (étape N2) ;
  - nouvel invariant INV-18 (le client ne nomme jamais un chunk) dans `docs/INVARIANTS.md` ;
  - `crates/game_server/AGENTS.md` et `crates/game_net/AGENTS.md` mis à jour ;
  - termes ajoutés à `docs/GLOSSARY.md` (cylindre d'intérêt, hystérésis, fenêtre en vol, `ChunkAck`, `seq` d'édition, `EditAck`).

### Confirmation

- Fonctions pures testées par proptest (étape S1) : aucun chunk hors du monde ; pas d'allers-retours en longeant une bordure ; ordre déterministe.
- Étape S2 : la fenêtre n'est jamais dépassée ; un accusé excédentaire est ignoré et compté ; le flot d'accusés est limité.
- Étape N6 : un test de rejet par règle de validation d'édition ; édition acceptée vue par un second client ; refus ⇒ bloc restauré ; revue par le sous-agent `reviewer`.
- Étape S3 : App headless où le tick ne bloque pas pendant la génération ; cache invalidé par une édition ; plafonds respectés.
- Étape S5 : test pur de la règle « voisins prêts » ; contrôle visuel sans trou ni AO faux en bordure.
- À remettre en cause si la latence d'un `EditAck` sous streaming dépasse un seuil gênant (à fixer, par exemple 200 ms en p95 sur réseau local), ce qui justifierait un channel séparé pour les éditions.

## Avantages et inconvénients des options

### 2. Deux channels
- Pour : une édition ne patiente jamais derrière les chunks.
- Contre : une édition peut arriver avant son chunk ; le client doit mettre en tampon par révision, plus de code et plus de cas à tester, pour un gain non mesuré.

### 3. Tirage par le client
- Pour : le client règle lui-même son débit.
- Contre : le client nomme les chunks ; chaque demande doit être validée et limitée, et un client modifié peut viser le terrain lointain (Luanti ignore même le FOV de zoom déclaré par le client pour cette raison).

### 4. Chunks comme entités répliquées
- Pour : aucun protocole à écrire.
- Contre : composants de dizaines de Kio, pas de cache d'octets compressés partagé, pas de contrôle de l'ordre ni de la fenêtre.

## Points à confirmer et références

- Valeurs de `R`, `H`, de la fenêtre et du budget de téléversement : à mesurer (bots, `LinkConditionerConfig`).
- **Vérifié (étape S5)** : lâcher (*drop*) une `Task` de bevy_tasks l'annule (`impl Drop for Task` appelle `set_canceled` dans async-task 4.8.0, réexporté par bevy_tasks 0.20.1).
- Persister tous les chunks générés ou régénérer les chunks intacts : futur ADR de persistance (le crate `game_worldgen`, ADR 0015, rend la régénération possible).
- **Étape N6 (2026-12-08), écarts assumés** : `BlockChanged` part vers tous les clients connectés, puisque chacun reçoit encore tout le monde (l'ensemble `sent` arrive avec S1/S2). Un trou de révision côté client est journalisé et le chunk marqué périmé, **sans** déconnexion : lightyear 0.31.0 ne déconnecte pas fiablement un seul client (#1812), à reprendre avec S2 ou X1. Les intentions passent par `IntentChannel` (`ClientIntent`), les révisions vivent dans les `ChunkData` en cache du serveur, et une requête au-delà de 8 par frame est jetée sans réponse (le client la solde avec l'accusé suivant). Ligne de vue non vérifiée.
- **Step S2 (2026-12-08), deviations accepted**: the window counts chunks only (`streaming_window`, default 32, no byte bound yet). At most a window of `ChunkAck` is read per link and server frame (an honest ack covers at least one chunk sent in an earlier frame), the rest dropped and counted; an empty ack counts as excess. No disconnection past an excess threshold yet (#1812, X1). The world is still finite: a wanted chunk the server does not hold is skipped and forgotten until the player changes chunk (S3 adds the "generating" state). A refused edit's `EditAck.actual` is air when the editor does not hold the chunk. The cached `ChunkData` is cloned per recipient (no `Arc<[u8]>` before S3). `ChunkAck` rides the existing `IntentChannel` (protocol v4), no new channel.
- **Amendment (2026-12-08, step S2 security review): the window is a flow-control hint, a server-side byte budget is the real bound.** `ChunkAck` frees window slots on the client's word alone: a modified client can acknowledge what it never received and make the server queue chunks faster than the transport delivers them. Every `ChunkData` is therefore also gated by a per-link byte token bucket that depends on nothing the client says (`streaming_bytes_per_tick`, default 256 KiB per tick, ceiling 2 MiB; `streaming_burst_bytes`, default 2 MiB, ceiling 16 MiB; a chunk is never split, so a tick may overdraw by one message). What lightyear holds for a link thus grows at most at that rate, and stops at the interest cylinder. Excess plus dropped acks past `streaming_ack_abuse_threshold` (default 64; an honest client has none) log one `warn` and throttle the link to an eighth of its budget, without burst; disconnection waits for #1812 (X1). The throttle is a heuristic that only catches sloppy cheaters: a client that acknowledges exactly what is in flight, early, is not detectable this way, and only the budget is a guarantee. lightyear 0.31.0 does not expose the unacknowledged bytes of a reliable channel (`Transport::senders` and `ReliableSendState` are crate-private), so the budget cannot follow the real delivery yet.
- **Step S3 (2026-12-08), as implemented**: the world is generated on demand (`crates/game_server/src/world/`). Only the spawn area (`spawn_pregen_radius`, default 3, around the top of the generated column at the world origin) is generated synchronously at startup, and it is pinned. The chunks to generate come from the clients' own send queues (the interest cylinder around the validated position, INV-18), merged by distance to the nearest interested player; generation and encoding run in `AsyncComputeTaskPool`, finished tasks are picked up with `check_ready`; per-tick and in-flight caps (`generation_tasks_per_tick`, `generation_max_tasks`, `generation_results_per_tick`) are global rather than per player: the merge by distance already serves the nearest needs first, whoever they belong to. A queued chunk not generated yet blocks its client's queue (strictly nearest first) instead of being skipped. Unloading: an unmodified chunk outside every stream's retained cylinder for `chunk_unload_delay_ticks` (default 900, 30 s) is dropped; a modified chunk stays in memory until chunk persistence (ADR 0006). Since edits now reach an endless world, that memory is capped (security reviews of S3), with the existing `EditAck` refusal (no protocol change): each connection may modify at most `max_modified_chunks_per_client` new chunks (default 1,024; `EditRejection::ModifiedChunkQuota`, one `warn` per connection), so one client cannot use up the room of the others, and the server holds at most `max_modified_chunks` (default 4,096, code ceiling 16,384, about 128 KiB each at worst; `EditRejection::ModifiedChunksFull` for everyone, one `warn` per server as an operator alert). Edits inside chunks already modified, by anyone, keep working. The quota lives on the connection: a reconnecting player starts afresh (never blocked for good), so one player's simultaneous or successive connections (4 at the defaults) can still fill the global cap, never exceed it; a quota following the player (`PlayerId`) needs accounts. An unset quota follows a lowered global cap. Chunk persistence lifts the pinning and both caps. A panic of the generator is caught in its task and fails only that chunk. Deviations: the cache still holds one `ChunkData` per chunk, cloned per recipient (no `Arc<[u8]>`, no compression: step S4); a task is not cancelled when its chunk stops being wanted (it finishes, then the chunk is unloaded after the delay).
- Sources (consultées le 2026-12-07) : minecraft.wiki *Java Edition protocol/Packets* (Chunk Batch Received, Acknowledge Block Change, Unload Chunk, Set Center Chunk) ; Luanti `src/server/clientiface.cpp` et `builtin/settingtypes.txt` (50 blocs en vol par client, `m_excess_gotblocks`, 29 s) ; Veloren `server/src/sys/msg/terrain.rs`, `chunk_serialize.rs`, `chunk_send.rs` ; docs.rs `bevy_tasks::futures::check_ready` (0.20.1).
- **Amendment (2026-12-10): the client requests its view distance; the server caps it, rate limits it and answers with what it grants.** Owner's request (Minecraft's render distance, C5 line of `docs/specs/0020-configuration.md`). Protocol v7.
  - Messages: `ClientIntent::SetViewDistance { chunks: u8 }` on `IntentChannel`, `WorldToClient::ViewDistance { chunks: u8 }` on `World` (both appended at the end, no new channel). The request names a **radius** around the player's server-validated position, never a chunk: INV-18 holds, and the server's work stays bounded by its own cap.
  - A request, never trusted: every byte decodes; the server clamps it to `VIEW_DISTANCE_MIN..=VIEW_DISTANCE_MAX` (2 to 32: below 2 the client draws nothing, 32 is `MAX_STREAMING_RADIUS`), counting out-of-range values (`clamped_view_requests`; clamping rather than rejecting, because a larger value only means "as far as allowed" and the cap applies anyway), then caps it: effective radius = min(request, cap). A dedicated server's cap is `streaming_radius`, which is also the radius of a client that never asked (unchanged behaviour for old or minimal clients). The integrated server's cap is the code ceiling unless `streaming_radius` was set explicitly (any configuration origin but the code default), so the single player's setting is not held back by the dedicated default (Minecraft's single player); its default before the first request is still `streaming_radius`.
  - Rate limit: recording a request is constant work (the latest value replaces the pending one, each replaced request counted in `superseded_view_requests`); at most one is applied per `view_distance_cooldown_ticks` (new server setting, default 15 ticks = 0.5 s, ceiling 300) per link, and every applied request is answered. A flood costs one cylinder rebuild per cooldown, the cost of a chunk change.
  - Effect, per link only: the cylinder's radius changes (`ClientChunks::set_interest`, the half-height stays the server's `streaming_half_height`), recomputed around the same centre exactly like a chunk change: growing queues only the missing chunks, nearest first, within the unchanged window, byte budget and generation caps; shrinking drops the queued chunks outside and sends `ChunkUnload` for those outside the new retained cylinder (`R + 2`), before the `ViewDistance` answer on the same ordered channel. Generation and unloading follow each stream's own retained cylinder (`Retained` in `world.rs`), so they need no change.
  - Fog: the cap can be below the request, so the client fits its fog to the server's answer (and to its own request until it arrives): opaque at `(R − 2) × 32` blocks, where the drawn region (`Interest::drawn`) may end, starting at a fraction of it (`toon::fog::FogSettings`).
  - Tests: `streaming/stream.rs` (cap, clamp, rate limit, same radius, shrink), `client_state.rs` (`set_interest`), `tests/connection.rs` (`a_view_distance_request_is_capped_clamped_answered_and_streamed`, `view_distance_requests_are_rate_limited_and_the_latest_wins`), `game_client` `net/tests/streaming.rs` (`each_client_streams_its_own_view_distance`: two links, two chunk sets), `game` (`the_integrated_server_grants_the_requested_view_distance`), `config/tests.rs` (integrated cap).
- **Amendment (2026-12-09, step P2 of `reports/Rendering performance.md`): a dedicated generation pool, and stale generation cancelled.** Generation and encoding no longer run on Bevy's `AsyncComputeTaskPool`: that pool is process-wide, and in the `game` binary (ADR 0018) the client meshes on it, behind one FIFO without priority, so a mesh task waited behind up to `generation_max_tasks` queued generation tasks. The server owns its own `bevy::tasks::TaskPool` (`TaskPoolBuilder`, threads named `worldgen (i)`), built at the first task with `generation_threads` threads (server setting, ADR 0020; 0, the default, is a quarter of the logical cores, at least 1; ceiling 32), and joined when the server's world is dropped, after its tasks are cancelled. Compression (S4) and the database keep `AsyncComputeTaskPool` and tokio. The S3 deviation "a task is not cancelled when its chunk stops being wanted" is lifted: each tick, before starting tasks, the server drops the task of every chunk outside all streams' retained cylinders and not pinned, the same rule as unloading, so a task is cancelled exactly when its result would be due for unloading. A queued task never runs; a running one finishes its chunk and the result is discarded. The freed slots serve the chunks now wanted at once. The check is bounded: at most `generation_max_tasks` tasks against each stream, per tick.
- **Amendment (2026-12-10, stages 2 and 6 of `research_notes/Rendering performance/view_distance_scaling.md`): the send order is precomputed, and view-aware.** Status: Proposed, like the ADR.
  - Incremental queue (no semantic change): "the queue is rebuilt when the player changes chunk" becomes "the queue restarts from its first chunk". Each cylinder shape has one offset table sorted once and shared by every client (`streaming/order.rs`); a client's queue is that table walked from a cursor, skipping the chunks it holds. The order around any centre is the former `(d², ChunkPos)` sort, entry for entry (translation invariance, tested against the full sort for several radii and centres). A chunk crossing no longer sorts ~29,000 entries at view distance 32; for a move to an adjacent chunk only the part of the retained cylinder left behind is examined for unloads.
  - Send order: "nearest first by squared distance, ties by `ChunkPos`" becomes "by squared distance scaled by `(1 − b × max(0, cos θ))²`, θ the angle between the player's horizontal heading and the direction to the chunk, then squared distance, then `ChunkPos`", like the client's meshing order (`meshing::ViewPoint`). `b` is a new server setting, `streaming_view_bonus` (percent, 0 to 90, default 50; 0 restores the plain order). Integers only (Q16 trig tables of `game_sim`, `isqrt`): deterministic and testable. The heading is the yaw of the player's last applied `MoveInput` (no new message, no protocol change), quantized into 16 sectors with hysteresis, one shared table per sector; a sector change is applied at most once per `view_distance_cooldown_ticks`. Generation follows the same key. The same chunks are sent: the retained cylinder stays isotropic, nothing behind the player is unloaded or skipped, only sent later. The yaw comes from the client but only reorders its own cylinder (no new data, bounds or budgets: INV-18 holds); a client spinning its yaw costs one walk restart per cooldown.
  - Expected effect: no fewer chunks sent, but the visible part of the cylinder fills about twice as fast as the whole (estimate in the note, §5.1). The F4 free camera keeps the orbit camera's heading in the input, so the order follows the player, not the free camera.
