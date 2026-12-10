# Debug tooling: graphs, debug views, free camera, agent channel

The game has a text-only F3 overlay. Developers need more than that: graphs with budget lines, visual debug views, a way to fly around, and a machine-readable channel so that an AI coding agent, which cannot see the screen, can query state, read time series, take screenshots and reproduce bugs. The research shows that Bevy 0.20.1 already ships almost everything needed for the in-game part (free camera, diagnostics, gizmos, a frame-time graph to fork), so no UI crate is required. True flying is a different problem from a free camera: with an authoritative server and client prediction, it must be a server-granted movement mode. Detailed notes and sources: `research_notes/Debug tooling/` (`bevy_debug_ecosystem.md`, `debug_tooling_design.md`, `agent_debug_channel.md`).

## What good debug tooling looks like

Minecraft's F3 is the reference: a text screen, F3+key chords for views (chunk borders F3+G, hitboxes F3+B), and since 1.20.2 separate charts for frame time, tick time, ping and bandwidth, plus `/tick freeze|step|rate` and `/debug start|stop` profiling. Luanti draws profiler graphs and grants `fly`/`noclip`/`fast` as privileges; Veloren uses egui debug windows and admin commands. Source's `net_graph`, Unreal's `stat unit` / `stat net` and network emulation (`PktLag`, `PktLoss`) show the same lessons:

- graph **frame time**, not FPS, with min/avg/p99 and fixed budget lines (16.7 ms, 33.3 ms); never auto-scale silently;
- chords must swallow the key (F3+1 must not also select hotbar slot 1) and bind by **physical key** (the developer uses AZERTY);
- one command system, not several that drift apart;
- dev tools are compiled out of player builds; server diagnostics are not shown to every player in network play.

## Bevy 0.20.1 covers the in-game part

| Need | Bevy 0.20.1 | Notes |
|---|---|---|
| Free camera | `bevy::camera_controller::free_camera::{FreeCameraPlugin, FreeCamera, FreeCameraState}`, feature `bevy/free_camera` | its default keys are the movement keys: our player input must stop while it is active |
| Custom metrics | `register_diagnostic`, `Diagnostics::add_measurement`, `DiagnosticsStore`, `Diagnostic::values()` | history 120 samples by default (`with_max_history_length`); `iter()` order is unspecified, sort by path |
| Built-in metrics | `EntityCountDiagnosticsPlugin`, `RenderDiagnosticsPlugin` (GPU timings, Vulkan/DX12), `SystemInformationDiagnosticsPlugin` | |
| Graph | `FpsOverlayPlugin` frame-time graph (`bevy/bevy_dev_tools`) | a `UiMaterial` + shader buffer (~200 lines, MIT/Apache) hard-wired to frame time: fork it into a generic "graph any diagnostic" widget |
| Debug views | `Gizmos` (immediate), `GizmoAsset` + `Gizmo` component (retained, for all chunk borders), one `GizmoConfigGroup` per toggle | |

Third-party: `bevy_egui 0.43.1` + `egui_plot 0.37` (not 0.39) + `bevy-inspector-egui 0.38` exist for Bevy 0.20, about 18 extra crates. `iyes_perf_ui`, `bevy_screen_diagnostics` and `bevy_flycam` are not ported to 0.20. Recommendation: no egui for now; reconsider when we want an entity inspector.

## Flying: free camera now, true fly with roles

- A **free camera** is client-only: no protocol change, no `game_sim` change. While detached, the client sends an empty movement input so the player stands still. Limit: it only sees chunks the server streams around the player (the client never names a chunk, INV-18).
- **True fly / noclip** must be a server-granted movement mode (walk / fly / noclip) inside `game_sim`, carried by a replicated, predicted component, speed-capped on the server. Minecraft grants abilities from the server and kicks unauthorised flight; Veloren sends fly as an input to its simulation. Luanti's privilege UX is right but its movement is client-authoritative, which we must not copy (INV-01). This needs an ADR and a protocol bump (Ctrl changes meaning while flying, INV-06); the single-player host gets every capability, like Minecraft's "cheats allowed".

## Agent channel

Verified by a headless test outside the repo: `bevy_remote` (Bevy Remote Protocol, JSON-RPC over HTTP) answers custom methods, can have its method table pruned, and binds 127.0.0.1.

- **Methods**: plain-serde custom methods, not the reflection built-ins (no game type derives `Reflect`): `game/status` (the F3 data as one struct), `game/screenshot` (`Screenshot::primary_window()`, PNG encoded off the main thread, temp file then rename, returns the path), `game/camera`, `game/input`, and server-side `game/teleport`, `game/pause`, `game/step`.
- **Telemetry**: a background thread writes JSONL fed by a bounded channel from `DiagnosticsStore`, game gauges and each link's RTT/jitter (`Link.stats`; lightyear 0.31's ping diagnostics plugin is never fed and per-link loss is private). Server tick time is measured from `First` to `Last`.
- **Traces**: recipes, no code: `trace_chrome` gives JSON an agent can parse; Tracy needs `tracing-tracy` with `only-localhost` (it listens on all interfaces by default, INV-20).
- **Risks**:
  - `bevy_remote` 0.20.1 always pulls `bevy_dev_tools` and audio/UI/text crates: a server dev build went from 99 to 298 crates;
  - BRP has no authentication, no body limit and no Origin check, so a web page could POST to it blindly. Keep it behind a dev-only feature, with an allowlist and non-default ports;
  - lightyear `metrics` counters are process-global, so client and integrated server counters mix in the `game` binary;
  - pausing server time under lightyear may break time sync (unverified).

## Recommended plan

1. **D1, F3 chords and graphs** (client only): chord system, generic graph widget, frame-time graph with budget lines, client diagnostics (mesh queue, chunks, RTT, bytes in/out), chunk borders (F3+G), collision boxes (F3+B), copy position (F3+C), help (F3+H).
2. **D2, free camera** (client only, F4, scroll for speed).
3. **D3, agent channel, client side**: `debug_remote` feature, `game/status`, `game/screenshot`, JSONL telemetry, documented in `AGENTS.md` so any agent can use it. In the `game` binary, server-side methods reach the integrated server through an in-process channel, so the dedicated server does not pay the `bevy_remote` weight yet.
4. **D4, server metrics**: tick time diagnostic, server graph (F3+2) in single player, slow-tick log; `game/pause` / `game/step` after checking lightyear time sync. *Done 2026-12-10, without pause and step: see below.*
5. **D5, true fly / noclip** (ADR + protocol bump), with the command system and roles.

Later: chunk state colouring (F3+K), wireframe and shader debug views (AO, tint, normals, layer), server-vs-predicted ghost (F3+P), network graph (F3+3), network emulation presets, egui inspector.

Key layout (physical keys): F3 tap = overlay; F3+1/2/3/4 = frame / tick / network / mesh graphs; F3+G/B/K/W/V/P/C/A/H = views and tools; F4 = free camera; `²` (Backquote) = console later. WASD, Space, Shift, Ctrl, digits alone, F1, F2, F11, F12 and Escape stay free.

## First finding: chunk sampling on the main thread (2026-12-09)

Measured with the agent channel (fly north with Shift held for about a minute, telemetry every 100 ms) and a Chrome trace (`bevy/trace_chrome`). The trace showed `game_client::terrain::meshing::run_meshing` taking about 12 s of the main thread out of 20 s of flight, with frames up to ~190 ms. Everything else stayed small: the integrated server at most 5 ms per tick, rendering 9 ms. Cause: before spawning each mesh task, `run_meshing` sampled the chunk's 34³ padded blocks through `VoxelWorld::block` (one `BTreeMap` lookup per block) on the main thread, for up to "cores − 1" chunks a frame. Fix: the 27 chunks are copied into a `game_voxel::Neighbourhood` on the main thread and sampled inside the task.

| Build, fly run | mean frame | p95 of worst frame per 100 ms | worst |
|---|---|---|---|
| dev, before | 63.6 ms | 179 ms | 247 ms |
| dev, after | 13.2 ms | 39 ms | 100 ms |
| release, before | 6.6 ms | 17 ms | 23 ms |

Dev builds compile workspace crates at `opt-level = 0`, which multiplies main-thread costs like this one: judge frame pacing in release (or `profiling`), and use dev runs to find hot spots.

## Step D4: server metrics (2026-12-10)

**What a tick is.** The server runs one app update per tick (`ScheduleRunnerPlugin::run_loop(TICK_DURATION)`), and its work is spread over the whole update: lightyear receives in `PreUpdate`, the simulation runs in `FixedMain`, edits, chunk streaming and generation run in `Update`, lightyear replicates and sends in `PostUpdate`. Timing `FixedMain` alone would miss streaming and generation, the heaviest part; so the tick is the whole update, as planned above ("from `First` to `Last`"). Marker schedules inserted into `MainScheduleOrder` (before `First`, `RunFixedMainLoop`, `Update`, `PostUpdate`, after `Last`) split it into receive, simulation, update and send phases (`game_server/src/metrics/`).

- **Every server** (dedicated and integrated): the `ServerMetrics` resource (last tick's times by phase and period, what it did: fixed steps, chunks generated and sent, bytes, edits; counters: clients, chunks loaded, generating, generated, in flight). A tick over `slow_tick_ms` (`server.ron`, default 50 ms, 1.5 times the budget) is counted and logged at `warn` with its phases, its work and its largest phase, at most once per `slow_tick_log_interval_ms` (default 10 s; the next warning says how many were not logged).
- **Single player**: the server thread hands each snapshot to a one-sample mailbox that never blocks either thread (`try_lock` on both ends); an unread sample is folded into the next (newest counters, slowest tick), so a spike survives a client frame slower than a tick. The client records `server/...` diagnostics (telemetry gets them), F3+2 graphs `server/tick/ms`, the F3 overlay and `game/status` gain a server part. Against a remote server none of this exists (server diagnostics are not for every player, see above).

**`game/pause` / `game/step`: not done.** Read in lightyear 0.31.0: the client's `RemoteTimeline` estimate of the server tick advances with the client's own clock and is corrected by the ticks in received packets (`lightyear_sync/src/timeline/remote.rs`); the input timeline is steered towards "server tick + RTT/2 + margins" and, past `SyncConfig::max_error_margin` (10 ticks, about 333 ms at 30 Hz), snaps with a resync (`timeline/sync.rs`, `SyncAdjustment::Resync`). Freezing the server's tick (pausing `Time<Virtual>` or skipping `FixedMain`) leaves the client predicting ahead: after a third of a second it resyncs onto the frozen tick, and again when the server resumes, with rollbacks of the local player. Meanwhile the server drops inputs stamped more than 64 ticks ahead of its own (`lightyear_inputs/src/server.rs`, `MAX_INPUT_LOOKAHEAD_TICKS`), about 2 s here. A step (one tick, then frozen) has the same problem at every step. A correct pause must stop both timelines together: Minecraft's `/tick freeze` sends the tick state to the clients, which freeze their own simulation. Here that is a new server-to-client message (protocol bump, ADR), and the client would pause its prediction and input timeline: a step of its own, after D5's command system, not a debug method.

Open points: the dedicated server has no channel to read the metrics but its logs (a metrics endpoint later, with the X1 gate); lightyear's process-global `metrics` counters stay off (they would mix client and server in the `game` binary).
