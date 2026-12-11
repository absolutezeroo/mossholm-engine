# Latency budget of "look up on disk, else generate" at view distance 32 (S4b-5), December 2026

Scope: where the time goes when every chunk the streams want is first looked up in `world.sqlite` and generated only on
a miss; whether a miss round trip noticeably slows the radius-32 fill compared with generation alone; levers that hide
it; a bench plan for this repo. Facts already established in `reports/Chunk loads and server shutdown.md`,
`research_notes/Chunk loads and server shutdown/rust_load_queue.md` and
`research_notes/Chunk persistence S4b/sqlite_chunk_throughput.md` (one OS thread per sqlx connection, dedicated reader
connections, deferred `BEGIN` snapshot, async-channel MPMC queue, discard-late cancellation, B-tree depth ~3, cached
lookup "~10–30 µs", "load is the existence check") are referenced, not repeated.

Method: repo code read on branch `voxel/foundation` (2026-12-11); sqlx-sqlite 0.9.1 read in the local cargo registry
(`~/.cargo/registry/src/index.crates.io-*/sqlx-sqlite-0.9.1/src/connection/worker.rs`, same file on
[docs.rs](https://docs.rs/crate/sqlx-sqlite/0.9.1/source/src/connection/worker.rs)); web sources for generation and
context-switch numbers. Nothing built or run. Tags: **[primary]** source code / official doc / project's own
benchmark; **[secondary]**; **[inference]**; **[unverified]**. Numbers carry their hardware when the source gives it.

Repository numbers used throughout [primary, repo]:

| Item | Value | Where |
|---|---|---|
| Tick | 30 Hz, `TICK_DURATION` 33.3 ms, one `app.update()` per tick | `game_sim` `TICK_HZ`; `game_server` AGENTS.md (shutdown/run loop) |
| Generation starts per tick | `DEFAULT_GENERATION_TASKS_PER_TICK = 64` (≈ 1,920/s), ceiling 256 | `crates/game_server/src/world/generation.rs:56` |
| Generation in flight | `DEFAULT_GENERATION_MAX_TASKS = 128`, ceiling 1,024 | `generation.rs:64` |
| Results integrated per tick | `DEFAULT_GENERATION_RESULTS_PER_TICK = 128` | `generation.rs:69` |
| Generation threads | `(cores / 4).clamp(1, 32)` (4 on a 16-thread machine) | `generation.rs:94` |
| Measured task cost | "A task takes 0.1 to 0.5 ms in a release build (measured with `cargo run --release -p game`, on 4 threads)"; "16 made the per-tick cap the bottleneck (480 chunks/s, a fresh 1,773-chunk cylinder in about 4 s)" | doc comment `generation.rs:51-55` |
| Frame order | `collect_generated` before `stream_chunks`, `spawn_generation` after (both `Update`); DB replies drained in `First` (`drain_replies`) | `generation.rs:281-290`, `world/database.rs:251` |
| Integrated streaming | window `INTEGRATED_WINDOW = 128`, 1 MiB/tick, burst 8 MiB | `config/settings.rs:258-260` |
| Cylinder at R = 32, H = 4 | 28,881 chunks | `research_notes/Rendering performance/view_distance_scaling.md` |
| zstd level 1 per chunk | 13 µs compress, 6.4 µs decompress, 8,344 B → 430 B mean | `research_notes/Chunk persistence S4b/zstd_dictionaries.md` (repo bench) |
| Loads today (S4b-3) | one key per request, `read_connections` default 2 (1–8), each reader serial: `BEGIN` → blob `fetch_optional` → journal `fetch_all` → `COMMIT`, reply on a shared bounded channel | `crates/game_persistence/src/writer/load.rs` |
| Fill measured (given by the caller) | integrated single player, radius 32, release: 14.1 s | caller's fly tests |
| Worldgen benches | `crates/game_worldgen/benches/generate.rs` (divan: `surface`, `surface_cold`, `uniform`, `bedrock`), `chunk_codec.rs` (lz4 / zstd 1 / zstd 3 ratio + timings) | repo; **no recorded results in the repo** |

---

## 1. Per-chunk generation cost: published numbers, pool throughput, this repo

### Takeaway
No published number exists for a Rust noise-based 32³ generator; the closest references put raw SIMD 3D noise for 32,768
points at ~0.07–0.13 ms (FastNoise2, AVX2) and a complete Minecraft column (16×384×16, all generation steps, Terralith
datapack) at ~35–80 ms per chunk per thread. This repo's own measurement (0.1–0.5 ms per task in release, generation +
encode) is at the cheap end, so **at radius 32 the fill is bounded by the per-tick start cap (64/tick ≈ 1,920/s ≈ 15 s
for 28,881 chunks), not by generation CPU** (64 tasks × 0.1–0.5 ms ≈ 6–32 ms of work per 33 ms tick spread over 4
threads, i.e. 5–24 % busy).

### Cited Findings
- FastNoise2 README benchmark (Intel 7820X @ 4.9 GHz, Win10, clang-cl, AVX2): 3D Perlin 261.1 Mpoints/s, Simplex 268.4,
  Value 494.5, Cellular 52.4; FastNoise Lite Perlin 47.9, Simplex 36.8 Mpoints/s. Derived: 32³ = 32,768 points →
  ~125 µs (FN2 Perlin), ~66 µs (FN2 Value), ~0.7–0.9 ms (FastNoise Lite) per full-resolution 32³ grid; the page does not
  say single- or multi-threaded. — [FastNoise2 README](https://github.com/Auburn/FastNoise2) [primary; derivation is mine]
- C2ME project benchmarks for Minecraft 26.2 with Terratonic + Terralith (Aug 14, 2026; Xeon Platinum 8558P limited to
  3.2 GHz, Debian 13, Java 26; Chunky pregeneration): 3,072-block radius, 1 thread: C2ME 29.06 chunks/s, Paper 12.82,
  vanilla 13.22; 2 threads: 57.25 / 25.77 / 21.57; 6,144-block radius, 4 threads: C2ME 110.41, Paper 49.28, vanilla
  29.35. — [C2ME on Modrinth](https://modrinth.com/mod/c2me-fabric) [primary-ish: project's own benchmark, read via search
  summary; the 1–16-thread and 96-thread rows were cut off and are not used]
- Older C2ME table (1.21.10 + Terralith, Nov 2025): 80 threads, C2ME ~460 chunks/s, Paper ~81, vanilla ~14.6. —
  [C2ME on CurseForge](https://www.curseforge.com/minecraft/mc-mods/c2me-fabric) [secondary, search snippet only]
- Search summaries of forum posts: a Godot developer's full chunk pipeline (caves, ores, trees) "around 50ms" per chunk,
  noise about half of it; an unoptimised Unity 3D-Perlin 32³ chunk ~0.4 s. — [Godot forum, FastNoise2 in godot](https://forum.godotengine.org/t/fastnoise2-in-godot/132309), [Unity discussions](https://discussions.unity.com/t/gpu-gems-3-procedural-terrain-in-unity-a-naive-exploration/545964?page=2) [secondary, anecdotal; not re-read in full]
- This repo: "A task takes 0.1 to 0.5 ms in a release build (measured with `cargo run --release -p game`, on 4
  threads)"; with 16 starts per tick "the per-tick cap [was] the bottleneck (480 chunks/s ...)". The task is
  `generate_chunk` + `chunk_data` (encode + zstd). — [generation.rs:51-55, 139-151](../../crates/game_server/src/world/generation.rs) [primary, repo]
- The repo's earlier worldgen note found "no authoritative ms-per-chunk figure for a Rust 32³ generator" and set a
  hypothetical budget of 1–5 ms per non-uniform chunk. — [worldgen.md §6](../Network%20server%20and%20procedural%20generation/worldgen.md) [primary, repo; the budget itself was an inference]
- Luanti generates in 80³ mapchunks on dedicated emerge threads ("The engine runs the map generator on separate
  threads"). — [Luanti lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md) [primary]

### Inferences
- **Minecraft per-chunk cost, normalised** [inference]: vanilla 1 thread ≈ 13 chunks/s ⇒ ~75 ms per 16×384×16 column
  (= 98,304 blocks, 3× a 32³ chunk) with a heavy datapack, all steps (noise, surface, carvers, features, light). C2ME
  ≈ 35 ms. Per 32³-equivalent volume that is ~12–25 ms, i.e. **25–250× our 0.1–0.5 ms**. Our generator has no
  features/structures/light yet and has column early-exits (uniform chunks), so future content will raise the task
  cost; the latency analysis below must be redone if a task reaches ~5–10 ms.
- **Pool throughput today** [inference from the repo numbers]: 4 threads × (1 / 0.1–0.5 ms) = 8,000–40,000 chunks/s of
  CPU capacity ≫ the 1,920/s start cap. The 14.1 s fill matches the start cap (28,881 / 1,920 ≈ 15.0 s; the spawn area
  pre-generated at startup and the exact "filled" criterion explain the ~6 % gap) [inference: which chunks the 14.1 s
  covers must be read from the run that produced it]. The window (128 per ack round trip ≈ 3,840/s) and byte budget
  (1 MiB/tick at ~430 B per zstd chunk) are above it.
- **Consequence for S4b-5**: because generation itself is not the bottleneck, any added per-chunk *latency* that keeps
  the same *rate* costs almost nothing; anything that lowers the rate (a lookup window smaller than the start cap, a
  per-tick lookup cap below 64, loads stealing generation slots) costs fill time proportionally (§3).

### Gaps
- `crates/game_worldgen/benches/generate.rs` exists but no recorded result was found in the repo (no ADR or doc comment
  quotes `surface`/`surface_cold`/`uniform` timings). The bench plan (§5) asks for them.
- No published 32³ generation figure for Veloren, Vintage Story, Hytale or any Bevy voxel project was found; Leaf's
  Chunky benchmark page is behind a Cloudflare Access login ([leaf-website.pages.dev](https://leaf-website.pages.dev/docs/benchmark/chunk-generation)), and the Voxel Tools performance page returned HTTP 429.
- The mix of uniform vs paletted chunks in the R = 32 cylinder (uniform air/stone chunks are much cheaper) is not
  measured; the 0.1–0.5 ms range presumably spans it.

---

## 2. sqlx 0.9.1 SQLite round trip for one load: channel hops, statement costs, hit vs miss

### Takeaway
One load as written in `load.rs` costs **about 11 cross-thread hand-offs** (tick → `world-db` runtime → reader's sqlx
worker and back, several times), because `BEGIN` and `COMMIT` are *rendezvous* commands in which the worker thread
blocks until the async side acknowledges. With ~1–5 µs per hand-off (Linux measurements; Windows unmeasured) plus a few
µs of SQLite work on cached pages, **a warm miss or hit should take tens of µs, ~0.1 ms at worst** — two to three orders
of magnitude under one 33 ms tick. What the tick sees is not that: results are drained once per tick, so the observed
latency of every load is **≈ one tick**, whatever the database speed, as long as the database answers within that tick.

### Cited Findings
- Worker loop: each connection's thread runs `for (cmd, span) in command_rx` over a `flume::bounded` channel (blocking
  receive); `execute` sends `Command::Execute` with `send_async` and returns a **per-query** `flume::bounded(chan_size)`
  row receiver; the worker pushes rows with blocking `tx.send(res)`; with `limit: Some(n)` it drops the iterator (resets
  the statement) after the n-th row. — [worker.rs l.116, 151-214, 399-424](https://docs.rs/crate/sqlx-sqlite/0.9.1/source/src/connection/worker.rs) [primary, read in registry]
- `begin`/`commit`/`rollback` use `oneshot_cmd_with_ack`: `send_async` the command, then `rx.recv().await`, where the
  rendezvous receiver awaits the value **and then sends an ack**; on the worker side `Command::Begin`/`Commit` run
  `conn.handle.exec("BEGIN"/"COMMIT")` and reply with `tx.blocking_send(res)`, implemented as
  `futures_executor::block_on(self.send(value))`, which "completes only after the receiver receives the value" (the
  worker thread is parked until the async side acks). — [worker.rs l.215-299, 426-434, 490-502, 572-608](https://docs.rs/crate/sqlx-sqlite/0.9.1/source/src/connection/worker.rs) [primary]
- Plain one-shot commands (`ping`, `prepare`) use a `futures_channel::oneshot` without ack. — [worker.rs l.476-488](https://docs.rs/crate/sqlx-sqlite/0.9.1/source/src/connection/worker.rs) [primary]
- `load_with` in this repo: `connection.begin()` → `SELECT format, codec, dict_id, revision, CASE WHEN length(data) <= ?2
  THEN data END FROM chunk WHERE key = ?1` with `fetch_optional` → `SELECT revision, local, block FROM chunk_edits WHERE
  chunk = ?1 ORDER BY seq LIMIT ?2` with `fetch_all` → `tx.commit()`; both selects have bound arguments, hence are
  statement-cached. Readers serve one key at a time; the reply goes on a shared `async_channel::bounded` that the tick
  drains with `try_recv`. — [load.rs l.138-187](../../crates/game_persistence/src/writer/load.rs) [primary, repo]
- Linux thread context switch (Intel i7-4771 Haswell, pipe and condition-variable ping-pong): ~1.2–1.5 µs pinned to one
  core, ~2.2 µs unpinned; a low-end Xeon 50–75 % slower; indirect (cache) costs not measured. — [Bendersky 2018](https://eli.thegreenplace.net/2018/measuring-context-switching-and-memory-overheads-for-linux-threads/) [secondary, measured]
- Futex switches ~1.85 µs across cores, ~1.32 µs on one core. — [C11Tester technical report, arXiv 2102.07901](https://arxiv.org/pdf/2102.07901) [secondary, read via search summary only]
- Each WAL read transaction takes an end mark; "read performance deteriorates as the WAL file grows in size". —
  [SQLite WAL](https://sqlite.org/wal.html) [primary]

### Inferences
- **Hop count per load** [inference from the code above]:

  | Step | Hand-offs | Notes |
  |---|---|---|
  | tick `try_send(key)` → reader task wakes on the `world-db` runtime | 1 | async-channel waker unparks the current-thread runtime if it is idle |
  | `BEGIN`: command → worker; value → runtime; ack → worker | 3 | worker parked inside `block_on` until the ack; `BEGIN` is `sqlite3_exec` text, not a cached statement |
  | blob `fetch_optional`: command → worker; row (or end of results) → runtime | 2 | a miss yields no row: the runtime waits for the result summary / channel close |
  | journal `fetch_all`: command → worker; rows + close → runtime | 2 | usually zero rows |
  | `COMMIT`: same rendezvous as `BEGIN` | 3 | read-only: just ends the read transaction |
  | reply on the shared results channel | 0 | nobody is woken: the tick polls it at its next drain |
  | **Total** | **~11** | the worker thread blocks during each rendezvous, so it cannot overlap anything else on that connection |

- **Warm latency estimate** [inference]: 11 × ~1.5–5 µs (switch plus wake-up of a parked thread; idle cores in deep
  C-states can add tens of µs per wake [unverified]) + SQLite CPU (2 × B-tree descent of depth ~3 on cached pages, ~1–3
  µs each [unverified]; `BEGIN`/`COMMIT` parse + WAL end-mark acquisition, a few µs) ≈ **20–100 µs per load, hit or
  miss**. A hit adds copying ~430 B (mean) to 16 KiB (worst `MAX_COMPRESSED_CHUNK_LEN` bound) into a `Vec<u8>`: < 1 µs to
  a few µs. Miss ≈ hit, because a miss descends to the same leaf (throughput note §4). This replaces the throughput
  note's "~10–30 µs" with a slightly higher, hop-dominated range now that the code uses an explicit transaction (4
  commands instead of 1).
- **Per-reader capacity** [inference]: readers are serial, so one reader serves ~10,000–50,000 warm loads/s; 2 readers
  answer a tick's 64 loads in ~0.6–3.2 ms, 128 loads in ~1.3–6.4 ms. Both fit well inside 33 ms.
- **Writer interference** [inference]: the writer shares the `world-db` *runtime thread* but not the readers' *worker
  threads*. A `CommitTick` with checkpoints, an fsync (`FULL`) or a `wal_checkpoint(PASSIVE)` blocks only the writer's
  worker; the runtime thread only moves commands, so loads keep flowing. The second-order effects are a growing WAL
  (slower reads, per sqlite.org) and CPU contention on small machines (writer worker + 2 readers + 4 generation threads
  + Bevy's compute pool + in `game` the client).
- **Cold storage** [inference, generic device figures, unverified]: a page miss in both SQLite's cache and the OS cache
  costs one random 4 KiB read: ~50–150 µs on NVMe/SATA SSD, 5–10 ms on HDD. A saved R = 32 cylinder is ~28,881 × ~0.5
  KB ≈ 15 MB plus slack and overflow pages: small enough to stay in the OS cache after it is written, so "cold" mostly
  means "first start after a reboot". On HDD, 2 serial readers ≈ 200–400 cold loads/s, i.e. **below the 1,920/s
  generation rate**: an HDD-hosted saved world would fill slower than a new one (~70–140 s at R = 32) unless batching
  (throughput note §3) or more readers raise queue depth.
- **Is the sqlx path worth optimising for latency?** [inference] No: even a 10× pessimistic 1 ms per load is 3 % of a
  tick, and the tick-drain quantum (§3) dominates. Batching keys (`json_each`) or a single `UNION ALL` statement would
  remove hops but cannot remove the tick quantum; they matter only for cold HDD throughput.

### Gaps
- No published measurement of sqlx 0.9.x SQLite per-command latency, nor of tokio current-thread wake-from-park
  latency, was found; the hop figures are generic Linux context-switch measurements.
- No Windows 11 thread wake / context-switch measurement was found in this session; the dev machine is Windows, so the
  micro-bench (§5, A1) must produce the number.
- SQLite's per-statement CPU for a cached 3-level rowid lookup was not found as a published figure (only inferred).

---

## 3. Pipelining: is the added latency ≈ one tick regardless of DB speed, and does it slow the fill?

### Takeaway
Yes. With lookups sent in tick *n* and drained once per tick, **every lookup costs one tick (33 ms) of latency whether
the database takes 30 µs or 30 ms**, and lookup-then-generate becomes a three-tick path (send lookup → start generation
→ integrate) instead of today's two-tick path. That delays each individual chunk by ~33 ms but **does not slow the
radius-32 fill** if the lookup stage sustains the generation rate: by Little's law the lookup window must hold at least
one tick of generation starts (≥ 64 in flight, 128 to absorb loads that slip a tick). The fill then grows by about one
tick once (~33–67 ms on ~14–15 s, ≈ 0.2–0.5 %). A window smaller than the start cap divides the fill rate: W = 16 would
cap the pipeline at 480 chunks/s, a ~60 s fill.

### Cited Findings
- `spawn_generation` runs after `stream_chunks`, `collect_generated` before it; both in `Update`; the writer's replies
  are drained in `First`. A generation task started in tick *n* is integrated at the earliest in tick *n + 1*. —
  [generation.rs l.281-290](../../crates/game_server/src/world/generation.rs), [world/database.rs l.251](../../crates/game_server/src/world/database.rs) [primary, repo]
- The S4b-3 load lane answers on a shared bounded channel polled with `try_recv`; the tick never waits (INV-09). —
  [load.rs l.74-82](../../crates/game_persistence/src/writer/load.rs), [docs/INVARIANTS.md INV-09](../../docs/INVARIANTS.md) [primary, repo]
- The S4b plan already caps the window: "keeps at most W loads in flight (`chunk_loads_in_flight`)" with
  `chunk_loads_per_tick` and `chunk_load_results_per_tick`, and "load and generation need separate caps" (Pumpkin's
  dispatch `break` lets a full generation cap block disk loads). — [reports/Chunk loads and server shutdown.md](../../reports/Chunk%20loads%20and%20server%20shutdown.md) [primary, repo]
- Earlier note: "the load rate is capped at `W × TICK_HZ` ... whatever the disk does". — [rust_load_queue.md §3](../Chunk%20loads%20and%20server%20shutdown/rust_load_queue.md) [primary, repo; inference there]

### Inferences
- **Per-chunk timeline, new world (all misses)** [inference]:

  | Path | Tick *n* | Tick *n + 1* | Tick *n + 2* | Time to chunk in `VoxelWorld` |
  |---|---|---|---|---|
  | Today: generate | `spawn_generation` starts task (0.1–0.5 ms on a pool thread) | `collect_generated` integrates; `stream_chunks` sends | — | ~1 tick (33 ms) |
  | Lookup then generate | lookup sent at the end of `Update` (~20–100 µs of DB work) | result drained (must run **before** `spawn_generation`), miss → task started | task integrated, sent | ~2 ticks (67 ms) |
  | Same, drain placed after `spawn_generation` | lookup sent | drained, too late for this tick's generation | task started | ~3 ticks (100 ms): avoid by system order |
  | Saved world (hit) | lookup sent | drained, decode + replay task started (zstd decode ~6.4 µs + palette decode) | integrated | ~2 ticks (or 1 tick if the reader result is decoded in a task the tick integrates in the same frame, see §4) |

- **Throughput** [inference, Little's law X = N / R]: with R ≥ 1 tick, X ≤ W × 30 /s. Generation is capped at 64
  starts/tick, so W ≥ 64 keeps the lookup stage from being the bottleneck when every lookup returns within one tick; a
  load that misses one drain (a reader stuck behind a cold read, a busy machine) takes 2 ticks, so W = 2 × 64 = 128
  (equal to `generation_max_tasks`) gives margin. The per-tick start cap for lookups must also be ≥ 64, and the drain
  cap ≥ the start cap, or results pile up in the bounded channel.
- **Fill impact at R = 32** [inference]: steady state is a pipeline; the extra stage adds its latency once at the start
  of a fill and once after each centre change that restarts the queue (`ClientChunks` restarts from the nearest chunk
  on every chunk crossing). At 1,920/s the fill takes ~15 s; +1 tick ≈ +0.2 %, +2 ticks ≈ +0.4 %. Even if every
  crossing restarted the pipe, flying at ~1.6 crossings/s (the view_distance_scaling note's ~50 blocks/s) adds ~33 ms
  per crossing to the *front*, not to the rate. **A miss round trip is therefore not noticeable on fill time; it is
  noticeable only as +33 ms on the first chunk after a teleport/login** (the spawn area is pre-generated and pinned, so
  login is unaffected for the first `spawn_pregen_radius` chunks).
- **"Regardless of DB speed" has an upper bound** [inference]: it holds while W loads complete within one tick, i.e.
  W × t_load / readers < ~30 ms. Warm: W up to ~600–3,000 with 2 readers. Cold HDD (5–10 ms per load): only ~6–12 per
  tick with 2 readers, so the stage then becomes DB-bound (see §2), which is a throughput problem on saved worlds, not a
  latency one.
- **Where a tick is actually lost** [inference]: (a) system order (drain after dispatch), (b) separate drain systems in
  `First` and generation in `Update` are fine (First runs before Update in the same frame), (c) the results drain cap
  below the arrival rate, (d) a tick that runs late (slow tick) shifts everything by its overrun.

### Gaps
- No engine publishes its lookup-to-generate latency; Minecraft's equivalent (region read → main-thread executor →
  generation step) is not measured publicly.
- Whether the 14.1 s fill is exactly cap-bound needs the server's per-tick `chunks_generated` series from the same run
  (telemetry has it, §5).

---

## 4. How engines hide or avoid the miss round trip; levers and their risks

### Takeaway
None of the engines read (vanilla Minecraft, Moonrise, Pumpkin, Luanti) speculates: all are **strictly sequential —
load, and only on "absent" generate** — and they hide the hop either by doing the lookup *on the generation worker
itself* (Luanti) or by accepting one hand-off through a main-thread executor (vanilla). For this repo the cheapest
correct levers, in order: (1) size the lookup window to the generation rate (mandatory); (2) run lookups **ahead** of
the generation front and keep a bounded negative cache, which removes the extra tick in steady state; (3) or make each
generation task a **load-or-generate task** that awaits its own lookup before generating, which keeps today's one-tick
latency with no speculation. Speculative generation in parallel with the lookup wastes 0.1–0.5 ms of CPU per hit and
needs a strict "apply only after Absent" rule; it is not worth it while generation is cheap and cap-bound.

### Cited Findings
- **Luanti**: the emerge thread first checks memory under the environment lock; if absent it returns
  `EMERGE_FROM_DISK`, then **on the same emerge thread** reads the database under `m_db.mutex`
  (`m_db.loadBlock(pos, databuf)`), then calls `getBlockOrStartGen` again: non-empty data → `loadBlock`, otherwise
  `initBlockMake` → `makeChunk` → `finishGen`, all on that thread. A race comment: "someone else was faster. don't
  touch it to prevent data loss." — [Luanti emerge.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/emerge.cpp) [primary, via fetch summary]
- **Vanilla Minecraft 26.1**: `ChunkMap.scheduleChunkLoad` = `readChunk(pos)` (region I/O), `thenApplyAsync` parse on
  `Util.backgroundExecutor()`, wait for `poiManager.prefetch(pos)`, then `thenApplyAsync(..., mainThreadExecutor)`;
  an empty `Optional` → `createEmptyChunk(pos)` = `new ProtoChunk(...)`; loading is the `ChunkStatus.EMPTY` step and
  every later (generation) step requires its parent chunk to exist: no speculative generation. — [ChunkMap.java (decompiled mirror)](https://raw.githubusercontent.com/extremeheat/extracted_minecraft_data/client26.1/client/net/minecraft/server/level/ChunkMap.java) [primary, via fetch summary]
- **Moonrise**: a chunk moves to its generate queue only after the load returns, with separate load and generate
  limiters; **Pumpkin**: one heap, and its dispatch `break`s when the generation cap is hit. — [reports/Chunk loads and server shutdown.md](../../reports/Chunk%20loads%20and%20server%20shutdown.md) (citing [MoonriseRegionFileIO.java](https://github.com/Tuinity/Moonrise/blob/mc/26.4/src/main/java/ca/spottedleaf/moonrise/patches/chunk_system/io/MoonriseRegionFileIO.java), [Pumpkin schedule.rs](https://github.com/Pumpkin-MC/Pumpkin/blob/master/crates/pumpkin-world/src/chunk_system/schedule.rs)) [primary, repo report]
- Repo rules that bound the design: "A result never replaces a loaded chunk"; "An edit never loads nor generates a
  chunk"; "no failed load is ever regenerated over"; a chunk with a pending save is served from memory (S4b-4 pending
  save map). — [game_server AGENTS.md](../../crates/game_server/AGENTS.md), [game_persistence AGENTS.md](../../crates/game_persistence/AGENTS.md) [primary, repo]
- `serve_loads` currently **breaks out of the reader loop when `results.send` fails** (only correct for one shared,
  never-dropped results channel). — [load.rs l.148-150](../../crates/game_persistence/src/writer/load.rs) [primary, repo]
- Bevy's task executor is one FIFO without priority (async-executor 1.14.1); the server owns its generation `TaskPool`.
  — [research_notes/Rendering performance/cpu_pipeline.md](../Rendering%20performance/cpu_pipeline.md), [generation.rs header](../../crates/game_server/src/world/generation.rs) [primary, repo]

### Inferences
- **Lever 1 — window sizing (mandatory)** [inference]: defaults `chunk_loads_in_flight = 128`,
  `chunk_loads_per_tick = 64`, `chunk_load_results_per_tick = 128`, mirroring the generation trio, and a load channel
  capacity ≥ the in-flight window (the S4b-3 queues are `async_channel::bounded(capacity)` for both directions). Keep the
  caps separate from generation's, and do not `break` the dispatch when one stage is full (Pumpkin pitfall).
- **System order (mandatory)** [inference]: in one frame, drain load results → hand misses to `spawn_generation` and
  hits to decode tasks → `spawn_generation` → dispatch new lookups last (after `stream_chunks` recentred the streams).
  This makes the miss path exactly +1 tick (§3 table).
- **Lever 2 — lookup ahead of the generation front + negative cache** [inference]: dispatch lookups for the next W
  chunks of each stream's send order *beyond* what generation will start this tick, so that when `spawn_generation`
  reaches a chunk its answer is already known; keep `Absent` answers in a bounded map (`ChunkPos` → absent), consumed
  by `spawn_generation` with no extra tick. Validity: an `Absent` answer stays true until **this server** saves that
  chunk, which requires it to be loaded first (only the server writes, an edit never touches an unloaded chunk); so
  remove the entry when the chunk is integrated, and never consult it for a chunk that is loaded or pending a save.
  Cost: more lookups of chunks that the player then leaves behind (wasted ~50 µs each, harmless reads) and a bounded
  map (e.g. ≤ 4× the window). This is a small, tick-local version of an existence index; it removes the extra tick in
  steady state but not for the very first chunks after a teleport.
- **Lever 3 — load-or-generate tasks (Luanti's shape, async)** [inference]: the tick starts one task per wanted chunk on
  the generation pool (existing caps); the task sends `(key, reply_sender)` to the load queue and `.await`s a per-request
  `async_channel::bounded(1)` reply (no thread blocked: the pool's other tasks run meanwhile), then: `Absent` →
  generate + encode in the same task; `Found` → zstd decode + journal replay + payload (the decode already belongs to a
  task pool); `Err` → return `LoadFailed` (never generate). `collect_generated` integrates the outcome one tick later,
  exactly like today, so **time-to-chunk stays ~1 tick and no speculation is needed**. Costs and risks: one small
  channel per load; the reader must `continue`, not `break`, when a reply's receiver is gone (a cancelled task — today's
  `break` would kill a reader); a hit's task can wait behind up to `generation_max_tasks` queued generation tasks in the
  pool's FIFO (128 × 0.1–0.5 ms / 4 threads ≈ 3–16 ms, inside a tick); hits consume generation start slots (64/tick),
  so a saved world fills no faster than a new one unless the start cap is raised; at shutdown, readers closing make
  pending tasks return `LoadFailed(Closed)`, never a generation. This changes S4b-3's reply shape (per-request
  replies instead of the shared channel the earlier report chose for tick-side draining) — a decision for the owner.
- **Lever 4 — speculative generation in parallel with the lookup** [inference]: hides the miss tick on a new world but
  on a saved world wastes one generation per hit: at 1,920 hits/s × 0.1–0.5 ms ≈ 0.2–1 thread-second per second (5–24 %
  of 4 threads today, much more once worldgen grows), and consumes start slots that hits do not need. Correctness rule:
  a speculative result may be integrated only after its lookup answered `Absent`; a `Found`, an `Err` (transient or
  corrupt) or no answer yet means hold or drop it, never insert (else a saved, possibly edited, chunk is silently
  replaced by a fresh one — the exact S4b hazard). An adaptive variant (speculate only where recent lookups in the
  region were all misses) limits waste but adds state. Not recommended while levers 2–3 exist; no engine studied does it.
- **Lever 5 — batching keys per region** [inference]: cuts hops (one `BEGIN`/`COMMIT` pair per batch instead of per
  key) and raises queue depth on cold storage; it cannot remove the tick quantum and delays the nearest chunk of a batch
  to the batch's end. Useful only for HDD throughput; keep batch size 1 by default as decided.
- **Lever 6 — a full existence index** (the subject of this research folder) [inference]: makes "absent" a synchronous
  tick-side answer (generate in the same tick, as today) and lets hits skip nothing; its value for latency is exactly
  the one tick per miss computed here, and zero for fill throughput once lever 1 is in place. Its costs (start-up key
  scan, memory, keeping it in step with saves) must be weighed against that one tick.

### Gaps
- No public source shows an engine doing speculative generation alongside a disk lookup; absence of evidence, not a
  documented rejection.
- Paper/Moonrise's exact handling between load completion and generation scheduling (same tick or later) was not
  re-read in this session.

---

## 5. Bench plan for this repo, with acceptance thresholds

### Takeaway
Measure three layers, alternating builds as the `debug-running-game` skill prescribes: (A) a `game_persistence`
micro-bench of the load lane (hit/miss latency single and in tick-sized bursts, 1/2/4 readers, with and without a
writer committing at 30 Hz); (B) a headless `game_server` fill of the R = 32 cylinder counted in ticks (new world vs
fully saved world vs today's generate-only baseline); (C) the end-to-end `cargo xtask fly-bench` with server telemetry.
Accept S4b-5 when a new world fills within +2 ticks / +3 % of the baseline and no lookup ever needs more than one tick
at the 99th percentile on SSD.

### Cited Findings
- `cargo xtask fly-bench <exe> [--seconds N] [--rise-ms N] [--yaw] [--pitch] [--interval-ms N] [--label NAME] [--seed
  N]`: starts the game, waits for "a connected player whose mesh queue is empty", records telemetry, flies, kills the
  game, prints frame-time percentiles, distance and chunks; `--seed N` opens world `bench-N` (`VOXEL_WORLD`,
  `VOXEL_SEED`); `--compare a.jsonl b.jsonl` prints summaries side by side; files kept in `target/fly-bench/`. —
  [crates/xtask/src/fly_bench.rs l.1-49](../../crates/xtask/src/fly_bench.rs) [primary, repo]
- Telemetry lines carry `status`, whose `server` part is the integrated server's `ServerMetrics` sample:
  `chunks_loaded`, `chunks_generating`, `chunks_generated`, `chunks_in_flight`, `chunks_sent`, tick `times`
  (receive/simulation/update/send) and `slow_ticks`. — [game_client debug/remote/status.rs l.47, 94](../../crates/game_client/src/debug/remote/status.rs), [game_server metrics.rs l.45-135](../../crates/game_server/src/metrics.rs) [primary, repo]
- Build/measure rules: `cargo build -p game --profile profiling --features debug_remote`, one fly-bench per build
  alternately, then `--compare`; project memory: build one branch at a time, release only to measure. — [AGENTS.md
  commands table](../../AGENTS.md) [primary, repo]
- Before S4b-6 only edited chunks get a checkpoint ("a chunk's first checkpoint with its first edit"); explored saves
  come in S4b-6. — [docs/ROADMAP.md S4b row](../../docs/ROADMAP.md) [primary, repo]
- Tests in `game_persistence` use real files in a `TempDir` and `block_on`, never `#[sqlx::test]`. —
  [game_persistence AGENTS.md](../../crates/game_persistence/AGENTS.md) [primary, repo]

### Inferences — the plan
**Prerequisites** (small code, part of S4b-5 or S4b-10):
1. Counters in `ServerMetrics`/`TickWork`: `loads_sent`, `load_hits`, `load_misses`, `load_errors`, `loads_in_flight`,
   `load_queue_full` (`LoadSendError::Full` count), and a **lookup latency in ticks** histogram (tick sent → tick
   drained: buckets 1, 2, 3+). Ticks, not wall time, so the metric is deterministic enough to assert on in tests.
2. A fixture to make a **fully saved world** before S4b-6 exists: a `#[ignore]` test or an xtask subcommand that opens a
   world with a fixed seed, generates the R = 32 cylinder (+ the R + 2 retained ring) around spawn with
   `WorldGenerator`, and writes each as a checkpoint through `Request::CommitTick` (the only write path), then closes.
   Without it, every lookup in today's worlds is a miss.
3. Record `cargo bench -p game_worldgen --bench generate` and `--bench chunk_codec` results once (they exist, nothing is
   recorded): the generation cost per kind sets how much speculation (lever 4) would waste.

**A. Load-lane micro-bench** (`crates/game_persistence/benches/load.rs`, divan, real file in a temp dir; DB pre-filled
with the 28,881-chunk fixture, real zstd blobs, 0–3 journal rows on 5 % of chunks):

| ID | Scenario | Measure | Variants |
|---|---|---|---|
| A1 | One load end to end: `ChunkLoads::try_load` then spin on `try_recv` | p50/p99/max µs | hit, miss (key absent, neighbours present), miss in an empty DB; readers 1 |
| A2 | `load_with` on a held `SqliteConnection` (no queue hop) | p50/p99 µs | hit, miss; separates sqlx hops from the async-channel hop |
| A3 | Burst of 64 and 128 keys (one tick's starts) sent at once | time until all answered, p50/p99 per key | readers 1, 2, 4; keys nearest-first around a point vs random |
| A4 | A3 while a writer task sends `CommitTick` every 33 ms with 64 checkpoints (S4b-6 load) and the 10 s PASSIVE checkpoint runs | same + WAL size at end | `synchronous` NORMAL and FULL |
| A5 | Cold: A3 right after a reboot, or after flushing the standby list (Sysinternals RAMMap "Empty Standby List", manual) | same | SSD; HDD if one exists |
| A6 | Optional: `BEGIN…COMMIT` two-select vs one `UNION ALL` statement | p50 µs | hit, miss: quantifies the 6 rendezvous hops |

Acceptance (warm SSD): A1 p99 < 1 ms hit and miss; A3 with 2 readers: 128 keys all answered in < 10 ms p99 (one third
of a tick); A4 p99 < 15 ms (still inside the same tick); A5 reported, not gated (documents the HDD limit).

**B. Headless server fill** (`crates/game_server`, `#[ignore]` test or bench; headless app with the real
`WorldDatabase`, real generator, one `ChunkStream` at R = 32, H = 4 driven without a network client; run the real
`game_server::run` pacing or count ticks with `app.update()`):

| ID | World | Measure |
|---|---|---|
| B1 | Baseline: current `main` (generate only), new world | ticks and wall time until all 28,881 chunks are in `VoxelWorld`; per-tick `chunks_generated` |
| B2 | S4b-5, new world (all misses) | same + lookup latency histogram, `load_queue_full` |
| B3 | S4b-5, fully saved world (all hits, fixture) | same; hits decoded vs generated count (must be 0 generated) |
| B4 | S4b-5, half-saved world (fixture writes every other column) | same; mixed path |
| B5 | B2 with `chunk_loads_in_flight` = 16, 64, 128, 256 | fill ticks vs W: verifies the W × 30 /s ceiling |

Acceptance: B2 ≤ B1 + 2 ticks, or ≤ +2 % if B1 is not exactly cap-bound; B3 ≤ B1 (hits are ~20–80× cheaper than
generation; faster only if the load caps exceed 64/tick); **zero chunks generated over a `Found` or failed load** in
B3/B4 (assert, not a timing); ≥ 99 % of lookups drained exactly one tick after being sent in B2/B3; B5 shows fill ∝
1/W below W = 64 and flat above, confirming the model.

**C. End to end** (`game` binary, release or `--profile profiling` with `debug_remote`, machine idle, window focused):

| ID | Run | Command sketch |
|---|---|---|
| C1 | Baseline build, new world each run | `cargo xtask fly-bench target/release/game.exe --seed 101 --label base` (a fresh seed per run, or delete `worlds/bench-101` first: S4b-5 would otherwise reopen the saved world) |
| C2 | S4b-5 build, new world | `... --seed 102 --label s4b5-new` |
| C3 | S4b-5 build, saved world | fixture-filled `bench-103`, then `... --seed 103 --label s4b5-saved` |
| C4 | Compare | `cargo xtask fly-bench --compare target/fly-bench/fly-base-*.jsonl target/fly-bench/fly-s4b5-new-*.jsonl target/fly-bench/fly-s4b5-saved-*.jsonl` |

Alternate C1/C2 at least three times each. Read from telemetry (`status.server`): time from connect to
`chunks_loaded` reaching the cylinder (the 14.1 s figure), `chunks_generating` and the new load counters per 100 ms,
`slow_ticks`, tick `update` phase time; from the summary: frame-time p50/p99. Acceptance: C2 fill within +3 % of C1
(14.1 s → ≤ ~14.5 s) and frame-time p99 within run-to-run noise; C3 fill ≤ C1; `load_queue_full` = 0; no slow tick
attributable to the drain (its cost per tick appears in the `update` phase).

### Gaps
- The current telemetry has no load counters (S4b-5 adds the lane): prerequisite 1 is needed before B/C mean anything.
- Cold-cache control on Windows without admin tools is unreliable; A5 may only be possible manually.
- Whether `fly-bench`'s readiness criterion ("mesh queue empty") equals "cylinder filled" must be checked on the
  baseline run; if not, B (headless, exact chunk count) is the authoritative fill measure and C the user-facing one.
