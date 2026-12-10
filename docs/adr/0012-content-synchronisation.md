---
status: Proposed
date: 2026-12-07
decision-makers: project owner
consulted: Claude agent (report `reports/Modular content and voxel mods.md`)
---

# ADR-0012: The server sends the client a hash-verified registry snapshot, never code

> Direction approved by the owner on 2026-12-07. Status left at "Proposed": to be moved to "Accepted" after review.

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

> Direction approved by the owner on 2026-12-07: they asked for the server, networking and procedural generation, and trust the research (`reports/Network server and procedural generation.md`). Status still "Proposed".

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
- Hash algorithm: BLAKE3 proposed (`blake3` 1.8.9, verified on crates.io on 2026-12-07); SHA-256 (`sha2` 0.11.3, verified the same day) remains acceptable. To be confirmed.
- Exact caps (decompressed size, name length): to be set at step C3.
- Actual size of a snapshot of a few hundred blocks: estimate, to be measured.
- Luanti `networkprotocol.h` (`TOCLIENT_NODEDEF`, `TOCLIENT_ANNOUNCE_MEDIA`) and `lua_api.md`; minecraft.wiki *Registry data*, *Packets*; Hytale *Modding Strategy* (2025-11) and *Update 7* (2026-10, declared asset sizes).
