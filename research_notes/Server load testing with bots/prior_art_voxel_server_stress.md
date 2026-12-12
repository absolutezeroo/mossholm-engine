# Prior art: load testing voxel and sandbox game servers with bots, and the player counts they reach

Scope: what existing projects (Rust first) use to drive bots and stress tests, what they measured, which limits they hit and how they fixed them. Research date: 2026-12-12. Constraint for the reader: this project copies ideas only, never code. Licences are noted where reuse might be tempting; a licence marked "unverified" was not re-checked in this session.

## Veloren (Rust voxel RPG): tools, player counts, bottlenecks

### Takeaway
Veloren has no published bot-swarm stress test that I could find. Its scaling data comes from human "release parties" (53, 112, 133, 181, then about 400 concurrent players), measured with always-on Prometheus metrics and Tracy spans. The recurring bottlenecks were single-threaded server-event handling, message handling, entity sync (not parallelised) and bandwidth. At about 400 players the 30 Hz server fell to about 5 ticks per second.

### Cited Findings
- Server tick rate is 30 Hz (33.3 ms budget). At the 0.7 release party (peak 53 concurrent players) the average tick was about 280 ms. Per-system breakdown: message handling 80 ms, handle server events 60 ms (single-threaded, "a bottleneck"), terrain 42 ms, state tick (incl. physics) 35 ms, entity sync 35 ms, new connections 10 ms, terrain sync 7 ms. Post dated 2020-11-09 — [This Week In Veloren 93](https://veloren.net/blog/devblog-93/)
- Fixes listed in that post: new connections moved to a separate thread, so long TCP disconnects no longer stall the game loop; message handling roughly halved; terrain more than 2x faster; clock rewritten. The old clock averaged out slow ticks, so one lag spike caused about 2 s of alternating fast and slow ticks. The new clock keeps tick length constant and simply resumes after a spike, and sleeps most of the wait then busy-waits the last ~0.2 ms to hold 33 ms — [TWiV 93](https://veloren.net/blog/devblog-93/)
- Instrumentation: every veloren-server runs a Prometheus exporter "with almost no performance cost". Metrics include players connected, chunks loaded, entities, incoming chunk requests, per-player network stats and tick time, viewed in Grafana. Tracy support (by imbris) gives per-system and per-function tick timings with custom spans — [TWiV 93](https://veloren.net/blog/devblog-93/)
- 0.8 release party: peak 112 players; the server had 128 GB RAM but used about 5 GB (search snippet of a devblog; not opened) — [search result pointing to Veloren devblogs / planet.freegamedev.net](https://planet.freegamedev.net/?p=3406)
- 0.10 goal: beat the previous record of 133 concurrent players (search snippet) — [planet.freegamedev.net aggregation](https://planet.freegamedev.net/?p=149537)
- 0.11 release party (post dated 2021-09-13): 181 concurrent players, the largest yet, on a 48-core Hetzner compute server (the previous party ran on 32 cores) — [This Week In Veloren 137](https://veloren.net/blog/devblog-137/)
  - Earlier parties had hit deadlocks when players connected and a per-tick "snowball" slowdown; neither happened at 0.11, and the server "was still operating nominally".
  - Terrain (523 ms) and physics (252 ms) are summed across all cores and parallelise well.
  - The largest remaining problem was entity sync, "not parallelized properly", whose cost grew over the party. Peak egress was about 40 MB/s, roughly a third of a gigabit link, and shared cloud uplinks were expected to cap below that.
- September 2022: 400 concurrent players, "we need to cap here for now". The average player count rose from 100 to 200, and the server was simulating 5 ticks per second instead of the regular 30 (the tick figure comes from the search-engine summary of the tweet thread; only the first tweet's text was visible) — [Veloren on X, 2022](https://x.com/velorenproject/status/1566570724780871682)
- A third-party document repeats "53 players averaged ~280 ms tick". This matches TWiV 93, but the document itself is secondary — [voxelforge decision brief (GitHub)](https://github.com/bagidea/voxelforge/blob/main/docs/decision-brief-voxel-stack.md)

### Inferences
- The Veloren curve (30 Hz holding at 181 players on 48 cores, then collapsing to 5 Hz at ~400) is the most relevant real-world data point for a Rust ECS voxel server. Reaching 1000 needs entity sync and interest management that are parallel and budgeted, not just more cores.
- Lessons that transfer directly to the bot harness:
  - keep connection and handshake work off the tick thread;
  - use a fixed-step clock that does not "catch up" after a spike;
  - export per-system tick timings and per-client bytes all the time, not only when profiling;
  - test joins in bursts, because Veloren's deadlocks and snowball effects appeared at connection spikes.
- Veloren tested with humans at parties. A bot harness can reproduce these spikes on demand, which is the gap it fills.

### Gaps
- I could not confirm whether Veloren ships a bot or swarm binary under `client/src/bin`: GitLab rendered the tree via JavaScript and returned nothing. Check the repository directly; from memory there is a "botclient"/"swarm" binary, but that is not verified.
- No post-2022 release-party figures were found (0.17 party announced 2024-12-28, no count retrieved).
- Licence: Veloren is GPL-3.0 (unverified this session). Copy ideas only.

## Valence, Pumpkin and other Rust Minecraft servers: stress tools and numbers

### Takeaway
The Rust Minecraft servers ship simple connection-flood stressers: Valence `tools/stresser` (`--count 1000`, marked incomplete) and Pumpkin's `botmark`. They also ship synthetic server-side examples such as Valence's `bench_players`. None of them publishes a rigorous bot benchmark with behaviour. Their published numbers are idle RAM and connection counts, not tick time under realistic load.

### Cited Findings
- Valence `tools/` contains `dump_schedule`, `packet_inspector`, `playground` and `stresser` — [valence-rs/valence tools](https://github.com/valence-rs/valence/tree/main/tools)
- The stresser README calls it "A Minecraft client for testing server performance under heavy load (Incomplete)". Usage: `cargo run --example bench_players` on the server side, then `cargo run -p stresser -- --target 127.0.0.1:25565 --count 1000`. The page does not say what the bots do after connecting — [valence stresser](https://github.com/valence-rs/valence/tree/main/tools/stresser)
- Pumpkin's GitHub organisation has `botmark`, "a tool to stress test Minecraft servers by simulating numerous bot connections". Per the search summary, the official test setup found was 9 clients on one machine, all standing still, which does not represent real player load (secondary summary, not opened) — [awesome.ecosyste.ms entry for Pumpkin-MC/botmark](https://awesome.ecosyste.ms/projects/github.com%2Fpumpkin-mc%2Fbotmark)
- Pumpkin's own benchmark page warns that the comparison is unfair because Pumpkin "has far fewer features" — [Pumpkin benchmarks](https://snowiiii.github.io/Pumpkin-Website/about/benchmarks.html)
- An independent review says Pumpkin makes "the most convincing performance argument" of the alternative servers, but is "not a server you can promise your players" — [Botmonster review](https://botmonster.com/self-hosting/pumpkin-minecraft-server-in-rust-status/)
- A hoster's figures (about 100 MB idle RAM for Pumpkin vs about 1.4 GB Paper vs about 1.8 GB Vanilla) are marketing — [respawnhost](https://respawnhost.com/en/pumpkin-minecraft-server-hosting/)
- ReSplatted, a Rust Minecraft stress tool, claims 1000 concurrent bot connections to a local server using about 16.5 MB RAM on the bot side (self-reported, unverified) — [hthug06/ReSplatted](https://github.com/hthug06/ReSplatted)
- SwarmBot (Rust) claims "hundreds of bots off of a 2015 laptop with under 10% CPU" (self-reported) — [lib.rs swarm-bot](https://lib.rs/crates/swarm-bot)
- dodoflix/minecraft-stress-tester reports server-impact metrics (estimated TPS, latency, throughput), not just connection counts — [dodoflix/minecraft-stress-tester](https://github.com/dodoflix/minecraft-stress-tester)

### Inferences
- In Rust, cheap async bots (one tokio task per bot, no rendering, no meshing) let one machine drive about 1000 connections. Bot-side cost is therefore not the limit if the bot client is a protocol-level client rather than a headless game client.
- The weakness shared by all of these tools is idle or standing bots. A useful harness needs behaviour profiles: walk, spread out to force chunk streaming, break and place blocks, chat. It also needs to read the server's own tick metrics, as the dodoflix and Meterstick approaches do (see the Minecraft Java section).

### Gaps
- I found no published Valence or Pumpkin tick-time numbers at 100 or 1000 bots, nor a write-up of bottlenecks such as packet encoding or chunk sending from these projects.
- Feather is archived (from memory, not checked). Horizon was not searched in this pass; the project memory already covers it, and it is LGPL, ideas only.
- Licences: Valence is MIT (unverified). Pumpkin's licence was not verified (check before reading code).

## Minecraft Java ecosystem: bots, Paper/Folia large tests, bottlenecks at 100 to 1000 players

### Takeaway
The best public evidence comes from three sources:
- Academic benchmarks (Yardstick, Meterstick): emulated players saturate vanilla-like servers at roughly 200 to 300 players, entity ticking dominates tick time, and cloud VMs add large variance.
- Folia's regionised-multithreading tests: about 330 players on a Paper team test, and 1000 humans on a Ryzen 7950X3D in June 2023 with view-distance 8 and simulation-distance 5.
- Practical bottlenecks reported there: chunk generation (pre-generate the world), Netty egress bursts (2 Gbps peaks), region-thread saturation and GC allocation rate.

### Cited Findings
- **Folia 1000-player test (2023-06-18), real players, not bots** — [Cubxity: Breaking the Limits](https://cubxity.dev/blog/folia-test-june-2023)
  - Setup:
    - Hardware: Hetzner AX102, Ryzen 9 7950X3D (16C/32T), 128 GB DDR5, 10 Gbps NIC; Minecraft 1.20.1 on Folia, OpenJDK 21 with Shenandoah.
    - view-distance=8, simulation-distance=5; 49 teams of about 20 players; players placed in the least-occupied region.
    - Initial thread split: Netty 6, region threads 6, chunk IO 2, chunk worker 1, GC 3. After the crash: Netty 10 and region threads 12.
  - Results:
    - Reached 1000 players, then crashed (likely a bug in their custom patch).
    - About 630 players then held a constant 20 TPS.
    - CPU use was roughly 10 to 14 of 32 logical cores; all 6 region threads were saturated.
    - Unfreezing everyone at once caused about a minute of lag with outbound traffic peaking near 2 Gbps.
    - At 1000 players: heap allocation peaked about 7.9 GB/s, median GC pause about 3 ms.
    - Enabling chat kicked everyone (cause unconfirmed).
  - Monitoring: UnifiedMetrics, node_exporter, VictoriaMetrics, Grafana, VisualVM, with the world pre-generated by Chunky.
- Folia's FAQ:
  - Pre-generate the world so that the number of chunk-system worker threads needed "is reduced greatly". Without pre-generation, even 16 threads left chunk generation slow at about 300 players.
  - Rough sizing from a test that peaked at about 330 players, with a pre-generated world: about 4 Netty IO threads, 3 chunk IO threads and 2 chunk workers per 200 to 300 players.

  [PaperMC/Folia README](https://github.com/PaperMC/Folia)
- A Paper team member reported about 327 players at peak on an early Folia build, without generating chunks (via search summary of the HN thread) — [HN: Testing a 1000 player Minecraft server with Folia](https://news.ycombinator.com/item?id=36488461)
- **Meterstick (ICPE 2023, arXiv 2112.06963)**: player emulation adapted from Yardstick — [Meterstick technical report (ar5iv)](https://ar5iv.labs.arxiv.org/html/2112.06963)
  - Method:
    - Default workload: 25 bots moving randomly in a 32x32 area ("bounded random").
    - Response time is measured by a bot sending a chat message and timing its echo.
    - Environment workloads: TNT, farms, lag machines.
  - Metrics:
    - Application: tick duration and distribution, plus an "Instability Ratio".
    - System: CPU, memory, threads, disk and network I/O, sampled at 2 Hz.
  - Results:
    - Entity computation was most of the non-idle tick time (vanilla: 97.5% control, 91.7% farm, 97.0% TNT).
    - Some workloads overloaded servers to 58x the normal tick duration.
    - Cloud VMs raised the variability IQR 1.39x to 15.44x compared with the self-hosted DAS-5 cluster.
    - The "recommended" 2-vCPU node was insufficient, and 8 vCPUs were needed to keep the mean tick under 50 ms.
    - Vanilla's maximum response time was 679 ms in the control workload, 7.4x the 118 ms "unplayable" threshold.
- Meterstick cites Yardstick (ICPE 2019) as showing that Minecraft-like scalability is limited to roughly 200 to 300 players "under favorable conditions", and criticises it for not measuring variability ("optimistic results") — [Meterstick (ar5iv)](https://ar5iv.labs.arxiv.org/html/2112.06963); [Yardstick paper PDF](https://research.spec.org/icpe_proceedings/2019/proceedings/p243.pdf)
- The Yardstick tooling lives on as a Python package; "Pamuk succeeded Yardstick" — [yardstick-benchmark on PyPI](https://pypi.org/project/yardstick-benchmark/0.1.0/)
- Community advice: chunk generation alone "isn't really that great of a benchmark of real world usage"; use bots doing realistic tasks — [Admincraft thread](https://www.answeroverflow.com/m/1322025069555224669)

### Inferences
- Several patterns transfer directly:
  - pre-generated vs fresh-world runs as separate scenarios;
  - a burst-movement scenario (everyone moves at once) for egress spikes;
  - echo-based response time, a cheap end-to-end latency probe that a bot can run;
  - tick-duration distribution and variance, not just the mean;
  - self-hosted runs for comparable numbers, since cloud variance is large.
- The view-distance and simulation-distance split (8 and 5 in the Folia test) is the standard lever: the area streamed for rendering is larger than the area simulated. That fits the planned AOI and chunk-streaming split.
- A Minecraft-like single world at 1000 players needed region-parallel ticking (Folia) plus a large CPU. A Bevy single-schedule server should expect to be limited by its serial systems first, as Veloren was.

### Gaps
- Mineflayer (PrismarineJS, MIT licence, unverified this session) is the de facto JS bot library. I did not retrieve published numbers on how many mineflayer bots run per machine.
- spark and timings were not researched in depth: spark is the standard Paper profiler, but nothing was fetched.
- Hypixel-scale architecture (many small servers behind proxies such as BungeeCord or Velocity) was not sourced in this pass.
- I found no direct comparison of chunk sending vs entity tracking vs lighting as the limit at 1000 players.
- Licences: Paper and Folia are GPL-3.0, with some MIT patches (unverified). Copy ideas only.

## Other references: Luanti, Vintage Story, SpacetimeDB/BitCraft, Rust netcode libraries, interest management

### Takeaway
BitCraft (SpacetimeDB) ships a BotClient for test bots, and its human playtest reached 6452 players for more than one hour. Its long-world issues only appeared after days. Luanti's levers are active-block range, mapgen distance and per-client block-send caps. For 1000 players, Gaffer's priority accumulator is the canonical way to fit a per-client bandwidth budget. Lightyear exposes entity priority and visibility (now partly via Replicon). No public lightyear or replicon many-client benchmark was found.

### Cited Findings
- BitCraftPublic (open-source server code of the BitCraft MMO) includes `BotClient/` among its services ("test bots"). All data lives in SpacetimeDB tables and all logic runs in reducers — [clockworklabs/BitCraftPublic](https://github.com/clockworklabs/BitCraftPublic)
- BitCraft playtest (May 2024): 6452 players tested for more than one hour. Some issues "crept in" only after a few days, when more players shared the same world over a longer time (humans, not bots) — [Clockwork Labs, Letter from the Producer, May 2024](https://clockwork-labs.medium.com/letter-from-the-producer-b8c8f41b4212)
- Third-party tutorial: "thousands of concurrent players on a single SpacetimeDB module" and a suggested 50 to 100 concurrent-client load script (secondary, unverified) — [tech-insider SpacetimeDB tutorial (2026)](https://tech-insider.org/spacetimedb-multiplayer-game-backend-tutorial-2026/)
- Luanti/Minetest — [Supercraft Luanti performance tuning](https://supercraft.host/wiki/luanti/performance_tuning/); old forum tuning example (2019, anecdotal): [MT Server performance settings](https://sorcerykid.github.io/minetest-forums/pages/10_22561.htm)
  - Cost grows with active blocks, mobs and dropped items kept alive around many players.
  - Mapgen dominates when players spread out.
  - Tuning levers: `active_block_range`, `max_block_generate_distance`, `max_simultaneous_block_sends_per_client` (stops one fast player flooding chunk requests) and `max_objects_per_block`.
  - PostgreSQL is suggested over the default backend for large, write-heavy worlds.
  - No published player ceiling.
- Vintage Story keeps a forum list of "known sources of lag" (not opened) — [Vintage Story forum topic 18510](https://www.vintagestory.at/forums/topic/18510-known-sources-of-lag/)
- Gaffer On Games, "State Synchronization" (2015-01-05) — [Gaffer On Games: State Synchronization](https://gafferongames.com/post/state_synchronization/)
  - Each object gets a priority each frame, added to a per-object accumulator. Objects are sorted by accumulator, and the top N that fit the packet byte budget are sent.
  - Sent objects reset their accumulator to 0, and unsent ones keep accumulating, so nothing starves.
  - The bandwidth target (256 kbit/s in the example) is adjustable at run time for congestion avoidance.
  - Demo numbers: 901 cubes, at most 64 updates per packet.
- Lightyear offers `network_visibility` (send only a subset of entities per client) and priority for messages, channels and entities. Component mutations can use Replicon's `PriorityMap`, but "initial entity spawns are always sent immediately". Release notes state the stack moved onto bevy_replicon (0.41 for Bevy 0.19). This is a search-engine summary of the lightyear README and releases, to verify against the 0.31 docs — [lightyear releases](https://github.com/cBournhonesque/lightyear/releases); [lightyear README](https://raw.githubusercontent.com/cBournhonesque/lightyear/main/README.md)
- General bot-framework patterns:
  - Colyseus loadtest runs many simulated clients per process, one process per CPU core, off the server machine — [Colyseus loadtest docs](https://docs.colyseus.io/tools/loadtest)
  - Metaplay BotClient runs headless bots with game-specific "AI" for load, functional and economy tests — [Metaplay botclient testing](https://docs.metaplay.io/feature-cookbooks/automated-testing/botclient-testing)

### Inferences
- For a 1000-player target the per-client budget matters more than total CPU:
  - Veloren's 40 MB/s at 181 players works out to about 220 KB/s per player.
  - The Folia run peaked near 2 Gbps for 1000.
  - The bot harness should therefore record bytes sent per client per second and its distribution as first-class metrics, next to the tick-time distribution.
- Because lightyear sends spawns immediately, outside priority, mass joins and mass AOI entry are the bandwidth spikes to test. This matches Folia's "unfreeze" spike and Veloren's connection-burst deadlocks.
- BitCraft's "problems after days" argues for long soak runs with bots, not only short peak runs.

### Gaps
- No published bevy_replicon, lightyear, naia or renet stress numbers with hundreds of clients were found in this pass. The repositories' `benches/` and `examples/` folders and their issue trackers should be checked directly.
- Gaffer's "Snapshot Compression" article was not fetched, so its numbers (delta and quantisation savings) are not cited here: [https://gafferongames.com/post/snapshot_compression/](https://gafferongames.com/post/snapshot_compression/).
- No BitCraft bot-count or per-bot cost figures were found; the BotClient folder was not inspected.
- Licence of BitCraftPublic was not verified (check before reading code).
- No source was found on Vintage Story's player capacity.
