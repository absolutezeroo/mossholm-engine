# Journal du protocole reseau

Une entree par incrément de `PROTOCOL_VERSION` (la plus recente en haut).
Format : `## v<N> — AAAA-MM-JJ` puis la liste des changements sur le fil et l'ADR associe si besoin.

Goldens du format (vérifiés par `cargo xtask protocol-check`) : un snapshot modifié ou supprimé, ou ajouté en même temps qu'une source du format, exige un incrément et une entrée ; un golden ajouté seul (couverture du format existant) exige une entrée ici. Dossiers : `crates/game_protocol/tests/snapshots` (messages) et `crates/game_net/tests/snapshots` (composants répliqués, input, ordre d'enregistrement lightyear).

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
