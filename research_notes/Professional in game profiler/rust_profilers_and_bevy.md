# Rust profilers and what Bevy 0.20 offers, for a profiler always compiled in and switched on at runtime

Research date: 2026-12-25. How each kind of fact was checked:

- **Versions and dates**: crates.io API and GitHub releases API, read on that date.
- **"Read in the source"**: the published crate's source at the stated version was read. Nothing was compiled, run or measured for these notes.
- **Numbers**: always somebody else's measurement, with its source and conditions. No number here was measured on our machine, except the kernel settings quoted in the sampling section.

These notes complete `reports/Debug tooling.md` and `reports/Performance regression tooling.md`. Points where they correct or update them are marked **(updates a report)**.

## Tracy: versions, Bevy compatibility, cost, listener, async, memory, licences

### Takeaway
Tracy is the best external viewer, and since v0.14 it is easy to use from Linux and from an agent: official Linux binaries, an MCP server, a sampling monitor. It can be compiled in and stay silent until asked for, but only with `manual-lifetime` (and ideally `ondemand` + `only-localhost`), and not through Bevy's `trace_tracy` feature as it comes. It adds a C++ client to the build, so it suits an optional second exporter better than the always-on core.

### Cited Findings

**Versions**
- Tracy v0.15.1 (2026-12-18), v0.15.0 (2026-11-05), v0.14.1 (2026-08-22), v0.14.0 (2026-08-09). Releases from v0.14.0 on carry an official `linux-*.zip`; v0.13.1 (2025-12-11) had Windows binaries only — [Tracy releases](https://github.com/wolfpld/tracy/releases)
- `tracy-client` 0.19.1 and `tracy-client-sys` 0.31.0 (2026-11-27), `tracing-tracy` 0.12.0 (2026-08-25) — [tracy-client](https://crates.io/crates/tracy-client), [tracy-client-sys](https://crates.io/crates/tracy-client-sys), [tracing-tracy](https://crates.io/crates/tracing-tracy)
- Version table: Tracy v0.15.0 = sys 0.31.0 = `tracy-client` 0.19.1 = `tracing-tracy` 0.12.0; Tracy v0.14.1 = sys 0.30.0 = `tracy-client` 0.19.0 — [rust_tracy_client README](https://github.com/nagisa/rust_tracy_client#version-support-table)
- The network protocol number is 83 both in the C++ bundled in sys 0.31.0 and in the v0.15.1 tag — [v0.15.1 TracyProtocol.hpp](https://github.com/wolfpld/tracy/blob/v0.15.1/public/common/TracyProtocol.hpp), [sys 0.31.0 source](https://docs.rs/crate/tracy-client-sys/0.31.0/source/tracy/common/TracyProtocol.hpp)
- `bevy_log` 0.20.1 depends on `tracing-tracy 0.12.0` and `tracy-client 0.19.0`, both optional and both **with default features** — [bevy_log 0.20.1 Cargo.toml](https://docs.rs/crate/bevy_log/0.20.1/source/Cargo.toml)

**Bevy's `trace_tracy` at runtime (updates a report)**
- `LogPlugin` now has `enable_tracy: bool` (default `true`): false means no Tracy layer. Its doc warns that an enabled client buffers without bound until a profiler connects — [bevy_log 0.20.1 lib.rs](https://docs.rs/crate/bevy_log/0.20.1/source/src/lib.rs), added by [PR #24109](https://github.com/bevyengine/bevy/pull/24109) (merged 2026-06-09)
- The author of that PR saw that with `enable_tracy` off, the profiler still detected the process and logged system-wide CPU, and did not know why — [PR #24109](https://github.com/bevyengine/bevy/pull/24109)
- The cause is visible in the binding: without `manual-lifetime`, `Client::is_running()` always returns true, with the comment "The client is started in life-before-main" — [tracy-client 0.19.1 state.rs](https://docs.rs/crate/tracy-client/0.19.1/source/src/state.rs). The manual agrees: by default Tracy starts "even before the program enters the `main` function" — [Tracy manual source v0.15.0](https://github.com/wolfpld/tracy/blob/v0.15.0/manual/tracy.tex)

**Off until asked for**
- `manual-lifetime`: "Under `TRACY_MANUAL_LIFETIME` the profiler does not exist until `StartupProfiler()` is called"; using a zone before startup or after shutdown is an error — [Tracy manual source v0.15.0](https://github.com/wolfpld/tracy/blob/v0.15.0/manual/tracy.tex). In Rust, `Client::start()` does the startup; stopping needs the unsafe `sys::___tracy_shutdown_profiler`, with no other Tracy call in flight on any thread, "or you may get a crash" — [state.rs](https://docs.rs/crate/tracy-client/0.19.1/source/src/state.rs)
- `TracyLayer::new` calls `Client::start()`, so building the layer is what starts the client — [tracing-tracy 0.12.0 lib.rs](https://docs.rs/crate/tracing-tracy/0.12.0/source/src/lib.rs)
- `ondemand`: events are kept only while a viewer is connected, each connection is a separate capture, and "additional time costs for each profiling event" are the price (no figure given) — [Tracy manual source v0.15.0](https://github.com/wolfpld/tracy/blob/v0.15.0/manual/tracy.tex)

**Listener**
- Default: listens on **all** interfaces and announces itself by UDP broadcast every 3 s to 255.255.255.255. `only-localhost` restricts the listener, and the broadcast then goes to 127.255.255.255. `only-ipv4` restricts the family. `broadcast` is a default feature — [tracing-tracy FEATURES.mkd](https://docs.rs/crate/tracing-tracy/0.12.0/source/FEATURES.mkd), [TracyProfiler.cpp in sys 0.31.0](https://docs.rs/crate/tracy-client-sys/0.31.0/source/tracy/client/TracyProfiler.cpp)
- `TRACY_ONLY_LOCALHOST=1`, `TRACY_ONLY_IPV4=1` and `TRACY_PORT` also work as environment variables at runtime — [Tracy manual source v0.15.0](https://github.com/wolfpld/tracy/blob/v0.15.0/manual/tracy.tex)
- The binding's README warns that the client may expose collected data, "source and assembly code as well", to the local network — [rust_tracy_client README](https://github.com/nagisa/rust_tracy_client)
- The default features also turn on call-stack sampling, context-switch tracing, code transfer and a crash handler that takes over SIGSEGV, SIGABRT, SIGPIPE and others — [tracy-client-sys Cargo.toml](https://docs.rs/crate/tracy-client-sys/0.31.0/source/Cargo.toml), [TracyProfiler.cpp](https://docs.rs/crate/tracy-client-sys/0.31.0/source/tracy/client/TracyProfiler.cpp)

**Cost per zone: four figures that do not measure the same thing**

| Figure | What it measures | Source |
|---|---|---|
| 2.25 ns | C++ zone (begin + end), 16.8 M zones in an image compressor, 12 threads; hardware not stated next to the table | [Tracy manual, "Performance impact"](https://github.com/wolfpld/tracy/blob/v0.15.0/manual/tracy.tex) |
| about 15 ns | C++ zone, as cited in our report and in an old FAQ | [Tracy v0.4 FAQ mirror](https://gitmirror.hak8or.com/general/tracy/src/tag/v0.4/FAQ.md) (seen in a search summary, page not opened) |
| 205 ns | Rust `tracy-client` span | [instrument-bench](https://github.com/Imberflur/instrument-bench): last pushed March 2021, "not a controlled environment", −50/+100 % |
| 1062 ns | `tracing` span through `tracing-tracy` | same |

- Why the `tracing` path costs more: on each enter, `TracyLayer` looks up the span, reads its extensions and calls `span_alloc`, which allocates the source location each time instead of using a static one — [tracing-tracy 0.12.0 lib.rs](https://docs.rs/crate/tracing-tracy/0.12.0/source/src/lib.rs)

**Async, fibers, memory**
- `tracing-tracy` cannot represent spans entered and exited on different threads, nor out-of-order exits — [tracing-tracy 0.12.0 lib.rs](https://docs.rs/crate/tracing-tracy/0.12.0/source/src/lib.rs)
- Fibers (`fibers` feature) need explicit enter/leave calls in the scheduler, with "a small performance hit" on every zone — [Tracy manual source v0.15.0](https://github.com/wolfpld/tracy/blob/v0.15.0/manual/tracy.tex). `tracy-client` 0.19.1 has no safe fiber API (no occurrence of "fiber" in its `src/`); `tracy_full` 1.14.1 (2026-10-03, MIT) wraps futures and Bevy systems as fibers, with `unsafe` — [tracy_full source](https://docs.rs/crate/tracy_full/1.14.1/source/src/bevy.rs)
- Without `ondemand`, memory grows until a viewer connects: about 7 GB in minutes on a Bevy example, over 50 GB in a real app — [Bevy issue #10831](https://github.com/bevyengine/bevy/issues/10831). The manual adds that this memory "is never released", only reused — [Tracy manual source v0.15.0](https://github.com/wolfpld/tracy/blob/v0.15.0/manual/tracy.tex)

**C++, unsafe, licences**
- `tracy-client-sys` compiles `TracyClient.cpp` with the `cc` crate (C++11, needs a C++ compiler) and links `libdl` on Linux; it can link a prebuilt library instead through `TRACY_CLIENT_LIB` — [build.rs](https://docs.rs/crate/tracy-client-sys/0.31.0/source/build.rs)
- Licence of sys: `(MIT OR Apache-2.0) AND BSD-3-Clause` — [crates.io](https://crates.io/crates/tracy-client-sys). BSD-3-Clause asks that binary distributions reproduce the notice — [Tracy LICENSE](https://github.com/wolfpld/tracy/blob/master/LICENSE)

**Reading a capture without a GUI (updates a report)**
- `tracy-capture -o file [-a address] [-p port] [-f] [-s seconds] [-m memlimit]` — [capture.cpp v0.15.0](https://github.com/wolfpld/tracy/blob/v0.15.0/capture/src/capture.cpp)
- `tracy-csvexport`: `-u` one row per CPU zone, `-e` self times, `-g` GPU zones, `-m` messages, `-p` plots (with `-u`), and new in 0.15.0 `-F` frame statistics and `-S` per section — [csvexport.cpp v0.15.0](https://github.com/wolfpld/tracy/blob/v0.15.0/csvexport/src/csvexport.cpp). 0.14.1 fixed the `-t`, `--sep` and `--filter` options — [NEWS](https://github.com/wolfpld/tracy/blob/v0.15.0/NEWS)
- Tracy has an optional **MCP server** for coding assistants, a Python process on 127.0.0.1:47380 that loads captures, connects live and evaluates Python over the trace (`get_all_zone_stats()` and others). It needs Python bindings built from the Tracy sources — [Tracy manual source v0.15.0, "MCP Server"](https://github.com/wolfpld/tracy/blob/v0.15.0/manual/tracy.tex)

### Inferences
- To hold Tracy compiled in but inert, do not use `bevy/trace_tracy`: it pulls the default features (broadcast, crash handler, sampling), and Cargo features cannot be subtracted. Use `bevy/trace` plus our own `tracing-tracy` with `default-features = false` and `enable, manual-lifetime, ondemand, only-localhost`, installed through `LogPlugin::custom_layer`. What is lost: Bevy's Tracy GPU row and its frame mark event, both behind `bevy_render`'s `tracing-tracy` feature. We can call `Client::frame_mark()` ourselves.
- Once started, treat Tracy as on until the process ends; `ondemand` then keeps it idle between connections.
- Feeding Tracy straight from our own scope macro with `tracy_client::span!` avoids the `tracing` path, the dearest one in the table. Veloren does this for that reason (last section).
- Our code would stay free of `unsafe`: `Client::start()` and `span!` are safe to call. The unsafe and the C++ are in the dependency.

### Gaps
- Extra build time and binary size of the C++ client: no source found. The bundled client, common and libbacktrace sources are about 44,000 lines, which says nothing about the time.
- Cost of an `ondemand` zone with no viewer connected: the manual gives no figure.
- Whether `enable_tracy = false` still opens the port in a real Bevy 0.20 run: inferred from the binding and the PR author's remark, not tested.

## Instrumentation crates: puffin, profiling, fastrace, hotpath, tracing layers, metrics, hdrhistogram

### Takeaway
`puffin` is the one crate built for our objective: pure safe Rust, a runtime switch, about 1 ns off and 50 ns on, and an in-process sink that hands over every frame. The others are compile-time gated, aimed at request tracing, or write only to a file. The honest choice is between puffin and a small recorder of our own with the same design.

### Cited Findings

**State of each crate** (crates.io API, 2026-12-25; every row links to its page)

| Crate | Last release | Licence | Verdict for a runtime switch |
|---|---|---|---|
| [puffin](https://crates.io/crates/puffin) | 0.20.0, 2026-03-18 (previous 2024-07-31) | MIT OR Apache-2.0 | yes: global atomic |
| [puffin_http](https://crates.io/crates/puffin_http) | 0.17.0, 2026-03-18 | MIT OR Apache-2.0 | TCP server started on demand, address chosen by the caller |
| [puffin_viewer](https://crates.io/crates/puffin_viewer) | 0.23.0, 2026-03-18 | MIT OR Apache-2.0 | separate desktop viewer |
| [puffin_egui](https://crates.io/crates/puffin_egui) | 0.30.0, 2026-03-18 | MIT OR Apache-2.0 | in-game view, needs egui |
| [profiling](https://crates.io/crates/profiling) | 1.0.18, 2026-05-04 | MIT OR Apache-2.0 | a facade: the backend is a Cargo feature |
| [fastrace](https://crates.io/crates/fastrace) | 0.7.19, 2026-07-31 | Apache-2.0 | records only under a root span, for request tracing |
| [minitrace](https://crates.io/crates/minitrace) | 0.6.7, 2024-06-23 | Apache-2.0 | no release since; same authors' line continues as fastrace (unverified) |
| [hotpath](https://crates.io/crates/hotpath) | 0.34.0, 2026-12-10 | MIT | gated by Cargo feature |
| [tracing](https://crates.io/crates/tracing) / [tracing-subscriber](https://crates.io/crates/tracing-subscriber) | 0.1.45 / 0.3.24, 2026-12-14 | MIT | already in the build; see the Bevy section |
| [tracing-chrome](https://crates.io/crates/tracing-chrome) | 0.7.2, 2024-03-15 | MIT | the writer can be restarted at runtime |
| [tracing-perfetto](https://crates.io/crates/tracing-perfetto) | 0.1.5, 2025-01-02 | MIT | not examined further |
| [tracing-perfetto-sdk-layer](https://crates.io/crates/tracing-perfetto-sdk-layer) | 0.13.1, 2026-03-02 | Apache-2.0 | not examined further |
| [perfetto-sdk](https://crates.io/crates/perfetto-sdk) | 1.3.0, 2026-12-21 | Apache-2.0 | Google's own bindings; links the bundled C library by default |
| [metrics](https://crates.io/crates/metrics) | 0.25.1, 2026-12-01 (we lock 0.24.6) | MIT | counters and gauges, no scopes |
| [hdrhistogram](https://crates.io/crates/hdrhistogram) | 7.6.0, 2026-07-18 | MIT/Apache-2.0 | already used by `game_server` and `game_bots` |
| [bevy_puffin](https://crates.io/crates/bevy_puffin) | 0.4.0, 2023-04-09 | MIT OR Apache-2.0 | dead: support table ends at Bevy 0.9 |

**puffin 0.20.0 in detail**
- `#![forbid(unsafe_code)]`; scopes are off by default, switched by `set_scopes_on(bool)`, a relaxed atomic — [puffin 0.20.0 lib.rs](https://docs.rs/crate/puffin/0.20.0/source/src/lib.rs)
- Cost off: "1 ns on an M1 MacBook Pro"; cost on: "around 50-200 ns" — [puffin README](https://github.com/EmbarkStudios/puffin). Criterion on an AMD 5950X: `profile_function` 51.5 ns, `profile_scope` 51.6 ns enabled — [PR #260](https://github.com/EmbarkStudios/puffin/pull/260), which also inlined the off check ("80% perf improvement" in the [changelog](https://github.com/EmbarkStudios/puffin/blob/main/puffin/CHANGELOG.md))
- Threads: each thread writes a byte stream; it is handed to the global collector when that thread's **outermost** scope closes. Thread names come from `std::thread` — [thread_profiler.rs](https://docs.rs/crate/puffin/0.20.0/source/src/thread_profiler.rs)
- A scope must begin and end on the same thread, by design, "we do NOT want this to migrate threads in some async code" — [lib.rs](https://docs.rs/crate/puffin/0.20.0/source/src/lib.rs)
- Scope names are registered per call site; `GlobalProfiler::add_sink` gives each `FrameData` in process; `new_frame()` marks one **global** frame — [puffin docs](https://docs.rs/puffin/0.20.0/puffin/struct.GlobalProfiler.html)
- `puffin_http::Server::new(addr)` binds the address the caller gives — [server.rs](https://docs.rs/crate/puffin_http/0.17.0/source/src/server.rs)

**profiling 1.0.18**: backends are the features `profile-with-puffin`, `-tracy`, `-tracing`, `-superluminal`, `-optick` — [Cargo.toml](https://docs.rs/crate/profiling/1.0.18/source/Cargo.toml). `wgpu-core` 30 and egui use it — [wgpu-core Cargo.toml](https://github.com/gfx-rs/wgpu/blob/v30/wgpu-core/Cargo.toml), [egui Cargo.toml](https://github.com/emilk/egui/blob/main/Cargo.toml). It is already in our `Cargo.lock`.

**fastrace**: claims "100x faster" and "zero overhead when it's not activated"; a whole trace is reported when its root span drops — [fastrace README](https://docs.rs/crate/fastrace/0.7.19/source/README.md). A `tracing` maintainer disputed the benchmark as comparing a no-op reporter with a full OpenTelemetry pipeline — [r/rust thread](https://redlib.hbubli.cc/r/rust/comments/1jh2fzg/fastrace_a_modern_approach_to_distributed_tracing) (read through a search summary)

**hotpath**: functions, channels, locks, allocations, a live TUI and an MCP server for agents; "Zero cost when disabled - fully feature-gated" — [hotpath README](https://github.com/hotpath-rs/hotpath). Configured by many `HOTPATH_*` environment variables, and its HTTP server is a dependency of the main feature — [hotpath 0.34.0 Cargo.toml](https://docs.rs/crate/hotpath/0.34.0/source/Cargo.toml). A third-party listing gives about 40 ns per call (weak source) — [lobehub listing](https://lobehub.com/mcp/pawurb-hotpath-rs)

**tracing**
- Span with **no subscriber**: 0.70 ns to create and drop, 0.47 ns to enter (author's machine, 2022) — [tokio-rs/tracing PR #1974](https://github.com/tokio-rs/tracing/pull/1974)
- Span suppressed by a filter: 14 to 20 ns with `tracing-subscriber`; active span under the `fmt` layer: 600 ns (2021, uncontrolled) — [instrument-bench](https://github.com/Imberflur/instrument-bench)

**tracing-chrome 0.7.2**: a background thread fed by an unbounded `mpsc` channel; `FlushGuard::start_new(Some(writer))` closes the current trace and starts another at runtime; each event carries owned strings — [tracing-chrome lib.rs](https://docs.rs/crate/tracing-chrome/0.7.2/source/src/lib.rs)

**hdrhistogram**: `forbid(unsafe_code)`; recording "as low as 3-6 nanoseconds" on 2014 Intel CPUs, a claim inherited from the Java original; constant memory, no allocation while recording — [README 7.6.0](https://docs.rs/crate/hdrhistogram/7.6.0/source/README.md)

**Clock**: `quanta` 0.13.0 (2026-09-27, MIT) reads the TSC behind a safe API but says its `now` is only "on par" with `Instant::now` — [quanta README](https://github.com/metrics-rs/quanta)

### Inferences
- Four limits of puffin for us: one global frame while the solo `game` binary runs a client frame loop and a server tick loop in one process; names registered per call site, awkward for Bevy system names known only at runtime (`register_user_scopes` exists for that); a long task with one open outer scope reports only when it ends; and low release activity (two releases in 29 months).
- A recorder of our own, in safe Rust, needs little: one relaxed `AtomicBool`, a thread-local buffer, `Instant` twice per scope, a bounded hand-over to a collector, `hdrhistogram` for the aggregates. puffin's 51 ns shows what that design costs when done carefully; it is a target, not a promise.
- `quanta` is not worth a dependency on its own README's words.
- Export formats are cheaper to write than to depend on: Chrome JSON is what `tracing-chrome` emits and our report already plans to read.

### Gaps
- No independent, recent benchmark compares these crates on one machine. The `tracing` and `tracy-client` figures date from 2021 and 2022.
- The cost of an enabled `tracing` span under a bare `Registry` with a minimal layer of our own: no published figure found.
- `optick`, `superluminal-perf` (0.4.0, 2025-05-07; Windows profiler) and `microprofile` (2019) were not examined.

## What Bevy 0.20 offers

### Takeaway
Bevy gives per-system spans only behind the `trace` Cargo feature, and those spans **cannot be switched on later by a filter**: they are created once with the system. Two other doors exist in 0.20.1: a layer of ours gated by an atomic over always-enabled spans, or wrapping every system with `AdapterSystem`, which needs neither `trace` nor `unsafe`. `bevy_tasks` measures nothing about its pools.

### Cited Findings

**The `trace` feature**
- `bevy/trace` instruments app, ecs, render, asset, pbr, core_pipeline, post_process, winit and others; `trace_chrome` and `trace_tracy` choose the backend; `detailed_trace` adds per-draw spans — [bevy_internal 0.20.1 Cargo.toml](https://docs.rs/crate/bevy_internal/0.20.1/source/Cargo.toml)
- Each system stores two spans, `system` and `system_commands`, created with `info_span!` in `SystemMeta::new` and entered on every run — [function_system.rs](https://docs.rs/crate/bevy_ecs/0.20.1/source/src/system/function_system.rs). Cached since [PR #9390](https://github.com/bevyengine/bevy/pull/9390) to reduce overhead.
- Other spans: `schedule`, `multithreaded executor`, `update`, `main app`, `sub app`, `render thread`, `present_frames`; the single-threaded executor also creates a `check_conditions` span with a fresh `String` for each system, each run — [schedule.rs](https://docs.rs/crate/bevy_ecs/0.20.1/source/src/schedule/schedule.rs), [single_threaded.rs](https://docs.rs/crate/bevy_ecs/0.20.1/source/src/schedule/executor/single_threaded.rs), [sub_app.rs](https://docs.rs/crate/bevy_app/0.20.1/source/src/sub_app.rs), [pipelined_rendering.rs](https://docs.rs/crate/bevy_render/0.20.1/source/src/pipelined_rendering.rs)
- Entering a span calls the subscriber only if the span was enabled when created: `do_enter` does nothing when `inner` is `None` — [tracing 0.1.45 span.rs](https://docs.rs/crate/tracing/0.1.45/source/src/span.rs)
- With `trace`, `LogPlugin` also installs an `ErrorLayer` and replaces the panic hook to print the span trace — [bevy_log lib.rs](https://docs.rs/crate/bevy_log/0.20.1/source/src/lib.rs)
- `LogPlugin::custom_layer` accepts any boxed `Layer<Registry>`, built once at plugin build — same file
- Bevy's guide requires level `info` for spans to exist and recommends `perf` through cargo-flamegraph for function detail — [docs/profiling.md, v0.20.1](https://github.com/bevyengine/bevy/blob/v0.20.1/docs/profiling.md)

**Names need `bevy/debug`**
- Without the `debug` feature, `DebugName` is the constant text "Enable the debug feature to see the name" — [bevy_utils debug_info.rs](https://docs.rs/crate/bevy_utils/0.20.1/source/src/debug_info.rs). [PR #23048](https://github.com/bevyengine/bevy/pull/23048) made `trace_tracy` turn it on.

**System timing without `trace`**
- `SystemExecutor` is a public safe trait and `Schedule::set_executor` accepts any implementation — [executor/mod.rs](https://docs.rs/crate/bevy_ecs/0.20.1/source/src/schedule/executor/mod.rs), from [PR #23414](https://github.com/bevyengine/bevy/pull/23414) (milestone 0.19). But a custom executor reaches the systems only through `unsafe fn systems_mut` — same file.
- `Adapt` / `AdapterSystem` is a public, safe way to run code around a system: `adapt(&mut self, input, run_system)` calls `run_system` once. `AdapterSystem` forwards flags, deferred commands, access and default sets to the inner system — [adapter_system.rs](https://docs.rs/crate/bevy_ecs/0.20.1/source/src/system/adapter_system.rs)
- Existing systems are reachable: `Schedules::iter_mut`, `Schedule::graph_mut`, the public field `ScheduleGraph::systems`, `Systems::iter` and `Systems::get_mut`; `SystemWithAccess` has a public constructor and implements `System` itself — [schedule.rs](https://docs.rs/crate/bevy_ecs/0.20.1/source/src/schedule/schedule.rs), [node.rs](https://docs.rs/crate/bevy_ecs/0.20.1/source/src/schedule/node.rs)
- `ApplyDeferred` is recognised by its `system_type()`, which an adapter would hide — [executor/mod.rs](https://docs.rs/crate/bevy_ecs/0.20.1/source/src/schedule/executor/mod.rs)

**Diagnostics and dev tools (no `trace` needed)**
- `bevy_diagnostic`: frame time, frame count, entity count, system information, log output. No per-system timing — [bevy_diagnostic source](https://docs.rs/crate/bevy_diagnostic/0.20.1/source/src/)
- `RenderDiagnosticsPlugin`: CPU and GPU time per pass plus pipeline statistics, without `trace`; GPU timestamps on Vulkan and DX12 only; at most 256 timestamp queries per frame context; own passes add spans with `time_span` — [diagnostic/mod.rs](https://docs.rs/crate/bevy_render/0.20.1/source/src/diagnostic/mod.rs), [internal.rs](https://docs.rs/crate/bevy_render/0.20.1/source/src/diagnostic/internal.rs)
- `bevy_dev_tools`: `diagnostics_overlay` (draggable window showing any `DiagnosticPath`), `fps_overlay`, `frame_time_graph`, `render_debug`, and `schedule_data` (feature) that writes all schedules to `app_data.ron`. None times systems — [bevy_dev_tools lib.rs](https://docs.rs/crate/bevy_dev_tools/0.20.1/source/src/lib.rs), [schedule_data/plugin.rs](https://docs.rs/crate/bevy_dev_tools/0.20.1/source/src/schedule_data/plugin.rs)
- Third-party overlay: `bevy_perf_ui` 0.8.0 (2026-10-20) — [crates.io](https://crates.io/crates/bevy_perf_ui); its Bevy 0.20 support was not verified. It warns that its full UI can add "a few hundred microseconds" per frame — [0.6.0 page](https://docs.rs/crate/bevy_perf_ui/0.6.0)

**`bevy_tasks`**
- `TaskPool` exposes `thread_num()` and no queue length, no busy count, and has no `trace` instrumentation — [task_pool.rs](https://docs.rs/crate/bevy_tasks/0.20.1/source/src/task_pool.rs)
- The `async-executor` underneath prints active tasks, global queue length, local queues and sleepers in its `Debug`, but Bevy's wrapper hides it: its own `Debug` prints only "Executor", and the pool's executor field is private — [async-executor 1.14.1](https://docs.rs/crate/async-executor/1.14.1/source/src/lib.rs), [bevy_tasks executor.rs](https://docs.rs/crate/bevy_tasks/0.20.1/source/src/executor.rs)
- `TaskPoolOptions` has `on_thread_spawn` and `on_thread_destroy` per pool, run on the thread itself — [task_pool_plugin.rs](https://docs.rs/crate/bevy_app/0.20.1/source/src/task_pool_plugin.rs)
- Linux gives, per thread, nanoseconds on CPU, nanoseconds waiting for a core, and timeslices, in `/proc/<pid>/task/<tid>/schedstat` — field meaning in [kernel sched-stats](https://docs.kernel.org/scheduler/sched-stats.html). On our machine (kernel 7.4) the file is readable without root and `CONFIG_SCHED_INFO=y`.

### Inferences
- **The filter trap**: with `bevy/trace` compiled in, filtering Bevy's spans out at start leaves every system span disabled for the life of the process, so a filter reloaded later brings back only the spans created on the fly. A runtime switch must keep the spans enabled and test an atomic in our layer's `on_enter`/`on_exit`. The price is paid when off too: a registry push and pop per system, per schedule and per executor tick.
- **The adapter route looks better for one build** (read in the source, **not compiled**): once every plugin is built and before the first run, for each schedule of the main and render apps, swap each system with a placeholder and put back `AdapterSystem::new(OurTimer { id }, old, name)`. Off cost: one atomic load and one more indirect call. Points to settle in a prototype: skip `ApplyDeferred`; do it before the render app moves to its thread; schedules or systems added later are missed; observers, run conditions, one-shot systems and command application are not covered; `Stepping` would see the adapter's type.
- Either way `bevy/debug` must be on in the shipped build for real system names. Its size cost is unknown.
- Pool measures must be ours: count our own tasks at spawn, start and end (queue length, wait, run time), and read `schedstat` per pool thread, whose names Bevy sets, for real busy time and core starvation. Bevy's own tasks stay visible only through `schedstat`.

### Gaps
- No published figure for `bevy/trace` compiled in with no backend. Searches of Bevy's issues and the web returned nothing.
- Windows has no `schedstat`; a safe equivalent was not researched.
- Whether 0.20's release notes announce other timing tools: only the source was checked.

## Sampling profilers: samply, perf, cargo-flamegraph, tracy-monitor

### Takeaway
Sampling answers what scopes cannot: which function inside a system, a dependency or a driver burns the time, with no code change. An agent can now read samply's output from a shell through Mozilla's `profiler-cli`. All of them need one kernel setting changed on our machine for full use.

### Cited Findings

**Tools and versions**
- samply 0.13.1 (2025-02-01, MIT OR Apache-2.0) is the last release, but the repository is active, with commits on 2026-12-17 fixing off-CPU attribution of imported `perf.data` — [samply releases](https://github.com/mstange/samply/releases), [commits](https://github.com/mstange/samply/commits/main)
- cargo-flamegraph: crate **`flamegraph`** 0.6.15 (2026-11-02), `cargo install flamegraph` — [crates.io](https://crates.io/crates/flamegraph)
- **Warning**: a crate named `cargo-flamegraph` 0.0.1 appeared on 2026-12-17; it is an unrelated "security placeholder" by a third party. Do not install that name — [crates.io](https://crates.io/crates/cargo-flamegraph)
- `inferno` 0.12.8 (2026-07-18) folds stacks and draws SVGs; licence CDDL-1.0, so keep it an external tool — [crates.io](https://crates.io/crates/inferno)
- `tracy-monitor`, new in Tracy 0.15.0, Linux only: launches or attaches (`-p PID`, `-n name`) to an uninstrumented program, samples it at 10 kHz by default (`--hz`), saves with `-o`. Programs built without frame pointers give stacks "truncated to the innermost function" — [Tracy manual source v0.15.0, "External monitoring"](https://github.com/wolfpld/tracy/blob/v0.15.0/manual/tracy.tex)

**What samply records**
- Per-thread stacks at 1000 Hz by default; on Linux only on-CPU samples "at the moment" — [samply README](https://github.com/mstange/samply). So a thread blocked on a lock shows as a gap.
- On Linux it copies 32,000 bytes of stack per sample and unwinds itself, so frame pointers are not required — [samply profiler.rs](https://github.com/mstange/samply/blob/main/samply/src/linux/profiler.rs)

**Without root**
- `perf_event_paranoid`: 2 (kernel default) forbids kernel profiling, 1 and above forbids CPU-wide events, −1 allows nearly all — [kernel documentation](https://docs.kernel.org/admin-guide/sysctl/kernel.html)
- samply tells non-root users to set it to 1 or lower, and may need `perf_event_mlock_kb` raised to 2048; `CAP_PERFMON` on the binary is reported as unreliable — [samply README](https://github.com/mstange/samply)
- Tracy's client sampling works without elevation on Linux, user-space stacks only — [Tracy manual source v0.15.0](https://github.com/wolfpld/tracy/blob/v0.15.0/manual/tracy.tex)
- Our machine: `perf_event_paranoid` = 2, `perf_event_mlock_kb` = 516, `perf_event_max_sample_rate` = 100000; none of samply, perf, flamegraph or Tracy is installed.

**Reading the result without a browser (updates a report)**
- `samply record --save-only -o profile.json -- ./game`; also `--duration`, `--rate`, `-p PID` — [samply cli.rs](https://github.com/mstange/samply/blob/main/samply/src/cli.rs) (main branch). Symbols can be written into the file at record time: `--presymbolicate` on main, `--unstable-presymbolicate` in the released [0.13.1](https://docs.rs/crate/samply/0.13.1/source/src/main.rs)
- **`@firefox-devtools/profiler-cli`** 0.19.0 (published 2026-12-18, MPL-2.0, Node 24 or later): `load profile.json --with-samply`, then `thread list`, `thread samples`, `samples-top-down`, `samples-bottom-up`, `function annotate` (source or assembly), `profile markers`, `zoom push`, all with `--json` — [profiler-cli README](https://github.com/firefox-devtools/profiler/blob/main/profiler-cli/README.md)
- With perf: `perf report --stdio` and `perf script` print text; cargo-flamegraph's `--post-process` pipes the folded stacks through a command — [flamegraph README](https://github.com/flamegraph-rs/flamegraph)

**Overhead**
- 99 Hz "should be negligible", up to 999 Hz costs more: guidance without a measurement — [Brendan Gregg](https://www.brendangregg.com/blog/2014-06-22/perf-cpu-sample.html) (read through a search summary)
- Per stack captured on a uprobe: 1.47 µs with frame pointers, 3.55 µs with DWARF copies, which also store 8 KB each — [GitLab infrastructure issue](https://gitlab.com/gitlab-com/gl-infra/scalability/-/issues/1383) (read through a search summary; not a whole-program figure)
- The kernel lowers the rate by itself when sampling takes too long — [Tracy manual source v0.15.0](https://github.com/wolfpld/tracy/blob/v0.15.0/manual/tracy.tex)

### Inferences
- Complementary roles: scopes give frames, ticks, waits and the worst 1 %; sampling gives functions, but knows nothing of frames. `profiler-cli --during-marker` could join both if our scopes reached samply as markers (it reads marker files; format not examined).
- The existing `profiling` Cargo profile (release + `debug = true`) already suits samply. `dist` strips symbols, so shipped builds cannot be sampled usefully without a separate symbol file.
- Setting `kernel.perf_event_paranoid=1` and `kernel.perf_event_mlock_kb=2048` needs the owner's root password: an owner decision.

### Gaps
- No whole-program overhead figure at 1000 Hz for samply or perf on a game-like load. Easy to measure ourselves with `fly-bench`, with and without.
- Whether samply 0.13.1 works at paranoid = 2 in some configurations: its message says no; not tried.

## What Rust games and engines use

### Takeaway
The closest model to our objective is rerun: scopes always compiled into the native viewer, a runtime switch, an in-memory capture of N frames, and a JSON dump for analysis. Veloren pairs a hand-made per-system timer that is always on with Tracy behind a feature.

### Cited Findings
- **rerun** (puffin): its scope macros forward to puffin on every native build, with no feature gate — [re_tracing lib.rs](https://github.com/rerun-io/rerun/blob/main/crates/utils/re_tracing/src/lib.rs). `ProfileCapture::start(n)` turns scopes on, collects n frames through a sink and returns them — [profile_capture.rs](https://github.com/rerun-io/rerun/blob/main/crates/utils/re_tracing/src/profile_capture.rs). `re_dump_puffin` converts a recording to JSON "so the scope tree can be analyzed with tools like `jq`" — [re_dump_puffin](https://github.com/rerun-io/rerun/tree/main/crates/utils/re_dump_puffin). It has a `profile_wait!` macro marking time spent waiting for another thread. Its server, started on demand, binds 0.0.0.0 — [server.rs](https://github.com/rerun-io/rerun/blob/main/crates/utils/re_tracing/src/server.rs), which INV-20 forbids us.
- **Veloren** (voxel game, client and server):
  - Tracy behind a `tracy` Cargo feature, through `profiling`; its macros call `tracy_client` directly "to decrease overhead for better timing" and take no call stacks "since this has significant overhead" — [common/base lib.rs](https://gitlab.com/veloren/veloren/-/blob/master/common/base/src/lib.rs)
  - Always on: every ECS system runs in a `Job` wrapper that records a `CpuTimeline`; `gen_stats` turns the timelines of a tick into an estimate of cores used by each system; systems over 500 ms are logged — [common/ecs system.rs](https://gitlab.com/veloren/veloren/-/blob/master/common/ecs/src/system.rs)
  - The contributor book documents Tracy for client and server, then flamegraph — [Veloren book](https://book.veloren.net/contributors/developers/performance-analysis.html)
- **egui** depends on `profiling`, `puffin` and `puffin_http` — [Cargo.toml](https://github.com/emilk/egui/blob/main/Cargo.toml). **wgpu** uses `profiling` — [Cargo.toml](https://github.com/gfx-rs/wgpu/blob/trunk/Cargo.toml).
- **Embark** wrote puffin and `superluminal-perf` — [puffin](https://github.com/EmbarkStudios/puffin), [superluminal-perf-rs](https://github.com/EmbarkStudios/superluminal-perf-rs)
- **Fyrox**: no puffin, Tracy or `profiling` dependency in its workspace manifest; the engine keeps a `PerformanceStatistics` struct (UI, scripts and plugins time) — [Cargo.toml](https://github.com/FyroxEngine/Fyrox/blob/master/Cargo.toml), [engine/mod.rs](https://github.com/FyroxEngine/Fyrox/blob/master/fyrox-impl/src/engine/mod.rs)
- **Bevy** documents Tracy first, then Chrome traces, then `perf` — [profiling.md v0.20.1](https://github.com/bevyengine/bevy/blob/v0.20.1/docs/profiling.md)

### Inferences
Reuse or write, as this research supports it:

| Need | Recommendation | Why |
|---|---|---|
| Scope recorder, always compiled | write a small one, or adopt puffin | puffin proves the design and its cost; its single global frame and per-call-site names fit our two loops and Bevy's systems badly |
| Per-system times | write: `AdapterSystem` wrapper, prototype first | the only route found with neither `bevy/trace` nor `unsafe` |
| Task pools | write: counters on our tasks + `schedstat` | Bevy exposes nothing |
| GPU passes | reuse `RenderDiagnosticsPlugin` | works without `trace` |
| Histograms | reuse `hdrhistogram` | already in the build |
| Export for an agent | write: JSON summary and Chrome trace over the existing debug channel and files | no new listener |
| Deep timeline viewer | optional Tracy exporter, or none | C++ in the build; excellent viewer |
| Function-level detail | reuse samply + `profiler-cli` | no code, scriptable |

The first two rows are the decisions to take. Prototype the adapter first: if it fails, the fallback is `bevy/trace` with our own layer, whose idle cost must then be measured.

### Gaps
- No Embark post describing their profiling practice was found; only their published crates.
- No Bevy game with a documented always-compiled profiler was found.
- Fyrox: only the workspace manifest and one source file were searched, not every member crate.
