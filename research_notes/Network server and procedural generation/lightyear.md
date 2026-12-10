# lightyear 0.31 (Bevy 0.20) for the voxel MMO networking layer

Method: I shallow-cloned the GitHub tag `0.31.0` (commit `8a926d6f`, 2026-10-21) and read the source, examples and book directly. I also queried the crates.io API, the GitHub API (commits and issues) and docs.rs. All `blob/0.31.0/...` links point to that tag. Base URL: `https://github.com/cBournhonesque/lightyear/blob/0.31.0/`. Lines cited as `path:L` were read in the cloned tag.

## Q1. Versions, Bevy compatibility, MSRV, features, license, maintenance

### Takeaway
lightyear 0.31.0 (2026-10-21) is the only release that targets Bevy 0.20. Its MSRV is Rust 1.97.1 (the repo pins 1.100), it is dual MIT/Apache-2.0, and it is actively maintained (commits up to late Nov 2026, repo pushed 2026-12-07). Since 0.28 its replication layer is built on bevy_replicon 0.45. docs.rs failed to build 0.31.0, so the docs must be read from source.

### Cited Findings
- crates.io lists the latest version as 0.31.0 (published 2026-10-21) with `rust_version` 1.97.1 and license `MIT OR Apache-2.0`. Earlier releases: 0.30.1 (2026-09-16), 0.30.0 (2026-09-13), 0.29.0 (2026-08-10), 0.28.0 (2026-06-26), all MSRV 1.95. — [crates.io API](https://crates.io/api/v1/crates/lightyear)
- README compatibility table: lightyear 0.31 ↔ Bevy 0.20; 0.28–0.30 ↔ Bevy 0.19. README: "For Bevy 0.20 (Rust 1.97.1 or newer)". — [README.md](https://github.com/cBournhonesque/lightyear/blob/0.31.0/README.md)
- The workspace `Cargo.toml` sets `version = "0.31.0"`, `rust-version = "1.97.1"`, `bevy = { version = "0.20", default-features = false }`, `bevy_replicon = "0.45.2"` (default-features off) and `postcard = "1.1.3"`. — [Cargo.toml](https://github.com/cBournhonesque/lightyear/blob/0.31.0/Cargo.toml)
- README: "`lightyear` uses `bevy_replicon` to enable world replication features (replication, interest management, pre-spawning, etc.)". The crate doc of `lightyear_replication` says "Entity replication layer for lightyear, built on top of `bevy_replicon`". — [README.md](https://github.com/cBournhonesque/lightyear/blob/0.31.0/README.md), [crates/replication/replication/src/lib.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/replication/replication/src/lib.rs)
- The `lightyear` facade crate splits into many sub-crates (`lightyear_core`, `_sync`, `_transport`, `_messages`, `_serde`, `_link`, `_connection`, `_netcode`, `_udp`, `_crossbeam`, `_webtransport`, `_websocket`, `_steam`, `_aeronet`, `_inputs`, `_inputs_native`, `_inputs_leafwing`, `_inputs_bei`, `_prediction`, `_interpolation`, `_replication`, `_frame_interpolation`, `_deterministic_replication`, `_avian2d/3d`, `_metrics`, `_tools`, `_p2p`, `_raw_connection`, `_web`). — [crates.io deps of 0.31.0](https://crates.io/api/v1/crates/lightyear/0.31.0/dependencies)
- Facade features ([crates/core/lightyear/Cargo.toml](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/core/lightyear/Cargo.toml)):
  - Default features: `std, client, server, replication, prediction, interpolation`.
  - Inputs: `input_native`, `leafwing`, `input_bei` (bevy_enhanced_input).
  - IO layers: `udp`, `crossbeam` ("useful when running a client and server in two processes of the same machine"), `webtransport` (+ `_self_signed`, `_dangerous_configuration`, `_lobby`), `websocket`.
  - Connection layers: `netcode` ("provide persistent IDs to clients"), `steam`, `raw_connection`.
  - Other: `deterministic`, `p2p`, `frame_interpolation`, `avian2d`/`avian3d`, `metrics`, `debug`, `trace`, `compression`, `compression_lz4`.
- Repo activity:
  - 1,247 stars, 78 open issues+PRs, last push 2026-12-07. — [GitHub API](https://api.github.com/repos/cBournhonesque/lightyear)
  - Post-0.31 commits on `main` (not yet released): "fix(transport): bound the size of fragmented messages before allocating (#1808)" (2026-10-27), "fix(prediction): snap to the previous tick's confirmed value during rollback (#1809)", "fix: keep RTT and bandwidth quota on the application clock (#1806)", "fix(netcode): disconnect a single client when the server triggers `Disconnect` (#1812)" (2026-11-05), "Check the component protocol against Replicon's protocol hash (#1818)" (2026-11-24). — [GitHub commits API](https://api.github.com/repos/cBournhonesque/lightyear/commits?per_page=6)
- Issue #1811 (open): "Release notes of lightyear 0.31 missing… there are no release notes or a migration guide for this version". No CHANGELOG file exists at the repo root of the tag. — [#1811](https://github.com/cBournhonesque/lightyear/issues/1811)
- docs.rs: `status.json` for lightyear 0.31.0 returns `{"doc_status":false}` (no built docs), while 0.30.1 returns `true`. — [docs.rs status 0.31.0](https://docs.rs/crate/lightyear/0.31.0/status.json), [0.30.1](https://docs.rs/crate/lightyear/0.30.1/status.json)
- The default tick is 60 Hz: `ClientPlugins { tick_duration }` and `ServerPlugins { tick_duration }` default to `Duration::from_secs_f32(1.0 / 60.0)`. The examples use `FIXED_TIMESTEP_HZ = 64.0` and `SEND_INTERVAL = 100 ms`. — [crates/core/lightyear/src/client.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/core/lightyear/src/client.rs), [server.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/core/lightyear/src/server.rs), [examples/common/src/shared.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/examples/common/src/shared.rs)

### Inferences
- Our pinned toolchain (1.100) satisfies MSRV 1.97.1. Several security-relevant fixes (#1808, #1812, #1818) are only on `main`. We should watch for a 0.31.x patch release, or pin a git rev with an ADR note. The second option conflicts with "no deps outside `[workspace.dependencies]`" only if it is done outside the workspace table.
- Because lightyear 0.31 sits on replicon 0.45, choosing "lightyear vs replicon" (ADR 0003) is less of an either/or than it looks: lightyear adds inputs, prediction, interpolation, timeline sync and transport/channels on top of replicon's replication.
- For the server, enable `default-features = false` plus `server, replication, input_native, netcode, udp` (and `crossbeam` for tests). Prediction/interpolation are probably needed on the server too because the shared protocol registration calls `.predict()`. This needs verification: the `server` feature references `lightyear_prediction?/server`.

### Gaps
- No release notes or migration guide exist for 0.31. Behaviour changes vs 0.30 could only be inferred from code and issues.
- I did not build lightyear locally, so I could not confirm the exact cause of the docs.rs failure.

## Q2. Protocol definition: components, prediction, interpolation, messages, channels, serialization

### Takeaway
The protocol is a Bevy `Plugin` that calls builder APIs: `app.component::<C>().replicate().predict().add_linear_interpolation()`, `app.register_message::<M>().add_direction(...)` and `app.add_channel::<Ch>(ChannelSettings{...})`. Serialization defaults to **postcard via serde** (`Serialize + DeserializeOwned`), so our `game_protocol` postcard types can be registered directly. Fragmentation is automatic above about 1,200 bytes. In 0.31.0 the receiver has no cap on the size of a fragmented message (a DoS risk, fixed on `main` by #1808 with a 16 MiB default).

### Cited Findings
- Canonical protocol, from `examples/simple_box/src/protocol.rs`: `app.register_message::<Message1>().add_direction(NetworkDirection::ServerToClient)`; `app.add_plugins(input::native::InputPlugin::<Inputs>::default())`; `app.component::<PlayerId>().replicate()`; `app.component::<PlayerPosition>().replicate().predict().add_linear_interpolation()`; `app.add_channel::<Channel1>(ChannelSettings { mode: ChannelMode::OrderedReliable(ReliableSettings::default()), ..default() }).add_direction(NetworkDirection::ServerToClient)`. Components derive `Component, Serialize, Deserialize, Clone, Debug, PartialEq`. Interpolated components implement `bevy::math::Ease`. Components holding an `Entity` implement `MapEntities`. — [examples/simple_box/src/protocol.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/examples/simple_box/src/protocol.rs)
- Serialization:
  - `lightyear_serde` uses postcard (`postcard_utils::to_writer` / `from_reader` in `registry.rs:188-194`). README: "*Lightyear* uses `postcard` as a default serializer, but you can provide your own serialization function". — [crates/transport/serde/src/registry.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/transport/serde/src/registry.rs), [README.md](https://github.com/cBournhonesque/lightyear/blob/0.31.0/README.md)
  - Message registry: `register_message<M: Message + Serialize + DeserializeOwned>` (default serde/postcard) and `register_message_custom_serde<M: Message>(SerializeFns<M>)`. There is also a `SerializeFns::with_to_bytes()` path for types implementing lightyear's own `ToBytes` trait. `Message` is just `Send + Sync + 'static` (blanket impl). — [crates/transport/messages/src/registry.rs:439-511](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/transport/messages/src/registry.rs), [crates/transport/messages/src/lib.rs:79](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/transport/messages/src/lib.rs), [crates/transport/serde/src/lib.rs:77](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/transport/serde/src/lib.rs)
- Channels:
  - `ChannelSettings { mode: ChannelMode, send_frequency: Duration, priority: f32, retry_unsent_messages: bool, timeline: Option<TimelineKind> }`. Default: `UnorderedUnreliable`, priority 1.0. Final message priority = "`MessagePriority * ChannelPriority`". — [crates/transport/transport/src/channel/builder.rs:90-128](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/transport/transport/src/channel/builder.rs)
  - `ChannelMode` variants: `UnorderedUnreliableWithAcks`, `UnorderedUnreliable`, `SequencedUnreliable` ("only the newest message is ever accepted"), `UnorderedReliable(ReliableSettings)`, `SequencedReliable(ReliableSettings)`, `OrderedReliable(ReliableSettings)`. `ReliableSettings { rtt_resend_factor: 1.5, rtt_resend_min_delay: 0 }` by default. — [builder.rs:560-612](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/transport/transport/src/channel/builder.rs)
  - `ChannelSettings::on_timeline::<T>()` delays delivery until timeline T reaches the sender tick; this "registers and hashes the timeline type" into the protocol hash. — [builder.rs:111-140](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/transport/transport/src/channel/builder.rs)
- Message size and fragmentation:
  - `DEFAULT_MTU = 1200` ([crates/io/link/src/mtu.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/io/link/src/mtu.rs)). `FRAGMENT_SIZE` is derived from it via `fragment_size_for_min_mtu(DEFAULT_MTU)` ([crates/transport/transport/src/packet/packet.rs:66](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/transport/transport/src/packet/packet.rs)).
  - README: "Packet fragmentation (for messages larger than ~1200 bytes) is supported".
- In 0.31.0, `FragmentReceiver` reads `num_fragments` (a u64 off the wire). It only rejects 0 and index ≥ count, then calls `FragmentConstructor::new`, which allocates `vec![0; num_fragments * fragment_size]` up front with no maximum. — [crates/transport/transport/src/channel/fragments/receive.rs:63-146](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/transport/transport/src/channel/fragments/receive.rs)
  - PR #1808 (merged on main after 0.31.0) confirms "one fragment declaring a huge count can make it request an arbitrarily large allocation (or abort on allocation failure)". It adds `DEFAULT_MAX_FRAGMENTED_MESSAGE_SIZE` = 16 MiB, configurable via `Transport::with_max_fragmented_message_size`. — [PR #1808](https://github.com/cBournhonesque/lightyear/pull/1808)
  - Issue #1815 (open): even after #1808, a peer can open ~32k unfinished fragmented messages per reliable channel, each just under the cap, "and never frees it". — [#1815](https://github.com/cBournhonesque/lightyear/issues/1815)
- Compression is opt-in (`compression_lz4` feature). `CompressionConfig::DISABLED` by default. `max_decompressed_payload_size` defaults to 64 KiB (`DEFAULT_MAX_DECOMPRESSED_PAYLOAD_SIZE = 64 * 1024`) and also applies to compressed fragmented messages (`FragmentDecompressedPayloadTooLarge`). — [crates/transport/transport/src/packet/compression.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/transport/transport/src/packet/compression.rs), [fragments/receive.rs:272](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/transport/transport/src/channel/fragments/receive.rs)
- Message APIs:
  - `MessageReceiver<M>` (a component on the link entity): `receive()`, `receive_with_tick()` (gives the sender tick), `retain_messages()`, `num_messages()`.
  - `MessageSender<M>`: `send::<C>(msg)`, `send_with_priority::<C>(msg, priority)`.
  - `ServerMultiMessageSender::send::<M, C>(&msg, server, &NetworkTarget::All)`.
  - Sources: [crates/transport/messages/src/receive.rs:153-199](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/transport/messages/src/receive.rs), [send.rs:99-114](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/transport/messages/src/send.rs), [examples/simple_box/src/server.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/examples/simple_box/src/server.rs)
- Per-component replication priority: `app.component::<C>().replicate_with_priority(n)`. Diff-based replication: `app.component::<C>().replicate_diff().predict_diff()`. — [book bandwidth_management.md](https://github.com/cBournhonesque/lightyear/blob/0.31.0/book/src/concepts/advanced_replication/bandwidth_management.md), [crates/replication/prediction/src/registry.rs:745-751](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/replication/prediction/src/registry.rs)

### Inferences
- Our `game_protocol` types (serde + postcard) can be registered directly with `register_message`, with no adapter. However, lightyear frames each message with its own `MessageNetId` and channel headers, so on the wire it is "lightyear header + postcard body". Our golden byte tests will cover the body only.
- Our own `PROTOCOL_VERSION` stays relevant. lightyear assigns net ids by registration order, so adding messages in the middle changes ids. That matches our "append-only" rule if `game_net` registers in a fixed order.
- Proposed channel mapping:
  - Inputs: native input plugin (its own internal channel).
  - Block edits: `OrderedReliable`.
  - Chunk data: a separate `UnorderedReliable` or `OrderedReliable` channel with lower `priority`, so chunk bulk does not starve block edits under a `PriorityConfig` bandwidth cap.
  - RegistrySnapshot: `OrderedReliable`, fragmented automatically.
- With 0.31.0 as released, the server must assume a connected client can make it allocate unbounded memory through fragment headers. We need #1808 (git rev or 0.31.x), and #1815 is still open. This affects the "never trust the client" invariant (INVARIANTS #2).
- If we enable lz4 compression for chunk data, large compressed messages are capped at 64 KiB decompressed unless that limit is raised. A big RegistrySnapshot or a chunk batch could exceed it. Our design already plans our own lz4/zstd on chunk payloads, so leaving lightyear compression off avoids this.

### Gaps
- I did not verify the exact numeric `FRAGMENT_SIZE` (computed by a const fn from MTU 1200 minus header metadata). It is roughly 1,100 bytes.
- I did not verify whether `register_message` order-dependence is hashed into the message-registry hash. See Q5: in 0.31.0 the protocol check only logs.

## Q3. Inputs: API, buffering, redundancy, missing inputs, server application, client ahead of server

### Takeaway
With the `input_native` feature, `InputPlugin::<A>` networks any `Serialize + Clone + PartialEq` struct through an `ActionState<A>` component. The client writes in `FixedPreUpdate` (`InputSystems::WriteClientInputs`); each send carries the last `packet_redundancy` (default 5) send attempts. The server applies tick N's input at tick N in `FixedPreUpdate`, and if the input is missing it repeats the last one. Clock sync keeps the client ahead by RTT/2 plus a jitter margin, with optional input delay. **By default a client can send inputs for any entity**: the `authorize_controlled_targets` validator must be registered explicitly.

### Cited Findings
- Client side:
  - `app.add_systems(FixedPreUpdate, buffer_input.in_set(InputSystems::WriteClientInputs))`. The system writes `ActionState<Inputs>` on the entity carrying `InputMarker<Inputs>`, reading `LocalTimeline::tick()`.
  - Comment in the example: "Setting it to None means that the input was missing, it's not the same as saying that the input was 'no keys pressed'".
  - Sources: [examples/simple_box/src/client.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/examples/simple_box/src/client.rs), [crates/inputs/inputs_native/src/action_state.rs:21,65](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/inputs/inputs_native/src/action_state.rs)
- System sets and buffering:
  - Client sets: `ReceiveInputMessages` (PreUpdate), `WriteClientInputs` and `BufferClientInputs` (FixedPreUpdate), `PrepareInputMessage`/`SendInputMessage` (PostUpdate), `RestoreInputs` (FixedPostUpdate).
  - During rollback `BufferClientInputs` "instead loads the historical input back into the `ActionState`".
  - Server side: "when the server simulates tick T, it hands your systems the inputs the client buffered for tick T".
  - Sources: [book inputs.md](https://github.com/cBournhonesque/lightyear/blob/0.31.0/book/src/concepts/advanced_replication/inputs.md), [crates/inputs/inputs/src/client.rs:95-120](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/inputs/inputs/src/client.rs)
- `InputConfig<A>` fields: `lag_compensation` (false), `packet_redundancy: 5` ("Each message repeats the inputs of the last `packet_redundancy` send attempts"), `send_interval` (0 = every frame), `ignore_rollbacks` (false), `rebroadcast_inputs` (false). — [crates/inputs/inputs/src/config.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/inputs/inputs/src/config.rs)
- Server side:
  - Pipeline: `receive_input_message` runs in PreUpdate (`InputSystems::ReceiveInputs`); `update_action_state` runs in FixedPreUpdate (`InputSystems::UpdateActionState`).
  - If `input_buffer.get(tick)` is None: "If we don't (because the input packet is late or lost), we predict from the last confirmed input", via `input_buffer.predict(tick, tick_duration)`.
  - `InputBuffer` policy: "a missing tick repeats the last stored action". The `decay_tick` hook is a no-op for plain values.
  - Sources: [crates/inputs/inputs/src/server.rs:680-760](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/inputs/inputs/src/server.rs), [input_buffer.rs:201-339](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/inputs/inputs/src/input_buffer.rs)
- Server input hardening:
  - `MAX_INPUT_LOOKAHEAD_TICKS = 64`: messages with `end_tick > server_tick + 64` are dropped, protecting against gap-fill CPU burn.
  - `InputSystems::ValidateInputs` (PreUpdate) is "Empty by default". `app.add_input_validator(...)` adds systems there.
  - `authorize_controlled_targets::<S>` strips `InputTarget::Entity` not in the sender's `ControlledByRemote`. Source text: "lightyear does **not** enable this by default".
  - Source: [crates/inputs/inputs/src/server.rs:20-200](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/inputs/inputs/src/server.rs)
- Input sequence trait: `ActionStateSequence: Serialize + DeserializeOwned + Clone + Debug + Send + Sync + 'static`. — [crates/inputs/inputs/src/input_message.rs:197](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/inputs/inputs/src/input_message.rs)
- Client ahead of server:
  - `InputTimelineConfig { sync: SyncConfig, input_delay_config: InputDelayConfig }`. `SyncConfig` defaults: `jitter_multiple: 4`, `jitter_margin: 1.0` tick ("guarantees the client timeline lands at least one full tick ahead of the server timeline under zero-RTT"), `handshake_pings: 3`, `error_margin: 1.0`, `max_error_margin: 10.0` ("snap the controlled timeline"), `speedup_factor: 1.05`.
  - `InputDelayConfig`: `minimum_input_delay_ticks`, `maximum_input_delay_before_prediction` (doc: default 3 ticks), and a maximum predicted-time setting (doc: "default value is 7 ticks").
  - The example disables delay with `InputDelayConfig::no_input_delay()`.
  - Sources: [crates/core/sync/src/timeline/sync.rs:172-221](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/core/sync/src/timeline/sync.rs), [timeline/input.rs:25-330](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/core/sync/src/timeline/input.rs), [examples/simple_box/src/client.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/examples/simple_box/src/client.rs)
- Open issues:
  - #1821: "Reducing native input delay can overwrite a queued one-tick press before simulation consumes it". — [#1821](https://github.com/cBournhonesque/lightyear/issues/1821)
  - #1816: "Server received a different input for an already-simulated tick" in Host Client mode after migrating to 0.20 (leafwing inputs). — [#1816](https://github.com/cBournhonesque/lightyear/issues/1816)

### Inferences
- `MoveInput { yaw: u16, buttons: u8 }` fits the native plugin directly: `InputPlugin::<MoveInput>` with `ActionState<MoveInput>`. game_sim systems would read `ActionState<MoveInput>`, or game_net would copy it into a game_sim component in `FixedPreUpdate` after `InputSystems::UpdateActionState`. The copy keeps game_sim free of lightyear (ADR 0003).
- "Repeat last input when missing" is the server default. One-shot buttons (jump) can be replayed for several ticks. Make `buttons` edge-insensitive in sim logic, or filter in a validator.
- Sanity checks (yaw range, button mask) belong in an `add_input_validator` system; it also handles the per-client rate limit (INVARIANTS #2). `authorize_controlled_targets` must be registered.
- Numbers tuned for 60 Hz double in wall time at our 30 Hz: 7 predicted ticks ≈ 233 ms, max rollback 20 ticks ≈ 667 ms, lookahead 64 ticks ≈ 2.1 s.

### Gaps
- I did not read the exact default of the "maximum predicted ticks" field name and value in code (only its doc comment, "7 ticks").
- I did not verify how redundancy interacts with `send_interval` at 30 Hz.

## Q4. Prediction and rollback, Tick ownership, FixedUpdate integration, correction and interpolation

### Takeaway
lightyear **owns the tick**: the `LocalTimeline` resource holds `lightyear_core::tick::Tick(pub u32)`, is incremented in `FixedFirst`, sets `Time<Fixed>`'s timestep, and can jump (`LocalTimelineShift`) on clock resync. Prediction uses one entity with `Predicted`, `ConfirmedHistory<C>` and `PredictionHistory<C>`. Mispredictions are detected per component by `ShouldRollbackFn<C>`, which defaults to `PartialEq::ne`, so our integer types compare exactly. Rollback re-runs the whole `FixedMain` schedule. Our own `game_sim::Tick` therefore either duplicates lightyear's tick, or must be rolled back or derived from it.

### Cited Findings
- Tick and timeline:
  - `pub struct Tick(pub u32)` with serde and its own `ToBytes`. — [crates/core/core/src/tick.rs:20-34](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/core/core/src/tick.rs)
  - `LocalTimeline { tick: Tick }`: "the Tick is incremented every FixedUpdate (including during rollback)". `increment_local_tick` is added in `FixedFirst` in `TimelineSystems::IncrementLocal`. `TimelinePlugin` calls `Time<Fixed>::set_timestep(tick_duration)`.
  - `LocalTimelineShift { delta: i32 }` "Announces a whole-tick discontinuity… Input buffers, prediction histories, and other data indexed by local simulation ticks must shift by the same delta."
  - Source: [crates/core/core/src/timeline.rs:200-330](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/core/core/src/timeline.rs)
- Single-entity model (book): "a replicated entity that the client predicts gets a `Predicted` marker… There is only one entity… `ConfirmedHistory<C>`: authoritative states… `PredictionHistory<C>`: what the client itself simulated". — [book prediction.md](https://github.com/cBournhonesque/lightyear/blob/0.31.0/book/src/concepts/advanced_replication/prediction.md)
- Rollback condition:
  - Default `should_rollback: ShouldRollbackFn<C> = <C as PartialEq>::ne` (registry.rs:232).
  - Custom: `app.component::<C>().predict().with_rollback_condition(fn)`. The older `add_should_rollback`/`should_rollback` are deprecated.
  - Prediction requires `SyncComponent: Component<Mutability = Mutable> + Clone + PartialEq + Debug`.
  - Sources: [crates/replication/prediction/src/registry.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/replication/prediction/src/registry.rs), [crates/replication/prediction/src/lib.rs:54](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/replication/prediction/src/lib.rs)
- `RollbackPolicy { state: RollbackMode, input: RollbackMode, max_rollback_ticks: u16 }`. Default `Check`/`Check`/20. `RollbackMode::{Always, Check, Disabled}`. The effective max is `min(max_rollback_ticks, maximum_predicted_ticks)`; rollbacks beyond it are "ignored". — [crates/replication/prediction/src/manager.rs:10-72](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/replication/prediction/src/manager.rs), [rollback.rs:338-422](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/replication/prediction/src/rollback.rs)
- Rollback mechanics:
  - `RollbackSchedule`: "re-running the FixedMain schedule a fixed number of times". The loop calls `world.run_schedule(FixedMain)` and then "Manually advanced fixed time because `run_schedule(FixedMain)` does not".
  - Rollback starts from the "latest completed mutate tick" (replicon semantics, see module doc).
  - Source: [crates/replication/prediction/src/rollback.rs:1-81,1256-1275](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/replication/prediction/src/rollback.rs)
- Non-replicated state in rollback: `app.add_resource_rollback::<R: Resource + Clone>()`, `app.local_rollback::<C>()` (non-networked components) and `add_rollback::<C>()`. — [registry.rs:1325-1399](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/replication/prediction/src/registry.rs), [plugin.rs:173](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/replication/prediction/src/plugin.rs)
- Visual smoothing:
  - `.predict().add_correction()` (requires `Diffable<C> + Ease + Default`), `.add_linear_correction::<D>()` or `.add_correction_fn::<D>(LerpFn)`. Correction "stor[es] the pre-rollback visual value and then decay[s] the difference… over several frames", and "The frame interpolation plugin… [is] added automatically".
  - `custom_correction()` applies correction elsewhere (e.g. on `Transform`).
  - Source: [registry.rs:760-980](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/replication/prediction/src/registry.rs)
- Interpolation:
  - `.add_linear_interpolation()` requires `Ease`. `InterpolationConfig { min_delay, send_interval_ratio, sync }`; the effective delay adds jitter terms. — [crates/replication/interpolation/src/timeline.rs:34-51](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/replication/interpolation/src/timeline.rs)
  - The interpolation `SyncComponent` needs `Mutable + Clone + PartialEq`. — [crates/replication/interpolation/src/lib.rs:350](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/replication/interpolation/src/lib.rs)
- Server side in the example: the movement system runs in plain `FixedUpdate`, reads `Res<LocalTimeline>` and `&ActionState<Inputs>`, and calls the shared function. The client runs the same function on `With<Predicted>` entities. — [examples/simple_box/src/server.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/examples/simple_box/src/server.rs), [client.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/examples/simple_box/src/client.rs)
- Open prediction issues in 0.31.0:
  - #1813: `debug_assert!(false)` panic in `sync_last_confirmed_checkpoint` "after client stalls for a few seconds". `ReplicationCheckpointMap` keeps only 256 mappings. — [#1813](https://github.com/cBournhonesque/lightyear/issues/1813)
  - #1827: rollback keeps the current value of a component with no history at the rollback tick. — [#1827](https://github.com/cBournhonesque/lightyear/issues/1827)
  - #1828: rollback and frame-interpolation restores mark unchanged components as changed. — [#1828](https://github.com/cBournhonesque/lightyear/issues/1828)
  - #1809 (merged on main after 0.31.0): "snap to the previous tick's confirmed value during rollback". — [commits](https://api.github.com/repos/cBournhonesque/lightyear/commits?per_page=6)

### Inferences
- Integer `SimPos(SubBlockPos)`, `SimVel` and `MoveState` deriving `PartialEq + Clone + Debug + Serialize` get exact comparison for free, which is ideal for fixed-point determinism (ADR 0007).
- `PrevSimPos` should be `local_rollback` (not replicated) or recomputed. Visual smoothing between `PrevSimPos` and `SimPos` can stay our own, which suggests `custom_correction()` plus our render interpolation, or lightyear's frame interpolation.
- Our `game_sim::Tick` advanced in `FixedFirst` would also be incremented during rollback replays. It would not be reset to the rollback tick unless it is registered with `add_resource_rollback`, and it would not follow `LocalTimelineShift`. The cleanest option is for game_net to overwrite `game_sim::Tick` from `LocalTimeline` in `FixedFirst` after `TimelineSystems::IncrementLocal`, and to stop game_sim from incrementing it when networking is on. Game_sim stays lightyear-free and still has a single source of truth. Alternative: register `add_resource_rollback::<Tick>()` and hook `LocalTimelineShift`.
- `TICK_HZ = 30` must be passed as `ClientPlugins { tick_duration }` / `ServerPlugins { tick_duration }`; the default is 60 Hz. lightyear then sets `Time<Fixed>`, so game_sim must not set it separately.
- Every system in `FixedMain` re-runs during rollback. Side effects (sounds, particles, block-edit requests) must not live in FixedUpdate on the client, or must be guarded. lightyear's rollback state is exposed via `RollbackSystems` / rollback markers, but I did not read the exact API.

### Gaps
- Exact name of the run-condition or resource that signals "currently in rollback" in 0.31 (e.g. `is_in_rollback`): not verified.
- No measurement of rollback CPU cost for our entity counts.

## Q5. Connection lifecycle, auth tokens, pre-play handshake (content hash + RegistrySnapshot)

### Takeaway
Netcode.io-style `ConnectToken`s (`Authentication::Token`/`Manual`) carry 256 bytes of user data and a `protocol_id: u64`. Lifecycle is observer-driven: `Add<LinkOf>` (new link entity, add `ReplicationSender`), then `Add<Connected>` (valid connection, spawn player), then `Disconnected`. There is **no built-in "pre-play" state**: the pre-play handshake must be our own phase. Lightyear's built-in `ProtocolCheckPlugin` in 0.31.0 only returns an error (no disconnect), and its component hash is a constant (fixed on main by #1818). We need our own `PROTOCOL_VERSION`/content-hash check.

### Cited Findings
- `Authentication::{Token(ConnectToken), Manual { server_addr, client_id, private_key, protocol_id }, None}`. `Manual` "is only useful for testing purposes. In production, the client should not have access to the `private_key`". — [crates/connection/netcode/src/auth.rs:22-45](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/connection/netcode/src/auth.rs)
- `USER_DATA_BYTES = 256` in netcode. The server stores `user_data: [u8; USER_DATA_BYTES]` per client. — [crates/connection/netcode/src/lib.rs:121](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/connection/netcode/src/lib.rs), [server.rs:95](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/connection/netcode/src/server.rs)
- The auth example: a backend generates `ConnectToken`s with a private key shared with game servers and delivers them over "TCP+TLS, websockets, HTTPS, etc.". — [examples/auth/README.md](https://github.com/cBournhonesque/lightyear/blob/0.31.0/examples/auth/README.md)
- Server lifecycle from the example: `handle_new_client(trigger: On<Add<LinkOf>>)` inserts `ReplicationSender`. `handle_connected(trigger: On<Add<Connected>>, Query<&RemoteId, With<ClientOf>>)` spawns the player with `Replicate::to_clients(NetworkTarget::All)`, `PredictionTarget::to_clients(NetworkTarget::Single(id))`, `InterpolationTarget::to_clients(AllExceptSingle(id))` and `ControlledBy { owner, lifetime }`. Comment: "We have to react specifically on `Connected` because there is no guarantee that the connection request we received was valid". — [examples/simple_box/src/server.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/examples/simple_box/src/server.rs)
- Client triggers and components: `Connect`, `Disconnect`, `Connected`, `Connecting`, `Disconnected`. — [crates/connection/connection/src/client.rs:32-129](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/connection/connection/src/client.rs)
- Server and client setup in the examples: `NetcodeServer::new(NetcodeConfig{..})` + `LocalAddr(addr)` + `ServerUdpIo` on the server entity; `NetcodeClient::new(auth, netcode_config)?` + `PeerAddr(addr)` + `UdpIo::default()` on the client entity. — [examples/common/src/server.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/examples/common/src/server.rs), [client.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/examples/common/src/client.rs)
- `ProtocolCheckPlugin` (added by the shared plugins):
  - On `Add<Connected>` the server sends `ProtocolCheck { messages, components, channels }` hashes on `MetadataChannel` (`UnorderedReliable`, priority 10).
  - The client's observer returns `Err(ProtocolCheckError::…)` on mismatch; I found no disconnect in that code path.
  - Source: [crates/core/lightyear/src/protocol.rs:15-108](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/core/lightyear/src/protocol.rs)
- PR #1818 (main, after 0.31.0): "nothing feeds that hasher… So the component hash is the same value in every build, and a client whose replicated components differ from the server's passes the check". The fix compares replicon's `ProtocolHash`. — [PR #1818](https://github.com/cBournhonesque/lightyear/pull/1818)
- PR #1812 (main, after 0.31.0): "disconnect a single client when the server triggers `Disconnect`". This implies per-client kick via `Disconnect` was buggy in 0.31.0 netcode. — [commits](https://api.github.com/repos/cBournhonesque/lightyear/commits?per_page=6)
- Open #1826: "`RawClient` never becomes `Connected` when `LocalAddr` arrives after `Linked`". — [#1826](https://github.com/cBournhonesque/lightyear/issues/1826)

### Inferences
- Proposed pre-play flow (ADR 0012):
  1. On `Add<Connected>`, insert a `ReplicationSender` but do not spawn the player.
  2. Mark the link with our own `HandshakeState::AwaitingHello`.
  3. Client sends `Hello { protocol_version, content_hash }` on a reliable channel.
  4. Server validates. On mismatch it sends a typed reason and then triggers `Disconnect`; verify the #1812 fix is present.
  5. Otherwise the server sends `RegistrySnapshot` (OrderedReliable, auto-fragmented, size checked by us).
  6. After the client acks, the server spawns the player entity with `Replicate`/`PredictionTarget`.
  Using `Replicate` only after the handshake keeps the client from receiving entities it cannot decode yet.
- Put `PROTOCOL_VERSION` into netcode `protocol_id` (u64). Netcode then rejects mismatched clients before connection, which is cheaper than an in-band check. The content hash still needs the in-band step because it depends on loaded packs.
- The 256-byte token user data could carry an account or session id signed by the backend, mapped to our `PlayerId` (INVARIANTS #9: never `Entity`).

### Gaps
- I did not verify whether netcode's `protocol_id` mismatch produces a client-visible reason or a silent timeout.
- I did not verify whether replicon's own protocol-hash check is active inside lightyear 0.31.0 (the #1818 description suggests it was not wired in).

## Q6. Rooms, visibility, interest management, bandwidth and priority

### Takeaway
There are two interest-management APIs. The first is immediate per-client visibility: `gain_visibility`, `lose_visibility`, `lose_visibility_retained` and `lose_visibility_always_present`. The second is room-based: a `Rooms` component on entities and clients, with `RoomId(u16)` allocated by `RoomAllocator`. Bandwidth is capped per link with `Transport::new(PriorityConfig::new(bytes_per_sec))`. Priority comes from the channel priority times the message priority, from `ReplicatePriority` per entity and from `replicate_with_priority` per component, with accumulation so low-priority items are not starved.

### Cited Findings
- `VisibilityExt::gain_visibility` / `lose_visibility` (despawns remote), `lose_visibility_retained` ("retain an entity the client has already seen"), `lose_visibility_always_present`. Visibility propagates through `ReplicateLikeChildren`. — [crates/replication/replication/src/lib.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/replication/replication/src/lib.rs)
- `RoomId(u16)`, `RoomAllocator::allocate()`. `Rooms` "is a component that represents the list of rooms that the entity or client belongs to… The entity will be replicated to all clients that share at least one room with the entity". `RoomPlugin` must be added. — [crates/replication/replication/src/visibility/room.rs:55-120,418](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/replication/replication/src/visibility/room.rs)
- The `network_visibility` example replicates "entities that are within a certain distance of the client" and compares the three lifetime policies. — [examples/network_visibility/README.md](https://github.com/cBournhonesque/lightyear/blob/0.31.0/examples/network_visibility/README.md)
- Bandwidth (book): `ReplicationMetadata::new(SEND_INTERVAL)` controls replication send rate. `commands.entity(client_link).insert((ReplicationSender, Transport::new(PriorityConfig::new(3000))))` caps at 3 KB/s. `ReplicatePriority(n)` per entity and `replicate_with_priority(n)` per component. "Only the relative values matter". "Deferred updates aren't dropped". — [book bandwidth_management.md](https://github.com/cBournhonesque/lightyear/blob/0.31.0/book/src/concepts/advanced_replication/bandwidth_management.md)
- `PriorityConfig { bandwidth_quota: Quota, enabled: bool }`. — [crates/transport/transport/src/packet/priority_manager.rs:14-63](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/transport/transport/src/packet/priority_manager.rs)
- Priority example: "Replication priority only affects component mutations, so initial spawns are still sent immediately". "To not starve lower priority entities, their priority is accumulated over time". — [examples/priority/README.md](https://github.com/cBournhonesque/lightyear/blob/0.31.0/examples/priority/README.md)

### Inferences
- Entity AOI (players, NPCs) can use immediate visibility driven by our own chunk-distance system. This is simpler than mapping chunk regions to `RoomId(u16)`; rooms cap at 65,536 and would need coarse regions.
- Chunk data is not entities. It goes through our own message channel and AOI, so it is outside lightyear replication. That channel's `priority` lets entity updates and block edits win under a bandwidth cap.
- Initial spawns bypass priority. A burst of entities entering AOI can spike bandwidth.

### Gaps
- I did not measure lightyear or replicon per-entity overhead at MMO scale (hundreds of clients times thousands of entities). No benchmark found in the tag (a `benches/` folder exists but I did not inspect it).

## Q7. Testing: same-process client and server, crossbeam, host-server, link conditioner

### Takeaway
lightyear's own test harness `ClientServerStepper` (published as `lightyear_tests` 0.31.0) runs client apps and a server app in one process over `CrossbeamIo` (deterministic, in-memory). Time is controlled manually with `TimeUpdateStrategy::ManualInstant`, and the harness also supports UDP loopback and WebTransport. `LinkConditionerConfig` simulates latency, jitter and loss. A host-server mode (`HostServer`/`HostClient`) exists but has open issues.

### Cited Findings
- `ClientServerStepper` keeps separate `client_apps: Vec<App>` and `server_app: App` "to make client/server update ordering explicit". `IoType::{Crossbeam (default, "deterministic and supports `no_std`"), Udp, WebTransport}`. `ClientType::{Host, Raw, Netcode, Steam}`. It uses `lightyear_crossbeam::CrossbeamIo::new_pair()` and `TimeUpdateStrategy::ManualInstant(current_time)`. — [crates/tests/src/stepper.rs:60-160,460,806](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/tests/src/stepper.rs)
- `lightyear_tests` 0.31.0, `lightyear_crossbeam` 0.31.0 and `lightyear_inputs_native` 0.31.0 are published on crates.io. — [crates.io API](https://crates.io/api/v1/crates/lightyear_tests)
- `LinkConditionerConfig { incoming_latency, incoming_jitter, good_loss, … }` uses a Good/Bad (Gilbert-Elliott-like) loss state, at millisecond precision. — [crates/io/link/src/conditioner.rs:85-105](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/io/link/src/conditioner.rs)
- `HostServer`/`HostClient` markers ([crates/connection/connection/src/host.rs:33-41](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/connection/connection/src/host.rs)). The examples run "host-client" mode in one App. The simple_box server skips `Predicted` entities when it is the host server. — [examples/simple_box/src/server.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/examples/simple_box/src/server.rs)
- Open host-client issue #1816 (input rewrite errors in Host Client after the Bevy 0.20 migration). — [#1816](https://github.com/cBournhonesque/lightyear/issues/1816)

### Inferences
- For our "client + server in the same process over a memory transport" tests (testing-strategy skill), copy the stepper pattern into a `game_net` test helper: two `App`s, `CrossbeamIo::new_pair()`, manual time, `Authentication::Manual` with a test key. Depending on `lightyear_tests` as a dev-dependency is possible, but it pulls in its own protocol and features.
- Avoid host-client mode for gameplay tests until #1816 is resolved. Separate apps are closer to production.
- `LinkConditionerConfig` on the crossbeam link gives reproducible latency and loss tests if its RNG is seedable (not verified).

### Gaps
- I did not verify whether the conditioner's RNG can be seeded for deterministic tests.

## Q8. Examples relevant to us, structure, known pitfalls (0.30–0.31)

### Takeaway
The useful examples are `simple_box` (canonical protocol/inputs/prediction), `network_visibility` (AOI), `priority` (bandwidth), `auth` (tokens), `deterministic_replication` (input-only fixed sim), `replication_groups`, `delta_compression`, `fps` (lag compensation) and `avian_3d`. Each is split into `protocol.rs / shared.rs / server.rs / client.rs`, with `examples/common` for CLI and transport setup. The main pitfalls are the security gaps in the 0.31.0 release and several open rollback/sync issues.

### Cited Findings
- `examples/` at the tag: `auth, avian_2d, avian_3d, bevy_enhanced_inputs, common, delta_compression, deterministic_replication, fps, launcher, lobby, network_visibility, priority, replication_groups, simple_box, simple_setup, timeline_switch`. simple_box `src/`: `automation.rs, client.rs, debug.rs, lib.rs, main.rs, p2p.rs, protocol.rs, renderer.rs, server.rs, shared.rs`. — [examples/](https://github.com/cBournhonesque/lightyear/tree/0.31.0/examples)
- `shared.rs`: "The simulation logic (movement, etc.) should be shared between client and server to guarantee that there won't be mispredictions/rollbacks". — [examples/simple_box/src/shared.rs](https://github.com/cBournhonesque/lightyear/blob/0.31.0/examples/simple_box/src/shared.rs)
- Open issue #1814: "The simple_box example does not work as expected". — [#1814](https://github.com/cBournhonesque/lightyear/issues/1814)
- Open issue #1820: "Add warning for depreciated client->server replication". This suggests client-to-server entity replication is deprecated, which suits us since we only want server-to-client replication. — [#1820](https://github.com/cBournhonesque/lightyear/issues/1820)
- Pitfalls summary, all cited above:
  - Unbounded fragment allocation in 0.31.0 (#1808 fixed on main; #1815 still open).
  - The input-target spoofing validator is opt-in (`authorize_controlled_targets`).
  - The protocol check does not disconnect, and its component hash is constant (#1818).
  - Per-client `Disconnect` was fixed after 0.31.0 (#1812).
  - Checkpoint panic after a client stall (#1813, `debug_assert`, so debug builds only).
  - Rollback issues #1827, #1828 and #1802 (`rollback_resources` broad-phase restore panic, Avian).
  - No release notes (#1811).
  - docs.rs build missing for 0.31.0.
- lightyear itself uses `unsafe` internally (e.g. `core::mem::transmute` of `should_rollback` fn pointers in the prediction registry). — [registry.rs:429-437](https://github.com/cBournhonesque/lightyear/blob/0.31.0/crates/replication/prediction/src/registry.rs)

### Inferences
- Our `unsafe_code = "forbid"` is a workspace lint for our crates and does not apply to dependencies, so lightyear's internal `unsafe` is not a policy violation. It is still worth a line in ADR 0003.
- Mirror the example layout inside `game_net`: `protocol.rs` (registration only), with game_sim holding the shared logic, game_server holding the server observers and game_client holding the input/predicted-spawn observers.

### Gaps
- I did not read `deterministic_replication`, `fps`, `replication_groups` or `delta_compression` in detail.
- The GitHub issues search covered only the 40 most recent items.

## Q9. If lightyear 0.31 had a blocking gap: bevy_replicon comparison

### Takeaway
bevy_replicon 0.45.x (latest 0.45.11, 2026-12-06, Bevy 0.20) does replication, visibility, remote events and authorization, but **has no prediction, rollback or interpolation**. Its listed companions for those are `bevy_rewind` (maintained) and the unmaintained `bevy_replicon_snap`/`bevy_timewarp`. Since lightyear 0.31 already builds on replicon 0.45, switching would mean re-implementing inputs, prediction and timeline sync, and buys little. No blocking gap found: the lightyear issues are fixable or fixed upstream.

### Cited Findings
- bevy_replicon versions: 0.45.11 (2026-12-06), 0.45.10 (2026-12-05), 0.45.9 (2026-12-01)… Dependencies: `bevy ^0.20`. — [crates.io API](https://crates.io/api/v1/crates/bevy_replicon), [0.45.11 deps](https://crates.io/api/v1/crates/bevy_replicon/0.45.11/dependencies)
- README features: "Automatic world replication", "Remote events and triggers", "Authorization support", "Client visibility control for entities and components", "Transport-agnostic, with no built-in I/O". Backends: `bevy_replicon_renet`, `_renet2`, `_quinnet`, `aeronet_replicon`, `bevy_replicon_matchbox`. Prediction/interpolation is not built in; it points to `bevy_rewind` (maintained) and the unmaintained `bevy_replicon_snap` and `bevy_timewarp`. Compatibility: Bevy 0.20 ↔ replicon 0.45. — [bevy_replicon README](https://github.com/simgine/bevy_replicon/blob/master/README.md)
- The workspace already lists `bevy_replicon = "0.45"`, `bevy_replicon_renet = "0.21"` and `aeronet_replicon = "0.22"` as option B. — local `Cargo.toml:33-36` (voxel-mmo)

### Inferences
- Stay on lightyear (option A). Mitigate the 0.31.0 issues by pinning a post-#1808/#1812/#1818 git rev or waiting for 0.31.1, and add our own validator, handshake and size caps. Replicon is the fallback only if lightyear maintenance stalls, and even then lightyear's replication code on replicon shows a migration path.

### Gaps
- I did not evaluate `bevy_rewind`'s Bevy 0.20 support or maturity.
