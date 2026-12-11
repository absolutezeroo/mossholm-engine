# Registry sync (step N8): state of the codebase and its design documents

Scope: what exists in the repository on 2026-12-11 (branch `voxel/foundation`, last commit 8735395) for
step N8 of `docs/ROADMAP.md` ("`RegistrySnapshot` + cache by content hash (C3/C4 of
`reports/Modular content and voxel mods.md`): a network client uses the world's block ids, never its
own pack's order", line 67), and for I0 (line 89) and LAN (line 70), which depend on it. Sources are
local files only; paths are relative to the repository root, line numbers as read on that date.

**Headline finding for the report writer: N7's handshake was never built.** The ROADMAP marks "N0 to
N7" done (`docs/ROADMAP.md:22`), but only the `game_content::content_hash` function exists (added by
S4a-2). There is no `Session` state, no pre-game channel, no hash announcement, no `Ready`, and the
player is still spawned at lightyear's `Connected` (`crates/game_server/src/session.rs:97-98`:
"ponytail: `Connected` stands in for `Ready` until the pre-game handshake (ADR 0012, step N7)"). N8
therefore has to deliver N7's handshake as well, or N7 must be reopened first.

## 1. Decisions already taken in the ADRs (and their status)

### Takeaway
ADR 0012 (status Proposed, direction approved 2026-12-07) already fixes most of N8: a server-announced
BLAKE3 content hash, a postcard+zstd `RegistrySnapshot` with declared sizes and caps checked before
allocation, a client cache `cache/content/<hash>.bin` verified by recomputing the hash, a per-link
`Session` state machine (`AwaitingContent` → `Ready`) on an `OrderedReliable` pre-game channel, the
player spawned only after `Ready`. Open: exact caps, the pre-game timeout, hash algorithm "to be
confirmed", where the snapshot and its decoding live, how the client renders blocks it has no local
appearance for, and how the snapshot grows (tints, items, `SimRules`, block states).

### Cited findings

**ADR 0012, content synchronisation (Proposed, 2026-12-07; amendments 2026-12-07, 2026-12-08)**
- Chosen option 1: "The server sends a registry snapshot; the client verifies it by hash and caches it", over option 2 (client reads its own packs, hash only compared) and option 3 (Minecraft "Known Packs") — [docs/adr/0012-content-synchronisation.md:26-32](docs/adr/0012-content-synchronisation.md)
- Content hash: `content_hash: [u8; 32]`, BLAKE3 of "a `CONTENT_HASH_VERSION` byte followed by the postcard encoding of the list (name, flags, colour, later texture key)", computed by `game_content::content_hash` "on both sides, over the **definitions** and not over the received bytes: the hash does not change if the transport changes. Built from `Vec`s, never from a `HashMap`" — [0012:34](docs/adr/0012-content-synchronisation.md)
- Handshake: "after the `PROTOCOL_VERSION` check, the server announces its `content_hash`. If `cache/content/<hash>.bin` exists on the client side and its recomputed hash matches, the client uses it; otherwise it requests the snapshot. Announcing on the server side (rather than the client side) lets the client keep the snapshots of several servers in its cache." — [0012:35](docs/adr/0012-content-synchronisation.md)
- `RegistrySnapshot`: "the definitions in id order, encoded with postcard then compressed with zstd, preceded by their **declared compressed and decompressed sizes**. Caps checked before any allocation: number of entries ≤ 65,536, bounded name length, bounded decompressed size (values to be set at step C3)". Client: bounded decompress, decode without panic, rebuild `BlockDef`s, `BlockRegistry::new`, recompute hash and compare "**before** using it or writing it to the cache. Any mismatch disconnects with a typed error." — [0012:36](docs/adr/0012-content-synchronisation.md)
- Snapshot also carries blocks' tint fields and the per-biome tint table (names, colours; never climate or generation rules), part of the hash (ADR 0019 supplement) — [0012:37](docs/adr/0012-content-synchronisation.md)
- "In networked play, its registry comes **only** from the snapshot, never from its own files. The client's local reading of the `core` pack is reserved for the local demo loop" — [0012:38](docs/adr/0012-content-synchronisation.md)
- Pre-game: client in a "loading content" state before any chunk/entity replication, then sends `Ready`; snapshot "built and compressed **once** at server startup, then its bytes are reused for each client; nothing heavy in the tick" — [0012:39](docs/adr/0012-content-synchronisation.md)
- Registry immutable for the server process lifetime (content change = restart + reconnect); any `BlockId` from a client checked via the registry, never indexed; never code to the client — [0012:40-42](docs/adr/0012-content-synchronisation.md)
- Binary assets later (step C5): manifest (path, hash, size), only missing hashes requested, allowlisted formats, declared caps, hash verified before caching, outside the tick; details by a future amendment — [0012:43](docs/adr/0012-content-synchronisation.md)
- Implementation obligations: `PROTOCOL_VERSION` + 1, changelog entry, golden tests, round-trip proptest, decoder fuzz target; "This ADR covers the new channel." — [0012:44](docs/adr/0012-content-synchronisation.md)
- Confirmation criteria: round-trip proptest, insta golden of the bytes, fuzz target, over-cap snapshot "rejected without allocation"; in-process client+server test: tampered snapshot rejected and not cached, reconnection served from cache; determinism test same packs ⇒ same hash; "To be called into question if the snapshot exceeds a few MiB" — [0012:58-61](docs/adr/0012-content-synchronisation.md)
- Amendment (2026-12-07), lightyear has no pre-game phase (observers `Add<LinkOf>`, `Add<Connected>`, `Disconnected`). Two-stage handshake: (1) `PROTOCOL_VERSION` in netcode `protocol_id`; (2) "our `Session` state *(planned)*, a component set by the server on the link entity": on `Add<Connected>` → `AwaitingContent`, server announces hash on the pre-game channel (`OrderedReliable`); client answers from cache or requests the snapshot, verifies, sends `Ready`; only then the server creates the player (`Replicate`, `PredictionTarget`, `ControlledBy`) and starts streaming; mismatch → typed rejection then `Disconnect` of that client only ("to be checked by a two-client test, because of bug #1812"); before `Ready` any non-pre-game message rejected and counted; pre-game timeout "(delay to be set)". "This settles the 'dedicated channel or pre-game messages' point: pre-game messages on the pre-game channel." — [0012:63-78](docs/adr/0012-content-synchronisation.md)
- Accepted temporary deviation for N7: the client compares the hash of its local pack with the announced one; "it ends with step N8, where the client stops reading the local pack in networked play" — [0012:80](docs/adr/0012-content-synchronisation.md)
- Amendment (2026-12-08, ADR 0023): snapshot also carries item types (name, `ItemTypeId`, client-relevant sections: stack, durability max, tool, places, equip slot, timings); server-only sections never sent — [0012:94](docs/adr/0012-content-synchronisation.md)
- Open points: hash algorithm "BLAKE3 proposed (`blake3` 1.8.9) ... SHA-256 (`sha2` 0.11.3) remains acceptable. To be confirmed"; exact caps "to be set at step C3"; snapshot size "estimate, to be measured" — [0012:99-101](docs/adr/0012-content-synchronisation.md)

**ADR 0003, networking stack (Proposed; amendment 2026-12-07)**
- lightyear 0.31.0, built on bevy_replicon 0.45; default serialisation postcard via serde — [docs/adr/0003-networking-stack.md:66-70](docs/adr/0003-networking-stack.md)
- Security table: uncapped fragment allocation (fix #1808 on `main`, 16 MiB default cap via `Transport::with_max_fragmented_message_size`; residual #1815) — "Nothing possible in our code ... X1 gate"; `ProtocolCheckPlugin` doesn't disconnect (#1818); server `Disconnect` of a single client broken (#1812) — "Unknown: an integration test rejects one client and checks that the other stays connected (step N7)" — [0003:78-81](docs/adr/0003-networking-stack.md)
- X1: no server reachable beyond local machine/LAN until lightyear contains #1808, #1812, #1818; set the fragment cap and test "an oversized fragmented message is refused without allocation" — [0003:91](docs/adr/0003-networking-stack.md)
- Channel map: "One enum per (channel, direction) pair, registered in a fixed order"; registration order is part of INV-06. Pre-game lane: "both | `OrderedReliable` | Content hash announcement, registry snapshot, `Ready`, typed refusal (ADR 0012)" — [0003:95-100](docs/adr/0003-networking-stack.md)
- Fragmentation beyond about 1,200 bytes (`DEFAULT_MTU = 1200`); lightyear's `compression_lz4` disabled ("its 64 KiB decompressed cap would stack on top of our own chunk compression") — [0003:106-107](docs/adr/0003-networking-stack.md)

**ADR 0004, serialisation**: postcard for all messages; variants appended at end; "`#[serde(default)]` and `Option` offer **no** forward compatibility"; `game_voxel` wire types (`BlockId` etc.) are serde and reused in `game_protocol`; chunk bytes are "a bounded opaque payload" outside serde — [docs/adr/0004-serialization.md:30,37-38,45-46](docs/adr/0004-serialization.md)

**ADR 0009, data-driven content (Proposed)**
- Three identities: namespaced name, world id (`BlockId(u16)` "assigned once and for all in a **per-world persisted name→id table**"), flags `BlockFlags(u8)` (`SOLID`, `OPAQUE`, `BREAKABLE`, `PLACEABLE`, `UNKNOWN`; `LIQUID` bit 5 added by ADR 0017) — [docs/adr/0009-data-driven-content.md:35-39](docs/adr/0009-data-driven-content.md)
- "The world table is the `BlockId` space": existing ids kept, new names appended "in a deterministic order (pack load order, then sorted by name)", never reused; only `BlockId::AIR = 0` fixed — [0009:40-41](docs/adr/0009-data-driven-content.md)
- Unknown-block substitute keeps id and name, flags `UNKNOWN_BLOCK`, magenta — [0009:43](docs/adr/0009-data-driven-content.md); "No hot reload of gameplay data: it would change the `BlockId`s and the prediction under the client's feet" — [0009:49](docs/adr/0009-data-driven-content.md)
- Open point: "Exact colour and rendering of the unknown substitute on the client side (magenta proposed)" — [0009:94](docs/adr/0009-data-driven-content.md)

**ADR 0010, `game_content` crate**: pure, no Bevy, no I/O; holds id assignment and "computing the **content hash** over the canonical encoding of the definitions (ADR 0012)"; may be used by `game_sim`, `game_server`, `game_client`, **not** by `game_protocol` ("the wire format does not know about packs") nor `game_persistence` — [docs/adr/0010-crate-game-content.md:37-41](docs/adr/0010-crate-game-content.md)

**ADR 0011, packs and manifest**: overrides require a hard dependency; world id tied to the name; "**Ruled out**: a `side` / client-required field (the client never loads a pack: it receives the server's snapshot, ADR 0012) and a per-pack network version (the content hash detects any difference)" — [docs/adr/0011-packs-and-manifest.md:43-45](docs/adr/0011-packs-and-manifest.md)

**ADR 0013, Wasm scripts**: server side only; predicted mod code would need its own ADR with "byte-identical modules included in the content hash" — [docs/adr/0013-wasmtime-script-runtime-and-component-model.md:37,52](docs/adr/0013-wasmtime-script-runtime-and-component-model.md)

**ADR 0014, server-pushed chunks**: chunks are not replicated entities, they go through our messages and our AOI, lightyear only provides reliability, fragmentation and priority — [docs/adr/0014-server-pushed-chunks.md:16](docs/adr/0014-server-pushed-chunks.md); single `World` channel `OrderedReliable` low priority — [0014:53](docs/adr/0014-server-pushed-chunks.md); encoding/compression off the tick, compressed bytes cached and shared as `Arc<[u8]>` — [0014:64](docs/adr/0014-server-pushed-chunks.md); per-link byte token bucket (`streaming_bytes_per_tick`, default 256 KiB/tick) is the real bound — [0014:118](docs/adr/0014-server-pushed-chunks.md)

**ADR 0018, integrated server (Proposed, 2026-12-08)**: two `App`s, server on its own thread, crossbeam transport; "A single client code path: solo must play exactly as against a remote server" — [docs/adr/0018-integrated-server-solo-and-lan.md:18,27,52](docs/adr/0018-integrated-server-solo-and-lan.md); "sharing through `Arc` ruled out for now: it would bypass the network path for the host alone" — [0018:82](docs/adr/0018-integrated-server-solo-and-lan.md); LAN: `ServerUdpIo` on the same server entity, socket on the LAN interface address, per-session key, token hand-out service, INV-20/X1 unchanged, #1808/#1815/#1812 still apply — [0018:56-64](docs/adr/0018-integrated-server-solo-and-lan.md); LAN host identity open point (`PeerId::Netcode(1)` is client-chosen under `Authentication::Manual`) — [0018:129](docs/adr/0018-integrated-server-solo-and-lan.md)

**ADR 0019, biome tint**: block `tint` channel + `tint_faces` kept by the registry per id; per-biome colours in `tints.ron` *(planned)*; "The client receives the tint table ... in the registry snapshot (ADR 0012); it is part of the content hash. As long as the snapshot does not exist (step N8), the client reads `tints.ron` from its local pack"; `BiomeId` = index into the snapshot's tint table, never persisted; "If the registry snapshot is already on the wire, adding the tint table and the `tint` fields changes it too (same increment)" — [docs/adr/0019-biome-tint.md:42-52](docs/adr/0019-biome-tint.md)

**ADR 0020, layered configuration**: "Simulation rules are not settings. The values client prediction depends on (player physics, edit cooldown, reach, eye height) ... grouped in one `SimRules` value with a code default; making them pack data is a later step, sent as integers in the registry snapshot (ADR 0012) and covered by the content hash." — [docs/adr/0020-layered-configuration.md:55](docs/adr/0020-layered-configuration.md); client config location `dirs::config_dir()` + `voxel-mmo/client.ron`, `dirs` 7.0.0 chosen over `directories` 6.0.0 — [0020:63](docs/adr/0020-layered-configuration.md); `world.ron` records "content pack list and hash" — [0020:41](docs/adr/0020-layered-configuration.md)

**ADR 0021, block definition model (Proposed)**: one `BlockId` per state (`core:furnace[facing=north,lit=false]` persisted in the world table); "The client gets exactly what it renders or predicts, nothing else (no drops, no scripts)"; concerns: physics (sim + client), rendering ref (client), placement behaviours (sim + server), mining (client prediction + server), drops/ticking/scripts server only — [docs/adr/0021-block-definition-model.md:19,35,41-50](docs/adr/0021-block-definition-model.md); "The snapshot sent to the client (ADR 0012) contains the shared core, rendering, placement and mining data, never drops, scripts or tick rules" — [0021:52](docs/adr/0021-block-definition-model.md); `BlockRegistry` gains `state_of(id)`, `with_property(..)` — [0021:58](docs/adr/0021-block-definition-model.md)

**ADR 0022, block appearance**: "Separation of gameplay (server, hashed) and appearance (client, overridable)" — [docs/adr/0022-block-appearance.md:20](docs/adr/0022-block-appearance.md); "Gameplay stays in `blocks/<name>.ron` (ADR 0021, synced and hashed). Appearance lives in `assets/blocks/<name>.ron`, client-side ... A client texture pack overrides files by path; it never changes rules" — [0022:37](docs/adr/0022-block-appearance.md); `render: opaque | cutout | translucent` declared in the **gameplay** file "because culling depends on it" (so it is hashed and synced) — [0022:41](docs/adr/0022-block-appearance.md); layer 0 is an engine-made missing texture "for any id without appearance"; 256-layer cap — [0022:50](docs/adr/0022-block-appearance.md); `color` stays in block definitions as the map colour, terrain rendering no longer reads it — [0022:54](docs/adr/0022-block-appearance.md)

**ADR 0023, item definition model**: `ItemTypeId(u16)` "exists only in memory and on the wire, assigned at server start (sorted by name) and sent in the registry snapshot (ADR 0012); ... needs no append-only world table" — [docs/adr/0023-item-definition-model.md:39](docs/adr/0023-item-definition-model.md); client-side item appearance in `assets/items/<stem>.ron` — [0023:35](docs/adr/0023-item-definition-model.md); one integer mining function in `game_sim` used by client prediction and server validation — [0023:41](docs/adr/0023-item-definition-model.md); "the registry snapshot (ADR 0012) gains item types" — [0023:53](docs/adr/0023-item-definition-model.md)

**ADR 0025, inventory protocol**: a new ordered reliable `Ui` channel server↔client for slot deltas, "separate from `World` (ADR 0014) and `IntentChannel`" — [docs/adr/0025-inventory-protocol.md:36](docs/adr/0025-inventory-protocol.md)

### Inferences
- The snapshot is designed to grow in four already-decided directions (tint table + block tint fields, item types, `SimRules`, block states/shape/render bucket/mining). Each addition changes the snapshot wire format (INV-06 bump) **and** the hash encoding (`CONTENT_HASH_VERSION` bump). A design with an extensible, versioned "sections" layout would avoid churn, but must still respect postcard's no-forward-compatibility rule (ADR 0004:38).
- ADR 0022 makes appearances client-local and keyed by name. In network play the client therefore needs both the server's registry (ids, flags) **and** its own appearance files resolved by name against that registry; a block the server defines but the client has no appearance for must fall back to the missing texture rather than fail (today it fails, see §3).
- ADR 0018's "single code path" and "sharing through `Arc` ruled out" argue that solo should also go through announce→cache/snapshot→`Ready`; the in-memory transport makes the transfer cheap.
- The report `reports/Modular content and voxel mods.md:92` proposed the client announcing its cached hash; ADR 0012:35 later decided the server announces. The ADR supersedes the report.

### Gaps
- No ADR sets: the caps (entry count beyond 65,536, name length, decompressed size), the pre-game timeout, the typed refusal enum, whether the client should keep its cache bounded (eviction), nor where the cache directory is (`cache/content/<hash>.bin` is relative; ADR 0020 only fixes the config dir).
- ADR 0021's states/shapes and ADR 0019's tint fields are not implemented, so the "client-relevant" definition today is only (name, flags, map colour).

## 2. Invariants, protocol version, changelog, glossary, architecture

### Takeaway
`PROTOCOL_VERSION` is 8; the snapshot is a new channel + new messages + new handshake semantics, so it needs a version bump, a changelog entry, goldens (both `game_protocol` messages and `game_net` registration order), a proptest and an INV-19-style bounded decompression. Note: the prompt's "INV-10 content ids" is INV-16 in `docs/INVARIANTS.md` (INV-10 is "network/disk ids are our newtypes").

### Cited findings
- `pub const PROTOCOL_VERSION: u32 = 8;` — [crates/game_protocol/src/lib.rs:20](crates/game_protocol/src/lib.rs); changelog lives in `crates/game_protocol/PROTOCOL_CHANGELOG.md`, newest v8 (2026-12-10, zstd chunk payloads, `MAX_CHUNK_PAYLOAD_LEN` 65,825) — [crates/game_protocol/PROTOCOL_CHANGELOG.md:8-12](crates/game_protocol/PROTOCOL_CHANGELOG.md)
- Golden rule: "a snapshot modified or deleted, or added together with a format source, requires an increment and an entry"; golden folders `crates/game_protocol/tests/snapshots` and `crates/game_net/tests/snapshots` (registration order included) — [PROTOCOL_CHANGELOG.md:6](crates/game_protocol/PROTOCOL_CHANGELOG.md)
- netcode `protocol_id = 0x564F584D << 32 | PROTOCOL_VERSION` — [PROTOCOL_CHANGELOG.md:57](crates/game_protocol/PROTOCOL_CHANGELOG.md), [crates/game_net/src/protocol.rs:17-29](crates/game_net/src/protocol.rs)
- INV-02: every client message bounded, rate limited, validated (session, state...) before touching state; decoder fuzzing "(planned: no `fuzz/` yet)" — [docs/INVARIANTS.md:9](docs/INVARIANTS.md)
- INV-03: no `unwrap`/`expect`/`panic!` in `game_protocol`, `game_server`, `game_persistence`; `clippy::indexing_slicing` in `game_protocol` — [INVARIANTS.md:10](docs/INVARIANTS.md)
- INV-05: `game_sim` deterministic, no `HashMap` iteration — [INVARIANTS.md:12](docs/INVARIANTS.md)
- INV-06: wire change ⇒ `PROTOCOL_VERSION` + 1, changelog, goldens; "A new channel or changed semantics requires an ADR" — [INVARIANTS.md:13](docs/INVARIANTS.md)
- INV-09: nothing blocking in a tick (file reads/writes of the cache must be off the tick or at start-up) — [INVARIANTS.md:16](docs/INVARIANTS.md)
- INV-10: identifiers leaving the process are our newtypes — [INVARIANTS.md:17](docs/INVARIANTS.md)
- INV-16: no hard-coded content; ids never changed or reused; "A `BlockId` coming from the network or from a mod is validated by the registry"; checks listed include `assign_block_ids` tests and the `block_names` append-only check — [INVARIANTS.md:23](docs/INVARIANTS.md)
- INV-17: "The server never sends code to the client: only data (registry snapshot checked by hash) and, later, allowlisted assets with declared sizes" — [INVARIANTS.md:24](docs/INVARIANTS.md)
- INV-19: "Any decompression or decoding of data coming from a peer is bounded **before** allocating: declared size checked against a known cap ..., fixed-capacity buffer, then validating decode. No `read_to_end` without a cap." — [INVARIANTS.md:26](docs/INVARIANTS.md)
- INV-20: X1 gate; integrated "open to LAN" subject to it — [INVARIANTS.md:27](docs/INVARIANTS.md)
- INV-21: client never receives the seed or the global map — [INVARIANTS.md:28](docs/INVARIANTS.md)
- INV-22: every tunable through the config layer; "Simulation rules client prediction depends on are never server-only settings"; `std::env::var` only in the config layers (`cargo xtask env-check`) — [INVARIANTS.md:29](docs/INVARIANTS.md)
- No temporary exceptions are recorded — [INVARIANTS.md:41-43](docs/INVARIANTS.md)
- GLOSSARY already defines **Channel** (pre-game lane listed), **Handshake** (connect token, `PROTOCOL_VERSION`, then content hash), **Pre-game / `Session`** ("The server creates the player entity and sends chunks only after `Ready`"), **Content hash** ("BLAKE3 of `CONTENT_HASH_VERSION` and the postcard encoding of the definitions (name, flags, map colour) in id order ... An ETag of the content"), **Registry snapshot** — [docs/GLOSSARY.md:45-47,130-131](docs/GLOSSARY.md); integrated server, open to LAN, session key — [GLOSSARY.md:58-61](docs/GLOSSARY.md)
- ARCHITECTURE: pre-game messages "*(planned, ADR 0012)*" in `game_protocol` — [docs/ARCHITECTURE.md:63](docs/ARCHITECTURE.md); "Upcoming: per-link `Session` state (pre-game, ADR 0012)" — [ARCHITECTURE.md:123](docs/ARCHITECTURE.md); "until then a network client builds its registry from its own pack in content order, so a world whose table differs is warned about by the dedicated server" — [ARCHITECTURE.md:126](docs/ARCHITECTURE.md); `game` opens the world and its database before building the client app "so the client is built with the world's registry" — [ARCHITECTURE.md:144](docs/ARCHITECTURE.md); `BlockFlags` `LIQUID` *(planned)* — [ARCHITECTURE.md:54](docs/ARCHITECTURE.md); tints "sent to the client in the registry snapshot" *(planned)* — [ARCHITECTURE.md:76](docs/ARCHITECTURE.md)

### Inferences
- The N8 PR needs to update: GLOSSARY (maybe "content cache"), ARCHITECTURE (lines 63, 114, 123, 126, 131, 144), INVARIANTS (INV-16/INV-17/INV-19 "how checked" columns), `crates/game_net/AGENTS.md:12`, `crates/game_server/AGENTS.md:54`, `crates/game_client/AGENTS.md:31`, and ROADMAP (N7's real status).

### Gaps
- The fuzz infrastructure (`fuzz/`) required by ADR 0012:44 and INV-02 does not exist.

## 3. `game_content`: id assignment, content hash, block definitions

### Takeaway
`assign_block_ids` (pure) produces the world registry; `content_hash` hashes exactly `(name, flags, map colour)` per id with `CONTENT_HASH_VERSION = 1`, hand-written to be postcard-identical. A block definition today has no client-relevant field beyond flags (appearance is a separate, client-local, name-keyed file whose loader **rejects** registries that contain blocks without a local appearance file). Only the `core` pack is loaded; multi-pack discovery is not implemented.

### Cited findings
- `BlockEntry` (one RON file per block, name from path): `solid`, `opaque`, `breakable`, `placeable` (default `true`), `color: [u8; 3]` (map colour, required); `#[serde(deny_unknown_fields)]`; no `liquid`, `tint`, `render`, `mining`, properties — [crates/game_content/src/blocks.rs:28-45](crates/game_content/src/blocks.rs); `to_def` maps it to `BlockDef { name, flags, color }` — [blocks.rs:51-63](crates/game_content/src/blocks.rs)
- Content order: "`core:air` is `BlockId(0)`, the other blocks follow **sorted by name** ... These are the **content's** ids, and the order new names join a world in" (`build_core_registry`) — [blocks.rs:120-152](crates/game_content/src/blocks.rs)
- `assign_block_ids(content, table) -> Result<WorldBlocks, BlockTableError>`: refuses gaps and a non-air row 0; known names keep their id; new names appended in content order; removed names become placeholders (`BlockFlags::UNKNOWN_BLOCK`, `UNKNOWN_BLOCK_COLOR = [255,0,255]`, same name); returns `registry`, `new_rows`, `placeholders` — [crates/game_content/src/blocks/ids.rs:10-127](crates/game_content/src/blocks/ids.rs)
- `content_hash`: "BLAKE3 of one `CONTENT_HASH_VERSION` byte followed by the postcard encoding of the list of definitions in id order (name, flags, map colour)"; `CONTENT_HASH_VERSION: u8 = 1`; `ContentHash(pub [u8; 32])`, `Display` = 64 lowercase hex — [crates/game_content/src/content_hash.rs:1-27](crates/game_content/src/content_hash.rs)
- Encoding written by hand ("so hashing cannot fail") = postcard of `Vec<(String, u8, [u8; 3])>`; tests `the_encoding_is_postcards`, `varints_match_postcard`, `same_registry_same_hash_and_any_change_shows` — [content_hash.rs:29-153](crates/game_content/src/content_hash.rs)
- Module doc: "Block appearances (client-side files) never enter it. The tint fields of ADR 0019 join it with the registry snapshot (step N8), as a new `CONTENT_HASH_VERSION`." — [content_hash.rs:7-9](crates/game_content/src/content_hash.rs)
- `game_content` AGENTS: no Bevy, no I/O; content hash rule "Any change to what is hashed bumps `CONTENT_HASH_VERSION`"; appearances "client-side and never enters the content hash" — [crates/game_content/AGENTS.md:5,11-14](crates/game_content/AGENTS.md)
- Dependencies: `blake3` (normal), `postcard` dev-only (hash checked against it) — [crates/game_content/Cargo.toml:24-31](crates/game_content/Cargo.toml)
- `load_core_appearances(pack_dir, &registry, appearance_files, texture_files)`: an appearance file whose block is not in the registry (or is a placeholder) is `ContentError::UnknownBlock`; every non-air, non-placeholder block of the registry without a file is `ContentError::MissingEntry`; any error fails the whole load — [crates/game_content/src/appearance.rs:174-235](crates/game_content/src/appearance.rs); result `ResolvedAppearances { textures, blocks: BlockAppearances }` indexed by `BlockId` "like the registry it was resolved against" — [appearance.rs:152-159](crates/game_content/src/appearance.rs)
- The `core` pack has 13 block files (`air`, `bedrock`, `coal_ore`, `cobblestone`, `copper_ore`, `dirt`, `gold_ore`, `grass`, `gravel`, `iron_ore`, `oak_log`, `sand`, `stone`) and 12 appearance files — `content/core/blocks/`, `content/core/assets/blocks/` (directory listing); `pack.ron` id `core`, version `0.1.0`, `api_version: 1`, no dependencies — [content/core/pack.ron](content/core/pack.ron)

### Inferences
- With 13 blocks the hashed encoding is roughly 13 × (1 + ~12 + 1 + 3) ≈ 0.2 KiB; even at a few hundred blocks the snapshot is a few KiB, well under the "few MiB" re-evaluation threshold (my estimate, not measured).
- The snapshot's decoded content and `content_hash`'s input should be the same structure; today the hash encoder reads a `BlockRegistry`, so the client can recompute it directly after `BlockRegistry::new` on the decoded defs — this matches ADR 0012:36 ("hash over definitions, not received bytes").
- For network play `load_core_appearances` needs a tolerant mode: server blocks with no local appearance → missing texture; local appearance files for blocks the server lacks → ignored (or warned), not errors. Its current strictness is right for pack authoring (server-side validation, solo).

### Gaps
- No item registry, no `ItemTypeId`, no `items/` loading exists yet (I0 is after N8).
- No cap on block-name length exists anywhere (`is_valid_name` checks only charset and the `ns:path` shape; see §4).

## 4. `game_voxel` and `game_sim`: what consumes the registry

### Takeaway
`BlockRegistry` is three flat `Vec`s (names, flags, colours), immutable, with tolerant getters (`flags` of an out-of-range id = `UNKNOWN_BLOCK`). `game_sim` reads only `SOLID`, `BREAKABLE`, `PLACEABLE` and `name(id).is_some()`; the mesher reads `OPAQUE` plus the client-only `BlockAppearances`. Every physics constant prediction depends on is still a Rust `const` in `game_sim` (no `SimRules`), so today only the block flags need to match for prediction.

### Cited findings
- `BlockFlags(pub u8)`: `SOLID` 1<<0, `OPAQUE` 1<<1, `BREAKABLE` 1<<2, `PLACEABLE` 1<<3, `UNKNOWN` 1<<4; `UNKNOWN_BLOCK` = solid|opaque|unknown; doc: "A bit set rather than bools so a registry snapshot sent to clients stays compact." No `LIQUID` bit yet — [crates/game_voxel/src/registry.rs:13-41](crates/game_voxel/src/registry.rs)
- `BlockDef { name: String, flags, color: [u8; 3] }` (no serde derive) — [registry.rs:43-51](crates/game_voxel/src/registry.rs); `BlockNameRow { id, name }` — [registry.rs:53-60](crates/game_voxel/src/registry.rs)
- `BlockRegistry::new(defs)`: errors `Empty`, `FirstNotAir`, `TooMany` (> 65,536), `InvalidName`, `Duplicate` (BTreeSet); immutable after; `flags(id)` out of range → `UNKNOWN_BLOCK`; `name`, `color`, `id_of` return `Option`; `id_of` is a linear scan ("names are looked up at load time only") — [registry.rs:62-157](crates/game_voxel/src/registry.rs)
- `is_valid_name`: `namespace:path`, both non-empty, `[a-z0-9_]` only — no length bound — [registry.rs:159-168](crates/game_voxel/src/registry.rs)
- `BlockAppearances(Vec<BlockAppearance>)`, "`appearances[i]` is the look of `BlockId(i)`"; `get` past the end = `BlockAppearance::MISSING`; `MISSING_TEXTURE_LAYER = 0` — [crates/game_voxel/src/appearance.rs:9-11,76-91](crates/game_voxel/src/appearance.rs)
- Mesher reads `registry.is(block, BlockFlags::OPAQUE)` and `appearances.get(block)` — [crates/game_voxel/src/mesher.rs:293-354](crates/game_voxel/src/mesher.rs), [crates/game_voxel/src/mesher/greedy.rs:64-107](crates/game_voxel/src/mesher/greedy.rs)
- `game_voxel` already depends on `zstd` (chunk compression) and `serde` — [crates/game_voxel/Cargo.toml](crates/game_voxel/Cargo.toml); `decode_compressed` uses `zstd::bulk::decompress(bytes, MAX_ENCODED_CHUNK_LEN)` (bounded; "zstd checks the size a frame declares before allocating, and stops at the capacity otherwise") — [crates/game_voxel/src/chunk/compression.rs:10-11,49-50](crates/game_voxel/src/chunk/compression.rs); a decompression-bomb test exists — [compression.rs:118](crates/game_voxel/src/chunk/compression.rs)
- `game_sim::Blocks(pub BlockRegistry)` resource: "`SimPlugin` does not insert it: the app provides the registry built from its content packs (server) or received from the server (client) before the first tick." — [crates/game_sim/src/world.rs:9-15](crates/game_sim/src/world.rs)
- `try_edit` reads `BREAKABLE`, `name(block).is_none()` (not in registry), `PLACEABLE`, `SOLID` of the support — [crates/game_sim/src/edit.rs:86-117](crates/game_sim/src/edit.rs); collision: `SOLID` blocks collide as full cubes, missing ids behave as `UNKNOWN_BLOCK` — [crates/game_sim/src/physics/collision.rs:31-74](crates/game_sim/src/physics/collision.rs); movement system takes `Res<Blocks>` — [crates/game_sim/src/physics/movement.rs:76](crates/game_sim/src/physics/movement.rs)
- Prediction-relevant constants are code `const`s: `EYE_HEIGHT`, `EDIT_REACH`, `EDIT_COOLDOWN_TICKS` — [crates/game_sim/src/edit.rs:17-24](crates/game_sim/src/edit.rs); player physics `PLAYER_HALF_WIDTH` … `FLY_MOMENTUM` — [crates/game_sim/src/physics/player.rs:28-70](crates/game_sim/src/physics/player.rs); no `SimRules` type exists (grep).

### Inferences
- A wrong registry on the client today mispredicts collision (`SOLID`), edit acceptance (`BREAKABLE`/`PLACEABLE`), meshing (`OPAQUE`) and shows wrong textures (appearances resolved against the wrong ids). The server stays authoritative, so the effect is rubber-banding and rejected edits, not corruption.
- Since `Blocks` must exist "before the first tick", the client's `SimPlugin` systems that read it must not run (or must find a placeholder) until the snapshot arrives; today the resource is inserted at app build.

### Gaps
- Whether `BlockRegistry` should gain `serde`/a snapshot type in `game_voxel` (lowest crate, allowed in `game_protocol`) or the snapshot type should live in `game_protocol` with plain fields is undecided.

## 5. `game_protocol` and `game_net`: messages, channels, limits

### Takeaway
Two root enums (`WorldToClient`, `ClientIntent`) and `MoveInput`; three registered channels (`WorldChannel`, input channel, `IntentChannel`) and four replicated components, in a fixed registration order. No pre-game channel, no hash or snapshot message, no fragment cap. The bounded-bytes pattern for `EncodedChunk` (bounds checked in a custom serde visitor before the only copy) is the model to reuse.

### Cited findings
- Exports: `ClientIntent`, `Edit`, `EditResult`, `VIEW_DISTANCE_MAX/MIN`, `MoveInput`, `ChunkPayload`, `EncodedChunk`, `MAX_CHUNK_PAYLOAD_LEN`, `PayloadTooLarge`, `WorldToClient` — [crates/game_protocol/src/lib.rs:7-15](crates/game_protocol/src/lib.rs)
- `game_protocol` deps: `game_voxel`, `serde`, `thiserror`; postcard/proptest/insta dev-only — [crates/game_protocol/Cargo.toml](crates/game_protocol/Cargo.toml); rules: "Only `serde`, `postcard`, `thiserror` and `game_voxel`"; "Everything is bounded: `Vec`/`String` have a maximum length checked at decoding"; "An encoded message fits in under 1200 bytes, except chunk data, which goes through the dedicated channel and is fragmented"; mandatory proptest round trip, byte golden, max encoded size; fuzz `fuzz/` "planned" — [crates/game_protocol/AGENTS.md](crates/game_protocol/AGENTS.md)
- `EncodedChunk` deserialisation: `deserialize_byte_buf` + visitor that refuses `len > MAX_CHUNK_PAYLOAD_LEN` before `to_vec` ("the bound is checked before the only copy") — [crates/game_protocol/src/world.rs:108-130](crates/game_protocol/src/world.rs); `MAX_CHUNK_PAYLOAD_LEN = MAX_COMPRESSED_CHUNK_LEN` — [world.rs:17](crates/game_protocol/src/world.rs)
- Goldens: `crates/game_protocol/tests/{edit_messages,move_input,world_to_client}.rs` and `tests/snapshots/*__golden_wire_format.snap`; `crates/game_net/tests/wire_format.rs` with `wire_format__golden_component_bytes.snap`, `wire_format__golden_registration_order.snap` (directory listings)
- Registration order: 1. `WorldChannel` (`OrderedReliable`, priority `WORLD_CHANNEL_PRIORITY = 0.5`, server→client); 2. `WorldToClient`; 3. `SimPos`, `SimVel`, `MoveState` replicate+predict; 4. `InputPlugin::<MoveAction>` + validators `validate_inputs`, `authorize_controlled_targets`; 5. `IntentChannel` (`OrderedReliable`, client→server) + `ClientIntent`; 6. `MoveAbilities` — [crates/game_net/src/protocol.rs:31-97](crates/game_net/src/protocol.rs)
- `game_net` AGENTS: "pre-game: registered with its first messages (N7)"; "A new channel or a change in reliability requires an ADR"; lightyear features without `compression_lz4`; "A different `protocol_id` gets no response from netcode: the client ends up in `ConnectionRequestTimedOut`, with no reason (checked by a test)" — [crates/game_net/AGENTS.md:7,12,15,20](crates/game_net/AGENTS.md)
- Receiving: `MessageReceiver<M>::receive()` within the frame; "lightyear clears unread messages in `Last`" — [crates/game_net/AGENTS.md:13](crates/game_net/AGENTS.md)
- No call to any fragment-size cap exists in `game_net`, `game_server` or `game_client` (grep for `fragment`/`max_fragmented` finds only shader code).

### Inferences
- A new pre-game channel must be registered **after** `MoveAbilities` (append-only), which changes the registration-order golden (⇒ `PROTOCOL_VERSION` 9 at least, changelog entry).
- Following ADR 0003's "one enum per (channel, direction)", N8 likely needs two new root enums (server→client pre-game, client→server pre-game) on one bidirectional channel, or two channels.
- The snapshot message is the second exception to "under 1200 bytes" and will be fragmented by lightyear; on 0.31.0 fragment reassembly is uncapped on the receiving side (#1808), which the client is exposed to from a hostile server — only X1 fixes that.
- zstd for the snapshot: `game_protocol` may not add `zstd` under its current AGENTS rule; compression/decompression could live in `game_voxel` (already has zstd) or `game_content`, with `game_protocol` carrying opaque bounded bytes plus declared sizes (the chunk pattern).

### Gaps
- Whether lightyear 0.31.0 can send an `OrderedReliable` message of tens of KiB to a link before any replication is enabled was not checked here (chunk messages of up to 65,825 bytes already go through `WorldChannel`, which suggests size is fine).

## 6. `game_server`: world registry, warning, join flow, chunk sending

### Takeaway
The server resolves the world registry at start-up (blocking, before the app runs), stores the content hash in `world_meta`, and warns when the world's ids differ from the content order; but it never sends the registry or the hash. The player and its chunk stream are created at `Add<Connected>`. Chunk bytes are encoded and compressed off the tick and cached; the same "build once, share bytes" model is what ADR 0012 wants for the snapshot.

### Cited findings
- `open_world_database(&config, opened, &content)`: opens `world.sqlite`, reads `block_names`, `assign_block_ids`, commits new rows, computes `content_hash(&blocks.registry)`, compares with `MetaKey::ContentHash` in `world_meta` (`ContentChange::{First, Same, Changed}`), stores it; blocking, start-up only — [crates/game_server/src/world/database.rs:145-228](crates/game_server/src/world/database.rs)
- `LoadedWorld.registry`: "The world's blocks, by the ids of its name table: the registry of the server **and** of the single player's client (ADR 0009)" — [database.rs:58-60](crates/game_server/src/world/database.rs); `DatabaseReport.content_hash: ContentHash` — [database.rs:79](crates/game_server/src/world/database.rs); logged at start — [database.rs:231-257](crates/game_server/src/world/database.rs)
- The warning (dedicated server only): `if world.registry != content { // ponytail: network clients build their registry from their own pack files, in content order, until they receive the server's (ADR 0012, step N8). warn!("this world's block ids differ from the content's order (blocks were added or removed since it was created): network clients will show and predict wrong blocks until the registry snapshot (ADR 0012, step N8)") }` — [crates/game_server/src/main.rs:97-105](crates/game_server/src/main.rs); then `insert_resource(Blocks(world.registry))` — [main.rs:107](crates/game_server/src/main.rs)
- Start-up order in `main.rs`: config → `add_server_plugins` → `load_core_pack(content_dir)` → `open_world` → `open_world_database` → `generate_world` → resources → `start_netcode` with `NetcodeConfig { protocol_id: PROTOCOL_ID, max_clients: config.max_players, .. }` and `ServerUdpIo` → `game_server::run` — [main.rs:86-138](crates/game_server/src/main.rs)
- Join flow: `enable_replication` inserts `ReplicationSender` on every new `LinkOf`; `spawn_player` on `Add<Connected>` (skipped while `Stopping`) spawns the player with `player_bundle` + `replicated_player(link, remote)` + `MoveAbilities`, and inserts `EditLimiter` and `ChunkStream` on the link; "ponytail: `Connected` stands in for `Ready` until the pre-game handshake (ADR 0012, step N7)" — [crates/game_server/src/session.rs:82-137](crates/game_server/src/session.rs)
- Server AGENTS: "Pre-game (ADR 0012, planned step N7; today the player is created at `Connected`): the player entity is created only after `Ready`; before that, any message outside pre-game is rejected and counted." — [crates/game_server/AGENTS.md:54](crates/game_server/AGENTS.md); `startup.rs` shared by both binaries ("Keep both binaries on these functions so the integrated server runs exactly the dedicated server's code") — [crates/game_server/AGENTS.md](crates/game_server/AGENTS.md) (Structure paragraph)
- Chunk sending: `ChunkStream` sends cached `ChunkData` nearest first under window + per-link byte token bucket; each chunk serialised once per revision and reused for all clients; generation/encoding on the server's own `TaskPool` — [crates/game_server/AGENTS.md](crates/game_server/AGENTS.md) (Streaming and tick bullets); acquire tasks check "block ids ... against the world's registry count" when restoring — same file (Acquire bullet)
- `game_persistence` stores the hash: `MetaKey::ContentHash` ("as `game_content::ContentHash` displays it: a change is logged") — [crates/game_persistence/src/request.rs:18-26](crates/game_persistence/src/request.rs); tables `world_meta`, `block_names` (migration `20261210120000_world.up.sql`); no `world_packs` table (grep)
- ROADMAP open item from the S4a-2 review: "decide whether the content hash is stored before or after the server really started (today: at open)" — [docs/ROADMAP.md:60](docs/ROADMAP.md)

### Inferences
- The snapshot can be built right after `open_world_database` (registry immutable for the process, ADR 0012:40), next to `DatabaseReport.content_hash`, and inserted as a resource holding `Arc<[u8]>` bytes; both binaries go through `startup.rs`, so building it there keeps solo and dedicated identical.
- `spawn_player` must move from `Add<Connected>` to a `Ready` handler; the `Stopping` guard, `FlightPolicy`, `EditLimiter`/`ChunkStream` insertion move with it. `handle_intents` and the input validators must refuse links not yet `Ready` (INV-02).
- After N8 the `main.rs:97-105` warning becomes obsolete.

### Gaps
- No server-side per-link pre-game timeout, refusal counter or session component exists to extend.

## 7. `game_client`: registry source, state machine, decoding, cache

### Takeaway
The client reads the `core` pack from its own `content_dir` and builds the registry in **content order** (standalone binary), inserts `Blocks` and `Appearances` at app build, and creates the terrain material at `Startup` from a `BlockTextures` resource resolved against that registry. There are no Bevy `States`, no loading state, no cache directory, and reconnection after a lost session is unsupported. Unknown ids in chunks are rejected at decode.

### Cited findings
- `build_app(settings, registry, textures, humanoid, content_dir, stop_requests)`: `// ponytail: the local core pack until the server sends its registry (steps N7, N8).` then `.insert_resource(Blocks(registry))`, `.insert_resource(Appearances::new(textures.appearances.clone()))`, `.insert_resource(textures)` — [crates/game_client/src/lib.rs:72-90](crates/game_client/src/lib.rs); `ClientCorePlugin` (headless-capable: network, prediction, chunks, meshing) "Needs the [`Blocks`] resource" — [lib.rs:41-62](crates/game_client/src/lib.rs)
- Standalone binary: `let registry = content::load_core_registry_from(&content_dir)?; let textures = content::load_block_textures(&content_dir, &registry)?;` before the app exists — [crates/game_client/src/main.rs:33-36](crates/game_client/src/main.rs)
- `load_core_registry_from`: "ponytail: the client reads the core pack itself until the server sends its registry snapshot (ADR 0012)" → `game_content::load_core_pack` (content order) — [crates/game_client/src/content.rs:19-31](crates/game_client/src/content.rs); `load_block_textures(content_dir, &registry)` → `load_core_appearances` + PNG decode → `BlockTextures::new` — [content.rs:45-70](crates/game_client/src/content.rs); `read_block_files` duplicated in three places, "This one goes away once the client receives the registry from the server (ADR 0012)" — [content.rs:103-106](crates/game_client/src/content.rs)
- Terrain material created in `Startup` from `Res<BlockTextures>`, which it then removes — [crates/game_client/src/terrain/material.rs:47,53-84](crates/game_client/src/terrain/material.rs); `BlockTextures { appearances: BlockAppearances, .. }` — [crates/game_client/src/terrain/textures.rs:61-62](crates/game_client/src/terrain/textures.rs)
- No `States`/`OnEnter`/`NextState`/`in_state` anywhere in `game_client/src` (grep, no matches).
- Connection: `ServerConnection` resource inserted → `connect`; UDP retries only until the first connection: "ponytail: only until the first connection. Reconnecting after a lost session needs the client's world and replicated entities reset; add it with the pre-game handshake (N7)." — [crates/game_client/src/net/connection.rs:72-88](crates/game_client/src/net/connection.rs)
- Chunk decoding: `decode_chunk(pos, payload, registry)` rejects any id `>= registry.len()` with `ChunkError::UnknownBlock` ("block id {} is not in the client's registry"), for both `Uniform` and decoded `Encoded` payloads — [crates/game_client/src/net/world_sync.rs:48-70](crates/game_client/src/net/world_sync.rs); `apply_world_messages` takes `Res<Blocks>` — [world_sync.rs:211-224](crates/game_client/src/net/world_sync.rs); `BlockChanged.block` is not checked against the registry (only the revision) — [world_sync.rs:280-300](crates/game_client/src/net/world_sync.rs)
- Client AGENTS: "The client loads the `core` pack (`src/content.rs`, `content/` folder, overridable with `VOXEL_CONTENT_DIR`) until it receives the registry snapshot from the server (ADR 0012)"; the block bar lists `PLACEABLE` blocks in registry order — [crates/game_client/AGENTS.md:31](crates/game_client/AGENTS.md)
- On-disk dirs: `dirs` is a client dependency, used only for `dirs::config_dir()` + `voxel-mmo/client.ron` — [crates/game_client/Cargo.toml:43](crates/game_client/Cargo.toml), [crates/game_client/src/settings/disk.rs:5,54](crates/game_client/src/settings/disk.rs); no cache directory exists (grep for `cache_dir`/`data_dir`: none). `std::env::var` is allowed only in `game_client/src/settings/` (INV-22) — [docs/INVARIANTS.md:29](docs/INVARIANTS.md)

### Inferences
- N8 forces a client "loading content" phase: `Blocks`, `Appearances`, `BlockTextures` and the terrain material can no longer be built before connecting; the texture array must be built after the registry arrives (from local appearance files resolved by name against the received registry), and the material must be created then instead of at `Startup`.
- Systems reading `Res<Blocks>` (sim, `apply_world_messages`, meshing, block bar) need either a run condition on a client state or `Option<Res<Blocks>>`; the server only streams after `Ready`, so no chunk should arrive earlier.
- The cache file I/O (read on announce, write after verification) must stay off the frame-critical path or be tiny; at a few KiB a synchronous read during the loading state is plausibly acceptable on the client (INV-09 concerns the server tick).
- A cache location under `dirs::cache_dir()` (+ `voxel-mmo/content/<hash>.bin`) would follow ADR 0020's `dirs` choice; a `VOXEL_*` override would have to go through `settings/` (INV-22).

### Gaps
- What the client should show/do for a server block with no local appearance (missing texture per ADR 0022:50 is the natural answer) is not written in any ADR.

## 8. `game` (integrated server) and LAN

### Takeaway
In solo the registry is shared by value before either app exists: `main.rs` opens the world and its database, clones `store.world.registry`, and builds the client with it; the server thread gets the same registry. So solo already uses the world's ids; N8's handshake would add a round trip on the crossbeam link but no correctness change. LAN guests are the case that needs N8.

### Cited findings
- `game/src/main.rs`: "Read once, for both sides, from the server's `content_dir`"; `open_world` → `open_world_database` "still before the client app: the world's block ids come from its own name table (ADR 0009), and the client must be built with the same registry as the server"; `let registry = store.world.registry.clone();` → `load_block_textures(&content_dir, &registry)` → `build_app(..., registry, textures, ...)` — [crates/game/src/main.rs:40-58](crates/game/src/main.rs)
- `WorldSettings.store`: resolved "before the client app is built ... so that the client gets the world's registry" — [crates/game/src/integrated.rs:56-59](crates/game/src/integrated.rs); server app inserts `Blocks(world.registry)` — [integrated.rs:246](crates/game/src/integrated.rs); crossbeam pair — [integrated.rs:128](crates/game/src/integrated.rs)
- Integrated test harness inserts `Blocks(store.world.registry.clone())` directly — [crates/game/src/integrated/tests.rs:57](crates/game/src/integrated/tests.rs)
- ADR 0018: single client code path; `Arc` sharing ruled out; LAN = UDP link added to the same server entity — [docs/adr/0018-integrated-server-solo-and-lan.md:18,61,82](docs/adr/0018-integrated-server-solo-and-lan.md)
- ROADMAP: LAN depends on N8 and X1 — [docs/ROADMAP.md:70](docs/ROADMAP.md)

### Inferences
- Options for solo: (a) full handshake with the snapshot pre-seeded in the client cache (or a cache hit by construction); (b) full handshake transferring the snapshot over crossbeam (cheap); (c) skip, keep the in-memory registry — contradicts ADR 0018's "single code path". (a)/(b) keep one code path; the client app would then be built before knowing the registry, which also removes the need to open the database before the window (ADR 0018 start-up order could stay as is).
- A LAN guest is a `game` or `game_client` process with possibly different local packs: exactly the N8 case.

### Gaps
- Nothing in the code or ADRs decides whether the solo client should still be pre-built with the registry after N8.

## 9. Workspace dependencies available

### Takeaway
Everything ADR 0012 names is already in `[workspace.dependencies]`: `blake3 1.8.9`, `zstd 0.14.5`, `postcard 1.2`, `dirs 7.0.0`, plus `lz4_flex 0.14.2`, `crossbeam-channel 0.5`, `proptest`, `insta`. No new crate is needed for N8.

### Cited findings
- `[workspace.dependencies]`: `lightyear = { version = "0.31", default-features = false }`, `serde 1`, `postcard = { version = "1.2", default-features = false, features = ["use-std"] }`, `zstd = { version = "0.14.5", default-features = false }`, `lz4_flex = { version = "0.14.2", ... }`, `ron 0.12.3`, `semver 1.0.28`, `blake3 = "1.8.9"`, `dirs = "7.0.0"`, `crossbeam-channel 0.5`, `thiserror 2`, `anyhow 1`, `proptest 1`, `insta 1`, `divan 0.1.21` — [Cargo.toml](Cargo.toml) (`[workspace.dependencies]` section)
- Users: `blake3` in `game_content` — [crates/game_content/Cargo.toml:25](crates/game_content/Cargo.toml); `zstd` in `game_voxel` — [crates/game_voxel/Cargo.toml](crates/game_voxel/Cargo.toml); `dirs` in `game_client` — [crates/game_client/Cargo.toml:43](crates/game_client/Cargo.toml)
- Dependency rules enforced by `cargo xtask deps-check` (`FORBIDDEN_DEPS`): `game_protocol`, `game_voxel`, `game_persistence`, `game_content` forbid Bevy; `game_client` forbids `game_persistence`, `game_worldgen`, `game_server`; `game_server` forbids `game_client` — [crates/xtask/src/main.rs:42-82](crates/xtask/src/main.rs); allowed edges: `game_protocol` → `game_voxel` only; `game_content` → `game_voxel`; `game_net` → `game_protocol`, `game_sim` — [AGENTS.md workspace map](AGENTS.md), [docs/ARCHITECTURE.md:46](docs/ARCHITECTURE.md)

### Inferences
- The snapshot type cannot reference `game_content` types from `game_protocol`; conversion snapshot ↔ `BlockRegistry` and hash verification belong in `game_content` (or the client), which both binaries can use.

### Gaps
- None.

## 10. Existing reports and notes relevant to N8 (summary only)

### Takeaway
The plan steps C3 (protocol) and C4 (net/server/client) are defined; item and tint additions are planned to extend the same snapshot. Nothing in the reports contradicts ADR 0012 except the earlier "client announces its hash" idea.

### Cited findings
- C3: "`game_protocol` | ADR 0012; `content_hash` in the handshake; bounded `RegistrySnapshot` message (number of entries, name length, declared size); `PROTOCOL_VERSION` + 1, changelog | Proptest round trip; insta golden of the bytes; decoder fuzz target; maximum size refused" — [reports/Modular content and voxel mods.md:217](reports/Modular%20content%20and%20voxel%20mods.md)
- C4: "`game_net`, `game_server`, `game_client` | Client 'loading content' state; snapshot sent if the hash differs; hash check, cache `cache/content/<hash>.bin`, `Ready`; server validation of any received `BlockId` | Client and server in the same process over an in-memory transport; tampered or oversized snapshot refused; reconnection served from the cache; `server-authority-review` review" — [same report:218](reports/Modular%20content%20and%20voxel%20mods.md); C5 assets later — [:219](reports/Modular%20content%20and%20voxel%20mods.md)
- Luanti model cited: all node definitions in one zstd-compressed blob (`TOCLIENT_NODEDEF`, `TOCLIENT_ITEMDEF`); "Known Packs" judged needless at first; snapshot size "a few tens of KiB (unmeasured estimate)" — [same report:90-97](reports/Modular%20content%20and%20voxel%20mods.md)
- Earlier minimal flow had "The client announces the `content_hash` of the last snapshot it has in cache" — [same report:92](reports/Modular%20content%20and%20voxel%20mods.md) (superseded by ADR 0012:35, server announces)
- Network plan: N7 = "`content_hash` (BLAKE3); `Session` state; hash announcement → `Ready` → player creation; typed refusal then `Disconnect`. Temporarily, the client compares the hash of its local pack"; acceptance "different hash ⇒ disconnection, the other client stays connected (checks #1812); no entity replicated before `Ready`"; N8 = "Bounded `RegistrySnapshot` and cache by hash ...; the client stops reading the local pack when networked" with acceptance "Tampered or oversized snapshot refused and not cached; reconnection served from the cache; fuzz" — [reports/Network server and procedural generation.md:147-148](reports/Network%20server%20and%20procedural%20generation.md)
- Item plan: I0 includes "client snapshot"; snapshot = items in `ItemTypeId` order with name, `max_stack`, `places`, `tool`, `durability.max`, ...; they enter the content hash — [reports/Item system.md:43](reports/Item%20system.md), [research_notes/Item system/item_data_model.md:459-509](research_notes/Item%20system/item_data_model.md); open: where the item registry lives given `game_sim`/`game_protocol` need `ItemTypeId` and `game_voxel` is the lowest crate — [item_data_model.md:540-541](research_notes/Item%20system/item_data_model.md)
- Plants (G4): plant gameplay file "hashed and synced"; appearance (render kind, tint, wind) "overridable by texture packs and outside the content hash" — [reports/Grass as plant blocks.md:63](reports/Grass%20as%20plant%20blocks.md)
- Integrated server notes: Minecraft's integrated server goes "through the same packet pipeline" for the local connection — [research_notes/Integrated server solo and LAN/integrated_server.md:27](research_notes/Integrated%20server%20solo%20and%20LAN/integrated_server.md)
- Earlier codebase map (Persistence research) also noted the handshake as N7 work: "`content_hash` on both sides and refuse/log a mismatch (N7's temporary 'compare local pack hash')" — [research_notes/Persistence/codebase_map.md:269](research_notes/Persistence/codebase_map.md)
- `research_notes/Content file layout/content_file_layout.md` has nothing on sync or hashing beyond Veloren's asset cache (grep).

### Inferences
- N8's scope as planned = C3 + C4 + (unbuilt) N7. I0, ADR 0019 tints and `SimRules` will each extend the snapshot later; designing the snapshot with those in mind avoids three successive format changes.

### Gaps
- No measured snapshot size exists anywhere.

## 11. Concrete gaps to close for N8, and tests affected

### Takeaway
Missing: the whole pre-game handshake (N7), the snapshot type and its bounded codec, the pre-game channel/messages, the server `Session` component and `Ready`-gated spawn, the client loading state with deferred registry/texture/material construction, the on-disk cache, a tolerant appearance resolver, fragment-cap/X1 hardening (out of N8's reach on 0.31.0). Several test harnesses insert `Blocks` directly on both sides and would need to go through (or bypass) the handshake.

### Cited findings (what does not exist, verified by grep over `crates/`)
- No `RegistrySnapshot`, `ContentHash` announcement, `Ready`, `Session`, `AwaitingContent` or pre-game type in `game_protocol`, `game_net`, `game_server`, `game_client` (grep for `content_hash|Session|AwaitingContent|Ready|pre-game` finds only the `game_content` hash, persistence's `MetaKey::ContentHash`, the server's `DatabaseReport`, and comments/AGENTS notes marking it planned) — e.g. [crates/game_net/AGENTS.md:12](crates/game_net/AGENTS.md), [crates/game_server/src/session.rs:97](crates/game_server/src/session.rs), [crates/game_client/src/net/connection.rs:88](crates/game_client/src/net/connection.rs)
- No serde on `BlockDef`/`BlockRegistry`/`BlockFlags` — [crates/game_voxel/src/registry.rs:13-83](crates/game_voxel/src/registry.rs)
- No name length cap — [registry.rs:159-168](crates/game_voxel/src/registry.rs)
- No `fuzz/` directory — [crates/game_protocol/AGENTS.md](crates/game_protocol/AGENTS.md), [docs/INVARIANTS.md:9](docs/INVARIANTS.md)
- No fragment cap configured; lightyear 0.31.0 lacks #1808 — [docs/adr/0003-networking-stack.md:78,91](docs/adr/0003-networking-stack.md)

Places where the client assumes its own pack order (content order):
- [crates/game_client/src/main.rs:34-35](crates/game_client/src/main.rs) (`load_core_registry_from`, `load_block_textures`)
- [crates/game_client/src/content.rs:15-31](crates/game_client/src/content.rs) (`load_core_registry`, `load_core_registry_from`)
- [crates/game_client/src/lib.rs:87-90](crates/game_client/src/lib.rs) (`Blocks(registry)` inserted at build)
- [crates/game_client/src/terrain/material.rs:47-84](crates/game_client/src/terrain/material.rs) (material at `Startup` from a pre-resolved `BlockTextures`)
- [crates/game_content/src/appearance.rs:199-235](crates/game_content/src/appearance.rs) (strict per-registry appearance resolution: fails on a registry with blocks unknown locally)
- Server-side reminder of the assumption: [crates/game_server/src/main.rs:97-105](crates/game_server/src/main.rs)

Tests and goldens likely affected:
- `crates/game_net/tests/snapshots/wire_format__golden_registration_order.snap` (new channel/messages appended) and `crates/game_net/tests/client_server.rs` (in-memory client+server).
- New `crates/game_protocol/tests/<pre_game>.rs` + snapshot golden; `PROTOCOL_CHANGELOG.md` v9 entry.
- `crates/game_server/tests/connection.rs` builds server and client apps and inserts `Blocks(registry)` on both — [connection.rs:166,195](crates/game_server/tests/connection.rs); every test that expects a player/chunks right after `Connected` would need the client to complete the handshake.
- `crates/game_client/src/net/tests.rs` uses a bare `NetServerPlugin` server (not `game_server`) and inserts `Blocks` on both apps — [crates/game_client/src/net/tests.rs:61-96](crates/game_client/src/net/tests.rs); `net/tests/streaming.rs`, `net/tests/edits.rs` depend on it.
- `crates/game_client/src/net/world_sync.rs` unit tests use `load_core_registry()` — [world_sync.rs:418-485](crates/game_client/src/net/world_sync.rs).
- `crates/game/src/integrated/tests.rs` inserts `Blocks(store.world.registry.clone())` — [tests.rs:57](crates/game/src/integrated/tests.rs).
- `crates/game_content/src/content_hash.rs` tests (encoding vs postcard) if the hashed encoding changes (`CONTENT_HASH_VERSION` 2).
- `crates/game_server/src/world/database/tests.rs:82` asserts `report.content_hash == content_hash(&core)`; `game_persistence` tests use `MetaKey::ContentHash` — [crates/game_persistence/src/database/tests.rs:256](crates/game_persistence/src/database/tests.rs).
- ADR 0012 confirmation tests to add: tampered snapshot refused and not cached; reconnection from cache; over-cap refused without allocation; two clients, one refused, the other stays connected (#1812); no entity replicated before `Ready`.

### Inferences
- Order of work suggested by the code: (1) snapshot type + bounded codec + hash verification in pure crates (`game_voxel`/`game_content`/`game_protocol`, testable without Bevy); (2) pre-game channel and messages in `game_net` (registration golden, v9); (3) server `Session` + `Ready`-gated spawn + pre-game rejection/timeout; (4) client loading state, deferred `Blocks`/textures/material, cache; (5) migrate the three test harnesses. Each is under the AGENTS "< 400 lines" PR guideline only if split this way.
- Reconnection (client world reset) is coupled to the handshake by the connection.rs ponytail and will likely be asked for in the same area.

### Gaps
- Whether lightyear 0.31.0 lets the server `Disconnect` a single link reliably (#1812) is still unverified in this codebase; ADR 0014's deviations avoid disconnects for that reason ([docs/adr/0014-server-pushed-chunks.md:116-117](docs/adr/0014-server-pushed-chunks.md)), so the "mismatch ⇒ Disconnect" rule of ADR 0012 has no working precedent here.
