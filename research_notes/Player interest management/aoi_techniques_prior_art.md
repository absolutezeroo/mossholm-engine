# Interest management (AOI) techniques and prior art for a 30 Hz authoritative voxel server (100 players easily, 1000 as the goal)

Research date: 2026-12-13. Sources were fetched on that date unless noted. Code read from source (Veloren, Paper) was for ideas only: Veloren is GPL-3.0 (licence not re-checked this session, see Gaps) and Paper patches are GPL-3.0/MIT mixed. Do not copy either.

## Q1. Spatial structures for AOI queries (grids, quadtrees, sweep-and-prune; per-cell subscribers; cell size; moving entities and observers; hysteresis; update cadence)

### Takeaway
Every production system found uses a coarse uniform grid (cells, regions, chunks) with per-cell entity sets and a per-observer set of subscribed cells. Work happens when something crosses a cell border, not every tick per pair. Enter/leave hysteresis is standard. No production source found uses quadtrees or sweep-and-prune for network AOI.

### Cited Findings
- **Veloren regions (Rust, ECS/specs):** the world is split into square regions, `REGION_LOG2 = 9`, so `REGION_SIZE = 512` blocks per side. A `Region` holds a `BitSet` of entity ids and a `Vec<RegionEvent>`. `RegionMap` holds `IndexMap<Vec2<i32>, Region>`, a `tracked_entities: BitSet` and an `entity_to_region: Vec<Vec2<i32>>` reverse lookup, plus reusable scratch vectors — [Veloren common/src/region.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/region.rs)
- **Veloren entity hysteresis:** `TETHER_LENGTH = 16` blocks. An entity changes region only when its position key differs from its current region *and* its max-norm offset from that region exceeds the tether. The comment says this prevents flip-flopping at borders. The fetch summary notes that the offset is measured from the region's origin corner, so the tether may only apply on the negative side. This is an unverified reading of the code — [region.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/region.rs)
- **Veloren events:** `RegionEvent::Left(id, Option<dest_key>)` and `Entered(id, Option<origin_key>)` are recorded per region and cleared at the start of each tick, so consumers must read them every tick. Empty regions with no pending events are dropped. Entity deletion produces no `Left` event and is handled through a separate deleted-entities list — [region.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/region.rs); [server/src/sys/subscription.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/sys/subscription.rs)
- **Veloren observer hysteresis (two radii plus a recompute gate):**
  - A client's region set is recomputed only when the client's chunk differs from a stored `fuzzy_chunk` *and* the client is more than half a chunk plus `CHUNK_FUZZ` from that chunk's centre, or when the view distance changed. The comment reads "Uses a fuzzy border to prevent rapid triggering when moving along chunk boundaries."
  - **Enter radius:** `vd*chunk + (CHUNK_FUZZ + chunk)*sqrt(2)`.
  - **Leave radius:** `vd*chunk + (CHUNK_FUZZ + REGION_FUZZ + chunk)*sqrt(2)`.
  - Leave is larger than enter, so a client sitting on a boundary does not churn subscriptions.
  - Source: [subscription.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/sys/subscription.rs)
- **Veloren subscribe/unsubscribe cost:**
  - On subscribing to a region, the server sends one `CreateEntity` per entity in it. A source comment says "TODO: batch this into a single message".
  - On unsubscribing, it sends `DeleteEntity` per entity, except entities still visible through another subscribed region.
  - Membership changes caused by an entity moving between two regions the client both subscribes to are suppressed by checking the origin or destination key.
  - Sources: [subscription.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/sys/subscription.rs); [entity_sync.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/sys/entity_sync.rs)
- **Paper (Minecraft) tracker:**
  - Spottedleaf's patch "Use distance map to optimise entity tracker" (2020-05-05) replaces the vanilla path that passed the full `level.players()` list to `updatePlayers`.
  - The replacement is one `PlayerAreaMap` per tracking-range type, which records, per chunk, the set of players within that range (pooled linked hash sets). An entity looks up its candidate players by its own chunk key.
  - Each map's radius is `min(trackRange, sendViewDistance(player))`, converted from blocks to chunks with ceil(value/16).
  - If the candidate set is unchanged since last time, `updatePlayers` returns early ("this is likely the case").
  - The patch includes no benchmark numbers.
  - Source: [Paper patch, mirror](https://ayakael.net/mirrors/papermc/blame/commit/c7006765bda10d10c9604c78e1b12e52906da8e8/patches/server/Use-distance-map-to-optimise-entity-tracker.patch)
- **Inverted index:** Paper's map stores observers in a per-cell set ("which players can see this cell") and lets each entity query its cell. Veloren stores entities per region and gives each observer a subscribed-region set. These are the two directions of the same per-cell subscriber idea — [Paper patch](https://ayakael.net/mirrors/papermc/blame/commit/c7006765bda10d10c9604c78e1b12e52906da8e8/patches/server/Use-distance-map-to-optimise-entity-tracker.patch); [subscription.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/sys/subscription.rs)
- **Unreal Replication Graph:** divides the world into grid cells or rooms. A client receives the precomputed actor list for the cell its camera is in. Nodes persist across frames and are shared between connections, "which is what shortens list-building time" — [UE 5 docs, Replication Graph](https://dev.epicgames.com/documentation/en-us/unreal-engine/replication-graph-in-unreal-engine)
- **Unreal GridSpatialization2D:** the API exposes `CellSize`, `SpatialBias` and `bDestroyDormantDynamicActors`. Dormant-actor destruction is spread over frames with a per-frame destroy count — [UE 4.27 API](https://docs.unrealengine.com/4.27/API/Plugins/ReplicationGraph/UReplicationGraphNode_GridSpatia-/index.html); [UE5 API](https://dev.epicgames.com/documentation/unreal-engine/API/Plugins/ReplicationGraph/UReplicationGraphNode_GridSpatia-)
- **Unreal DynamicSpatialFrequency node:** a 2025 forum bug report says Fortnite uses this node as the dynamic node inside grid cells. The bug: the actor `WorldLocation` was not updated, which caused "relevance and netchannel flapping". This is a real-world example of border thrash caused by stale positions — [Unreal forums](https://forums.unrealengine.com/t/bug-in-ureplicationgraphnode-dynamicspatialfrequency-actor-worldlocation-not-updated-causing-relevance-and-netchannel-flapping/2554560)
- **Classic "nine-grid" AOI (Chinese MMO practice):**
  - The cell size is set equal to the AOI radius, so a 3×3 neighbourhood covers the view. The example uses a 100 m grid.
  - AOI radius can differ per entity type, for example 100 m for players and 500 m for world bosses.
  - On a move, the server diffs the old and new 3×3 sets into "left" and "entered" sets.
  - These are tutorial and Q&A grade sources (anecdotal).
  - Sources: [apollo Q&A, AOI implementation](https://cuihairu.github.io/apollo/qa/q3-aoi-implementation); [Zinx tutorial, dev.to](https://dev.to/aceld/19-movement-and-aoi-broadcast-across-grids-46fe)
- **Grid vs other structures (anecdotal, forum-grade):**
  - A uniform grid is "a nice easy choice" for open areas, with the known weakness that objects larger than a cell must be inserted into several cells.
  - Sweep-and-prune is "more for collision detection". It helps when few objects move, because incremental re-sorting of the per-axis lists is cheap then.
  - Sources: [gamedev.net thread](https://gamedev.net/forums/topic/591279/); [Wikipedia, Sweep and prune](https://en.wikipedia.org/wiki/Sweep_and_prune)
- **Uniform spatial hash:** one open-source project reports that moving AOI to a uniform spatial hash reduced the work per flush from about O(viewers × entities) to about O(viewers + entities), with property tests asserting exact parity with the old result. Self-reported, small project — [tikron PERF.md](https://raw.githubusercontent.com/ONOFFERDEV/tikron-platform/HEAD/docs/PERF.md)
- **Academic:**
  - Boulanger, Kienzle and Verbrugge (NetGames 2006, published 2006-10-30) compare 8 IM algorithms on real MMO player data. Three are radius-only; five are obstacle-aware.
  - The obstacle-aware ones cut update messages "by up to a factor of 6".
  - Cheap tile-based algorithms "can approximate ideal visibility-based interest management at very low cost". Their "Tile Path Distance" algorithm is highlighted.
  - Bots performing random actions approximated human measurements, provided starting positions were chosen well.
  - The full PDF could not be read in this session (abstract-level only).
  - Sources: [paper PDF, McGill](https://www.sable.mcgill.ca/~clump/papers/boulanger-06-comparing.pdf); [NUS mirror](https://www.comp.nus.edu.sg/~cs4344/0607s1/netgames06/s01Conf96_a32.pdf)
- **Roblox streaming:**
  - `StreamingMinRadius` defaults to 64 studs. Content inside it streams at highest priority and never streams out.
  - `StreamingTargetRadius` defaults to 1024. The gap between the two radii is explicitly a buffer, which acts as hysteresis.
  - Removal starts farthest from the replication foci.
  - "One player with nine moving foci can generate server load comparable to ten players": the cost scales with the number of observers (foci), not with world size.
  - Source: [Roblox docs, Instance streaming](https://create.roblox.com/docs/workspace/streaming)

### Inferences
- The project's voxel world already has a natural grid: chunks (32³ blocks). A coarse AOI cell of a few chunks per side (Veloren uses 512 blocks; the nine-grid rule says cell ≈ view radius) keeps the per-observer subscribed-cell set small. For example, a 128-block radius with 64-block cells gives roughly a 5×5 set. Choosing cell edge ≈ view radius / 2 to view radius is consistent with every source above. Smaller cells mean more border crossings and more set churn; larger cells mean more over-inclusion, then filtering by distance.
- **Cost model compatible with ADR 0029:**
  - The per-tick cost is O(entities that crossed a cell border) for moving entities, plus O(observers whose fuzzy cell changed) for moving observers, plus O(Σ over cells of entities × subscribers) for the actual send.
  - Nothing scales with loaded-but-empty world. Veloren also drops empty regions.
- **Hysteresis comes in three independent places in prior art; plan all three:**
  1. Entity cell-membership tether (Veloren `TETHER_LENGTH`).
  2. Observer recompute gate (Veloren `fuzzy_chunk` + `CHUNK_FUZZ`).
  3. Leave radius > enter radius (Veloren `REGION_FUZZ`, Roblox min vs target radius).
- Unreal's 2025 "flapping" bug shows that a stale cached position defeats hysteresis. Cell membership must be updated from the same authoritative position that is replicated.
- AOI membership does not need to be recomputed every tick. Veloren gates observer recomputation on movement; Paper early-outs when candidate sets are unchanged. Entity cell membership is cheap (one integer shift and compare per moved entity) and can run every tick. Observer set recomputation can be event-driven.
- Quadtrees and sweep-and-prune appear overkill for this case: entities are roughly uniform in size, the world is open, and cells come from chunks. No production game source in this research uses them for network AOI.

### Gaps
- No sourced benchmark comparing grid, quadtree, sweep-and-prune and the "cross-linked list" (sorted-axis) AOI used in some Chinese MMO engines was found.
- The Boulanger 2006 full results (CPU cost per algorithm) could not be extracted: the PDF was unreadable in this environment.
- Unreal GridSpatialization2D default `CellSize` and the exact frequency-bucket mechanics were not retrieved. The 2018 Epic tech blog returned 403.
- The values of Veloren's `CHUNK_FUZZ` and `REGION_FUZZ` (defined in `presence.rs`) were not fetched.

## Q2. Update rate and bandwidth: distance-based frequency, priority accumulators, budgets, delta compression, relevancy vs priority, LOD of state

### Takeaway
Production systems separate two decisions. *Relevancy* is binary: is this entity in this client's set at all (grid plus range). *Priority/rate* decides, given a per-client byte budget, which relevant entities go in this packet. The rate side is done either with fixed distance bands staggered by entity id (Veloren, Minecraft intervals), or with a priority accumulator that starves nobody (Gaffer, Unreal). Delta against the last acked baseline plus quantization gives order-of-magnitude savings.

### Cited Findings
- **Veloren distance bands** (per client, per entity, physics components only):

  | Distance (blocks) | Send every N ticks |
  |---|---|
  | > 500 | 32 |
  | > 300 | 16 |
  | > 200 | 8 |
  | > 120 | 6 |
  | > 64 | 3 |
  | > 24 | 2 |
  | ≤ 24 | 1 (every tick) |

  - The check is `(tick + entity.id()).is_multiple_of(N)`. Adding the id spreads entities across ticks so they do not all send on the same tick.
  - Voxel-collider entities such as airships always send every tick.
  - Source: [entity_sync.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/sys/entity_sync.rs)
- **Veloren shared vs per-client messages:**
  - Tracked-component sync messages (non-physics) are built once per region and the same prepared bytes are sent to every subscriber.
  - `CreateEntity` is serialized once and cloned per client.
  - Physics `CompSync` is rebuilt per subscriber, because the distance throttle depends on each client's position.
  - Regions are processed in parallel with Rayon.
  - Source: [entity_sync.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/sys/entity_sync.rs)
- **Minecraft update intervals:** the entity type builder gives "mostly every entity" an `updateInterval` of 3 ticks. "Sensitive entities like the player and allay" use 2 ticks. The 20 Hz server tick means about 10 Hz for players and about 6.7 Hz for mobs. Report filed 2025-09-27 against 1.21.8 to 26.3 — [Mojira MC-302347](https://mojira.dev/MC-302347). A search summary also cites 20 ticks for projectiles; this was not confirmed on a fetched page.
- **Gaffer On Games, "State Synchronization" (Glenn Fiedler, 2015-01-05):** the priority accumulator.
  - Each object keeps a float. Each frame its current priority is added to that float.
  - Objects are sorted by the accumulated value, largest first, and written until the packet byte budget is spent. An update that does not fit is skipped in favour of the next.
  - Accumulators reset to 0 only for objects that were sent, so unsent objects rise until they win, which guarantees no starvation.
  - The example uses a 256 kbit/s target adjustable on the fly, 60 Hz, at most 64 updates per packet and 901 cubes.
  - Priorities: player cube 1,000,000 (always sent), interacting cubes 100, at-rest cubes 1.
  - An "at rest" bit lets the sender omit velocities.
  - Source: [Gaffer On Games, State Synchronization](https://gafferongames.com/post/state_synchronization/)
- **Gaffer On Games, "Snapshot Compression" (2015-01-04):**
  - The uncompressed 60 Hz snapshot of 901 cubes costs about 17.37 Mbit/s.
  - Quantization: smallest-three quaternion (128 → 29 bits) and position (96 → 50 bits) bring the cube state to 80 bits, about 1/4 of the original.
  - Delta against a baseline: the receiver acks the "most recent snapshot I have received", and the sender encodes against it. The baseline is therefore about 1 RTT old.
  - Changed objects are sent with relative indices (about 5.5 bits each), with a fallback to a 1-bit-per-object changed mask when that is cheaper.
  - With everything stationary, the steady state is "around 15 kbit/s". The target is 256 kbit/s.
  - Source: [Gaffer On Games, Snapshot Compression](https://gafferongames.com/post/snapshot_compression/)
- **Unreal relevancy** (`AActor::IsNetRelevantFor`) is a chain of tests:
  - always relevant;
  - owned by or is the connection's pawn or controller;
  - `bOnlyRelevantToOwner`;
  - hidden or without collision;
  - otherwise `NetCullDistanceSquared` from the viewer.

  Dynamically spawned actors are destroyed on the client when they stop being relevant — [UE docs, Actor Relevancy](https://dev.epicgames.com/documentation/en-us/unreal-engine/actor-relevancy-in-unreal-engine)
- **Unreal priority:**
  - Base `NetPriority`: Actor 1.0, Pawn 3.0, PlayerController 3.0. Only the ratios matter.
  - `GetNetPriority` multiplies by factors for time since last replication and for distance and sightline: ×0.2 when in front between 500 and 2000 units, ×0.4 beyond 2000, ×2.0 when under 8000 and the viewer is looking at it, ×0.4 beyond 3162.
  - When a connection is saturated, the system load-balances so each actor gets a fair share by importance.
  - "Unreal Engine does not guarantee that all actors replicate during a network update."
  - Source: [UE docs, Actor Priority](https://dev.epicgames.com/documentation/en-us/unreal-engine/actor-priority-in-unreal-engine)
- **Unreal Replication Graph state LOD and dormancy:**
  - Dormant placed actors (unchanged until interacted with) are kept in a separate list.
  - Carried and worn items update only when their owner updates.
  - Per-team and per-player always-relevant lists exist, for teammates and temporarily revealed enemies.
  - Source: [UE docs, Replication Graph](https://dev.epicgames.com/documentation/en-us/unreal-engine/replication-graph-in-unreal-engine)
- **SpacetimeDB / BitCraft:**
  - Clients declare SQL subscription queries. BitCraft subscribes to "entities within a 3x3 chunk of a player's location".
  - The server maintains these incrementally through incremental joins, covering entities moving into, out of and within the region.
  - Overlapping queries cause redundant processing.
  - Sources: an Oct 2023 design note on a third-party mirror, so historical — [SpacetimeDB incremental joins doc, mirror](https://git.adamlamers.com/PublicArchive/SpacetimeDB/src/commit/c1dfd8fddcfd6644dcffad4ccc93be0a4e7da93a/docs/incremental-joins.md); [BitCraft, SpacetimeDB and BitCraft](https://bitcraftonline.com/news/spacetimedb-and-bitcraft); [SpacetimeDB concepts guide](https://skills.sh/clockworklabs/spacetimedb/spacetimedb-concepts)
- **lightyear (the project's stack):**
  - Interest management is per (entity, client link) visibility, cached: `gain_visibility`, `lose_visibility` (despawns the remote copy), `lose_visibility_retained` (keeps the last known state client-side) and `lose_visibility_always_present` (stays spawned while updates pause; leaks existence).
  - Rooms: an entity is relevant to a client when they share a room. The book suggests rooms for "grid cells on a map". Joining or leaving rooms spawns and despawns.
  - The book discusses bandwidth, but not CPU or memory costs.
  - Source: [lightyear book, Interest management](https://cbournhonesque.github.io/lightyear/book/concepts/advanced_replication/interest_management.html)
- **bevy_replicon** exposes per-client entity visibility. `bevy_replicon_attributes` builds attribute-based conditions on it and works only with `VisibilityPolicy::All` and `VisibilityPolicy::Whitelist` — [bevy_replicon_attributes docs](https://docs.rs/bevy_replicon_attributes); [bevy_replicon](https://docs.rs/crate/bevy_replicon/latest)

### Inferences
- **For 30 Hz:** a Veloren-style band table maps directly. Players within about 24 blocks every tick (30 Hz); 24 to 64 blocks every 2 ticks (15 Hz); 64 to 120 every 3 (10 Hz); and so on. Use `(tick + stable_id) % N` staggering so cost is flat across ticks. This is deterministic and cheap: no sort, no float accumulator.
- **Accumulator vs bands:**
  - A priority accumulator is the better tool when a hard per-client byte budget binds (the crowd case). It degrades gracefully and never starves.
  - Bands are simpler and give stable rates when the budget is not binding.
  - A hybrid is plausible: bands set the base priority, and the accumulator plus a byte budget decide what fits.
  - The cost is an O(k log k) sort per client per send tick, where k is the number of relevant entities. With k ≤ 200 and 1000 clients, that is 2×10⁵ items sorted per tick, which is small. This is arithmetic, not measured.
- **Shared vs per-client encoding:** Veloren's split (shared per-region messages for non-positional state, per-client positional packets) is the main CPU lever at scale. Anything that does not depend on the viewer should be encoded once per cell per tick, not once per (viewer, entity).
- **Delta against the last acked baseline** is the largest bandwidth lever (Gaffer: about 10×). lightyear already delta-compresses only components marked for it and sends only changed components. The voxel game should check which player components change every tick (position, rotation, animation state) and quantize them, for example with the existing 1/4096-block `i32` positions.
- **Relevancy must be binary and authoritative; priority can be lossy.** Relevancy is also anti-cheat: what is not relevant is never sent, so a cheater cannot see it (lightyear's book cites this reason).

### Gaps
- The time-since-last-replication formula in Unreal `GetNetPriority`, and Unreal's starvation behaviour, were not documented on the fetched pages.
- Unreal Iris (the UE5 successor to Replication Graph: filters, prioritizers) was not researched in the available budget.
- lightyear 0.31 specifics (per-entity send frequency, the priority / bandwidth cap API) were not verified against the 0.31 docs. The book page fetched carried no version number.

## Q3. The crowd case (200 to 1000 players in one spot)

### Takeaway
AOI cannot reduce N² when everyone is in range. Proven mitigations: cap the number of entities per client (nearest-first or by priority) within a byte budget; lower update rates for all but the nearest; share encoded data across viewers; and, as a last resort, slow the simulation (EVE Time Dilation) or split players (instancing/sharding). No source found gives a single silver bullet.

### Cited Findings
- **EVE Online Time Dilation** (CCP Veritas, 2011-04-22):
  - When a node is overloaded, the game clock slows so the queue of waiting tasklets stays very small, then returns to normal when the load clears.
  - Example with about 1,600 players: warp-in about 5% of real time; fight about 30% ("about 3x as long as usual"); about 1,200 engaged about 60%; jump-out about 10%.
  - Timers players "check their watch" against (reinforcement timers) are not dilated.
  - Lowering physics resolution was rejected because physics was only "5-10% of the load".
  - The original post states a floor will be needed but "I don't know where that threshold will be".
  - Source: [EVE Online, Introducing Time Dilation](https://www.eveonline.com/news/view/introducing-time-dilation-tidi)
- **TiDi in practice:**
  - A 2012 follow-up reported module response kept under 1 s for most of the action in two large fights. TiDi applies to the whole server node.
  - A 2013 dev blog covered rebalancing which star systems share a node, i.e. sharding the load spatially.
  - Sources: [EVE, Time Dilation – How's That Going?](https://www.eveonline.com/article/time-dilation-hows-that-going); [Engadget 2013](https://www.engadget.com/2013-12-03-eve-dev-blog-explores-balancing-player-load.html)
- **Fortnite / Unreal:** about 100 players and about 50,000 replicated actors per match. The naive per-actor, per-connection relevancy check "performs poorly ... and will bottleneck the server's CPU". Staggering or lowering frequency "reduce client experience". The Replication Graph instead reduces per-actor, per-connection CPU through shared, persistent lists — [UE docs, Replication Graph](https://dev.epicgames.com/documentation/en-us/unreal-engine/replication-graph-in-unreal-engine)
- **Minecraft:** `entity-broadcast-range-percentage` (default 100, range 10 to 1000) scales all tracking distances. One hosting guide suggests 75 for busy servers (anecdotal) — [Minecraft Wiki, server.properties](https://minecraft.wiki/w/Server.properties); [dylancodedev, entity-broadcast-range-percentage](https://dylancodedev.pages.dev/minecraft/properties/entity-broadcast-range-percentage)
- **Priority accumulator under a byte budget:** when the budget binds, the lowest-priority objects are sent less often but are never starved, since their accumulators keep growing. This is the graceful-degradation mechanism for crowds — [Gaffer, State Synchronization](https://gafferongames.com/post/state_synchronization/)
- **Roblox:** the cost scales with the number of replication foci ("one player with nine moving foci ≈ load of ten players"), confirming the cost is per observer × content near it — [Roblox streaming docs](https://create.roblox.com/docs/workspace/streaming)

### Inferences
- **Order-of-magnitude arithmetic** (not measured). Assume about 20 bytes per player update after quantization and delta, at 30 Hz.
  - **100 players in one spot, all sent every tick:** 99 × 20 × 30 ≈ 59 KB/s, about 475 kbit/s per client. Server out ≈ 5.9 MB/s. Pairs per tick: about 10⁴. Feasible.
  - **1000 players in one spot, all sent every tick:** 999 × 20 × 30 ≈ 600 KB/s, about 4.8 Mbit/s per client, 600 MB/s total. Not feasible.
  - **1000 players with a cap:** at most K = 64 to 100 visible players per client nearest-first, the rest beyond the cap either hidden or sent at 1 to 2 Hz as low-LOD "impostor" state (position only, coarse quantization). Per-client traffic stays near the 100-player case. Pair work becomes 1000 × K per tick, about 10⁵. Feasible.
- **Pair work is the CPU cost even with a cap:** choosing the nearest K among 1000 is O(N) per client with a selection algorithm (≈10⁶ distance checks per recompute in the 1000 case). Doing this every N ticks, gated by movement like Veloren's recompute gate, is cheap enough. Using cell-ring ordering (nearest cells first, stop at K) avoids touching distant cells at all.
- **Escalation ladder for the 1000-player crowd,** from cheapest to most invasive:
  1. Distance bands and staggering.
  2. Per-client byte budget with a priority accumulator.
  3. Hard cap K on visible players, nearest-first, with friends, party and combat targets always included (Unreal per-team always-relevant lists).
  4. A cheap far-LOD representation: position plus heading only, at low rate.
  5. A server-wide load governor (tick budget exceeded → lower the far-band rates further). TiDi-style slowdown is a last resort. Under the project's deterministic `FixedUpdate`, slowing the clock means fewer ticks per wall second, which is compatible in principle, but it affects the client's predictions and wall-clock timers.
- **Instancing or sharding** contradicts the "1000 players on one server, one world" goal. It is only relevant as a long-term escape hatch.

### Gaps
- No public source with numbers was found for how specific survival or voxel games (Minecraft with hundreds in one spot, Rust, Hytale) cap visible players in crowds.
- The TiDi floor used in production (commonly said to be 10%) was not confirmed on a primary source in this session. The 2011 post leaves it open.
- No sourced measurements were found for the client-side rendering cost of 1000 visible avatars. This is out of scope here, but it matters for the cap K.

## Q4. Prior art with concrete numbers (Minecraft and Paper, Veloren, Unreal, SpatialOS, Valve, Roblox, BitCraft, Hytale)

### Takeaway
Concrete, verifiable numbers exist for Minecraft and Paper, Veloren, Unreal priority, Gaffer, Roblox and EVE. SpatialOS, Valve Source and Hytale specifics could not be retrieved or were not found.

### Cited Findings
- **Minecraft vanilla** (server.properties):
  - `view-distance` default 10 chunks (range 3 to 32): "the amount of world data the server sends the client".
  - `simulation-distance` default 10 (3 to 32): "the maximum distance from players that living entities may be located in order to be updated by the server".
  - `entity-broadcast-range-percentage` default 100 (10 to 1000).
  - `max-players` default 20.
  - Source: [Minecraft Wiki, Server.properties](https://minecraft.wiki/w/Server.properties)
- **Paper / Spigot `entity-tracking-range`** (blocks): players 128, animals 96, monsters 96, misc 96, display 128, other 64 — [Paper docs, spigot.yml reference](https://docs.papermc.io/paper/reference/spigot-configuration/)
- **Paper / Spigot `entity-activation-range`** (blocks; the entity ticks at full rate inside it, throttled outside): animals 32, monsters 32, raiders 64, misc 16, water 16, villagers 32, flying-monsters 32.
  - Inactive entities periodically "wake up". Animals: every 1200 ticks, for 100 ticks, at most 4 per tick. Monsters: every 400 ticks, for 100, at most 8. Villagers: every 600 ticks, for 100, at most 4. Flying monsters: every 200 ticks, for 100, at most 8.
  - Source: [Paper docs, spigot.yml reference](https://docs.papermc.io/paper/reference/spigot-configuration/)
  - This separates *tracking* (network) from *activation* (simulation). Guides advise tracking range ≥ activation range (anecdotal) — [Paper entity performance guide, mintlify mirror](https://mintlify.wiki/PaperMC/Paper/optimization/entity-performance)
- **Minecraft update intervals:** 3 ticks for most entities, 2 for players and allays (20 Hz tick) — [Mojira MC-302347](https://mojira.dev/MC-302347)
- **Paper tracker:** per-tracking-type per-chunk player maps, range `min(trackRange, viewDistance)`, early-out when the candidate set is unchanged. Spottedleaf, 2020-05-05 — [Paper patch](https://ayakael.net/mirrors/papermc/blame/commit/c7006765bda10d10c9604c78e1b12e52906da8e8/patches/server/Use-distance-map-to-optimise-entity-tracker.patch). The Moonrise mod ports these Paper patches, including the "entity tracker optimisations", to Fabric/NeoForge — [Moonrise, Modrinth](https://modrinth.com/mod/KOHu7RCS)
- **Veloren:** 512-block regions, 16-block tether, fuzzy recompute and leave radius > enter radius, a 7-band distance throttle (1 to 32 ticks), per-region shared messages, Rayon over regions, time of day sent every 100 ticks (`TOD_SYNC_FREQ`) — [region.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/region.rs); [subscription.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/sys/subscription.rs); [entity_sync.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/sys/entity_sync.rs)
- **Unreal:**
  - Replication Graph: grid / room nodes, dormancy lists, owner-driven updates for carried items, always-relevant and per-team lists. Context: 100 players and about 50k actors.
  - Priority multipliers: Actor 1.0 and Pawn 3.0, with ×0.2, ×0.4 and ×2.0 by distance and sight.
  - The Replication Graph is disabled on console builds (no splitscreen support).
  - Sources: [UE Replication Graph](https://dev.epicgames.com/documentation/en-us/unreal-engine/replication-graph-in-unreal-engine); [UE Actor Priority](https://dev.epicgames.com/documentation/en-us/unreal-engine/actor-priority-in-unreal-engine); [UE Actor Relevancy](https://dev.epicgames.com/documentation/en-us/unreal-engine/actor-relevancy-in-unreal-engine)
- **Roblox:** `StreamingMinRadius` 64, `StreamingTargetRadius` 1024, `Opportunistic` stream-out recommended. Model modes: `Atomic`, `Persistent`, `PersistentPerPlayer`. Extra foci via `Player.ReplicationFocus` / `AddReplicationFocus` — [Roblox streaming](https://create.roblox.com/docs/workspace/streaming)
- **BitCraft / SpacetimeDB:** a 3×3-chunk subscription around the player, maintained by incremental SQL joins (2023 design note, historical) — [mirror of incremental-joins.md](https://git.adamlamers.com/PublicArchive/SpacetimeDB/src/commit/c1dfd8fddcfd6644dcffad4ccc93be0a4e7da93a/docs/incremental-joins.md)
- **EVE:** TiDi at the node level, examples between 5% and 60% with about 1,600 players (2011) — [EVE TiDi](https://www.eveonline.com/news/view/introducing-time-dilation-tidi)
- **Gaffer reference numbers:** 256 kbit/s budget, 60 Hz, 901 cubes, 17.37 Mbit/s naive → about 15 kbit/s at rest with delta — [State Synchronization](https://gafferongames.com/post/state_synchronization/); [Snapshot Compression](https://gafferongames.com/post/snapshot_compression/)

### Inferences
- Minecraft's split between per-type *tracking* range (network relevancy), *activation* range (simulation rate) and view distance (terrain) maps well onto this project. Entities beyond the activation range catching up lazily is already the ADR 0029 philosophy. Per-type tracking ranges (players far, dropped items near) are a cheap win, since items and projectiles are the numerous entities.
- Veloren is the closest architectural analogue (Rust, ECS, voxel, open world). Its design (coarse regions + events + hysteresis + distance bands + shared per-region encoding) is a reasonable default template. Its own TODOs (unbatched `CreateEntity`/`DeleteEntity`) mark known costs to avoid. Ideas only (GPL).

### Gaps
- **SpatialOS / Improbable interest queries:** the Improbable engineering Medium article returned 403. SpatialOS (now discontinued) query-based interest with per-query frequency was not verified from a primary source this session.
- **Valve Source:** the Valve Developer Community "Source Multiplayer Networking" page returned 403. PVS-based entity culling, default tick/update rates and the `rate` limits are therefore unsourced here and should not be cited from these notes.
- **Hytale:** no search was made within the budget. No documented AOI design is known from this session.
- **Minecraft vanilla per-type `clientTrackingRange` (in chunks) defaults:** not confirmed by a fetched source.

## Q5. Per-technique cost, pitfalls, and when it is overkill

### Takeaway
At 100 players, a grid with per-cell sets, hysteresis, distance bands and lightyear's delta is enough. At 1000 players, and for crowds, the extra layers that matter are a per-client byte budget with an accumulator and a hard visible-entity cap. Replication Graph-style node hierarchies, obstacle-aware AOI and TiDi are complexity to defer until measured.

### Cited Findings
- **Uniform grid / spatial hash:** about O(viewers + entities) instead of O(viewers × entities) (self-reported). Objects larger than a cell must be inserted into several cells — [tikron PERF.md](https://raw.githubusercontent.com/ONOFFERDEV/tikron-platform/HEAD/docs/PERF.md); [gamedev.net](https://gamedev.net/forums/topic/591279/)
- **Border thrash:** a real Unreal bug ("relevance and netchannel flapping") came from stale positions in the spatial node — [Unreal forums 2025](https://forums.unrealengine.com/t/bug-in-ureplicationgraphnode-dynamicspatialfrequency-actor-worldlocation-not-updated-causing-relevance-and-netchannel-flapping/2554560). Veloren and Roblox both use enter/leave gaps — [subscription.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/sys/subscription.rs); [Roblox](https://create.roblox.com/docs/workspace/streaming)
- **Spawn/despawn bursts on subscription change:** Veloren sends one message per entity, with a "TODO: batch" comment — [subscription.rs](https://gitlab.com/veloren/veloren/-/raw/master/server/src/sys/subscription.rs). lightyear offers `lose_visibility_retained` to avoid re-spawn setup when entities flicker in and out of interest — [lightyear book](https://cbournhonesque.github.io/lightyear/book/concepts/advanced_replication/interest_management.html)
- **Per-(actor, connection) checks** bottleneck CPU at 100 players × 50k actors. Shared persistent lists fix this — [UE Replication Graph](https://dev.epicgames.com/documentation/en-us/unreal-engine/replication-graph-in-unreal-engine)
- **Lowering frequency or staggering** "reduce client experience" (Epic's statement), so the rate must stay high for near entities — [UE Replication Graph](https://dev.epicgames.com/documentation/en-us/unreal-engine/replication-graph-in-unreal-engine)
- **Delta compression:** about one more order of magnitude, "at significant complexity cost". It needs acks and baselines per client — [Gaffer State Synchronization](https://gafferongames.com/post/state_synchronization/); [Snapshot Compression](https://gafferongames.com/post/snapshot_compression/)
- **Obstacle-aware AOI:** up to 6× fewer update messages. Cheap tile-based approximations exist — [Boulanger et al. 2006](https://www.sable.mcgill.ca/~clump/papers/boulanger-06-comparing.pdf)
- **Visibility leaks:** `lose_visibility_always_present` reveals that hidden entities exist — [lightyear book](https://cbournhonesque.github.io/lightyear/book/concepts/advanced_replication/interest_management.html)
- **Replication foci multiply server cost.** Extra observers, such as spectator cameras or remote-controlled entities, are not free — [Roblox](https://create.roblox.com/docs/workspace/streaming)
- **TiDi stretches a fight,** but load not tied to time is not reduced, so "indefinitely-sized fights" are not handled — [EVE TiDi](https://www.eveonline.com/news/view/introducing-time-dilation-tidi)

### Inferences
Summary table (inference, combining the sources above):

| Technique | CPU per tick | Memory | Bandwidth effect | Main pitfall | Overkill when |
|---|---|---|---|---|---|
| Uniform grid, per-cell entity sets + per-observer cell sets | O(moved-across-border) + O(Σ cell entities × subscribers) | O(entities + observers × cells) | Relevancy only | Thrash without hysteresis; large entities spanning cells | Never for an open world |
| Hysteresis (tether, recompute gate, leave > enter) | ~0 | ~0 | Removes spawn/despawn churn | Stale positions defeat it | Never |
| Distance bands with id stagger | O(relevant pairs) of cheap integer checks | 0 | 2–30× less for far entities | Far movement looks choppy, so the client needs interpolation | Rarely |
| Priority accumulator + byte budget | O(k log k) per client per send | One float per (client, entity) | Hard cap per client, graceful | Bookkeeping per pair; tuning priorities | Under ~100 players if the budget never binds |
| Shared per-cell encoding | Cuts encoding from O(viewers × entities) toward O(cells × entities) | Per-cell buffers | None directly | Per-viewer data (delta baselines, distance bands) cannot be shared | Small servers |
| Delta vs last-acked baseline | Per-client baseline diff | Per-client baselines | ~10× | Complexity, baseline memory | Rarely (lightyear provides it) |
| Visible-entity cap K (nearest-first) | O(N) selection per client per recompute | O(K) per client | Caps crowd N² | Unfair invisibility (threat hidden behind the cap); needs always-include lists | Below crowd sizes of ~K |
| Obstacle / visibility-aware AOI | High (raycasts or tile paths) | Moderate | Up to 6× fewer messages | Complexity; anti-cheat (wallhack data hidden) cuts both ways | For an open voxel world early on |
| Replication-Graph-style node tree | Low per-connection gather | Persistent node lists | Same as above | Engineering complexity | Until profiling shows gather cost dominates |
| TiDi / tick slowdown | Reduces work per wall second | 0 | Reduces | Gameplay feel; wall-clock timers; predictions | Unless 1000 players actually fight in one spot |

- **Failure modes to write as tests before code** (per AGENTS.md):
  - An entity oscillating on a cell border: no spawn/despawn per tick.
  - An observer teleporting: one batched set diff, no leak of old entities.
  - An entity despawned in a cell the client just left: no stale `DeleteEntity` and no ghost.
  - An entity moving between two cells both subscribed: no despawn/respawn.
  - 1000 bots in one cell: per-client bytes ≤ budget, every relevant entity updated at least every M ticks (no starvation).
  - A hostile client cannot request a larger view distance than the server clamp.

### Gaps
- No measured CPU numbers were found for any of these techniques at 1000 players in a Rust/Bevy server. The project's own load-test harness (ADR 0030, `cargo xtask load-test`) is the only way to get them.
