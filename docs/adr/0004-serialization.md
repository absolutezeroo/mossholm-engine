---
status: Accepted (2026-12-23)
date: 2026-12-07
decision-makers: project owner
---

# ADR-0004: postcard serialisation, bitcode reserved for the measured hot path, bincode forbidden

## Context and problem statement

We need a compact binary format for network messages and a format for persisted data. None of the common compact formats is self-describing: versioning is our responsibility.

## Decision drivers

- Size on the wire and speed.
- Default format of the networking libraries (less glue).
- Maintenance of the crate.
- Risk of silent corruption when the format evolves.

## Considered options

1. **postcard 1.2** (Nov. 2026): default of lightyear and bevy_replicon, varint, usable without std.
2. bitcode 0.6.9 (latest version: Dec. 2025). The most compact in the *rust_serialization_benchmark*: about 26% smaller than postcard on the mk48 dataset and about 12% on minecraft_savedata, with serialisation 2.5 to 3.6 times faster.
3. rkyv 0.8: zero-copy, very fast deserialisation, but larger bytes.
4. bincode: **unmaintained**. 3.0.0 (2025-12-16) is a "tombstone" release that announces the end of the project. There is a fork, bincode-next.
5. Manual bit-packing for a few critical messages.

## Decision

- **postcard** for all network messages (the libraries' default).
- **bitcode** or manual bit-packing only for the most frequent components, **after measuring** bandwidth, through the networking library's custom serialisation hook.
- **bincode forbidden** (`deny.toml`).
- Persistence: relational data in SQL (ADR 0006), chunk blobs in the format of ADR 0005 compressed with zstd. rkyv to be re-evaluated if chunk loading becomes a bottleneck.

Versioning rules (INV-06):
- `PROTOCOL_VERSION` is exchanged at handshake; a different version leads to a clean rejection with a message.
- postcard encodes the variant **index** and the field **order**. Variants are added at the end, never reordered, and every change increments the version.
- `#[serde(default)]` and `Option` offer **no** forward compatibility with postcard.
- No `usize` on the wire. Positions are quantised: fixed-point coordinates (for example 1/256 of a block, relative to the chunk), angles on 8 to 16 bits. The server simulates on the quantised values.
  - Clarified by ADR 0007 (2026-12-07): the "1/256" example is too coarse. The simulation uses `i32` values in 1/4096 of a block, sent as they are (world coordinates, postcard varint), and the yaw of inputs is a `u16`.
- A golden test (insta) of the bytes of every variant detects any unintended format change.

**Note of 2026-12-07** (report `reports/Network server and procedural generation.md`; direction approved by the owner on 2026-12-07, who asked for the server, networking and procedural generation and trusts the research):
- Confirmed in the code of lightyear 0.31.0: its default serialisation is postcard through serde. Our messages register without an adapter; lightyear adds its own header (message identifier, channel), which our goldens do not cover.
- The `game_voxel` types that go on the wire (`BlockPos`, `ChunkPos`, `SubBlockPos`, `BlockId`, `Face`, `ChunkRevision`) get `Serialize`/`Deserialize` (serde, without Bevy: INV-11 respected). They are then reused as they are in `game_protocol` instead of being copied. Their postcard encoding is part of the goldens: reordering their fields is a format change (INV-06).
- The bytes of a chunk do not go through serde: they keep the codec of ADR 0005 and are carried as a bounded opaque payload (ADR 0005, note of the same day; ADR 0014).

> Summary: in the context of a non-self-describing binary protocol, facing the risk of silent desynchronisation, we choose postcard with an explicit version and golden tests to stay simple and compatible with the libraries, accepting that we manage compatibility ourselves, without schema evolution.

### Consequences

- Every PR that touches the format updates the golden, the version and the changelog. Check: `cargo xtask protocol-check`.
- The save format (chunk blobs) has its **own** version number, separate from the protocol.

### Confirmation

Golden tests + round-trip proptests + decoder fuzzing. Revisit the decision if measured bandwidth exceeds the budget and bitcode brings a gain of more than 20% on real messages (the benchmark does not cover small messages of a few tens of bytes).

## Pros and cons of the options

### postcard
- Pro: ecosystem default, compact, maintained.
- Con: slower and larger than bitcode.

### bitcode
- Pro: the most compact, fast, compresses well.
- Con: no release in 2026 at the time of the research, custom integration needed.

### rkyv
- Pro: zero-copy, ideal for reading data from disk.
- Con: larger payload, more complex API.

## Open points and references

- Measure the real size of state messages (a few tens of bytes) with postcard and bitcode.
- *rust_serialization_benchmark* (updated in August 2026); bincode 3.0.0 README; crates.io.
