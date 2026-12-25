# Write the recorder, borrow every viewer

Build a small `game_profiler` crate that is always compiled in and switched on at runtime, and write no viewer. The crate records three things: scopes (named pieces of code with a start and a duration), the journey of each chunk, and the occupancy of each thread pool. It saves them as one **Perfetto TrackEvent** file. Perfetto is Google's open trace format and tools: a person opens the file in its web timeline, and an agent queries the same file with SQL from a shell. A short text summary goes beside it. The first step needs neither the crate nor the file. Today's "mesh queue" figure is one sum that cannot name the stage that blocks, and splitting it is a small change. Per-system times, through Bevy's `AdapterSystem`, come later: that route is unproven, and the mesh queue case does not need it. A dump on a slow frame would miss that first case, since a queue can stay full while every frame is fast; it needs a trigger of its own.

**How to read the evidence.** The research notes read each linked page or source, sometimes through a tool that condenses pages; "(excerpt)" means only a search excerpt was seen. "Our code" was read in this worktree. "Estimate" is arithmetic. **Nothing here was compiled, run or measured for this report**; costs in nanoseconds are other people's measurements on their machines.

## Today's tools count, but they do not explain

Keep the good parts: per-tick phases and histograms on every server, JSONL telemetry, `game/profile`, and the repeatable flight `cargo xtask fly-bench`. Five gaps explain the owner's complaint:

| Gap (our code) | Consequence |
|---|---|
| `client/mesh/queue` adds pending, meshing and finished chunks, and leaves out those waiting for a neighbour | A full queue does not say who is late |
| `run_meshing` counts an upload even when it drops the result because a neighbour left | `client/mesh/uploads` can overstate useful work |
| `requeue` and `chunk_unloaded` drop running tasks and finished meshes without counting them | Wasted meshing is invisible |
| `game/profile` needs a build with `bevy/trace` for system names, and gives totals only | One more Bevy build, no order of events, no waits |
| Telemetry keeps the latest value per interval | What happens between two samples is lost |

The two earlier reports need these corrections:

| Earlier advice | Correction |
|---|---|
| Use Bevy's Chrome trace and write a `trace-report` parser | One flight wrote 1.8 GB and held only its first 12.7 s (`profile.rs`). Perfetto calls JSON [legacy, best effort](https://perfetto.dev/docs/faq). Query TrackEvent files instead; write no parser |
| Tracy is safe with `only-localhost` | Not enough to keep it silent: without `manual-lifetime` the client [starts before `main`](https://docs.rs/crate/tracy-client/0.19.1/source/src/state.rs) |
| A native Tracy zone costs about 15 ns | The manual's 2.25 ns is [wall time over 12 threads](https://github.com/wolfpld/tracy/blob/master/manual/tracy.tex), so about 27 ns of CPU if all were busy (inference). |
| Systems shared by client and server cannot be told apart in the `game` binary | A wrapper installed by each app knows which app it belongs to (inference) |

## The three disputed choices

**Format: TrackEvent protobuf, not Chrome JSON.** The Rust notes preferred JSON because it is easy to write. The format notes win on use. TrackEvent has native tracks, counters and [flows](https://github.com/google/perfetto/blob/main/protos/perfetto/trace/track_event/track_event.proto) (arrows that link events across threads), and it is what Perfetto [recommends](https://perfetto.dev/docs/getting-started/converting). In a synthetic test made for the notes, a span took 44 to 56 bytes against 95 in JSON; after gzip the two were close. The encoding is simple enough to write without a dependency, but the test bytes were never opened in Perfetto: that is the first thing to prove. If it fails, write JSON as a bare array with one complete event per line, which [still loads when cut](https://github.com/google/perfetto/blob/main/src/trace_processor/importers/json/json_trace_tokenizer.cc). Do not maintain both.

**Recorder: our own, with puffin as the model.** puffin is the best existing crate: [safe Rust and a runtime switch](https://docs.rs/crate/puffin/0.20.0/source/src/lib.rs), about 1 ns when off by [its README](https://github.com/EmbarkStudios/puffin), and [51.5 ns per scope](https://github.com/EmbarkStudios/puffin/pull/260) when on (AMD 5950X). It does not fit us for three reasons:

- it marks one [global frame](https://docs.rs/puffin/0.20.0/puffin/struct.GlobalProfiler.html), while `game` runs a client loop and a server loop;
- a thread reports only when its [outermost scope closes](https://docs.rs/crate/puffin/0.20.0/source/src/thread_profiler.rs);
- it has no notion of an item that waits between threads.

Ours stays within `unsafe_code = "forbid"`. Each thread owns a fixed ring (a buffer that overwrites its oldest entries) behind a standard mutex that only a reader ever contends for. It writes one 32-byte event when a scope closes: start, duration, name number, item number. The clock is `std::time::Instant`: faster clock crates use `unsafe`, and the best of them saves [about 16 ns a read](https://docs.rs/crate/minstant/0.1.7/source/README.md) in its own benchmark on an old Xeon. Adding up published parts gives **50 to 70 ns per scope when on (estimate)** and about 1 ns when off.

**Per-system times: `AdapterSystem`, after a prototype.** This is Bevy's public, safe way to [run code around a system](https://docs.rs/crate/bevy_ecs/0.20.1/source/src/system/adapter_system.rs). Before the first run, each system is swapped for a wrapped copy.

| Route | Covers | Misses | Role |
|---|---|---|---|
| Hand-placed scopes | What we choose: phases of `run_meshing`, arrivals, light, tick phases | Bevy's and lightyear's systems | First, and always |
| `AdapterSystem` | Every system present at start-up, tagged client, render or server | Observers, run conditions, one-shot systems, command application, schedules added later | Target |
| `bevy/trace` with our `game/profile` layer | [Systems, schedules, executor, render](https://docs.rs/crate/bevy_internal/0.20.1/source/Cargo.toml) | Waits between threads; needs its own Bevy build | Exceptional use |

Two traps are known. `ApplyDeferred`, the step that applies queued commands, is recognised by its `system_type()`, and the adapter does not forward that, so it must be skipped. Real names also need [`bevy/debug`](https://docs.rs/crate/bevy_utils/0.20.1/source/src/debug_info.rs). The workspace already turns it on for every crate and every normal build (root `Cargo.toml`), so nothing has to change.

**If the prototype fails**, keep hand-placed scopes plus marks around each schedule, show the rest as "unattributed", and keep `bevy/trace` as a separate build, never in the ordinary one. A filter cannot switch its system spans on later, because they are [created once with the system](https://docs.rs/crate/bevy_ecs/0.20.1/source/src/system/function_system.rs), and no published figure gives its idle cost.

GPU passes need nothing new: Bevy's [`RenderDiagnosticsPlugin`](https://docs.rs/crate/bevy_render/0.20.1/source/src/diagnostic/mod.rs) works without `trace`, and we already use it.

## A chunk's journey, with waits told apart from work

The best model found is Chrome's [EventLatency](https://chromium.googlesource.com/chromium/src/base/+/HEAD/tracing/stdlib/chrome/event_latency_description.sql): one slice per item, one child per interval between two milestones, queueing separated from processing, and explicit endings for dropped items. The notes found no voxel engine that publishes such figures, so these stages follow our own code:

| Interval | Kind | A large value points to |
|---|---|---|
| server starts load or generation → ready → sent | work, then wait | world generation, database, sending window |
| received → applied → light ready | wait, then work | arrival budget, light thread |
| light ready → 26 neighbours present | wait | arrival order |
| neighbours present → handed to the pool | wait | too few tasks handed out, once a frame |
| handed out → task starts | wait | mesh threads all busy |
| task starts → task ends | **work** | the mesher itself |
| task ends → collected → in the scene | wait, then short work | frame rate, upload pacing |

Write **one record per meshing attempt**, not eight loose events. It carries its timestamps, its reason (new chunk, light changed, server edit, moving part) and its ending: `shown`, `replaced`, `unloaded`, `meshed by a local edit`, or `neighbour left`. Count each ending where the owner decides it. An abandoned task is destroyed later, [by a pool thread](https://docs.rs/crate/async-task/4.8.0/source/src/task.rs), so its own timing misleads. "Finished" is not "shown"; the difference is wasted work.

**Clock and identity.** In single player, client and server share one process, so both use one process-wide start `Instant` and their times subtract directly. Between two machines, never subtract clocks: compute each side's intervals locally, then join them by chunk. The key is `ChunkPos` plus an attempt number local to the client. For the server half, match a received chunk to the latest earlier send of the same position (inference). This needs no protocol change, and the client still never names a chunk (INV-18).

**What to expect in the first case.** With 16 logical cores, the new automatic setting gives 6 mesh threads. At the roughly 2 ms per chunk quoted in our code, that is about 3,000 chunks a second. The upload ceiling of 32 per frame allows 1,920 a second at 60 frames a second. So once the pool is fed properly, **the ceiling may become the limit** (estimate, never measured), seen as a long wait between "task ends" and "in the scene".

## Busy threads do not prove progress

Bevy's pools report [their thread count and nothing else useful](https://docs.rs/crate/bevy_tasks/0.20.1/source/src/task_pool.rs), so we wrap our own tasks: submitted, started, ended, dropped. For each pool, show busy share, queue length, wait, completions per second and waste. Busy share alone misleads: threading Factorio's electric network raised [CPU use from 0.5 % to 15 %](https://factorio.com/blog/post/fff-421) with no overall gain.

| Trap | Answer |
|---|---|
| Busy time added only when a task ends gives 0 %, then over 100 % | Also store "busy since" for each thread |
| The wrapper sees only our tasks; Bevy's use the shared pools too | On Linux, read each thread's CPU time and wait for a core in [`schedstat`](https://docs.kernel.org/scheduler/sched-stats.html); no safe Windows equivalent was researched |
| More threads than cores: a thread looks busy while it waits for a core | Compare wall time with CPU time |
| A thread waiting on a `scope` [runs other tasks too](https://docs.rs/crate/bevy_tasks/0.20.1/source/src/task_pool.rs) | Record which thread ran the task |
| Wrong counters | Check that average queue length = arrivals per second × average wait ([Little's law](https://people.cs.umass.edu/~emery/classes/cmpsci691st/readings/OS/Littles-Law-50-Years-Later.pdf)) |

Each capture then opens with one verdict line, following these rules (inference from our code):

| Signs | Limit |
|---|---|
| Many chunks wait for neighbours, few are ready | Server, network or light |
| Many ready, mesh threads often idle | Tasks handed out too slowly |
| Many ready, threads busy on the CPU | The mesher |
| Threads busy, but waiting for cores | Too many threads |
| Finished meshes pile up | Upload pacing |

## The ring keeps the seconds before the problem

Recording must already be running when the problem happens, as in Unreal, which keeps a [4 MB tail](https://dev.epicgames.com/documentation/unreal-engine/trace-in-unreal-engine-5) of recent events.

**Cost (all estimates).** Four main threads with 65,536 events each, about 30 others with 16,384, and 32,768 chunk records of 96 bytes make **about 27 MB**, or twice that with spare buffers ready for the swap. At 60 ns, 100 scopes a frame cost 6 µs and 1,000 cost 60 µs, or 0.36 % of a 16.7 ms frame. The time held is the real limit. At 100 frames a second, a main-thread ring holds about 6.5 s with 100 scopes a frame, but only 0.7 s with 1,000. So short system runs feed only the histograms, and only those above a threshold enter the ring. Java's recorder [works this way](https://docs.oracle.com/en/java/javase/22/jfapi/event-threshold.html) (excerpt).

| Rule | Starting value (policy, not a measured optimum) |
|---|---|
| Slow frame | Over twice the target ([Android's rule](https://android.googlesource.com/platform/frameworks/support/+/refs/heads/androidx-main/metrics/metrics-performance/src/main/java/androidx/metrics/performance/JankStats.kt)) and over 33 ms |
| Slow tick | The existing `slow_tick_ms` (50 ms) |
| **Stuck queue** | Ready chunks waiting over 1 s, for 5 s running. This is the trigger the mesh case needs |
| By hand | A key, and a debug channel call |
| Delay after the trigger | 0.5 to 1 s, to see the consequence |
| Limits | One dump a minute, the few worst per session, none during loading, a cap on disk use |

A separate thread encodes and writes the file, or the dump causes the next hitch. Names live outside the ring, so they are never overwritten. Every file states its lost events, its suppressed dumps and what was not recorded. These values go in a `profiler` section of `client.ron` and `server.ron` (INV-22).

## One file for the timeline and the shell

A person opens the file in Perfetto's UI, which [processes it in the browser](https://perfetto.dev/docs/visualization/deep-linking-to-perfetto-ui) and uploads it only if they [confirm sharing](https://github.com/google/perfetto/blob/v60.0/ui/src/frontend/trace_share_utils.ts). The UI can also be [hosted locally](https://perfetto.dev/docs/visualization/embedding-the-ui). An agent uses `trace_processor`, an offline program whose [agent mode](https://perfetto.dev/docs/reference/trace-processor-cli#agent-mode) prints short, capped tables. Perfetto's own tests found that keeping the trace loaded between queries is the [biggest gain](https://github.com/google/perfetto/blob/main/ai/skills/CONTRIBUTING.md). Provide a one-page summary first (verdict, frame percentiles, stage waits, pools, ten worst frames), then a few tested queries by name. The notes' queries were never executed.

Three outside tools have a place, all optional and none in the build:

| Tool | Use it for | Limits |
|---|---|---|
| **samply + [`profiler-cli`](https://github.com/firefox-devtools/profiler/blob/main/profiler-cli/README.md)**: first choice | Which *function* inside a scope is slow, read from a shell; works with our existing `profiling` profile | [CPU time only on Linux](https://github.com/mstange/samply), so waits are invisible; needs a kernel setting changed |
| Tracy | The richest live view; its new `tracy-monitor` can [sample a program without its client](https://github.com/wolfpld/tracy/blob/v0.15.0/manual/tracy.tex) | Its client is C++ and [listens on every interface by default](https://docs.rs/crate/tracing-tracy/0.12.0/source/FEATURES.mkd). Never through `bevy/trace_tracy` |
| Superluminal | [Who blocked whom](https://superluminal.eu/applications/rust/); try it only if waits stay unexplained | [Linux beta](https://superluminal.eu/applications/linux/) without its instrumentation API; [paid](https://superluminal.eu/pricing/) |

**Player builds.** Ship the recorder switched off, with no listener. A player turns it on in the settings, reproduces the problem, and gets a local file to send or delete. The debug channel stays a development feature (ADR 0027). On a server, a capture requires the operator role and has a maximum length.

**Privacy by construction.** The recorder accepts only fixed names from the code and numbers. No function takes free text, so a player name, chat line, address, token, world name or path has no way in. Network links get a number valid for one capture, never a `PlayerId`. The header holds only an allowlist: build, numeric settings, processor and graphics card models. The world seed is left out by default. Chunk positions remain and can reveal a player's base, so the summary must say so. Tracy captures are worse to share: they store [the user and computer names](https://github.com/wolfpld/tracy/blob/master/manual/tracy.tex).

## The plan, mesh queue first

| Step | Content | Useful alone because |
|---|---|---|
| 1 | In the existing diagnostics: one gauge per queue state (including waiting for neighbours), running totals of meshes by reason and ending, idle share of the mesh threads; new rows in `fly-bench` | It may already name the limit, with no new crate |
| 2 | `game_profiler` core, without Bevy: clock, rings, `scope!`, chunk records, pool wrapper, histograms (`hdrhistogram`, already in the build), text summary with the verdict line | One flight explains where chunks wait |
| 3 | TrackEvent export, start and stop through `game/profile`, `cargo xtask profile` (summary, query, open) | A person and an agent read the same file |
| 4 | Server half: ticks, generation, database waits, sends; matching in single player | It separates "server late" from "client late" |
| 5 | Always-on ring, the triggers, the manual key | Rare problems leave evidence |
| 6 | `AdapterSystem` wrapper; `fly-bench --profile` then needs no special build | It removes the `bevy/trace` build from normal work |
| 7 | Comparison of two captures by median per scope and per stage, as in [Unity's analyzer](https://docs.unity3d.com/Packages/com.unity.performance.profile-analyzer@1.4/manual/compare-view.html) | It proves that a change helped |
| 8 | Player and operator access | Reports from other machines |

Step 2 adds a crate, so it needs an ADR and new dependency rules. `game_sim`, `game_voxel` and `game_worldgen` never use it: their callers time them, and the simulation keeps no clock (INV-05).

**Prototype these risks first:**

1. Before step 3: a hand-written file with two threads, one flow, one counter and two events at the same instant, opened in the UI, queried, then cut in the middle.
2. Before step 6: wrap every system of the client, render and server apps. Check order, commands, names, and that skipping `ApplyDeferred` is enough.
3. During step 2: the same flight, and the meshing of a fixed set of chunks, with recording off and on.

**Measure on our machine before setting any budget:**

- the cost of `Instant::now()`, and of a scope when off, on, and on from every core at once;
- scopes per frame and per tick in a real flight, then the memory used, the seconds held, and the size and write time of a dump;
- the spread between identical flights with the profiler off, without which no overhead figure means anything.

**Questions only the owner can answer:**

1. Should the ring always run in development builds, and stay off by default for players?
2. How much memory and disk may captures use?
3. Will you lower `kernel.perf_event_paranoid` from 2 to 1 and raise `kernel.perf_event_mlock_kb` to 2048 for samply? Both need the root password.
4. Is the hosted Perfetto page acceptable, with its [usage telemetry on by default](https://github.com/google/perfetto/blob/main/ui/src/frontend/index.ts) (trace contents excluded, it says), or do you want a local copy?
5. Is a paid tool such as Superluminal ever an option?
