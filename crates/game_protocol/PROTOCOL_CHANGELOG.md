# Journal du protocole reseau

Une entree par incrément de `PROTOCOL_VERSION` (la plus recente en haut).
Format : `## v<N> — AAAA-MM-JJ` puis la liste des changements sur le fil et l'ADR associe si besoin.

## v2 — 2026-12-07

- Ajout de l'enum racine `WorldToClient` (serveur vers client, futur canal `World` fiable ordonné) : variante 0 `ChunkData { pos: ChunkPos, revision: ChunkRevision, payload: ChunkPayload }`, variante 1 `ChunkUnload { pos: ChunkPos }` (idempotent).
- `ChunkPayload` : variante 0 `Uniform(BlockId)` (varint `u16`), variante 1 `Encoded(EncodedChunk)` = longueur varint + octets bruts de `ChunkStorage::encode` (`CHUNK_FORMAT_VERSION` 1, non compressés), au plus `MAX_CHUNK_PAYLOAD_LEN` = 65 538 octets, refusé au décodage avant allocation au-delà.
- Types de `game_voxel` désormais sérialisables : `ChunkPos`/`BlockPos`/`SubBlockPos` (3 × `i32` zigzag varint, ordre x, y, z), `BlockId` (`u16` varint), `ChunkRevision` (`u32` varint), `Face` (index de variante, ordre NegX, PosX, NegY, PosY, NegZ, PosZ).
- Pas encore enregistré dans `game_net`. Sémantique : rapport « Serveur réseau et génération procédurale » ; ADR 0014 (streaming poussé par le serveur) et ADR 0003 amendé ; serde sur `game_voxel` : ADR 0004.

## v1 — 2026-12-07

- Ajout de `MoveInput { yaw: u16, buttons: u8 }` : input de mouvement d'un tick (client vers serveur). `yaw` couvre un tour complet sur 16 bits ; `buttons` : bit 0 avant, 1 arrière, 2 gauche, 3 droite, 4 saut (maintenu), 5 sprint, 6 accroupi, bit 7 inutilisé. Toute combinaison est valide ; au plus 4 octets encodés. Pas encore enregistré dans `game_net`. Sémantique : ADR 0008 ; entiers sans flottant : ADR 0007.

## v0 — 2026-12-07

- Version initiale (aucun message defini).
