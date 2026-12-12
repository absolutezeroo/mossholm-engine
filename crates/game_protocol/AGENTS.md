# game_protocol: local rules

This crate describes the wire format. It is read by code exposed to the Internet: every incoming byte can be hostile.

- **No Bevy, no I/O.** Only `serde`, `postcard`, `thiserror` and `game_voxel`. Must remain fuzzable on its own. The LAN token exchange (`src/lan.rs`, step LAN-2, protocol v10: plain TCP outside lightyear) has its own codec, `encode_*`/`decode_*` returning `Result<_, LanWireError>`: bounded before decoding, no trailing bytes, the magic checked; its golden is the exact bytes asserted in `tests/lan_golden.rs`. LAN discovery (`src/lan/discovery.rs`, step LAN-3, protocol v11): one `LanAnnouncement` per UDP datagram, `magic` and `protocol_version` first in every version (`decode_announcement` reads the head alone first, so another version is named, `OtherVersion`), names cleaned by `is_hidden`; tests `tests/lan_discovery.rs`. `DeviceId` and `ConnectTokenBytes` never print their bytes in `Debug`.
- **Decoding never panics**: no `unwrap`, `expect`, `panic!` or `[i]` indexing (`clippy::indexing_slicing` enabled). The game messages have no codec of their own yet (the LAN token exchange has one, above): lightyear, registered in `game_net`, decodes them with postcard through their serde impls, and a hand-written `Deserialize` (`EncodedChunk`) checks its bound before allocating and fails with a serde error. The planned codec of its own (`ClientMessage`/`ServerMessage`) will return `Result<_, DecodeError>` (planned: no such type here yet).
- **Everything is bounded**: `Vec`/`String` have a maximum length checked at decoding (no unbounded `Vec<T>`). An encoded message fits in under 1200 bytes, except chunk data and the registry snapshot (`PreGameToClient::Snapshot`, up to `MAX_SNAPSHOT_COMPRESSED_LEN`), both server to client on their own channels and fragmented; every client message stays under it.
- **Evolution**: postcard encodes the variant index and the field order. Add variants **at the end**, reorder nothing, remove nothing without a bump. No `#[non_exhaustive]`. `#[serde(default)]` provides **no** compatibility with postcard.
- **Any format change**: `PROTOCOL_VERSION` + 1, entry in `PROTOCOL_CHANGELOG.md`, golden test (`tests/snapshots/`) updated. Check: `cargo xtask protocol-check origin/main`.
- No `usize`/`isize` on the wire (platform-dependent size), no raw `f32`/`f64` for positions: quantize them (see ADR 0004). If a float is unavoidable, reject NaN and ±inf.
- No `HashMap` in a message: non-deterministic order, so non-reproducible bytes.
- Identifiers on the wire are our newtypes (`PlayerId`, `NetEntityId`, `ChunkPos`), never `Entity`.

Mandatory tests for each message: proptest round trip, byte golden (insta), maximum encoded size. A `decode_*` fuzz target for each root enum (`fuzz/`, nightly) is planned: `fuzz/` does not exist yet.
Full procedure: skill `add-network-message`.
