# game_net: local rules

The only crate that knows the network library (lightyear 0.31.0, ADR 0003). Switching libraries must touch only this crate and the client/server plugin wiring.

- This crate registers channels, messages, replicated, predicted or interpolated components, and the input type. It contains **no** gameplay logic.
- **Wiring**: client = `NetClientPlugin`, server = `NetServerPlugin` (each adds the lightyear plugins at the `TICK_DURATION` step, then the protocol: order matters). Both then add `SimPlugin.build().disable::<LocalTickPlugin>()`; keeping `LocalTickPlugin` panics at startup (two clocks).
- **lightyear features**: `std, client, server, netcode, udp, input_native, replication, prediction` (+ `crossbeam` as a dev-dependency). No `compression_lz4`, no `interpolation` as long as we smooth at render time, nothing that renders: `cargo xtask deps-check` forbids `wgpu`/`bevy_render`/`winit` under `game_net`. The workspace dependency uses `default-features = false`.
- Channels (ADR 0003, amendment of 2026-12-07):
  - inputs: `InputPlugin::<MoveAction>` (lightyear's internal channel);
  - `WorldChannel`, server → client, reliable ordered, priority `WORLD_CHANNEL_PRIORITY` (0.5): `WorldToClient` (ADR 0014);
  - `IntentChannel`, client → server, ordered reliable, priority 1.0: `ClientIntent` (`EditRequest`, v3; `ChunkAck`, v4); registered after the input (v3);
  - pre-game: registered with its first messages (N7).
- Sending: `MessageSender<M>::send::<Channel>(msg)` on the link entity (server: the client's `ClientOf`). Receiving: `MessageReceiver<M>::receive()` within the frame (`Update` works); lightyear clears unread messages in `Last`.
- One message enum per (channel, direction) pair, registered **in a fixed order** in `protocol.rs` (channels, messages, components, inputs): lightyear numbers them in registration order. Add at the end.
- A new channel or a change in reliability requires an ADR.
- netcode `protocol_id` = `PROTOCOL_ID` ("VOXM" + `PROTOCOL_VERSION`) on both sides.
- `DEFAULT_SERVER_PORT` and `DEV_PRIVATE_KEY`: development values shared by both binaries (public netcode key, never for an exposed server, INV-20).
- **Tick**: `LocalTimeline` is the source of truth; `tick.rs` copies it into `game_sim::Tick` in `FixedFirst`, after `TimelineSystems::IncrementLocal`. lightyear settings expressed in ticks double in real time at 30 Hz (ADR 0002).
- **Inputs**: `MoveAction` wraps `MoveInput` (`serde(transparent)`, same bytes) because lightyear requires `MapEntities` + `Reflect` (orphan rule). Client: write the `MoveActionState` of the `With<LocalInputMarker>` entity in the `WriteMoveInput` set (`FixedPreUpdate`); the marker is placed automatically on the `Controlled` + `Predicted` entity. On both sides, `ActionState` is copied into `PlayerInput` in `FixedPreUpdate`, so before `SimSet::Input` (and reloaded during a rollback).
- **Security** (ADR 0003, INV-02): the protocol registers two input validators (server only): ours, `validate_inputs` (at most `InputLimits::max_messages_per_frame` messages per client and per server frame, a resource the server sets from its configuration, default and ceiling `MAX_INPUT_MESSAGES_PER_FRAME` = 16; excess counted in `RejectedInputs` on the link; `PreSpawned` targets removed, because lightyear lets them all through), then `authorize_controlled_targets`. The server **must** create each player with `replicated_player(link, RemoteId of the link)` (`ControlledBy`), otherwise even its own inputs are discarded. A different `protocol_id` gets no response from netcode: the client ends up in `ConnectionRequestTimedOut`, with no reason (checked by a test). Keep `compression_lz4` disabled; no server reachable outside the machine/LAN before the X1 gate (unbounded fragment allocation in 0.31.0).
- Registered types: messages from `game_protocol`, components from `game_sim`. Here, only adapters without their own format (`MoveAction`) and channel markers.
- Replicating a component means sending it to every client that sees the entity. Check that it contains no private data (another player's inventory, hidden position).
- Tests: `tests/client_server.rs` (in-memory client + server via `CrossbeamIo`, manual time, one `step()` = one tick). No host mode (#1816).
- **Format goldens**: `tests/wire_format.rs` freezes the postcard bytes of `SimPos`, `SimVel`, `MoveState`, `MoveAction` (equal to `MoveInput`) and the lightyear registration order (channels, messages, components, read from the registries, client = server; type names go into the hash of lightyear's `ProtocolCheck`). A snapshot modified or deleted in `tests/snapshots/` (or added along with a change to `protocol.rs` or to components) = `PROTOCOL_VERSION` + 1 and a changelog entry (`cargo xtask protocol-check`). Renaming or moving a registered type also changes the format.
- The docs.rs documentation for lightyear 0.31 was not generated: check APIs in the cargo registry sources (`~/.cargo/registry/src/*/lightyear*-0.31.0`).

Procedures: skills `add-network-message` and `netcode-prediction`.
