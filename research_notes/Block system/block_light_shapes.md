# Block light and block shapes (collision, selection, physics) for the voxel MMO

Scope: (A) block light emission + sky light propagation, (B) non-full block shapes for collision, selection, physics and face culling. Context read before researching: `crates/game_voxel/src/mesher.rs` (naive mesher, 0fps vertex AO, `PaddedChunk` 34³, culling on `OPAQUE` only), `crates/game_sim/src/physics/collision.rs` (`move_aabb`: Y then dominant horizontal axis, every solid cell is `Aabb::block(cell)`, unknown cell = frozen), `crates/game_voxel/src/spatial/raycast.rs` (f32 DDA, `is_solid` per cell, ties X/Y/Z), `crates/game_voxel/src/registry.rs` (`BlockFlags` u8: `SOLID`, `OPAQUE`, `BREAKABLE`, `PLACEABLE`, `UNKNOWN`; ADR 0017 adds `LIQUID` bit 5; bits 6-7 free), ADR 0017 (static water, swimming deferred).

Security note for the report writer: the Seed of Andromeda "Fast Flood Fill Lighting" articles (the classic reference for flood-fill removal) could not be fetched (TLS certificate error), and a 2026 comment on 0fps reports that those links now redirect to a "Win+R, Ctrl+V, Enter" page, i.e. a ClickFix-style malware lure — [0fps, Voxel lighting](https://0fps.net/2018/02/21/voxel-lighting/). Do not link them in the repo; use Starlight/voxel-light/voxelize as the removal-algorithm references instead.

## A1. How do reference engines model block light and sky light?

### Takeaway
Every block-game reference (Minecraft, Luanti, Vintage Story, Veloren, Seed of Andromeda/0fps) uses the same core: two light channels (sky, block), small integer levels, BFS flood fill decreasing by 1 per step, sky light passing straight down undiminished, and a "removal then re-propagate" pass on edits. They differ in channel count (mono vs RGB), max level (14/15/24/31) and where the work runs.

### Cited Findings
- Minecraft: levels 0-15, two types (sky, block); client light = `max(sky, block)` — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)
- Minecraft block light drops by 1 per block of taxicab distance (torch 14 on a floor: 13 on the 4 adjacent floor blocks, 12 on the 4 diagonals) — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)
- Minecraft sky light: 15 for blocks exposed vertically to the sky; going straight down through a transparent block it stays 15; horizontally or upward it drops by 1; opaque blocks stop it — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)
- Sky light stored values do not change at night; night comes from an "internal sky light" (clear noon 15, rain 12, thunder 10, midnight 4), with internal = L − (15 − s) for stored sky s < 15 — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)
- Filtering: in Java, water, ice, leaves, cobweb, slime, honey, lava etc. reduce sky light by 1 and do not affect block light; Bedrock has per-block amounts (beacon 14, anvil 3, ice 3, leaves 2, water 1); Java also uses *directional* opacity for stairs, slabs, snow, farmland, dirt path (path stops light going downward) — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)
- Emission examples: beacon 15, lit furnace 13, nether portal 11, crying obsidian 10, candles 3/6/9/12; torch 14 from the block light example — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)
- Rendering: classic lighting is monochrome; block light leans orange, daytime sky light white; fixed cardinal face shading up 100%, down 50%, E/W 60%, N/S 80% — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)
- Minecraft's lightmap is a 2D texture: vertical axis sky light 0-15, horizontal axis block light 0-15 (F3+4 debug view) — [Minecraft feedback, Java 26.1 notes](https://feedback.minecraft.net/hc/en-us/articles/44551668333837-Minecraft-Java-Edition-26-1); a bug report proposes clamping lookups to texel centers 0.5/16..15.5/16 in `shaders/include/light.glsl` — [MC-278012](https://bugs-legacy.mojang.com/browse/MC-278012)
- Luanti: light stored in `param1`, "with and without sun in its lower and upper 4 bits"; `paramtype = "light"` is needed for light to spread; nodebox/mesh/plantlike drawtypes take brightness from it — [Luanti API, Nodes](https://api.luanti.org/nodes/)
- Luanti `light_source` max is 14 (`core.LIGHT_MAX`); `sunlight_propagates = true` means "sunlight will go infinitely through this node" — [Luanti API, Definition tables](https://api.luanti.org/definition-tables/)
- Luanti MapBlocks are 16³; per-block flags `is_underground` ("0 if there will be no light obstructions above the block") and `day_night_differs` (only those blocks are updated on day/night change); `lighting_complete` u16 = one flag per direction per light bank (day/night), light is recomputed when block and neighbour are both loaded if a flag is false — [Luanti world format](https://github.com/luanti-org/luanti/blob/master/doc/world_format.md)
- Vintage Story: `lightHsv` byte[3] "hue, saturation and brightness value" for emitters (torch, oil lamp, lantern); `lightAbsorption` "Any value above 32 will completely block all light" (the wiki lists two conflicting ranges, 0..32 default 0 and 0..255 default 99) — [VS wiki, Block Json Properties](https://wiki.vintagestory.at/Modding:Block_Json_Properties)
- Veloren: terrain light is computed on the client CPU during chunk meshing by `calc_light`, a queue flood fill; `SUNLIGHT = 24` is the max level and `MAX_LIGHT_DIST = 24` the reach; sunlight seeds by casting down each column, attenuated by `get_max_sunlight()`; two separate maps, `light` (sun) and `glow` (emissive blocks), packed per vertex with colour and AO via `make_col_light` — [Veloren docs, mesh/terrain.rs](https://docs.veloren.net/src/veloren_voxygen/mesh/terrain.rs.html)
- A Veloren devlog (search snippet, page not fetched) says point lights are capped at the closest 32 — [search result pointing to Veloren devlog; unverified]
- 0fps: "Flood fill lighting is an approximation of ambient occlusion"; storage comparison: Minecraft 1 byte/voxel (4 bits torch + 4 sky), Seed of Andromeda 2 bytes (R, G, B, sky × 4 bits), the 0fps/codemao engine 4 bytes (RGB + 5 sky directions); two channels let "the color of the day light to change dynamically without requiring large terrain updates" — [0fps, Voxel lighting](https://0fps.net/2018/02/21/voxel-lighting/)
- 0fps uses word-level parallelism (SWAR) for per-channel less-than, max and decrement-with-saturation on packed nibbles — [0fps, Voxel lighting](https://0fps.net/2018/02/21/voxel-lighting/)
- Multidirectional sun was criticised as "impossible in chunked infinite world" because opacity outside loaded areas is unknown (commenter) — [0fps, Voxel lighting](https://0fps.net/2018/02/21/voxel-lighting/)

### Inferences
- Minecraft-style light is cheap to reason about and well understood; Veloren shows a Rust engine computing it on the client inside the mesh job, padded by the light reach.
- Taxicab decrement means light pools are diamond-shaped (octahedra); with toon banding this produces visible diamond contours around torches. Either embrace it as a stylistic trait or smooth it (vertex averaging + band softening).

### Gaps
- Seed of Andromeda primary articles unavailable (see security note).
- Exact Vintage Story HSV ranges (the official light wheel page `tyron.at/vs/vslightwheel.html` failed with a self-signed certificate).
- No primary source found on whether Luanti's current master still blends day/night purely in the shader (older shaders did, see A5).

## A2. Coloured vs monochrome light, and per-voxel storage

### Takeaway
Monochrome sky + block light fits in 1 byte per voxel (two nibbles); RGB block light + sky fits in 2 bytes (four nibbles). RGB costs 2× memory, 3 BFS channels and a harder removal pass (each channel decays independently), and the gain is mostly artistic. For a cartoon style the cheaper path is monochrome levels with colour applied in the shader (warm block light, time-of-day sky tint), keeping the data model open to RGB later.

### Cited Findings
- Storage options: 1 byte (MC), 2 bytes RGB+sky (SoA), 4 bytes RGB + 5 sky directions (0fps) — [0fps, Voxel lighting](https://0fps.net/2018/02/21/voxel-lighting/)
- Minecraft section light arrays: 4 bits per cell, 4096 cells × 4 bits = 2048 bytes per layer per 16³ section — [VoidMC protocol reference, Chunks & Lighting](https://voidminecraft.github.io/VoidMC/reference/protocol-specs/v26.1.2/chunks.html)
- Coloured removal: in the `voxel-light` crate each RGB channel decays independently, and "A channel is dependent if it's nonzero and less than the node's old value" (two-phase BFS removal) — [voxel-light colored.rs](https://docs.rs/crate/voxel-light/0.1.0/source/src/colored.rs) (seen via search summary)
- Voxelize (Rust server + TS client) removes coloured light "per colour" in batch BFS — [voxelize three_pass_lighting.md](https://raw.githubusercontent.com/voxelize/voxelize/master/notes/three_pass_lighting.md)
- Vintage Story authors emitter colour as HSV — [VS wiki, Block Json Properties](https://wiki.vintagestory.at/Modding:Block_Json_Properties)
- Coloured flood fill perceptual caveat: "luminance is perceived differently in colored lights than vanilla lighting" (Canvas PR #428, search summary) — [Canvas PR #428](https://github.com/vram-guild/canvas/pull/428)
- Classic Minecraft tints block light orange in rendering while storing mono levels — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)

### Inferences
- Memory for our 32³ chunks: mono = 32 KiB per chunk (1 B × 32768), RGB+sky = 64 KiB. A loaded radius of e.g. 12 chunks horizontally × 8 vertically ≈ 4600 chunks → ~150 MiB mono vs ~300 MiB RGB if stored densely. Light must therefore be stored *paletted/uniform like `ChunkStorage`*: most chunks are uniformly sky 15 (open air) or 0 (deep stone), so a `Uniform` variant removes the bulk.
- Recommended data model: emitter defined as `light: { level: 0..=15, color: optional sRGB }`. v1 propagates only `level` (mono); `color` is used only as a per-emitter hint the shader cannot see after propagation, so in v1 a single global warm tint is applied. RGB propagation (u16/voxel, SWAR ops per 0fps) is a later, separately measured step.
- Keep max level 15 (nibble). Luanti's 14 and Veloren's 24 show the number is a free design choice; 15 maps to a nibble and to a 16×16 lightmap.

### Gaps
- No measured cost comparison of mono vs RGB BFS was found; must be prototyped.

## A3. Where to compute light (server, client, both) and send vs recompute

### Takeaway
Minecraft computes light on the server and ships it (two nibble layers per section, with "empty" masks); Veloren computes it only on the client at mesh time; Luanti persists light with each MapBlock and tracks per-side completeness. For us: block light is local (radius ≤ 14 < 32) and can be recomputed by the client from the 3×3×3 chunk neighbourhood it already needs for meshing; sky light depends on the whole column above (Y range 1024 = 32 chunks), which the client may not have, so the server should own sky light and send a compact form.

### Cited Findings
- Minecraft Level Chunk With Light / Update Light share a light sub-payload: sky light mask + block light mask (one bit per section), empty sky/block masks ("treat it as fully dark"), and one 2048-byte array per set bit; light sections cover one section below and one above the world (24 sections → 26 light bits); a section absent from both masks is unchanged — [VoidMC protocol reference](https://voidminecraft.github.io/VoidMC/reference/protocol-specs/v26.1.2/chunks.html)
- Chunks without neighbours are often not rendered "so that lighting and connected blocks can be handled correctly" — [Minecraft Wiki, Chunk format](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)
- Vanilla since 1.14 stores light only within one section radius of a non-empty section — [Starlight TECHNICAL_DETAILS](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- Server-side gameplay uses light: hostile mobs need internal sky light ≤ 7 and block light 0; Java passive mobs need block light ≥ 9 when not sky-exposed; crops check their own block, saplings/grass check the block above, under-lit crops uproot — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)
- Veloren computes sun and glow maps client-side during meshing, padding the scan by `MAX_LIGHT_DIST` — [Veloren mesh/terrain.rs](https://docs.veloren.net/src/veloren_voxygen/mesh/terrain.rs.html)
- Voxelize keeps Rust server and TS client light implementations "data-parallel" — [voxelize three_pass_lighting.md](https://raw.githubusercontent.com/voxelize/voxelize/master/notes/three_pass_lighting.md)
- Luanti stores light in the MapBlock and recomputes when `lighting_complete` flags are false and the neighbour is loaded — [Luanti world format](https://github.com/luanti-org/luanti/blob/master/doc/world_format.md)

### Inferences
- **Block light locality proof**: a path of length ≤ 14 from an emitter to a cell P stays within taxicab distance 14 of P, hence inside the 3×3×3 chunk neighbourhood of P's 32³ chunk. So block light for chunk C is an exact pure function of the blocks in C's 26 neighbours + C — the same neighbourhood `PaddedChunk` already requires to be loaded. The client can recompute it deterministically; nothing needs to be sent. (Holds for any max level < 32.)
- **Sky light is not local**: a cave at y = −400 is dark only if something opaque exists above it, up to y = 511. The server generates and owns whole columns; the client receives an AOI that may not include the column above. Options: (a) server computes sky light and sends it per chunk (Minecraft model; compresses very well since most chunks are uniform 0 or 15), (b) server sends per chunk only the 32×32 "sky light entering through the top face" plane (512 B as nibbles) and the client propagates inside the chunk and to neighbours — exact only if horizontal sky spread from neighbouring unloaded chunks is ignored at the AOI edge, (c) per-column heightmap of the highest light-blocking block (cheap, but caves under overhangs would be wrong without BFS). Recommended: (a) with `Uniform`/paletted light encoding, as a new field of the chunk message (a protocol change: `PROTOCOL_VERSION` + 1, ADR).
- Integrated server (ADR 0018): in solo, the client and server run in one process; the client may read the server's light directly, but keeping the networked path identical is simpler to test.
- Light does not affect predicted movement, so it need not be bit-identical between client and server; only spawning/growth (server-only, not predicted) reads it on the server. Therefore light code belongs in `game_voxel` (pure, no Bevy) but outside `game_sim`'s determinism-critical path; the server's copy is authoritative for gameplay, the client's for pixels.
- Persistence: light is derivable from blocks, so it need not be persisted (unlike Luanti) — recompute on load, costing one sky + block pass per loaded chunk (measure). Persisting would change ADR 0005's chunk format.

### Gaps
- Whether the client AOI will be vertically bounded (and by how much) is a project decision not yet documented; it decides between options (a)/(b).
- No primary source on modern Minecraft clients re-running the light engine locally after receiving server light.

## A4. Incremental updates on edit, chunk borders, cost budget, async

### Takeaway
Use a single BFS propagator for increases and a "decrease" BFS that zeroes dependent cells and re-queues brighter neighbours (Starlight), applied in three ordered passes: commit block changes, remove light of removed sources/new blockers, then flood all new light once (Voxelize). A single torch place/remove touches ~4089 cells (taxicab ball of radius 14). The expensive case is sky light removal down deep shafts, which justifies running light off the tick with a budget and coalescing with the remesh.

### Cited Findings
- Vanilla Minecraft light engine: re-reads all 6 neighbours per queued position, reads block states for shapes, uses a level-ordered `LongLinkedOpenHashSet` queue and a hashtable of section → nibble arrays with copy-on-write — [Starlight TECHNICAL_DETAILS](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- Starlight: one BFS for block and sky light; queue entries = position + level (+ flag for "needs collision-shape check", which most blocks do not); increases read only the target neighbour, skip neighbours already ≥ target, do not queue levels 0 or 1 — [Starlight TECHNICAL_DETAILS](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- Starlight decreases: a neighbour at or below the target is set to 0 and queued for decrease; a brighter neighbour is queued for increase, with a check that its level still matches — [Starlight TECHNICAL_DETAILS](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- Starlight sky init starts one block above the highest non-empty section and propagates down through zero-opacity, non-conditionally-opaque blocks, using a per-section bitset of guaranteed-transparent blocks and a heightmap; it does not propagate light into chunks not marked lit — [Starlight TECHNICAL_DETAILS](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- Starlight call counts for one light update: 24535 light gets / 4089 sets / 4088 block gets (vanilla theory 171739 gets); skipping level-0 entries 24535 → 19819; vs vanilla: glowstone remove ~28× faster, place ~12×, block place at y=254 ~37×; profile: ~12% sky source setup, 4% block reads, 27% light reads — [Starlight TECHNICAL_DETAILS](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- Starlight lightbench: 10404 chunks in 66.9 s vs vanilla 1.16.5 139.7 s (the document says the test is invalid for 1.20+) — [Starlight TECHNICAL_DETAILS](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- Voxelize three passes: (1) apply voxel changes (only pass allowed to stop early on time budget; later passes "must operate on the final topology"), (2) remove light from deleted sources (batched BFS per colour), (3) re-evaluate transparency changes, remove now-blocked light, queue new sources, "flood all queued light once"; removal BFS must stay FIFO ("LIFO can starve nodes and leave artefacts"); skipping pass 2 "leaves residual light that can never be removed"; warns about "half-updated neighbours" — [voxelize three_pass_lighting.md](https://raw.githubusercontent.com/voxelize/voxelize/master/notes/three_pass_lighting.md)
- Luanti tracks per-face light completeness so border light is fixed when the neighbour loads — [Luanti world format](https://github.com/luanti-org/luanti/blob/master/doc/world_format.md)

### Inferences
- 4089 = number of cells within taxicab distance 14 ((2n+1)(2n²+2n+3)/3 for n = 14), matching Starlight's 4089 sets: one torch edit is ~4k cell writes and ~20-25k reads with a good BFS — microseconds-to-low-milliseconds territory, fine even on the tick budget. Measure on our layout.
- Sky light worst case: closing the top of a 1000-block-deep open shaft decreases sky light along the whole shaft and its horizontal spread (potentially 10^5+ cells). With Y ∈ [−512, 512) and planned caves this case is real; run light updates on an async task pool (INV-08, nothing blocking in the tick), coalesce edits per frame (Voxelize pass structure) and hand results to the remesh queue.
- Edit → remesh set: chunks whose light changed, plus chunks whose padded border sample changed. Since light radius 14 < 32, a block-light change reaches at most the 3×3×3 neighbourhood; sky light may reach any chunk below in the column.
- Mesher integration: extend `PaddedChunk` to carry a light sample (34³ nibbles) next to block ids, so meshing stays a pure function of an immutable snapshot (the async mesher keeps working on snapshots). Alternatively Veloren-style: compute block light inside the mesh job from a padded 32+2·15 = 62³ block sample (~238k cells) — simpler (no light cache, no light invalidation), but recomputes every remesh; measure both.
- BFS queue: a `VecDeque<(u32 packed index, u8 level)>` per job, flat arrays indexed like `ChunkStorage` (x + z·32 + y·1024); avoid hash maps (Starlight's main win over vanilla).

### Gaps
- No published numbers for deep-shaft sky removal cost; must be measured on a synthetic worst case.

## A5. Visuals: baked per-vertex light vs light volumes, day/night without remesh, toon banding, dynamic lights

### Takeaway
Bake per-vertex *sky* and *block* levels separately (plus AO) into a compact vertex attribute and combine them in the fragment shader through a small 2D ramp texture (Minecraft's 16×16 lightmap idea) whose sky axis is scaled by a time-of-day uniform: day/night then never remeshes, and the ramp is where the toon bands are art-directed. Smooth per-vertex averaging follows Minecraft smooth lighting with NeoForge's fixes; greedy meshing must only merge quads with equal light and AO at every vertex. Held torches use real Bevy point lights, not voxel light.

### Cited Findings
- Two channels let daylight colour change "without requiring large terrain updates" — [0fps, Voxel lighting](https://0fps.net/2018/02/21/voxel-lighting/)
- Older Minetest shaders read day and night light from vertex colour and mix them with a day/night ratio uniform, without rebuilding meshes; vertex alpha = share of sunlight; the C++ mesher bakes AO into the light values before encoding (an issue says this loses precision in dark areas) — [Minetest nodes shader (Debian 0.4.10)](https://sources.debian.org/src/minetest/0.4.10%2Brepack-1/client/shaders/nodes_shader/opengl_vertex.glsl), [commit cd1f604](https://code.moparisthebest.com/moparisthebest/minetest/commit/cd1f604ffe6130fd7d3a8358a8cebd7f821f9a11), [Luanti issue 15176 mirror](https://github.com/luanti-org/luanti/issues/15176)
- Minecraft lightmap: 2D texture indexed by sky (vertical) and block (horizontal) level — [Minecraft feedback 26.1](https://feedback.minecraft.net/hc/en-us/articles/44551668333837-Minecraft-Java-Edition-26-1)
- Vanilla smooth lighting samples a 3×3 grid around a face; each vertex combines centre, two edges and one corner, averaging "after replacing any 0 with the center light level"; known bugs: seams, corner check off by one block (light leaks through solid blocks), wrong fallback edge in 2 of 4 cases; NeoForge's fix weights the four inputs equally using whether each came from a solid block, checks the correct corner, and for inset faces (slab tops) always samples inside light — [NeoForged, A New Block Model Lighting Pipeline](https://neoforged.net/news/enhanced-ao/)
- 0fps AO: `vertexAO(side1, side2, corner)`; flip the quad diagonal by comparing AO sums; greedy meshing should "merge facets which have the same ambient occlusion value across each of their vertices" — [0fps, Ambient occlusion for Minecraft-like worlds](https://0fps.net/2013/07/03/ambient-occlusion-for-minecraft-like-worlds/)
- The original AO mod author: smooth lighting averages light at vertices and "it'd give me AO for free"; a commenter: equivalent only when all non-zero light levels are equal — [0fps AO post](https://0fps.net/2013/07/03/ambient-occlusion-for-minecraft-like-worlds/)
- Veloren packs light, glow, colour and AO per vertex (`make_col_light`) — [Veloren mesh/terrain.rs](https://docs.veloren.net/src/veloren_voxygen/mesh/terrain.rs.html)
- Bevy custom vertex attribute: `MeshVertexAttribute::new("BlendColor", 988540917, VertexFormat::Float32x4)`, inserted with `with_inserted_attribute`, exposed in `specialize` via `get_layout(&[... .at_shader_location(1)])`, read in WGSL as `@location(1)` — [Bevy example, custom vertex attribute](https://bevy.org/examples/shaders/custom-vertex-attribute/) (page shows `latest`, not a pinned version)

### Inferences
- Vertex format proposal: one `Uint32` (or `Uint16x2`) attribute packing sky (4 bits), block (4 bits), AO (2 bits) per vertex, alongside the existing `ao`/`blocks` arrays of `ChunkMesh`. Keep AO separate from light (avoid Luanti's baked-AO precision issue) so the toon shader can soften AO independently (skill `toon-rendering`: "softened AO").
- Shader: `light = ramp(sky × day_factor(t), block)` from a 16×16 (or 16×16×N for dawn/dusk) ramp texture; quantization into 2-3 bands happens *after* interpolation, matching the toon skill's banded `N·L`. Final = albedo × max(sun-band × sky_term, block_term) with cool-tinted shadows. Tweaking the ramp is a content/data change, not a remesh.
- Light volumes (3D texture per chunk sampled in the fragment shader) avoid remeshing on light change and give per-pixel smoothness, but cost GPU memory per chunk (32 KiB R8), need texture arrays/bindless, and trilinear sampling leaks through 1-block walls. Given vertex light already solves day/night without remesh, volumes are not worth it for v1 (no source found comparing both in a shipped voxel game; this is reasoning).
- Dynamic held torch: voxel flood light would re-BFS every time the player moves; use a Bevy `PointLight` attached to the carrier (clustered forward, cap the count like Veloren's 32), and quantize its contribution into the same bands in the toon shader. Optionally mirror the voxel look by using a taxicab-like falloff in the shader.
- Greedy meshing (planned) must compare light per vertex as well as AO (0fps rule extended); with smooth light, merges drop in lit areas — measure.

### Gaps
- No primary source on Bevy 0.20's point-light limits in clustered forward for this project's target hardware.
- Minecraft's exact modern lightmap formula (time-of-day, flicker, gamma) not found in primary sources.

## B1. How do reference engines model non-full block shapes?

### Takeaway
All references separate *collision* shape, *selection/outline* shape and *face-occlusion* information per block (state), expressed as unions of axis-aligned boxes in block-fraction units. Minecraft has the most shape kinds (outline, collision, support, render/occlusion, camera, interaction override); Luanti and Vintage Story expose 2-3 box lists in data files, defaulting collision and selection to the visual node box.

### Cited Findings
- Minecraft getters: `getShape` (selection/outline, default full cube, also particles), `getCollisionShape` 4-arg (entity collision; default = shape if the block blocks movement, else empty), 3-arg "support" shape (whether a side can support e.g. a torch; leaves support nothing, soul sand/snow support more), `getRenderShape` (face culling of neighbours and `isOpaqueCube`, which also affects pathfinding; glass uses `notSolid()`), camera ray shape (3rd person), and an interaction override shape — [Commoble's VoxelShape gist](https://gist.github.com/Commoble/1e44951973ccc518248ccc0ee3880bf9)
- Minecraft `VoxelShapes` API: `cuboid(...)`, `union`, `combineAndSimplify`, `transform(shape, DirectionTransformation)` for rotations, `calculateMaxOffset(axis, box, shapes, maxDist)` for collision, `isSideCovered`, `adjacentSidesCoverSquare`, `unionCoversFullCube` — [Yarn 1.21.7 VoxelShapes](https://maven.fabricmc.net/docs/yarn-1.21.7+build.1/net/minecraft/util/shape/VoxelShapes.html)
- Minecraft examples (pixels, 16 px = 1 block): fence collision 4×24×4 (1.5 blocks) vs interaction 4×16×4, plus boxes per connected side; walls collision 24 px high; snow collision 16×(2L−2)×16 vs interaction 16×2L×16; soul sand and mud collision 16×14×16 vs full interaction; cactus 15×15×15 vs 15×16×15; honey 14×15×14; scaffolding context-dependent; interaction boxes usually inside 1×1×1 (exceptions: piston arms, lectern, open shulker) — [Minecraft Wiki, Hitbox](https://minecraft.wiki/w/Hitbox)
- No-collision blocks: grass, signs, buttons, levers, torches, cobweb, water, lava — [Minecraft Wiki, Hitbox](https://minecraft.wiki/w/Hitbox)
- Luanti node boxes: `regular`, `fixed` (one or many boxes, facedir rotation), `leveled`, `wallmounted`, `connected` (connect_* / disconnected_* boxes depending on neighbours); box = `{x1,y1,z1,x2,y2,z2}` in [−0.5, 0.5]; advice to "keep each value within the range of [-1.45, 1.45]" to avoid collision issues — [Luanti API, Nodes](https://api.luanti.org/nodes/)
- Luanti `selection_box` / `collision_box` default to `node_box` for the nodebox drawtype; `walkable` (collide), `pointable` (`true`/`false`/`"blocking"`), `buildable_to` (replaceable) — [Luanti API, Definition tables](https://api.luanti.org/definition-tables/)
- Vintage Story: `collisionbox`, `collisionboxes`, `selectionbox`, `selectionboxes`, `collisionSelectionBoxes` (stairs), per-variant `...ByType` and `rotateY` 90/180/270; `null` removes collision; values in 0..1 block fractions in examples; "Collision and selection boxes are most likely equal" — [VS wiki, Block Json Properties](https://wiki.vintagestory.at/Modding:Block_Json_Properties)
- Vintage Story face flags: `sideopaque` per side (culls the opposite neighbour face), `sidesolid` per side (attach torches), `sideEmitAo` per side, `faceCullMode` (default, nevercull, merge = cull against same id e.g. ice, ..., liquid) — [VS wiki, Block Json Properties](https://wiki.vintagestory.at/Modding:Block_Json_Properties)

### Inferences
- Our current `BlockFlags::SOLID` conflates "collides" and "supports placement" (`try_edit` uses `SOLID` as support). Minecraft and VS split these: collision shape vs per-side support (`sidesolid`). `OPAQUE` conflates "culls neighbour faces" and "darkens AO" (VS splits `sideopaque` / `sideEmitAo`) and will also mean "blocks light".
- Rotated variants (stairs facing, slabs top/bottom) need either block states or one `BlockId` per variant. ADR 0005/0009 have no block-state concept yet; generating rotated variants as separate ids at content load (VS `ByType` style) needs no format change.

### Gaps
- Minecraft's handling of shapes extending above the cell during the collision scan (fences, 1.5 high) not confirmed from a primary source.

## B2. Movement-affecting block properties (step-up, climb, swim, friction, speed, damage, passable)

### Takeaway
The common set is: step height (Minecraft 0.6 block), climbable (ladders), liquid movement physics + move resistance, surface friction/slipperiness (ice 0.98, blue ice 0.989 in Minecraft; VS `dragMultiplier` 0.02 on ice), walk-speed multiplier (soul sand ~42% slower, VS spiderweb 0.25, stone path 1.15), damage per second, and "no collision" (passable plants). These are small per-block scalars that fit a flat table read by `game_sim`.

### Cited Findings
- Minecraft `step_height` attribute default 0.6, range 0..10; `jump_strength` default 0.42; `safe_fall_distance` 3 — [Minecraft Wiki, Attribute](https://minecraft.wiki/w/Attribute)
- Ice and packed ice slipperiness 0.98, blue ice 0.989 (was 0.999 before 18w16a); boats top speed 72.73 m/s on blue ice vs 40 on ice — [Minecraft Wiki, Blue Ice](https://minecraft.wiki/w/Blue_Ice)
- Bedrock `minecraft:friction` component: default 0.4, ice 0.02, higher = more friction (opposite convention to Java slipperiness) — [Microsoft Learn, block friction](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/blockcomponents/minecraftblock_friction) (search summary)
- Soul sand: collision 14/16 high, entities sink 2 px (0.125 block), slows by ~41.91% (player 2.508 m/s); a solid cover thicker than half a block removes the slowdown — [Minecraft Wiki, Soul Sand](https://minecraft.wiki/w/Soul_Sand)
- Ladder: climb ~2.35 blocks/s, max descent ~3 blocks/s, sneaking holds position, active "whenever the player's lower half is in the block occupied by a ladder", bounding box 3/16 block thick — [Minecraft Wiki, Ladder](https://minecraft.wiki/w/Ladder)
- Luanti: `climbable`, `liquid_move_physics` (defaults to true for liquids), `move_resistance` 0..7 (defaults to `liquid_viscosity`), `damage_per_second` (player inside node), `drowning`, `post_effect_color` (screen tint inside node), `walkable = false` for passable nodes — [Luanti API, Definition tables](https://api.luanti.org/definition-tables/)
- Vintage Story: `climbable`, `walkspeedmultiplier` (spiderweb 0.25, stone path 1.15; applies "when standing on or inside this block"), `dragMultiplier` ("slipperiness factor", 0.02 for glacier/lake ice) — [VS wiki, Block Json Properties](https://wiki.vintagestory.at/Modding:Block_Json_Properties)

### Inferences
- Step-up height must be ≥ 0.5 so slabs can be walked onto; 0.6 block = 2457.6 sub-units, not exact. Choose an exact value: 9/16 block = 2304 units (lets players step slabs and 1/16 carpets/snow layers, not full blocks). Implement as Minecraft does conceptually: if on ground and a horizontal axis was blocked, retry the move from the box raised by step height, then sweep down; keep whichever moved further horizontally. Pure integer, deterministic, inside `move_aabb`'s caller (`step_player`).
- Friction/speed/jump factors as Q16 integers (the `game_sim` convention), validated ranges in content (e.g. friction factor 0..=65536). Determine "block under the feet" with an integer rule (block at `(feet.y − 1) >> 12` under the box centre, or the max over the cells under the footprint, chosen once and documented).
- Damage per second is server-only (AGENTS: final damage is not predicted); climbable/liquid/friction/speed affect movement and therefore must be in `game_sim` and identical on both sides.
- ADR 0017 defers swimming; `LIQUID` plus a `move_resistance`-like scalar later is the Luanti-proven shape.

### Gaps
- Java default slipperiness 0.6 and slime 0.8 are commonly quoted but not confirmed by a fetched primary source.
- No source fetched on Minecraft's exact step-up algorithm order.

## B3. Deterministic, cheap collision in fixed point; raycast against sub-block boxes; partial-face culling in the mesher

### Takeaway
Store each shape as a short list of integer AABBs on a 1/16-block grid (Minecraft's pixel unit); 1/16 block = 256 of our 1/4096 sub-units, so converting to `SubBlockPos` is an exact shift and `move_aabb`'s `clamp_axis` works unchanged on per-box `Aabb`s instead of `Aabb::block(cell)`. Selection = DDA over cells, then a slab test per box. Culling = a per-block 6-bit "full face" mask derived from the occlusion boxes, plus partial-block faces emitted per box.

### Cited Findings
- Minecraft collision resolves per axis with `calculateMaxOffset(axis, box, shapes, maxDist)` over the shapes of nearby blocks — [Yarn VoxelShapes](https://maven.fabricmc.net/docs/yarn-1.21.7+build.1/net/minecraft/util/shape/VoxelShapes.html)
- Shapes are given in pixels (16 per block) in the Minecraft wiki tables (e.g. fence 4×24×4) — [Minecraft Wiki, Hitbox](https://minecraft.wiki/w/Hitbox)
- Luanti recommends keeping boxes within [−1.45, 1.45] (i.e. not more than ~1 block outside the node) "to avoid collision issues" — [Luanti API, Nodes](https://api.luanti.org/nodes/)
- Slab method ray/AABB: per axis `t1 = (min − o)·inv_d`, `t2 = (max − o)·inv_d`, tmin = max of mins, tmax = min of maxes; hit if `tmax >= tmin` and `tmax >= 0`; zero direction components give infinities that work, but `0 · inf = NaN` can occur when the ray starts exactly on a box edge; entry distance = tmin (or tmax if tmin < 0, i.e. inside) — [Tavian Barnes, Fast branchless ray/bounding box intersections](https://tavianator.com/2011/ray_box.html)
- Minecraft's primary selection hit can take its face direction from a secondary "interaction override" shape — [Commoble gist](https://gist.github.com/Commoble/1e44951973ccc518248ccc0ee3880bf9)
- Render/occlusion shape decides culling of adjacent faces; `VoxelShapes.isSideCovered(shape, neighbor, dir)` and `adjacentSidesCoverSquare` exist for this — [Commoble gist](https://gist.github.com/Commoble/1e44951973ccc518248ccc0ee3880bf9), [Yarn VoxelShapes](https://maven.fabricmc.net/docs/yarn-1.21.7+build.1/net/minecraft/util/shape/VoxelShapes.html)
- VS per-side `sideopaque`, `sideEmitAo` and `faceCullMode` (merge = cull against same id) — [VS wiki](https://wiki.vintagestory.at/Modding:Block_Json_Properties)
- For partial blocks, inset faces should sample light inside the block; partial faces interpolate light by vertex position, clamped to [0,1] — [NeoForged enhanced AO](https://neoforged.net/news/enhanced-ao/)
- Java uses directional opacity for slabs/stairs/paths; Starlight flags "conditionally opaque" blocks needing a shape check during propagation, and most blocks skip it — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light), [Starlight](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)

### Inferences
- **Collision change is small**: in `move_aabb`, replace `solids.push(Aabb::block(cell))` by pushing each collision box of the block, translated to the cell (`cell·4096 + px·256`). `clamp_axis` already handles arbitrary integer AABBs, strict overlap and exclusive max. Determinism holds: integer-only, and the clamp takes a min so box order does not matter (already noted in the code).
- **Tall boxes**: if any shape may extend above its cell (fence/wall 24 px), the swept-cell scan must include one extra row below the swept region (a cell at y−1 can intrude into y). Restrict shapes to x,z ∈ [0,16] and y ∈ [0,24] px and add the extra row only when the registry says some block is tall (`max_shape_top > 16`), to keep the common-case cost unchanged. The "unknown cell freezes" rule then also applies to that extra row.
- **Cost bound**: cap boxes per shape (e.g. ≤ 8) at validation. Cells per player sweep are already bounded by terminal velocity; total boxes = cells × ≤ 8.
- Full cubes should keep a fast path (`shape == FULL` flag) so the existing tests and behaviour stay byte-identical.
- **Raycast**: keep the f32 DDA over cells; for a cell whose selection shape is not a full cube, run the slab test against each selection box (in block-local f32 coordinates, exact for 1/16 multiples) and only report a hit if some box is hit before the ray leaves the cell; the hit face comes from the slab axis of tmin. Server-side reach/LoS checks then use integer data from `RayHit` as today. Guard the NaN edge case from the slab article (proptest against a brute-force march, like the existing DDA proptest).
- **Placement**: `face.neighbor(hit.block)` stays correct; "place against a slab top face" may need the hit point (half-slab stacking) — defer.
- **Mesher**: derive per block a 6-bit `full_face` mask from the occlusion shape (a face is full iff the union of boxes covers that whole 16×16 side). Cull a face of block A against neighbour B iff B's opposite side is full *and* B is opaque (or same-id merge per ADR 0017). Non-full blocks are meshed box by box: each box face lying on the cell boundary is culled with the same rule; interior faces are always emitted. AO: only full, opaque cubes cast AO in v1 (VS `sideEmitAo` equivalent), so partial blocks never make AO blotches.
- **Light through shapes** (v1): per-block scalar `light_opacity` (0..15) plus "blocks sky light straight down"; ignore directional opacity (Starlight shows most blocks need no shape check). Slabs/stairs default to opacity 0 (light passes) to avoid dark leaks; add directional opacity only if art demands it.

### Gaps
- No primary source found on a shipped engine's fixed-point voxel shape collision; the integer design is reasoning from our existing code.

## B4. Data format for modders and validation

### Takeaway
Luanti (Lua tables) and Vintage Story (JSON) both expose boxes directly in block definitions, defaulting collision and selection to the visual shape and supporting per-variant rotation. Our RON block entries should gain an optional `shape` section (boxes on a 1/16 grid, with named presets like `full`, `none`, `slab_bottom`), optional overrides for `collision` and `selection`, and the movement/light scalars, all validated at content load by `game_content` with collected errors (ADR 0009 pattern).

### Cited Findings
- Luanti: `node_box = {type = "fixed", fixed = {{...},{...}}}`, `collision_box`/`selection_box` defaulting to `node_box`; `connected` boxes per neighbour direction; facedir rotation — [Luanti API, Nodes](https://api.luanti.org/nodes/), [Definition tables](https://api.luanti.org/definition-tables/)
- Vintage Story: `collisionboxes`/`selectionboxes` arrays, `collisionSelectionBoxes` shared, `...ByType` per variant, `rotateYByType`, `null` = no collision — [VS wiki](https://wiki.vintagestory.at/Modding:Block_Json_Properties)
- Vintage Story `lightHsv`, `lightAbsorption`, `climbable`, `walkspeedmultiplier`, `dragMultiplier`, `sideopaque`, `sidesolid`, `sideEmitAo`, `faceCullMode` all live in the block JSON — [VS wiki](https://wiki.vintagestory.at/Modding:Block_Json_Properties)
- Luanti soft range [−1.45, 1.45] for box coordinates — [Luanti API, Nodes](https://api.luanti.org/nodes/)

### Inferences
Proposed RON (illustrative, English, units = 1/16 block, origin at the block's min corner):

```ron
(
    name: "core:oak_slab_bottom",
    color: (150, 110, 60),
    shape: Boxes([ (0, 0, 0, 16, 8, 16) ]),   // or Full | None | Preset("slab_bottom")
    collision: Same,                            // Same | None | Boxes([...])
    selection: Same,                            // Same | Boxes([...])
    light: ( emit: 0, opacity: 0, sky_passes: true, color: None ),
    movement: ( friction: 1.0, speed: 1.0, jump: 1.0, climbable: false ),
    damage_per_second: 0,                       // server only
    rotations: [Y90, Y180, Y270],               // optional: generates rotated variant ids at load
)
```

Validation rules (collected errors, not first-fail): each box has min < max on every axis; x, z ∈ [0, 16], y ∈ [0, 24] (only collision may exceed 16 in y); ≤ 8 boxes; `emit` and `opacity` ∈ 0..=15; `liquid` excludes `solid`/non-empty collision (ADR 0017 rule extended); factors in validated ranges, converted once to Q16 integers so client and server get bit-identical tables; float literals rejected or rounded deterministically at load (the registry snapshot is what's hashed and synced, ADR 0012). Derived data (full-face masks, `is_full_cube`, max shape top) computed at load, never authored.

### Gaps
- Whether rotations should become block states (bits in the voxel) or generated ids is an architecture decision (ADR 0005/0009) not covered by sources.

## C. Recommendations: data model, algorithms, storage, split, staged plan, measurements

### Takeaway
Build shapes first (they change gameplay and the shared sim), light second (pure rendering + server rules). Shapes: integer box lists on a 1/16 grid in the registry, plugged into `move_aabb`, the raycast and the mesher, with a full-cube fast path. Light: Minecraft model (sky + block nibbles, BFS with Starlight-style decrease, Voxelize three-pass ordering), block light recomputed by the client from the 3×3×3 neighbourhood, sky light owned by the server and sent compactly, per-vertex sky/block/AO combined in the toon shader through a ramp texture with a time-of-day uniform.

### Cited Findings
- Same sources as above; key anchors: [Starlight](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md), [voxelize three-pass](https://raw.githubusercontent.com/voxelize/voxelize/master/notes/three_pass_lighting.md), [Minecraft Wiki Light](https://minecraft.wiki/w/Light), [Minecraft Wiki Hitbox](https://minecraft.wiki/w/Hitbox), [Luanti nodes](https://api.luanti.org/nodes/), [VS block JSON](https://wiki.vintagestory.at/Modding:Block_Json_Properties), [Veloren terrain mesh](https://docs.veloren.net/src/veloren_voxygen/mesh/terrain.rs.html), [NeoForged AO](https://neoforged.net/news/enhanced-ao/), [0fps AO](https://0fps.net/2013/07/03/ambient-occlusion-for-minecraft-like-worlds/)

### Inferences

**Block definition additions (registry, flat tables by `BlockId`):**
- `collision: ShapeId`, `selection: ShapeId`, `occlusion_faces: u8` (6-bit full-face mask, derived), `is_full_cube` fast path; shapes deduplicated in a shared `Vec<[Box16; ≤8]>` table.
- `light_emit: u4`, `light_opacity: u4`, `sky_passes: bool` (Luanti `sunlight_propagates`), optional emitter colour (unused by propagation in v1).
- Movement: `friction_q16`, `speed_q16`, `jump_q16`, `climbable`, later `move_resistance` for liquids; `damage_per_second` server-only.
- Split today's flags: `SOLID` → derived from non-empty collision; new per-side `support` mask (from `sidesolid`-like data, default = full faces) used by `try_edit`; `OPAQUE` keeps "culls + darkens AO", light uses `light_opacity`.

**Algorithms:**
- Collision: per-box `clamp_axis` (unchanged), extra row below when tall shapes exist, step-up 9/16 block (2304 units) as a second integer sweep.
- Selection: DDA + slab test per box.
- Meshing: face culling by neighbour full-face mask; per-box faces for partial blocks; AO only from full opaque cubes; per-vertex sky/block light averaged NeoForge-style; greedy merge only on equal AO + light.
- Light: flat arrays, `VecDeque` BFS, increase/decrease per Starlight, three ordered passes per batch of edits per Voxelize, FIFO removal.

**Storage:** light per chunk as `Uniform(sky, block) | Dense([u8; 32768])` (nibble pair per voxel), not persisted, not part of `CHUNK_FORMAT_VERSION`; sky light sent by the server in a new message field (`PROTOCOL_VERSION` + 1, ADR, golden test).

**Server/client split:**
- Shapes and movement scalars: `game_voxel` (data + pure geometry) and `game_sim` (movement); identical on both sides; registry hash already guarantees same tables.
- Block light: pure function in `game_voxel`, run by the client (rendering) and by the server only where gameplay needs it (spawning/growth, future).
- Sky light: computed by the server (owns full columns), sent per chunk; client propagates block light locally and merges.

**Staged plan:**
1. S1 shapes data: `Box16`, shape table, RON fields, validation, derived masks (game_content + game_voxel), no behaviour change (all blocks `Full`).
2. S2 collision: `move_aabb` per-box + tall-shape row + tests (slab landing, 1.5 fence, sweep through gap between boxes); then step-up in `step_player`.
3. S3 selection raycast against boxes (+ proptest vs brute force).
4. S4 mesher partial faces + full-face culling + AO rule; snapshots for human review.
5. S5 movement scalars (friction, speed, climbable); swimming later with ADR 0017 follow-up.
6. L1 light core in `game_voxel`: block light BFS + removal on a padded 3×3×3 sample; unit + proptest (light equals a from-scratch recompute after random edits).
7. L2 sky light on the server + compact transfer; ADR + protocol bump.
8. L3 per-vertex light in the mesh + toon ramp shader + time-of-day uniform; held torch as Bevy point light.
9. L4 (optional) RGB block light, measured against mono.

**Prototype measurements needed:**
- Block light BFS for one emitter place/remove (expect ~4089 sets); full 3×3×3 recompute per chunk (62³ padded) vs cached incremental — µs per chunk, divan bench.
- Sky light initial pass per generated column (32 chunks high) and worst-case shaft closing at depth 1000.
- Remesh fan-out per light edit (chunks touched) and end-to-end edit → visible latency.
- `move_aabb` cost with box shapes vs full cubes (player in a field of fences/stairs), and step-up sweep cost.
- Mesh vertex count / greedy merge ratio with and without light in the merge key.
- Bandwidth of sky light per chunk with uniform/paletted encoding + zstd, over a typical AOI.
- Memory of light storage over a loaded radius (uniform ratio in real terrain).

### Gaps
- All numbers above are to be measured; no source provides them for 32³ chunks in Rust.
- Vertical AOI policy (affects sky light transfer) undecided.
