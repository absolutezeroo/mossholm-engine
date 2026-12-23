# Catch Mossholm's performance regressions the same day

Mossholm did not lose a factor of 2 in meshing and a factor of 7 in cold generation because its measurements were too noisy. It lost them because nothing ran the benchmarks and nothing read the budgets. Changes of +100 % and +600 % would trip even a crude 25 % gate on a desktop. The fix is mostly process, built on the tools already in the repository. The recommended design has three layers. First, **deterministic work counts** (columns built per cold chunk, quads per fixture chunk, bytes per encoded chunk) run as ordinary `nextest` tests, so they get into the existing CI with no workflow change. Second, a **local `cargo xtask perf gate`** compares divan medians on the Windows machine against a committed per-machine history and a validated `perf/budgets.ron`, with a quiet-machine preflight and one confirmation re-run. Third, a **full suite per roadmap step** (`cargo xtask perf full`) adds a settled-world frame benchmark judged run by run (ABAB order, at least 5 runs per build, a bootstrap confidence interval on the ratio of medians), an automated per-system trace report built from `bevy/trace_chrome`, memory gauges Bevy and wgpu already expose without `unsafe`, and load-test results recorded as a trend, including a test that turns ADR 0029's "cost follows activity" rule into a measured number. Instruction-count benchmarks in GitHub CI (CodSpeed's free private-repo plan, or a self-owned gungraun job) are a worthwhile option, but they need the owner's explicit approval: a workflow edit, and in CodSpeed's case a third-party app on a private repository that holds licensed assets. Thresholds below are reasoned project choices unless a source is cited. Claims not confirmed in a primary source are marked *(unverified)*.

## The two misses were a process failure, not a precision failure

The facts come from `reports/Performance baseline.md`. The naive mesher's `noisy` case went from 0.94 to 1.95 ms and greedy `rough` from 0.3–1.5 to 2.67 ms after step P5. `surface_cold` generation went from 0.43–0.66 ms to 3.1–4.8 ms when the trees shipped, because a tree's view builds the full terrain of the 3×3 surrounding chunk columns. Both were found weeks later by a manual pass. The meshing budget already existed in prose: under 1 ms per 32³ chunk, in `.agents/skills/performance-profiling/SKILL.md`. The only budget code actually enforces is the load test's `TICK_P99_BUDGET_US = 16_000` in `crates/xtask/src/load_test/analysis.rs`. The written budget had been exceeded by a factor of two and nothing complained, because **the budget was prose, not data**.

Projects that track performance seriously all separate a trustworthy signal from noisy shared hardware. rustc-perf runs on its own machine and calls a change significant only when it lies beyond an interquartile fence of historical changes (`Q3 + 3 × IQR`; the page's prose says 1.5×, so it contradicts itself). Its weekly triage reports only "definitely relevant" results ([rustc-perf comparison analysis](https://github.com/rust-lang/rustc-perf/blob/master/docs/comparison-analysis.md)). Bevy's CI only checks that its criterion benches compile ([bevy bench_check.rs](https://github.com/bevyengine/bevy/blob/main/tools/ci/src/commands/bench_check.rs)). Its timing moved to dedicated hardware the Bevy Foundation approved in March 2025 ([Foundation minutes](https://bevy.org/foundation/meeting-minutes/hardware-for-benchmarking/)), with results published at [metrics.bevy.org](https://metrics.bevy.org/benchmarks_z.html). Veloren runs `cargo bench` on a tagged GitLab runner and loads criterion's CSVs into Postgres, and no alerting step was seen ([veloren CI via GitLab API](https://gitlab.com/veloren/veloren)). That is history without an alarm, which is Mossholm's failure mode exactly. Mozilla's Perfherder alerts on a t-test over about 12 points before and 12 after, with a t-value threshold of 7 and per-framework magnitude floors: **2 % for most timing suites and 0.25 % for memory** ([Firefox perf sheriffing](https://source.firefox.dev/docs/testing/perfdocs/perf-sheriffing.html), [arXiv 2503.16332](https://arxiv.org/pdf/2503.16332)). Its sheriffs confirm a suspected change by re-triggering jobs before blaming a commit.

Two lessons carry over to a solo developer. First, keep two different checks. An **absolute budget** (a ceiling per metric, like the budget line Unreal's CSVToSVG draws, [UE docs](https://docs.unrealengine.com/4.26/TestingAndOptimization/PerformanceAndProfiling/CSVToSVG)) catches slow creep. A **relative regression check** against a window of history catches a ×2 that still fits a generous budget. Second, compare against history, not the previous run. github-action-benchmark's default is to alert when a result is 200 % of the previous one ([README](https://github.com/benchmark-action/github-action-benchmark)), and that lets ten 8 % steps through. Mossholm needs both checks, fed from one machine-readable budget file. That fits invariant 11 (every tunable in a validated file) better than prose in a skill.

## Micro-benchmarks: counts in CI for free, wall time on the desk, instructions optional

### Deterministic work counts ride the existing CI

The cheapest and strongest gate needs no statistics at all. Pure functions can report how much work they did, and that number is identical on every run and every operating system. rustc-perf leans on instruction counts for exactly this reason. Mossholm has better: domain counts. Here are the candidates (design inference, not sourced). In `game_worldgen`: chunk columns whose full terrain is built per cold chunk, density-lattice samples per chunk, tree placements evaluated. In `game_voxel`: quads before and after greedy merging, vertices and indices per fixture chunk, light BFS nodes visited per arriving chunk. In the codec: bytes per encoded and compressed chunk. **The ×7 would have shown up as "columns built per cold chunk: 1 → 9" the day trees shipped.**

These counts belong in ordinary unit tests over the fixed fixtures that already exist (`crates/game_voxel/benches/support/fixtures.rs`, the seeds the `generate` bench uses), with the expected numbers in an insta snapshot. `.github/workflows/ci.yml` already runs `cargo nextest run --workspace` on every push, so this layer reaches CI **without touching the workflow**, which AGENTS.md forbids without an explicit request. The tolerance is zero. Any change shows up as a snapshot diff the owner reviews, exactly like the project's other insta snapshots (never `cargo insta accept`). To keep the counters out of release code paths, return a small `WorkStats` struct from a `*_with_stats` entry point, or gate the counting behind a crate feature. Avoid global atomics, so parallel tests cannot mix them. One limit stays open: the meshing ×2 has no known cause. Counts catch it only if the mesher's output or its work changed, and that is why the wall-time layer is still needed.

### A local wall-time gate needs a quiet machine and a history, not a tighter threshold

divan 0.1.21 (published April 2025, no release since) and criterion 0.8.2 both run natively on Windows. divan still has **no machine-readable output**: issue #10 is open under the v0.2 milestone, and the 0.2 beta announced for spring 2025 has not shipped ([divan issue #10](https://github.com/nvzqz/divan/issues/10)). Bencher's `rust_divan` adapter shows that parsing divan's text table works. It also warns that benchmark names built from `std::any::type_name` can change with the toolchain ([Bencher adapters](https://bencher.dev/docs/explanation/adapters/)). Mossholm pins its toolchain in `rust-toolchain.toml`, so a toolchain bump is already an explicit commit, and the baseline can be re-recorded in that same commit. The recommendation is to **keep divan and parse its median column in xtask**, and to switch to its JSON output when 0.2 lands. Moving only the gated benches to criterion would buy named baselines (`--save-baseline`/`--baseline`, [Criterion CLI](https://bheisler.github.io/criterion.rs/book/user_guide/command_line_options.html)) at the cost of a second harness. That is listed as an owner decision below.

Noise on the desk is the real enemy of a tight threshold. The baseline report already threw away one bench run because another agent session was compiling at the time. No published coefficient of variation exists for divan on a Windows 11 desktop, so it has to be measured. On GitHub-hosted runners, the vendor CodSpeed measured a **2.66 % coefficient of variation across jobs**. That gives a 45 % chance of a false alarm at a 2 % gate, and it takes a **7 % gate to get about 1 % false positives** ([CodSpeed blog, 2025](https://codspeed.io/blog/benchmarks-in-ci-without-noise)). Cloud studies found coefficients of variation from 0.03 % to over 100 % depending on the benchmark and instance ([Laaber et al., EMSE 2019](https://link.springer.com/10.1007/s10664-019-09681-1)). git-perf's audit passes anyway when the relative change is under a configurable floor (5 % in its example), and otherwise uses a z-score with MAD dispersion ([git-perf](https://github.com/kaihowl/git-perf)).

The gate therefore uses a **coarse relative threshold that also has to clear the measured noise**. A bench is flagged when its median is more than 10 % above the median of the last 10 accepted runs on the same machine *and* beyond that bench's own historical fence (`Q3 + 3·IQR` of past run-to-run relative changes, the rustc-perf rule). A flag triggers **one** automatic re-run of the flagged benches only, which is Mozilla's retrigger in miniature. If the re-run confirms it above 25 %, or above the absolute budget, the gate fails. If not, it records a "noisy" note and passes. There is never a third run: the project forbids re-running until green.

Before measuring, the gate refuses to start if a `cargo`, `rustc` or `link` process is alive, or if other processes take more than a few percent of the CPU. xtask is std-only, so it gets this by shelling out to `tasklist` or PowerShell. It then launches the bench binaries with `start /high /affinity <mask>`, which needs no administrator rights ([Microsoft: start](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/start)). Building comes first and measuring second, never both at once. Calibration is a command, not a guess: `cargo xtask perf calibrate` runs the curated set 10 times on an idle machine and writes each bench's observed spread into history. A bench whose spread exceeds 3 % gets its own `tolerance` in `budgets.ron`.

### Instruction counts in CI are an owner decision between CodSpeed and gungraun

Callgrind-based instruction counts are **deterministic on one machine (0 % RSD)**. They drift by about **1.5 % between the Intel and AMD CPUs** that GitHub hands out at random, mainly through glibc's CPU-adaptive `malloc` ([CodSpeed blog, 2026](https://codspeed.io/blog/unrelated-benchmark-regression)). Two routes fit a private repo with a $12/month Actions budget (about 2,000 Linux 2-core minutes, [GitHub billing](https://docs.github.com/en/billing/concepts/product-billing/github-actions)).

**CodSpeed Hobby** is $0, works on private repositories with up to 5 active contributors, and keeps 3 months of history ([CodSpeed pricing](https://codspeed.io/pricing)). It runs the existing benches unchanged: `codspeed-divan-compat` is renamed to `divan` in `[workspace.dependencies]`, and plain `cargo bench` passes through to divan ([CodSpeed divan docs](https://codspeed.io/docs/benchmarks/rust/divan)). Its simulation mode runs on ordinary `ubuntu-latest` and excludes syscalls from the metric ([CodSpeed CPU simulation](https://codspeed.io/docs/instruments/cpu-simulation)). The open costs: what the app uploads and which repository access it needs were not verified, support for divan's `ItemsCount` counters is unconfirmed, and the repository holds purchased assets whose licence forbids public exposure.

**gungraun** (the renamed iai-callgrind, 0.20.1, [CHANGELOG](https://raw.githubusercontent.com/gungraun/gungraun/main/CHANGELOG.md)) is self-owned. It has `--save-baseline`/`--baseline`, soft and hard regression limits with fail-fast, and a versioned JSON summary, which already changed incompatibly once (v6 to v7). It **cannot run on Windows** ([gungraun README](https://github.com/gungraun/gungraun)) and needs its own `#[library_benchmark]` files. The most robust CI scheme for either tool builds and runs both the merge-base and the head **in the same job**, which cancels the cross-CPU drift and needs no stored history. With that scheme, warn at +2 % and fail at +10 % instructions (a reasoned choice). Locally, gungraun could run under WSL2. Valgrind emulates the CPU in user space, so the counts should be stable there, but no source measures that *(unverified)*. Bencher Cloud would need its $100/month Pro plan for a private project ([Bencher pricing](https://bencher.dev/pricing/)), and Windows ETW counters need administrator rights and can conflict with WSL2 on AMD machines ([mmozeiko gist](https://gist.github.com/mmozeiko/bd5923bcd9d20b5b9946691932ec95fa)). Neither is recommended. Wall-time gates on GitHub-hosted runners are not recommended either, whatever the tool.

## Frame benchmarks must measure settled rendering, judged run by run

### Split fly-bench into a settled render benchmark and a streaming benchmark

Today's `fly-bench --fresh` flight measures streaming progress as much as rendering. Three surface flights of one build ranged from **13.7 to 16.4 ms mean frame time**. One stalled after 1,633 blocks, and resident vertices varied from 32 M to 48 M between runs. Brendan Gregg calls this "you benchmark A, but actually measure B, and conclude you've measured C" ([Active Benchmarking](https://www.brendangregg.com/activebenchmarking.html)). The closest analogue, the MineBench Minecraft mod, uses pre-set worlds and waits until "every chunk is built and fully lit". It then warms up for 5 s, measures for 20 s, runs each case 3 times **interleaved with the others**, reports the median, and warns on lost focus, driver-forced VSync and runs that differ by more than 5 % ([MineBench](https://www.curseforge.com/minecraft/mc-mods/minebench); a community mod page describing its own method). Its cases are a flight, a static busy view and an empty-sky view that isolates fixed per-frame cost.

Mossholm should copy that split. A new **settled frame benchmark** (`cargo xtask frame-bench`) opens a frozen, pre-generated world folder that is copied fresh for each run. The cache is keyed by seed, worldgen version and the content hash `content-report` already computes. The benchmark teleports to fixed viewpoints through `game/camera` and starts timing only when `game/status` shows chunks loaded equal to chunks meshed and an empty mesh queue for 2 s. It then warms up for 5 s and measures for 20 s, which fits fly-bench's 60 s cap. The cases are `busy` (surface, view distance 32), `sky`, `underground` (cave culling) and `path`, a slow camera path that stays inside the loaded area, driven by teleport keyed to frame index so a slow frame cannot change where later frames look. The existing **fly-bench becomes the streaming benchmark**, judged per unit of work: time from spawn until everything within view distance is meshed (the "world load time" metric Valence argues is portable, [Valence Benchmark](https://www.curseforge.com/minecraft/mc-mods/valence-benchmark)), chunks meshed per second, hitch counts while chunks arrive, and distance covered. Runs whose distance or chunk counts differ beyond a tolerance are marked "not comparable" instead of being averaged.

### Statistics: ABAB runs, a bootstrap ratio, a three-way verdict

**Frames are not independent samples.** Consecutive frames share streaming state, caches and thermal state. Pooling thousands of frames from one run of each build makes tiny, irreproducible differences look "significant". Kalibera and Jones model variance as a hierarchy (build, execution, measurement). They recommend reporting a **confidence interval on the ratio of means** from a hierarchical bootstrap of about 1,000 resamples, and never fewer than about 5 repetitions at a level ([arXiv 2007.10899](https://ar5iv.labs.arxiv.org/html/2007.10899)). Chromium's Pinpoint computes Kolmogorov–Smirnov and Mann–Whitney U p-values, takes the minimum, and returns *different* at p ≤ 0.01, *unknown, collect more data* between two thresholds, and *same* otherwise. Its reason: "MWU is bad at detecting changes in variance, and K-S is bad with discrete distributions" ([Pinpoint compare.go](https://skia.googlesource.com/buildbot/+/5bd55ab03cb2/pinpoint/go/compare/compare.go)). Mozilla's Student t-test approach has been criticised for assuming normality ([arXiv 2606.18377](https://arxiv.org/pdf/2606.18377)).

The procedure for `frame-bench --compare` therefore treats the **run as the unit of replication**. Run order is ABABABABAB, the sequential stand-in for duet benchmarking, which cancels shared interference ([Bulej et al.](https://arxiv.org/pdf/2001.05811)) but cannot be used directly because two games would compete for one GPU. Each run is summarised by its p50, p95, p99, and its hitch counts above 33 ms and above twice the median. The verdict compares those per-run values: the ratio B/A of the medians across runs with a bootstrap 95 % interval, plus MWU and KS at α = 0.01. With 5 runs per side, the smallest two-sided exact MWU p-value is 2/252 ≈ 0.008. **At 5 v 5, significance therefore requires complete separation of the runs** (computed here, not sourced), so the command extends to 10 runs per side while the verdict is *unknown*. *Slower* means the interval's lower bound exceeds 1.03 for p50 or 1.05 for p95. *Same* means the whole interval lies within ±3 %. Anything else is *unknown*. Below about 3 %, treat a CPU-bound difference as possibly a layout artefact: an environment variable's size moved runtimes by 33 %, and link order flipped -O2 against -O3 by about 8 % ([Mytkowicz et al., ASPLOS 2009](https://sape.inf.usi.ch/publications/asplos09)). A trace has to name the system before such a difference is believed. Every verdict prints **workload covariates** beside the frame numbers: visible chunks, resident vertices, mesh-slab bytes. Within one build those must match across runs, or the run is invalid. Across builds, a difference is reported as a workload change, not hidden. With a 20 s window there are only about 12–40 frames above p99, so p99 and worst-frame values are compared as hitch counts per run.

### Windows noise control within the workspace's rules

Several controls need no administrator rights and no `unsafe` code. Keep the window visible and in the foreground. Since Windows 11, "if a window-owning process becomes fully occluded, minimized, or otherwise invisible", Windows no longer guarantees the timer resolution it asked for ([timeBeginPeriod](https://learn.microsoft.com/en-us/windows/win32/api/timeapi/nf-timeapi-timebeginperiod)). The game already knows its focus and occlusion state from Bevy's window events, so a run that lost either one is marked invalid. Launch with `start /high /affinity <mask>`, as `load-test` already pins its processes. Record the power scheme with `powercfg /getactivescheme` ([powercfg](https://learn.microsoft.com/en-us/windows-hardware/design/device-experiences/powercfg-command-line-options)). Use a fixed window size and an uncapped present mode (`AutoNoVsync`). Wait a fixed idle pause between runs. Run the full suite only when the owner is away, which the project's habits already require for windowed runs.

Opting the process out of EcoQoS is the one strong control left. An explicit `SetProcessInformation(ProcessPowerThrottling)` with `StateMask = 0` forces HighQoS; otherwise "the system will use its own heuristics" ([SetProcessInformation](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-setprocessinformation)). That call is `unsafe` FFI, so under `unsafe_code = "forbid"` it needs a dedicated crate approved by an ADR. Until the owner decides, rely on the foreground window and high priority, and record the conditions. Disabling turbo or SMT, locking GPU clocks and reading CPU temperature all need BIOS, administrator or vendor tools. Record what can be recorded and interleave runs so drift hits both builds.

### Memory: Bevy and wgpu already expose most of it without unsafe

Bevy 0.20.1 ships `MeshAllocatorDiagnosticPlugin`, which reports `mesh_allocator_slabs`, `mesh_allocator_slabs_size` (bytes) and `mesh_allocator_allocations` ([docs.rs MeshAllocator](https://docs.rs/bevy/0.20.1/bevy/render/mesh/allocator/struct.MeshAllocator.html)). It also ships `RenderAssetDiagnosticPlugin<A>` for per-type render-asset counts. Added under the `debug_remote` feature, their values flow into the telemetry JSONL that fly-bench already parses. Slab bytes measure terrain memory directly ("the wall at 32 chunks"), fragmentation included. `Device::generate_allocator_report()` returns `total_allocated_bytes` and `total_reserved_bytes` on both DX12 and Vulkan in wgpu 30.0.2 ([wgpu Device](https://docs.rs/wgpu/30.0.2/wgpu/struct.Device.html), [counters.rs](https://docs.rs/crate/wgpu-types/30.0.0/source/src/counters.rs)). Sample it about once a second, because it walks every live allocation. Per-type buffer and texture bytes come from `get_internal_counters()` once `wgpu/counters` is enabled behind a dev feature. Bevy turns that feature off by default, and Cargo's feature unification would turn it on for Bevy's wgpu too. The OS-level per-process VRAM and budget (DXGI `QueryVideoMemoryInfo`) are used inside wgpu-hal but **not exposed publicly** ([QueryVideoMemoryInfo](https://learn.microsoft.com/en-us/windows/win32/api/dxgi1_4/nf-dxgi1_4-idxgiadapter3-queryvideomemoryinfo)). Getting them means `unsafe` code, hence the same ADR crate, or an external sampler of Windows' "GPU Process Memory" counters through `typeperf` *(counter names and non-admin access unverified)*.

For process RAM, `sysinfo` 0.39.6 is already a workspace dependency. Its `memory()` is the working set and its `virtual_memory()` is `PrivateUsage` on Windows (verified in the local source). Private bytes are the better growth and leak signal, so record both. For allocation counts, a hand-written `#[global_allocator]` needs `unsafe impl GlobalAlloc`, which the workspace forbids. Crates keep that impl on their side. `stats_alloc` 0.1.10 gives cheap counters, but it has not changed since 2022 ([crates.io](https://crates.io/api/v1/crates/stats_alloc)). `dhat` 0.3.3 records allocations per site and has a testing mode with `HeapStats` asserts, but it is slow, "especially slow on Windows" when gathering backtraces ([docs.rs dhat](https://docs.rs/dhat/latest/dhat/)). Use dhat in dedicated headless tests ("meshing one fixture chunk allocates at most N blocks") and a counting allocator behind a feature for separate allocation runs. Never mix either into frame-time runs. That a `static` declared with `#[global_allocator]` from such a crate compiles under `forbid(unsafe_code)` is believed but *unverified*: check it with a build.

## Traces should name the guilty system automatically

Bevy 0.20.1 gives every system run a tracing span named `system`, whose `name` field holds the system's full type path, created with `parent: None` ([function_system.rs](https://docs.rs/crate/bevy_ecs/0.20.1/source/src/system/function_system.rs)). With `bevy/trace_chrome`, `bevy_log` names each Chrome event `system: name="game_client::terrain::meshing::run_meshing"` and writes the file named by `TRACE_CHROME` ([bevy_log lib.rs](https://docs.rs/crate/bevy_log/0.20.1/source/src/lib.rs)). Frames are the `update` spans on the main thread. This path already found `run_meshing` taking about 12 s of a 20 s flight (`reports/Debug tooling.md`). What is missing is automation. The next question, "which of the main world's systems cost 10–16 ms while the GPU needs 3.5 ms?", should take one command, not an afternoon in a viewer.

The proposed command is **`cargo xtask trace-report <trace.json>`**. It streams the JSON array one event at a time, because the existing `json.rs` builds a whole document and traces can reach about 1 GB a minute *(estimate, unverified)*. It splits elements at top-level commas and tolerates a missing closing `]`: `tracing-chrome` writes the bracket only when its `FlushGuard` drops, and Bevy's guard is `pub(crate)`. It keeps a span stack per thread. For each system it reports how many frames it ran in, calls per frame, the p50, p95 and max of its **per-frame sum** (per-call means flatter systems that run twice a frame), and its share of the frame. Systems are tagged client, server or shared by name prefix. The output is a top-N table in Markdown plus a CSV. **`trace-report --compare A.json… B.json…`** borrows the shape of Unity's Profile Analyzer compare view: left and right medians, difference, absolute difference, percent, count delta, sorted by absolute difference ([Unity Profile Analyzer](https://docs.unity3d.com/Packages/com.unity.performance.profile-analyzer@1.4/manual/compare-view.html)). It also lists systems that appeared or disappeared, and flags only shifts beyond the spread between alternated runs. `fly-bench --trace` and `frame-bench --trace` would build with `--features debug_remote,bevy/trace_chrome`, set `TRACE_CHROME` (an environment variable Bevy reads in a dev tool, not a game tunable), capture 10–20 s, and quit through the debug channel so the file is closed.

Two traps shape the method. First, tracing costs roughly a microsecond per active span through `tracing`: one uncontrolled old benchmark measured 1,062 ns for `tracing-tracy` and 205 ns for raw `tracy-client` ([instrument-bench](https://github.com/Imberflur/instrument-bench)), against about 15 ns for a native Tracy zone. A traced build therefore answers "which system", never "did the frame get slower", and **traced runs are only compared with traced runs**. Second, the integrated server runs on a thread named `server` but shares Bevy's process-global compute pools with the client ([task_pool_plugin.rs](https://docs.rs/crate/bevy_app/0.20.1/source/src/task_pool_plugin.rs)). Attribute systems by name, never by thread. Systems shared by both apps (lightyear, transforms) are ambiguous in the `game` binary, so attribution runs that need to separate them use the split `game_server` + `game_client` processes.

Tracy is the second backend, for longer or lower-overhead captures. `tracy-capture` saves a session headlessly, and `tracy-csvexport -u` exports one row per zone event, which feeds the same per-frame binning ([csvexport.cpp](https://raw.githubusercontent.com/wolfpld/tracy/master/csvexport/src/csvexport.cpp)). Under **INV-20** this is only allowed with `tracing-tracy`'s `only-localhost` feature. By default the Tracy client listens on port 8086 on every interface and broadcasts over UDP (`research_notes/Debug tooling/agent_debug_channel.md`, [rust_tracy_client](https://github.com/nagisa/rust_tracy_client)). The capture tool's version must match the client's protocol. The Chrome-JSON path opens no listener at all, which is why it comes first. Perfetto's `trace_processor` could run SQL over the same file, but it treats JSON as a "legacy" best-effort format ([Perfetto FAQ](https://perfetto.dev/docs/faq)), and the bind address of its RPC server on port 9001 is unverified, so it is not part of the gate. WPR, Superluminal and VTune remain the tools for looking *inside* one slow system, not for regression numbers.

## The server's verdict becomes a trend, and the cost model becomes a test

The load test (ADR 0030) is already richer than what the Minecraft community uses. spark reports milliseconds per tick (MSPT) as min, median, p95 and max with green/amber/red colours, and offers `--only-ticks-over` sampling for spikes ([spark docs](https://spark.lucko.me/docs/guides/TPS-and-MSPT), [command usage](https://spark.lucko.me/docs/Command-Usage)). Mossholm's verdict prints p50, p99, p99.9 and max for each tick phase, chunk bytes per link, joins and edits, then PASS or FAIL against p99 ≤ 16 ms at 30 Hz. What it lacks is memory. A PASS that got 30 % worse goes unseen, and the baseline report notes the load test has not been run on the current state at all. `cargo xtask load-test … --record` should append each run's numbers to history, keyed by its plan (bots, threads, seconds, world seed). Runs are compared only with the same plan, using the same history-window rule as the micro gate. Each line records tick p50, p99, p99.9 and max, overall and per phase, with p99/p50 as a spike ratio. It also records chunk bytes per player per second, generation throughput (chunks per second per worker, warm and cold, with queue depth p99, where the ×7 would show before it ever touched tick time), resident chunks and RSS per player, and join p99 and edit counts as proof that the bots really played. Two plans make a ladder: `crowd-100` must PASS at every server-touching roadmap step, and `crowd-1000` is recorded as a trend toward the goal and is expected to fail for now. Raising `MAX_PLAYERS` still requires a load test, per invariant 12.

ADR 0029's rule, "the server's cost follows player activity, never the size of the loaded world", becomes measurable with an **idle-soak plan** (design inference). Bots join, spread out to load chunks, then stand still for 60 s. The plan runs twice, the second time with the server's view distance or bot spread set to roughly double the loaded chunks. **Tick p50 at the larger world must stay within 10 % of the smaller one** (a reasoned threshold), and a regression is a random-tick or sweep pattern creeping in. A headless `nextest` companion catches the same violation deterministically and in CI. It builds a server app with N loaded chunks and one idle player, counts the "chunks or blocks visited per tick" work counters, and asserts that they do not grow with N. Finally, the existing slow-tick log (`slow_tick_ms`, its phases and its largest phase) could dump the span tree of an over-budget tick during a load test, so that a FAIL arrives with its culprit, spark-style *(design idea; implementation not verified)*.

## Recommended design for Mossholm

### Commands

| Command | What it does | Window? | Typical time |
|---|---|---|---|
| `cargo nextest run --workspace` (existing) | Runs the new work-count snapshot tests and the idle-cost counter test; runs in the existing CI | no | seconds |
| `cargo xtask perf gate [--only <glob>] [--record]` | Preflight (no cargo/rustc, low CPU load) → release build of the bench crates → curated ~8 divan cases at `/high` priority → parse medians → compare with `perf/budgets.ron` and the machine's history → one confirmation re-run of flagged benches → PASS/WARN/FAIL; appends to history on a clean tree | no | ≤ 3 min target (design choice) |
| `cargo xtask perf full --label <step>` | Every divan bench, `frame-bench` (4 cases, ABAB against the reference build), the streaming `fly-bench`, `load-test` `crowd-100` and `idle-soak`; Markdown table for the PR | yes, minutes; when the owner is away | ~45–60 min *(estimate)* |
| `cargo xtask perf calibrate` | 10 idle runs of the gate set; writes each bench's spread to history and suggests `tolerance` values | no | ~20 min |
| `cargo xtask perf accept <id> --reason "…"` | Records a deliberate, accepted cost (a new epoch for that metric), like Perfherder's "acknowledged" or git-perf's `bump-epoch` | no | instant |
| `cargo xtask perf report` | Writes `target/perf/index.html` (self-contained, offline, codemap-style: a chart per metric with its budget line, warn band and flagged points; tables "worst vs budget" and "largest 30-day change") and `target/perf/LATEST.md` | no | seconds |
| `cargo xtask perf build-ref <rev>` | Builds a reference `game.exe` for `<rev>` into `target/perf/ref/<sha>/` for A/B runs | no | a build |
| `cargo xtask frame-bench <B.exe> --against <A.exe> --case busy,sky,underground,path --runs 5 [--trace]` | Settled-world ABAB benchmark with run-level statistics and a three-way verdict | yes | ~1 min per run |
| `cargo xtask fly-bench … [--trace]` (existing, extended) | The streaming benchmark: time to settle, chunks meshed per second, hitches; comparability flags | yes | as today |
| `cargo xtask trace-report <t.json> [--compare a… -- b…] [--top 20]` | Per-system per-frame report and diff from Chrome traces (Tracy CSV later) | no | seconds |
| `cargo xtask load-test … --record [--plan crowd-100\|crowd-1000\|idle-soak]` (existing, extended) | Appends the verdict's numbers to history; the idle-soak cost-model check | no | minutes; ask first |
| `cargo xtask perf budgets --check` | Validates `perf/budgets.ron` (ids unique, every source exists); joins `cargo xtask ci` | no | instant |

### File formats

`perf/budgets.ron` is committed and validated, and it replaces the prose budgets and the load test's constant:

```ron
(
    schema: 1,
    metrics: [
        (
            id: "mesh.naive.noisy",
            unit: Ns,
            better: Lower,
            source: Divan(bench: "game_voxel/mesher", case: "naive/noisy"),
            suite: Gate,
            budget: Some(1_000_000),
            warn_fraction: 0.8,
            tolerance: 0.10,
            debt: Some("x2 since P5, cause unknown: ROADMAP Perf item 3"),
            owner: "game_voxel::mesh",
            why: "a typical chunk must mesh well within one worker's frame budget",
        ),
        (
            id: "gen.surface_cold.columns_built",
            unit: Count,
            better: Lower,
            source: Snapshot(test: "game_worldgen::work_counts"),
            suite: Ci,
            budget: None,
            warn_fraction: 1.0,
            tolerance: 0.0,
            debt: None,
            owner: "game_worldgen::trees",
            why: "cold generation must not rebuild neighbouring columns' full terrain",
        ),
        (
            id: "server.tick.p99_us",
            unit: Us,
            better: Lower,
            source: LoadTest(plan: "crowd-100", field: "plateau.total.p99"),
            suite: Full,
            budget: Some(16_000),
            warn_fraction: 0.8,
            tolerance: 0.10,
            debt: None,
            owner: "game_server",
            why: "half the 33.3 ms tick at 100 players (ADR 0029, ADR 0030)",
        ),
    ],
)
```

The `debt` field lets a metric that is *already* over budget (meshing at 1.95 ms, client frame p99 above 20 ms at view distance 32) be tracked without failing every gate. A metric with debt fails only if it gets worse than its recorded value, and the debt line names the roadmap item that pays it off. xtask is std-only and reads RON nowhere today: `families` and `content-report` delegate RON to `game_content` examples. Reading this file therefore needs either a small RON-subset reader in xtask or a JSON budgets file read with the existing `json.rs`. That is an open decision.

`perf/history/<machine>.jsonl` is committed and append-only, one line per run:

```json
{"schema":1,"run":"2026-12-21T10:42:07Z-3f9c","commit":"933bac0…","dirty":false,"branch":"voxel/foundation","suite":"gate","machine":"desk-7f3a","env":{"power_scheme":"Balanced 381b4222-…","busy_cpu_pct":2.1,"priority":"high","affinity":"0xFF00","gpu_driver":"…"},"toolchain":"1.100.0","profile":"bench","metrics":{"mesh.naive.noisy":{"unit":"ns","median":1950000,"p25":1932000,"p75":1981000,"n":100}},"flags":[{"id":"mesh.naive.noisy","kind":"over_budget","confirmed":true}],"accepted":[]}
```

The first line of each file is a machine header: CPU model, logical cores, RAM, OS build, GPU, driver. The file name is a short hash of the CPU, RAM and OS identity, so new hardware starts a new file, as Bencher's "testbed" does ([Bencher thresholds](https://bencher.dev/docs/explanation/thresholds)). A driver or power-plan change is recorded per run, and comparisons across it are flagged. Dirty-tree runs go to `target/perf/scratch.jsonl` and never become a baseline. History stays out of `target/` because `cargo clean` would erase it. Committed lines also survive rebases, which git notes do not without extra configuration *(unverified)*. Parallel branches both append at the end of the file, which conflicts on merge. Git's built-in `merge=union` attribute (`perf/history/*.jsonl merge=union` in `.gitattributes`) keeps both sides ([gitattributes](https://git-scm.com/docs/gitattributes)). That is not covered by the research notes; check it once. At a few hundred bytes per run, years of history stay in the low megabytes.

Every telemetry and benchmark run folder gets a `meta.json` header. It records the build (commit, dirty diff hash, profile, features, `Cargo.lock` hash, binary hash), the graphics stack (backend, adapter, driver, present mode, window size, `client.ron` render settings), the machine (as above, plus affinity, priority and the pre-run CPU load), the workload (seed, worldgen version, content hash, `server.ron` and `world.ron` values, view distance, case and path version, warmup and window lengths), the streaming state at start and end, validity flags (focused, unoccluded, no VSync, settled) and a result schema version. This is MineBench's and Unity's metadata practice ([Unity Performance Testing](https://docs.unity3d.com/Packages/com.unity.test-framework.performance@3.0/manual/index.html)), extended with world and streaming identity.

### Thresholds

| Metric class | Compared against | Warn | Fail |
|---|---|---|---|
| Work counts (tests, CI) | Committed snapshot | — | Any change not reviewed and accepted |
| Divan medians (local gate) | Median of the last 10 accepted runs, same machine | +10 % *and* beyond `Q3 + 3·IQR` of past changes | Confirmed by one re-run above +25 %, or above the absolute budget (or worse than recorded debt) |
| Absolute budgets | `perf/budgets.ron` | ≥ `warn_fraction` × budget | > budget, unless under recorded debt |
| Instruction counts (optional CI) | Merge-base built and run in the same job | +2 % | +10 % |
| Settled frame p50 / p95 | ABAB, ≥ 5 runs per side, bootstrap 95 % CI of the ratio of medians, MWU+KS α 0.01 | CI straddles the band ("unknown", extends to 10 runs) | CI lower bound > 1.03 (p50) or > 1.05 (p95) |
| Hitches (> 33 ms, > 2× median) | Counts per run, across runs | Increase in median count | Significant increase (same test) |
| Memory at a fixed viewpoint (slab bytes, wgpu reserved, private bytes) | Same build: must match; across builds: history | +2 % | +5 % unaccepted |
| Load test `crowd-100` | Budget and same-plan history | p99 +10 % vs window | FAIL verdict, or p99 +20 % confirmed by one re-run |
| Idle-soak (ADR 0029) | Same plan at about 2× loaded chunks | Tick p50 ratio > 1.05 | > 1.10, or idle work counters grow with chunks |

All thresholds are reasoned starting points calibrated by `perf calibrate`. They are not sourced constants. Perfherder's 2 % and 0.25 % floors come from a dedicated machine pool that a single desktop does not have.

### What runs when

| When | What | Who triggers it |
|---|---|---|
| Every push (existing CI) | Work-count snapshots, the idle-cost counter test; benches already compile through `clippy --all-targets` | automatic |
| Every commit touching `game_voxel`, `game_worldgen`, light, meshing or streaming | `cargo xtask perf gate` | the developer or agent, before push (optionally as a git pre-push hook, the owner's choice) |
| Every roadmap step's definition of done | `cargo xtask perf full --label <step>` with the per-feature checklist, numbers pasted into the PR | the developer, machine otherwise idle |
| Weekly, or at each ROADMAP update | 10-minute triage of `perf report` over 30/60 days for creep below the per-run thresholds (Mozilla's zoom-out, rustc-perf's weekly triage) | the owner |
| Optional, with explicit approval | Instruction-count job on `ubuntu-latest` (CodSpeed or gungraun), merge-base vs head | CI |

### Per-content-feature measurement checklist

Each world or content feature runs `perf full` before and after on fixed seeds and a fixed set of chunk positions that includes the feature's worst case. Budgets for any new metric land in `perf/budgets.ron` in the same PR, with their `why`.

| Measure | Water | Trees | Biomes | Caves |
|---|---|---|---|---|
| Generation warm/cold ms (median, p95, worst chunk) and work counts | Ocean and lake chunks; columns built per cold chunk | Forest-edge cold chunk, multi-column tree; **columns built per cold chunk** | Biome-boundary chunk where blending costs most | Dense spaghetti, big cavity, speleothem field |
| Content counts (non-air blocks, palette entries, emitters, updates queued at load) | Water blocks, flowing cells queued | Leaf and log counts | Palette size at boundaries | Crystal emitters, hidden cells |
| Meshing ms and quads/vertices per chunk, by opaque, cutout and translucent | Translucent surface faces, sorted draws per water chunk | Cutout leaves vertex share | Tint variety (no extra batches) | **Hidden cave-wall vertices** |
| Light per arriving chunk, main thread or not | Underwater attenuation | Sky capped under canopy (0.71 ms today) | — | Crystal and torch-dense chunks (3.4 ms for 100 torches, 18.8 ms all lamps today) |
| Resident vertices, slab bytes and wgpu reserved bytes at view distance 16 and 32 | Surface view | Forest view | Boundary flight | Underground case (cave culling: 32 visible chunks today) |
| Compressed bytes per chunk, bandwidth per player | Lake chunk | Forest chunk | — | Cave chunk |
| Server tick, only for runtime behaviour | Flow events per tick per active player through the budgeted queue; idle-soak unchanged | Growth caught up on observation, never ticked | — | — |
| Hostile worst case, bounded and recorded | Maximal flowing-water chunk | Maximal canopy | — | All-emitter chunk |

The checklist belongs in the `performance-profiling` skill and as one line in AGENTS.md's definition of done. `perf full` prints exactly these rows as a Markdown table, so complying costs one command.

### Staged implementation plan

| Stage | Content | Size | Catches |
|---|---|---|---|
| 0 | `perf/budgets.ron` with today's prose budgets and the debts; `MeshAllocatorDiagnosticPlugin` and private bytes in telemetry; today's baseline numbers entered as the first history lines | 1 small PR | Nothing new automatically; makes budgets data |
| 1 | Work counters and snapshot tests in `game_worldgen` and `game_voxel` (and codec bytes) | 1 PR per crate | The ×7 class, in existing CI, on day one |
| 2 | `perf gate`, `perf calibrate`, `perf accept`, the machine fingerprint, preflight, the history writer (`json.rs` reads only: add a small writer), the divan text parser | 1–2 PRs | The ×2 class, locally, per commit |
| 3 | `frame-bench` (frozen world cache, quiescence, cases, `meta.json`, ABAB, bootstrap/MWU/KS, covariates); fly-bench reframed as the streaming benchmark | 2 PRs | Frame regressions per roadmap step |
| 4 | `trace-report` and `--compare`, `--trace` on both benches | 1 PR | Names the systems behind the 10–16 ms frames (ROADMAP Perf item 2) |
| 5 | `load-test --record`, the `idle-soak` plan, the idle-cost counter test; later the slow-tick span dump | 1–2 PRs | Server trend; the ADR 0029 rule as a gate |
| 6 | `perf report` HTML and LATEST.md, `perf full`, checklist in the skill and AGENTS.md | 1 PR | Slow creep, by weekly triage |
| 7 | Owner-gated options: CI instruction counts; a Tracy backend with `only-localhost`; an allocation-count feature; an ADR crate for EcoQoS and DXGI VRAM | separate | Finer signals |

Stages 1 and 2 should come before the Perf roadmap items that fix the meshing and generation regressions. Then each fix lands with the gate that keeps it fixed, which is the skill's existing "lock in the gain" rule.

### Open decisions for the owner

| Decision | Options | Recommendation |
|---|---|---|
| CI instruction counts | (a) none; (b) CodSpeed Hobby: free, private OK, 3-month history, third-party app access to a repo with licensed assets; (c) gungraun self-owned, merge-base in the same job, Linux-only harness to maintain | Start with (a) plus the count tests. Choose (c) if a CI signal is wanted without third-party access. Either way it needs an explicit request to edit `.github/workflows/` |
| An `unsafe` FFI crate (EcoQoS opt-out, DXGI VRAM budget and usage) | An ADR-approved dedicated crate, or external means (priority and affinity at launch, `typeperf` counters) | Defer. Record conditions first and revisit if run-to-run spread stays above about 3 % after calibration |
| Budget values | Client frame p99 at view distance 32 vs 16; VRAM ceiling for terrain at view distance 32 (a 4 GB card?); bandwidth per player (still "to be set"); idle-soak ratio | Owner sets them; the gate enforces them |
| Budget file format | RON with a small std-only reader in xtask, or JSON read by the existing `json.rs` | RON, for consistency with every other config, if the reader stays small |
| Bench harness | Keep divan and parse its text, or move the gated benches to criterion for named baselines and JSON estimates | Keep divan until 0.2's JSON output |
| History location | Committed `perf/history/*.jsonl` with `merge=union`, or local-only | Committed: reviewable and durable |
| Gate trigger | Manual, git pre-push hook, or the Claude Code Stop hook | Pre-push or manual; the Stop hook would slow every turn |
| Allocation counting dependency | `stats_alloc` (unchanged since 2022), dhat in tests, Tracy's `ProfiledAllocator` | dhat in headless tests first |

## Conclusion

Mossholm's regressions were a measurement-economics problem. Every check that existed cost the developer effort each time, so none ran. The design above makes the cheapest signals automatic and puts the expensive ones on a schedule. Deterministic work counts are the most underrated piece. They are free in the existing CI, immune to Windows noise, and they describe *why* something got slower (nine columns instead of one), which a timing never does. The wall-time gate then only has to catch what counts cannot see, and a ×2 is easy to see.

The deeper shift is treating performance like the protocol and the snapshots: as reviewed data with an owner. Budgets live in a validated file. A regression is either fixed, or accepted with a written reason that leaves a mark in history. The server's founding promise, cost that follows activity, becomes a test that fails. Applied that way, the next tree-sized feature can no longer cost a factor of seven unnoticed. It has to show its numbers in the PR that adds it.
