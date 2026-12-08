# Agent debug channel: research note

Date: 2026-12-08. Scope: a machine-readable debug channel so that an AI coding agent (shell on
Windows 11, `curl` on localhost, reads files and PNGs, cannot watch the screen) can query
state, read time series, take screenshots and reproduce bugs in the running game.

Stack checked: Bevy 0.20.1, lightyear 0.31.0, Rust 1.100. Unless marked **UNVERIFIED**, every
claim below comes from the crate sources (local cargo registry, or the `.crate` file downloaded
from `static.crates.io`), the crates.io API, or a scratch build. Line numbers refer to those
sources.

Verification method:
- Bevy and lightyear sources: `~/.cargo/registry/src/index.crates.io-*/` (bevy 0.20.1,
  lightyear 0.31.0, already locked by the workspace).
- `bevy_remote` is not in the workspace lock. I downloaded
  `https://static.crates.io/crates/bevy_remote/bevy_remote-0.20.1.crate` and read it.
- **Scratch build** (outside the repo, own `Cargo.lock`): a headless app with
  `bevy = { version = "0.20.1", default-features = false, features = ["std", "bevy_log", "multi_threaded"] }`
  and `bevy_remote = { version = "0.20.1", default-features = false, features = ["http"] }`.
  It compiled in about 1.5 min. I ran it and called it with `curl`. Results are in §1.6.

---

## 1. Bevy Remote Protocol (`bevy_remote` 0.20.1)

Sources: crate `bevy_remote-0.20.1` (`src/lib.rs`, `src/http.rs`, `src/builtin_methods.rs`);
docs https://docs.rs/bevy_remote/0.20.1/bevy_remote/ ; crates.io: latest stable 0.20.1
(2026-10-28).

### 1.1 Protocol and built-in methods

JSON-RPC 2.0 over HTTP POST. The request is `{"jsonrpc":"2.0","id":…,"method":…,"params":…}`.
A batch (JSON array) is accepted, but not for `+watch` methods. Built-in method names
(`builtin_methods.rs` l.45-111):

| Method | Purpose |
|---|---|
| `world.get_components`, `world.query`, `world.list_components` | read entities (`world.query` params: `data {components, option, has}`, `filter {with, without}`, `strict`) |
| `world.spawn_entity`, `world.insert_components`, `world.remove_components`, `world.despawn_entity`, `world.reparent_entities`, `world.mutate_components` (`entity`, `component`, reflect `path`, `value`) | write entities |
| `world.get_resources`, `world.insert_resources`, `world.remove_resources`, `world.mutate_resources`, `world.list_resources` | resources |
| `world.trigger_event` (needs `ReflectEvent`), `world.write_message` (needs `ReflectMessage`) | inject events/messages |
| `world.get_components+watch`, `world.list_components+watch`, `world.observe+watch` | streaming (`text/event-stream`) |
| `registry.schema` | JSON schema of the registered types |
| `schedule.list`, `schedule.graph` | schedule introspection (0.20 adds system accesses and filters to `schedule.graph`, migration guide https://bevy.org/learn/migration-guides/0-19-to-0-20/ "Expose system accesses and filters in BRP schedule.graph") |
| `rpc.discover` | OpenRPC list of the registered methods |

The Bevy 0.20 release notes (https://bevy.org/news/bevy-0-20/) have no BRP section. The only
BRP change in the 0.19→0.20 migration guide is the `schedule.graph` one above.

### 1.2 Plugins, transport, address

- `RemotePlugin::default()` registers all the built-ins. `with_method_main(name, handler)` adds
  an instant method and `with_watching_method_main(name, handler)` a streaming one. The `_render`
  variants target the render sub-app. (`lib.rs` l.572-660.) **The 0.20 name is
  `with_method_main`, not `with_method`**: `with_method` is private.
- Handler signature: any system `impl IntoSystem<In<Option<serde_json::Value>>, BrpResult, M>`,
  where `BrpResult<T = Value> = Result<T, BrpError>` and `BrpError { code: i16, message, data }`.
  Error codes are in `bevy_remote::error_codes`. A watching handler returns
  `BrpResult<Option<Value>>`: `None` means "nothing new yet" and the handler runs again every frame.
- Execution: requests go through a bounded `async_channel` (16 entries). One exclusive system
  drains them (`process_remote_requests`) in a `RemoteLast` schedule inserted after `Last` in
  `MainScheduleOrder`. Handlers therefore run once per **frame**, outside `FixedUpdate`, with
  full `&mut World` access.
  - Minor bug in 0.20.1: an unknown method `return`s instead of `continue` (l.1496), so the rest
    of that frame's queue waits for the next frame.
- `RemoteHttpPlugin` (`http.rs`): `DEFAULT_ADDR = 127.0.0.1`, `DEFAULT_PORT = 15702`,
  `DEFAULT_RENDER_PORT = 15703`. The render port is opened as well when the `bevy_render`
  feature is on **and** a `RenderApp` exists, i.e. in the windowed client. Builders:
  `with_address`, `with_port`, `with_headers`, `with_header`. The server is hyper http1 on
  `async-io`, spawned on `IoTaskPool` at `Startup`, so nothing blocks the tick.
- `rpc.discover` lists the methods.
- `RemoteMethods` is a public resource with `new`, `insert`, `get` and `methods` (no `remove`).
  **Allowlisting works**: after startup, replace the resource with a new `RemoteMethods` that
  holds only the wanted ids. Checked in the scratch build: a pruned `world.despawn_entity`
  returns `-32601 Method not found`.

### 1.3 Reflection requirements

The built-ins resolve types by full type path through `AppTypeRegistry`:
- components: `#[derive(Reflect)]` + `#[reflect(Component)]` (`ReflectComponent`);
- resources: `#[reflect(Resource)]`;
- `trigger_event`: `ReflectEvent`; `write_message`: `ReflectMessage`.
- Values are (de)serialized with `ReflectSerializer` / `TypedReflectDeserializer`.

Two consequences:
- **Today no game type derives `Reflect`** (only `game_net::input` uses `#[reflect(opaque)]`).
  So the built-in `world.query` would show only Bevy and lightyear types, not `SimPos` and the
  like.
- The client has `reflect_auto_register` (part of Bevy's `default`, checked by expanding the
  feature graph). The server (`std`, `bevy_log`, `multi_threaded`) does not, so it needs
  explicit `app.register_type::<T>()`.

### 1.4 Cargo features and what they pull (the main trap)

- Bevy umbrella feature `bevy/bevy_remote` → `bevy_internal/bevy_remote` → the `bevy_remote`
  dependency with features `["bevy_asset", "bevy_render"]` (`bevy_internal-0.20.1/Cargo.toml`
  l.151, 710-716), and also `default-features = true` on non-wasm targets (l.809-812).
  **Enabling `bevy/bevy_remote` on `game_server` would pull `bevy_render` (+ wgpu) and break
  `cargo xtask deps-check`.**
- `bevy_remote`'s own features: `default = ["http", "bevy_asset", "bevy_render"]`, with
  `http = [async-io, hyper, smol-hyper, http-body-util, bevy_tasks/async-io]`. Its
  **unconditional** dependencies include `bevy_dev_tools` (feature `schedule_data`).
  `bevy_dev_tools` 0.20.1 in turn always depends on `bevy_audio` (rodio `playback` → cpal),
  `bevy_ui`, `bevy_text`, `bevy_picking`, `bevy_camera`, `bevy_image`, `bevy_mesh`,
  `bevy_shader`, …
- Measured with `cargo tree -e normal` in the scratch project: the headless baseline has **99**
  crates. Adding `bevy_remote` (`default-features = false, features = ["http"]`) brings it to
  **298**: cpal, rodio, parley, wesl, naga-types, wgpu-types, tokio, hyper, … The tree contains
  **none** of `wgpu`, `bevy_render`, `bevy_winit`, `winit`, `bevy_pbr`, so it does not break the
  `FORBIDDEN_DEPS` list of `crates/xtask/src/main.rs`. It is a heavy, dev-only cost (UNVERIFIED:
  the incremental compile-time impact on the dedicated server).
- Conclusion: on the server, depend on **`bevy_remote` directly** (new
  `[workspace.dependencies]` entry `bevy_remote = { version = "0.20.1", default-features = false }`)
  behind a dev feature, never through `bevy/bevy_remote`. On the client,
  `bevy/bevy_remote` is fine (it already has rendering).
- `serde_json` is not re-exported by `bevy_remote`, so custom handlers need a direct
  `serde_json` dependency (already in `Cargo.lock` at 1.0.157 through other crates).

### 1.5 Security notes (INV-20)

- Binds `127.0.0.1` by default, confirmed by `netstat`: `TCP 127.0.0.1:15799 LISTENING`. **Hard-code the
  loopback address**; never take the bind address from config.
- No authentication, no request size limit (`request.into_body().collect()` is unbounded), no
  `Host`/`Origin` check, and **any `Content-Type` is accepted**. Confirmed:
  `curl -H "Content-Type: text/plain"` works. A web page in the developer's browser can
  therefore send blind "simple" CORS POSTs (no preflight) to `127.0.0.1:15702` and mutate the
  world. DNS rebinding could also read responses.
  - UNVERIFIED: how far Chrome's Private/Local Network Access protections now block this.
  - Mitigations: dev feature only; non-default port from config; allowlist the methods (drop
    `world.spawn_entity`, `world.despawn_entity`, `world.insert_*`, `world.remove_*`,
    `world.mutate_*`, `world.write_message`, `world.trigger_event` unless needed).
  - The `Headers` API only adds response headers. It cannot check request headers, so a token
    header would need a custom transport (YAGNI for loopback dev).
- `Headers::insert` panics on an invalid header name. Avoid it, or use only constants.

### 1.6 Scratch-build evidence (run on this machine)

```
$ curl -s -X POST http://127.0.0.1:15799 -d '{"jsonrpc":"2.0","id":1,"method":"game/status"}'
{"jsonrpc":"2.0","id":1,"result":{"ticks":36}}
$ curl ... '{"jsonrpc":"2.0","id":2,"method":"world.despawn_entity","params":{"entity":1}}'
{"jsonrpc":"2.0","id":2,"error":{"code":-32601,"message":"Method `world.despawn_entity` not found"}}
$ curl -H "Content-Type: text/plain" ... rpc.discover
{"jsonrpc":"2.0","id":3,"result":{"info":{"title":"Bevy Remote Protocol","version":"0.20.1"},"methods":[{"name":"game/status",…},{"name":"rpc.discover",…},{"name":"world.query",…}],"openrpc":"1.3.2",…}}
```

This confirms that:
- a custom method works with the handler signature
  `fn status(In(_): In<Option<Value>>, ticks: Res<Ticks>) -> BrpResult`;
- the allowlist pruning works (a `PostStartup` system replaces `RemoteMethods`);
- BRP works on `MinimalPlugins` + `ScheduleRunnerPlugin::run_loop(33 ms)` with
  `multi_threaded`.

### 1.7 Tooling that talks BRP

- `curl` is enough. JSON-RPC over POST makes every call a one-liner the agent can run.
- `bevy_brp_mcp` 0.24.0 (2026-12-01, https://github.com/natepiano/bevy_brp) is an MCP server
  for BRP: launch apps, call methods, resolve names. Deps: `bevy ^0.20.1`, `rmcp`, `tokio`. It
  is an **external tool** installed with `cargo install`, never a game dependency. It could
  give Claude Code native tools; optional.
- `bevy_brp_extras` 0.24.0 (bevy 0.20) is a game-side plugin. Methods (from its README, not
  read in source): `brp_extras/screenshot` (returns once the PNG is complete),
  `brp_extras/send_keys`, `type_text`, the mouse methods, `get_diagnostics`, `shutdown`. It
  depends on `bevy` with `bevy_render` + `png`, so it is client only. Caveats: it reads a
  `BRP_EXTRAS_PORT` env var (an INV-22 bypass) and adds a dependency (image `=0.25.9`, schemars,
  strum). Recommendation: copy the idea, not the crate.

---

## 2. Screenshots (Bevy 0.20.1)

Source: `bevy_render-0.20.1/src/view/window/screenshot.rs`; docs
https://docs.rs/bevy_render/0.20.1/bevy_render/view/window/screenshot/ . Path through the
umbrella crate: `bevy::render::view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk}`
(`view` re-exports `window::*`, and `window` has `pub mod screenshot`).

- `#[derive(Component)] pub struct Screenshot(pub RenderTarget)`. Constructors:
  `Screenshot::primary_window()`, `::window(Entity)`, `::image(Handle<Image>)`,
  `::texture_view(ManualTextureViewHandle)`.
- `ScreenshotCaptured { entity, image: Image }` is an `EntityEvent` (Deref to `Image`),
  triggered on the screenshot entity. The entity is despawned after capture.
- `save_to_disk(path) -> impl FnMut(On<ScreenshotCaptured>)`. Usage:
  `commands.spawn(Screenshot::primary_window()).observe(save_to_disk("x.png"));`
  - The format comes from the extension (8-bit targets: any `image` format; HDR floats: `.exr`
    or `.hdr`, otherwise clipped with a warning).
  - It encodes **synchronously inside the observer** on the main thread (acceptable on the
    client in dev).
  - `png` is part of Bevy's default features, which the client uses.
- Capture is asynchronous: the observer fires a frame or more later. To trigger it from BRP,
  use an instant custom method `game/screenshot {name}` that spawns the entity with an observer
  that:
  1. takes the `Image`;
  2. encodes it in an `AsyncComputeTaskPool`/`IoTaskPool` task to `<dir>/<name>.tmp.png`;
  3. renames it to `<dir>/<name>.png` (atomic rename on the same volume).

  The method returns the final absolute path right away and the agent polls for the file. The
  alternative is a watching method; it is more code and waits on a frame.
- `EasyScreenshotPlugin` (`bevy_dev_tools`, feature `render`) binds a key (default
  `PrintScreen`) and saves `"{title}-{millis}.png"` to the working directory. It is useful for
  a human, not for the agent.
- `CiTestingPlugin` (feature `bevy_ci_testing`, `bevy_dev_tools/src/ci_testing`):
  `CiTestingConfig { setup: { fixed_frame_time }, events: [(frame, CiTestingEvent)] }`, with
  events `Screenshot`, `ScreenshotAndExit`, `NamedScreenshot(String)`, `AppExit`,
  `MoveCamera {translation, rotation}`, `Custom(String)` and screen recording.
  - It reads the `CI_TESTING_CONFIG` env var **only if the `CiTestingConfig` resource is not
    already inserted** (mod.rs l.33-40). Insert the resource from our own config to respect
    INV-22.
  - It adds `EasyCameraMovementPlugin`, which may fight `OrbitCamera` (UNVERIFIED).
  - Good for deterministic "frame N → screenshot" goldens; second priority.
- Window state: the default `WinitSettings::game()` runs `Continuous` when focused and
  `reactive_low_power(1/60 s)` when unfocused (`bevy_winit-0.20.1/src/winit_config.rs`).
  BRP and screenshots therefore keep working while the agent's terminal has focus.
  **UNVERIFIED**: whether a *minimized* window still renders and captures on Windows; it
  probably does not.
- Windows fallback without engine support: PowerShell `System.Drawing.Graphics.CopyFromScreen`
  over the window rectangle. UNVERIFIED and fragile (needs the window visible and unoccluded);
  only a last resort.

---

## 3. Profiling and traces an agent can read offline

### 3.1 Bevy features (bevy 0.20.1 `Cargo.toml`)

- `trace = ["bevy_internal/trace", "dep:tracing"]`.
- `trace_chrome = ["trace", "bevy_internal/trace_chrome", "debug"]` →
  `bevy_log/tracing-chrome` (`tracing-chrome = "0.7.0"`, latest 0.7.2).
- `trace_tracy = ["trace", "bevy_internal/trace_tracy", "debug"]` →
  `bevy_log/tracing-tracy` (0.12.0) + `bevy_render?/tracing-tracy`.
- `trace_tracy_memory` → `tracy-client` (0.19.0) `ProfiledAllocator`.
- `detailed_trace` adds per-system detail spans in `bevy_ecs`.

### 3.2 `trace_chrome` output (verified in `tracing-chrome-0.7.2/src/lib.rs`)

- File: `./trace-{unix_micros}.json` by default. `bevy_log` reads the `TRACE_CHROME` env var
  for the path (`bevy_log-0.20.1/src/lib.rs` l.335). That read is in Bevy, not our code, but it
  is a tunable outside the config layer, so document it as a dev-only exception or accept it.
- Format: a Chrome Trace Event JSON **array**. It starts with `[\n` and contains one object per
  event:
  - `ph`: `"B"`/`"E"` (span enter/exit, threaded style), `"i"` (event), `"M"` (thread-name
    metadata);
  - `ts` in µs, plus `pid`, `tid`, `name`. Bevy names spans `"{name}: {fields}"` (e.g.
    `system: name="…"`).
  - The closing `\n]` is written **only when the `FlushGuard` drops** (clean exit). A killed
    process leaves an unterminated array. A parser must tolerate that: strip the trailing
    comma and append `]`. Perfetto accepts it as is (UNVERIFIED).
- Parsing is straightforward: an agent can compute per-system durations with a Python script
  from B/E pairs per `tid`.
- Downside: the file is very large, since every system of every frame produces a span.
  UNVERIFIED order of magnitude: hundreds of MB per minute. Use short runs.
- `bevy_log`'s `FlushGuard` wrapper is `pub(crate)`, so we cannot rotate or flush the file from
  game code (tracing-chrome's own `FlushGuard::start_new` is unreachable through Bevy).

### 3.3 Tracy, headless (best for "zone statistics as CSV")

- Version chain, verified on crates.io and in the README table at
  https://github.com/nagisa/rust_tracy_client:
  `bevy_log` → `tracing-tracy 0.12.0` → `tracy-client >=0.19.0, <0.20` → (0.19.1)
  `tracy-client-sys >=0.23, <0.32` → newest is **0.31.0 = Tracy v0.15.0**. Locked at
  `tracy-client 0.19.0` instead, the sys crate is capped `<0.31`, i.e. 0.30.0 = Tracy v0.14.1.
  **The capture tool must match the protocol version**: check
  `cargo tree -i tracy-client-sys` after enabling the feature.
- Tracy v0.15.0 Windows release (`windows-0.15.0.zip`, 2026-11-05,
  https://github.com/wolfpld/tracy/releases) ships `tracy-capture.exe`,
  `tracy-csvexport.exe`, `tracy-profiler.exe`, `tracy-capture-daemon.exe`, `tracy-merge.exe`,
  `tracy-import-chrome.exe`, `tracy-import-fuchsia.exe` and `tracy-update.exe` (zip listing
  checked).
- CLI usage, from `capture/src/capture.cpp` and `csvexport/src/csvexport.cpp` at tag v0.15.0:
  - `tracy-capture -o out.tracy -a 127.0.0.1 [-p 8086] [-f] [-s seconds] [-m memlimit]`;
  - `tracy-csvexport [-f filter] [-c] [-e self] [-u unwrap] [-g gpu] [-m messages] [-p plot] [-F frames] [-S] [-t[=pct]] [-s sep] out.tracy`
    gives per-zone CSV (name, src, counts, total/mean/min/max/std) that an agent reads directly.
  - Example: `tracy-capture -a 127.0.0.1 -o run.tracy -s 15 && tracy-csvexport run.tracy > zones.csv`.
- **INV-20 trap, verified in Tracy source**:
  - The Tracy client listens on port **8086 on all interfaces** (`AI_PASSIVE`, IPv6
    dual-stack; `public/common/TracySocket.cpp` l.451-472) unless `TRACY_ONLY_LOCALHOST` is
    defined.
  - It also **broadcasts on UDP** (8086) unless `TRACY_NO_BROADCAST`; with
    `TRACY_ONLY_LOCALHOST` the broadcast goes to `127.255.255.255`
    (`public/client/TracyProfiler.cpp` l.1987-1991).
  - `tracing-tracy`'s default features include `broadcast` and `bevy_log` uses its defaults.
  - Fix: add a direct dev dependency
    `tracing-tracy = { version = "0.12", default-features = false, features = ["only-localhost"] }`
    (additive; `only-localhost` forwards to `tracy-client/only-localhost`). Broadcast cannot be
    turned off because Bevy enables the defaults, but with `only-localhost` it stays on loopback.
- `LogPlugin.enable_tracy` (default `true`): the client buffers **without bound** until a
  profiler connects (doc comment, `bevy_log` l.250-255). Only build with `trace_tracy` when you
  intend to capture.

### 3.4 Integrated `game` binary note

One process means one global `tracing` subscriber, installed by the client's `LogPlugin` (ADR
0018). Server-thread spans therefore land in the same chrome/Tracy trace, which is good: one
timeline, separate `tid`s.

---

## 4. Time-series telemetry

### 4.1 Options

| Option | Verdict |
|---|---|
| `metrics` crate + an exporter | The only first-party exporter is Prometheus (`metrics-exporter-prometheus` 0.19.0, HTTP listener or push gateway): a new socket and dependency, and not JSONL. There is no maintained JSONL exporter (UNVERIFIED beyond a crates.io search). Also, lightyear's `MetricsPlugin` **installs the process-global recorder** (`set_global_recorder`), so a second recorder cannot be installed. |
| Bevy `DiagnosticsStore` sampled to a file | Idiomatic in-engine. `DiagnosticsStore::iter()` → `Diagnostic { path, value(), average(), smoothed(), measurements() }` (`bevy_diagnostic-0.20.1/src/diagnostic.rs` l.237-336). Custom values go in through `Diagnostics::add_measurement(&PATH, || v)` + `app.register_diagnostic(Diagnostic::new(PATH))`. **Recommended.** |
| lightyear `MetricsRegistry` read by us | With `lightyear/metrics`: `MetricsRegistry::all_metrics()` + `fetch_metric_value(&CompositeKey)` (`lightyear_metrics-0.31.0/src/registry.rs`). Sample it into the same JSONL. |

### 4.2 Design (cheap)

- A dev-only `TelemetryPlugin` per app. Every `telemetry_period_ticks` (config) it collects
  `(t_ms_since_start, tick, name, value)` rows from:
  - `DiagnosticsStore`;
  - game gauges (players, loaded chunks, generation queue, streaming bytes, edit rejections);
  - the lightyear metrics, if enabled.
- It sends the rows over a **bounded** `crossbeam-channel` (already a workspace dependency) to
  a writer thread that appends JSON lines to `<telemetry_dir>/<app>-<run>.jsonl` with a
  `BufWriter`. A full channel drops rows and counts them: never block the tick (INV-08/INV-09).
- Cost: tens of values at 1 to 10 Hz, negligible. Serialization happens on the writer thread
  if you send structs; `serde_json` is needed anyway for BRP.
- One file per app, with an `app` field (`client`/`server`), so the agent reads it with
  `jq`/Python or `tail`.
- Also expose the last N samples through a BRP method `game/telemetry {since_ms}` so the agent
  does not need file access.

### 4.3 Server tick time

- The server runs `MinimalPlugins.set(ScheduleRunnerPlugin::run_loop(TICK_DURATION))`.
  `run_loop` measures `exe_time` and sleeps `wait - exe_time` (`bevy_app` `schedule_runner.rs`
  l.111-114) but **does not expose it**, and `FrameTimeDiagnosticsPlugin` would only show the
  ~33 ms period.
- Measure explicitly: a system at the start of `First` stores `Instant::now()` in a resource,
  and a system at the end of `Last` pushes `elapsed` as diagnostic `server/tick_ms`. Optionally
  bracket `FixedMain` with `FixedFirst`/`FixedLast` systems for `server/sim_ms`.
- Wall clock is fine in `game_server`; it is forbidden only in `game_sim` (INV-05).
- `MinimalPlugins` (0.20.1: `TaskPoolPlugin`, `FrameCountPlugin`, `TimePlugin`,
  `ScheduleRunnerPlugin`, `CiTestingPlugin` if that feature is on) has no `DiagnosticsPlugin`.
  Add `bevy::diagnostic::DiagnosticsPlugin` on the server.
- p99 belongs offline: the agent computes it from the JSONL. Do not build a histogram type in
  the game.
- This closes the "Tick duration metric *(planned)*" of INV-09 and ARCHITECTURE.md l.170.

---

## 5. lightyear 0.31.0 network diagnostics (verified in source)

| What | Where (exact names) | Notes |
|---|---|---|
| RTT, jitter per link | `lightyear::prelude::Link` component, field `stats: LinkStats { rtt: Duration, jitter: Duration }` (`lightyear_link-0.31.0/src/lib.rs` l.117-126, 302-307) | Filled every frame from the `PingManager` (`lightyear_sync` `ping/plugin.rs` l.68-69). On the server, one `Link` per client entity (`LinkOf`). |
| RTT, jitter, pings | `lightyear::prelude::PingManager` component: `rtt()`, `jitter()`, `pongs_recv`, `rtt_estimator_ewma` | The F3 overlay already reads `PingManager`. |
| Bevy diagnostics `ping.rtt.ms`, `ping.jitter.ms`, … | `lightyear_sync::ping::diagnostics::PingDiagnosticsPlugin` | **Dead code in 0.31.0**: nothing adds the plugin, and its `pub(crate) add_measurements` is never called (grep over all lightyear 0.31.0 crates). Push your own diagnostics from `Link.stats`. |
| Prediction diagnostics | `PredictionDiagnosticsPlugin` (added by the prediction plugin): `replication.prediction.rollbacks`, `replication.prediction.rollback_ticks`, `replication.prediction.rollback_depth`; resource `PredictionMetrics { rollbacks, rollback_ticks }` (reflected) | Already in the client's `DiagnosticsStore`: free for telemetry. |
| Packet loss | `PacketStatsManager.final_stats.packet_loss` (5 s rolling window) | **`pub(crate)`, not accessible.** Only through the `metrics` counters below. |
| Counters and gauges, feature **`metrics`** | `packets/send`, `packets/send_ack_eliciting`, `packets/send_ack_only`, `packets/lost`, `packets/acked`, `packets/received`, `transport/send_bytes`, `transport/recv_bytes`, `transport/packets_lost`, `transport/compression_saved_bytes`, `transport/compression_abandoned`, `udp/send`, `channel/{send,recv}_{messages,bytes}{channel=…}`, `message/send{message=…}`, `message/send_bytes{message=…}`, `prediction/rollback/{count,ticks}`, timer gauges `transport/send`, `transport/recv`, `prediction/rollback/check` (ms), plus input metrics | **Process-global and not per link** (no link label). In the `game` binary, client and server write to the same recorder. To read them, add `lightyear::prelude::MetricsPlugin` (`MetricsPlugin::with_registry(GLOBAL_RECORDER.clone())` in both apps of one process; `MetricsPlugin::default()` in a second app fails `set_global_recorder` and reads an empty registry). lightyear uses `metrics` 0.24.6, re-exported as `lightyear::metrics::metrics`; crates.io latest is 0.25.1, so do not add `metrics` directly. |
| Structured netcode trace, feature **`debug`** (= `lightyear_tools` + `metrics`) | `lightyear_tools::debug`: `LightyearDebugLayer::{file, stderr, writer, from_env}`, `lightyear_debug_custom_layer`, `non_lightyear_debug_fmt_layer`, `lightyear_debug_log_plugin()`; JSONL on targets `lightyear_debug::*` with promoted fields (`tick`, `rtt_ms`, `jitter_ms`, `packet_loss`, `message_name`, `rollback_tick`, `entity`, `link_entity`, …) | Very agent-friendly. The helper reads the `LIGHTYEAR_DEBUG_FILE` env var. To respect INV-22, build `LightyearDebugLayer::file(path)` ourselves inside `LogPlugin.custom_layer`: a `fn(&mut App) -> Option<BoxedLayer>` that may read a config resource inserted before `LogPlugin`. The CLI `lightyear-debug` (`lightyear_tools` bin, feature `cli`) ingests the JSONL into DuckDB (`ingest`, `query --sql`, `summary`, `component-series`) and needs a DuckDB executable. `lightyear_tools` depends on `bevy_ui`, `bevy_text` and `bevy_ui_widgets` unconditionally: dev only. |

---

## 6. Scripted reproduction

- **Where to act**: authoritative state changes (teleport, give fly, set time) belong on the
  **server app's** BRP, not as a client message.
  - It is out-of-band dev tooling, so no protocol change, no `PROTOCOL_VERSION` bump and no
    INV-01 violation.
  - A client-side teleport of a predicted entity would just be corrected by reconciliation.
- Client BRP: camera (`OrbitCamera` yaw/pitch/distance), screenshot, input injection, overlay
  snapshot.
- Proposed custom methods. Names use the `game/` prefix, which BRP accepts (any string).
  - **Server**: `game/status` (tick, tick_ms, players with `PlayerId` and `SimPos`, chunk
    counts, generation queue, per-link RTT/jitter from `Link.stats`), `game/teleport {player,
    pos}`, `game/fly {player, on}` (once fly exists), `game/pause`, `game/step {ticks}`,
    `game/resume`, `game/telemetry {since_ms}`.
  - **Client**: `game/status` (the F3 overlay data as one serializable struct shared with
    `overlay.rs`), `game/screenshot {name}`, `game/camera {yaw, pitch, distance}`,
    `game/input {move, jump, ticks}`, `game/telemetry`.
- Pause and step:
  - `Time<Virtual>::pause()`, `unpause()` and `set_relative_speed()` exist in
    `bevy_time-0.20.1/src/virt.rs`, and `FixedUpdate` follows virtual time.
  - **Risk (UNVERIFIED)**: lightyear's timeline/sync uses its own clocks (`Time<Real>`, the
    `Instant`s in `PingManager`). Pausing the server's virtual time while a client is connected
    may trigger resynchronization or timeouts. Pause both apps, or accept a resync after
    resume.
  - `bevy_ecs::schedule::Stepping` (`enable`, `add_schedule`, `step_frame`, `continue_frame`,
    `set_breakpoint`; feature `bevy_debug_stepping`) gives system-level stepping, but it is
    more than we need.
  - For a deterministic replay, the existing in-memory client + server tests with manual time
    (`game_net/tests/client_server.rs`, `TimeUpdateStrategy::ManualDuration`) remain the right
    tool. Promote a bug found through BRP into such a test (the definition of done already asks
    for a test that fails before the fix).
- Input automation in other projects:
  - `bevy_brp_extras` writes synthetic `KeyboardInput`/mouse messages (README; implementation
    not read);
  - `CiTestingPlugin` schedules events by frame number;
  - many projects drive `ButtonInput<KeyCode>::press` in tests.

  For this game, inject at the **intent level** instead (`MoveInput`/`PlayerInput` for N
  ticks, the edit intents) rather than key codes. It is more robust and avoids focus or keymap
  issues.

---

## 7. Recommended design

1. **Feature.** New feature `debug_remote` (name to decide) in:
   - `game_client`: `["bevy/bevy_remote", "dep:serde_json"]`;
   - `game_server`: `["dep:bevy_remote", "dep:serde_json"]`, where `bevy_remote` has
     `default-features = false, features = ["http"]`;
   - `game`: forwards both.

   It stays separate from the client's `dev` feature, which means "dev netcode key". It is
   never in default features and never in the `dist` profile build. Add a CI build of
   `--features debug_remote` + `deps-check` with the feature: `deps-check` today only checks
   default features, so it does not cover dev features.
2. **Transport.** BRP HTTP on a **hard-coded `127.0.0.1`**. Ports come from config:
   - `debug_remote_port` in `server.ron` (default e.g. 15712) and in client `settings.ron`
     (default 15702);
   - a third value for the integrated server inside `game`, since two apps in one process need
     two ports;
   - no new `std::env::var`.
   - At startup, prune `RemoteMethods` to an allowlist: read-only built-ins
     (`world.query`, `world.get_components`, `world.list_*`, `world.get_resources`,
     `registry.schema`, `schedule.*`, `rpc.discover`) plus our `game/*` methods.
   - Log one `warn!` line "debug remote listening on 127.0.0.1:port (dev only)".
3. **Data.** Custom `game/*` methods returning `serde_json::to_value(&SnapshotStruct)` (plain
   serde, no reflection needed). Add `#[derive(Reflect)] #[reflect(Component)]` to the
   `game_sim` components (`SimPos`, `SimVel`, `MoveState`, `Tick`) only if generic
   `world.query` proves useful.
4. **Telemetry.** JSONL writer thread fed by a bounded channel from `DiagnosticsStore` + game
   gauges + `Link.stats` (+ `lightyear/metrics` if enabled).
   - Directory from config (default `target/telemetry/`).
   - Server `server/tick_ms` measured `First`→`Last`.
5. **Screenshots.** `game/screenshot {name}` → `Screenshot::primary_window()` + an observer that
   encodes off-thread and writes `.tmp` then renames. It returns the absolute path; the agent
   polls for the file and opens the PNG.
6. **Traces.** Documented recipes, no code:
   - `--features bevy/trace_chrome` for a short JSON trace;
   - `bevy/trace_tracy` + `tracing-tracy/only-localhost`, then `tracy-capture -a 127.0.0.1 -s N`
     and `tracy-csvexport` for per-zone CSV;
   - lightyear `debug` JSONL for netcode issues.
7. **Agent workflow.** `cargo run -p game --features debug_remote` in the background, then
   `curl -s -X POST localhost:15702 -d '{"jsonrpc":"2.0","id":1,"method":"game/status"}'`.
   Document it in the `performance-profiling` / `testing-strategy` skills, or a new
   `agent-debugging` skill.

## 8. Riskiest uncertainties

1. **Dependency weight on the server dev build.** `bevy_remote` 0.20.1 always pulls
   `bevy_dev_tools` → `bevy_audio`/cpal, `bevy_ui`, text and shader crates: 99 → 298 crates.
   There is no `wgpu`/`bevy_render`, so `deps-check` passes, but compile time and
   audio-backend linking on Linux CI (ALSA headers for cpal, UNVERIFIED) could hurt. The
   fallback is a hand-written loopback JSON endpoint (`std::net::TcpListener` on its own thread
   + `crossbeam-channel` into a per-frame drain system): about 150 lines and zero new crates.
2. **CSRF/DNS rebinding against unauthenticated localhost BRP.** Confirmed that `text/plain`
   POSTs are accepted. Keep the dev feature, allowlist and non-default ports; never ship it.
3. **Pausing/stepping the server under lightyear** may break time sync (UNVERIFIED). Test it
   before relying on it.
4. **Global singletons in the single-process `game` binary.** One `tracing` subscriber is fine.
   One `metrics` recorder mixes client and server counters, and lightyear metrics carry no
   per-link label.
5. **Tracy version matching.** Protocol 0.31.0 (Tracy 0.15.0) or 0.30.0 (0.14.1) depending on
   lock resolution. Capture tools of another version refuse to connect.
6. **Minimized-window screenshots** on Windows (UNVERIFIED), and the unterminated chrome JSON
   after a crash.
