---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-09
decision-makers: project owner
consulted: research agents (reports/Debug tooling.md, research_notes/Debug tooling/agent_debug_channel.md)
---

# ADR-0027: Local agent debug channel: Bevy Remote Protocol on loopback, behind a dev feature, with an allowlist of methods

## Context and problem statement

The game is developed with AI coding agents that drive a shell, read files and view images, but cannot watch the screen. To debug rendering, streaming or prediction they need to query the running client's state, take screenshots, read time series and replay key presses. Step D3 of `reports/Debug tooling.md` asks for such a channel. It is a new listening socket in the client and a new dependency, so it touches INV-20 (nothing reachable beyond the machine before the X1 gate) and INV-22 (tunables in config).

## Decision drivers

- Usable with nothing but `curl` and file reads (no client SDK, no custom tool to install).
- Never reachable from another machine; never in a player build.
- Never blocks the frame (disk writes, PNG encoding off the main thread).
- No network protocol change: client-only debug tooling.
- Room for step D4 (integrated server methods: tick time, pause, teleport) without a second design.

## Considered options

1. **`bevy_remote` 0.20.1 (Bevy Remote Protocol, JSON-RPC 2.0 over HTTP) with our own `game/*` methods, behind a dev feature, bound to `127.0.0.1`, method table pruned to an allowlist.**
2. A hand-written loopback JSON endpoint (`std::net::TcpListener` on a thread + a channel drained once per frame): about 150 lines, no new crate.
3. `bevy_brp_extras` 0.24.0 (third-party plugin with screenshot and key methods).
4. Nothing: rely on logs and on the developer's screenshots.

## Decision

Option 1. The `game_client` feature `debug_remote` (forwarded by `game`'s `debug_remote`, never a default) adds `bevy_remote` with only its `http` feature, `serde`, `serde_json` and `crossbeam-channel`. The client then serves BRP on `127.0.0.1` (hard-coded, `debug::remote::http::ADDRESS`) at `RemoteSettings::port` (default 15742, not Bevy's 15702). When the plugin is built, the method table is replaced by an allowlist: the read-only built-ins (`world.get_components`, `world.query`, `world.list_components`, `world.get_resources`, `world.list_resources`, `registry.schema`, `schedule.list`, `schedule.graph`, `rpc.discover`) plus methods added with `debug::remote::add_method`: `game/status`, `game/screenshot`, `game/camera`, `game/key`, `game/telemetry`. Results are plain serde JSON, not reflection, since no game type derives `Reflect`.

`bevy_remote` is depended on directly rather than through `bevy/bevy_remote`, which turns on its `bevy_render` feature: that one opens a second listener for the render sub-app on the fixed port 15703, with every built-in, mutating ones included (bevy_remote 0.20.1, `src/http.rs` and `src/lib.rs`, read in the local registry).

> Summary: in the context of AI agents debugging a game they cannot see, facing the need for state, screenshots, time series and input replay, we choose Bevy's own remote protocol on loopback with an allowlist of methods, behind a dev-only feature, to get a `curl`-friendly channel at almost no code cost, accepting an unauthenticated localhost endpoint during development and a heavier dev build.

### Consequences

- Positive: an agent runs `cargo run -p game --features debug_remote`, then `curl`s JSON-RPC requests (skill `debug-running-game`). One status gathering function now feeds both the F3 overlay and `game/status` (`src/debug/status.rs`). Screenshots are encoded on `AsyncComputeTaskPool`, written to a temp file then renamed; telemetry lines go through a bounded channel to a writer thread (dropped and counted when full).
- Negative:
  - BRP has no authentication, no request body limit (hyper collects the whole body) and no `Origin`/`Host` check, and accepts any `Content-Type`. A web page open in the developer's browser can therefore send blind "simple" POSTs to `127.0.0.1:15742`, and DNS rebinding could read answers. Mitigations: dev feature only, non-default port, no mutating built-in; our own mutating methods (`game/camera`, `game/key`, `game/telemetry`) only move the debug camera, press keys and write files under the capture folder with validated names. A request size limit would need a custom transport (option 2): not done.
  - `bevy_remote` always pulls `bevy_dev_tools`, so the dev build compiles more crates (no `wgpu`/`bevy_render` beyond what the client already has).
  - The default `cargo clippy`/`nextest` runs and `cargo xtask deps-check` do not build the feature; it must be checked explicitly (see Confirmation).
- For agents and code: new methods go through `debug::remote::add_method` (they are allowlisted by construction); never re-add a mutating built-in; never make the address configurable; every tunable goes in `RemoteSettings` (loaded from the client `settings.ron` at step C5). Step D4 adds integrated server methods from the `game` binary with the same function, forwarding to the server thread through an in-process channel, so the dedicated server does not pay the `bevy_remote` weight.

### Confirmation

- Test `debug::remote::tests::only_read_only_builtins_and_game_methods_are_reachable` lists the exact method table.
- `cargo clippy -p game_client -p game --features game_client/debug_remote,game/debug_remote --all-targets -- -D warnings` and `cargo nextest run -p game_client --features debug_remote` in the definition of done of any change under `src/debug/remote/` (a CI job with the feature is still to add: `.github/workflows/` changes need the owner).
- Reconsider if the channel must be reachable from another machine (then it needs authentication, after the X1 gate), or if the dependency weight becomes a problem for the dedicated server in D4 (then option 2 there).

## Pros and cons of the options

### 1. `bevy_remote` with an allowlist (chosen)
- Pros: first-party, maintained with Bevy; JSON-RPC over HTTP, so `curl` is enough; read-only built-ins (`world.query`, `schedule.graph`) come for free; non-blocking (hyper on Bevy's `IoTaskPool`, handlers once per frame).
- Cons: no authentication, no body limit; heavy transitive dependencies; the built-in table must be pruned by hand.

### 2. Hand-written endpoint
- Pros: no new crate; full control over body size and headers (could require a token header).
- Cons: HTTP parsing and JSON-RPC framing to write and maintain; no built-in introspection.

### 3. `bevy_brp_extras`
- Pros: screenshot, key and mouse methods ready-made.
- Cons: reads a `BRP_EXTRAS_PORT` env variable (INV-22 bypass), pins `image =0.25.9`, adds `schemars` and `strum`; its screenshot encodes on the main thread. Copy the idea, not the crate.

### 4. Nothing
- Pros: no cost.
- Cons: agents keep guessing from logs; no reproducible repro steps.

## Open points and references

- How far Chrome's Local Network Access protections now block blind POSTs from web pages to loopback: not verified.
- Whether a minimized window still renders and captures on Windows: probably not, not verified.
- `research_notes/Debug tooling/agent_debug_channel.md` (§1 BRP, §2 screenshots, §3 traces, §4 telemetry), `reports/Debug tooling.md` (plan D1 to D5).
