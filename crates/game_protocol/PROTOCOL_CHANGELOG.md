# Network protocol changelog

One entry per `PROTOCOL_VERSION` increment (the most recent at the top).
Format: `## v<N> — YYYY-MM-DD` then the list of changes on the wire and the related ADR if needed.

Format goldens (checked by `cargo xtask protocol-check`): a snapshot modified or deleted, or added together with a format source, requires an increment and an entry; a golden added alone (coverage of the existing format) requires an entry here. Folders: `crates/game_protocol/tests/snapshots` (messages) and `crates/game_net/tests/snapshots` (replicated components, input, lightyear registration order); file `crates/game_protocol/tests/lan_golden.rs` (the LAN token exchange and discovery, exact bytes).

## v14 — 2026-12-13

- Registry snapshot, content version 2 (step B1-5, ADR 0033): the preimage (`game_content::encode_preimage`, the `RegistrySnapshot` payload and the content hash's input) appends, after the blocks, the block types (`Vec<(name: String, properties: Vec<(name: String, values: Vec<String>)>, default: Vec<u16>)>`, aliases never included) and the state of each id (`Vec<Option<(type: u16, state index: u16)>>`, one per id, `None` for a placeholder; empty for an untyped registry). `CONTENT_HASH_VERSION` 2 (its first byte). The client decodes it by hand with a bound on every list before it is allocated (types at most one per id, at most 16 properties and 64 values each, the values of all types together at most one per id), then `BlockRegistry::with_states` and the canonical re-encoding; a refused list is `SnapshotError::TooMany`. A property now has at least two values (content rule), which makes that bound hold. No message, channel or registration change.
- Block flag bit 6 `REPLACEABLE` (bit 5 stays reserved for `LIQUID`, ADR 0017) (step B1-6b: the `replaceable` component, per state) joins `BlockFlags::KNOWN`, so a client of v13 would refuse a snapshot that has it; `PLACEABLE` is now set on each block's default state only (a placement names the default state, ADR 0033).
- Placement by inputs (step B1-7, ADR 0033 decision 5): `Edit::Place` gains a trailing field `aim: PlaceAim { hit: [u8; 3] (raw bytes, 1/256 block per axis), yaw: u16 (varint, `MoveInput::yaw`'s units), pitch: i16 (zigzag varint, 16,384 = straight up) }`; `block` now names the block's default state and the server writes the state `game_sim::placement_state` computes from the face and the aim (the client predicts it with the same function), into an air or `REPLACEABLE` cell. Every value of the aim is valid (the player's choice). The largest `EditRequest` grows from 26 to 35 bytes. Golden `tests/snapshots/edit_messages__golden_wire_format.snap` (the unaimed place one 5 bytes longer, a new aimed place), pending the owner's review.
- Block types in the snapshot (step B1-10): each type also carries its support (one raw byte: 0 none, 1 below; another value refused, `SnapshotError::UnknownSupport`) and its connection group (`Option<String>`, a `namespace:name` text within the name bound; a tag other than 0 or 1 refused, `BadOption`). `try_edit` refuses a block that needs a support below where the block below is not `SOLID` (`EditError::NoSupport`, the usual refusal). Golden `snapshot__tests__the_preimage_layout_is_pinned.snap` (the typed lamp now stands on a block and has a group), pending the owner's review.
- Block shapes in the snapshot (step B3-1a, ADR 0034): each block type also carries the declared shape set of each of its states (`Vec<u16>`, empty when it declares none), and the preimage ends with the registry's shape tables: shapes (each a list of at most 8 boxes, six raw bytes per box: `min` then `max` in sixteenths), footprints (16 `u16` rows each) and sets (collision and selection shape indexes, six face supports: 0 none, 1 full, 2 + a footprint index, then the occlusion byte). The client's decoder bounds every list before allocating it (a type's declared sets none or one per state, all types' together at most one per id: `ShapeSetCount`, `TooMany`) and refuses a missing entry (`BadShapeRef`) or a box invalid for its role (`BadShape`). A face support is kept in one form: a full footprint is written as full, an empty one as none. Golden `snapshot__tests__the_preimage_layout_is_pinned.snap` (both registries gain their tables; the typed lamp declares a lower half and a footprint), pending the owner's review.
- `PROTOCOL_VERSION` 14: the LAN token request's and announcement's version byte becomes `0e` (`tests/lan_golden.rs`).
- Golden: `game_content`'s `snapshot__tests__the_preimage_layout_is_pinned.snap` (the untyped layout two bytes longer, and a typed registry's), pending the owner's review.

## v13 — 2026-12-13

- Noclip (step D5-8a, ADR 0031 "Noclip and spectator", amending ADR 0026): `MoveInput` gains a trailing `modes: u8` (one raw byte; bit 0 = `MoveInput::NOCLIP`, `ALL_MODES` = `0b1`, the seven other bits spare and ignored by the simulation), so an input is at most 6 bytes; `game_sim::MoveAbilities` gains a trailing `noclip: bool` (one byte: may noclip, set by the server only); `game_sim::MoveState` gains a trailing `prev_modes: u8` (one raw byte: the modes in effect on the previous tick, `NOCLIP` only if honoured). Each is a field appended at the end of a postcard struct: no registration order change, no new message or channel.
- The simulation honours `NOCLIP` only while flying and with `MoveAbilities::noclip`, and clears it otherwise before anything reads it (a client setting it without the grant moves exactly as before, proptest `the_noclip_bit_without_its_ability_or_flight_changes_nothing`).
- Command names (step D5-10, ADR 0031 "completion, first phase", the ADR's `CapabilitiesChanged`): `WorldToClient` variant appended, 6 `CommandNames { first: bool, names: at most MAX_COMMAND_NAMES_PER_PART = 32 texts of at most MAX_COMMAND_NAME_BYTES = 32 bytes }` on the existing `WorldChannel` (reliable, ordered): the commands the player may run, sent at spawn and whenever its rights change what it may run, in parts (`first` starts a new list, the following parts append); bounds checked at decode; the fullest part is 1,059 bytes. Golden: `tests/command_golden.rs`.
- `PROTOCOL_VERSION` 13: the LAN token request's and announcement's version byte becomes `0d` (`tests/lan_golden.rs`).
- Goldens: `tests/snapshots/move_input__golden_wire_format.snap` (two `modes` cases, every line one byte longer) and `game_net`'s `wire_format__golden_component_bytes.snap` (`MoveState`, `MoveAbilities`, `MoveAction` one byte longer, a v13 case each), pending the owner's review.

## v12 — 2026-12-13

- Commands (step D5-3, ADR 0031): `ClientIntent` variant appended, 3 `Command { request_id: u32 (varint), line: CommandLine }` on the existing `IntentChannel`; `WorldToClient` variant appended, 5 `CommandReply { request_id: u32 (varint), outcome: CommandOutcome }` on the existing `WorldChannel`. No new channel nor registration: the `game_net` goldens are unchanged. The line is the raw text the player typed without its `/`, at most `MAX_COMMAND_LINE_BYTES` = 512 bytes of UTF-8 (varint length then bytes), refused at decode past it before any copy. `CommandOutcome { Done(ReplyText), Failed { failure: CommandFailure, start: u16, end: u16 } }` (the byte span of the failing part of the line); `ReplyText { key: text of at most 64 bytes, args: at most 8 texts of at most 96 bytes }` (a message key and its arguments, translated by key later); `CommandFailure { Empty, TooLong { max: u16 }, TooManyTokens, UnterminatedQuote, UnknownCommand, MissingArgument(text of at most 32 bytes), UnexpectedArgument, NotAnInteger, OutOfRange { min: i64, max: i64 } (zigzag varints), NotAChoice, Refused(ReplyText), RateLimited }`, appended at the end only. Every bound is checked at decode (`BoundedText`, `BoundedList`). The largest command and reply stay under 1,200 bytes.
- `ClientIntent` is no longer `Copy` (it carries a text); nothing on the wire changes for its other variants.
- `PROTOCOL_VERSION` 12: the LAN token request's and announcement's version byte becomes `0c` (`tests/lan_golden.rs`).
- Golden: `tests/command_golden.rs` (exact bytes, watched by `cargo xtask protocol-check`); tests `tests/command_messages.rs` (round trips, any bytes, bounds at decode, cutting, largest sizes).

## v11 — 2026-12-12

- New datagram outside lightyear: the LAN discovery announcement (step LAN-3, ADR 0018 amendment of 2026-12-12). A host whose world is open to LAN multicasts `LanAnnouncement { magic: [u8; 4] = "VXAN", protocol_version: u32 (varint), port: u16 (varint), name: String (varint length, UTF-8) }` to `DISCOVERY_GROUP` 239.255.86.79, `DISCOVERY_PORT` 45860, TTL 1; one datagram per announcement, at most `MAX_ANNOUNCEMENT_LEN` = 160 bytes. `magic` and `protocol_version` stay the first two fields in every version: `decode_announcement` reads them alone first, and another version is `LanWireError::OtherVersion(v)` whatever follows. Refused at decode: a wrong magic, trailing bytes, port 0, a name past `MAX_ANNOUNCED_NAME_CHARS` = 32 characters, blank, or with a control or invisible formatting character (`is_hidden`, `world_store`'s rule). Never the access code.
- `PROTOCOL_VERSION` 11: the token request's version byte becomes `0b`.
- `LanWireError`: `WrongMagic`'s text no longer names the token request; `OtherVersion(u32)` appended (an error type, not on the wire).
- `MAX_TOKEN_LIFETIME_SECS` = 300 (a constant, not on the wire): the host's ceiling for a token's life, which guests now check.
- Golden: `tests/lan_golden.rs` (the announcement's bytes, the request's new version byte); tests `tests/lan_discovery.rs`. No lightyear channel or registration change.

## v10 — 2026-12-12

- New exchange outside lightyear: the LAN token request (step LAN-2, ADR 0018 amendment of 2026-12-12, `reports/First game menu M0.md`). Over a TCP connection to the host's LAN address and the game's UDP port number, one frame each way, each a big-endian `u16` length then postcard bytes: `TokenRequest { magic: [u8; 4] = "VXLN", protocol_version: u32 (varint), access_code: u32 (varint, 0 to 999,999), device: DeviceId([u8; 16]) }` (at most 30 bytes, frames past `MAX_REQUEST_LEN` = 64 refused before reading), and `TokenReply { Token(ConnectTokenBytes), Refused(TokenRefusal) }` with `ConnectTokenBytes` exactly 2,048 bytes (varint length, then the netcode connect token, refused at decode for any other length) and `TokenRefusal { WrongCode, TooManyAttempts, OtherVersion, Full, InvalidDevice }` (frames past `MAX_REPLY_LEN` = 2,056 refused). Decoding refuses trailing bytes and a wrong magic.
- The connect token's 256 bytes of user data name the guest's device: `VXDEV001`, the 16-byte `DeviceId`, then zeros (`device_user_data`); the integrated server resolves the `lan_device` identity from it (`TokenUserData` on the link, never a message; INV-28). Any other layout names no device.
- `PROTOCOL_VERSION` 10: a guest of another version is refused with `OtherVersion` before any token is minted.
- `RefusalReason`: variant appended at the end, 4 `NoIdentity` (`PreGameToClient::Refused`, `02 04`): the server has no identity for the link (a LAN guest whose token names no device); the client disconnects itself as for the other refusals.
- A request with an access code past 999,999 is refused at decode (`LanWireError::CodeOutOfRange`); `TokenRequest`'s `Debug` never shows the code.
- Golden: the exact bytes pinned in `tests/lan_golden.rs` (a file of its own, watched by `cargo xtask protocol-check` like the snapshot folders, reviewed in the diff; not an insta snapshot), `NoIdentity`'s bytes included; round trip, size, hostile input and user data tests in `tests/lan_tokens.rs`. No lightyear channel or registration changes: the `game_net` goldens are unchanged.

## v9 — 2026-12-12

- New channel `game_net::PreGameChannel` (`OrderedReliable`, bidirectional, `rtt_resend_min_delay` of 100 ms: lightyear 0.31.0 never resends a reliable message while its resend delay is zero, which it is before the first RTT estimate), registered **last** (channel 8), then two messages: `PreGameToClient` (message 7, server to client) and `PreGameToServer` (message 8, client to server). No existing id moves.
- `PreGameToClient { Announce { content_hash }, Snapshot(RegistrySnapshot), Refused(RefusalReason) }` and `PreGameToServer { RequestSnapshot, Ready { content_hash } }`; `WireContentHash([u8; 32])` (32 raw bytes, BLAKE3); `RefusalReason { Timeout, Violation, Stopping, HashMismatch }`. `RegistrySnapshot { decompressed_len: u32, payload: SnapshotPayload }`: varint length then the raw bytes, refused at decode past `MAX_SNAPSHOT_COMPRESSED_LEN` (4 MiB) before any copy. The payload is zstd over the content preimage (the `CONTENT_HASH_VERSION` byte, then the canonical postcard of the block list: a varint count, then per block in id order its name (varint length and bytes), flags byte and three map colour bytes), checked by `game_content::verify_snapshot` against the announced hash; `decompressed_len` past `MAX_SNAPSHOT_LEN` (4 MiB) is refused before decompressing. Both caps are `game_voxel` constants re-exported here. The client's messages are at most 33 bytes.
- Semantics (from branch N8-3 on): the server creates the player and streams chunks only after `Ready`; `ClientIntent`s before `Ready` are dropped and counted. In this branch nothing sends them yet. ADR 0012, amendment of 2026-12-12 (reports/Registry sync N8.md, branch N8-2).
- The preimage is a wire format too: its golden (`crates/game_content/src/snapshot/snapshots/`) and sources (`content_hash.rs`, `snapshot.rs`, `game_voxel`'s `registry.rs`) are now watched by `cargo xtask protocol-check`.
- Goldens: new `tests/snapshots/pre_game__golden_wire_format.snap`, new `game_content` `snapshot__tests__the_preimage_layout_is_pinned.snap`, `game_net` `wire_format__golden_registration_order.snap` (channel 8 and messages 7 and 8 appended). Pending human review.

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

- New root enum `ClientIntent` (client to server, reliable ordered intent channel): variant 0 `EditRequest { seq: u32, edit: Edit }`. At most 26 bytes.
- `Edit` (now defined in `game_protocol`, reused as is by `game_sim::try_edit`): variant 0 `Break { block: BlockPos }`, variant 1 `Place { against: BlockPos, face: Face, block: BlockId }`.
- `WorldToClient`: variants appended at the end, 2 `BlockChanged { pos: BlockPos, block: BlockId, revision: ChunkRevision }`, 3 `EditAck { seq: u32, result: EditResult }`. At most 25 bytes.
- `EditResult`: variant 0 `Accepted`, variant 1 `Rejected { pos: BlockPos, actual: BlockId }` (the server's actual block, air if it has none).
- `game_net`: channel `IntentChannel` (`OrderedReliable`, client to server, priority 1.0) and message `ClientIntent` registered **after** the input (channel 7, message 6): no existing identifier moves. `ChunkData` now carries the chunk's current revision (0 while it is unmodified).
- Goldens: `tests/snapshots/edit_messages__golden_wire_format.snap` (new), `game_net` `wire_format__golden_registration_order.snap` (modified). Pending human review.
- Semantics: ADR 0014 (edits acknowledged by `seq`, revision per chunk, single `World` channel) and ADR 0003 amended (intent channel).

## v2 — 2026-12-07

- Added the root enum `WorldToClient` (server to client, future reliable ordered `World` channel): variant 0 `ChunkData { pos: ChunkPos, revision: ChunkRevision, payload: ChunkPayload }`, variant 1 `ChunkUnload { pos: ChunkPos }` (idempotent).
- `ChunkPayload`: variant 0 `Uniform(BlockId)` (varint `u16`), variant 1 `Encoded(EncodedChunk)` = varint length + raw bytes of `ChunkStorage::encode` (`CHUNK_FORMAT_VERSION` 1, uncompressed), at most `MAX_CHUNK_PAYLOAD_LEN` = 65 538 bytes, refused at decoding before allocation beyond that.
- `game_voxel` types now serialisable: `ChunkPos`/`BlockPos`/`SubBlockPos` (3 × `i32` zigzag varint, order x, y, z), `BlockId` (`u16` varint), `ChunkRevision` (`u32` varint), `Face` (variant index, order NegX, PosX, NegY, PosY, NegZ, PosZ).
- Step N3 (`game_net`, no increment: no network build existed before): first lightyear 0.31.0 registration, in this order: channel `WorldChannel` (`OrderedReliable`, server to client, priority 0.5), message `WorldToClient`, replicated and predicted components `SimPos`, `SimVel`, `MoveState` (serde from `game_sim`), input `MoveAction` (= the bytes of `MoveInput`, `serde(transparent)`) through `InputPlugin`. netcode `protocol_id` = `0x564F584D << 32 | PROTOCOL_VERSION`. From now on, changing these components or this order is a format change (increment).
- `game_net` goldens (`tests/wire_format.rs`) added afterwards, without increment: they freeze v2 as is.
- Semantics: report "Network server and procedural generation"; ADR 0014 (server-pushed streaming) and ADR 0003 amended; serde on `game_voxel`: ADR 0004.

## v1 — 2026-12-07

- Added `MoveInput { yaw: u16, buttons: u8 }`: the movement input of one tick (client to server). `yaw` covers a full turn on 16 bits; `buttons`: bit 0 forward, 1 back, 2 left, 3 right, 4 jump (held), 5 sprint, 6 crouch, bit 7 unused. Every combination is valid; at most 4 bytes encoded. Not registered in `game_net` yet. Semantics: ADR 0008; integers without floats: ADR 0007.

## v0 — 2026-12-07

- Initial version (no message defined).
