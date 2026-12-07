# Voxel chunk meshing in Rust (state 2025-2026): binary greedy meshing + AO

Context: plan under evaluation = custom greedy mesher, 34^3 padded chunk (32^3 interior), u64 column bitmasks, 0fps per-vertex AO (4 levels), merge only identical block + AO, AO-based quad diagonal flip, 6 quad lists by face direction. Research date: 2026-12-07.

## 1. binary-greedy-meshing crate (Inspirateur): version, chunk sizes, transparency, AO, timings

### Takeaway
Latest is **0.6.4 (2026-11-13)**. Since **0.5.0 (2025-08-17)** the mesher is generic over chunk size (`Mesher<const CS: usize>`), so 32^3 (CS=32, padded 34) is usable; the practical ceiling is CS <= 62 because columns are u64. It supports transparency and (experimental, Nov 2026) LOD, but has **no ambient occlusion**, so it cannot be used as-is for the planned AO-aware merge.

### Cited Findings
- Version history: 0.1.0 (2024-08-01) ... 0.3.6 (2024-10-18), 0.4.0 (2025-05-25), 0.5.0 (2025-08-17), 0.5.2 (2026-01-07), 0.6.0 (2026-11-05), 0.6.4 (2026-11-13) — [crates.io versions API](https://crates.io/api/v1/crates/binary-greedy-meshing/versions)
- Chunk size generic added by contributor Aceeri: commits "Chunk size generic" (2025-08-15), merged PR #18 "adjustable-chunk-size" (2025-08-17); transparency via opacity/transparency masks added 2025-05-25, fix "transparent faces next to opaque faces" 2025-08-10; "updated bevy + added experimental LOD support" 2026-11-05; "LOD meshing is 40% faster" 2026-11-13 — [GitHub commits](https://github.com/Inspirateur/binary-greedy-meshing/commits/main)
- docs.rs 0.6.4: `pub struct Mesher<const CS: usize> { pub quads: [Vec<Quad>; 6], .. }` with associated consts `CS_2, CS_3, CS_P, CS_P2, CS_P3, P_MASK`; methods `new`, `clear` (reuse buffers, call between meshes), `fast_mesh(&mut self, voxels: &[u16], opaque_mask: &[u64], trans_mask: &[u64])` (~4x faster, but chunk must maintain two masks), `mesh(&mut self, voxels: &[u16], transparents: &BTreeSet<u16>)`, `mesh_lod(.., lod)`; free fns `compute_opaque_mask`, `compute_transparent_mask`, `indices`, `pad_linearize`, `pad_de_linearize` (ZXY order) — [docs.rs Mesher](https://docs.rs/binary-greedy-meshing/latest/binary_greedy_meshing/struct.Mesher.html), [docs.rs crate root](https://docs.rs/binary-greedy-meshing/latest/binary_greedy_meshing/)
- Source: `CS_P = CS + 2`; `P_MASK = !(1 << (CS_P - 1) | 1)` (clears the 2 padding bits of a column); no explicit assert on CS; tests use CS=62 — [src/lib.rs](https://raw.githubusercontent.com/Inspirateur/binary-greedy-meshing/main/src/lib.rs)
- Transparency rule (slow path): face emitted if `v2 == 0 || (v1 != v2 && transparents.contains(&v2))` — i.e. neighbor is air, or neighbor is transparent of a different type; same-type transparent faces are culled; transparent next to opaque is hidden. Greedy merge condition: mask bit set AND same voxel type (`v_type == voxels[..]`). No AO computed anywhere — [src/lib.rs](https://raw.githubusercontent.com/Inspirateur/binary-greedy-meshing/main/src/lib.rs)
- Output quad = packed u64: bits 0-17 x,y,z (6 bits each), 18-23 width, 24-29 height, bits 32+ voxel type; 6 Vecs ordered Up, Down, Right, Left, Front, Back; README suggests instancing or converting to vertices+indices (links Riverbed code) — [GitHub README](https://github.com/Inspirateur/binary-greedy-meshing)
- **Conflict**: the GitHub README still says chunks are 62^3 padded to 64^3 and "this crate doesn't support other sizes" — this is stale relative to the generic `Mesher<CS>` in the code/docs since 0.5.0 — [README](https://github.com/Inspirateur/binary-greedy-meshing) vs [docs.rs](https://docs.rs/binary-greedy-meshing/latest/binary_greedy_meshing/struct.Mesher.html)
- Timings (README, Ryzen 5 5500, 62^3 chunk): `fast_mesh` ~100 µs (opaque only or opaque+transparent), `mesh` ~700 µs, `mesh_lod` ~800 µs; claims ~30x faster than block-mesh-rs (~3 ms/chunk); fuller/flatter geometry meshes faster — [GitHub README](https://github.com/Inspirateur/binary-greedy-meshing). An older README (0.3.x) reported ~600 µs with transparency on an older Xeon — [0.3.6 README mirror](https://rust-digger.code-maven.com/src/binary-greedy-meshing-0.3.6/README.md)

### Inferences
- A 32^3 chunk is ~1/7.4 the voxels of 62^3, so expect very roughly 15-30 µs for `fast_mesh` per 32^3 chunk on a modern desktop (extrapolation, not measured).
- The crate's u64 packed quad format matches the planned "6 quad lists by face", but the planned per-quad AO would need extra bits (4 corners x 2 bits = 8 bits) — bits 30-31 are free and bits 32+ hold type, so a fork or custom code is required.
- Adopting the crate means accepting a `u16` voxel array in padded ZXY layout and a `BTreeSet` or maintained masks; a custom mesher avoids that coupling. Using it as a reference implementation/benchmark baseline is low-cost.

### Gaps
- No official benchmark for CS=32 found; no AO roadmap found.
- Whether `fast_mesh` correctness has been tested for CS != 62 in CI is unknown (tests seen use 62).

## 2. The original technique (cgerikj C++, TanTanDev, Davis Morley) and the 32^3 adaptation

### Takeaway
Binary greedy meshing = (1) occupancy bitmask per column, (2) face culling 64 voxels at a time via `col & !(col >> 1)` style shifts, (3) greedy merge on per-slice 2D bit planes using trailing-zero scans. 62 = 64 - 2 padding so a padded column fits one u64. For 32^3, the padded column is 34 bits, which does not fit u32, so **TanTanDev's demo uses exactly the planned layout: u64 axis columns `[[[u64; 34]; 34]; 3]` + u32 greedy planes for the 32 interior rows, keyed by block type + AO**.

### Cited Findings
- cgerikj v2 (master): build binary opaque mask; cull faces 64 at a time with bitwise ops into 6 face masks; greedily merge checking voxel type; supports chunks up to 64x64x64 including neighbors; 62x62 face masks. Quad = 8 bytes (6-bit x,y,z,w,h; 8 bits voxel type), rendered with **vertex pulling**. Typical 50-200 µs per chunk; screenshot chunks average 74 µs single-threaded / 108 µs in thread pool on Ryzen 3800X. **v1.0.0 branch had baked AO; v2 (several times faster, with contributions from Ethan Gore and Finding Fortune) dropped it** — [cgerikj/binary-greedy-meshing](https://github.com/cgerikj/binary-greedy-meshing)
- TanTanDev `binary_greedy_mesher_demo` (Bevy, criterion benches for culled vs binary greedy): credits a Handmade Seattle 2022 talk and cgerikj's repo — [README](https://github.com/TanTanDev/binary_greedy_mesher_demo)
- TanTanDev code: axis columns `[[[u64; 34]; 34]; 3]`; greedy planes `[u32; 32]`; AO via 8 neighbor bits around the face (`ao_index |= 1 << ao_i` for solid neighbors); merge key `block_hash = ao_index | (block_type << 9)` in `HashMap<block_hash, HashMap<y, [u32; 32]>>`, comment "we can only greedy mesh same block types + same ambient occlusion"; per-corner AO = sum of 3 bits (0-3); vertices packed in `u32` via `make_vertex_u32(pos, ao, normal, block_type)`; quad vertex order flipped for anisotropy based on AO — [greedy_mesher_optimized.rs](https://raw.githubusercontent.com/TanTanDev/binary_greedy_mesher_demo/main/src/greedy_mesher_optimized.rs)
- A Rust gist for 32^3 notes the column "needs 34 bits since neighbouring chunk blocks adjacent to this chunk are also needed", stores u64 cells with bits shifted by one for the neighbor bit — [VictorKoenders gist](https://gist.github.com/VictorKoenders/07b7e5fb62ed23361838495c737940a1) (via search snippet, not fully read)

### Inferences
- The planned design (34^3 padded, u64 columns, identical block+AO merge, AO flip) is essentially TanTanDev's design, which is validated in practice. Improvement over TanTan: avoid `HashMap` keyed by AO (allocation + hashing in the hot path); use per-slice arrays or a small sorted Vec keyed by (block, ao) instead. Note game_sim determinism rules don't apply to the client mesher, but a HashMap there costs perf.
- The 8-neighbor AO byte (TanTan, also block-mesh-bgm's `FaceAoSampler`) is a compact merge key: two faces with the same 8-bit neighbor pattern have identical 4-corner AO.

### Gaps
- Davis Morley's talk content ("Greedy Meshing Voxels Fast", Handmade Seattle 2022) was not fetched; attribution of TanTan's "Handmade Seattle 2022 talk" to Morley is from memory, unverified here.
- TanTan's exact `make_vertex_u32` bit layout not retrieved (in utils.rs).

## 3. block-mesh-rs (bonsairobo) status and the block-mesh-bgm successor

### Takeaway
`block-mesh` is effectively unmaintained: last release **0.2.0 on 2022-04-17**. A drop-in binary-greedy replacement, **block-mesh-bgm 0.2.5 (2026-11-13)**, offers ~8-13x faster greedy meshing and an **AO-safe merge mode**, with Bevy 0.20 examples. It is the most relevant existing Rust crate for "binary greedy + AO".

### Cited Findings
- block-mesh: versions 0.1.0 (2022-01-13), 0.2.0 (2022-04-17), ~169k downloads of 0.2.0 — [crates.io API](https://crates.io/api/v1/crates/block-mesh). Repo not archived, 5 open issues / 4 open PRs; README: `visible_block_faces` ~40M quads/s on one 2.5 GHz i7 core; `greedy_quads` ~1/3 the quads at ~3x runtime; example uses 16^3 chunk in 18^3 padded array; voxels via `Voxel::get_visibility()` -> `VoxelVisibility` and `MergeVoxel` — [GitHub](https://github.com/bonsairobo/block-mesh-rs)
- block-mesh-bgm (author nathanaelneveux): 0.2.4 (2026-08-27), 0.2.5 (2026-11-13); depends on block-mesh ^0.2 and ndshape ^0.3; `binary_greedy_quads` replaces `greedy_quads`, `binary_visible_block_faces` replaces `visible_block_faces`; queries tile beyond 62 interior voxels per axis (quads stop at tile seams) — [docs.rs](https://docs.rs/crate/block-mesh-bgm/latest)
- AO-safe merging: "A merged quad shades only its four corners, so merging across a change in corner darkness smears the AO"; it does not bake AO during meshing but uses the opaque occupancy of the plane just outside each face (already bitmasks) to derive merge constraints with shifts/masks row by row, so "every opaque quad comes out with uniform AO"; AO is then sampled once per quad at `quad.minimum` with `FaceAoSampler` (8 neighbor tests packed in a byte -> table lookup -> 4 values 0..3). Only opaque voxels occlude. Translucent faces follow ordinary greedy rules. Bevy 0.20 examples (needs Rust >= 1.97.1), incl. `ambient_occlusion` and a `bevy_voxel_world` custom meshing demo — [GitHub README](https://github.com/nathanaelneveux/block_mesh_bgm)
- Benchmarks (Apple M4, Criterion medians, reused buffers, meshing only): dense sphere one 34^3 chunk: greedy_quads 250 µs / binary greedy 21 µs / AO-safe 24 µs; smooth hills 4 chunks: 887 / 70 / 92 µs (visible faces 145 µs); layered caves 8 chunks: 3.77 ms / 304 µs / 216 µs (visible faces 646 µs); large model 130x66x98: 9.39 ms / 1.03 ms / 1.03 ms — [docs.rs latest](https://docs.rs/crate/block-mesh-bgm/latest), [GitHub](https://github.com/nathanaelneveux/block_mesh_bgm)

### Inferences
- "Uniform AO per quad" appears stricter than 0fps's "identical AO pattern" (README wording is ambiguous; flag). In caves AO-safe was *faster* than plain binary greedy (less merging work, fewer long runs), in hills ~31% slower.
- Using block-mesh-bgm would add block-mesh + ndshape deps and their trait model; for a Bevy-free `game_voxel` crate with its own palette storage, writing a custom mesher modelled on it is reasonable; the crate is a good correctness/perf oracle in tests/benches.

### Gaps
- Exact AO-safe rule (identical 4-corner pattern vs all corners equal) not confirmed from source.

## 4. Benchmarks: time per chunk (typical, full, checkerboard; with/without greedy)

### Takeaway
Binary greedy meshing of a 32^3-class chunk costs **~20-75 µs** single-threaded on current desktop CPUs, roughly equal to or faster than naive culled-face meshing and **~8-13x faster than classic greedy** (block-mesh `greedy_quads` ~250-750 µs). Checkerboard is not catastrophic for binary greedy (~68 µs) but produces the most quads.

### Cited Findings
- block-mesh-bgm 0.2.0 core cases (unspecified hardware, "on my machine"): visible_block_faces / greedy_quads / binary_greedy_quads — dense-sphere 40.3 / 252 / 33.3 µs; layered-caves 69.5 / 743 / 73.9 µs; **checkerboard 74.2 / 656 / 67.5 µs**; translucent-mix 81.5 / 831 / 119.8 µs; layered-caves-2x2x2 612 µs / 4.13 ms / 559 µs. AO-safe: dense-sphere-ao 40.6 / 33.7 / 44.4 µs (visible / binary / AO-safe); ao-boundary-stress 18.4 / 19.3 / 29.5 µs — [docs.rs block-mesh-bgm 0.2.0](https://docs.rs/crate/block-mesh-bgm/0.2.0)
- cgerikj v2: 50-200 µs per 64^3 chunk, avg 74 µs (Ryzen 3800X) — [cgerikj](https://github.com/cgerikj/binary-greedy-meshing)
- Inspirateur crate: ~100 µs fast_mesh per 62^3 on Ryzen 5 5500 — [README](https://github.com/Inspirateur/binary-greedy-meshing)
- A fork README lists a "3d checkerboard" scene at 36.8 ms and ~4.29M vertices, with no mesher/hardware stated — treat as unreliable/different scope — [remorses fork](https://github.com/remorses/binary-greedy-meshing)

### Inferences
- Budget: at ~50 µs/chunk, one core meshes ~20 chunks per ms; meshing is unlikely to be the bottleneck vs upload/GPU, provided it runs on async tasks (invariant 8 spirit).
- Worst case for output size: checkerboard 32^3 = 16384 solid voxels x 6 faces = ~98k quads (no merge possible); the vertex buffer size, not mesh time, is the risk. Bound per-chunk buffers accordingly.

### Gaps
- No published numbers specifically for a 32^3 chunk with 0fps AO + identical-AO merge; must benchmark locally (divan/criterion) with terrain, full, empty, checkerboard fixtures.

## 5. AO interaction with greedy merging; quad flip rule; alternatives

### Takeaway
Standard: 0fps per-vertex AO (`side1 && side2 ? 0 : 3 - (side1+side2+corner)`), merge only faces with identical AO on all 4 vertices, flip diagonal when `a00 + a11 > a01 + a10`. Alternatives that let merging ignore AO: Veloren's per-face light/AO texture atlas, or AO computed in the shader from occupancy data.

### Cited Findings
- 0fps: per-vertex AO from 2 sides + 1 corner, 0 if both sides solid else `3 - (side1+side2+corner)`, 4 levels; anisotropy fix: if `a00 + a11 > a01 + a10` emit flipped quad (article's listing has a typo, a01 appears twice); greedy: "merge facets which have the same ambient occlusion value across each of their vertices" — [0fps 2013](https://0fps.net/2013/07/03/ambient-occlusion-for-minecraft-like-worlds/)
- TanTan: merge key = 8-bit neighbor pattern + block type; AO flip applied per quad — [TanTan source](https://raw.githubusercontent.com/TanTanDev/binary_greedy_mesher_demo/main/src/greedy_mesher_optimized.rs)
- block-mesh-bgm: constraint-based "AO-safe" merging using bitmasks of the outer plane; sample AO once per quad after meshing — [GitHub](https://github.com/nathanaelneveux/block_mesh_bgm)
- Veloren: greedy merge compares only orientation + meta (`M: PartialEq`, e.g. water exposure), **not** light/AO; each merged rectangle gets atlas space, texels average light/glow/AO from 4 neighbors (light 0..31, AO thresholded at 0.7 to a bool); coloring deferred via `SuspendedMesh` -> `ColLightsInfo` — [voxygen/src/mesh/greedy.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/mesh/greedy.rs)
- cgerikj dropped baked AO in v2 for speed (v1.0.0 has it) — [cgerikj](https://github.com/cgerikj/binary-greedy-meshing)

### Inferences
- Identical-AO merging reduces merge ratio mainly near walls/edges; on open flat terrain AO is uniform (all 3) so large quads survive.
- The flip rule must be applied per merged quad using its 4 corner values; since merged faces share the same AO pattern, corner values are those of the corner faces, consistent.
- Shader/occupancy-texture AO (e.g. uploading a 34^3 bit volume per chunk and sampling in fragment shader) is not documented by any 2025-2026 Rust source found; it would add per-chunk GPU resources — keep vertex AO for v1 and consider later. For a toon style, 4-level vertex AO fits well.
- AO at chunk borders requires the padding ring to hold real neighbor data (diagonal neighbors too: edges/corners of the 34^3 shell), otherwise seams.

### Gaps
- "AO via vertex pulling" schemes: no concrete Rust source found.

## 6. Transparency / multiple materials (water, glass, leaves)

### Takeaway
Common practice: separate opaque and transparent masks/passes; cull a transparent face against opaque neighbors and same-type transparent neighbors, but emit it against air or a different transparent type; distinguish cutout (leaves, alpha test, can go in opaque pass) from blended (water/glass, sorted/transparent pass).

### Cited Findings
- Inspirateur rule: transparent face visible iff neighbor is air or a *different* transparent type; hidden next to opaque; opaque face visible where neighbor not opaque — [src/lib.rs](https://raw.githubusercontent.com/Inspirateur/binary-greedy-meshing/main/src/lib.rs)
- block-mesh-bgm: translucent faces follow ordinary greedy rules; only opaque voxels occlude for AO; translucent-mix is the case where little merges and `visible_block_faces` wins — [GitHub](https://github.com/nathanaelneveux/block_mesh_bgm)
- bevy_voxel_world: translucency modes cutout (leaves), blended (glass, water), multiplied (stained glass), with global settings (mips, alpha-to-coverage, blend order, shadows); translucent materials can participate in AO per `Translucency` — [bevy_voxel_world](https://github.com/splashdust/bevy_voxel_world)
- Veloren: meta `M` in merge criteria used for splits like water exposure — [greedy.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/mesh/greedy.rs)

### Inferences
- For the MMO: emit quads into separate output buckets (opaque, cutout, blended) x 6 directions; for blended, do not merge across water surface vs glass; leaves as cutout should NOT occlude AO (or occlude partially) to avoid dark foliage — design choice.
- Treat faces between opaque and transparent: emit the opaque face (visible through glass), cull the transparent face.

### Gaps
- No Bevy 0.20-specific guidance found on sorting per-chunk transparent meshes.

## 7. Output vertex formats and what is practical in Bevy/wgpu

### Takeaway
Two families: (a) packed per-vertex u32 in a regular indexed mesh (TanTan: pos + AO + normal + block in one u32), easiest with Bevy's `Mesh` + custom vertex attribute; (b) one packed u64 per quad with vertex pulling/instancing (cgerikj, Inspirateur), smallest memory but needs a custom render pipeline in Bevy.

### Cited Findings
- cgerikj: 8-byte quad, vertex pulling in shader — [cgerikj](https://github.com/cgerikj/binary-greedy-meshing)
- Inspirateur: u64 quad (6-bit xyz, 6-bit w/h, type in high 32 bits), recommends instancing or converting to vertices/indices; provides `indices(n)` helper (4 vertices per quad, 6 indices) — [README](https://github.com/Inspirateur/binary-greedy-meshing), [lib.rs](https://raw.githubusercontent.com/Inspirateur/binary-greedy-meshing/main/src/lib.rs)
- TanTan: `make_vertex_u32(position, ao, normal_index, block_type)` -> `Vec<u32>` per-vertex — [source](https://raw.githubusercontent.com/TanTanDev/binary_greedy_mesher_demo/main/src/greedy_mesher_optimized.rs)
- superdump `bevy-vertex-pulling`: draws many quads/cuboids by reading per-instance data from a storage buffer or instance-rate vertex buffer and deriving vertex positions from the index — [bevy-vertex-pulling](https://www.github.com/superdump/bevy-vertex-pulling); Bevy official example binds a read-only storage buffer via `AsBindGroup` in a custom material — [Bevy storage buffer example](https://bevyengine.org/examples-webgpu/shaders/storage-buffer)

### Inferences
- Bit budget for a packed u32 vertex on 32^3: position needs 0..32 inclusive per axis = 6 bits x 3 = 18; normal 3 bits; AO 2 bits = 23 bits, leaving 9 bits for block/palette index (512 types) — tight; a second u32 (or u64 vertex) gives room for block id 16 bits + UVs. Per-quad u64 with 4x2-bit AO also fits (18 pos + 12 size + 3 normal + 8 AO = 41 bits, 23 left for block).
- Since the mesher lives in a Bevy-free crate, outputting a neutral `Vec<PackedQuad>` per direction (as planned) keeps both render options open; the client converts to a Bevy `Mesh` (custom u32 attribute + toon `ExtendedMaterial`) first, and vertex pulling can come later if memory/draw-call profiling demands it. Bevy's custom pipeline for vertex pulling conflicts with "single bindless material" batching unless done carefully.

### Gaps
- Not verified: exact Bevy 0.20 API for custom `MeshVertexAttribute` with `VertexFormat::Uint32` used with `ExtendedMaterial<StandardMaterial, _>` (prepass/shadow compatibility). Needs a spike.

## 8. Other notable Rust voxel projects and their meshers

### Takeaway
The ecosystem converged on binary greedy meshing (Inspirateur crate, block-mesh-bgm, TanTan) for new projects in 2024-2026; Veloren keeps a classic greedy mesher with texture-atlas lighting; bevy_voxel_world uses its own built-in mesher with a pluggable meshing delegate.

### Cited Findings
- bevy_voxel_world: built-in `generate_chunk_mesh` (no longer on block-mesh), 32^3 level-0 chunks (`32 << L` for LOD level L), `chunk_meshing_delegate` hook for custom meshing; compatibility table maps Bevy 0.20 -> ^0.18.0 while an AI disclosure mentions 0.19.0 (inconsistent) — [GitHub splashdust/bevy_voxel_world](https://github.com/splashdust/bevy_voxel_world); a search result also lists a `dtaralla/bevy_voxel_world` repo (fork or transfer, unverified) — [dtaralla](https://github.com/dtaralla/bevy_voxel_world)
- Veloren: greedy meshing with per-face light/AO baked into an atlas — [greedy.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/mesh/greedy.rs)
- Riverbed (Inspirateur's game) uses binary-greedy-meshing and converts quads to vertices — [README links](https://github.com/Inspirateur/binary-greedy-meshing)
- block-mesh-bgm ships a demo integrating with bevy_voxel_world as a custom mesher — [GitHub](https://github.com/nathanaelneveux/block_mesh_bgm)

### Inferences
- 32^3 is the de-facto chunk size in the Bevy voxel ecosystem (bevy_voxel_world, TanTan), confirming the plan.

### Gaps
- vx_bevy, "Voxel Planet"-style and Hytale-like hobby engines: not researched within the tool budget; no data.
- r/VoxelGameDev / r/rust threads: search returned none.
