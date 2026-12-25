---
status: Accepted (2026-12-23)
date: 2026-12-07
decision-makers: project owner
---

# ADR-0003: lightyear 0.31 networking stack (bevy_replicon 0.45 as the alternative)

## Context and problem statement

The client and the server are Bevy 0.20 apps. We need: server-to-client replication, area-of-interest filtering, prediction and reconciliation of the local player, interpolation of other entities, a bandwidth budget, and an encrypted, authenticated transport. Writing all of that ourselves represents months of work.

## Decision drivers

- Compatibility with Bevy 0.20 and active maintenance.
- Netcode features included, for a solo developer.
- Bandwidth control at MMO scale.
- Ability to change our minds later (isolation in `game_net`).

## Considered options

State verified on crates.io on 2026-12-07:

1. **lightyear 0.31.0** (2026-10-21, Bevy ^0.20).
   - Built on bevy_replicon (replication, visibility) and aeronet (UDP, WebTransport, WebSocket, Steam).
   - Prediction with rollback, snapshot interpolation, per-tick input buffer, input delay, lag compensation, bandwidth caps with priority accumulation, fragmentation beyond about 1200 bytes, postcard by default.
2. **bevy_replicon 0.45.11** (2026-12-06, Bevy ^0.20) with a backend: `bevy_replicon_renet` 0.21 (UDP + netcode) or `aeronet_replicon` 0.22 (WebTransport/WebSocket/Steam).
   - Server-authoritative replication, per-client visibility, priorities.
   - No built-in prediction or interpolation: to be written, `bevy_replicon_snap` seems abandoned.
3. naia 0.25: targets Bevy ^0.18, two versions behind. Ruled out.
4. laminar: last release in 2021. Ruled out.
5. matchbox: peer-to-peer WebRTC, unsuited to an authoritative server.

## Decision

Chosen option: **lightyear 0.31**, isolated in `game_net`.
- Transport: UDP with netcode.io-style connection tokens for the native client. WebTransport later if a browser client becomes a goal.
- Channels:
  - unreliable: inputs (redundant) and replicated state;
  - reliable ordered: chat, inventory, block edits (with `ChunkRevision`);
  - separate reliable: chunk data, so that a download does not block movement.
  - *Superseded by the channel map of the amendment of 2026-12-07 below.*
- Interest (AOI): visibility through a grid of regions around the player, plus a per-client bandwidth budget (priority by distance and relevance).

> Summary: in the context of a Bevy 0.20 client and server developed solo, facing the cost of a complete netcode, we choose lightyear to get prediction, interpolation and bandwidth management ready to use, accepting a strong dependency on a crate that follows Bevy's pace.

### Consequences

- Only `game_net` imports lightyear. Messages stay in `game_protocol` and components in `game_sim`.
- **The docs.rs build of lightyear 0.31.0 failed** (the last generated docs are for 0.30.1). Agents must check API names with `cargo doc -p lightyear --open` or in the repository's examples at tag 0.31, never from memory.
- replicon's default of "resend everything every tick" does not scale to an MMO: visibility and bandwidth budget must be configured from the start.
- Every Bevy upgrade waits for the compatible version of lightyear (skill `bevy-upgrade`).

### Confirmation

- Client + server integration test in the same process (in-memory transport).
- Load test with bots: bytes per client per second under the set budget (to be defined, for example 256 kbit/s).
- Go back to option 2 if lightyear blocks a Bevy upgrade for more than one cycle, or if its prediction model does not fit.

## Amendment (2026-12-07): confirmed version, X1 security gate, channel map

> Direction approved by the owner on 2026-12-07: they asked for the server, networking and procedural generation, and trust the research (`reports/Network server and procedural generation.md`, notes `research_notes/Network server and procedural generation/lightyear.md`). Accepted on 2026-12-23.

### Confirmed version

Verified on 2026-12-07 on crates.io and in the source code of tag `0.31.0`:
- **lightyear 0.31.0** (2026-10-21) is still the latest published version, and the only one that targets Bevy 0.20; MSRV 1.97.1 (the pinned toolchain is 1.100); licence MIT OR Apache-2.0.
- Its replication is **built on bevy_replicon 0.45** (`bevy_replicon = "0.45.2"` in the tag's `Cargo.toml`). lightyear adds inputs, prediction, interpolation, clock synchronisation and channels on top of it. Option 2 (replicon alone) would force us to rewrite all of that: it remains the fallback if lightyear's maintenance stops.
- Default serialisation: **postcard through serde**. Our `game_protocol` types register as they are; our goldens cover the message body, not lightyear's header.
- No docs.rs documentation for 0.31.0 and no release notes (issue #1811, open).
- lightyear contains `unsafe` internally (for example a transmutation of function pointers in the prediction registry). INV-04 only targets our crates: it is not a violation, but it is noted.
- The link conditioner still exists (`LinkConditionerConfig`: latency, jitter, loss), which settles an open point below.

### Four security problems in 0.31.0

| Problem in 0.31.0 | Severity | Upstream fix | What we do on 0.31.0 |
|---|---|---|---|
| Fragment allocation without a cap: the receiver reads the number of fragments off the wire and allocates up front; a single fragment can request an arbitrary allocation or abort the process. | Critical (DoS by a connected client) | PR #1808, merged into `main` on 2026-10-27: default cap of 16 MiB, configurable through `Transport::with_max_fragmented_message_size`. **Residual**: issue #1815 (open as of 2026-12-07), about 32,000 unfinished fragmented messages per reliable channel, never freed. The same holds of whole messages waiting on an ordered channel (X1 gate, below). | Nothing possible in our code (the allocation happens before our systems): X1 gate. |
| A client can send inputs for **any entity**: the `authorize_controlled_targets` validator is optional; the code says "*lightyear does **not** enable this by default*". | Critical (driving someone else's player) | None: design choice. | Register `authorize_controlled_targets` from the first networking PR, with a rejection test. |
| `ProtocolCheckPlugin` only returns an error on the client side, without disconnecting, and its component hash is a constant. | Medium | PR #1818, merged into `main` on 2026-11-24 (compares replicon's `ProtocolHash`). | `PROTOCOL_VERSION` in netcode's `protocol_id`, plus our handshake (ADR 0012). |
| A server-triggered `Disconnect` did not correctly target a single client. | Medium (our handshake must cut off the offender) | PR #1812, merged into `main` on 2026-11-05. | Unknown: an integration test rejects one client and checks that the other stays connected (step N7). |

Other open bugs are not vulnerabilities, but are worth watching: `debug_assert` panic after the client has been blocked for several seconds (#1813), rollbacks that keep a current value or wrongly mark components as changed (#1827, #1828), host mode unstable since Bevy 0.20 (#1816).

### Decision

- **We develop on lightyear 0.31.0 from crates.io**, without touching `deny.toml`.
- **From the first networking PR**: `authorize_controlled_targets` registered; our own input validator (`add_input_validator`: per-client rate, counted rejections); our session handshake (ADR 0012).
- **`PROTOCOL_VERSION` feeds netcode's `protocol_id: u64`**: a client of another version is refused before the connection is even made. **Not verified**: whether the client sees a reason or a mere timeout (test from the networking PR).
- `Authentication::Manual` (private key on the client side, "*only useful for testing purposes*") stays behind the client's `dev` feature. In production, connection tokens issued by a login service; their 256 bytes of user data will later carry the account identity, converted to a `PlayerId` (INV-10).
- **X1 security gate**: **no server is reachable beyond the local machine or the local network** as long as the lightyear version in use does not contain #1808, #1812 and #1818. To lift it (step X1): move to a 0.31.1 if it exists; otherwise pin a git revision of `main` that contains these fixes, declared in `[workspace.dependencies]` (INV-14), with an **`allow-git` entry limited to the lightyear repository** in `deny.toml` (today `unknown-git = "deny"`). In both cases: set the fragment cap, check the state of #1815, and test that an oversized fragmented message is refused without allocation. The #1815 residual remains a known risk to follow upstream. Added 2026-12-23 (full audit A22): the sending side has the same kind of hole, a reliable channel keeps without a limit what a peer never acknowledges; our bulk channels are bounded by `game_net::UnconfirmedBytes` (ADR 0014, amendment of that day). X1 also requires: that bound checked again on the version adopted (its tests, and that `ChannelSend::message_acks` still names what is freed), the reuse of a message number still held looked at (0.31.0 loses the first message, and may panic on its acknowledgement: `MAX_UNCONFIRMED_SPAN` keeps the `World` and `Far` channels from it, not the replication's own channels), a client that confirms nothing disconnected instead of cut off, and the shortest resend delay looked at (`ReliableSettings::rtt_resend_min_delay` is 0 on those channels, so a peer that answers pings at once and acknowledges nothing is sent everything it has not confirmed again every frame). Added 2026-12-25 (second audit): lightyear's UDP endpoint keeps an entry for every source address it ever heard, for as long as the server runs, whatever our guards do with the link (issue #1847; PR #1848, open on 2026-12-24): the version adopted must contain that fix. The replication's reliable channel is bounded from here on too (`MAX_UNCONFIRMED_UPDATES`, ADR 0014, amendment of that day). Beside #1815, the same hole for whole messages: an ordered reliable channel holds what comes after a number that never does (`ReliableOrdered::pending`), up to half its 65,536 numbers. A client that leaves one number out and stays within its byte budget (512 KiB/s) fills about 39 MB per channel, on the four the server receives on (requests, pre-game, and the replication's two), so about 157 MB per link in five minutes. Nothing sound is possible from our side: lightyear tells neither how many messages wait nor how many bytes, does not let them be dropped, and emptying a channel by replacing it would lose the messages of an honest client on a lossy network; the packets would have to be parsed a second time. The version adopted must bound it, or we bring that bound to lightyear.

### Channel map

It replaces the "Channels" bullets of the initial decision. **One enum per (channel, direction) pair**, registered in a fixed order: lightyear assigns the network identifiers of messages in registration order, so the "variants added at the end" rule (INV-06) also applies to the registration order.

| Lane | Direction | Mode | Content |
|---|---|---|---|
| Inputs | client → server | internal channel of `InputPlugin::<MoveInput>` (feature `input_native`) | `MoveInput` per tick; each send repeats the last 5; a missing input is replaced by the last one received (harmless: jump is a held button, ADR 0008). |
| Pre-game | both | `OrderedReliable` | Content hash announcement, registry snapshot, `Ready`, typed refusal (ADR 0012). |
| `World` | server → client | `OrderedReliable`, low priority | `ChunkData`, `ChunkUnload`, `BlockChanged`, `EditAck` (ADR 0014). |
| Client intents | client → server | `OrderedReliable` | `EditRequest`, `ChunkAck`, later the other intents. |
| Entity replication | server → client | lightyear/replicon's own path | `SimPos`, `SimVel`, `MoveState` with `.replicate().predict()` for the local player; the other players smoothed at render time (amendment of 2026-12-25). |

- The effective priority of a message is "*`MessagePriority * ChannelPriority`*"; the low priority of `World` lets movement and acknowledgements through ahead of the bulk of streaming.
- Automatic fragmentation beyond about 1,200 bytes (`DEFAULT_MTU = 1200`).
- **lightyear's compression (`compression_lz4`) disabled**: its 64 KiB decompressed cap would stack on top of our own chunk compression (ADR 0005).
- Tests: copy lightyear's test bench pattern into `game_net` (`CrossbeamIo::new_pair()`, manual time `TimeUpdateStrategy::ManualInstant`, separate client and server apps) rather than depending on `lightyear_tests`; avoid host mode (#1816). The RNG of `LinkConditionerConfig` cannot be seeded (thread RNG, checked on 2026-12-11) and its delays run on the wall clock: tests under loss assert robust properties ("converges in fewer than N ticks"), not exact states (`crates/game_client/src/net/tests/conditions.rs`, step N9).

Confirmation of the amendment: an input targeting another player's entity is rejected (test, step N4); `cargo deny check` green when X1 is passed; `server-authority-review` review on every networking PR.

## Amendment (2026-12-12): scale target of ADR 0029 and the known limits on the way

ADR 0029 sets the target to 100 players with ease and 1000 per server. Facts checked on 2026-12-12:

- lightyear's netcode server accepts `MAX_CLIENTS` = 256 clients by default, configurable with `ServerConfig::with_max_clients` (`lightyear_netcode` 0.31.0, `src/server.rs`).
- Since 0.27 lightyear replicates through bevy_replicon (0.45.9 in our `Cargo.lock`); rooms are built on Replicon's visibility. Replicon's change collection was profiled as roughly proportional to replicated entities × replicated components × connected clients ([lightyear#1350](https://github.com/cBournhonesque/lightyear/issues/1350), open; the Replicon author suggested several worlds rather than a per-client index).
- No published benchmark of lightyear or Replicon with hundreds or 1000 clients was found; lightyear's own replication benches go up to 16 clients.

Consequences: the decision stands until measured. The load test with bots (ADR 0029, Confirmation) measures the replication cost per client along with the tick and the bytes per client; if one process cannot hold the target, a new ADR decides (fewer replicated components, our own replication of distant entities, several worlds or processes, or another stack). Chunks are already outside entity replication (ADR 0014), which keeps the largest volume out of that cost.

## Amendment (2026-12-13): interest management decided by ADR 0032

The load test measured what the 2026-12-12 amendment expected: replication grows as players × clients (median ×4.8 from 50 to 100 bots, tick p99 13.3 ms at 100). ADR 0032 (Proposed) replaces the "Interest (AOI)" line and refines the "Entity replication" row: a server grid of chunk columns sets one replicon visibility bit per (link, player) on cell crossings, with hysteresis and a per-tick budget; the own player is never hidden from its owner; leaving despawns on the client; distance bands (`PriorityMap`) and a nearest-first visible cap come next for crowds. Rooms are not used for players (their `u16` ids are never freed and run out with a panic). No wire change.

## Pros and cons of the options

### 1. lightyear
- Pro: complete netcode, builds on replicon, wasm-compatible through WebTransport.
- Con: thicker layer, 0.31 documentation missing on docs.rs, information about its built-in network conditioner not verified.

### 2. replicon + backend
- Pro: lower level, more control, very active.
- Con: prediction and interpolation to write and maintain ourselves.

## Open points and references

- Does lightyear's netcode layer encrypt and authenticate? Check before any public exposure.
- ~~Does the built-in network conditioner (latency/loss) still exist in 0.31?~~ Yes: `LinkConditionerConfig` (amendment of 2026-12-07).
- Research notes: `rust_networking.md` (crates.io, docs.rs, Gaffer On Games, Gambetta).

## Amendment (2026-12-25): a forged `Pong` panics lightyear's ping system

Found by reading, while reviewing the server's stop on a system that keeps failing; not reproduced yet.
A `Pong` carries the time its sender took to answer, any `u32` of ticks. From `0x8000_0000` on it
becomes negative (`TickDelta::from(PositiveTickDelta)`), and `PingManager::process_pong` multiplies
the tick's duration by it, which panics (`Duration::mul_f32`). Any connected client can send one.
Bevy catches the panic, so the effect is a line in the log and that link's round-trip time left as it
was; our code sees no `Pong` and cannot refuse it.

- The server never stops because a library's system fails, however often
  (`game_server::failures::stops_the_server`): it would hand that stop to any client.
- Step X1 (reaching beyond the local network) also requires this fixed: check it on the lightyear
  revision chosen, and report it upstream if it is still there, privately first.

## Amendment (2026-12-25): the client smooths the other players itself

The channel map left open whether the other players are interpolated by lightyear or smoothed when
they are drawn. They are smoothed when drawn, by a small buffer of received states in the client
(`game_client`, `net::players::smoothing`), about 100 ms in the past. lightyear 0.31.0's feature
`interpolation` stays off. Read in its sources:

- It registers one more replicated component before others, so replicon's ids on the wire shift, and
  the server must mark who is interpolated: a protocol change for a matter of drawing.
- It writes the interpolated value into the component itself. `SimPos` would no longer be what the
  server sent, while the prediction of the client's edits reads it.
- It draws a teleport as a very fast move, and takes a player that was not in an update as one that
  did not move, which would be wrong once distance bands space the updates (ADR 0032).

The server ticks the buffer needs are already on the client: replicon's `ConfirmHistory` and
lightyear's `ReplicationCheckpointMap`. No wire change. The price is ours to maintain: one module and
its tests, to check again at each lightyear upgrade. The delay is a client setting; it must cover the
longest time between two updates of a player, so the distance bands of ADR 0032 must raise it for the
players they slow down.
