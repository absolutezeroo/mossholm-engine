# Whole-application frame profiling and automated trace analysis (Bevy 0.20.1, Windows)

Researched 2026-12-21. "Verified locally" means read in the crates.io sources under
`~/.cargo/registry/src/index.crates.io-*/` (the same files docs.rs serves; docs.rs links given).
Context: client frames 10 to 16 ms, CPU-bound on the main world's systems, GPU 3.5 ms; the
integrated server runs on a thread named `server` (`crates/game/src/integrated.rs`, l.348-353);
the profiling profile is `release` + `debug = true` (`Cargo.toml` l.188-190). A Chrome trace
already found one culprit once (`run_meshing`, `reports/Debug tooling.md` l.58).

## 1. Bevy 0.20.1 tracing: features, spans, names, overhead

### Takeaway
`bevy/trace_chrome` and `bevy/trace_tracy` (both imply `trace` and `debug`) give one span per
system run, named `system` with a `name` field holding the system's full type path; frames are
delimited by the `update` span on the main thread (Chrome) or by a Tracy frame mark emitted after
present (Tracy). Expect on the order of 1 µs per active span through `tracing`, not Tracy's
native ~15 ns.

### Cited Findings
- Features in `bevy-0.20.1/Cargo.toml` (verified locally): `trace = ["bevy_internal/trace", "dep:tracing"]`;
  `trace_chrome = ["trace", "bevy_internal/trace_chrome", "debug"]`;
  `trace_tracy = ["trace", "bevy_internal/trace_tracy", "debug"]`;
  `trace_tracy_memory = ["bevy_internal/trace_tracy_memory"]`; `detailed_trace = ["bevy_internal/detailed_trace"]`
  (forwards to `bevy_ecs/detailed_trace` and `bevy_render?/detailed_trace`). — [bevy 0.20.1 Cargo.toml](https://docs.rs/crate/bevy/0.20.1/source/Cargo.toml)
- `bevy_log` 0.20.1 depends on `tracing-chrome = "0.7.0"`, `tracing-tracy = "0.12.0"`,
  `tracy-client = "0.19.0"`, all optional (verified locally). — [bevy_log 0.20.1 Cargo.toml](https://docs.rs/crate/bevy_log/0.20.1/source/Cargo.toml)
- Per-system span: `SystemMeta::new` creates `info_span!(parent: None, "system", name = …)` and
  `info_span!(parent: None, "system_commands", name = …)`, the name being `DebugName::type_name::<T>()`;
  the span is entered around each run (`function_system.rs` l.51-53, l.688). `parent: None`
  means a system span is not a tracing child of its schedule span (only nested by time on its
  thread). — [bevy_ecs function_system.rs](https://docs.rs/crate/bevy_ecs/0.20.1/source/src/system/function_system.rs)
- Other spans (verified locally): `update` (whole `SubApps::update`), `main app` (main world's
  default schedule), `sub app` with `name` (extract + update of the render sub-app when not
  pipelined) in `bevy_app/src/sub_app.rs` l.577-585; `schedule` with `name = ?label`
  (`bevy_ecs/src/schedule/schedule.rs` l.573); `multithreaded executor`, `calculate conflicting systems`
  (`multi_threaded.rs` l.183, 383); `check_conditions` (single-threaded executor); per-query
  `par_iter` spans (`query/state.rs`); on the render side `render thread` and `sub app`
  (`pipelined_rendering.rs` l.185, 202), `main_render_schedule`, `present_frames`
  (`renderer/mod.rs` l.92, 111), `finish_command_buffers`/`finish_command_buffer` with `system`,
  `RenderContextState::apply` with `system` (`render_context.rs`), `write_*_buffers`,
  `*_batch_sets` (`batching/gpu_preprocessing.rs`), visibility `update_from`/`old_entity_cpu_culling`. — [bevy_app sub_app.rs](https://docs.rs/crate/bevy_app/0.20.1/source/src/sub_app.rs), [bevy_render renderer/mod.rs](https://docs.rs/crate/bevy_render/0.20.1/source/src/renderer/mod.rs)
- Chrome span naming: `bevy_log` installs a `name_fn` giving `"{span name}: {formatted fields}"`,
  e.g. `system: name="game_client::terrain::meshing::run_meshing"`; output path from the
  `TRACE_CHROME` env var (`bevy_log/src/lib.rs` l.330-355, verified locally). — [bevy_log lib.rs](https://docs.rs/crate/bevy_log/0.20.1/source/src/lib.rs)
- Tracy frame mark: with `tracing-tracy`, `bevy_render` emits `event!(INFO, message = "finished frame", tracy.frame_mark = true)`
  after presenting windows, i.e. a frame is a render-world frame (`renderer/mod.rs` l.129-134);
  `bevy_log` filters that event out of the fmt layer. Chrome output gets no frame marker. — [bevy_render renderer/mod.rs](https://docs.rs/crate/bevy_render/0.20.1/source/src/renderer/mod.rs)
- GPU zones in Tracy: `bevy_render` creates a `tracy_client::GpuContext` (`diagnostic/tracy_gpu.rs`)
  when `tracing-tracy` is on; docs say GPU spans show in a `RenderQueue` row, are noisy because of
  dynamic clocks (use MTPC/median, lock clocks), and custom passes need `RenderDiagnosticsPlugin`. — [Bevy profiling.md v0.20.1](https://raw.githubusercontent.com/bevyengine/bevy/v0.20.1/docs/profiling.md)
- Bevy's own guide: use `--release`; tracing level must be at least `info`; `wgpu`/`naga` spans
  are filtered by default (`RUST_LOG=info` to see them); `bevy/debug` for system names;
  `tracy-capture -o my_capture.tracy` as the lower-overhead headless path; match the Tracy
  version to `cargo tree … | grep tracy` and the rust_tracy_client table; `trace_tracy_memory`
  adds overhead. The guide gives no per-span overhead number and does not mention
  `detailed_trace`, frame marks or `only-localhost`. — [Bevy profiling.md v0.20.1](https://raw.githubusercontent.com/bevyengine/bevy/v0.20.1/docs/profiling.md)
- Overhead: Tracy's native zone costs ~15 ns ("in line with the measured 8 ns single event
  collection time"). — [Tracy README (mirror)](https://gitea.hak8or.com/mirrors/tracy/raw/commit/16e9bcfe758b293dddb7e4d9cf7d205637cbf9cb/README.md), [Tracy FAQ v0.4](https://gitmirror.hak8or.com/general/tracy/raw/tag/v0.4/FAQ.md)
- Through `tracing`, an "active span" benchmark measured `tracy-client` 205 ns, `tracing-subscriber` fmt layer 600 ns,
  `tracing-tracy` 1062 ns; the author warns results are uncontrolled (−50 % to +100 %), no
  versions or machine stated (old). — [instrument-bench](https://github.com/Imberflur/instrument-bench)
- Entering a span in `tracing-subscriber`'s `Registry` was measured up to 69 ns on one machine (PR #1058, before optimisation). — search summary of [tracing-subscriber benches](https://forgejo.ellis.link/continuwuation/tracing/src/branch/master/tracing-subscriber/benches/enter.rs) (PR text not read directly: weak source)

### Inferences
- Per-system cost is directly readable: aggregate spans whose name starts `system: name=` by the
  name field; add `system_commands: name=` separately (deferred command application).
- Frame boundary for the main world in Chrome traces: the `update` span on the main thread
  (`main app` inside it = main world only). With pipelined rendering, the render world runs in
  parallel on the `render thread`, so "frame" for main-world systems ≠ Tracy's frame mark.
- If the client runs several hundred systems a frame, `tracing` overhead of ~0.5 to 1 µs per span
  adds a few tenths of a millisecond to 1 ms of CPU per frame spread over threads: acceptable for
  relative attribution and A/B with the same build flags, not for absolute frame times. Keep
  frame-time regression measurement (fly-bench telemetry) on a build without `trace`.
- `detailed_trace` adds message-iterator spans; leave it off for regression runs.

### Gaps
- No primary per-span overhead number for `tracing-chrome` or `tracing-tracy` 0.12 on a current
  machine; measure it once (fly-bench with and without `trace_chrome`).
- Exact count of systems per frame in Mossholm unknown (compute from the first trace).

## 2. Tracy: versions, `only-localhost`, headless capture and CSV export

### Takeaway
Tracy gives the best headless path: `tracy-capture` (client side connects out to 127.0.0.1) then
`tracy-csvexport` gives per-zone totals/means and per-frame percentiles directly, but the game
must be built with `tracing-tracy`'s `only-localhost` (INV-20) and the capture tool must match the
client's protocol version.

### Cited Findings
- `tracing-tracy` newest is 0.12.0 (2026-08-25; previous 0.11.4, 2024-12-25); features include
  `broadcast`, `enable`, `ondemand`, `only-localhost`, `only-ipv4`, `sampling`, `system-tracing`,
  `context-switch-tracing`, `flush-on-exit`, `manual-lifetime`, `timer-fallback`. — [crates.io tracing-tracy versions](https://crates.io/api/v1/crates/tracing-tracy/versions)
- `tracy-client` 0.19.1 default features: `broadcast, callstack-inlines, code-transfer, context-switch-tracing, crash-handler, enable, sampling, system-tracing, wait-stacks`;
  `only-localhost`, `ondemand`, `flush-on-exit` are not default. — [docs.rs tracy-client features](https://docs.rs/crate/tracy-client/latest/features)
- `tracing_tracy::Config::format_fields_in_zone_name` defaults to `true`: span fields go into the
  zone name, so each Bevy system becomes its own zone (with `false` all `system` spans would merge
  into one zone). `stack_depth` defaults to 0. `on_error` reports spans moving between threads or
  names over Tracy's length limit as red messages. — [docs.rs tracing-tracy Config](https://docs.rs/tracing-tracy/latest/tracing_tracy/trait.Config.html)
- Version chain and INV-20 trap (from earlier verified project notes): `bevy_log` → `tracing-tracy 0.12.0` → `tracy-client >=0.19.0,<0.20`
  → `tracy-client-sys` up to 0.31.0 (= Tracy v0.15.0); the Tracy client listens on port 8086 on all
  interfaces (`AI_PASSIVE`) unless `TRACY_ONLY_LOCALHOST`, and broadcasts UDP unless
  `TRACY_NO_BROADCAST` (with only-localhost it broadcasts to 127.255.255.255); `LogPlugin.enable_tracy`
  buffers without bound until a profiler connects. Fix: dev dependency
  `tracing-tracy = { version = "0.12", default-features = false, features = ["only-localhost"] }`. — `research_notes/Debug tooling/agent_debug_channel.md` §3.3, citing [rust_tracy_client](https://github.com/nagisa/rust_tracy_client) and [Tracy releases](https://github.com/wolfpld/tracy/releases)
- Tracy v0.15.0 Windows zip ships `tracy-capture.exe`, `tracy-csvexport.exe`, `tracy-profiler.exe`,
  `tracy-import-chrome.exe` among others (zip listing checked earlier). — [Tracy releases](https://github.com/wolfpld/tracy/releases)
- `tracy-csvexport` (master, read 2026-12-21) options: `-f` filter, `-c` case-sensitive, `-e` self
  times, `-u` every CPU zone event, `-g` every GPU zone event, `-m` messages, `-p` plots (with `-u`),
  `-F` frame statistics, `-S` per-section frame stats, `-s` separator, `-t[=pct]` truncated mean (default 90).
  Headers: default/self `name,src_file,src_line,total_ns,total_perc,counts,mean_ns,min_ns,max_ns,std_ns`
  (+`percentile_ns,truncated_mean_ns` with `-t`); unwrap `name,src_file,src_line,ns_since_start,exec_time_ns,thread,value`;
  GPU `name,src_file,Time from start of program,GPU execution time`; frames
  `frame_set,continuous,frames,counts,total_ns,span_perc,min_ns,max_ns,mean_ns,median_ns,std_ns,cv_perc,p75_ns,p90_ns,p99_ns,p99_9_ns`.
  Zone stats have no median/percentiles; only `-F` does. — [csvexport.cpp (master)](https://raw.githubusercontent.com/wolfpld/tracy/master/csvexport/src/csvexport.cpp)
- Bevy recommends closing other graphical applications during capture and comparing two `.tracy`
  files in the GUI's compare view. — [Bevy profiling.md v0.20.1](https://raw.githubusercontent.com/bevyengine/bevy/v0.20.1/docs/profiling.md)

### Inferences
- Per-system "total per frame" and p95 need `-u` (one row per zone event) binned into frames by the
  `update` zone's events from the same `-u` output; the default stats give per-call mean, not
  per-frame sums (a system that runs twice a frame looks cheaper per call).
- `-e` (self time) matters for nested spans (e.g. `schedule` contains executor waits).
- `csvexport` options were read on master; the earlier notes list the same flags at v0.15.0, but
  column sets should be checked against the exact matching release before scripting.
- Default `sampling`/`system-tracing`/`context-switch-tracing` features stay enabled through Bevy's
  default-features dependency; on Windows they need administrator rights to collect (UNVERIFIED;
  Tracy manual not read here); harmless when not elevated.

### Gaps
- Whether the `thread` column of `-u` is a thread id or name (thread names `Compute Task Pool (n)`, `server`).
- Tracy zone-name length limit vs long generic Rust system paths.
- Whether `tracy-capture` itself listens (it connects to the client; believed not to listen, UNVERIFIED).

## 3. Chrome trace JSON, Perfetto trace_processor, custom parser

### Takeaway
Chrome JSON from `trace_chrome` is easy to parse with a small streaming parser (B/E per `tid`),
which is the most dependable automated route; Perfetto's trace_processor can run SQL over it but
treats JSON as a legacy best-effort format, and the Perfetto UI chokes near 2 GB.

### Cited Findings
- `tracing-chrome` 0.7.2 writes a JSON array of events with `ph` `B`/`E` (threaded style), `i`, `M`
  (thread names), `ts` in µs, `pid`, `tid`, `name`; the closing `]` is written only when the
  `FlushGuard` drops, so a killed process leaves an unterminated array; `bevy_log`'s `FlushGuard`
  is `pub(crate)`. — `research_notes/Debug tooling/agent_debug_channel.md` §3.2 (verified in `tracing-chrome-0.7.2/src/lib.rs`)
- Perfetto: "The JSON trace format is considered a legacy trace format and is supported on a best-effort basis";
  uncommon JSON features may be unsupported. — [Perfetto FAQ](https://perfetto.dev/docs/faq)
- Perfetto maps `B`/`E` and `X` to slices, `C` to counters, `M` to names, `s/t/f` to flows; JSON is
  parsed into `slice`, `track`, `process`, `thread`, `counter`, `args` tables; duration events
  must nest, overlapping ones go to an overflow track. — [Perfetto other formats](https://perfetto.dev/docs/getting-started/other-formats)
- Python API: `pip install perfetto`; `TraceProcessor(trace=path)`; `tp.query(sql)`,
  `.as_pandas_dataframe()`; the package downloads a pinned `trace_processor` binary unless
  `bin_path` is given; example `SELECT ts, dur, name FROM slice`. No Windows statement. — [Perfetto Python API](https://perfetto.dev/docs/analysis/trace-processor-python)
- Large traces: browser memory "2GB is typical"; runtime memory can be 2-4× the file for proto
  traces; native accelerator `trace_processor server http <file>` (or `--httpd`), the UI looks for
  it at `http://127.0.0.1:9001`. — [Perfetto large traces](https://perfetto.dev/docs/visualization/large-traces)
- Precedent here: a `trace_chrome` run named `run_meshing` as 12 s of 20 s of main thread. — `reports/Debug tooling.md` l.58

### Inferences
- SQL sketch for Perfetto (not tested): per-frame windows from `slice` where `name = 'update'` on
  the main thread's track; join `system: name=%` slices by `ts` within each window; `GROUP BY name`
  for total/mean; p95 via window functions over per-frame sums.
- A custom parser is simpler and has no external binary: stream the array, tolerate a missing `]`,
  keep a stack per `tid`, emit (name, tid, start, dur); frames = main-thread `update` spans; per
  system per frame: sum, count; then mean/p50/p95/max over frames and share of frame. Fits as a
  `cargo xtask` subcommand (std-only rule: a hand-rolled minimal JSON tokenizer, or keep the parser
  in a non-xtask tool crate; to decide).
- File size (estimate, UNVERIFIED): ~150 bytes per event × 2 events per span × ~1,000 spans/frame
  × 70 fps ≈ 20 MB/s ≈ 1 GB/min. Keep runs to 10-20 s or start/stop tracing around a window (not
  possible through `bevy_log`'s guard; see gaps).

### Gaps
- trace_processor's Windows binary download path and whether its RPC port binds loopback only
  (the doc only shows 127.0.0.1 being probed by the UI).
- Real Mossholm trace size per second.
- No way to start/stop a `bevy_log` Chrome trace mid-run without our own subscriber layer.

## 4. puffin and Windows-native profilers

### Takeaway
puffin has no maintained Bevy 0.20 bridge; Superluminal, WPR/WPA, VTune give sampling truth
(including unspanned code and the server thread) but their automation-to-numbers path is weaker
than Tracy's CSV; WPR is free and scriptable, VTune has CSV reports.

### Cited Findings
- `puffin_http` newest 0.17.0 (2026-03-18), repo EmbarkStudios/puffin; puffin 0.20.0 exists; profiling
  only after `puffin::set_scopes_on(true)`. — [crates.io puffin_http](https://crates.io/api/v1/crates/puffin_http), [docs.rs puffin 0.20.0](https://docs.rs/crate/puffin/0.20.0)
- `bevy_puffin` last release 0.4.0 (2023-04-09), support table up to Bevy 0.9: stale. — [lib.rs bevy_puffin](https://lib.rs/crates/bevy_puffin)
- `bevy_render` 0.20.1 feature `trace = ["profiling"]` (the `profiling` crate abstracts puffin,
  optick, tracy, superluminal). — local `bevy_render-0.20.1/Cargo.toml` l.61, [profiling crate](https://docs.rs/crate/profiling/latest)
- Superluminal: per-seat licences (one machine), no floating licences, 14-day full trial,
  academic on request; prices in EUR, not found; CLI "does not require a Superluminal license" per its docs;
  Rust instrumentation via Embark's `superluminal-perf-rs` (MIT/Apache, no-op off Windows). — [Superluminal pricing](https://superluminal.eu/pricing/), [Superluminal docs](https://superluminal.eu/docs/documentation.html), [superluminal-perf-rs](https://github.com/EmbarkStudios/superluminal-perf-rs)
- WPR: `wpr -start CPU [-filemode]`, `wpr -stop out.etl ["description"]`, `wpr -cancel`, `wpr -marker <text>`,
  `wpr -setprofint 1221..10000000` (100 ns units; default 10000 = 1 ms), `-instancename` for named
  sessions; file mode grows unbounded. — [WPR command-line options](https://learn.microsoft.com/en-us/windows-hardware/test/wpt/wpr-command-line-options)
- VTune CLI: `vtune -collect hotspots -knob sampling-mode=hw -knob sampling-interval=1 -- app.exe`,
  then `-report` with `-report-output` to `.txt`/`.csv`, `csv-delimiter` option. — [VTune hotspots CLI](https://www.intel.com/content/www/us/en/docs/vtune-profiler/user-guide/2026-1/run-basic-hotspots-analysis-command-line.html)

### Inferences
- puffin would mean our own scopes or a tracing→puffin layer: no gain over Tracy/Chrome for
  Bevy's built-in system spans; skip. `puffin_http::Server::new(addr)` takes the address from the
  caller (UNVERIFIED): bind 127.0.0.1 if ever used (INV-20).
- Sampling profilers attribute by function (with PDBs from `profile.profiling`), so they see
  inside a slow system and see the server thread without instrumentation; good for "why is this
  system slow", poor for "which system" because Bevy runs systems through executor closures.
- WPR needs an elevated shell (UNVERIFIED here, standard for kernel ETW); WPA's
  `wpaexporter.exe` can export tables to CSV (UNVERIFIED); AMD uProf has a CLI (UNVERIFIED).

### Gaps
- Superluminal prices; whether its CLI exports function tables to CSV.
- `wpaexporter` profile syntax; Visual Studio `VSDiagnostics.exe` CLI; AMD uProf CLI: not read.

## 5. Automated "top N systems" and run-to-run diffs: prior art

### Takeaway
No Bevy tool does this; Unity's Profile Analyzer and Unreal's CSV profiler + PerfReportTool show
the shape: per-marker median per frame, count per frame, total, left/right diff and abs diff,
filtered by thread, and per-frame CSV rows fed to budgeted reports.

### Cited Findings
- Unity Profile Analyzer Compare view columns: `Left Median`/`Right Median`, `Diff`, `Diff Percent`,
  `Abs Diff`, `Count Left`/`Right`, `Count Delta`, `Count Left Frame` (per-frame count), `Total Left`/`Right`,
  `Total Delta`, `Depth Left`/`Right`, `Threads Left`/`Right`, GC alloc median/total/count diffs;
  markers aggregated over filtered threads and the selected frame range; parent-marker filter. — [Profile Analyzer compare view 1.4](https://docs.unity3d.com/Packages/com.unity.performance.profile-analyzer@1.4/manual/compare-view.html)
- Profile Analyzer exports the comparison marker table (`tableComparison.csv`) and per-frame times
  of both sets; "Top 10 markers on median frame(s)". — [Profile Analyzer export reference](https://docs.unity3d.com/Packages/com.unity.performance.profile-analyzer@1.4/manual/export-data-reference.html), [Profile Analyzer window](https://docs.unity3d.com/Packages/com.unity.performance.profile-analyzer@1.1/manual/profile-analyzer-window.html)
- Unreal: CSV profiler captures go to PerfReportTool (HTML reports, `-csv`, `-csvdir` bulk,
  `-reportType Default60fps`, report types in `ReportTypes.xml`, `-csvTable` summary as CSV) and
  CSVToSVG for comparison graphs; sources are forum posts (Epic's own page returned 403). — [UE forum: PerfreportTool](https://forums.unrealengine.com/t/perfreporttool-question/482161), [UE 4.27 CSV Profiler doc](https://docs.unrealengine.com/4.27/TestingAndOptimization/PerformanceAndProfiling/CSVProfiler)

### Inferences
- Transferable: medians not means for per-system time; per-frame count; diff + abs diff + percent
  sorted by abs diff; report types = per-budget thresholds (e.g. 16.6 ms frame); keep a per-frame
  CSV of the run as an artifact so later reports can be recomputed.
- Regression verdict should be noise-aware: our flights already vary ×2 in resident vertices
  between runs of one build (`reports/Performance baseline.md`), so compare alternated runs and
  flag only shifts beyond run-to-run spread (e.g. Mann-Whitney U on per-frame sums, or median
  difference with bootstrap CI: method choice is ours, not sourced).

### Gaps
- Unreal's official CSV profiler page could not be fetched (403); flags above are community-sourced.

## 6. GPU timing

### Takeaway
GPU is not the bottleneck (3.5 ms); `RenderDiagnosticsPlugin` (already used) plus Tracy's
`RenderQueue` GPU zones (`tracy-csvexport -g`) cover regression numbers; PIX/RenderDoc/Nsight are
for capture-level detail only.

### Cited Findings
- Bevy: vendor tools for GPU-bound work (Nsight Graphics, Radeon GPU Profiler, Intel GFA);
  "RenderDoc is a debugger, not a profiler"; Tracy GPU spans in `RenderQueue`, noisy under dynamic
  clocks, use median; when GPU-bound several prepare-set systems take long and finish together
  (`prepare_windows`). — [Bevy profiling.md v0.20.1](https://raw.githubusercontent.com/bevyengine/bevy/v0.20.1/docs/profiling.md)
- `tracy-csvexport -g` exports each GPU zone (`name,src_file,Time from start of program,GPU execution time`). — [csvexport.cpp](https://raw.githubusercontent.com/wolfpld/tracy/master/csvexport/src/csvexport.cpp)

### Inferences
- The CPU-side "GPU-bound looks like slow prepare systems" spike pattern must be excluded before
  blaming a render system in a CPU report.

### Gaps
- PIX scripting (`pixtool`) not researched.

## 7. Pitfalls: overhead, builds, timers, the integrated server's thread

### Takeaway
The biggest analysis trap here: the integrated server shares Bevy's global task pools, so its
systems run on the same `Compute Task Pool (n)` threads as the client's; attribute by system name
or profile a split client/server run, never by thread.

### Cited Findings
- `TaskPoolPlugin` uses `ComputeTaskPool::get_or_init`/`AsyncComputeTaskPool::get_or_init`/`IoTaskPool::get_or_init`
  (process-global), threads named `"Compute Task Pool"` (+ index), `"Async Compute Task Pool"`, `"IO Task Pool"`. — local `bevy_app-0.20.1/src/task_pool_plugin.rs` l.177-240, [docs.rs](https://docs.rs/crate/bevy_app/0.20.1/source/src/task_pool_plugin.rs)
- The integrated server runs on a thread named `server` with `MinimalPlugins` (TaskPoolPlugin
  included); a few server schedules use `SingleThreadedExecutor`. — `crates/game/src/integrated.rs` l.348-353, `crates/game_server/src/startup.rs` l.44, `crates/game_server/src/metrics/tick.rs` l.80-91
- System spans are created with `parent: None`. — [bevy_ecs function_system.rs](https://docs.rs/crate/bevy_ecs/0.20.1/source/src/system/function_system.rs)
- One process = one global subscriber installed by the client's `LogPlugin`, so server spans land
  in the same trace. — `research_notes/Debug tooling/agent_debug_channel.md` §3.4
- `profile.profiling` = release + `debug = true`; Bevy says always profile `--release`. — `Cargo.toml` l.188-190, [Bevy profiling.md](https://raw.githubusercontent.com/bevyengine/bevy/v0.20.1/docs/profiling.md)

### Inferences
- `game_server::…` and `game_client::…` systems are attributable by name prefix; shared plugins
  (lightyear, replicon, `bevy_time`, transforms) appear in both apps with identical names. Options:
  (a) attribute such a span to the app whose `schedule` span (main thread vs `server` thread) is
  open at that instant (ambiguous when both overlap); (b) for attribution runs, use the
  split processes (`game_server` + `game_client`, two traces); (c) later, a wrapper span around the
  server's update on the `server` thread does not help, because `parent: None` drops nesting.
- Timers: `tracing-chrome` timestamps come from `std::time::Instant` (QueryPerformanceCounter on
  Windows, sub-µs; UNVERIFIED here); Tracy uses its own high-resolution timer (~5 ns per its FAQ). Windows'
  timer-resolution setting affects sleeps (frame pacing), not these timestamps (UNVERIFIED).
- Trace builds change timing (allocation for span names, ~1 µs/span): A/B the same feature set
  only; never compare a traced build against an untraced one.

### Gaps
- Primary source on Windows `Instant` resolution not read in this session.

## 8. Recommendation for Mossholm

### Takeaway
Build the automated report on `bevy/trace_chrome` plus our own parser in `cargo xtask` (zero new
dependency in the game, no listening socket, works offline on any trace), driven by fly-bench;
add Tracy (`only-localhost`, `tracy-capture` + `tracy-csvexport -u`) as the second, lower-overhead
backend when finer or longer captures are needed; use WPR or Superluminal only to look inside one
slow system.

### Cited Findings
- Chrome trace already worked here to find `run_meshing` (`reports/Debug tooling.md` l.58); the
  `debug-running-game` skill §5 documents both recipes (`.agents/skills/debug-running-game/SKILL.md` l.162-165).
- Tracy CSV gives totals, per-call means and frame percentiles out of the box. — [csvexport.cpp](https://raw.githubusercontent.com/wolfpld/tracy/master/csvexport/src/csvexport.cpp)
- Unity's marker comparison (median, diff, abs diff, per-frame count, threads) is the proven report shape. — [Profile Analyzer compare view](https://docs.unity3d.com/Packages/com.unity.performance.profile-analyzer@1.4/manual/compare-view.html)

### Inferences
- Proposed pipeline (design, untested):
  1. `cargo xtask fly-bench … --trace` builds `--profile profiling --features debug_remote,bevy/trace_chrome`,
     sets `TRACE_CHROME=target/fly-bench/<label>.json`, flies 10-20 s, quits cleanly through the
     debug channel so the array is closed (parser still tolerates a missing `]`).
  2. `cargo xtask trace-report <trace.json>`: frames = main-thread `update` spans (also report
     `main app` and `render thread`/`sub app` separately); per system (from `system: name=`,
     plus `system_commands:`): frames present, calls/frame, total share of frame, mean, p50, p95,
     max of per-frame sum; app tag (client/server/shared) by name prefix; top N by p50 and by total.
     Writes a CSV + a short markdown table.
  3. `cargo xtask trace-report --compare a.json b.json` (or several runs per side): diff of
     medians, abs diff, percent, count delta; flag only changes beyond the spread of alternated runs
     of each build; list systems that appeared/disappeared.
  4. Tracy path for the same report: `tracy-capture -a 127.0.0.1 -o run.tracy -s 15`,
     `tracy-csvexport -u run.tracy > events.csv`, same binning by `update` zones; requires the
     `only-localhost` dev dependency and a capture tool matching `cargo tree -i tracy-client-sys`.
- INV-20 flags: Tracy client (8086 on all interfaces + UDP broadcast by default: only with
  `only-localhost`); `trace_processor` RPC server (port 9001; bind address unverified); `puffin_http`
  (caller-chosen address). `tracy-capture`, WPR, VTune, Superluminal, the Chrome JSON path: no
  listener in the game.
- Keep frame-time regression (fly-bench telemetry, untraced build) separate from attribution
  (traced build): the trace answers "which systems", the telemetry answers "did the frame get slower".

### Gaps
- Real per-span overhead and trace size on this machine: measure on the first run.
- The xtask std-only rule versus a JSON parser: decide whether a minimal tokenizer in xtask or a
  separate tool crate (with `serde_json`) is acceptable.
