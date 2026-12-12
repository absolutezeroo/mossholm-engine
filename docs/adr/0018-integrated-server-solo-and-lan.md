---
status: Proposed
date: 2026-12-08
decision-makers: project owner
consulted: Claude agent (notes `research_notes/Integrated server solo and LAN/integrated_server.md`)
---

# ADR-0018: Integrated server for solo and LAN, in a new `game` binary that assembles `game_client` and `game_server`

> Owner's decision on 2026-12-08: a **new `game` binary crate** assembles `game_client` and `game_server` as libraries; the dedicated `game_server` binary stays; only `game` may depend on both. Status left at "Proposed": to move to "Accepted" after review.

## Context and problem statement

Solo play must run without launching a separate server, and a solo game must be able to "open to LAN" as in Minecraft. Minecraft Java's model: an `IntegratedServer` on its own thread in the client's process, a local connection that goes through the same packet pipeline, and "Open to LAN" which publishes that same server on a real port and announces the game over multicast (224.0.2.60:4445, every 1.5 s) (minecraft.wiki *Multiplayer*, Yarn `IntegratedServer`, read by the notes on 2026-12-07). Today, `game_client` only has a `main.rs`, only plays over the network, and is not allowed to depend on `game_server` (which pulls in `game_persistence`). We must decide where the executable lives, how the two Bevy `App`s coexist, how the LAN is opened and announced, and how solo play is paused. Creating a crate and changing the dependency rules requires an ADR.

## Decision drivers

- A single client code path: solo must play exactly as against a remote server (prediction, server validation, same protocol).
- Strict and checked dependency rules (INV-11): the client depends neither on persistence nor on the server.
- No `unsafe` (INV-04), nothing blocking in the tick (INV-09).
- LAN security: X1 gate (INV-20), no public netcode key on the network.
- Simplicity for a solo developer, and little dependence on the unstable areas of lightyear 0.31.0.

## Considered options

Topology:
1. **Two Bevy `App`s in one process**: the server `App` on its own thread, linked to the client `App` by lightyear's in-memory `CrossbeamIo` transport.
2. lightyear's `HostClient` mode: client and server in the same `App` and the same `World`.
3. Server as a `SubApp` of the client.
4. Launch the `game_server` binary as a child process.

Location of the executable:
- a. **New `game` binary crate**, which depends on `game_client` (library) and on `game_server` (library).
- b. Make persistence optional (feature) in `game_server` and let `game_client` depend on it.

## Decision

Chosen options: **1 and a**.

**The `game` crate.**
- `crates/game`, binary only: it builds the client `App`, starts the integrated server when needed, and carries the solo / LAN menu. It is **the only crate** that may depend on both `game_client` and `game_server`.
- `game_client` gains a library target: the content of its `main.rs` moves behind a plugin or an entry function (`ClientPlugin` or `game_client::run` *(planned)*). It keeps a thin `main.rs` that calls it, for the network dev loop without compiling the server or `sqlx` (point to be confirmed).
- `game_server` is already library + binary; it exposes what is needed to build the server `App` **without** `LogPlugin` and with a transport provided by the caller. The dedicated `game_server` binary stays.
- `cargo xtask deps-check` rules (`FORBIDDEN_DEPS` of `crates/xtask/src/main.rs`, to be extended by the PR that creates the crate, **not by this ADR**): `game_client` forbids `game_server` (in addition to `game_persistence`, `sqlx` and `game_worldgen`); `game_server` forbids `game_client`. `deps-check` checks each package separately: the `game` binary does contain `sqlx` and rendering, that is intended.
- In `game`, Bevy features are unified (rendering included): the server code must not assume it is compiled without rendering, but the server `App` only adds `MinimalPlugins`.

**Two `App`s, two threads, without `unsafe`.**
- `App` is not `Send` in Bevy 0.20.1 (`RunnerFn = Box<dyn FnOnce(App) -> AppExit>`, without a `Send` bound, read in `bevy_app-0.20.1/src/app.rs`). The server `App` is therefore **built inside** the thread that is spawned (`std::thread::Builder::new().name("server")`); only the configuration (`Send`) and the server half of `CrossbeamIo::new_pair()` cross the boundary. The `unsafe impl Send for SendApp` trick from lightyear's examples is forbidden here (INV-04).
- The server thread runs its own loop (`update()` then waiting for the rest of `TICK_DURATION`), or `ScheduleRunnerPlugin` with a system that emits `AppExit` when the stop flag is raised. The server keeps its own clock (`Time` is a per-`World` resource).
- The client `App` stays on the main thread (window). It is built **first**: Bevy's task pools are global statics (`OnceLock`, `bevy_tasks` 0.20), so the `TaskPoolOptions` of the first `App` apply to both. Server generation and client meshing therefore share the same pools; to be measured.
- `LogPlugin` is added **only once**, in the client `App` (a second call logs "*Could not set global logger…*").
- Local connection: the client uses `spawn_client(auth, transport)` with the client half of the `CrossbeamIo`, like the existing tests (`crates/game_net/tests/client_server.rs`). Prediction stays active: the in-memory trip costs up to one server frame plus one client frame, and solo thus keeps the same code path as the network.
- Start-up: the server thread loads the world (SQLite, ADR 0006 amended on 2026-12-08), the global map (ADR 0016) and generates what is needed; the client shows a loading screen until the server is `Started`, then connects.
- Shutdown: shared stop flag (`Arc<AtomicBool>`) raised by the client on `AppExit` or when the window is closed, then `join()` of the server thread from the client thread. The server saves before exiting, outside the tick (INV-09). We **never** join from the server thread (same trap as Minecraft's `stop(waitForShutdown)`).

**Per-session netcode key, never the dev key.**
- The integrated server generates a random key per session (`lightyear_netcode::crypto::generate_key()`, seen in the 0.31.0 source code). The local client authenticates with `Authentication::Manual` using this key, which never leaves the process. This is not `DEV_PRIVATE_KEY`: solo works without the `dev` feature, and the rule "the dev key never enters a build without `dev`" is unchanged.
- A LAN player receives a `ConnectToken` signed with this key, issued by the host (model of lightyear's `auth` example: a small TCP service that hands out tokens). The `client_id` is chosen by the host, never by the requester (no spoofing of the host's id). This service is a new input path: bounded reads, timeout, rate limited per source address, private or link-local sources only, `server-authority-review` review. An access code displayed by the host may gate the handing out of the token (point to be confirmed).

**"Open to LAN".**
- `ServerUdpIo` and `LocalAddr(ip_lan:port)` are added **on the same server entity** as the crossbeam link: a single started server per `App` is mandatory (beyond that, lightyear classifies the topology as `MultipleStartedServers`, invalid). UDP links are marked `UdpLinkOfIO`, which distinguishes them from the crossbeam links of the same server; netcode handles all `LinkOf`s whatever the transport.
- The game socket is bound to **the IP address of the LAN interface**, never to `0.0.0.0` nor to a public address: the `check_exposure` rule of `crates/game_server/src/config.rs` applies as is, and the "Open to LAN" click stands in for the dedicated server's `VOXEL_ALLOW_LAN=1`.
- `NetcodeConfig.server_addr_check` stays `true` (UDP needs it): the local client's token or manual authentication must target the expected address, or the crossbeam's fake address is added to `additional_expected_addresses`.
- INV-20 and the X1 gate are **unchanged**: LAN only, trusted network. With lightyear 0.31.0, a connected client can still exhaust memory (#1808, #1815) and the host cannot kick a single client (#1812).

**LAN discovery over UDP multicast.**
- Our own group and port, not Minecraft's: **`239.255.86.79:45860`** (constants `LAN_DISCOVERY_GROUP` and `LAN_DISCOVERY_PORT` *(planned)* next to `DEFAULT_SERVER_PORT`, in `game_net`). 239.0.0.0/8 is the administratively scoped range and 239.255.0.0/16 the local scope (RFC 2365, from memory, **not verified**); port collision with the IANA registry **not verified**.
- Announcer (server thread, only while the game is open): one datagram every 1.5 s, TTL 1 (`set_multicast_ttl_v4(1)`: does not cross routers). Fixed and versioned content: magic, `PROTOCOL_VERSION`, game port, bounded game name (UTF-8, capped length). No key, no token. The host's address is the datagram's source. This format is on the wire: its creation and each subsequent change follow INV-06 (`PROTOCOL_VERSION` + 1, changelog, golden).
- Listener (client, only on the game search screen): `std::net::UdpSocket` (`join_multicast_v4`, non-blocking reads drained once per frame). `socket2` 0.6.5, already in `Cargo.lock` as a transitive dependency, is only used if several clients on the same machine must listen on the port (`set_reuse_address`); adding it directly goes through `[workspace.dependencies]` (INV-14). The datagram is decoded with bounds, without panicking; non-private source rejected; 32 entries at most; one announcement per second per source; expiry after 5 s of silence; name sanitised before display.

**Pausing solo play.**
- When the menu is open and **no LAN player is connected**, only the server's **simulation** is paused (run condition on its `FixedUpdate` sets, or `Time<Virtual>::pause()`), and the client stops sending inputs. The network keeps running: netcode drops a client after `client_timeout_secs` (3 s by default) without packets.
- As soon as a LAN player is connected, no more pause (Minecraft's rule).
- On pausing and on exit, the server saves, outside the tick (INV-09).

> Summary: in the context of a game that must be playable alone and open to the local network without a server to launch, facing the risk of two client code paths and weakened dependency rules, we choose a `game` binary that runs the server `App` on its own thread, linked to the client by crossbeam, with a per-session netcode key, a UDP socket added to the same server for the LAN and a multicast announcement, to get solo play identical to networked play and intact crate boundaries, accepting two copies of the world in memory and several unproven lightyear points.

### Consequences

- Positive: a single client code path (prediction, protocol, server validation) tested by solo as well as by the network; the integrated server runs exactly the dedicated server's code.
- Positive: `game_client` and `game_server` stay independent; the rule "only `game` assembles" is checked mechanically.
- Negative: two worlds in memory (the `ServerWorld` with its encoded messages, and the client's `VoxelWorld`), like Minecraft; to be measured before optimising (sharing through `Arc` ruled out for now: it would bypass the network path for the host alone).
- Negative: one more crate, and the player's binary embeds `sqlx` and SQLite.
- Negative: new input paths (token hand-out, listening for announcements), to be bounded and reviewed.
- Code and agents:
  - workspace map in `AGENTS.md` and `docs/ARCHITECTURE.md`: `game` row (updated with this ADR);
  - `FORBIDDEN_DEPS`: entries `game_client → game_server` and `game_server → game_client` (PR that creates the crate);
  - `crates/game/AGENTS.md` to write with the crate; `crates/game_client/AGENTS.md` (library target, solo session key, launch command) and `crates/game_server/AGENTS.md` (building the `App` without `LogPlugin`, announcer) updated by the implementation PRs;
  - "Run" command of `AGENTS.md`: `cargo run -p game` for solo, once the crate exists;
  - terms added to `docs/GLOSSARY.md` (integrated server, open to LAN, LAN discovery, session key);
  - new invariant INV-21 in `docs/INVARIANTS.md` (the client does not generate terrain and receives neither the seed nor the global map); INV-11 specifies "client without server".

### Confirmation

- `cargo xtask deps-check`: `game_client` without `game_server`, `game_persistence`, `sqlx`, `game_worldgen`; `game_server` without `game_client`.
- Integration test in `game` (or `game_server/tests`): server on one thread, client on another, crossbeam connection, shutdown by flag then `join()` without blocking or panicking.
- Test: a server with a crossbeam link **and** a UDP link on `127.0.0.1` accepts both clients, which see each other.
- Pause test: simulation frozen for more than 3 s without disconnecting the local client; no pause as soon as a second client is connected.
- Tests of the announcement format (golden, round-trip proptest, maximum size) and of the listener (public source, flood, overly long name refused).
- `server-authority-review` review of the token service and of the listener.
- To be called into question if crossbeam + UDP on the same server does not work with lightyear 0.31 (fallback: restart the server `App` with UDP when opening to LAN), or if solo memory exceeds a budget to be set.

## Pros and cons of the options

### 2. `HostClient`
- Pro: a single `App`, no transport for the host, shown by lightyear's examples.
- Con: prediction is disabled for the host (`should_run` excludes `HostClient`, `lightyear_prediction-0.31.0/src/plugin.rs`), hence a second gameplay path; client and server resources in the same `World` (two `VoxelWorld`s, `SimPlugin` registered twice); server tick tied to the frame rate; open bugs on the host's inputs (#1816 in 0.31, #1348) and a long list of closed bugs in the same place.

### 3. `SubApp`
- Pro: separate `World`, provided for by Bevy.
- Con: updated from the client's frame loop: the server tick depends on the frame rate and stops if the window is minimised or blocked by vsync.

### 4. Child process
- Pro: total isolation, no change to the crates.
- Con: two executables to ship and keep in sync, UDP transport over loopback even in solo, shutdown and errors harder to coordinate, no "open to LAN" mode without restarting.

### b. Optional persistence in `game_server`
- Pro: no extra crate.
- Con: `game_client` would depend on the server; the rule "client without server" would no longer be checkable, and Cargo's additive features would end up re-enabling persistence.

## Open points and references

- **Not verified**: a lightyear 0.31 server with crossbeam and UDP links at the same time (deduced from the docs of `UdpLinkOfIO` and from the netcode query, without an upstream example or test). First test to write.
- **Not verified**: adding `ServerUdpIo` to a server that is already `Started`. Fallback: save and restart the server `App` with UDP, the local client reconnects.
- **Not verified**: behaviour of lightyear's tick synchronisation and timeline when the server's simulation is paused (risk of a long rollback on resume). Fallback: keep the tick running and ignore inputs during the pause.
- **Not verified**: Windows firewall prompt on the first `bind`, multicast reception and multicast loopback under Windows.
- **Not verified**: no client plugin (winit, audio, gilrs) gets in the way of a second `App` on a secondary thread (the server `App` only has `MinimalPlugins`).
- Choice of the LAN interface: the standard library does not enumerate interfaces; `if-addrs` 0.16.0 (crates.io, 2026-12-07) would be a new dependency, to avoid if a std trick is enough.
- **Identity of the host before "open to LAN" (added 2026-12-09, ADR 0026 amendment)**: the integrated server grants the host its abilities (flight) by `PeerId::Netcode(1)`, and under `Authentication::Manual` a client picks its own `client_id`. Safe while the only link is the in-memory one; before LAN opens, identify the host by the server-side entity of its in-memory link, or require host-issued connect tokens (ids assigned by the host), so a LAN player cannot claim id 1. **Closed by step S4c-4 (2026-12-11)**: the host is the link marked `HostLink` (below), whatever its client id.
- Access code mandatory or not for the token hand-out; transport of the hand-out (dedicated TCP or request/response on the discovery socket).
- Keep or remove the thin `main.rs` of `game_client`.
- Measurements: solo memory, actual crossbeam round trip (lightyear's RTT in the tests), contention on the task pools.
- Sources: notes `research_notes/Integrated server solo and LAN/integrated_server.md` (source code of lightyear 0.31.0, bevy_app 0.20.1, bevy_tasks and bevy_log 0.20, socket2 0.6.5 in the cargo registry; lightyear examples at tag 0.31.0; minecraft.wiki; Yarn; lightyear issues #1348, #1808, #1812, #1815, #1816, #1818).

## Amendment (2026-12-11): the host identified by its link (step S4c)

From step S4c (`reports/Player persistence S4c.md`, decision 4, accepted on 2026-12-11), the `game` binary marks its in-memory link with a `HostLink` component, and the server resolves that link to the identity `local_host` (empty subject): the host's character belongs to the world, not to a profile, so a lost profile never strands a single-player character. The host's abilities (`FlightPolicy::host`) are keyed on that resolution instead of `PeerId::Netcode(1)`, which closed the open point "Identity of the host before open to LAN" above when S4c-4 landed (2026-12-11). At the LAN step a `lan_device` identity can be linked to the same `PlayerId`.

## Amendment (2026-12-12): started from the menu, LAN-ready at creation (steps M0 and LAN)

From step M0 (`reports/First game menu M0.md`, decisions accepted by the owner on 2026-12-12; ADR 0028 for the client side), the integrated server is no longer started before the window: the menu starts it at runtime, and its thread opens the world (lock, database), generates the spawn area, runs, saves and closes the world, reporting progress on a channel; quitting polls the thread behind a "Saving world" screen. Findings read in the lightyear 0.31.0 sources that change the LAN design:

- **LAN-ready at creation.** netcode fixes `max_clients` and `server_addr_check` when the server is created: the integrated server is created with `max_clients = 1 + max_lan_guests` (a configuration value, default 4, INV-22) and a connection request handler that refuses every request but the host's while LAN is closed. `server_addr_check` stays `false`: the per-session key is unique to this server, and turning it on without a bound address breaks the host's in-memory connection.
- **Opening LAN** adds a UDP endpoint to the already-started server entity (`LocalAddr` on the checked private LAN address, `ServerUdpIo`, `LinkStart`): netcode then serves the crossbeam host link and UDP guests together. **Closing LAN is not offered**: `Unlink` or `Stop` on the server entity drops every link, the host's included; LAN stays open until the world closes.
- **Our own guards**: lightyear spawns a link per new source address and never removes one that does not connect, and checks no address range: the server filters non-private peers and reaps unauthenticated UDP links (step LAN-1, `game_server::lan`, with a cap on waiting links and a packet budget per waiting link). The address filter is a defence in depth only (a LAN address can be forged, a NAT can hide an outside one): INV-20's barrier is the bind on a private address with no port forwarding.
- **Guest identity**: the host hands out connect tokens (a bounded TCP service on the LAN address, timeout, per-source rate limit, a six-digit access code shown by the host) whose user data carries a stable guest device id; the server reads it from the link (`TokenUserData`) and resolves a `lan_device` identity, never from a message (INV-28). Ids handed out exclude `LOCAL_CLIENT_ID`. Known limit, accepted for a trusted network until X1 (review of step LAN-2a): the device id is a bearer value the guest chooses; whoever steals another guest's id and has the code gets that guest's player (one live session still); a guest sends the same id to every host it joins, so a hostile host can replay it to other hosts (security review of LAN-2c). The world stores only a keyed hash of it. X1 replaces it with a device key pair and a signed challenge, or accounts; a per-world derived id was considered and left to that step. Plain TCP exposes the token to a sniffer: "trusted network only" until X1 (preferably X1a before the token service).
- **Discovery**: a multicast announcement every 1.5 s on `239.255.86.79:45860`, TTL 1, sent and received through `socket2` (choosing the outgoing interface and sharing the port, which `std::net` cannot); the payload is bounded and validated by the receiver like any peer input.
