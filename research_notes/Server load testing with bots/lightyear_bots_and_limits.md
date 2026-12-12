# Lightyear 0.31.0 load-test bots and server-side scaling limits (lightyear 0.31.0, bevy_replicon 0.45.9, Bevy 0.20)

Method: read the exact crate sources in the local cargo registry
(`C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/<crate>-<version>/`), cross-checked
against docs.rs source pages for the same versions, lightyear issue #1350, and the bevy_replicon
repository benches. Source links below point at docs.rs `source` pages for the exact version; the
line numbers are those of the local copy. Nothing was compiled or run.

Project context found in the repository (read-only): the game client spawns
`(Client, ReplicationReceiver, NetcodeClient, transport)` with `UdpIo` or `CrossbeamIo`
(`crates/game_client/src/net/connection.rs:165-180`), inserts the `PredictionManager` resource
(`crates/game_net/src/lib.rs:32-50`), uses lightyear's native `InputPlugin::<MoveAction>` plus
`ClientIntent` / `PreGame*` messages on custom channels (`crates/game_net/src/protocol.rs:72-127`),
and the dedicated server sets netcode `max_clients` from `config.max_players`
(`crates/game_server/src/main.rs:126`). Dev auth is `Authentication::Manual` with the all-zero
`DEV_PRIVATE_KEY` (`crates/game_net/src/connection.rs`).

## Q1. Can one Bevy App hold hundreds of lightyear 0.31 client entities?

### Takeaway
No, not for a client that behaves like the real game client. Transport-level pieces (Link, UdpIo,
CrossbeamIo, NetcodeClient, Transport, MessageSender/Receiver, ping) are per-entity and would work for
N entities, but lightyear 0.31 explicitly classifies two or more connected conventional clients in
one App as an invalid topology, which turns off time sync, input sending and prediction, and the
client-side replication bridge funnels all links into one replicon `ClientMessages` resource. Even
lightyear's own multi-client test harness uses one `App` per client.

### Cited Findings
- `NetworkTopology` (resource `NetworkingMetadata.mode`) has variants `Undefined`, `Client(Entity)`, `Server(Entity)`, `HostClient{..}`, `P2P(..)`, `Invalid(..)`; the error enum contains `MultipleConnectedClients(SmallVec<[Entity; 4]>)` documented as "More than one conventional client link is connected." `unique_ready_client` returns that error when more than one `Client` is `Connected`, and `refresh_network_topology` logs `tracing::error!(%error, "invalid Lightyear networking topology")` — [lightyear_connection 0.31.0 network_topology.rs](https://docs.rs/crate/lightyear_connection/0.31.0/source/src/network_topology.rs) (local lines 17-41, 110-112, 163-183).
- Time sync only runs for `NetworkTopology::Client(entity)` / `HostClient` / `P2P`: `sync_timelines` matches `metadata.mode` and does nothing in the `_ => {}` arm (so nothing for `Invalid`); `update_virtual_time` applies the sync speed only when the mode is `Client(_)` or `HostClient{..}` — [lightyear_sync 0.31.0 timeline/sync.rs](https://docs.rs/crate/lightyear_sync/0.31.0/source/src/timeline/sync.rs) (local lines 376-410, 584-655).
- The synchronized clock is application-global: `LocalTimeline` is a `#[derive(Resource)]` ("The local timeline that matches `Time<Virtual>`"), and `LocalTimelineSync` is "Runtime state for synchronizing the application-global `LocalTimeline`" — [lightyear_core 0.31.0 timeline.rs](https://docs.rs/crate/lightyear_core/0.31.0/source/src/timeline.rs) (local line 214); [lightyear_sync 0.31.0 timeline/input.rs](https://docs.rs/crate/lightyear_sync/0.31.0/source/src/timeline/input.rs) (local lines 249-262). `TickDuration` and the `Rollback` marker are also global resources ([lightyear_core tick.rs](https://docs.rs/crate/lightyear_core/0.31.0/source/src/tick.rs), timeline.rs local line 336).
- Input routing: `InputRoute::from_topology` returns `None` for `Undefined | Server(_) | Invalid(_)`; `send_input_messages` returns early in that case ("An inactive topology retains the buffered messages, matching the old `Single<Client>` parameter's skip-on-no-match behavior"). The outgoing input buffer `MessageBuffer<S>` and `LastConfirmedInput` ("Application-global frontier of confirmed input across all remote players") are resources — [lightyear_inputs 0.31.0 client.rs](https://docs.rs/crate/lightyear_inputs/0.31.0/source/src/client.rs) (local lines 293-320, 714-715, 1315-1330).
- `PredictionManager` is a `Resource`: "those systems only run when this resource is present and the cached network topology is a conventional client or P2P session. Insert one manager into the application when it should ... perform one global rollback/reconciliation pipeline." — [lightyear_prediction 0.31.0 manager.rs](https://docs.rs/crate/lightyear_prediction/0.31.0/source/src/manager.rs) (local lines 84-112).
- Client-side replication is replicon's single-server client: `receive_client_packets` iterates every `(Client, ReplicationReceiver)` transport and pushes all their Updates/Mutations into one `ResMut<ClientMessages>`; `send_client_packets` sends every outgoing ack to every such transport (`message.clone()` per transport); `sync_client_state` sets replicon's single `ClientState::Connected` if any receiver is connected; entity mapping goes "through replicon's `ServerEntityMap` (no per-connection copy is kept)" — [lightyear_replication 0.31.0 client.rs](https://docs.rs/crate/lightyear_replication/0.31.0/source/src/client.rs) (local lines 25-33, 117-176).
- The lightyear maintainer noted in the replicon-integration issue that "the receiver uses `ClientMessages`, which accepts updates from only one client entity" — [lightyear issue #1350](https://github.com/cBournhonesque/lightyear/issues/1350) (summary of the Dec 2025 discussion).
- Per-entity pieces that do scale to N entities in one App: `NetcodeClientPlugin` systems query `Query<(&mut Link, &mut NetcodeClient), ...>` (no `Single`) — [lightyear_netcode 0.31.0 client_plugin.rs](https://docs.rs/crate/lightyear_netcode/0.31.0/source/src/client_plugin.rs) (local lines 109-212); `UdpPlugin::send/receive` iterate `Query<(&mut Link, &mut UdpIo, ...)>`, one non-blocking `std::net::UdpSocket` per `UdpIo` entity bound in the `LinkStart` observer — [lightyear_udp 0.31.0 lib.rs](https://docs.rs/crate/lightyear_udp/0.31.0/source/src/lib.rs) (local lines 145-240); `CrossbeamIo` is a component holding one sender/receiver pair — [lightyear_crossbeam 0.31.0 lib.rs](https://docs.rs/crate/lightyear_crossbeam/0.31.0/source/src/lib.rs).
- Lightyear's own test harness: `ClientServerStepper` (lightyear_tests 0.31.0) has `pub client_apps: Vec<App>` and `pub server_app: App`; `new_client` does `let mut client_app = App::new();` and `self.client_apps.push(client_app)`; `frame_step` loops `client_app.update()` over all client apps then updates the server. The source comment says "We create separate apps to make client/server update ordering explicit" (its older doc line "n client in one 'client' App" is stale against the code). `StepperConfig::with_netcode_clients(n)` creates n netcode clients; IO options `IoType::Crossbeam` (default), `Udp` ("Real non-blocking loopback UDP sockets"), `WebTransport`. Netcode clients use `Authentication::Manual` with `client_id` = index, server uses `server_addr_check: io != IoType::Crossbeam` — [docs.rs lightyear_tests 0.31.0 ClientServerStepper](https://docs.rs/lightyear_tests/latest/lightyear_tests/stepper/struct.ClientServerStepper.html); [lightyear_tests 0.31.0 stepper.rs source](https://docs.rs/crate/lightyear_tests/0.31.0/source/src/stepper.rs).
- bevy_replicon's own benchmarks also build "one `App` per client using `create_app()`" connected through `server_app.connect_client(client_app)` (repository master, not verified against 0.45.9) — [bevy_replicon benches/replication.rs](https://raw.githubusercontent.com/simgine/bevy_replicon/master/benches/replication.rs).

### Inferences
- A "many `Client` entities in one App" bot is only viable for a message-only bot: no `ReplicationReceiver`, no `PredictionManager`, no lightyear `InputPlugin`; it would send `ClientIntent`-style messages through each entity's `MessageSender`. Even then the topology resource is `Invalid` and an error is logged each time topology changes. For our game this is not representative, because movement goes through lightyear's native `InputPlugin` (which is disabled under `Invalid`) and the server replicates to `ReplicationReceiver` peers.
- Message receive also has a subtle multi-client issue for entity-mapped messages: map lookups use replicon's single `ServerEntityMap`, so two bots receiving the same server entity would collide. Plain-data messages are unaffected.
- The design is "one App = one client (or one server, or host-client)": the client entity model exists to compose transports/connection layers, not to multiplex many clients.

### Gaps
- I found no lightyear 0.31 documentation or issue that discusses a "many clients in one App" load-test mode; nor any lightyear example named stress/bench/load. The claim about "client entities" being meant for multi-client hosting in older versions (around 0.20) was not verified.

## Q2. Next lightest option if not one App

### Takeaway
Run one minimal headless client `App` per bot, many per process, either driven round-robin on a few
OS threads (like `ClientServerStepper::frame_step`) or one App per thread. Use a dedicated bot binary
whose lightyear features exclude rendering and, if possible, prediction/interpolation. A raw
Bevy-free netcode client is not practical: lightyear's transport layer (packet headers, acks,
channels, fragmentation, priority) lives inside ECS systems, and replication uses replicon's wire
format with acks.

### Cited Findings
- `ClientPlugins` is a plugin group: `lightyear_sync::client::ClientPlugin`, `SharedPlugins { tick_duration }` (default 1/60 s), replication behind `feature = "replication"`, `PredictionPlugin` behind `feature = "prediction"`, `NetcodeClientPlugin` behind `feature = "netcode"`, `RawConnectionPlugin` behind `feature = "raw_connection"`, transports behind their features — [lightyear 0.31.0 client.rs](https://docs.rs/crate/lightyear/0.31.0/source/src/client.rs) (local lines 8-53). The workspace uses `lightyear = { version = "0.31", default-features = false }` with per-crate features (repository `Cargo.toml` line 52).
- Prediction systems only run when the `PredictionManager` resource exists ("Insert one manager into the application when it should create predicted entities") — [lightyear_prediction manager.rs](https://docs.rs/crate/lightyear_prediction/0.31.0/source/src/manager.rs). A bot App can simply not insert it.
- Bevy's task pools are process-global statics: `taskpool!` declares `static $static: OnceLock<$type>` with `get_or_init` — local `bevy_tasks-0.20.1/src/usages.rs` lines 5-36 ([bevy_tasks 0.20.1 usages.rs](https://docs.rs/crate/bevy_tasks/0.20.1/source/src/usages.rs)). Schedules use `MultiThreadedExecutor` when the `multi_threaded` feature is on, otherwise `SingleThreadedExecutor` — local `bevy_ecs-0.20*/src/schedule/executor/mod.rs` lines 46-63.
- Lightyear's per-link systems use `adaptive_for_each_mut!`, which switches to `par_iter_mut` as soon as the query has more than `serial_threshold` (default 1) items — [lightyear_utils 0.31.0 ecs.rs](https://docs.rs/crate/lightyear_utils/0.31.0/source/src/ecs.rs) (local lines 30-81). Used by UDP send/receive, transport `buffer_send`/`buffer_receive`, message send/receive, ping, link and netcode server systems.
- `NetcodeClient`'s inner `Client` (`pub fn update(&mut self, delta_ms, receiver: &mut LinkReceiver)`, `pub fn send(&mut self, buf, sender: &mut LinkSender)`) is ECS-free, but `Transport` is a component whose `receivers`/`senders`/`priority_manager` are `pub(crate)` and whose packet building happens in `TransportPlugin::buffer_send` (976-line plugin.rs) — [lightyear_netcode client.rs](https://docs.rs/crate/lightyear_netcode/0.31.0/source/src/client.rs) (local lines 170-605); [lightyear_transport channel/builder.rs](https://docs.rs/crate/lightyear_transport/0.31.0/source/src/channel/builder.rs) (local lines 204-210).
- The lightyear stepper drives N client Apps sequentially from one thread with `TimeUpdateStrategy::ManualInstant` per App — [lightyear_tests 0.31.0 stepper.rs](https://docs.rs/crate/lightyear_tests/0.31.0/source/src/stepper.rs).
- Colyseus load-test guidance (other ecosystem): at ~100% CPU the load generator itself is the bottleneck; run at most one load-test process per core and keep the generator off the server's cores — [Colyseus load testing docs](https://docs.colyseus.io/tools/loadtest).

### Inferences
- Bevy schedules use the global `ComputeTaskPool`; with hundreds of Apps, use a `SingleThreadedExecutor`-style setup (or disable `multi_threaded` for the bot binary) and parallelize at the App level (a small thread pool, each thread owning a slice of bot Apps) to avoid hundreds of Apps contending on the same global pool. Note that `adaptive_for_each_mut!` only parallelizes when an App has 2+ links, so a one-link bot App runs those systems serially anyway.
- Bot fidelity choice: a bot App with `ReplicationReceiver` (to exercise the server's replication cost per client, which is the dominant server cost per Q4) but without `PredictionManager`/interpolation gives realistic server load at lower client CPU. Replicon receive still deserializes every replicated entity on the bot side; that is the main per-bot CPU cost.
- Per-bot memory: each App has its own `World`, schedules, registries (component/message/channel registries are per App), so hundreds of Apps cost noticeable memory (unmeasured). Measure 10/50/100 bots per process before scaling.
- Bot binary feature hygiene: because Cargo unifies features within one build, a bot crate that depends on `game_client` inherits its lightyear features (prediction, interpolation, rendering deps through Bevy). A bot crate depending only on `game_net`/`game_protocol` plus a narrow lightyear feature set is the lighter path; whether `game_net` itself pulls prediction features was not checked.
- A Bevy-free raw client would need to reimplement lightyear's packet header/ack/channel/fragment format and replicon's Updates/Mutations/MutationAcks protocol; it would also stop testing the real client code path. Not recommended.

### Gaps
- No measured per-App memory or CPU numbers for a minimal lightyear 0.31 client App were found.
- Whether Bevy 0.20 supports concurrent `App::update()` from several OS threads in one process without contention issues was not verified beyond the global task-pool statics.

## Q3. Transport choice: real UDP vs crossbeam in-memory

### Takeaway
Real UDP (`UdpIo` per bot, `ServerUdpIo` endpoint on the server, netcode with
`Authentication::Manual` or connect tokens) is the representative choice: it exercises the server's
single-socket receive loop, per-address demux, netcode encryption and the OS socket buffers.
Crossbeam is in-process only, forces bots and server into one process, needs manually spawned
server-side mirror links, and hides socket cost and OS-level loss; it is best for deterministic
correctness tests, not capacity tests. Both go through lightyear's normal `Link` buffers, so
packetization and fragmentation at the transport layer are exercised either way.

### Cited Findings
- Crossbeam: "primarily intended for tests, local examples, and in-process simulations where deterministic setup and low overhead are more useful than real network IO. It still uses Lightyear's normal `Link` buffers and lifecycle markers"; `MTU: usize = 1472`; dummy localhost `LocalAddr`/`PeerAddr`; unbounded channels via `new_pair()`; the server side needs a manually spawned mirror `(LinkOf { endpoint: server }, Link::default(), io)` + `LinkStart` per client; "For authenticated use, pair it with `lightyear_netcode`" — [lightyear_crossbeam 0.31.0 lib.rs](https://docs.rs/crate/lightyear_crossbeam/0.31.0/source/src/lib.rs) (local lines 1-100).
- The lightyear stepper disables netcode's address check for crossbeam (`server_addr_check: io != IoType::Crossbeam`) — [lightyear_tests 0.31.0 stepper.rs](https://docs.rs/crate/lightyear_tests/0.31.0/source/src/stepper.rs). The repository's integrated server already pairs `CrossbeamIo::new_pair()` with `Authentication::Manual` (`crates/game/src/integrated.rs` lines 316-349).
- Client UDP: `UdpIo` binds one `std::net::UdpSocket` to `LocalAddr` at `LinkStart`, `set_nonblocking(true)`, `send_to` per payload, `recv_from` loop until `WouldBlock`, and on Windows skips `ConnectionReset` (WSAECONNRESET 10054) — [lightyear_udp 0.31.0 lib.rs](https://docs.rs/crate/lightyear_udp/0.31.0/source/src/lib.rs) (local lines 145-240).
- Server UDP: `UdpEndpoint` "owns one non-blocking UDP socket ... and it fans out to one child `Link` per remote address"; child links are spawned for inbound datagrams from new addresses, tracked in `connected_addresses: HashMap<SocketAddr, LinkOfStatus>`; packets from an address whose entity is still being spawned are dropped for that frame — [lightyear_udp 0.31.0 endpoint.rs](https://docs.rs/crate/lightyear_udp/0.31.0/source/src/endpoint.rs) (local lines 1-70, 143-230).
- No socket buffer tuning: there is no `SO_RCVBUF`/`recv_buffer_size`/`socket2` use anywhere in lightyear_udp 0.31.0 (grep of the crate, no match).
- Netcode Manual auth: each bot needs a unique `client_id`; the server rejects a token whose id is already connected with `Error::ClientIdInUse` — [lightyear_netcode 0.31.0 server.rs](https://docs.rs/crate/lightyear_netcode/0.31.0/source/src/server.rs) (local lines 221, 729-732). Tokens carry `timeout_seconds` / `expire_seconds` — [lightyear_netcode auth.rs](https://docs.rs/crate/lightyear_netcode/0.31.0/source/src/auth.rs) (local lines 56-78).
- Link conditioning is available per link on any transport: `LinkConditionerConfig { incoming_latency, incoming_jitter, ... }` with a Gilbert–Elliott loss model stepped per packet, millisecond precision — [lightyear_link 0.31.0 conditioner.rs](https://docs.rs/crate/lightyear_link/0.31.0/source/src/conditioner.rs) (local lines 85-133).
- Replicon packet sizing: lightyear sets replicon's `ConnectedClient { max_size }` from `fragment_size_for_min_mtu(min_mtu)` of the link; replicon Updates go on an `OrderedReliable` channel and Mutations on `UnorderedUnreliable` — [lightyear_replication 0.31.0 server.rs](https://docs.rs/crate/lightyear_replication/0.31.0/source/src/server.rs) (local lines 89-94); [channels.rs](https://docs.rs/crate/lightyear_replication/0.31.0/source/src/channels.rs) (local lines 13-75).

### Inferences
- What crossbeam hides: syscalls (`send_to`/`recv_from` per datagram), the kernel UDP receive buffer of the single server socket (default size on Windows, never enlarged by lightyear: a long server frame with 1000 bots sending at tick rate can overflow it and produce real drops that crossbeam's unbounded channels never show), per-address HashMap demux, and loopback/NIC limits. What both reveal: lightyear packetization, fragmentation at MTU 1472, reliability/acks, netcode encryption (if netcode is used with crossbeam).
- Ports: 1000 UDP bots on one machine need 1000 ephemeral local ports (bind `127.0.0.1:0` or a LAN IP with port 0); fine within OS limits but worth noting for a LAN generator machine.
- Recommended split: crossbeam + stepper-style determinism for correctness/regression tests with tens of bots; UDP from a separate process (ideally a separate machine on the LAN, respecting the X1 rule of LAN-only exposure) for capacity numbers.
- Our dev key is all-zero and `Authentication::Manual` generates tokens client-side; the bot harness can reuse it against a dev server, but not against a server configured with a real key (that would need the connect-token path).

### Gaps
- Default Windows UDP receive-buffer size and its overflow behavior under this load were not researched here.
- Netcode token replay cache (`TokenEntries`) behavior with hundreds of near-simultaneous connects was not analyzed in depth; its `find_or_insert` keeps at most one entry in practice (replaces the "oldest" whenever the list is non-empty), which looks benign for load tests but is an observation from reading, not a verified behavior.

## Q4. Server-side limits and O(clients) / O(entities × clients) code paths

### Takeaway
The hard cap is netcode `max_clients` (default 256, configurable). The dominant per-tick cost is
bevy_replicon's single-threaded `collect_changes`, whose inner loops are entities × clients and
entities × components × clients over every changed archetype, with a per-client hash lookup in
each iteration; rooms cut bandwidth but not this traversal (issue #1350). Serialization is shared
(once per component), but packet building, priority, encryption and socket sends are per client.

### Cited Findings
- Netcode cap: `pub const MAX_CLIENTS: usize = 256;` in [lightyear_netcode 0.31.0 server.rs](https://docs.rs/crate/lightyear_netcode/0.31.0/source/src/server.rs) (local line 32); `NetcodeConfig::with_max_clients(n)` / pub field `max_clients` forwarded to `ServerConfig::max_clients` — [server_plugin.rs](https://docs.rs/crate/lightyear_netcode/0.31.0/source/src/server_plugin.rs) (local lines 59-148). On each connection request, `num_connected_clients()` (a full `.iter().filter(..).count()` over the connection HashMap, O(clients)) is compared to `max_clients` and a `DeniedReason::ServerFull` packet is sent — server.rs local lines 746-754, 1164-1170.
- Netcode server per-client loops: `check_for_timeouts` iterates all client ids (local 845-847); the `send` system iterates each server's `LinkOf` children and, per connected client, encrypts and sends every payload then `send_keepalives`; the code comment says "we should be able to do ParIterMut ..." (the server loop itself is `adaptive_for_each_mut!` over servers, i.e. one server = serial over its clients) — [server_plugin.rs](https://docs.rs/crate/lightyear_netcode/0.31.0/source/src/server_plugin.rs) (local lines 183-270).
- `collect_changes` ([bevy_replicon 0.45.9 server.rs](https://docs.rs/crate/bevy_replicon/0.45.9/source/src/server.rs), local lines 776-1083): collects all clients into a `Vec` each tick ("according to our benchmarks it's much faster to collect them once into a `Vec`"); drains each client's `visibility.changed`; skips an archetype only if no scan invalidation, not dirty, no `has_pending_replication`, and no component storage changed since `last_tick`; otherwise for each entity calls `needs_replication` (an `any` over all clients, each doing `visibility.get(entity)` and `client_ticks.entities.get(&entity)`), then loops all clients for insertion detection, then for each component loops all clients (visibility lookup, entity-ticks lookup, priority check `base_priority * tick_diff >= 1.0`, write), then loops all clients again to update ticks. Components are serialized once and cached (`write_cached_component`); diff-cursor components are serialized per client (`serialized.write_component` when `diff_cursor` is some).
- `has_pending_replication = true` whenever any client still needs a change ("priority may delay sending, or a mutation packet/ACK may be lost"), which forces the archetype to be revisited next tick even without new changes — same function.
- Other O(clients) replicon systems in the same file: `send_messages` loops all clients building Updates/Mutations messages (local 1152-1205); `collect_mappings`, `collect_despawns`, `collect_removals` loop clients per despawned/removed entity (local 450-700).
- Per-client visibility storage: `ClientVisibility { hidden: EntityHashMap<FiltersMask>, lost: EntityHashMap<FiltersMask>, changed: EntityHashSet }`, `get(entity)` = `self.hidden.get(&entity)` — a blacklist of hidden entities per client — [bevy_replicon 0.45.9 server/visibility/client_visibility.rs](https://docs.rs/crate/bevy_replicon/0.45.9/source/src/server/visibility/client_visibility.rs) (local lines 19-33, 182-184).
- Visibility filter hooks: inserting a filter component on an entity evaluates `is_visible` for every client (`for (client, client_component, mut visibility) in &mut clients`); inserting the client component evaluates every filtered entity (`for (entity, component) in &entities`) — [bevy_replicon 0.45.9 server/visibility.rs](https://docs.rs/crate/bevy_replicon/0.45.9/source/src/server/visibility.rs) (local lines 130-215).
- Lightyear rooms: `Rooms` is an immutable component (a `FixedBitSet`) implementing `VisibilityFilter` with `type ClientComponent = Self`, visible if `intersection_count > 0`; `RoomId(u16)`, allocated by `RoomAllocator` — [lightyear_replication 0.31.0 visibility/room.rs](https://docs.rs/crate/lightyear_replication/0.31.0/source/src/visibility/room.rs) (local lines 1-165).
- Issue #1350 (open, label A-Replication): a contributor profiling a game server found `bevy_replicon::server::collect_changes` "currently a bottleneck"; steady-state work is roughly "replicated entities × replicated components × connected clients"; rooms reduce bandwidth but do "not reduce traversal to only relevant entity/client pairs". Proposed fix: an interest-based candidate client index (more bookkeeping/RAM). Replicon's maintainer replied candidate iteration would be slower since replicon iterates archetypes, called the loop "very tight", and recommended a multi-world setup for world partitions. Lightyear's maintainer: "The main benefit of replicon's ordering is that a component is only serialized once." No client/entity counts or timings were given. Replicon's maintainer also explained there are no threads because everything is serialized once and clients reference ranges in one buffer, which saves memory with many clients — [lightyear issue #1350](https://github.com/cBournhonesque/lightyear/issues/1350).
- Lightyear server bridge: `receive_server_packets` loops every `ClientOf` transport and its replicon channels; `send_server_packets` drains `ServerMessages` and does one `transports.get(client)` + `send_erased` per message — [lightyear_replication 0.31.0 server.rs](https://docs.rs/crate/lightyear_replication/0.31.0/source/src/server.rs) (local lines 184-222).
- Replicate/target hooks: `handle_new_client_visibility` loops all `Replicate`, `PredictionTarget`, `InterpolationTarget` and controlled entities when a client connects (O(entities) per join) — [lightyear_replication 0.31.0 send.rs](https://docs.rs/crate/lightyear_replication/0.31.0/source/src/send.rs) (local lines 727-770).
- Lightyear transport per link per frame (`TransportPlugin::buffer_send`, parallel across links via `adaptive_for_each_mut!`): drains the channel queue, `priority_manager.clear()`, collects candidates from every channel sender, `prioritize`, then `build_next_packet` in a loop with optional compression and MTU-based fragmentation; per-channel `send_frequency` and `priority`; `PriorityConfig { bandwidth_quota: Quota::per_second(56000), enabled: false }` by default ("Number of bytes per second that can be sent to each client") — [lightyear_transport 0.31.0 plugin.rs](https://docs.rs/crate/lightyear_transport/0.31.0/source/src/plugin.rs) (local lines 400-640); [packet/priority_manager.rs](https://docs.rs/crate/lightyear_transport/0.31.0/source/src/packet/priority_manager.rs) (local lines 14-30); [channel/builder.rs](https://docs.rs/crate/lightyear_transport/0.31.0/source/src/channel/builder.rs) (local lines 95-124).
- Broadcast messages: `MultiMessageSender` serializes a non-entity-mapped message once and clones the bytes per target; entity-mapped messages are serialized per target — [lightyear_messages 0.31.0 multi.rs](https://docs.rs/crate/lightyear_messages/0.31.0/source/src/multi.rs) (local lines 30-78).
- Server UDP send/receive: one socket; `send` iterates child links with `send_to` per payload; `receive` loops `recv_from` and looks up the source address in a HashMap — [lightyear_udp 0.31.0 endpoint.rs](https://docs.rs/crate/lightyear_udp/0.31.0/source/src/endpoint.rs) (local lines 143-230).
- Replicon benchmarks (repository master, not 0.45.9-verified) only run server-side cases for 1 and 20 clients (`for clients_count in [1, 20]`), with up to 50,000 world entities, 500-entity batches, sparse visibility/mutation variants — [bevy_replicon benches/replication.rs](https://raw.githubusercontent.com/simgine/bevy_replicon/master/benches/replication.rs).

### Inferences
- Rough order of magnitude for our case: with C clients and E replicated entities that change every tick (players moving, each with k replicated components), `collect_changes` performs on the order of E × k × C inner iterations per tick, each with at least two hash lookups (`visibility.hidden`, `client_ticks.entities`). E.g. 1000 players × 3 components × 1000 clients ≈ 3 million iterations per server tick, single-threaded, regardless of rooms. With rooms/AOI, invisible pairs are skipped early in each iteration but still visited. This is the first wall to measure; the bot harness must record `collect_changes` time per tick (tracing span) as clients scale.
- Blacklist visibility memory: in a large world where each client sees a small fraction of entities, `ClientVisibility.hidden` holds most entities per client, i.e. O(C × E) memory, and every Rooms change on a client re-evaluates all filtered entities (O(E)) and on an entity re-evaluates all clients (O(C)). Frequent AOI room changes (players crossing chunk boundaries) cost O(C + E) per change.
- `has_pending_replication` plus mutation priority and lost-ack resends means archetypes with even one lagging client are rescanned every tick; lossy bots (link conditioner) will raise server CPU, which is worth testing explicitly.
- Per-client fixed costs per frame scale linearly and are parallel across links in lightyear (transport, messages, UDP send on client side), but serial inside netcode server `send` (encryption per packet) and replicon (`collect_changes`, `send_messages`).
- Netcode `max_clients` must be raised (via our `max_players` config) before testing beyond 256; the server answers extra connections with `ServerFull` denial packets.
- Default bandwidth limiting is disabled, so a load test measures unbounded per-client output unless `PriorityConfig.enabled` is set; the 56 KB/s default quota is a useful reference cap per client.
- `RoomId` is `u16`, so at most 65,536 rooms per server, and `RoomAllocator::allocate` panics on overflow (`expect("RoomId overflow")`), relevant if rooms map to chunks or regions.

### Gaps
- No published numbers (ms per tick, clients, entities) for lightyear 0.31 or bevy_replicon 0.45.9 at 100-1000 clients were found; issue #1350 gives none either.
- Whether bevy_replicon 0.45.9 parallelizes any part of server sending: no `par_iter` or `ComputeTaskPool` use was found in `src/server.rs` (grep), consistent with the maintainer's "no threads" statement, but other server files were not exhaustively checked.
- Channel buffer sizes / backpressure in lightyear transport for slow clients were not analyzed (reliable channels resend until acked; unbounded growth for a stalled client was not verified).

## Q5. lightyear_metrics: what it exposes and per-client reading

### Takeaway
`lightyear_metrics` is a `metrics`-crate recorder (`MetricsRegistry`, `MetricsPlugin`) storing
counters, gauges and histograms; lightyear's instrumentation keys are global (no per-link label),
so totals across all clients are visible but not per client. Per-client numbers must come from
per-link components: `Link.stats` (RTT, jitter), the per-link `PingManager` and transport channel
stats, or from the bot side (each bot App has its own link).

### Cited Findings
- Crate surface: `MetricsPlugin::new(Option<MetricsRegistry>)` / `with_registry`, `ClearBucketsSystem`, `MetricsRegistry` with `get_counter_value`, `get_gauge_value`, `get_histogram_mean`, `all_metrics`, `reset_metric`, `fetch_global_metric_value`, a `GLOBAL_RECORDER` under `std`; re-exports `metrics` and `metrics_util` — [lightyear_metrics 0.31.0 lib.rs / registry.rs / plugin.rs](https://docs.rs/crate/lightyear_metrics/0.31.0/source/src/registry.rs) (local registry.rs lines 30-190).
- Keys recorded across lightyear 0.31 crates (grep of `metrics::counter!/gauge!/histogram!`): `packets/send`, `packets/send_ack_only`, `packets/send_ack_eliciting`, `packets/received`, `packets/lost`, `packets/acked`, `transport/send_bytes`, `transport/recv_bytes`, `transport/packets_lost`, `transport/compression_saved_bytes`, `transport/compression_abandoned`, `channel/send_bytes|send_messages|recv_bytes|recv_messages` labelled by `"channel"`, `message/send` and `message/send_bytes` labelled by `"message"` type name, `udp/send` (gauge incremented by payload length), `prediction/rollback/count`, `prediction/rollback/ticks`, plus timer gauges. None carry a client/link label — local grep over `lightyear_*-0.31.0/src`, e.g. [lightyear_udp lib.rs](https://docs.rs/crate/lightyear_udp/0.31.0/source/src/lib.rs) local line 174, [lightyear_transport plugin.rs](https://docs.rs/crate/lightyear_transport/0.31.0/source/src/plugin.rs) local line 639.
- Per-link stats: `LinkStats { rtt: Duration, jitter: Duration }` ("Transport-observed statistics for a `Link` ... intentionally lightweight") on each `Link` — [lightyear_link 0.31.0 lib.rs](https://docs.rs/crate/lightyear_link/0.31.0/source/src/lib.rs) (local lines 297-307). Transport has `ChannelSendStats { num_single_messages_sent, num_fragment_messages_sent, num_bytes_sent }` per channel sender — [lightyear_transport channel/stats.rs](https://docs.rs/crate/lightyear_transport/0.31.0/source/src/channel/stats.rs) (lines 1-30, `pub(crate)` module).
- The UDP `udp/send` gauge and transport metrics are behind the `metrics` cargo feature (`#[cfg(feature = "metrics")]`) — [lightyear_udp lib.rs](https://docs.rs/crate/lightyear_udp/0.31.0/source/src/lib.rs) local lines 172-174.

### Inferences
- On the server, lightyear metrics give aggregate bytes/packets per second across all clients (divide by C for an average); per-client distribution (worst client) needs a custom system reading each `ClientOf` entity's `Link.stats` and our own byte counters, or computing per-bot stats on the bot side where each App has exactly one link. Since bots in separate Apps each have their own `World`, but `metrics`' global recorder is process-wide, a bot process with many Apps would merge all bots' metrics too unless each App uses a separate `MetricsRegistry` (not verified that lightyear routes macros to a per-App registry; the `metrics` macros use the global recorder).
- Packet loss per client is not directly exposed as a per-link field in 0.31 (only the global `packets/lost` counter); it must be derived on the bot side.

### Gaps
- Whether `ChannelSendStats` is readable from outside the crate (module is `pub(crate)`) and whether `PingManager` exposes per-link loss was not fully checked.

## Q6. Existing benchmarks, stress examples, client-count discussions

### Takeaway
None found for lightyear 0.31 at scale. The only concrete data points are replicon's own benches
(1 and 20 clients) and the qualitative bottleneck report in lightyear issue #1350.

### Cited Findings
- Issue #1350 is the only lightyear thread found that discusses server scaling with many clients; it names `collect_changes` as a bottleneck without numbers — [lightyear issue #1350](https://github.com/cBournhonesque/lightyear/issues/1350).
- bevy_replicon benches: server-side `changes_send`, `mutations_send`, `mutations_visibility_send`, `sparse_visibility_send`, `idle_send`, `sparse_mutations_send`, `mixed_archetypes_send`, `mixed_structural_send`, `mixed_visibility_send`, `once_mutations_send` for 1 and 20 clients; client-side `changes_receive`, `mutations_receive` with one client; constants `WORLD_ENTITY_COUNT = 50_000`, `BATCH_ENTITY_COUNT = 500` (master branch) — [bevy_replicon benches/replication.rs](https://raw.githubusercontent.com/simgine/bevy_replicon/master/benches/replication.rs).
- A web search for lightyear many-client load tests found nothing beyond small demos (README demo with 2 clients) and a compile-time benchmark mention — [lightyear README](https://raw.githubusercontent.com/cBournhonesque/lightyear/main/README.md) (search result summary, page not fully read); [lightyear_web CHANGELOG](https://docs.rs/crate/lightyear_web/latest/source/CHANGELOG.md).
- A search for bevy_replicon many-client performance problems surfaced no issue reports — [bevy_replicon repository](https://github.com/simgine/bevy_replicon).

### Inferences
- Our harness will produce the first numbers for this stack at 100-1000 clients; it should record, per server tick: total tick time, `collect_changes` span, netcode send/receive spans, transport `buffer_send` span, aggregate bytes out, plus per-bot RTT and inbound bytes, at client counts 10, 50, 100, 250, 500, 1000.

### Gaps
- Discord discussions were not accessible; GitHub discussions/releases for lightyear 0.31 were not read in full.
- lightyear's repository examples were not inspected for a stress/bot example (the `lightyear_tests` tree path on GitHub returned 404; docs.rs source was used instead).
