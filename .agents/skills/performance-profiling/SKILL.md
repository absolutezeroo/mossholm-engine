---
name: performance-profiling
description: Use when facing a slowdown, stutter, FPS drop, long server tick, or too much memory or bandwidth, before or after an optimization, or to add a benchmark. Covers time budgets, the profiling profile, tracing spans, Tracy and puffin, flamegraphs, allocations, divan/criterion before/after, server metrics, voxel pitfalls.
---

# Measuring and optimizing performance

Golden rule: **no optimization without a measurement before and after**, with the numbers in the commit message. One change at a time.

## 1. Budgets

The budgets are data: **`perf/budgets.json`** (validated by `cargo xtask perf budgets --check`, part of `cargo xtask ci`) holds every measured quantity with its source (a divan bench case, or a `fly-bench`/`load-test` metric), its absolute budget, the debt already accepted over it, and why (`reports/Performance regression tooling.md`). Change a budget there, never in prose. The main ones:

| Target | Budget | Why |
|---|---|---|
| Server tick at 30 Hz | 33.3 ms at most; **p99 < 16 ms** under the target load | headroom for spikes, chunk GC and persistence |
| Client frame at 60 FPS | 16.6 ms; p99 < 20 ms (debt at view distance 32) | smoothness |
| Meshing a typical 32³ chunk (release) | < 1 ms (accepted debts: `perf/budgets.json`) | smooth streaming |
| Terrain meshes in video memory at view distance 32 | < 1.5 GB | the owner targets 4 GB graphics cards (2026-12-21) |
| Bandwidth per client | no fixed number yet: `cargo xtask load-test` measures it, and `--record` fails when it rises by more than a quarter | hosting cost, low-bandwidth players |

A new measured quantity (a new bench, a new content feature's worst case) gets its entry in the same change. Telemetry carries the GPU mesh slabs (`mesh_allocator_slabs_size`, bytes) with `debug_remote`, printed by `cargo xtask fly-bench`.

## 2. Building to measure

- **Never measure in debug.** The dev profile compiles our code with little optimization (`opt-level = 1`; only dependencies, `game_voxel` and `game_worldgen` are at `opt-level = 3`).
- Dedicated profile, already defined in the root `Cargo.toml`: `--profile profiling` (release + symbols).
  ```sh
  cargo build -p game_server --profile profiling
  ```
- Disable `--features dev` (dynamic linking) for client measurements.

## 3. Tools (from simplest to finest)

0. **The game's own profiler** (`game_profiler`, ADR 0077), first for anything about the client or the server of a single player game: `cargo xtask fly-bench ... --capture` or F3+P, then `cargo xtask profile`, and `--compare before.txt after.txt` for a before/after (skill `debug-running-game`). It tells waiting from working and what was made for nothing, in the ordinary build. A new piece of work gets a `static WORK: Measure = Measure::new("area.what")` and a `let _scope = WORK.scope();`; a pool of threads a `Pool`; an item that goes from thread to thread a `Journey`.
1. **`tracing` spans** on suspicious areas:
   ```rust
   let _span = tracing::info_span!("mesh_chunk", ?chunk_pos).entered();
   ```
   Bevy already instruments its systems. It exposes spans to Tracy through a feature (`trace_tracy` according to the survey, not verified for 0.20: check the Bevy 0.20 feature list).
2. **Tracy**: frame or tick capture, per-system durations, zones, allocations. It is the base tool for Bevy.
3. **puffin**: in-app profiler, viewable in an egui UI. Handy in game.
4. **`cargo flamegraph`** or **`perf`** (Linux): CPU overview over a scenario. On Windows: Superluminal or the Visual Studio profiler.
5. **Allocations**: dhat (`dhat` crate, in a profiling build) or heaptrack (Linux).
6. **Bevy diagnostics**: `FrameTimeDiagnosticsPlugin` on the client. On the server: `ServerMetrics` and the tick histograms, written to `metrics_file` (`server.ron`).

These tools and their feature names were not verified by the survey for Bevy 0.20: check the docs before adding a feature to `Cargo.toml`.

## 4. Procedure

1. **Reproduce**: a deterministic, replayable scenario. Server side: N bots that walk, build and run commands, `cargo xtask load-test` (skill `testing-strategy`). Client side: scripted camera path on a fixed seed.
2. **Measure the baseline**: p50, p99 and maximum over at least 30 s, with the machine and build noted.
3. **Locate** with Tracy or a flamegraph: which system, which function, which allocations?
4. **Form a hypothesis** and change **only one** thing.
5. **Re-measure** under the same conditions. Keep the change only if the gain exceeds the noise (repeat the measurement 3 times).
6. **Lock in the gain**: add or extend a bench (section 5) to prevent regressions. Put the before/after numbers in the commit message.

### The gate (`cargo xtask perf gate`)

- **When**: by hand (the owner's choice, 2026-12-21), after any change to `game_voxel`, `game_worldgen`, light, meshing or streaming, before committing; also before and after an optimisation. About 2 minutes; the machine idle (it refuses to start while a compiler runs: `--force` only if you know why), the window of a game closed (a game in the background, Roblox included, moves the numbers by 10 to 30 %).
- **What it does**: builds the benches, runs the `gate` entries of `perf/budgets.json` at high priority, judges each median against its budget (warn past `warn_fraction`, fail past the budget or past its accepted `debt`) and against the median of this machine's last 10 runs (warn past `tolerance`, default +10 %, fail past 2.5 tolerances, both only beyond the history's own spread: Q3 + 3 IQR of its run-to-run changes), measures a failing case once more (still failing: fail; else `noisy`), prints the table and appends the run to `perf/history/<machine id>.jsonl` (committed; merged by union) when the measured crates and `Cargo.lock` are committed (`--record` forces it, marked dirty). `--only TEXT` runs the budgets whose id contains it.
- **A failure** is a regression to fix, or a cost meant to stay: `cargo xtask perf accept <id> --reason "..."` writes the reason in the history and starts the comparison from the next run; raise the budget's `debt` (or its `budget`) in `perf/budgets.json` in the same commit, with its `why`.
- **Trends**: `cargo xtask perf report` writes `target/perf/index.html` (one offline page: each gate quantity of each machine's history against its budget and debt, each load test plan's tick, send and memory, then the quantities nearest their budget and the largest changes from their baseline) and `target/perf/LATEST.md` (the same tables, for a PR). Look at it weekly, and before and after a roadmap step.
- **Load tests over time**: `cargo xtask load-test ... --record` appends a `load` line (keyed by its plan: bots, threads, seconds, warm-up, seeds, the scenario's key, pinning) and compares its tick, send, memory in RAM and bytes per player with the median of the plan's last runs whose bots kept up: with three of them or more, a rise of more than a quarter, and beyond what the runs vary by themselves, fails; a run whose bots fell behind (`SATURATED`) is recorded but never a baseline.
- **New machine**: `cargo xtask perf calibrate` (10 recorded runs, about 15 minutes, idle) prints each case's spread and the tolerance it suggests; a tolerance under the suggestion makes the gate cry wolf.
- **Work counts** do not need the gate: `game_worldgen`'s `generation_work_is_pinned` and `game_voxel`'s `mesh_sizes_are_pinned` run with the tests and fail on any change of work (update their tables only for an intended change, with its reason).
- **Per content feature** (water, a new tree, a biome, a cave kind), before and after on fixed seeds and the feature's worst chunk: generation warm and cold and its work counts, meshing time and quads by bucket, light on arrival, video memory at view distance 16 and 32 (`mesh_allocator_slabs_size`), compressed bytes per chunk, the server's tick per active player; new quantities get their budget entry (`reports/Performance regression tooling.md`, checklist).

## 5. Benchmarks

- In the pure crates (`game_voxel`, `game_worldgen`) and `game_persistence`: `benches/<name>.rs` with divan, a dev-dependency.
- Examples to have: meshing (typical terrain, full chunk, worst-case checkerboard), palette `set` and `get`, chunk serialization and compression, state message encoding.
- Run:
  ```sh
  cargo bench -p game_voxel
  cargo bench -p game_voxel -- mesh        # filter
  ```
- Benches are noisy on shared CI: compare locally, on the same machine.

## 6. Known leads (voxel + Bevy)

- **Remesh bursts**: one edit remeshes up to 8 chunks. `MeshQueue` deduplicates and caps the jobs in flight, `MeshingSettings` budgets the uploads: keep it so. Discard stale results.
- **Materials**: one material or handle per chunk breaks batching. One shared terrain material per bucket (skill `voxel-shading`).
- **ECS changes**: Bevy 0.20 brings per-column change ticks (`#[component(summary_tick)]`), useful to skip unchanged chunks. There is also `despawn_all` for mass despawns.
- **Allocations** in inner loops (meshing, serialization): reuse buffers. The `Allocator` trait stabilized in Rust 1.100 allows arenas for `Vec`/`Box`.
- **Server**: serialize and compress each chunk once per revision, not once per client. World generation and its compression outside the tick; a changed chunk is encoded when first needed, `MAX_ENCODES_PER_TICK` at most.
- **Bandwidth**: visibility (AOI) and priority accumulator. Position quantization.
- **Culling**: per-direction quads make it possible to discard faces turned away from the camera. Bevy's occlusion culling is experimental: measure before enabling it.

## Pitfalls

- Measuring in debug, or with `--features dev`.
- Drawing conclusions from a single measurement, or from the mean instead of the p99.
- Optimizing blindly without a profile: you rarely optimize the real bottleneck.
- Micro-optimizing a function that accounts for 1 % of the tick.
- Introducing `unsafe` to gain speed: forbidden (INV-04). It would require an ADR and a dedicated crate.
- Adding a cache without per-revision invalidation: visual bugs or desynchronizations.
