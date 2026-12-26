---
status: Accepted (2026-12-23)
date: 2026-12-07
decision-makers: project owner
consulted: Claude agent (report `reports/Modular content and voxel mods.md`)
---

# ADR-0012: The server sends the client a hash-verified registry snapshot, never code

> Direction approved by the owner on 2026-12-07. Accepted on 2026-12-23.

## Context and problem statement

`game_sim` runs on both sides for prediction (INV-05): the client must therefore have **exactly** the same block flags as the server, otherwise collision and editing diverge. With packs (ADR 0009, 0011), content can change from one server to another without the code changing. We must decide how the client obtains the registry, how a mismatch is detected, what flows (and what never flows) to the client, and where this fits in the handshake.

## Decision drivers

- Exact equality of the tables between client and server (prediction).
- Security: the client receives untrusted bytes from a possibly hostile server, and vice versa.
- Cost of repeated connections (cache).
- Separation between the version of the **format** (`PROTOCOL_VERSION`) and the version of the **content**.
- No third-party code executed on the players' machines.

## Considered options

1. **The server sends a registry snapshot; the client verifies it by hash and caches it.**
2. The client reads its own pack files, the handshake only compares a hash.
3. Minecraft's "Known Packs" mechanism: a client that already has a known pack does not receive its data.

## Decision

Chosen option: **1**.

- **Content hash**: `content_hash: [u8; 32]`, BLAKE3 of the canonical encoding of the definitions in id order: a `CONTENT_HASH_VERSION` byte followed by the postcard encoding of the list (name, flags, colour, later texture key). It is computed by `game_content::content_hash` (ADR 0010), on both sides, over the **definitions** and not over the received bytes: the hash does not change if the transport changes. Built from `Vec`s, never from a `HashMap`: reproducible, usable in determinism tests.
- **Handshake**: after the `PROTOCOL_VERSION` check, the server announces its `content_hash`. If `cache/content/<hash>.bin` exists on the client side and its recomputed hash matches, the client uses it; otherwise it requests the snapshot. Announcing on the server side (rather than the client side) lets the client keep the snapshots of several servers in its cache.
- **`RegistrySnapshot`** (`game_protocol` message): the definitions in id order, encoded with postcard then compressed with zstd, preceded by their **declared compressed and decompressed sizes**. Caps checked before any allocation: number of entries ≤ 65,536, bounded name length, bounded decompressed size (values to be set at step C3). The client decompresses with a reader bounded by the declared size, decodes without panicking (typed error), rebuilds the `BlockDef`s, goes through `BlockRegistry::new` (air first, valid names, no duplicate), recomputes the hash and compares it with the announcement **before** using it or writing it to the cache. Any mismatch disconnects with a typed error.
- Supplemented by ADR 0019 (2026-12-08): the snapshot also carries the blocks' tint fields and the per-biome tint table (names and colours, never the climate or the generation rules); they are part of the content hash.
- **The client receives the server's flags.** In networked play, its registry comes **only** from the snapshot, never from its own files. The client's local reading of the `core` pack is reserved for the local demo loop, as long as there is no server.
- **Pre-game state**: the client goes through a "loading content" state before any replication of chunks or entities, then sends `Ready`. Transport: a dedicated reliable channel or pre-game messages (see open points). The snapshot is built and compressed **once** at server startup, then its bytes are reused for each client; nothing heavy in the tick (INV-09).
- **Registry immutable for the life of the server process**: changing content requires a restart, hence a reconnection of the clients.
- **Server validation**: any `BlockId` received from a client (for example in an edit) is checked by the registry (`name(id)` / `flags(id)`), never indexed directly (INV-03).
- **Never code to the client.** The snapshot contains only data; the Wasm modules of ADR 0013 stay on the server. An exception (shared, predicted code) requires its own ADR.
- **Binary assets, later (step C5)**: manifest (path, hash, size); the client only requests the hashes missing from its cache; **allowlisted** formats; per-file and total caps, **declared in advance**, the client cuts off a server that sends more than declared; hash verified before caching; sent outside the tick; optional HTTP mirror. The details will be set by an amendment to this ADR when it is implemented.
- **At implementation time (steps C3, C4)**: new messages and a new channel or new handshake semantics, hence `PROTOCOL_VERSION` + 1, an entry in `PROTOCOL_CHANGELOG.md`, golden tests, round-trip proptest, a fuzz target for the decoder (INV-06). This ADR covers the new channel.

> Summary: in the context of a predicted simulation that requires identical block tables on both sides, facing content that varies with the server's packs, we choose to send the client a registry snapshot, bounded, compressed, verified by a BLAKE3 hash and cached by hash, to get byte-identical flags without ever sending code, accepting a pre-game state and a transfer on the first connection.

### Consequences

- Positive: prediction uses the same flags as the server by construction; a modified client cannot "believe" other flags without mispredictions, and the server stays the authority.
- Positive: subsequent connections to the same content are served from the cache.
- Positive: `PROTOCOL_VERSION` only moves if the format changes; a content change only requires a new hash.
- Negative: a pre-game state and one more message in the handshake; a transfer of a few tens of KiB on the first connection (unmeasured estimate).
- Code and agents: new invariant INV-17 (never code to the client) in `docs/INVARIANTS.md`; terms "content hash" and "registry snapshot" in `docs/GLOSSARY.md`. Any change to the handler goes through the `server-authority-review` skill and the `reviewer` subagent.

### Confirmation

- Round-trip proptest of `RegistrySnapshot`; insta golden of the bytes; fuzz target for the decoder; a snapshot beyond the caps rejected without allocation.
- Client + server test in the same process (in-memory transport): tampered snapshot (wrong hash) rejected and not cached; reconnection served from the cache.
- Determinism test: same set of packs ⇒ same `content_hash`.
- To be called into question if the snapshot exceeds a few MiB (chunked sending or a "Known Packs"-style mechanism would then be needed).

## Amendment (2026-12-07): our own `Session` state, the player created after `Ready`

> Direction approved by the owner on 2026-12-07: they asked for the server, networking and procedural generation, and trust the research (`reports/Network server and procedural generation.md`). Accepted on 2026-12-23.

Finding, read in the lightyear source code at tag `0.31.0` (verified on 2026-12-07): **lightyear has no pre-game phase**. The lifecycle goes through observers: `On<Add<LinkOf>>` (new link), `On<Add<Connected>>` (valid connection), then `Disconnected`. The official example insists on reacting to `Connected`, "*because there is no guarantee that the connection request we received was valid*". Its `ProtocolCheckPlugin` does not disconnect (ADR 0003, amendment of the same day).

Decision: the handshake happens in two stages.
1. **Format**: `PROTOCOL_VERSION` goes into netcode's `protocol_id`, which rejects an incompatible client before the connection (ADR 0003).
2. **Content, our `Session` state** *(planned)*, a component set by the server on the link entity:
   - on `Add<Connected>`, the session moves to `AwaitingContent` and the server announces its `content_hash` on the pre-game channel (`OrderedReliable`, ADR 0003);
   - the client answers from its cache or requests the `RegistrySnapshot`, verifies it (recomputed hash) then sends `Ready`;
   - only then does the server create the player entity (`Replicate`, `PredictionTarget` for its owner, `ControlledBy`) and start streaming chunks (ADR 0014). The client therefore never receives an entity or a chunk that it does not yet know how to decode;
   - any mismatch produces a typed rejection then a `Disconnect` of the offending client only (to be checked by a two-client test, because of bug #1812 in 0.31.0);
   - before `Ready`, any non-pre-game message is rejected and counted (INV-02); a client that stays in pre-game beyond a bounded delay is disconnected (delay to be set).

This settles the "dedicated channel or pre-game messages" point: pre-game messages on the pre-game channel.

**Accepted temporary deviation (step N7 of the plan)**: as long as the `RegistrySnapshot` does not exist (step N8), the client compares the hash of **its local pack** with the announced hash, and the server rejects it on mismatch. This goes against the rule "in networked play, the client's registry comes only from the snapshot" above, and it ends with step N8, where the client stops reading the local pack in networked play.

Confirmation: same content ⇒ same hash; different hash ⇒ disconnection, the other client stays connected; no entity replicated before `Ready` (in-memory tests, step N7).

## Amendment (2026-12-12): the registry snapshot, its checks and its cache (step N8)

> Decisions D1 to D17 of `reports/Registry sync N8.md` accepted by the owner on 2026-12-12, as recommended there. Accepted on 2026-12-23.

**N7 is folded into N8 (D1).** The `Session` state of the amendment of 2026-12-07 was never built: the server still creates the player at `Connected`. N8 builds it first; the temporary deviation of that amendment (the client compares its local pack's hash and answers `Ready`) is the shim that keeps the game playable between N8's branches, and it ends with N8 (branch N8-6), when a networked client stops reading its local pack.

**Wire (D7, D8).** One bidirectional `PreGameChannel` (`OrderedReliable`, `rtt_resend_min_delay` of 100 ms: lightyear 0.31.0 does not resend while the resend delay is zero, which it is before the first pong), registered after every existing channel and message. Server to client: `PreGameToClient { Announce { content_hash }, Snapshot(RegistrySnapshot), Refused(RefusalReason) }`; client to server: `PreGameToServer { RequestSnapshot, Ready { content_hash } }`; `RefusalReason { Timeout, Violation, Stopping, HashMismatch }`. The snapshot is one message (lightyear fragments it); application-level parts only if it ever nears its cap. `PROTOCOL_VERSION` 8 → 9 in the one branch that adds all of them.

**The payload is the hash preimage (D4, D5, D6, D10).** `RegistrySnapshot { decompressed_len: u32, payload }`, zstd over the content preimage: the `CONTENT_HASH_VERSION` byte, then the canonical postcard of today's hashed definitions (per block: name, flags, map colour). Ids are implicit (position = id: the world table is dense, `assign_block_ids` refuses gaps). The client re-encodes what it decoded, requires byte equality with the preimage (`NonCanonical` otherwise), then hashes: the hash is a function of the definitions, as this ADR requires, and the cache file is byte for byte what was verified. **BLAKE3-256** is confirmed (already in the tree; SHA-1 is broken, SHA-256 slower). A layout change of the preimage bumps `CONTENT_HASH_VERSION` (and `PROTOCOL_VERSION`); an insta golden of the preimage bytes, watched by `cargo xtask protocol-check`, enforces it. N8 sends only today's definitions: tints, item types (amendment of 2026-12-08), behaviours and `SimRules` each join later with one bump of both versions (postcard has no forward compatibility, ADR 0004).

**Caps (D9).** Sizes are protocol constants, because lightyear 0.31.0 drops an over-cap message silently (#1815), so the server must know the client's limit: preimage ≤ `MAX_SNAPSHOT_LEN` (4 MiB) decompressed, payload ≤ `MAX_SNAPSHOT_COMPRESSED_LEN` (4 MiB), block names ≤ `MAX_BLOCK_NAME_LEN` (96 bytes, also at pack load), flag bits within `BlockFlags::KNOWN`, at most 65,536 blocks. The server checks its own built snapshot against them at start-up (it refuses to start, pointing to a chunked transfer). Timeouts and limits are tunables: server pre-game timeout (30 s, in ticks) and violation limit (4) in `server.ron`, client pre-game timeout (60 s) and cache budget (32 MiB) in `client.ron`.

**Client checks, in order.** State (`Snapshot` only after our `RequestSnapshot`, once; `Announce` once; one out of turn is ignored, logged at `debug`: it cannot change what was verified; after a failed check or `Refused`, nothing more is read from the connection), payload length in a bounded visitor before any copy, `decompressed_len` within its cap, zstd with exactly the declared length, the version byte, a bounded postcard decode with no trailing bytes, structure (`BlockRegistry::new`, names, flags), canonical re-encoding, BLAKE3 against the announced hash; only then is anything installed, and on a networked client `Blocks` is built from a verified snapshot only. Each failure is a typed `SnapshotError`, a disconnection with its reason, and nothing written to the cache. The snapshot decoder faces hostile servers: the no-panic rules of INV-03 extend to it (D17: `clippy::indexing_slicing` on its module).

**Unknowns (D11).** A block with no local appearance keeps the **server's flags** (prediction and culling) and is drawn with the missing-texture layer tinted by its map colour, logged once per name (this closes ADR 0009's "magenta?" point: appearances resolve tolerantly, local extras are ignored). A block id outside the snapshot, in a chunk palette or a `BlockChanged`, is invalid server data: typed error and disconnection.

**Server side.** One snapshot per session (a second `RequestSnapshot` is ignored and counted); `Ready` accepted once, in `AwaitingContent`, with the server's hash; any `ClientIntent` before `Ready` dropped and counted; any pre-game message after `Ready`, past the violation limit, or a session still waiting past the timeout → `Refused`. **Refusal under #1812 (D12):** the server sends the typed `Refused`, ignores the link from then on and attempts `Disconnect`; correctness rests on the client disconnecting itself on `Refused`. A two-client test checks the other client keeps playing. The snapshot bytes are built once at start-up: a send is a copy, never a rebuild.

**Single player (D13)** runs the same handshake over its in-memory link (ADR 0018: no `Arc` shortcut for the host); every solo session tests the path LAN guests take.

**Cache (D2, D3, D14).** `RequestSnapshot` is in the protocol from the start and the server sends the snapshot only on request, so the cache adds no byte to the wire and comes last (branch N8-7), droppable. Key: the content hash alone (the file is the preimage, self-versioned by its first byte). File `dirs::cache_dir()/voxel-mmo/content/<64 hex digits>.bin`, named only from our own hash formatting; written after verification through a temporary file and a rename; read with its hash recomputed against its name, then checks 4 to 7; a bad file is deleted and the snapshot requested; least recently used eviction under the budget; every cache failure means "request the snapshot", never a disconnection; folder override in `client.ron`. Keying by hash tells a server whether the client saw that content before: empty for `core` worlds, to be revisited at C5 or X1.

**Fuzzing (D15).** No `fuzz/` crate in N8 (the toolchain is pinned stable): a proptest "arbitrary bytes never panic and never allocate past a cap" covers the snapshot decoder; cargo-fuzz targets for every decoder of peer data (snapshot, chunks, intents) come with X1, before any untrusted peer can reach them.

**Later (D16).** Reconnecting inside one client process (a world reset) is its own step; N8 tests "served from the cache" with a second client app sharing the cache folder.

Confirmation: no entity replicated and no chunk sent before `Ready`; a wrong hash refused; a world whose ids differ from the content's order is played with the server's ids; a tampered snapshot disconnects with its reason; a chunk with an id past the snapshot disconnects; client and server built from the same snapshot bytes simulate identically; two clients, one refused, the other keeps playing (in-memory tests, branches N8-3 to N8-6).

## Amendment (2026-12-23): a login refused after `Ready` is told (protocol v15)

`Ready` starts the join, which may still be refused: the identity already plays, its rows cannot be read or take too long, the world no longer saves. The server only counted these refusals, so the client waited on its loading screen for ever. They now take the path of the handshake's refusals: `Refused(RefusalReason)` on the `PreGameChannel`, then the quarantine. `Refused` may therefore follow `Ready`; a client already reads this channel every frame, in game too. Four reasons are appended, `AlreadyPlaying`, `NotSaving`, `PlayerUnavailable` and `PlayerLoadTimeout`: what the player can act on, the precise cause staying in the server's log.

The client's `pre_game_timeout_ms` covers its whole entry, until its player is in the world: a server that says nothing never holds it for ever.

Refuse-new stays (INV-28): a player back before the server noticed the loss of its last connection is refused, told to wait a few seconds, never given the running session.

## Amendment (2026-12-26): a server sends its packs' files (protocol v39, step C5)

The owner's decision of 2026-12-26: a player who joins a server with packs it does not have gets their files without being asked, with a progress bar and a Cancel on the loading screen.

**What travels** is data alone, named by `game_content::assets`: each world pack's `pack.ron`, its `block_tags/` and `screens/` (`ron`), each `blocks/` file reduced to the tags it names, and under `assets/` the `animations`, `blocks`, `items`, `lang`, `particles`, `screens`, `skies`, `ui` (`ron`) and `textures` (`png`, `mossmeta`). Never a program, a shader, a font or a model, and no name Windows gives to a device. What else a definition says (mining, loot, the components of a block, the `items/`, `bodies/` and `skies/` definitions) stays on the server, as the amendment of 2026-12-08 asks: the client has it, as far as it needs it, from the registry snapshot. No link is followed when the server reads its packs. At most 4096 files, 1 MiB each, 64 MiB together, 160 bytes a path; past a cap the server does not start.

**Wire**, on `PreGameChannel`. `Announce` ends with `assets`, the BLAKE3 hash of the server's list (path, length and hash of each file, in path order), `None` when it has none. A client then sends `RequestManifest`; the server answers `Manifest` (postcard under zstd, at most 1 MiB). The client checks its hash, then asks once, by `RequestAssets` (one bit a file, at most 512 bytes), for the files neither its own content nor its cache holds; the server sends them in the list's order as `AssetPart { file, offset, bytes }`, 16 KiB at most. With all of them, the client asks for the snapshot as before.

**Bounds on the server.** The files are read once at start-up. Each request is taken once a link; another is a violation. At most `streaming_bytes_per_tick` go out a tick, and nothing while `streaming_burst_bytes` of the channel are not confirmed (`game_net::UnconfirmedBytes::pre_game`, apart from the chunks' count). The link's deadline grows by the bytes it asked at 4 KiB a tick.

**Bounds on the client.** A file is written only once its hash is the list's; a path the list may not hold is refused before anything is joined to it; a block texture's size is read from its header before it is decoded, and the sky's pictures are decoded once each and bounded together. A pack's manifest is checked, and its id held to its folder's name, before either is joined to a path. Files are kept by hash under `server_files_cache_mb`, pruned when a download starts and ends; only a list or a part the client was waiting for starts `pre_game_timeout_ms` again, and no snapshot is taken before it was asked for. The files are compared, written and laid out off the main thread; each part is checked as it arrives. When a file differs from the client's own, the session reads its packs from a new folder built for it: the server's files, plus what the client has of those packs that no server sends (models, items). Screen pictures are read from it through the `session` asset source. A character or an item that needs a file no server sends does not keep the player out: the client's own characters stay, and only the looks that need that file are left out. The folder is removed once nothing holds it (half written, not drawn, or left), and on leaving the client reads its own content again.

**Accepted.** The files are cached by hash across servers, so a server can learn whether this client already holds a given file, from whether it asks for it. The files are pack data any player of that pack has; no cache is kept apart by server.

**Not covered**: a server's menus and theme (the title stays the program's), and models, player characters and emotes, which need their own checks before they travel.

## Pros and cons of the options

### 2. The client reads its own packs
- Pro: nothing to transfer.
- Con: the player must install the same packs as each server; a file mismatch breaks prediction; the hash only observes the failure.

### 3. "Known Packs"
- Pro: avoids transferring the `core` data the client already knows.
- Con: unnecessary optimisation at first, the per-hash cache already makes subsequent connections free.

**Amendment (2026-12-08, English, ADR 0023):** the registry snapshot also carries item types (name, `ItemTypeId`, client-relevant sections: stack, durability max, tool, places, equip slot, timings); server-only sections (scripts, loot, fuel, economy) are never sent.

## Open points and references

- ~~**Not verified**: how lightyear 0.31 handles custom handshake data and a pre-game state before replication.~~ Verified on 2026-12-07: lightyear does not provide them (see the amendment below).
- ~~Hash algorithm: BLAKE3 proposed (`blake3` 1.8.9, verified on crates.io on 2026-12-07); SHA-256 (`sha2` 0.11.3, verified the same day) remains acceptable. To be confirmed.~~ BLAKE3-256 confirmed (amendment of 2026-12-12).
- ~~Exact caps (decompressed size, name length): to be set at step C3.~~ Set by the amendment of 2026-12-12.
- Actual size of a snapshot of a few hundred blocks: estimate, to be measured.
- Luanti `networkprotocol.h` (`TOCLIENT_NODEDEF`, `TOCLIENT_ANNOUNCE_MEDIA`) and `lua_api.md`; minecraft.wiki *Registry data*, *Packets*; Hytale *Modding Strategy* (2025-11) and *Update 7* (2026-10, declared asset sizes).
