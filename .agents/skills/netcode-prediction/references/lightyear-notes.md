# Notes on lightyear 0.31 (survey of 2026-12-07)

## What is established (crates.io and docs.rs)

- lightyear 0.31.0, published on 2026-10-21. It depends on `bevy_app`/`bevy_ecs` ^0.20 and targets "Bevy 0.20 (Rust 1.97.1 or newer)".
- Replication relies on **bevy_replicon** (replication, interest management, pre-spawn), and I/O on **aeronet** (WebSocket, WebTransport, Steam), plus raw UDP. The `lightyear_aeronet` crate is published with 0.31.
- Announced features:
  - client prediction with rollback;
  - snapshot interpolation;
  - inputs buffered every tick (server tick N processes the input of tick N), protection against input loss, leafwing-input-manager and bevy-enhanced-input integrations;
  - configurable input delay;
  - lag compensation (predicted entities against interpolated entities);
  - bandwidth cap with priority-accumulation sending;
  - fragmentation above about 1200 bytes;
  - postcard by default;
  - client-server, P2P and host-client topologies; wasm via WebTransport.
- **The docs.rs build of 0.31.0 failed**: docs.rs shows 0.30.1.
- Network conditioner (checked in `lightyear_link-0.31.0/src/conditioner.rs` and `lib.rs`, 2026-12-11): `LinkConditionerConfig` (latency, jitter, fixed or Gilbert–Elliott loss) in a `RecvLinkConditioner` set on `Link::recv.conditioner` (or `Link::with_conditioner`), receive side only. Delays use `lightyear_core::time::Instant::now()`, the wall clock unless lightyear's `test_utils` feature swaps in `mock_instant`; losses and jitter use `rand::rng()`, not seedable. Applies to every transport that calls `LinkReceiver::push`, crossbeam included.

## Used in the repository, so read it there

- Visibility: `VisibilityExt`, in `game_server/src/player_interest.rs`.
- Registration of channels, messages, components and inputs: `game_net/src/protocol.rs`.

## What is not verified

- Encryption and authentication of lightyear's netcode layer.

## Method to get the exact API

1. With the dependency enabled in `game_net`: `cargo doc -p lightyear --no-deps --open`. These are the docs for the **exact** version resolved in `Cargo.lock`.
2. Examples from the lightyear repository at the tag matching the version (`git checkout <tag>` in a separate clone): look for the simplest client-server example and the example that uses prediction.
3. The local source code: `~/.cargo/registry/src/*/lightyear-0.31.*/`.
4. Never fill in from memory a signature coming from an old version: lightyear was restructured on top of replicon and aeronet.

## Alternative (option B of ADR 0003)

bevy_replicon 0.45 with `bevy_replicon_renet` 0.21 (UDP + netcode) or `aeronet_replicon` 0.22. Replication goes from the server to the clients only, and clients send messages. Per-client visibility (`AppVisibilityExt`). Priorities (`ReplicatePriority`, `PriorityMap`). Server tick in `FixedPostUpdate`, at 64 Hz by default (to bring down to 30 Hz via `Time<Fixed>`). **No** built-in prediction or interpolation (`bevy_replicon_snap` has been abandoned since December 2024): they would have to be written in `game_net`.
