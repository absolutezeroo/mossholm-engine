# Journal du protocole reseau

Une entree par incrément de `PROTOCOL_VERSION` (la plus recente en haut).
Format : `## v<N> — AAAA-MM-JJ` puis la liste des changements sur le fil et l'ADR associe si besoin.

Goldens du format (vérifiés par `cargo xtask protocol-check`) : un snapshot modifié ou supprimé, ou ajouté en même temps qu'une source du format, exige un incrément et une entrée ; un golden ajouté seul (couverture du format existant) exige une entrée ici. Dossiers : `crates/game_protocol/tests/snapshots` (messages) et `crates/game_net/tests/snapshots` (composants répliqués, input, ordre d'enregistrement lightyear).

## v8 — 2026-12-10

- `ChunkPayload::Encoded`: same layout (varint length, then the bytes), new content. The bytes are now `ChunkStorage::encode_compressed`, zstd level 1 over the `encode` bytes, decoded by `ChunkStorage::decode_compressed` (decompression bounded to `MAX_ENCODED_CHUNK_LEN`, 65 538 bytes, then the usual validation). `MAX_CHUNK_PAYLOAD_LEN` grows from 65 538 to 65 825 bytes, zstd's worst case for the largest encoded chunk; the length varint stays 3 bytes at most. `Uniform` is unchanged (never compressed).
- Why: generated surface chunks shrink from 8 344 to 430 bytes on average (ratio 19.4; lz4 gave 9.7). Measured by `cargo bench -p game_worldgen --bench chunk_codec`; ADR 0005, note of 2026-12-10. Chunk streaming was spending most of its time in fragmenting, encrypting and reassembling packets of uncompressed chunks.
- No new channel, registration or variant; goldens unchanged (the protocol golden's `Encoded` payload is opaque bytes, not a real compressed chunk).

## v7 — 2026-12-10

- `ClientIntent`: variant appended at the end, 2 `SetViewDistance { chunks: u8 }` (one raw byte: 2 bytes encoded). The client's requested view distance, the horizontal radius in chunks of the world streamed around its player. A request, never trusted: every byte decodes; the server clamps it to `VIEW_DISTANCE_MIN..=VIEW_DISTANCE_MAX` (2 to 32, new constants of `game_protocol`, counted when out of range), caps it at its streaming radius (dedicated: `streaming_radius`; integrated: the code ceiling 32 unless `streaming_radius` is set explicitly), applies at most one change per `view_distance_cooldown_ticks` (new server setting, default 15) per link, a later request replacing the pending one (counted). It names a radius around the server-validated position, never a chunk (INV-18 holds).
- `WorldToClient`: variant appended at the end, 4 `ViewDistance { chunks: u8 }` (2 bytes encoded): the radius the server now streams to this client, sent once per applied request after the `ChunkUnload`s a shrink causes. The client fits its fog to it (and to its own request until it arrives).
- No new channel nor registration: both ride `IntentChannel` and `WorldChannel`, already registered; the `game_net` goldens are unchanged.
- Semantics: ADR 0014, amendment of 2026-12-10 (view distance); the cylinder radius becomes per link, the half-height stays the server's.
- Golden: `tests/snapshots/edit_messages__golden_wire_format.snap` (two `SetViewDistance` lines, `02 0c` and `02 ff`, and one `ViewDistance` line, `04 08`, added). Pending human review.

## v6 — 2026-12-09

- `MoveInput`: field appended at the end, `fly_speed: i8`, the requested fly speed **level** relative to the base fly speed (0 = base, the `Default`; each step ≈ ×√2). One raw byte (postcard `i8`, two's complement): at most 5 bytes encoded instead of 4. Every value is valid: the simulation reads it only while flying, clamps it to its table (`game_sim::FLY_SPEED_MIN..=FLY_SPEED_MAX`, -4 to 6, ×0.25 to ×8) and caps it at the server-granted maximum. ADR 0026, amendment of 2026-12-09.
- `game_sim::MoveAbilities` (replicated, predicted): field appended at the end, `max_fly_speed: i8` (one raw byte, 2 bytes encoded in all), the fastest level the server grants (dedicated server: `max_fly_speed` in `server.ron`, default 2; integrated server host: 6). Registration order unchanged.
- Goldens: `tests/snapshots/move_input__golden_wire_format.snap` (every line gains the `fly_speed` byte and column, four level cases added), `game_net` `wire_format__golden_component_bytes.snap` (`MoveAbilities` lines gain a byte, two cases added; `MoveAction` lines gain a byte, one level case added). `wire_format__golden_registration_order.snap` unchanged. Pending human review.

## v5 — 2026-12-09

- `MoveInput.buttons`: bit 7 gets a meaning, `MoveInput::FLY` ("wants to fly", a held mode the client toggles locally); `ALL_BUTTONS` is now `0xFF`. Bytes unchanged (still at most 4), semantics changed: the simulation flies only if the player's `MoveAbilities.fly` allows it and otherwise clears the bit before use. While flying, `JUMP` moves up and `SNEAK` moves down instead of crouching; `SPRINT` speeds up the horizontal flight. ADR 0026.
- `game_net`: new replicated and predicted component `game_sim::MoveAbilities { fly: bool }` (postcard: one byte), registered **last** (component 3, after the `ClientIntent` registration): no existing id moves. Set by the server only (at player spawn, from `FlightPolicy`).
- `MoveState` bytes unchanged: `MoveState::flying()` reads `FLY` from `prev_buttons`, which keeps it only when it was allowed.
- Goldens: `tests/snapshots/move_input__golden_wire_format.snap` (one `FLY` case added), `game_net` `wire_format__golden_component_bytes.snap` (`MoveAbilities` and a `FLY` input added) and `wire_format__golden_registration_order.snap` (`MoveAbilities` appended). Pending human review (`.snap.new` files).

## v4 — 2026-12-08

- `ClientIntent`: variant appended at the end, 1 `ChunkAck { count: u16 }` (varint, at most 4 bytes encoded). Cumulative flow control of the server's in-flight chunk window over the ordered `World` channel: "I received `count` more `ChunkData`". Names no chunk (INV-18); the server frees at most the chunks in flight, counts the excess and caps the acks read per frame.
- No new channel nor registration: `ChunkAck` travels on `IntentChannel`, already registered (v3); the `game_net` registration golden is unchanged.
- Semantics unchanged from ADR 0014 (step S2): the server now sends only the interest cylinder, nearest first, within the window, and `ChunkUnload` past the hysteresis; `BlockChanged` only to clients holding the chunk; `EditResult::Rejected.actual` is also air when the editor was not sent the chunk.
- Golden: `tests/snapshots/edit_messages__golden_wire_format.snap` (two `ChunkAck` lines added). Pending human review.

## v3 — 2026-12-08

- Nouvel enum racine `ClientIntent` (client vers serveur, channel d'intentions fiable ordonné) : variante 0 `EditRequest { seq: u32, edit: Edit }`. Au plus 26 octets.
- `Edit` (désormais défini dans `game_protocol`, réutilisé tel quel par `game_sim::try_edit`) : variante 0 `Break { block: BlockPos }`, variante 1 `Place { against: BlockPos, face: Face, block: BlockId }`.
- `WorldToClient` : variantes ajoutées à la fin, 2 `BlockChanged { pos: BlockPos, block: BlockId, revision: ChunkRevision }`, 3 `EditAck { seq: u32, result: EditResult }`. Au plus 25 octets.
- `EditResult` : variante 0 `Accepted`, variante 1 `Rejected { pos: BlockPos, actual: BlockId }` (bloc réel du serveur, air s'il n'en a aucun).
- `game_net` : channel `IntentChannel` (`OrderedReliable`, client vers serveur, priorité 1,0) et message `ClientIntent` enregistrés **après** l'input (channel 7, message 6) : aucun identifiant existant ne bouge. `ChunkData` porte maintenant la révision courante du chunk (0 tant qu'il n'est pas modifié).
- Goldens : `tests/snapshots/edit_messages__golden_wire_format.snap` (nouveau), `game_net` `wire_format__golden_registration_order.snap` (modifié). En attente de revue humaine.
- Sémantique : ADR 0014 (éditions acquittées par `seq`, révision par chunk, channel `World` unique) et ADR 0003 amendé (channel d'intentions).

## v2 — 2026-12-07

- Ajout de l'enum racine `WorldToClient` (serveur vers client, futur canal `World` fiable ordonné) : variante 0 `ChunkData { pos: ChunkPos, revision: ChunkRevision, payload: ChunkPayload }`, variante 1 `ChunkUnload { pos: ChunkPos }` (idempotent).
- `ChunkPayload` : variante 0 `Uniform(BlockId)` (varint `u16`), variante 1 `Encoded(EncodedChunk)` = longueur varint + octets bruts de `ChunkStorage::encode` (`CHUNK_FORMAT_VERSION` 1, non compressés), au plus `MAX_CHUNK_PAYLOAD_LEN` = 65 538 octets, refusé au décodage avant allocation au-delà.
- Types de `game_voxel` désormais sérialisables : `ChunkPos`/`BlockPos`/`SubBlockPos` (3 × `i32` zigzag varint, ordre x, y, z), `BlockId` (`u16` varint), `ChunkRevision` (`u32` varint), `Face` (index de variante, ordre NegX, PosX, NegY, PosY, NegZ, PosZ).
- Étape N3 (`game_net`, sans incrément : aucun build réseau n'existait avant) : premier enregistrement lightyear 0.31.0, dans cet ordre : channel `WorldChannel` (`OrderedReliable`, serveur vers client, priorité 0,5), message `WorldToClient`, composants répliqués et prédits `SimPos`, `SimVel`, `MoveState` (serde de `game_sim`), input `MoveAction` (= octets de `MoveInput`, `serde(transparent)`) via `InputPlugin`. netcode `protocol_id` = `0x564F584D << 32 | PROTOCOL_VERSION`. Désormais, changer ces composants ou cet ordre est un changement de format (incrément).
- Goldens de `game_net` (`tests/wire_format.rs`) ajoutés ensuite, sans incrément : ils figent la v2 telle quelle.
- Sémantique : rapport « Serveur réseau et génération procédurale » ; ADR 0014 (streaming poussé par le serveur) et ADR 0003 amendé ; serde sur `game_voxel` : ADR 0004.

## v1 — 2026-12-07

- Ajout de `MoveInput { yaw: u16, buttons: u8 }` : input de mouvement d'un tick (client vers serveur). `yaw` couvre un tour complet sur 16 bits ; `buttons` : bit 0 avant, 1 arrière, 2 gauche, 3 droite, 4 saut (maintenu), 5 sprint, 6 accroupi, bit 7 inutilisé. Toute combinaison est valide ; au plus 4 octets encodés. Pas encore enregistré dans `game_net`. Sémantique : ADR 0008 ; entiers sans flottant : ADR 0007.

## v0 — 2026-12-07

- Version initiale (aucun message defini).
