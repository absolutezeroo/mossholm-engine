---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted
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

1. `bevy_remote` 0.20.1 as is (Bevy Remote Protocol, JSON-RPC 2.0 over HTTP, its `RemoteHttpPlugin` transport) with our own `game/*` methods, behind a dev feature, bound to `127.0.0.1`, method table pruned to an allowlist.
1b. **The same, with bevy_remote's method table and dispatch but our own loopback HTTP transport that checks every request before handing it to bevy_remote's mailbox.**
2. A hand-written loopback JSON endpoint (`std::net::TcpListener` on a thread + a channel drained once per frame): about 150 lines, no new crate.
3. `bevy_brp_extras` 0.24.0 (third-party plugin with screenshot and key methods).
4. Nothing: rely on logs and on the developer's screenshots.

## Decision

Option 1b. The `game_client` feature `debug_remote` (forwarded by `game`'s `debug_remote`, never a default) adds `bevy_remote` without default features, `async-channel` (its mailbox type), `serde`, `serde_json` and `crossbeam-channel`. The client then serves BRP on `127.0.0.1` (hard-coded, `debug::remote::http::ADDRESS`) at `RemoteSettings::port` (default 15742, not Bevy's 15702). When the plugin is built, the method table is replaced by an allowlist: the read-only built-ins (`world.get_components`, `world.query`, `world.list_components`, `world.get_resources`, `world.list_resources`, `registry.schema`, `schedule.list`, `schedule.graph`, `rpc.discover`) plus methods added with `debug::remote::add_method`: `game/status`, `game/screenshot`, `game/camera`, `game/key`, `game/telemetry`. Results are plain serde JSON, not reflection, since no game type derives `Reflect`.

**Transport.** bevy_remote's `RemoteHttpPlugin` (0.20.1, `src/http.rs`, read in the local registry) has no request hook: only response headers are configurable, the whole body is collected without a limit, and any `Content-Type` is accepted. A web page open in the developer's browser could thus send blind "simple" POSTs (CSRF) to loopback, and DNS rebinding could read the answers. So the transport is ours (`src/debug/remote/http.rs`): a `std::net::TcpListener` thread that forwards each request as a `BrpMessage` into bevy_remote's public mailbox (`BrpSender`) and waits, bounded, for the answer. Before that, every request must pass, else an HTTP error:

1. `POST` only (405);
2. no `Origin` header (403): browsers send it on cross-origin requests, curl does not;
3. `Host` exactly `127.0.0.1:<port>` or `localhost:<port>` (403): defeats DNS rebinding;
4. `Authorization: Bearer <token>` (401, constant-time comparison): 32 bytes from the OS CSPRNG (lightyear's `netcode::try_generate_key`, `OsRng`, already in the tree) per session, hex, written to `RemoteSettings::token_file` (`target/debug-remote/token`, owner-only on Unix, the checkout's permissions on Windows) and never logged;
5. `Content-Type: application/json` (415): a page cannot send it cross-origin without a CORS preflight, which is never answered;
6. a `Content-Length` (411) of at most `max_body_bytes` (64 KiB, 413), no `Transfer-Encoding` (400); head bounded to 8 KiB; socket timeouts; one request per connection; no batches, no `+watch` streams.

`bevy_remote` is depended on directly, without default features, rather than through `bevy/bevy_remote`: that one turns on `http` (the transport above replaces it) and `bevy_render`, which opens a second listener for the render sub-app on the fixed port 15703 with every built-in, mutating ones included.

> Summary: in the context of AI agents debugging a game they cannot see, facing the need for state, screenshots, time series and input replay, we choose Bevy's own remote protocol on loopback with an allowlist of methods and our own checking transport (no `Origin`, strict `Host`, bearer token, JSON only, bounded body), behind a dev-only feature, to get a `curl`-friendly channel that web pages cannot reach, accepting about 300 lines of HTTP handling and a heavier dev build.

### Consequences

- Positive: an agent runs `cargo run -p game --features debug_remote`, then `curl`s JSON-RPC requests (skill `debug-running-game`). One status gathering function now feeds both the F3 overlay and `game/status` (`src/debug/status.rs`). Screenshots are encoded on `AsyncComputeTaskPool`, written to a temp file then renamed; telemetry lines go through a bounded channel to a writer thread (dropped and counted when full).
- Negative:
  - We maintain a minimal HTTP/1.1 parser (about 300 lines with tests). It only has to serve curl on loopback, so it is deliberately strict (no keep-alive, no chunked bodies).
  - Any local process running as the developer can read the token file and call the channel: acceptable for a dev tool on the developer's own machine (same trust as the process itself). Our mutating methods (`game/camera`, `game/key`, `game/telemetry`) only move the debug camera, press keys and write files under the capture folder with validated names.
  - `bevy_remote` always pulls `bevy_dev_tools`, so the dev build compiles more crates (no `wgpu`/`bevy_render` beyond what the client already has).
  - The default `cargo clippy`/`nextest` runs and `cargo xtask deps-check` do not build the feature; it must be checked explicitly (see Confirmation).
- For agents and code: new methods go through `debug::remote::add_method` (they are allowlisted by construction); never re-add a mutating built-in; never make the address configurable; every tunable goes in `RemoteSettings` (the `remote` section of the client's `client.ron`). Step D4 adds integrated server methods from the `game` binary with the same function, forwarding to the server thread through an in-process channel, so the dedicated server does not pay the `bevy_remote` weight.

### Confirmation

- Test `debug::remote::tests::only_read_only_builtins_and_game_methods_are_reachable` lists the exact method table; `debug::remote::http::tests` check each rejection (wrong `Host`, `Origin` present, missing or wrong token, wrong `Content-Type`, body too large, wrong method) on a real socket.
- `cargo clippy -p game_client -p game --features game_client/debug_remote,game/debug_remote --all-targets -- -D warnings` and `cargo nextest run -p game_client --features debug_remote` in the definition of done of any change under `src/debug/remote/` (a CI job with the feature is still to add: `.github/workflows/` changes need the owner).
- Reconsider if the channel must be reachable from another machine (then it needs authentication, after the X1 gate), or if the dependency weight becomes a problem for the dedicated server in D4 (then option 2 there).

## Pros and cons of the options

### 1. `bevy_remote` as is, with an allowlist
- Pros: first-party, maintained with Bevy; JSON-RPC over HTTP, so `curl` is enough; read-only built-ins (`world.query`, `schedule.graph`) come for free; non-blocking (hyper on Bevy's `IoTaskPool`, handlers once per frame).
- Cons: no authentication, no body limit, no `Origin`/`Host`/`Content-Type` check, and no hook to add them: reachable by any web page through CSRF or DNS rebinding (flagged MEDIUM by a security review); heavy transitive dependencies (hyper); the built-in table must be pruned by hand.

### 1b. bevy_remote's methods, our transport (chosen)
- Pros: everything option 1 gives for methods (dispatch once per frame, read-only built-ins, `rpc.discover`), plus full control over each request; drops hyper and its stack from the build.
- Cons: a small HTTP parser to own; relies on bevy_remote's public mailbox types (`BrpSender`, `BrpMessage`, `BrpRequest`, `BrpResponse`), to recheck at each Bevy upgrade.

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
