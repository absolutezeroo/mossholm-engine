# Professional engine and game-server profilers: features, data model, workflow

Researched 2026-12-25. How to read the evidence marks:

- **[read]**: I read the primary text or source code itself.
- **[page]**: primary page read through a fetch tool that returns a condensed answer; wording may be paraphrased.
- **[excerpt]**: only a search excerpt was seen; weaker.
- Undated vendor docs are "as served on 2026-12-25".

## 1. Unreal Insights and Unreal's `stat` commands: how are they built and used?

### Takeaway
Unreal separates a cheap in-game glance (`stat unit`, `stat hitches`) from one event stream (Trace) split into channels switched on at runtime, always backed by a small in-memory tail buffer that can be snapshotted after the fact. All views (Timing, Tasks, Counters, Loading) are readers of that one stream.

### Cited Findings

**Channels and sessions**
- Channels control the data rate. Enabled by default: Bookmark, Cpu, Frame, Gpu, Log, Region, Screenshot. Presets group channels per scenario, and custom presets go in config under `[Trace.ChannelPresets]` [page] — [Trace in UE5](https://dev.epicgames.com/documentation/unreal-engine/trace-in-unreal-engine-5)
- Console commands: `Trace.Enable`, `Trace.Disable`, `Trace.Start`, `Trace.Stop`, `Trace.Pause`, `Trace.Resume`, `Trace.Status`, `Trace.File`, `Trace.Send`, `Trace.SnapshotSend`. On the command line: `-trace=cpu,frame,bookmark` [page] — [Insights reference](https://dev.epicgames.com/documentation/unreal-engine/unreal-insights-reference-in-unreal-engine-5?lang=en-US)
- A few channels (MemAlloc, MemTag, Module) cannot be switched on later: they must be set at process start [page] — [Trace in UE5](https://dev.epicgames.com/documentation/unreal-engine/trace-in-unreal-engine-5)
- Domain channels sit beside the generic ones: LoadTime, AssetLoadTime, File, IoStore, Net, Task, ContextSwitch, StackSampling, WorldStreaming, WorldStreamingPriority, WorldStreamingDependencies (experimental) [page] — [Insights reference](https://dev.epicgames.com/documentation/unreal-engine/unreal-insights-reference-in-unreal-engine-5?lang=en-US)
- Traces go to a file or to a trace server whose recorder listens on port 1981 and keeps a store of sessions [page] — [Trace in UE5](https://dev.epicgames.com/documentation/unreal-engine/trace-in-unreal-engine-5)

**Tail buffer = flight recorder**
- The trace keeps the last few seconds of events; default 4 MB, set with `-tracetailmb=N`, 0 disables. `Trace.SnapshotSend <host> <port>` sends a copy of the current in-memory buffer to a store [page] — [Trace in UE5](https://dev.epicgames.com/documentation/unreal-engine/trace-in-unreal-engine-5), [Insights reference](https://dev.epicgames.com/documentation/unreal-engine/unreal-insights-reference-in-unreal-engine-5?lang=en-US)
- Events are written to small fixed-size thread-local buffers. "Important" events (needed to decode the rest, such as names) live in a separate buffer kept for the whole process life, so a late snapshot is still readable [page; the "why" is my reading] — [Developer guide to tracing](https://dev.epicgames.com/documentation/en-us/unreal-engine/developer-guide-to-tracing-in-unreal-engine)

**Views**
- Timing: one track per thread, frame bar on top, Shift-click selects a range of frames, any timer can be plotted as a graph, colour by timer, source file or duration, filter by event metadata (key, operator, value), context-switch lanes [page] — [Timing panel](https://dev.epicgames.com/documentation/en-us/unreal-engine/using-the-timing-panel-in-unreal-insights-for-unreal-engine)
- Timers table: three aggregation modes. *Instance* (count, inclusive, exclusive) and *Game Frame* / *Rendering Frame* (max, average, median, min **per frame**). Right-click "Find Instance" jumps to the longest or shortest instance, globally or in the selection. Callers and Callees panels [page, UE 5.9] — [Timers and Counters tabs](https://dev.epicgames.com/documentation/en-us/unreal-engine/using-the-timers-and-counters-tabs-in-unreal-insights-for-unreal-engine)
- Headless export: `TimingInsights.Export*` commands run without UI through `-ExecOnAnalysisCompleteCmd` with a response file; output `.csv`, `.tsv`, `.txt` [page] — [Timers and Counters tabs](https://dev.epicgames.com/documentation/en-us/unreal-engine/using-the-timers-and-counters-tabs-in-unreal-insights-for-unreal-engine)
- Tasks: each task records created, launched, scheduled, started, finished, completed, and each timestamp is displayed **relative to the previous one**, which turns the list into a wait breakdown. Arrows link prerequisites, subsequents, parents and nested tasks; "critical path" is the dependency chain with the longest execution time [page] — [Task Graph Insights](https://dev.epicgames.com/documentation/en-us/unreal-engine/task-graph-insights-in-unreal-engine-5)
- Bookmarks are single vertical markers (`TRACE_BOOKMARK`, console `Trace.Bookmark`). Regions are long named spans on their own track (`TRACE_BEGIN_REGION` / `TRACE_END_REGION`). Screenshots can be put into the trace (`Trace.Screenshot`) [page] — [Trace in UE5](https://dev.epicgames.com/documentation/unreal-engine/trace-in-unreal-engine-5), [Timing panel](https://dev.epicgames.com/documentation/en-us/unreal-engine/using-the-timing-panel-in-unreal-insights-for-unreal-engine)

**`stat` commands**
- `stat unit` shows overall frame time plus game thread, render thread and GPU times: the first question "who is the bottleneck". `stat unitgraph` graphs it. `stat hitches` uses `t.HitchFrameTimeThreshold`; `stat dumphitches` writes each detected hitch to the log [page] — [Stat commands](https://dev.epicgames.com/documentation/en-us/unreal-engine/stat-commands-in-unreal-engine)
- `stat startfile` / `stat stopfile` still documented as writing a stats capture in the Profiling directory [page] — [Stat commands](https://dev.epicgames.com/documentation/en-us/unreal-engine/stat-commands-in-unreal-engine)
- But the viewer for those files is deprecated since UE 5.0 (`UE_DEPRECATED_PROFILER_ENABLED` = 0) in favour of Trace/Insights, per a forum post quoting the engine source [excerpt] — [Epic forum](https://forums.unrealengine.com/t/ue-5-unreal-frontend-profiler-removed/1409512). So the doc page is partly stale.
- The two systems are bridged: `-statnamedevents` puts `stat` scopes in the trace as named CPU events, and the `Stats` channel sends stat counters [page] — [Insights reference](https://dev.epicgames.com/documentation/unreal-engine/unreal-insights-reference-in-unreal-engine-5?lang=en-US)

**Build configurations**
- Epic's trace engineer (posts of 2025-06-10 and 2025-07-04): trace "was always designed with development configurations in mind"; full tracing in Shipping is unsupported; servers carry less risk; turn off socket control with `UE_TRACE_ALLOW_TCP_CONTROL=0` when unused; an unsupported bypass define was added [page; poster not labelled as staff on the page] — [Epic forum](https://forums.unrealengine.com/t/full-tracing-in-shipping-is-not-supported/2628210)
- The CSV profiler (lightweight per-frame timings to `Saved/Profiling/CSV`, `csvprofile frames=N`) works in all builds except Shipping, per the 4.27 docs [excerpt, old version] — [CSV Profiler 4.27](https://docs.unrealengine.com/4.27/TestingAndOptimization/PerformanceAndProfiling/CSVProfiler)

### Inferences
- The strongest idea is structural: one event stream, many readers. In-game overlay, file capture, headless export and hitch dump should not each have their own instrumentation.
- "Relative to previous" is the cheapest useful presentation of a pipeline: no graph drawing needed, only a column per wait.
- "Per frame" statistics (median and max of the sum in a frame) answer frame-budget questions; "per instance" statistics answer algorithm questions. A tool that offers only one misleads.

### Gaps
- No official overhead figure (ns per event) found.
- Default value of `t.HitchFrameTimeThreshold` in UE5 not verified (a 2014 forum post says 75 ms).
- Epic's "Level Streaming Hitching Guide" body could not be fetched; what is used in section 7 comes from a search excerpt.

## 2. Unity Profiler: markers, recorders, counters, jobs, capture comparison

### Takeaway
Unity gives three levels: markers that vanish in release builds, a recorder API that reads built-in metrics even in release builds, and an offline analyzer that compares two captures statistically. The comparison tool is the part most small engines lack.

### Cited Findings
- `ProfilerMarker` sends only an integer id, whereas `Profiler.BeginSample` sends the full string. `Begin`/`End` are conditionally compiled away: "zero overhead in non-Development (Release) builds" [page, 6000.7] — [ProfilerMarker](https://docs.unity.com/en-us/engine/current/script-reference/unity/profiling/profilermarker)
- `Auto()` is not entirely compiled out, its cost being called negligible; the marker field itself still takes 8 bytes in release [excerpt, 6.6 manual] — [Adding profiler information](https://docs.unity3d.com/Manual/profiler-adding-information-code-intro.html)
- `ProfilerRecorder`: "You can use this API in Editor and Player builds, including Release Players." It has a fixed sample capacity, reports whether it wrapped, and lists available metrics through `ProfilerRecorderHandle.GetAvailable` [page] — [ProfilerRecorder](https://docs.unity.com/en-us/engine/current/script-reference/unity/profiling/profilerrecorder)
- Wait markers carry the diagnosis in their name: `Gfx.WaitForPresentOnGfxThread` (main thread waits for the render thread), `Gfx.WaitForCommands` (render thread starved, main thread is the bottleneck), `WaitForTargetFPS`, `JobHandle.Complete` (sync point), `Idle` (worker without work). While waiting on a job, the main thread may steal an unrelated one, whose time then appears under the wait [page] — [Profiler markers](https://docs.unity.com/en-us/engine/6000.6/manual/analysis/profiler/markers)
- Timeline "Show Flow Events" marks samples that schedule jobs or wait on them, dims unrelated samples, and draws arrows to the next and last item of a flow [excerpt] — [CPU module](https://docs.unity3d.com/6/Documentation/Manual/ProfilerCPU.html)
- Hierarchy (merged calls), Raw Hierarchy (not merged) and Inverted Hierarchy (grouped by marker, bottom-up) [excerpt] — [CPU module](https://docs.unity3d.com/6/Documentation/Manual/ProfilerCPU.html)
- Highlights module: the user sets a target frame rate, then CPU and GPU times are bars against that budget; frames over budget get a red (CPU) or yellow (GPU) mark [excerpt] — [Highlights module](https://docs.unity3d.com/Manual/ProfilerHighlights.html)
- Deep Profiling (instrument everything) "causes a large overhead" and skews results [excerpt] — [Unity manual](https://docs.unity3d.com/Manual/profiler-add-markers-code.html)

**Profile Analyzer (package 1.4)**
- Loads two captures (left blue, right orange). For each marker: left and right median, difference, absolute difference, percent difference, counts, count per frame, totals, depth, threads, GC allocations. Filters by thread, depth, name, parent marker; can select only the frames containing a marker [page] — [Compare view](https://docs.unity3d.com/Packages/com.unity.performance.profile-analyzer@1.4/manual/compare-view.html)
- Frame summary: min, lower quartile, median, upper quartile, max, histogram, box plot; "Select Median Frame" compares the typical frame of both captures; CSV export [excerpt] — [Analyzing multiple data sets](https://docs.unity3d.com/Packages/com.unity.performance.profile-analyzer@1.4/manual/analyzing-mulitple-datasets.html)

### Inferences
- Comparing **medians of many frames per marker**, sorted by absolute difference, is more reliable than comparing two hand-picked frames, and is simple to compute offline from exported spans.
- Naming waits by what is awaited is free and answers "CPU bound, GPU bound or starved" without a graph.
- Counters should be available in release builds; span detail may be compiled out or off.

### Gaps
- No official ns figure for a Unity marker found (two searches).

## 3. Minecraft and spark: what does the server world use, and why is spark the reference?

### Takeaway
Vanilla gives a live tick graph split into "work" and "idle", a ten-second report, and JFR events with one event per chunk stage. spark became the reference because it needs no setup, is always recording, filters to slow ticks only, and gives a link that anyone can open.

### Cited Findings

**Vanilla Minecraft (Java)**
- F3+2: left, last 240 frames; right, last 240 ticks, with min / average / max on top. Tick bars are stacked: idle until the next tick (green to red), miscellaneous (purple), scheduled tasks (light brown), main tick logic (dark red). F3+3: last 240 packets by size, and last 240 pings. F3+1: pie chart walked with number keys. Tick graph reworked in 1.20.5 (24w04a); keys changed in 1.20.2 [page] — [Minecraft Wiki, Debug screen](https://minecraft.wiki/w/Debug_screen)
- The debug profiler: F3+L, stops after 10 seconds. Output is a push/pop tree, `[03] tick(201/1) - 99.98%/39.57%`: percent of parent, then percent of the whole tick [excerpt] — [NeoForged docs](https://docs.neoforged.net/docs/misc/debugprofiler), [Forge docs](https://docs.minecraftforge.net/en/1.20.x/misc/debugprofiler/)
- `/jfr start|stop` records JVM events plus custom ones: packet received and sent (id, direction, address, size), network summary, region file read and write (position, compression), server tick time (**an average sampled each second, not one event per tick**), and **Chunk Generation: time taken by each individual chunk stage**. A JSON summary is written to the log and next to the `.jfr` file in `debug/` [read] — [Minecraft Wiki, /jfr](https://minecraft.wiki/w/Commands/jfr)
- The chunk generation event carries start, duration, thread, stack, block and chunk position, target status, level [page, 2023-11-28] — [Foojay](https://foojay.io/today/custom-events-in-the-blocky-world-using-jfr-in-minecraft/)
- Paper adds `/paper debug chunks` (JSON dump of loaded chunks into `debug/`) and can produce it automatically when its watchdog sees a long stall [excerpt] — [Paper commands](https://docs.papermc.io/paper/reference/commands/), [mirror of the commit](https://ayakael.net/mirrors/papermc/commit/2df432f6afd595ad6d56b09e46eec487b1ceb4f3)

**spark**
- Always on by default: a background sampling profiler starts with the server at a 10 ms interval; the last 60 windows of about 1 minute are kept (one hour), old ones pruned; stack depth capped at 300; viewer uploads capped at 10 MB [read] — [spark configuration](https://spark.lucko.me/docs/Configuration), [ProfilingWindowUtils.java](https://github.com/lucko/spark/blob/master/spark-common/src/main/java/me/lucko/spark/common/sampler/window/ProfilingWindowUtils.java)
- Each window also stores context: TPS, median and max tick time, process and system CPU, and **counts of players, entities, tile entities and chunks**, so a slow minute can be tied to load [read] — [WindowStatisticsCollector.java](https://github.com/lucko/spark/blob/master/spark-common/src/main/java/me/lucko/spark/common/sampler/window/WindowStatisticsCollector.java)
- On-demand profiler: default 4 ms interval, `--thread`, `--alloc` (default 512 KB), `--alloc-live-only`, `--timeout`, `--ignore-sleeping`, `--combine-all`, `--only-ticks-over <ms>`, `--comment`, `--save-to-file`; `/spark profiler open` opens the viewer live without stopping [page] — [Command usage](https://spark.lucko.me/docs/Command-Usage)
- `--only-ticks-over` mechanism: samples are taken all the time; when a tick ends, if it lasted longer than the threshold its [start, end] interval is queued, and a sample is kept only if its time falls in such an interval. **The filter is applied after the fact**, which is why it works for unpredictable spikes [read] — [ExceedingTicksFilter.java](https://github.com/lucko/spark/blob/master/spark-common/src/main/java/me/lucko/spark/common/sampler/async/ExceedingTicksFilter.java)
- Two-step recipe for spikes: first `/spark tickmonitor` to see them (default threshold +100 % over the average, or `--threshold-tick 50`), then `/spark profiler --only-ticks-over` with a value of 50 to 100 ms and always below the spikes (example: spikes over 300 ms, threshold 150) [page] — [Finding lag spikes](https://spark.lucko.me/docs/guides/Finding-lag-spikes)
- The tick monitor takes its baseline from 120 ticks at start (about 6 s), then reports each tick over the threshold with its increase over the average, and reports garbage collections beside the tick they fell in. The baseline is not updated afterwards [read] — [TickMonitor.java](https://github.com/lucko/spark/blob/master/spark-common/src/main/java/me/lucko/spark/common/monitor/tick/TickMonitor.java)
- Reports min, median, 95th percentile and max tick time, coloured green, amber or red [read] — [TPS and MSPT](https://spark.lucko.me/docs/guides/TPS-and-MSPT)
- Viewer: call tree, flat view (250 slowest, self or total time), flame graph, "sources" view (**cost per plugin or mod**), bookmarks stored in the URL, and community-written plain-language notes on methods and threads [page/read] — [Using the viewer](https://spark.lucko.me/docs/Using-the-viewer), [Info points](https://spark.lucko.me/docs/misc/Info-points)
- Why operators prefer it, in its own words: easy installation, no access to the machine, no port to open, output quickly viewed and shared, "laggy ticks" filter. Its own stated limits: a sampler does not count how many times something ran and is less friendly to non-programmers than the older instrumented Timings [read] — [spark vs others](https://spark.lucko.me/docs/misc/spark-vs-others)

### Inferences
- Four properties to copy: already recording when the problem happens, filter by slow tick, one shareable self-contained result, load context stored with it.
- A sampler and hand-placed spans answer different questions. Spans give counts and friendly names; the sampler finds the function nobody instrumented. spark's own comparison concedes both.
- Weakness to avoid: spark's fixed 6 s baseline. If it is measured during a quiet moment, everything later looks slow.
- Vanilla's chunk event records stage *durations* only. Nothing found in it records the **wait between stages**, which is often most of the latency.

### Gaps
- The spark viewer's source contains a metric graph and time-range selector (TPS, tick time, CPU, memory, ping, world), but no doc page describing it was found.
- No official text comparing adoption; "reference" is a community judgement.

## 4. Factorio, Roblox, Hytale, Naughty Dog, Bungie, Guerrilla, Godot, Superluminal, Optick, RAD Telemetry

### Takeaway
Shipped games keep the profiler inside the game, as a per-core timeline (Naughty Dog, Roblox) or as a text table of systems (Factorio). Since October 2026 commercial profilers also target Linux and AI agents.

### Cited Findings

**Factorio**
- `show-time-usage`: each line is `system: average / minimum / maximum` in ms per tick over the last 100 ticks, adjustable with `/perf-avg-frames 1000`, with indented sub-lines (Update > Game update > Entity manager...). Reading rule given to players: consistent slowness = look at the first column; stutter = look at the third [read] — [Factorio Wiki](https://wiki.factorio.com/Tutorial:Diagnosing_performance_issues)
- One line per mod under "Script update", with the warning that a mod also raises the cost of core systems indirectly. `show-entity-time-usage` splits by entity class: cost this tick and **number of active entities** [read] — [Factorio Wiki](https://wiki.factorio.com/Tutorial:Diagnosing_performance_issues)
- Other options: `show-gpu-time-usage`, `show-active-chunks`, `show-active-entities-on-chunk-counts`, `show-chunk-components` (costs drawn **on the map**) [read, names only] — [Debug mode](https://wiki.factorio.com/Debug_mode)
- Thread occupancy lesson, FFF-421 (2024-07-26): multithreading the electric network cut its time from 0.5 to 0.39 ms but raised CPU use from 0.5 % to 15 % with no overall gain; Intel VTune showed it was limited by memory throughput. Real save files are the benchmarks [page] — [FFF-421](https://factorio.com/blog/post/fff-421)
- FFF-215: updating trains, electricity and belts in parallel was slower than serial, blamed on cache invalidation between threads [read] — [FFF-215](https://factorio.com/blog/post/fff-215)
- FFF-364: belts grouped into independent sets and wake-ups merged in a fixed order: 4 ms to 1.6 ms, still deterministic [read] — [FFF-364](https://factorio.com/blog/post/fff-364)

**Roblox MicroProfiler**
- In-game overlay on Ctrl+F6, Ctrl+P pauses. Bar graph of frames coloured by diagnosis: orange = jobs longer than render, blue = render longer than jobs, red = render longer and GPU wait over 2.5 ms. Clicking a bar opens the thread timeline of that frame [page] — [MicroProfiler](https://create.roblox.com/docs/performance-optimization/microprofiler)
- Dump = one standalone HTML file that contains the viewer. A device can also be read from a browser at `IP:port/<frames>` [page] — [MicroProfiler](https://create.roblox.com/docs/performance-optimization/microprofiler)
- Live servers can be captured from the developer console: at most 60 frames, start delay at most 4 s, owner permissions needed [page] — [MicroProfiler](https://create.roblox.com/docs/performance-optimization/microprofiler)
- Flame graphs, differential flame graphs by dropping a second dump on the first, several dumps merged per side, "X-ray" shading of allocations (announced 2024-10-24) [page] — [Roblox DevForum](https://devforum.roblox.com/t/3226801)
- Captures can be analysed by the built-in assistant or through the Studio MCP server [page] — [MicroProfiler](https://create.roblox.com/docs/performance-optimization/microprofiler)
- Modes: timers table, counters (from startup, not only the captured frames), groups, threads [page] — [Modes](https://create.roblox.com/docs/performance-optimization/microprofiler/modes)

**Naughty Dog (GDC 2015, C. Gyrling)**
- Slide 51 is a screenshot of an **in-game overlay**: one lane per CPU core (6) plus GPU lanes, coloured nested job blocks on a ms ruler, two background colours for game logic and render logic, and a small frame-time box with average and max. The slide's text caption is "Lots of medium/small holes on cores" [read, I viewed the slide] — [slides PDF](https://swedishcoding.com/wp-content/uploads/2015/03/parallelizing_the_naughty_dog_engine_using_fibers.pdf)
- The view drove the key decision: critical path about 25 ms, but about 100 ms of work over 6 cores x 16.66 ms, so 60 fps was possible only by overlapping frames [read] — [slides PDF](https://swedishcoding.com/wp-content/uploads/2015/03/parallelizing_the_naughty_dog_engine_using_fibers.pdf)
- `FrameParams`: one record per displayed frame, passed through every stage, holding start and end timestamps of Game, Render, GPU and Flip; 16 records rotate, so the last 15 frames can be tracked [read] — [slides PDF](https://swedishcoding.com/wp-content/uploads/2015/03/parallelizing_the_naughty_dog_engine_using_fibers.pdf)
- Fibers are named after the current job and visible in debugger and core dumps [read] — same PDF

**Bungie, Guerrilla, Insomniac**
- Bungie: "almost every part of our engine" is a job graph (GDC 2015) [excerpt] — [GDC Vault](https://gdcvault.com/play/1022164/Multithreading). Nothing public found on its profiler.
- Guerrilla, "Streaming the World of Horizon Zero Dawn": separates frame jobs from non-frame jobs (streaming), which run in the idle time of frame jobs; claims full core occupancy [read; PDF created 2023-03-22] — [slides PDF](https://d3d3g8mu99pzk9.cloudfront.net/AstridHuntjens/Streaming%20the%20world%20of%20Horizon%20Zero%20Dawn.pdf). A text search of the 107 pages for profiling, latency and budget terms found **no streaming latency measurement**.

**Godot**
- Since 4.6 the build system supports Tracy and Perfetto as external profilers; docs exist for both [excerpt] — [4.6 dev 4](https://godotengine.org/article/dev-snapshot-godot-4-6-dev-4/), [Tracy page](https://docs.godotengine.org/en/4.6/engine_details/development/profiling/tracy.html), [Perfetto page](https://docs.godotengine.org/en/stable/engine_details/development/profiling/perfetto.html)

**Superluminal**
- Sampling profiler (8 to 40 kHz by platform) with a per-thread timeline; for each wait it shows the *blocking* stack and the *unblocking* stack and links threads. Rust symbols supported [read] — [Superluminal for Rust](https://superluminal.eu/applications/rust/)
- **Linux open beta and AI agent support (CLI and MCP) released 2026-10-14** [read] — [Version history](https://superluminal.eu/version-history/)
- Linux beta: kernel 5.10+, glibc 2.30+, Arch listed as supported, stack unwinding by eBPF without frame pointers, kernel symbols; **the instrumentation API is not implemented yet on Linux**; 60-day trial during the beta [read] — [Superluminal for Linux](https://superluminal.eu/applications/linux/)
- Personal non-commercial licence 59 EUR perpetual with one year of updates; business 289 EUR per seat and year [read] — [Pricing](https://superluminal.eu/pricing/)
- Agent support on the stable channel analyses captures only; recording by an agent is on the Insider channel; free with a seat for a 6-month launch period, later limits not decided [read] — [Superluminal AI](https://superluminal.eu/applications/ai/)

**Optick, RAD Telemetry**
- Optick: instrumentation, context switches (FTrace on Linux), sampling (Windows), GPU counters for D3D12 and Vulkan [excerpt] — [Optick README](https://raw.githubusercontent.com/bombomby/optick/master/README.md)
- RAD Telemetry: over a million zones per second, live view, plots, capture masks to select code sections, and lock view: hovering a wait flashes the thread that holds the lock [excerpt] — [Telemetry features](https://radgametools.com/telemetry/features.html)

**Hytale**
- Operators use community tools: spark's port, Nodecraft's Flare (also based on async-profiler), and others; default 30 ticks per second [excerpt] — [spark on CurseForge](https://www.curseforge.com/hytale/mods/spark), [Nodecraft on Flare](https://nodecraft.com/blog/development/introducing-flare-hytale-server-performance-profiler)
- A built-in `/world perf` command showing ticks per second, with a graph, is described by third-party references only [excerpt] — [hytalecommands.com](https://www.hytalecommands.com/world)

### Inferences
- The same two-level pattern everywhere: a strip of frames where the bad one stands out, then a per-thread timeline of that one frame.
- Colouring the frame bar by *diagnosis* rather than by duration (Roblox) saves the first minute of every investigation.
- Occupancy is a separate question from time: Naughty Dog found holes to fill, Factorio found busy threads that gained nothing. Show both the busy share per worker and the throughput; high occupancy alone proves nothing.
- Averages over a visible window with min and max (Factorio) are the cheapest useful in-game text panel.

### Gaps
- Factorio: no documented "multithread occupancy" debug option was found; I could not confirm that it exists.
- Hytale: no official profiling documentation or engineering article found.
- Bungie and Insomniac: no public description of their job profilers found.
- Optick: no evidence found for automatic spike capture. RAD Telemetry: current release status not verified.

## 5. Hitch hunting: ring-buffer "flight recorder" captures, thresholds and rate limits

### Takeaway
All mature systems record continuously into a bounded memory ring and save it *after* a trigger. Agreed practice: window of about twice the event, a delay after the trigger, a cooldown, a cap on the number of dumps, and an absolute threshold tied to the budget rather than only a relative one.

### Cited Findings

| System | Ring | Trigger | Limits |
|---|---|---|---|
| Unreal Trace tail | 4 MB default | manual snapshot command | size |
| Go 1.25 flight recorder | `MinAge`, `MaxBytes` (defaults 10 s, 10 MiB) | your code | example: once only |
| Perfetto | ring buffer per config | named trigger | per 24 h, probability, delay |
| Android ProfilingManager | system-sized ring | ANR, kills, "fully drawn" | quotas, cooldown |
| JDK Flight Recorder | continuous recording | dump on demand or exit | per-event threshold |
| spark | 60 windows of 1 min | slow tick filter | history size |

- Go (blog of 2025-09-26): `MinAge` about 2x the time window of the event (5 s timeout: 10 s); a busy service makes a few MB up to about 10 MB of trace per second; the example takes a snapshot when a request passes 100 ms, with `MinAge` 200 ms and 1 MiB, in a separate goroutine, under `sync.Once` so only the first slow request writes a file. The cause (a lock held through a deferred unlock) was found by following flow arrows out of the gap [page] — [Go blog](https://go.dev/blog/flight-recorder)
- Go defaults: 10 s and 10 MiB; `MaxBytes` wins over `MinAge` [excerpt] — [flightrecorder.go](https://go.dev/src/runtime/trace/flightrecorder.go)
- Perfetto `STOP_TRACING`: record into a ring, stop `stop_delay_ms` after the trigger. `CLONE_SNAPSHOT`: copy the ring after the delay **while recording continues**, for Perfetto v38+ and Android 15+. `max_per_24_h` caps files in a rolling day; `skip_probability` is applied before that cap so that frequent triggers do not dominate [read] — [trace_config.proto](https://github.com/google/perfetto/blob/main/protos/perfetto/config/trace_config.proto)
- Perfetto data rates are typically 1 to 4 MB/s; 16 MB holds roughly 4 s [page] — [Trace configuration](https://perfetto.dev/docs/concepts/config)
- Android 16+: "Starting a trace only after the system detects the ANR misses the blocking work that caused it", so triggers save a snapshot of a background ring. Background traces run at random intervals, not constantly, to limit overhead. Two trigger types that need a start (cold start, out of memory) begin a new capture instead [read] — [Trigger-based capture](https://developer.android.com/topic/performance/tracing/profiling-manager/trigger-based-capture)
- Android rate limits: quotas by *resource cost* over rolling windows, per app and per device, plus an optional per-trigger cooldown in hours so one noisy trigger cannot use the quota. A throttled trigger is dropped silently, only visible in a debug dump. A local switch disables the limiter for app-driven requests, but per-trigger cooldowns still apply [read] — [Rate limiting](https://developer.android.com/topic/performance/tracing/profiling-manager/will-my-profile-always-be-collected)
- JFR: `default.jfc` is recommended for continuous recording, "typically, less than 1% overhead" [excerpt] — [JFR configurations](https://docs.oracle.com/en/java/javase/24/jfapi/flight-recorder-configurations.html). An event threshold drops events shorter than a duration, which keeps volume low [excerpt] — [Event threshold](https://docs.oracle.com/en/java/javase/22/jfapi/event-threshold.html)

**Thresholds in use**
- Android JankStats: a frame is jank beyond 2x the refresh period (`jankHeuristicMultiplier = 2.0`); 0 marks every frame, "to verify correct instrumentation behavior" in tests [read] — [JankStats.kt](https://android.googlesource.com/platform/frameworks/support/+/refs/heads/androidx-main/metrics/metrics-performance/src/main/java/androidx/metrics/performance/JankStats.kt)
- Android vitals: slow over 16 ms, frozen over 700 ms, not responding over 5 s [excerpt] — [Slow rendering](https://developer.android.com/topic/performance/vitals/render)
- spark: +100 % over average, or an absolute 50 ms tick [page] — [Finding lag spikes](https://spark.lucko.me/docs/guides/Finding-lag-spikes)
- Roblox: red when GPU wait exceeds 2.5 ms [page] — [MicroProfiler](https://create.roblox.com/docs/performance-optimization/microprofiler)

**Attribution of a bad frame**
- Android FrameTimeline draws *expected* and *actual* tracks per app and links app and compositor slices by a frame token. Each bad frame gets a cause: app deadline missed, buffer stuffing (no drop but added latency), compositor CPU or GPU deadline, display driver, prediction error; colours separate "my fault" (red) from "someone else's" (yellow) [page] — [FrameTimeline](https://perfetto.dev/docs/data-sources/frametimeline)

### Inferences
- Suggested starting rule, derived from the above and **not** from one source: trigger when a frame exceeds 2x its target period **and** an absolute floor, or a tick exceeds its budget; keep 5 to 10 s; wait 0.5 to 1 s after the trigger; at most one dump per 30 to 60 s and a small number per session; keep the N worst instead of the first N; always count and show the suppressed ones.
- Android's silent drop is a trap: a developer must see "3 dumps suppressed by the cooldown".
- A manual "dump the last seconds now" key covers what no threshold catches ("it felt wrong").
- Ring data must stay decodable after wrapping: names and thread tables must be kept outside the ring (Unreal's "important" events).
- Writing the dump on the slow thread would create a second hitch: hand it to another thread, as the Go example does.
- The first dump after startup is nearly always loading: arm the trigger only after warm-up.

### Gaps
- No source gives a justified optimum for the cooldown; values are policy.
- No Unity feature equal to a hitch-triggered dump was found.

## 6. Following one item across threads and stages: models and statistics

### Takeaway
Three models exist: flow arrows between slices sharing an id, one async track per item with a child slice per stage, and a task record with timestamps per state. For a pipeline with fixed stages the per-item record is the best source; arrows and tracks are only its display.

### Cited Findings
- **Flow events** (Perfetto): two or more events carry the same id, the last is marked terminating; the UI draws arrows when one is selected [page] — [Track events](https://perfetto.dev/docs/instrumentation/track-events)
- **Async tracks** (Perfetto): for work that begins and ends on different threads, use a track identified by the request id [page] — [Track events](https://perfetto.dev/docs/instrumentation/track-events)
- Chromium's guidance warns against async events for short-lived debug work: they take much vertical space and nesting can mislead. It recommends named tracks in a hierarchy, and instant events joined by flows for object lifetimes [excerpt] — [Chromium trace best practices](https://chromium.googlesource.com/chromium/src.git/+/HEAD/docs/trace_events.md)
- **Per-state timestamps** (Unreal Tasks): six states, each relative to the previous [page] — [Task Graph Insights](https://dev.epicgames.com/documentation/en-us/unreal-engine/task-graph-insights-in-unreal-engine-5)
- **Per-frame record** (Naughty Dog `FrameParams`): start and end per stage in a structure that travels with the data [read] — [slides PDF](https://swedishcoding.com/wp-content/uploads/2015/03/parallelizing_the_naughty_dog_engine_using_fibers.pdf)
- **Best worked example: Chrome's EventLatency.** One input event becomes one parent slice, with one child per *interval between two milestones*, named `AToB`. The description table separates processing (`RendererCompositorProcessing`) from **queueing** (`RendererCompositorQueueingDelay`, `RendererMainFinishedToCommit`), and has **termination stages** for events dropped or merged (`...ToTermination`), "a dropped frame, or just a normal coalescing" [read] — [event_latency_description.sql](https://chromium.googlesource.com/chromium/src/base/+/HEAD/tracing/stdlib/chrome/event_latency_description.sql)
- Unity: flow arrows from the scheduling sample to the job to the sample that waits for it [excerpt] — [CPU module](https://docs.unity3d.com/6/Documentation/Manual/ProfilerCPU.html)
- Statistics shown: Unreal Timers give count, min, average, median, max [page] — [Timers tab](https://dev.epicgames.com/documentation/en-us/unreal-engine/using-the-timers-and-counters-tabs-in-unreal-insights-for-unreal-engine); Unity's analyzer gives quartiles and histogram [excerpt] — [Profile Analyzer](https://docs.unity3d.com/Packages/com.unity.performance.profile-analyzer@1.4/manual/analyzing-mulitple-datasets.html); spark gives median and 95th percentile [read] — [TPS and MSPT](https://spark.lucko.me/docs/guides/TPS-and-MSPT). None of the engine tools read here shows percentiles **per pipeline stage** ready-made.

### Inferences
- Model for a chunk, following EventLatency: milestones `wanted, requested, generation started, generated, lit, sent, received, mesh queued, mesh started, meshed, uploaded, first drawn`; intervals named by both ends, so waits are visible; explicit endings for `cancelled (left the area)`, `superseded by an edit`, `evicted`. Without endings, abandoned chunks either vanish or distort the percentiles.
- The key must include position **and** a request generation: the same chunk is meshed again after each edit, and arrows by position alone join unrelated work.
- Client and server clocks differ: compute each side's intervals locally and join them by id and round-trip estimate, rather than subtract the clocks.
- Show per stage: count, median, p95, max, share of total latency, queue depth now, and arrival versus completion rate. By Little's law (items in system = rate x time), queue depth and rate give a check on the measured wait.
- Aggregate all items cheaply with histograms, and keep full spans only for a sample and for the slowest ones. Thousands of arrows are unreadable.

### Gaps
- No tool documentation was found that names a "critical stage" of a streaming pipeline automatically.

## 7. Streaming voxel or open-world engines: how do they measure time-to-visible and backlog?

### Takeaway
Published practice is thin. Engines expose queue sizes, dropped loads, rates and per-stage cost; I found no published p95/p99 "time from wanted to visible" from a voxel engine. The metric must be designed, not copied.

### Cited Findings
- **Voxel Tools for Godot (Zylann)** has the most complete public counters. Per terrain: time to detect required blocks, request loads, process load responses, request mesh updates, process mesh responses (microseconds), `remaining_main_thread_blocks`, `dropped_block_loads`, `dropped_block_meshs`, `updated_blocks`, `blocked_lods` [read] — [VoxelLodTerrain.xml](https://github.com/Zylann/godot_voxel/blob/master/doc/classes/VoxelLodTerrain.xml)
- Its engine-wide `get_stats()` returns **pending tasks by kind** (streaming, meshing, generation, main thread, GPU), active threads against thread count, the **name of the task on each thread**, and memory pools [read] — [VoxelEngine.xml](https://github.com/Zylann/godot_voxel/blob/master/doc/classes/VoxelEngine.xml)
- `is_area_meshed()` returns true once an area was processed, even if it holds no mesh: "processed and empty" differs from "not processed" [read] — same files
- Main-thread work has a per-frame budget (default about 8 ms), the rest being carried to later frames. Its author used Tracy to find that freeing many buffers at the end of the frame caused a spike [page] — [Voxel Tools, Performance](https://voxel-tools.readthedocs.io/en/latest/performance/)
- **Minecraft**: one JFR event per chunk stage (section 3) [read] — [Minecraft Wiki, /jfr](https://minecraft.wiki/w/Commands/jfr)
- **Voxy World Gen V2** (mod) overlay: run state, completed / skipped / remaining chunks, active tasks, chunks per second as a rolling 10-second average, estimated time left, and a "throttled" state when it protects the tick rate [excerpt, unofficial docs] — [Voxy World Gen V2](https://www.mintlify.com/kamp0010/voxy_worldgen_v2)
- **Veloren**: chunk generation time is "highly variable", and slow generation has a disproportionate effect on perceived latency since many systems wait for it; it benchmarks render time per chunk **per site type** (from 125 us to 3.3 ms before a fix, under 1 ms after) [page] — [This Week in Veloren 178](https://veloren.net/devblog-178)
- **Unreal World Partition** judges streaming by *distance*: it compares the distance from the player to the nearest unloaded blocking cell and can block the game when too slow (`wp.Runtime.BlockOnSlowStreamingRatio`). Debug views: `wp.Runtime.ToggleDrawStreamingPerfs`, `wp.Runtime.ToggleDrawStreamingSources`; `wp.Runtime.MaxLoadingStreamingCells` default 4 [excerpt] — [Hitching guide](https://dev.epicgames.com/community/learning/tutorials/qpll/unreal-engine-level-streaming-hitching-guide), [World Partition](https://dev.epicgames.com/documentation/unreal-engine/world-partition-in-unreal-engine?lang=en-US)
- Newer Unreal versions show each level load as a trace region `Load: {LevelName}`; until 5.7 it was only a bookmark at the request [excerpt] — [Hitching guide](https://dev.epicgames.com/community/learning/tutorials/qpll/unreal-engine-level-streaming-hitching-guide)
- **Guerrilla** uses two hulls around the player, one to load and one to activate [read] — [slides PDF](https://d3d3g8mu99pzk9.cloudfront.net/AstridHuntjens/Streaming%20the%20world%20of%20Horizon%20Zero%20Dawn.pdf)

### Inferences
- Two complementary metrics: *time from wanted to first drawn* (percentiles, by distance ring) and *distance to the nearest missing chunk in the view* (one number per frame). The second is what a player perceives and needs no per-item tracking.
- "Dropped" counters matter as much as "done": work computed and then thrown away is invisible in throughput figures.
- Generation, light and mesh cost should be grouped by content type (biome, density), as Veloren does; one global average hides the expensive kind.
- Rates need a stated window and must exclude skipped items. One pregenerator's release notes report a resumed run showing thousands of chunks per second, then a few dozen [excerpt] — [Chunksmith](https://modrinth.com/mod/chunksmith/version/25sJT05u)

### Gaps
- No voxel engine or AAA talk found with a published time-to-visible distribution. "I found none" after three searches is not proof that none exists.
- No official Distant Horizons or C2ME text on how their figures are computed was found.

## 8. Ranked ideas: which answer real questions fastest, for an engine made by one developer?

### Takeaway
Do first what makes the evidence exist when the problem happens (ring and trigger), then what names the culprit stage (per-chunk milestones), then what proves a fix (statistical comparison). Build no timeline viewer: export to an existing one.

### Cited Findings
The ideas rest on sections 1 to 7; key supports are repeated here.

| # | Idea | Question answered | Model | Cost (my estimate) |
|---|---|---|---|---|
| 1 | Always-on ring with a dump on slow frame or tick, plus a manual key | "What happened just then?" | [Go](https://go.dev/blog/flight-recorder), [Perfetto](https://github.com/google/perfetto/blob/main/protos/perfetto/config/trace_config.proto), [Unreal tail](https://dev.epicgames.com/documentation/unreal-engine/trace-in-unreal-engine-5) | medium |
| 2 | Per-chunk milestones: wait and work per stage, with drop reasons | "Why do chunks arrive late, and which stage?" | [Chrome EventLatency](https://chromium.googlesource.com/chromium/src/base/+/HEAD/tracing/stdlib/chrome/event_latency_description.sql), [Unreal Tasks](https://dev.epicgames.com/documentation/en-us/unreal-engine/task-graph-insights-in-unreal-engine-5) | medium |
| 3 | One verdict line: which of main, render, GPU, workers, network or tick limits now | "Where do I look first?" | [stat unit](https://dev.epicgames.com/documentation/en-us/unreal-engine/stat-commands-in-unreal-engine), [Roblox colours](https://create.roblox.com/docs/performance-optimization/microprofiler) | low |
| 4 | Queue table: pending, active, done per second, dropped, by task kind | "Is it a backlog? Growing?" | [Voxel Tools](https://github.com/Zylann/godot_voxel/blob/master/doc/classes/VoxelEngine.xml) | low |
| 5 | Comparison of two captures by median per span, sorted by absolute difference | "Did my change help? What got worse?" | [Unity Profile Analyzer](https://docs.unity3d.com/Packages/com.unity.performance.profile-analyzer@1.4/manual/compare-view.html), [Roblox diff](https://devforum.roblox.com/t/3226801) | low to medium |
| 6 | In-game table of systems: average / min / max over N ticks, with item counts | "Which system costs, always or in spikes?" | [Factorio](https://wiki.factorio.com/Tutorial:Diagnosing_performance_issues) | low |
| 7 | Context stored in each capture: players, entities, chunks, position, settings, build, seed | "Why was that minute slow? Can I replay it?" | [spark windows](https://github.com/lucko/spark/blob/master/spark-common/src/main/java/me/lucko/spark/common/sampler/window/WindowStatisticsCollector.java) | low |
| 8 | Text or JSON summary for each capture, readable by an AI agent or a script | "Tell me the cause without opening a viewer" | [Minecraft JFR summary](https://minecraft.wiki/w/Commands/jfr), [Unreal export](https://dev.epicgames.com/documentation/en-us/unreal-engine/using-the-timers-and-counters-tabs-in-unreal-insights-for-unreal-engine), [Superluminal AI](https://superluminal.eu/applications/ai/) | low |
| 9 | Channels switched at runtime, cheap ones on by default | "More detail here, without a rebuild" | [Unreal channels](https://dev.epicgames.com/documentation/unreal-engine/trace-in-unreal-engine-5) | low to medium |
| 10 | Bookmarks and regions: teleport, world load, block edit, settings change | "What was the game doing?" | [Unreal](https://dev.epicgames.com/documentation/unreal-engine/trace-in-unreal-engine-5) | very low |
| 11 | Sampling profiler kept to slow ticks, for code without spans | "What is in the part nobody instrumented?" | [spark filter](https://github.com/lucko/spark/blob/master/spark-common/src/main/java/me/lucko/spark/common/sampler/async/ExceedingTicksFilter.java); external: [Superluminal Linux beta](https://superluminal.eu/applications/linux/) | external tool |
| 12 | Worker lanes: busy, idle and waiting per core over one frame | "Are the cores used? Where are the holes?" | [Naughty Dog](https://swedishcoding.com/wp-content/uploads/2015/03/parallelizing_the_naughty_dog_engine_using_fibers.pdf) | high in game, free in an external viewer |
| 13 | Debug map: chunks coloured by stage or cost | "Where is it slow?" | [Factorio options](https://wiki.factorio.com/Debug_mode), [Unreal World Partition](https://dev.epicgames.com/documentation/unreal-engine/world-partition-in-unreal-engine?lang=en-US) | medium |
| 14 | Cost per mod or pack | "Which mod is slow?" | [Factorio](https://wiki.factorio.com/Tutorial:Diagnosing_performance_issues), [spark sources view](https://spark.lucko.me/docs/Using-the-viewer) | later, when mods run code |

### Inferences
- **Order of work**: 3, 4, 6, 10 are one low-cost family (counters and markers) and give an immediate gain; 1, 2, 7, 8 together form the "professional" core; 5 makes every later optimisation provable.
- **Loss of time in compile, test and profile cycles** is attacked mostly by 1, 8 and 9: one session yields evidence for many questions, with no rebuild to add detail.
- **Not worth building alone**: a timeline viewer, a sampling profiler, a GPU profiler, a fleet-wide telemetry service. Godot's choice to integrate Tracy and Perfetto instead of extending its own ([4.6 dev 4](https://godotengine.org/article/dev-snapshot-godot-4-6-dev-4/)) supports this.
- **Traps to design against**: a profiler that causes hitches (dump off-thread, bounded memory); dumps silently suppressed; averages hiding spikes; occupancy taken for throughput (Factorio); a fixed baseline taken at a quiet moment (spark); per-item arrows by the thousand; a debug port open in released builds (Epic's advice on `UE_TRACE_ALLOW_TCP_CONTROL`).
- **Server variant**: the same ring with ticks in place of frames. A remote capture must require the operator role and be bounded in length, as Roblox does (60 frames, owner only).

### Gaps
- Costs in the table are my estimates, without a source.
- Which ideas already exist in the target engine was outside this assignment and must be checked before planning.
- Overheads were not measured; only JFR publishes a figure (under 1 %).
