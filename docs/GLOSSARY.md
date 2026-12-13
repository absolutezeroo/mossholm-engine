# Glossary

Project terms, explained here. The "C#/.NET analogy" column offers an analogy for someone coming from C# and Orleans. It is an analogy, not an equivalence.
When a new term appears in the code or in an ADR, add it here.

## Simulation and time

| Term | Definition | C#/.NET analogy |
|---|---|---|
| **Tick** | One server simulation step. At 30 Hz (ADR 0002), a tick lasts about 33.3 ms. Represented by the newtype `Tick(u32)`. Everything timestamped in the game is timestamped in ticks. | A fixed-step `Update()`, like `FixedUpdate` in Unity. |
| **Server tick time** / **slow tick** | Wall time of one server tick: the whole app update the server runs per tick (network receive, the fixed simulation steps, edits, streaming, generation, network send), measured in `game_server` (`ServerMetrics`), never in `game_sim`. Its budget is the tick length (33.3 ms); a tick over `slow_tick_ms` (default 50) is a slow tick, counted and logged at `warn` (rate limited). | A request's duration in an APM trace, with its spans. |
| **TPS** | Ticks per second: the simulation rate (30 proposed). Not to be confused with the network send rate or the client FPS. | — |
| **Fixed timestep** | The simulation always advances by the same `dt`, whatever the real elapsed time. This is a precondition for determinism. In Bevy: the `FixedUpdate` schedule, the `Time<Fixed>` resource. | A loop with a constant `dt` instead of `Stopwatch.Elapsed`. |
| **Determinism** | Same initial state + same inputs + same seed = same final state, bit for bit. Essential for prediction, replay and stable tests. | — |
| **Cost model** | ADR 0029's design rule for every mechanic: the server's cost follows player activity, never the size of the loaded world (no random ticks, catch-up instead of stepping, event-driven block updates, climate as a pure function). Listed in `docs/ARCHITECTURE.md`. | — |
| **Random tick** | A periodic update of randomly chosen blocks in every loaded chunk, used by common survival games for growth and decay. Not used here (ADR 0029): its cost grows with the loaded world, not with activity. | — |
| **Catch-up** | Evaluating a lasting process (growth, spoilage, cooling) from its stored start time when someone observes it or its chunk loads, instead of stepping it every tick (ADR 0029). | Lazy evaluation of `now - startedAt`, like a computed property. |
| **Interest cell** | A chunk column (32 × 32 blocks, any height) used to decide which players each client receives (ADR 0032). The server indexes players by cell and recomputes visibility only when a player changes cell. | A spatial hash bucket. |
| **Visible set** | The players a link currently receives: those within `R` cells, kept until past `R + h` (hysteresis), its own player always included (ADR 0032). | A per-subscriber filter of a pub/sub topic. |
| **TiDi** (*Time Dilation*) | EVE Online technique: under heavy load, the server slows down game time instead of dropping ticks. A fallback option under consideration. | — |
| **Fixed point** / **sub-block** | Representing a fractional number with a fixed-scale integer. In `game_sim`, positions and velocities are `i32` in 1/4096 of a block (`SubBlockPos`, `SUB_BLOCK_SHIFT = 12`, ADR 0007): `>> 12` gives the block, rounding towards −∞. Exact computation, identical on every platform. | Like storing amounts in cents in a `long` instead of a `double`. |
| **Q16** | Fixed-point factor multiplied by 65,536 (drag, momentum, 1/√2). `(v * f) >> 16` applies the factor, computed in `i64` to avoid overflow. | — |
| **Transcendental function** | `sin`, `cos`, `atan2`, `powf`, `exp`... Their floating-point result depends on the platform's libm: forbidden in `game_sim` (INV-05), replaced by an integer sine table. | A `Math.Sin` that would not give the same last bit on x64 and ARM. |
| **Edge** | A button going from released to pressed between two ticks. The simulation computes it by comparing the tick's input with the state's `prev_buttons`, so a lost or duplicated input does not create a phantom jump. | — |
| **Fly mode** / **`MoveAbilities`** | Movement mode without gravity (Space up, Ctrl down), simulated by `step_player` only when the client holds `MoveInput::FLY` **and** the server granted `MoveAbilities { fly: true }`, a replicated and predicted component (ADR 0026), which follows the player's rights: the `core.fly` capability, a cheat (step D5-5d, ADR 0031). The client keeps the toggle, the server decides whether it counts. | A feature flag the server sets on your account: the client may ask, only the flag makes it happen. |
| **Fly speed level** | Small signed integer the client requests in `MoveInput::fly_speed` (mouse wheel while flying): 0 = base fly speed, each step ×√2, from -4 (×0.25) to 6 (×8), table `game_sim::FLY_SPEED_FACTORS`. `step_player` flies at the requested level capped by the server-granted `MoveAbilities::max_fly_speed` (ADR 0026 amendment), the player's role quota (`RoleDef::max_fly_speed`, step D5-5d). | A quota: the client asks for a tier, the server's grant caps it. |
| **Coyote time** / **jump buffer** | Feel aids: jumping a few ticks after leaving the ledge, or pressing slightly before landing. These are tick counters in the simulated state, never timers. | — |
| **`LocalTimeline`** | lightyear resource that carries **the** tick when networking is active. It advances in `FixedFirst`, including during a rollback, and can jump several ticks during a clock resync. `game_net` copies its value into `game_sim::Tick` (ADR 0002). Its tick-based settings are designed for 60 Hz: at 30 Hz, they last twice as long. | — |

## Authority, networking and netcode

| Term | Definition | C#/.NET analogy |
|---|---|---|
| **Authoritative server** | Only the server decides the state of the world. Clients are "privileged spectators" that send intents. | The Orleans grain is the source of truth; the client only calls its methods. |
| **Intent** | Action request sent by the client ("break the block at (x,y,z) with the tool in slot 3"). The server validates or rejects it. Never a result ("the block is broken, I gained 1 stone"). | A grain method call with validation, rather than a `SetState()`. |
| **Input** | State of the player's controls for one tick (direction, jump, aim), numbered by tick, sent on an unreliable, redundant channel. For movement: `MoveInput { yaw: u16, buttons: u8 }` (`game_protocol`), where every bit combination is valid. | — |
| **Client prediction** | The client immediately applies its own inputs with the `game_sim` code, without waiting for the server, to hide latency. Only the local player is predicted. | An optimistic UI update. |
| **Reconciliation** | On receiving the server state for tick N, the client restarts from that state and replays its not-yet-acknowledged inputs (N+1...). If the prediction was right, nothing moves. | A rebase of local operations onto the server version. |
| **Rollback** | Going back to a past state then re-simulating up to the present. This is the reconciliation mechanism (lightyear provides it). | — |
| **Misprediction** / correction | Difference between the prediction and the server state. Frequent mispredictions are a sign of non-determinism or of misplaced server-only logic. Visible corrections are called *rubber-banding*. | — |
| **Interpolation** | Remote entities are displayed slightly in the past (1 or 2 snapshots behind), interpolating between two received states, for smooth movement. | — |
| **Extrapolation** | Extending movement beyond the last received state. Avoided as much as possible, because it is often wrong. | — |
| **Lag compensation** | To validate a shot or a hit, the server "rewinds" the other entities to the moment the client was seeing, within a capped window. | — |
| **Jitter buffer** | Small buffer (a few ticks) that absorbs irregular packet arrival. | — |
| **RTT** | *Round-trip time*: network round trip in ms. | `ping`. |
| **Snapshot** | Full (or partial) state of a set of entities at a given tick. | — |
| **Delta** / change-based replication | Sending only what changed since the last state acknowledged by the client. | — |
| **Quantization** | Reducing precision before sending (position in 1/4096-block fixed point, 16-bit angle, ADR 0007) to save bandwidth. The server simulates on the quantized values to stay consistent with the client. | — |
| **Priority accumulator** | Each entity accumulates priority every tick. The entities with the most priority are sent as long as the byte budget allows, then their counter is reset to zero. No entity is forgotten for long. | — |
| **Channel** | Logical lane of a connection, with its own reliability and priority. Current map (ADR 0003): inputs, pre-game, `World`, client intents, plus entity replication. One message enum per (channel, direction) pair. | Several message queues with different guarantees. |
| **Handshake** | Initial exchange: connect token, then `PROTOCOL_VERSION` (carried by netcode's `protocol_id`), then the content hash (ADR 0012). A different version leads to rejection before connecting. | — |
| **Pre-game** / **`LinkPhase`** / **`ClientPhase`** | Phase between connection and entering the game (step N8, ADR 0012; lightyear has none): the server announces its content hash (`Announce`), the client requests the registry snapshot, verifies and installs it, then answers `Ready`. Server side the link's `LinkPhase` (`AwaitingContent`, `Ready`, `Refused`), client side `ClientPhase` (`Offline`, `Connecting`, `AwaitingAnnounce`, `LoadingContent`, `InGame`). The server creates the player, replicates and sends chunks only after `Ready`; a timeout, out-of-turn messages or another hash refuse the link (`RefusalReason`). | An "authenticating" state before opening the application session. |
| **X1 gate** | Deployment rule: no server reachable outside the local machine or local network until lightyear includes its security fixes (#1808, #1812, #1818). Step X1 of the plan (INV-20, ADR 0003). | A production go/no-go. |
| **`World` channel** | Server → client channel, reliable ordered, low priority, that carries chunk data, unloads, block changes and edit acknowledgements. A single queue: the client never sees an edit before its chunk (ADR 0014). | — |
| **Push streaming** | The server alone chooses which chunks it sends, from nearest to farthest; the client never requests a chunk (INV-18). The opposite, *pull*, lets the client request (Veloren). | A server push stream rather than client requests. |
| **In-flight window** | Maximum number of chunks sent but not yet acknowledged by a client. The server stops sending when it is full: this is the streaming flow control. | A pipeline's `MaxDegreeOfParallelism`, or a TCP window. |
| **`ChunkAck`** | Cumulative acknowledgement from the client ("I received `count` more chunks"). Used only for flow control (retransmission is lightyear's job). Bounded by the number of chunks in flight; the excess is counted. | — |
| **Edit `seq`** / **`EditAck`** | Increasing number, local to the client, carried by each `EditRequest`. The server sends it back in `EditAck` (accepted, or refused with the actual block); the client then drops its prediction. | A request/response correlation id. |
| **`BlockChanged`** | Message broadcast to the clients that received the chunk: position, new block, new chunk revision. | — |
| **`PROTOCOL_VERSION`** | Integer incremented on every wire format change. | API contract version. |
| **Connect token** | Short-lived, signed token issued by the login service after authentication. The game server only accepts connections that present a valid token (netcode.io model). | A short-lived JWT. |
| **Replication** | Mechanism (lightyear / replicon) that synchronizes ECS components from the server to the clients. | — |
| **Integrated server** | Game server running inside the player's process, in its own Bevy `App` and its own thread, connected to the client by an in-memory transport (crossbeam). Solo play goes through it: same server code, same protocol, same prediction as over the network (ADR 0018). | An in-process host, like a Kestrel server started inside the desktop application. |
| **Open to LAN** | Adding to the integrated server a UDP socket bound to the local network address, so other players on the LAN can join the game. Forbidden beyond the local network before the X1 gate (ADR 0018, INV-20). | — |
| **LAN discovery** | UDP multicast announcement (group `239.255.86.79`, port 45860, TTL 1, every 1.5 s) through which a game opened to LAN appears in the list of nearby clients. Bounded, versioned datagram, with no secret. | Local network service discovery (mDNS/Bonjour). |
| **Session key** (netcode) | netcode private key drawn at random on each launch of the integrated server. The local client uses it without it leaving the process; LAN players receive tokens signed with it. Never the public dev key. | An ephemeral signing key. |
| **Golden test** | Test that compares a message's encoded bytes with a committed reference. If it changes, the format has changed. | An approval test (*ApprovalTests*). |

## World and voxels

| Term | Definition | C#/.NET analogy |
|---|---|---|
| **Voxel / block** | One cell of the world. Content: a `BlockId` (`u16`), the id of the block type in the world's name→id table (ADR 0009). | — |
| **Chunk** | Cube of 32×32×32 blocks (ADR 0005). It is the unit of storage, networking, meshing and persistence. Position: `ChunkPos` (i32, world coordinates divided by 32). | — |
| **`BlockPos` / `LocalPos`** | Position of a block in world coordinates (i32) / inside its chunk (0..32). Converted with `div_euclid`/`rem_euclid` (watch out for negatives). | — |
| **Palette** | Chunk-local list of the `BlockId`s present. Each voxel stores a small index into this list instead of the full `BlockId`. | A dictionary table + indices, like a compact `enum`. |
| **Bit-packing** | Storing each palette index in just enough bits (1, 2, 4, 8...) depending on the palette size. | `BitArray`. |
| **Compaction** | Rebuilding a chunk's palette without entries that are no longer used, at the minimal width. Canonical form: same blocks, same bytes. | A deterministic `TrimExcess()`. |
| **Uniform chunk** | Chunk filled with a single block (air, stone): stored as a single value. | — |
| **Chunk revision** | Counter (`ChunkRevision`) incremented on every change and carried by each `BlockChanged`. It is used to invalidate caches and meshes, and to detect a desynchronized client: the client always expects `local revision + 1` (ADR 0014). | ETag. |
| **Meshing** | Turning a chunk's voxels into renderable triangles. | — |
| **Face culling** | Generating only visible faces (transparent or empty neighbour). | — |
| **Greedy meshing** | Merging adjacent coplanar faces that look identical (same texture layer, flags, tint and AO at the four corners) into large quads, with the same visible surface as one quad per face (`mesh_greedy` against the reference `mesh_naive`). *Binary greedy meshing*: the variant based on bit masks (one `u64` per column to cull 32 faces at a time). | — |
| **AO** (*ambient occlusion*) | Darkening of corners and crevices. For voxels, it is computed per vertex from 3 neighbours (0fps formula, 4 levels). | — |
| **Remesh** | Recomputing a chunk's mesh after a change. An edit on a border also requires remeshing the neighbours (up to 7 at a corner). | — |
| **Padded chunk** | Copy of the chunk with a one-block border taken from the neighbours (34³), needed for AO and culling at the edges. | — |
| **LOD** | *Level of detail*: simplified version of distant chunks. | — |
| **AOI** (*Area of Interest*) | Area around a player in which they receive entities and chunks. For chunks: an interest cylinder (ADR 0014). For entities: distance-based visibility. | Subscription filter (*pub/sub*). |
| **Interest cylinder** | Shape of the chunk AOI: horizontal radius `R`, half-height `H < R` (in chunks), clipped to the world bounds. Recomputed only when the player changes chunk or its view distance changes. | — |
| **View distance** | The horizontal radius `R`, in chunks, of a player's interest cylinder, as the client requests it (`SetViewDistance`, Minecraft's render distance): the server grants min(request, its cap), rate-limited, and answers with the granted radius, which the client's fog follows. Cap: `streaming_radius` on a dedicated server, the code ceiling (32) in single player unless configured (ADR 0014, amendment of 2026-12-10). | A client preference the server bounds, like a requested page size. |
| **Hysteresis** | Gap between the load threshold and the unload threshold (load at `R`, unload beyond `R + 2`), so a player walking along a border does not cause back-and-forth. | Debouncing an event. |
| **On-demand generation** | The server generates a chunk only when a client's interest cylinder needs it, in a background task on the server's own generation thread pool (`generation_threads`), nearest to a player first; the tick never waits for it, and the task is cancelled if every player has moved away before it ran. An unmodified chunk nobody wants is dropped after a delay, since the seeded generator gives it back identical (step S3). | Lazy loading with a background worker pool. |
| **Spawn area** | The chunks around the spawn point generated synchronously at server startup (`spawn_pregen_radius`) and never unloaded (pinned), so every new player lands on terrain at once. | A warmed-up cache. |
| **Region** (spatial) | Coarse cell of the spatial grid (for example 512 blocks) used to track which entities are near whom. | — |
| **View / simulation distance** | What is sent to the client / what is simulated by the server. These are two separate settings. | — |
| **Worldgen** | Procedural generation of the terrain from a seed (noise, biomes, caves, structures). It runs server-side only, outside the tick, in the pure crate `game_worldgen` (ADR 0015). Contract: same seed + same content = same bytes. | — |
| **Climate** | Per-column 2D noise values (continentalness, erosion, temperature, humidity) that drive the terrain shape and the biome choice. | — |
| **Biome** | Region type chosen by the nearest climate point (Voronoi diagram). It only chooses the surface layers; the terrain shape stays continuous across borders. | — |
| **Spline** | Curve defined by control points (here cubic Hermite) that maps a climate value to a target height or a squash factor. Its points are pack data. | A keyframed animation curve. |
| **Density** | 3D field: a voxel is solid where the density is positive. Allows overhangs and cliffs. Evaluated on a coarse lattice (4×8×4) then interpolated. | — |
| **Early exit** | The generator directly returns a uniform chunk (air above the column's maximum surface, stone below the minimum) without evaluating 3D noise. | An early return. |
| **Pulled feature** | Decoration object (tree, rock) placed without depending on generation order: each chunk recomputes the candidates of the neighbouring cells (hash of the seed, the feature name and the cell) and writes only its own voxels. | A pure function called by each consumer, rather than a pushed event. |
| **Global map** (coarse) | Grid of one node per 64 blocks (1,024² nodes) over the whole bounded world, computed once at server startup from the seed and the settings, persisted, then read-only for each chunk: rivers, lakes, major places, later the far view (ADR 0016). Never sent whole to the client. | A cache computed at startup, versioned by its key. |
| **Priority-flood** | Filling the depressions of a height grid: start from the outlets (sea, world edge) and pop nodes from a priority queue in increasing height order; a node lower than the one reaching it is raised to its height. The raised nodes form the lakes. Key (height, index) for a unique order. | A Dijkstra over heights. |
| **D8** / **receiver** | Water routing: each node drains to a single one of its 8 neighbours, the steepest downhill, called its receiver. Rivers merge but never split. | A `parent` pointer in a tree. |
| **Flow accumulation** | For each node, the area (in nodes) that drains through it, summed from upstream to downstream along the receivers. Above a threshold, the node carries a river, whose width grows with the square root of that area. | An `Aggregate` over a tree, from the leaves to the root. |
| **Carving profile** | Lowering of the terrain around a river, based on distance to the course: valley, banks then bed, each with alpha `1 − d²/w²` (ReTerraForged model). It only lowers the terrain. | — |
| **Static water** | `core:water` block placed by generation only (sea, lakes, rivers) that never flows. Not solid, passed through by aiming, rendered translucent, neither breakable nor placeable (ADR 0017). | — |
| **Tint** / **tint channel** | Colour that multiplies a block's (greyscale) texture according to the biome; until biome tint exists, the appearance file's default tint colour (ADR 0022). A block declares a channel (`grass`, `foliage`, `water`, `dry_foliage` or none) and, if needed, the tinted faces (`top`); the biome gives each channel's colour in `tints.ron` (ADR 0019). | A theme variable applied to a base style. |
| **`BiomeId`** / **biome map** | Index of a biome in the tint table received by the client; never persisted. The biome map: the 32 × 32 `BiomeId`s of a chunk column, paletted, attached to each `ChunkData`. | — |
| **Colormap** | Texture that gives a colour based on climate (temperature, humidity), like Minecraft's `grass.png`. For us, an optional authoring tool converted to a table at load time; nothing on the wire. | — |
| **Biome blend** | Average of tint colours over a square of (2r + 1)² columns around each point, for gradual biome borders. Computed by the client once per column (separable box blur), r adjustable as a quality option. | A Gaussian/box blur on an image. |
| **Corner lattice** | 33 × 33 grid of the blended colours at the block corners of a column: each mesh vertex reads its tint there, and two neighbouring columns compute the same values on their shared edge, hence no seam. | — |
| **Toon preset** | A named set of toon look values (`game_client::toon::ToonPreset`: bands, shadow and light tints, rim, AO curve, outline style) compared on screenshots during the P7 look-dev; switched at runtime with F3+T or `game/toon`. Client-only, never sent. | A post-processing profile or a material preset in a game engine. |
| **Chunk golden** | Hash of the bytes of chunks generated at fixed positions, frozen as constants (`GOLDEN` in `crates/game_worldgen/tests/generate.rs`, computed on a frozen copy of the settings) and checked in CI: it detects any drift of the generator (code, floats, platform). | An approval test. |
| **Zone / instance / shard / layer** | Ways of splitting the world or the players across processes or copies: fixed zone per process, instance (private dungeon), shard/layer (copy of an overloaded zone). | Silo partitioning. |
| **AABB** | *Axis-aligned bounding box*: box aligned with the axes, described by a min and a max. The player is an AABB of 0.6 × 1.8 × 0.6 blocks. Exclusive max: the last cell covered by a max `m` is `(m - 1) >> 12`. | A 3D `Rectangle`. |
| **Kinematic controller** / **per-axis sweep** | Movement computed by hand, without a physics engine (ADR 0008): the AABB's displacement is clipped against solid blocks one axis at a time (Y, then the dominant horizontal axis, then the other). Only the blocked component is zeroed, hence sliding along walls. In an unloaded chunk, the entity is **frozen**. | — |

## Content and mods

| Term | Definition | C#/.NET analogy |
|---|---|---|
| **Pack** | Content folder `content/<id>/`: a `pack.ron` manifest and RON definition files, one per definition in a folder per kind (`blocks/stone.ron` is `<id>:stone`; later items, recipes), possibly server scripts (ADR 0011). The base game is the **`core`** pack, loaded by the same code as mods. | A content NuGet package. |
| **Manifest** (`pack.ron`) | A pack's descriptor: `id` (which serves as namespace), semver `version`, `name`, `depends`, `optional_depends`, `api_version`. | A package's `.csproj`/`.nuspec`. |
| **Namespaced name** | Stable identity of a block or item: `namespace:path` (`core:stone`), parts in `[a-z0-9_]`, namespace = pack id. This is what is written in files and in the SQL database. | A fully qualified type name. |
| **Block registry** | `BlockRegistry` (`game_voxel`): flat tables indexed by `BlockId` (name, flags, map colour), built at load time then immutable. | A read-only dictionary loaded at startup. |
| **Block flags** | `BlockFlags(u8)`: `SOLID`, `OPAQUE`, `BREAKABLE`, `PLACEABLE`, `UNKNOWN`, and `LIQUID` *(planned, ADR 0017)* for water. The only thing `game_sim` and the mesher read from a block. | A `[Flags] enum`. |
| **World id table** | Per-world persisted name→id table (`block_names` in `world.sqlite`), append-only: a name keeps its id forever, an id is never reused, `core:air` = 0. Its ids **are** the `BlockId`s (ADR 0009): `game_content::assign_block_ids` builds the world's registry from it and the content. | A table of `IDENTITY` surrogate keys that are never reused. |
| **Placeholder block** | A name of a world's id table that no pack defines anymore: it keeps its id and name with `BlockFlags::UNKNOWN_BLOCK` (solid, opaque, neither breakable nor placeable) and the missing texture, so its blocks stay untouched and come back with their pack (ADR 0009). | — |
| **Unknown block** (placeholder) | Definition given to a name from the table whose pack has disappeared: solid, opaque, neither breakable nor placeable, magenta, same name and same id. Restoring the pack restores the block. | — |
| **Alias** | Redirect `"old:name" -> "new:name"` to rename a block without changing its id (planned). | `[TypeForwardedTo]`. |
| **Override** | Full redefinition of a name from another pack, allowed only with a hard dependency on that pack; the last loaded pack wins (ADR 0011). | — |
| **Load order** | Topological sort of the packs by their dependencies, with ties broken by pack id: same set of packs, same order, same new ids. | — |
| **Content hash** | `game_content::content_hash`: BLAKE3 of `CONTENT_HASH_VERSION` and the postcard encoding of the definitions (name, flags, map colour) in id order. It identifies a content set, independently of `PROTOCOL_VERSION` (ADR 0012). The server stores the hash of each world's registry in `world_meta` and logs when it changes. | An ETag of the content. |
| **Registry snapshot** | `RegistrySnapshot`: the world's block definitions sent by the server on request, zstd over the **content preimage**, bounded at decode and checked by `game_content::verify_snapshot` (sizes, bounded decompression, canonical encoding, the announced hash). The client plays with that registry only, never with its own files' (step N8-6). A disk cache by hash is planned with the assets (step C5). | — |
| **Content preimage** | The bytes the content hash hashes: the `CONTENT_HASH_VERSION` byte, then the canonical postcard of the block list (name, flags, map colour per block, in id order); also the snapshot's payload before compression (`encode_preimage`). A layout change bumps `CONTENT_HASH_VERSION` and `PROTOCOL_VERSION` (golden watched by `cargo xtask protocol-check`). | — |
| **Mod / script** | Pack that adds behaviour through Wasm code executed **server-side only** (ADR 0013). The server never sends code to the client. | A plugin, but truly isolated (which an `AssemblyLoadContext` does not provide). |
| **Hook / mod command** | Hook: function exported by a mod, called by the host on an event (`on-block-broken`). Command: what the hook returns (`set-block`...); the server validates it like a client intent before applying it. | An event handler that returns commands. |
| **WebAssembly (Wasm)** | Portable bytecode format executed in a sandbox. Chosen runtime: wasmtime (Cranelift compiler). | IL executed in a sandbox. |
| **Component model / WIT** | Component model: Wasm standard for components with typed interfaces. WIT: language that describes these interfaces (the host ↔ mod contract, versioned, `api_version`). wit-bindgen generates the bindings in the mod's language (Rust, C/C++, C#, Go...). | WIT ≈ a `.proto` file or a COM interface; wit-bindgen ≈ the stub generator. |
| **WASI** | Standard system interfaces for Wasm (files, clocks, randomness, networking). Not provided to mods: at most a few harmless stubs. | — |
| **Fuel / `StoreLimits`** | Fuel: deterministic instruction budget for a call; when exhausted, it stops the mod (trap). `StoreLimits`: memory and table caps of a mod's `Store`. | A CPU and memory quota per plugin. |
| **Part** | Interchangeable model of the modular character (face, hairstyle, top, bottom, boots...), in `content/core/models/humanoid/<category>/`. Its meshes attach to the body bones of the same name; it lists in `hides` the body regions it replaces (`characters/humanoid.ron`, skill `voxel-character-art`). | A pluggable visual component, like an avatar skin. |
| **Region** (character) | Named part of the character, bound to a bone (`torso`, `thigh_r`, `hair`...). A mesh carries the name of its region; a part hides regions of the bare body. | — |
| **Key colour** / **tint slot** | Exact colour in a character texture that means "slot `shirt`, shade 0.85" instead of a final colour. At render time, the client replaces it with the palette colour chosen by the player × the shade. The slots are `skin`, `hair`, `eyes`, `shirt`, `pants`, `boots`. | A style placeholder filled in with a theme. |
| **Attach point** | Empty bone where equipment attaches: `head_slot` (headwear), `back_slot` (cape, bag), `item_r`/`item_l` (held item, origin at the centre of the grip). | — |
| **Block state** | One combination of a block's `properties` (`facing`, `lit`…). Each state has its own `BlockId` (ADR 0021). | Enum value. |
| **State key** | Persisted name of a state, `core:furnace[facing=north,lit=false]`, properties sorted by name (ADR 0021). | Serialized enum value. |
| **Behaviour** | Engine-provided block logic chosen and parameterised by data (`orientable`, `falls`…), or a `script(..)` hook run on the server (ADR 0021). | Component / strategy. |
| **Appearance file** | Client-side `assets/blocks/<name>.ron`: textures per face (`all("stone")`, `top_bottom_side(..)`, `faces(north: .., ..)`) and the tinted faces with their default colour (`tint: (faces: [up], color: "#9aa82e")`), an overlay drawn over some faces (`overlay: (texture: .., faces: [..])`, the grass side); later variants, animation, model. A texture pack overrides it by path (ADR 0022). | Resource dictionary / skin. |
| **Texture name** / **texture layer** | A block texture is named by its file stem in `assets/textures/blocks/` (`"stone"` = `stone.png`, 32×32). Each texture a block uses becomes one layer of the terrain's `texture_2d_array`, numbered by sorted name from 1; layer 0 is the engine's **missing texture** (magenta checks), shown by any id without appearance. | An index into a sprite sheet. |
| **Face flags** | `FaceFlags` (`game_voxel`), per block face, sent to the shader in `UV_1`: `TINTED` (multiply the texture by the tint in `COLOR.rgb`) and `RANDOM_ROTATION` (the shader turns the texture by `random_quarter_turns` of the block's world position; set by the mesher from the appearance's `random_rotation`). | A `[Flags] enum` per face. |
| **Compass faces** | Face names of appearance files, as in Minecraft: north = -Z, south = +Z, east = +X, west = -X, up = +Y, down = -Y. | — |
| **Map colour** | A block definition's `color`: one sRGB colour per block for maps (`worldmap` example, future minimap); not used to draw the terrain since textures (ADR 0022). | — |
| **Render bucket** | `opaque`, `cutout` or `translucent`: which of a chunk's up to three meshes a block's faces go to (ADR 0022). | Render queue. |

## ECS / Bevy

| Term | Definition | C#/.NET analogy |
|---|---|---|
| **ECS** | *Entity Component System*: entities are identifiers, components are data, systems are functions that process all entities having certain components. | No classes with behaviour: data tables and queries, a bit like LINQ over arrays. |
| **Entity** | Object identifier in a Bevy `World`, local to the process and reusable. Never send it over the network or persist it. | — |
| **Component** | Data attached to an entity (`#[derive(Component)]`). | A POCO. |
| **Resource** | Unique global data of the `World` (`Res<T>`, `ResMut<T>`). | An injected singleton. |
| **System** | Rust function whose parameters (`Query`, `Res`, `Commands`...) tell Bevy what it reads and writes. Bevy automatically parallelizes systems that do not conflict. | A stateless service called every frame. |
| **Plugin** | Bundle of systems, resources and configuration (`SimPlugin`, `ServerPlugin`). | A `services.AddXxx()` extension method. |
| **Schedule / SystemSet** | Schedule: list of systems run together (`Update`, `FixedUpdate`). SystemSet: named group of systems for ordering them as a block. | — |
| **Commands** | Queue of structural changes (spawn, despawn, component insertion) applied later, at a sync point. | A unit of work. |
| **Message / Event / Observer** | Communication between systems. The names have changed across Bevy versions: check the 0.20 docs before using them. | C# events. |
| **Headless** | Bevy application with no window and no rendering (server, tests, bots). | A worker service. |

## Persistence and economy

| Term | Definition | C#/.NET analogy |
|---|---|---|
| **Write-behind** | Live state in memory, written to the database in batches, asynchronously (position, stats every 30 to 120 s, plus on disconnect). | Orleans' deferred `WriteStateAsync`. |
| **Transactional operation** | Item or currency transfer done in a single SQL transaction. | `TransactionScope`. |
| **Dupe** | Illegitimate duplication of items, often caused by a crash between two writes or by a replayed message. | — |
| **Idempotency key** | Unique identifier of an operation: replaying it does not execute it twice. | — |
| **Migration** | Versioned SQL script that evolves the schema (`crates/game_persistence/migrations/`, an `.up.sql` and a `.down.sql`, embedded by `sqlx::migrate!`, run when a world opens). A committed migration is never modified. | EF Core migrations. |
| **World database** | `world.sqlite` in the world folder: one SQLite file per world holding its mutable state (block id table, `world_meta`; later chunks, players, items), WAL mode (ADR 0006). Served by one **writer thread**, the only one that writes. | One database per tenant. |
| **Writer thread** | The `world-db` thread of `game_persistence`: it owns a current-thread tokio runtime, the single write connection (`BEGIN IMMEDIATE`) and the chunk readers (one read-only connection each, their own load queue), and serves requests in order. The tick queues requests with `try_send` on a bounded queue and drains replies once per tick; it never waits for the disk (INV-09). Flushed and joined after the app returns. | A hosted background service fed by a bounded `Channel<T>`. |
| **Chunk checkpoint** | A chunk's bytes at one revision in the world database's `chunk` table (the wire's zstd bytes, or the raw encoding of a uniform chunk), written inside a tick's transaction; it deletes the chunk's journal rows it covers. Loading a chunk = its checkpoint, then its journal (ADR 0006 amendment of 2026-12-10, "chunk persistence design"). Not the WAL checkpoint below. | A snapshot in event sourcing. |
| **Chunk journal** (`chunk_edits`) | One row per block edit since the chunk's checkpoint (`seq`, the revision it produced, position, block), committed in the tick's transaction, so every edit is durable once its tick commits. | An event stream after its last snapshot. |
| **Acquire** | Getting a chunk the server does not hold: load it from the world database, else generate it (never generate over a failed load). One task per chunk on the generation pool (step S4b-5c). | Read-through cache fill. |
| **Unconfirmed map** | `ChunkSaves::unconfirmed` on the server (step S4b-6a, replaces the pending-save map of S4b-4): every chunk with a journal row or a checkpoint the writer has not confirmed, with the `CommitTick` request carrying its latest save (`None` until sent, a batch a full queue refused included), cleared only by that request's confirmation. A chunk in it stays loaded and is never loaded back from the database (either would read older bytes). | An outbox awaiting acknowledgement. |
| **First save** | The first checkpoint of an **explored** chunk: generated and integrated with nothing on disk, never edited. Given by the checkpoint scheduler, so a later generator version cannot change terrain players have seen; such a chunk is not unloaded before it is saved and confirmed, unless `max_unload_waits` chunks are already held for theirs (it then unloads unsaved, counted in `first_saves_dropped`). None while the server stops (it would be generated again identical). | Persisting a cache entry so it survives a change of its source. |
| **PlayerId** | A player of this world (step S4c): `u32`, never 0, allocated by the server tick and written in its `CommitTick`, never reused nor deleted. Not on the wire, not the netcode client id. | A database surrogate key. |
| **Capability** | A named right the server checks (`core.build`, `core.fly`, `core.kick`, `mymod.warp.use`), registered by the engine and server-side mods, additive only (no deny); a `cheat` one counts only in a world that allows cheats (ADR 0031). | A permission or claim in an authorization policy. |
| **Role** / **rank** | A named bundle of capabilities in validated config (`visitor`, `player`, `moderator`, `admin`), ordered by its rank: one may assign roles and act on players only strictly below one's own rank (ADR 0031). | A role in role-based access control. |
| **Owner** | The implicit top role: the integrated server's host, or the dedicated server's console. Derived at runtime, never stored, never assignable in game (ADR 0031). | The database owner, outside the grant tables. |
| **Game mode** | `GameMode { Survival, Spectator }`, set by the server only: a spectator flies through blocks, cannot edit, and is hidden from players who may not see it (ADR 0031). | — |
| **Identity provider** | Where a player's outside identity comes from (`IdentityKey { provider, subject }`): `local_host` (the world's host), `dev_client` (the netcode client id, forgeable), `lan_device` and `account` reserved. Several identities may map to one `PlayerId`. | A login provider (OAuth issuer). |
| **Host link** | The `HostLink` component the `game` binary puts on its in-memory link: the server resolves it to `local_host`. Never inferred from a client id or a message. | The local loopback connection. |
| **Session fence** | `player_state.session`, bumped by each join: a save must carry the current value or the tick fails and halts, so an old session can never overwrite a newer one. | A fencing token (distributed locks). |
| **Checkpoint scheduler** | The part of `ChunkSaves::take_batch` that adds up to `chunk_checkpoints_per_tick` optional chunk checkpoints to a tick's batch, beyond the due ones (a chunk's first edit, `chunk_checkpoint_edits`), never two of one chunk: chunks the unload sweep waits for, the longest journals past `max_journal_rows`, journals older than `chunk_checkpoint_age_ticks` (oldest first), then first saves (round robin). Nothing optional while the server stops or while more than one commit is unanswered (the journal goes first). | A background compaction job with a per-cycle budget. |
| **`ChunkKey`** | A chunk's row key in the world database: its `ChunkPos` packed offset-binary into a non-negative integer (21 bits per axis, `x`, `z`, `y`); only chunks inside the world have one. | A composite key packed into a `long`. |
| **Checkpoint** (WAL) | Copy of the WAL's committed pages into the database file. The writer runs a passive one every `db_checkpoint_interval_secs`, bounding what a power cut can lose under `synchronous=NORMAL`, and a truncating one when the world closes. | — |
| **`item_events`** | Append-only log of item movements, for auditing and investigating dupes. | Audit table / event store. |
| **Ordered item journal** | The tick's item operations (`ItemOp`), applied to the ECS by one server system then committed together, in game order, by a single writer, with the chunk edits that grant or consume items (ADR 0024). | Unit of work flushed per tick. |
| **Item type / `ItemTypeId`** | An item definition (`content/<pack>/items/<stem>.ron`, ADR 0023), persisted by name; `ItemTypeId(u16)` is its in-memory and wire id, reassigned at each server start. | Class / type id. |
| **Item stack / `ItemId`** | What a player holds: a type, a quantity and a difference from the definition (durability used, custom name, mod data); one persisted row with a never-reused `ItemId`. | Entity instance. |
| **Block item** | The item form of a block, generated under the block's name (ADR 0023). | — |
| **Placeholder item** | A persisted item whose type no longer exists: kept inert with its name and data, never deleted (ADR 0023). | — |
| **Hold class** | Default display transforms of an item (`tool`, `sword`, `polearm`, `block`, `flat`), overridable per item (ADR 0023). | — |
| **PrimitiveTools** | Purchased voxel tool pack (19 tool types × 4 materials: Vine, Rope, Obsidian, Birch), the source of the held-item models `content/core/models/items/<material>_<type>.glb`, split by `tools/item_models/split_glb.py`. Licensed: never redistributed, so the repository stays private (ADR 0023 note). | A licensed third-party asset package. |
| **Slot action** | Closed enum of inventory intents carrying what the client expects in the slot; a mismatch is rejected and resynced (ADR 0025). | Command with optimistic concurrency check. |
| **`Ui` channel** | Ordered reliable channel for inventory and container deltas, separate from `World` (ADR 0025). | — |

## Configuration

| Term | Definition | C#/.NET analogy |
|---|---|---|
| **Config scope** | Which file owns a setting, and when it may change (ADR 0020): server (`server.ron`, restart), world (`world.ron`, locked at creation), content (packs), client (`client.ron`, in game). Scopes are never mixed. | Separate `appsettings.json` files per application, plus a per-database settings table. |
| **Layer** | One source of configuration values, parsed into a `*Layer` struct whose fields are all `Option` (`None` = not set here): file, environment variables, command line. Layers are merged field by field by precedence, code default < file < environment < command line, then validated once (`game_content::config`). | One `IConfigurationProvider` of `ConfigurationBuilder`, but typed. |
| **Recoverable settings** | The client's `client.ron` only (ADR 0020 amendment of 2026-12-09): a faulty or unknown value is reset to its default with a warning naming it and its position, and the game rewrites the file (keeping a `.bak`), instead of refusing to start like the server and world files. | A user-scoped settings file that resets a corrupt entry rather than throwing at startup. |
| **Origin** | Where a configuration value or error came from: `ConfigOrigin` (default, file with line and column when known, `VOXEL_*` variable, command-line flag), kept with the value in `Sourced<T>` for errors and the start-up log. | The provider name you see when debugging `IConfigurationRoot.GetDebugView()`. |
| **World folder** | `<worlds_dir>/<world_name>/`: everything one world keeps: `world.ron`, written once at creation (seed, verbatim snapshot of the pack's `worldgen.ron` and its hash, generator algorithm version), `world.lock`, and the world database `world.sqlite` (with its `-wal` and `-shm` files while open: never delete them) for what changes. An existing world generates with its own snapshot; a configuration asking for another seed or other generator settings is refused, never a silent new world (ADR 0020 amendment). | A database directory with its own settings file. |
| **App state** | `game_client::AppState` (ADR 0028): `Title` (the menus), `Session` (connected or connecting to one server, `ClientPhase` inside), `Leaving` (a session ending: client entity despawned, leaving work such as a world save awaited). | An application's top-level navigation state. |
| **Session reset** | `game_client::SessionReset`, the systems run when a session ends: every resource a session fills goes back to its default and session entities are despawned, so the next session starts like a fresh app (ADR 0028, step M0-2). | Disposing a request scope. |
| **Leaving work** | `game_client::LeavingWork`: an entity marking work a session left behind (the integrated server saving and closing its world); `Leaving` reaches the title once none remains, polled each frame, never awaited on the main thread. | A pending shutdown task. |
| **Menu notice** | `game_client::MenuNotice`: why the last session ended or could not start, shown on the title; the first cause wins (`notify`), and a session the player left on purpose leaves none. | An error toast. |
| **World store** | `game_server::world_store` (step M0-5): the worlds of a worlds folder as the menus see them: listed (display name, last played, ready, locked or unreadable), created from a display name and an optional seed (the folder id derived from the name), deleted (never a held world). `world.ron`'s `name` is the display name. | A repository over a folder of documents. |
| **World lock** | `world.lock` in the world folder, locked exclusively with `File::try_lock` by the server that has the world open, held by the `WorldCloser` until the server has stopped and the world database is closed: a second process (a dedicated server, a single player game) cannot open the same world. Released by the OS if the process dies, so never stale. | A named mutex / `FileShare.None` handle held for the process lifetime. |
| **Generator algorithm version** | `game_worldgen::GENERATOR_VERSION`: version of the generator's code, recorded in `world.ron`; a build refuses a world whose version is not in `SUPPORTED_GENERATOR_VERSIONS`. The settings file has its own `version`. | A schema version checked at startup. |
| **Code ceiling** | Hard limit in code that bounds server work (`MAX_*`): a setting may lower it, never raise it (`check_ceiling`). | A hard-coded maximum on top of an options validator. |

## Tooling

| Term | Definition | C#/.NET analogy |
|---|---|---|
| **Cargo workspace** | Set of crates sharing a `Cargo.lock` and a `target/` folder. | A `.sln` solution. |
| **Crate** | Compilation unit (library or binary). | A `.csproj` project. |
| **xtask** | Binary automation crate run with `cargo xtask <command>`. | A tooling project or build scripts in C#. |
| **ADR** | *Architecture Decision Record*: a decision, its context and its consequences (`docs/adr/`). | — |
| **Skill** | `SKILL.md` folder that describes a procedure for an AI agent, loaded only when relevant. | — |
| **proptest / insta / nextest** | Property tests (generated inputs) / snapshot tests / parallel test runner. | FsCheck / Verify / a parallel runner. |
| **netem / clumsy** | Tools that simulate latency, loss and jitter (Linux `tc netem`, Windows clumsy). | — |
| **F3 chord** | Debug shortcut: F3 held as a modifier plus a key (F3+G chunk borders, F3+1 frame-time graph...), bound by physical key. A key pressed during a chord is swallowed: gameplay never sees it. A plain F3 tap toggles the overlay (`game_client/src/debug/chord.rs`). | A keyboard shortcut with a modifier, like Ctrl+K in Visual Studio. |
| **Diagnostic** | Bevy's named metric with a sample history (`DiagnosticPath`, `DiagnosticsStore`). The client registers its own under `client/...` (mesh queue, chunk counts, RTT); the debug graphs plot them. | A performance counter (`System.Diagnostics.Metrics`). |
| **p99** | 99th percentile of a window of samples (nearest rank): the value 99 % of the samples stay at or below. Shows stutter that an average hides. | — |
| **Budget line** | Horizontal line on a graph at the time allowed per frame or tick (16.7 ms = 60 FPS, 33.3 ms = 30 FPS or one server tick). | — |
| **Gizmo** | Debug line drawn by Bevy (`Gizmos`), grouped by `GizmoConfigGroup` so each view toggles on its own (chunk borders, collision boxes). | `Debug.DrawLine` in Unity. |
| **Free camera** | Client-only debug camera (F4) detached from the player, which stands still meanwhile (empty input still sent). It sees only the chunks streamed around the player. Not *fly* / *noclip*, which would move the player and must be a server-granted movement mode (plan step D5). | The scene view camera of a game editor. |
| **BRP** (*Bevy Remote Protocol*) | Bevy's JSON-RPC 2.0 over HTTP (`bevy_remote`). The client's dev-only agent debug channel (feature `debug_remote`, ADR 0027) serves it on `127.0.0.1` with an allowlist of methods (`game/status`, `game/screenshot`...). | A local debugging HTTP endpoint, like an ASP.NET health/diagnostics endpoint bound to localhost. |
| **JSONL** (*JSON Lines*) | One JSON object per line; the agent channel's telemetry format (`game/telemetry`), readable line by line while it is written. | — |
