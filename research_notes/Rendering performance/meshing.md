# Chunk meshing: greedy merging, per-face attributes and compact vertex formats

Research date: 2026-12-09. Scope: CPU chunk meshing techniques and GPU vertex formats for our 32³ paletted chunks (34³ padded sample), meshed in `AsyncComputeTaskPool` tasks, drawn with `ExtendedMaterial<StandardMaterial, TerrainExtension>` (Bevy 0.20.1).
Nothing was compiled, run or benchmarked for this note (shared CPU): every timing below is a published number or an explicitly marked estimate.

This note extends `research_notes/Bonnes pratiques crate voxel Rust/meshing.md` (2026-12-07), which already covers the binary greedy algorithm, the crates' APIs and transparency rules. It does not repeat them; it focuses on what our **appearance attributes** (texture layer, flags, tint, 0fps AO, diagonal flip, random 90° UV rotation) do to merging, on vertex formats in Bevy 0.20, and on how to test a greedy mesher against `mesh_naive`.

Our code as read: `crates/game_voxel/src/mesher.rs` (`mesh_naive`), `crates/game_voxel/src/appearance.rs`, `crates/game_client/src/terrain/{meshing,chunks,material}.rs`, `terrain.wesl`, ADR 0022 (stage E = greedy meshing and mesh compression), ADR 0019 (biome tint), `reports/Debug tooling.md` (first finding).

---

## 0. Recommendation in one screen

1. **Write our own binary greedy mesher in `game_voxel`** (u64 opacity columns over the 34³ sample, face masks by shifts, greedy merge per slice), keeping `mesh_naive` as the reference oracle. No existing crate handles our attribute set (per-face layer + flags + tint + 0fps AO + random rotation): see section 4.
2. **Merge key = (face texture layer, flags, tint, 4-corner AO pattern)**. The AO rule is exact, not an approximation: section 2.2 proves that merging only identical 4-corner patterns gives the same interpolated AO as the naive mesh, and that the diagonal flip never matters on a merged quad. This is the same class split block-mesh-bgm uses (unit-only, row-only, column-only, free).
3. **Move the random quarter turn from the mesher to the fragment shader** before (or with) greedy meshing. With the turn in the merge key, grass tops, stone tops and every dirt/sand/gravel face match a neighbour with probability 1/4, so greedy meshing would gain almost nothing on the most common surfaces (section 2.3). The shader can recompute `random_quarter_turns` bit-exactly (WGSL u32 arithmetic wraps modulo 2³²) and must sample with `textureSampleGrad` and rotated gradients to avoid mip seams. It works with the **current vertex layout** if `UV_0` becomes chunk-local projected coordinates.
4. **Then measure a packed vertex** (2 × u32 per vertex, 8 B, versus 56 B today) with a custom vertex shader and prepass shader. Bevy 0.20 supports `VertexFormat::Uint32x2` attributes and `MaterialExtension::{vertex_shader, prepass_vertex_shader, specialize}`. Bevy's built-in mesh compression (24 B/vertex, no shader change) is a cheaper intermediate step, with a crack risk between chunks to check.
5. **Tests**: prove equivalence by expanding every greedy quad into unit face cells and comparing the cell set and per-cell attributes with `mesh_naive` (proptest + fixtures). Bench with divan (already in `[workspace.dependencies]`): µs/chunk, quads, vertices, bytes/chunk, on empty/full/checkerboard/terrain/caves fixtures.
6. Two main-thread costs found while reading the client (section 6), independent of greedy meshing: `to_bevy_mesh` runs 3 `powf` per vertex on the main thread for up to 8 chunks a frame, and `remesh_now` samples 34³ blocks through `VoxelWorld::block` (the pattern the Debug tooling report measured at up to ~190 ms/frame in dev) for up to 7 chunks per edit.

---

## 1. Algorithms and published numbers

### 1.1 Culled, classic greedy, binary greedy

- **Culled ("visible faces")**: one quad per face whose neighbour does not hide it; our `mesh_naive`. Linear in volume, quad count proportional to surface.
- **Classic greedy (Lysenko, 0fps 2012)**: sweep each axis into 2D slices of face masks, repeatedly take the lexicographically smallest unvisited face and grow a rectangle (first along u, then rows along v while the whole row matches). Proven at most 8× the optimal quad count. Multiple block types: store an integer per mask cell and merge only equal values, with one bit for orientation. [0fps part 1](https://0fps.net/2012/06/30/meshing-in-a-minecraft-game/), [0fps part 2](https://0fps.net/2012/07/07/meshing-minecraft-part-2/).
  - Quad counts from the article: solid 8×8×8 cube: 3072 (naive, all faces) / 384 (culled) / 6 (greedy); sphere 4770 → 2100; noise 2198 → 1670 (naive vs greedy, figure captions). Gains shrink as curvature and the number of components grow.
  - No timing in the article ("asymptotically the same amount of time", "a bit more expensive" in practice).
- **Binary greedy (cgerikj)**: (1) occupancy bitmask per column (64 bits incl. 2 padding bits, so 62³ interior), (2) face masks 64 voxels at a time with `col & !(col >> 1)`-style shifts, (3) greedy merge on 2D bit planes with trailing-zero scans, checking voxel type. v2 is several times faster than v1 and **dropped baked AO** (v1 had it). Output is 8 bytes per quad (6-bit x, y, z, w, h + 8-bit type), drawn with vertex pulling. [cgerikj/binary-greedy-meshing](https://github.com/cgerikj/binary-greedy-meshing) (MIT).
- **Our 32³ case**: the padded column is 34 bits, so u64 columns `[[u64; 34]; 34]` per axis and u32 face planes for the 32 interior rows, exactly TanTanDev's Bevy demo layout (previous note, section 2).

### 1.2 Numbers (single thread, meshing only)

| Source | Chunk | Culled | Classic greedy | Binary greedy | Binary greedy + AO-safe | Hardware |
|---|---|---|---|---|---|---|
| block-mesh-bgm README (Criterion medians) | dense sphere, one 34³ | 40 µs | 264 µs | 21 µs | 25 µs | Apple M4 |
| same | layered caves, one 34³ | 74 µs | 741 µs | 61 µs | 54 µs | Apple M4 |
| same | translucent mix, one 34³ | 78 µs | 837 µs | 112 µs | 98 µs | Apple M4 |
| same | smooth hills, four 34³ | 145 µs | 931 µs | 72 µs | 95 µs | Apple M4 |
| cgerikj v2 | 64³ padded | — | — | avg 74 µs (108 µs in a thread pool), 50–200 µs typical | no AO | Ryzen 3800X |
| cgerikj v1 (via mgerhardy fork README) | 64³, AO + light baked, 1 u32/vertex | — | — | 3D hills 1.139 ms (46,798 vertices); sphere 1.108 ms; white noise 33.3 ms (2.14 M vertices); 3D checkerboard 36.8 ms (4.29 M vertices) | — | Ryzen 3800X |
| Inspirateur `binary-greedy-meshing` 0.6.4 README | 62³ | — | — | `fast_mesh` ~100 µs, `mesh` ~700 µs | no AO | Ryzen 5 5500 |
| block-mesh 0.2 README | spherical data | ~40 M quads/s | 1/3 of the quads, ~3× the time | — | — | 2.5 GHz i7 |

Sources: [block_mesh_bgm README](https://github.com/nathanaelneveux/block_mesh_bgm), [cgerikj](https://github.com/cgerikj/binary-greedy-meshing), [mgerhardy fork](https://github.com/mgerhardy/binary-greedy-meshing) (the fork README describes the AO-capable v1 design; which changes the fork adds is not stated), [Inspirateur](https://github.com/Inspirateur/binary-greedy-meshing), [block-mesh-rs README](https://github.com/bonsairobo/block-mesh-rs).

Takeaways:
- A binary greedy mesher with AO-safe merging meshes a 34³ chunk in **~25–100 µs** on a current desktop core, faster than a culled mesher. AO-safe merging costs at most ~30 % over plain binary greedy, and is sometimes faster (caves).
- The v1 numbers (~1.1 ms for a 64³ chunk with baked AO) show what a **non-bitwise AO bake** costs: compute AO per merged quad (4 lookups per corner), never per voxel in the merge loop.
- Worst-case output, not time, is the risk: a 3D checkerboard cannot merge; for 32³ that is 16,384 solid cells × 6 faces = 98,304 quads (393,216 vertices). At today's 248 B/quad (section 3) that is **~24 MB for one chunk**. Index type must be u32 for it (or the mesh split), and a per-chunk vertex budget is worth having.
- Our `mesh_naive` has not been benchmarked. From reading it (closures, 1 + 8 opacity lookups per face through `registry.is`, seven `Vec` pushes per vertex), expect it to be several times slower than block-mesh's `visible_block_faces` (estimate, to be replaced by a divan number).

---

## 2. Our attributes versus merging

Per-face data today (ADR 0022): `FaceTexture { layer: u16, flags: FaceFlags(u8) }` per face, `tint: [u8; 3]` per block (applied when `TINTED`), 0fps AO per vertex (0..3), diagonal flipped by AO, UVs turned by `random_quarter_turns(BlockPos)` on faces listed in `random_rotation`.

### 2.1 Merge key

Two adjacent coplanar visible faces of the same direction may merge if and only if everything the fragment sees is equal, cell by cell:
- **layer and flags**: constant per face direction for a given block, so equal block appearance ⇒ equal; different blocks sharing a texture could merge too (key on appearance, not `BlockId`). Note: `ChunkMesh.blocks` exists per vertex only to look up the tint in `to_bevy_mesh`; a greedy output should carry the resolved appearance instead.
- **tint**: per block today, so in the key for free. Biome tint (ADR 0019 option V, per vertex) would split merges in blend bands; ADR 0019 already names option S (per-column tint plane in a `ShaderBuffer`, indexed through `MeshTag`) as the fallback that takes tint out of the key (`research_notes/Teinte des biomes voxel/tinting_engineering.md`).
- **AO**: see 2.2.
- **random quarter turns**: see 2.3.
- **Tiling UVs**: with a texture array and a `Repeat` sampler, a merged quad simply runs its UVs `0..w × 0..h`. 0fps on atlases: "all of this is moot if you are using a system that supports texture arrays anyway, since those completely remove all of the additional fragment shader costs associated with greedy meshing." [0fps, texture atlases](https://0fps.net/2013/07/09/texture-atlases-wrapping-and-mip-mapping/). ADR 0022 chose the array for this reason.

### 2.2 AO: "identical 4-corner pattern" is exact, and the diagonal flip never matters on a merged quad

0fps: "merge facets which have the same ambient occlusion value across each of their vertices", and flip the quad when `a00 + a11 > a01 + a10` ([0fps AO](https://0fps.net/2013/07/03/ambient-occlusion-for-minecraft-like-worlds/)). That rule is often described as an approximation; for our mesher it is exact. Derivation (from `vertex_ao` in `mesher.rs`):

1. **AO is a function of the lattice vertex, not of the face.** Take two coplanar visible faces A and B sharing an edge, and a vertex on that edge. In the layer in front of the faces, the vertex touches four cells: A's front cell `Af`, B's front cell `Bf`, and two others, C (beside `Af`) and D (beside `Bf`). For face A the sides are `Bf` and C and the corner is D; for face B the sides are `Af` and D and the corner is C. Both front cells are not opaque (the faces are visible, and only `OPAQUE` cells count for AO), so both faces compute `3 - C - D`. Coplanar visible faces therefore agree on every shared vertex.
2. **Identical patterns force constancy along the merge direction.** If A (corners a0..a3) and B are neighbours along u with the same pattern, B's left corners are A's right corners, so `a0 = a1` and `a3 = a2`: AO is constant along u. A rectangle that also spans v needs constancy along v, so a w > 1 and h > 1 quad always has **uniform** AO. Non-uniform AO only survives in **1-wide strips** along the direction in which it is constant.
3. **Interpolation is then identical.** On a strip with corners `(a, a, d, d)` both triangles interpolate the same linear ramp, for any diagonal, and for each unit cell the result equals what the naive quad of that cell shows. On a uniform quad there is nothing to interpolate.
4. **The diagonal flip only matters on unit quads.** With corners `(a, a, d, d)`, `aos[0] + aos[2] = aos[1] + aos[3] = a + d`, so `mesh_naive`'s test picks a diagonal that changes nothing. A greedy mesher can keep the same rule unchanged, and a test can assert the equality on every merged quad.

block-mesh-bgm implements the same idea with bit masks instead of a per-cell AO signature: it classifies each visible opaque cell from the opaque occupancy of the exterior plane as "unit-only", "row-only", "column-only (width 1)" or free, and runs the full greedy kernel only on free cells; "Every opaque quad comes out with uniform AO" for 2D merges ([README](https://github.com/nathanaelneveux/block_mesh_bgm), [src/ao.rs](https://raw.githubusercontent.com/nathanaelneveux/block_mesh_bgm/main/src/ao.rs)). That classification is a fast way to build our merge key: it is derived from the same `u64` opacity columns the face culling uses.

Cost of the AO constraint: merging stops at every AO boundary (wall bases, cliff edges, under overhangs). On open flat ground AO is uniformly 3 and big quads survive. I found no trustworthy published "quads with versus without AO merge" figure for terrain (one PR cited by a search engine returned 404): measure it in our bench.

Alternatives that take AO out of the key (not recommended now, listed for completeness):
- **Per-vertex 4-corner AO + bilinear interpolation in the fragment shader** (Exile, 2018): each vertex stores the 0..3 AO of all four corners of its face (8 bits) and the fragment shader interpolates bilinearly, so no diagonal anisotropy at all. Still per-quad data, so it does not by itself allow merging across AO changes. [Exile: voxel rendering pipeline](https://thenumb.at/Voxel-Meshing-in-Exile/).
- **Lighting/AO atlas per chunk** (Veloren): greedy merge ignores light and AO, each merged rectangle gets atlas space whose texels hold light/glow/AO; vertex is 8 bytes (`pos_norm: u32`, `atlas_pos: u32`). Needs a per-chunk texture and its upload. [Veloren `terrain.rs` vertex](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/render/pipelines/terrain.rs), [greedy.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/mesh/greedy.rs).
- **Volumetric AO** (Teardown): ray-marched box proxies over 8-bit volume textures, AO from a coarse 1-bit volume of the whole play area with "cosine-weighted sampling in a hemisphere around each point, with 2 samples per pixel". A different renderer, not a meshing technique. [Acko, Teardown frame teardown](https://acko.net/blog/teardown-frame-teardown/).
- **"Aggressive" merge across AO** (Minecraft "Greedy Meshing" Fabric mod option): fewer quads, "slightly coarser lighting". Contradicts "same visible surface". [mod page (skinmc mirror of Modrinth)](https://skinmc.net/project/greedy-meshing-mod), [Modrinth](https://modrinth.com/mod/greedy-meshing-mod).

### 2.3 Random rotation kills merging unless it moves to the shader

Core pack today (`content/core/assets/blocks/*.ron`): dirt, sand and gravel rotate on all six faces; grass, stone, cobblestone, bedrock and the four ores rotate on `up` and `down`. Grass tops and stone are the dominant visible surfaces.

With the quarter turn in the merge key, a neighbour matches with probability 1/4 (the hash is uniform within ±10 % and neighbours differ > 65 % of the time, pinned by `quarter_turns_are_roughly_uniform_on_a_grid`). The expected run along one axis is `1 / (1 - 1/4) ≈ 1.33` cells and 2D rectangles are rarer still: greedy meshing would leave grass tops almost unmerged. The Minecraft greedy-meshing mod hit the same wall and chose the other way out: "Blocks with random rotation, such as grass, render with one fixed orientation", because keeping it "would reduce merging" ([mod page](https://skinmc.net/project/greedy-meshing-mod)). Dropping the variation is against ADR 0022's amendment (it exists to hide the texture grid).

**Shader-side rotation (recommended).** The fragment shader recomputes the block cell and its turns:
- Cell and in-cell coordinate from one value: `cell = floor(p)`, `f = p - cell`, where `p` is the projected in-plane coordinate. Using the same float for both means cell and texel can never disagree at a cell border.
- Turns: port `random_quarter_turns` to WGSL. It is bit-exact: the Rust code is `cast_unsigned`, `wrapping_mul`, `^`, `>>` on u32, and WGSL states "Expressions on concrete integer types that overflow produce a result that is modulo 2^bitwidth" ([WGSL spec](https://www.w3.org/TR/WGSL/)); `bitcast<u32>(i32)` keeps the bits like `cast_unsigned`. Cost: ~10 integer ops per fragment.
- Mip selection: rotating `f` per cell makes the UV discontinuous at cell borders; hardware derivatives there select a far too coarse mip (0fps: "things go catastrophically wrong when we take the fract()", grey flickering seams, cause "incorrect level of detail selection"). Fix: compute `ddx = dpdx(p)`, `ddy = dpdy(p)` on the continuous coordinate (before any branch: derivatives are indeterminate in non-uniform control flow), rotate both vectors by the same quarter turn, and call `textureSampleGrad(block_textures, block_sampler, rotated_f, layer, ddx_r, ddy_r)`; WGSL has this overload for `texture_2d_array<f32>` ([WGSL spec](https://www.w3.org/TR/WGSL/)). A 90° rotation of a gradient is a component swap and a sign change, so the selected mip is exactly the one the unrotated texture would use. The 0fps article only proposes a 4-tap atlas trick, which a texture array does not need.
- Which block: the face's block is the cell behind the face plane, `plane - max(normal, 0)` along the normal (the mesher's `base = p + max(normal, 0)`).
- Precision: world coordinates reach ±32,768 (`WORLD_HALF_EXTENT`), where the f32 spacing is 1/256 block. Do not derive the cell from `world_position` alone. Two exact routes:
  - **Keep Bevy's vertex shader (no layout change):** put chunk-local projected coordinates (0..32, exact in f32) in `UV_0` instead of `0..w` per quad (still tiles with `Repeat`), so `floor(uv)` is the in-plane local cell. The chunk origin and plane depth come from `world_position` by rounding (`round((world_inplane - uv) / 32) * 32`, error ≪ 16, so exact). Do not enable Bevy's `COMPRESS_UV0` on this route (it remaps UVs to unorm16 over their range).
  - **Custom vertex shader (with the packed format of section 3):** output the interpolated chunk-local position and a `@interpolate(flat)` chunk origin (`vec3<i32>`, exact from the mesh translation: multiples of 32 below 2^24 are exact in f32). WGSL requires flat interpolation for every integer inter-stage value.
- Keeping CPU and GPU in step: the pinned Rust test stays the reference; a Rust test can check that the constants in `terrain.wesl` equal those of `random_quarter_turns` (text check), and a screenshot comparison of one rotated surface between naive and greedy meshes covers the rest. A GPU readback test is possible (Bevy has a `gpu_readback` example) but needs a GPU in CI.
- Once the rotation is in the shader, the mesher no longer needs `random_quarter_turns`, and the `random_rotation` faces become per-face flags (a `FaceFlags` bit such as `RANDOM_ROTATION`) that travel with the layer. That changes ADR 0022's amendment ("decided with stage E") and the vertex contract: write the decision into ADR 0022 or a new ADR.

stb_voxel_render does the same kind of split (texture coordinates are "projections along one of the major axes", plus a "per-face 2-bit texture matrix rotation") in a 20-byte-per-quad format ([stb_voxel_render.h](https://raw.githubusercontent.com/nothings/stb/master/stb_voxel_render.h)).

### 2.4 T-junctions

Greedy quads create T-junctions where a long edge meets two shorter ones. The 0fps author first found no visible problem, then: "Ok, I'm convinced that there is something to the whole T-junction thing", hard to reproduce; commenters reported small white sparkles in dark areas ([0fps part 2 comments](https://0fps.net/2012/07/07/meshing-minecraft-part-2/)). Our vertex positions are small integers (exact in f32 before the model-view-projection), which limits but does not remove the risk. Check it in the visual before/after (dark cave wall against a bright sky), and do not add position compression at the same time (section 3.3).

### 2.5 What engines do

| Engine | Merging | AO / light | Texture variation | Vertex |
|---|---|---|---|---|
| Minecraft vanilla + Sodium | none (one quad per face) | smooth light and AO baked per vertex (`ColorARGB.mulRGB(color, ao)`) | random rotation per block model | Sodium `CompactChunkVertex`: 20 B (position 3 × 20 bits in `RG32_UINT`, colour·AO `RGBA8_UNORM`, UV `RG16_UINT`, light + material + section `RGBA8_UINT`) [source](https://raw.githubusercontent.com/CaffeineMC/sodium/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/vertex/format/impl/CompactChunkVertex.java); quads grouped by `ModelQuadFacing`, back-facing groups skipped per section when `useBlockFaceCulling` is on [DefaultChunkRenderer](https://github.com/CaffeineMC/sodium/blob/dev/common/src/main/java/net/caffeinemc/mods/sodium/client/render/chunk/DefaultChunkRenderer.java) |
| "Greedy Meshing" Fabric mod (MIT, Sodium-compatible) | greedy, binary meshing | per-vertex; optional merge across AO ("Aggressive") | drops random rotation; own terrain shaders for tiling | — [mod page](https://skinmc.net/project/greedy-meshing-mod) |
| Luanti (master, 2026-11) | none found: `drawSolidNode` → `drawCuboid` per node | smooth light per corner; diagonal chosen by light difference (`getSmoothLightingQuadDiagonal`) | per-node tile rotation | [content_mapblock.cpp](https://github.com/luanti-org/luanti/blob/master/src/client/content_mapblock.cpp) |
| Vintage Story | per-block tessellators called by a chunk tessellator; no evidence of greedy merging found (closed engine, **unverified**) | per-vertex lightness from `XyzFaces` | — | positions `GL_INT_2_10_10_10_REV` [MeshData API](https://apidocs.vintagestory.at/api/Vintagestory.API.Client.MeshData.html) |
| Veloren | classic greedy, merge ignores light/AO | per-chunk light/AO atlas | colour per voxel | 8 B |
| Exile | greedy, merge key includes AO | 4 corner AO per vertex, bilinear in fragment | 12-bit texture-array id | 8 B (`uvec2`) |
| cgerikj v2 | binary greedy | none | 8-bit type | 8 B per quad, vertex pulling |
| Teardown | no meshes: ray marching in box proxies | volumetric | 8-bit palette | 36 vertices per object |

---

## 3. Vertex formats

### 3.1 What we ship today

`to_bevy_mesh` (`crates/game_client/src/terrain/chunks.rs`): `POSITION` f32×3 (12 B) + `NORMAL` f32×3 (12 B) + `UV_0` f32×2 (8 B) + `UV_1` f32×2 (8 B) + `COLOR` f32×4 (16 B) = **56 B per vertex**, u32 indices. Per quad: 4 × 56 + 6 × 4 = **248 B**. A flat surface chunk (1,024 top faces, plus sides and the dirt/stone faces below the surface) has a few thousand quads: roughly 0.3–1 MB per chunk (estimate). ADR 0022's confirmation plans a prototype "at 1,800 chunks", where this format alone would be hundreds of MB to over 1 GB (estimate).

### 3.2 Options

| Format | Bytes/vertex | Bytes/quad (u16 idx unless noted) | Shader work | Notes |
|---|---|---|---|---|
| Today | 56 | 248 (u32 idx) | none | — |
| Bevy 0.20 `MeshCompressionArgs::regular()` | 24 (pos Snorm16x4 8 + normal oct Snorm16x2 4 + UV0 Unorm16x2 4 + UV1 Unorm16x2 4 + colour Unorm8x4 4) | 108 | none: Bevy's `mesh.wesl` decodes (`VERTEX_POSITIONS_COMPRESSED` etc.) | positions relative to each mesh's AABB, so two chunks decode a shared edge differently: possible cracks (ADR 0022 already lists this) |
| Packed 2 × u32 (recommended target) | 8 | 44 | custom vertex + prepass vertex shader | room for 4-corner AO, layer 12 bits, flags 8 bits |
| Packed 1 × u32 (TanTan style) | 4 | 28 | same | 6+6+6 pos, 3 face, 2 AO, 8 layer, 1 flag = 32 bits: no room left |
| Vertex pulling, 1 × u64 per quad (cgerikj, Inspirateur's output) | — | 8 + shared index buffer | custom render path | needs a storage buffer per chunk and leaving Bevy's mesh pipeline; not justified now |

Proposed 2 × u32 layout (to be validated in a spike; every field is a plain integer):
- word 0: x, y, z (6 bits each, 0..=32), face (3 bits), AO of this corner (2 bits), 9 spare bits (Exile-style: the 4 corner AO values = 8 bits, enabling bilinear AO in the fragment and dropping the index-order flip).
- word 1: texture layer (12 bits; packs are capped at 256 layers today, 12 bits leaves room for animation frames), `FaceFlags` (8 bits), 12 spare bits (overlay layer offset, tint slot, or block light later).
- Normal comes from `face`, UVs from projected position (section 2.3), tint from a per-block table (or ADR 0019's tint plane) instead of `COLOR`.

Sodium's 20 B vertex shows the same priorities (integer position, no normal, no float UV) under heavier constraints (arbitrary block models, sub-block positions).

### 3.3 Bevy 0.20 support (verified in the v0.20.1 sources)

- `VertexAttributeValues` has `Uint32(Vec<u32>)` "`u32` in shaders", `Uint32x2`, `Uint32x4`, `Sint32*`, `Uint8x4`, `Uint16x2/x4`, `Unorm8x4`, `Unorm10_10_10_2` ([bevy_mesh/src/vertex.rs](https://github.com/bevyengine/bevy/blob/v0.20.1/crates/bevy_mesh/src/vertex.rs)).
- Example `examples/shader_advanced/custom_vertex_attribute.rs` (v0.20.1): `MeshVertexAttribute::new("BlendColor", 988540917, VertexFormat::Float32x4)`, inserted with `with_inserted_attribute`, layout chosen in `Material::specialize` with `layout.0.get_layout(&[Mesh::ATTRIBUTE_POSITION.at_shader_location(0), ATTRIBUTE_BLEND_COLOR.at_shader_location(1)])` and `descriptor.vertex.buffers = vec![vertex_layout]` ([example](https://github.com/bevyengine/bevy/blob/v0.20.1/examples/shader_advanced/custom_vertex_attribute.rs)).
- `MaterialExtension` (v0.20.1) has `vertex_shader`, `fragment_shader`, `prepass_vertex_shader`, `prepass_fragment_shader`, `deferred_*`, `enable_prepass`, `enable_shadows` and `specialize(pipeline, descriptor, layout, key)`; `ExtendedMaterial::specialize` calls the base material's `specialize` first ([extended_material.rs](https://github.com/bevyengine/bevy/blob/v0.20.1/crates/bevy_pbr/src/extended_material.rs)). So the terrain material can keep `StandardMaterial` lighting and fog while replacing the vertex stage; the prepass/shadow vertex shader must decode the same packed attribute (TanTanDev's Bevy 0.13 demo does exactly this with one `Uint32` attribute and its own `chunk_prepass.wgsl`: [rendering.rs](https://github.com/TanTanDev/binary_greedy_mesher_demo/blob/main/src/rendering.rs)). **Unverified for 0.20:** how much of `bevy_pbr::forward_io::VertexOutput` a custom vertex shader must fill for `pbr_input_from_standard_material` and fog to work; that is the spike's first question.
- Frustum culling: `calculate_bounds` inserts `Aabb` from `mesh.get_aabb()` only for entities `Without<Aabb>, Without<NoFrustumCulling>, Without<NoAutoAabb>` ([bevy_camera visibility](https://github.com/bevyengine/bevy/blob/v0.20.1/crates/bevy_camera/src/visibility/mod.rs)). A mesh without `ATTRIBUTE_POSITION` has no computed AABB: insert the chunk's `Aabb` (0..32 cube) and `NoAutoAabb` on the chunk entity.
- Built-in compression: `Mesh::compressed_mesh(MeshCompressionArgs)`, flags `COMPRESS_POSITION` (Snorm16x4 relative to the mesh AABB), `COMPRESS_NORMAL` (octahedral Snorm16x2), `COMPRESS_UV0/UV1` (Unorm16x2 remapped to min/max), `quantize_attributes` (colour to Unorm8 "No change is needed in shaders"), `compress_indices` (to `Indices::U16` when possible) ([bevy_mesh/src/mesh.rs](https://github.com/bevyengine/bevy/blob/v0.20.1/crates/bevy_mesh/src/mesh.rs)); Bevy's own vertex shader decodes them ([mesh.wesl / forward_io.wesl](https://github.com/bevyengine/bevy/blob/v0.20.1/crates/bevy_pbr/src/render/forward_io.wesl)). Our `UV_1` (layer, flags) survives Unorm16 remapping (range ≤ 255, rounded in the shader). Unverified: whether position compression shows cracks at chunk borders (inference from per-mesh AABB remapping; 32/32767 ≈ 0.001 block step).
- Draw-time face culling per direction (Sodium) would need 6 meshes per chunk in Bevy; measure GPU time before considering it.

---

## 4. Rust crates (crates.io API, 2026-12-09)

| Crate | Latest | Released | Licence | Downloads | AO | Textures / our attributes | Verdict |
|---|---|---|---|---|---|---|---|
| `binary-greedy-meshing` (Inspirateur) | 0.6.4 | 2026-11-13 | MIT | 21,924 | no | merges on `u16` voxel value only; output `[Vec<Quad>; 6]` (u64) | bench baseline only. **Correction:** `Mesher<const CS: usize>` has been generic since 0.5.0, so 32³ works; the README's "62³ only" is stale, and so are our `Cargo.toml` comment and ADR 0005 (both say it "requires 62³"). No normal dependencies (bevy, criterion, rand are dev-only). |
| `block-mesh-bgm` | 0.2.5 | 2026-11-13 | MIT OR Apache-2.0 | 543 | AO-safe merge + `FaceAoSampler` | merges on a `MergeValue` per voxel: cannot express per-position rotation; no layers | reference for the AO class masks; depends on `block-mesh` 0.2 and `ndshape` 0.3 |
| `block-mesh` | 0.2.0 | 2022-04-17 | MIT OR Apache-2.0 | 172,136 | no | `MergeVoxel` | unmaintained (last push 2024-05) |
| `bevy_meshem` | 0.4.0 | 2024-05-20 | MIT | 16,876 | — | — | targets an old Bevy (AGENTS.md: no crate for another Bevy version) |
| `voxmesh` | 0.2.0 | 2026-11-05 | MIT OR Apache-2.0 | 50 | yes (smooth light + AO) | slabs, stairs, fluids, `PartialEq` merge | **requires nightly** (`generic_const_exprs`); our toolchain is pinned stable |
| `all-is-cubes-mesh` | 0.10.0 | 2025-12-12 | MIT OR Apache-2.0 | 7,049 | — | "adaptable to arbitrary vertex formats", tied to the all-is-cubes engine types | not evaluated further |
| `bevy_voxel_world` | 0.20.0 | 2026-12-04 | MIT OR Apache-2.0 | 34,818 | AO per translucency mode | its own built-in mesher, `chunk_meshing_delegate` hook | a whole world plugin; does not fit our server-authoritative streaming |

**Build, not adopt.** None handles per-face layers + flags + tint + 0fps AO with our exact rules (`OPAQUE` hides and occludes, unknown ids opaque, glass shows faces behind) + position-hashed variation. The core is ~300–500 lines and well documented (cgerikj, TanTan, block-mesh-bgm's AO masks). `binary-greedy-meshing` is a cheap **dev-dependency for benches only** (zero normal deps, MIT) to check that our speed is in the published range; adding it needs the usual `[workspace.dependencies]` entry, and fixing the stale "62³" comment.

---

## 5. Testing strategy

### 5.1 Equivalence oracle: unit face cells

The naive mesh is a set of unit faces. Expand every greedy quad (position, size w × h, face) into its w × h unit cells, then require:
1. **Same cell set**: the multiset of `(cell, face)` from the greedy mesh equals the set from `mesh_naive` (no gap, no overlap: an overlap shows up as a duplicate). This is the "same visible surface" requirement of `crates/game_voxel/AGENTS.md`, exactly, without a rasterizer: axis-aligned unit cells on integer planes are the coverage.
2. **Same per-cell attributes**: layer, flags, tint equal to the naive quad of that cell.
3. **Same AO**: the AO at each cell corner, obtained by interpolating the merged quad's corner values at that integer lattice point, equals the naive cell's corner AO. Section 2.2 guarantees exact integer equality, so compare as integers (`a + (d - a) * t` with `t` in `k / h`, checked to be integral).
4. **Diagonal**: on every merged quad (w > 1 or h > 1), `aos[0] + aos[2] == aos[1] + aos[3]`; on unit quads the triangulation equals the naive one.
5. **UVs**: for each cell, the texture mapping (cell UVs mod 1, after the cell's quarter turn wherever the turn is applied) equals the naive one; reuse `assert_unmirrored` and `assert_counter_clockwise` on the greedy output.
6. **Quad count never above naive**, and equal to naive on a 3D checkerboard.

Generators (proptest, already the project's tool for storage invariants):
- random chunk + border with a density parameter (0 %, 5 %, 50 %, 95 %, 100 %), a palette of stone / glass (non-opaque) / unknown id / blocks with per-face layers and tints / rotating faces;
- structured fixtures: empty, full, checkerboard, single block, flat floor, terraced terrain, caves (sine/noise in `game_voxel` tests themselves; `game_voxel` cannot depend on `game_worldgen`, so a real worldgen chunk can be stored as an encoded fixture through the chunk codec);
- borders: blocks in the 1-voxel shell only (must add occlusion, never faces), negative chunk coordinates (rotation hash and AO across borders).

A proptest failure shrinks to a tiny counter-example, which is the main reason to prefer it over hand fixtures for this code.

### 5.2 Benchmarks (divan, `crates/game_voxel/benches/`)

`divan = "0.1.21"` is already in `[workspace.dependencies]` and commented in `game_voxel/Cargo.toml`. Per fixture, measure `mesh_naive` and the greedy mesher on the same `PaddedChunk`:
- time per chunk (µs), single thread, buffers reused (as block-mesh-bgm measures);
- counters: quads, vertices, indices, bytes per chunk in the GPU format (today 248 B/quad), so a format change shows up even when time does not;
- `PaddedChunk::sample` + `Neighbourhood::collect` separately (the task's total cost);
- in the client, `to_bevy_mesh` per chunk (main thread today).

Gate (proposal): greedy within the published range (≤ ~100 µs per 34³ terrain chunk on the dev machine in release), quads on terrain fixtures at least 2× fewer than naive once rotation is in the shader, never more vertices than naive, before/after numbers in the PR (game_voxel AGENTS.md rule).

### 5.3 Visual check

Same scene, naive versus greedy, screenshots through the `debug_remote` agent channel: a randomly rotated grass field (rotation unchanged), a cave wall against a bright sky (T-junction sparkles), chunk borders (AO and cracks), a wireframe view of quad sizes.

---

## 6. Findings in the current client (read, not measured)

1. **`to_bevy_mesh` runs on the main thread.** `run_meshing` uploads up to `UPLOAD_BUDGET` (8) finished meshes a frame through `ChunkMeshes::apply`, which calls `to_bevy_mesh`; that does `Color::srgb_u8(r, g, b).to_linear()` per vertex, i.e. three `powf` per vertex (`Srgba::gamma_function` uses `ops::powf(.., 2.4)`, [bevy_color srgba.rs](https://github.com/bevyengine/bevy/blob/v0.20.1/crates/bevy_color/src/srgba.rs)) plus two `Vec` collections. Cheap fixes: precompute the linear tint once per `BlockAppearance`, and build the `Mesh` inside the mesh task (the task can return a `Mesh`).
2. **`remesh_now` still samples on the main thread through `VoxelWorld::block`.** `PaddedChunk::sample(pos, |p| block_or_air(world, p))` does 34³ = 39,304 world lookups per chunk, and an edit at a chunk corner remeshes up to 7 chunks in the same frame. That is the pattern the Debug tooling report measured at up to ~190 ms/frame in dev for "cores − 1" chunks. Using `Neighbourhood::collect` on the sync path too, and a faster mesher, both help; measure an edit at a chunk corner.
3. `ChunkMesh` stores per vertex `blocks: Vec<BlockId>` and `textures: Vec<FaceTexture>` (constant per quad), so roughly 40 B of CPU data per vertex before the 56 B GPU copy; a greedy mesher can emit per-quad records and expand them once into the final format.

---

## 7. Open points and unverified claims

- Bevy 0.20: minimum `VertexOutput` contract for a custom terrain vertex shader that keeps `StandardMaterial` lighting, shadows and fog (spike).
- Crack risk of `COMPRESS_POSITION` between chunks: inference, not observed.
- Vintage Story's mesher: closed source, only API docs consulted.
- Speaker of "Greedy Meshing Voxels Fast – Optimism in Design, Handmade Seattle 2022" (cited by TanTanDev): not confirmed.
- Quad reduction with AO-exact merging on our terrain: no published number; bench it.
- Seed of Andromeda's meshing articles are deliberately not linked (the site redirects to malware).

## Sources

- 0fps: [Meshing in a Minecraft game](https://0fps.net/2012/06/30/meshing-in-a-minecraft-game/), [part 2](https://0fps.net/2012/07/07/meshing-minecraft-part-2/), [Ambient occlusion for Minecraft-like worlds](https://0fps.net/2013/07/03/ambient-occlusion-for-minecraft-like-worlds/), [Texture atlases, wrapping and mip mapping](https://0fps.net/2013/07/09/texture-atlases-wrapping-and-mip-mapping/)
- [cgerikj/binary-greedy-meshing](https://github.com/cgerikj/binary-greedy-meshing), [mgerhardy fork](https://github.com/mgerhardy/binary-greedy-meshing), [Inspirateur/binary-greedy-meshing](https://github.com/Inspirateur/binary-greedy-meshing), [docs.rs Mesher 0.6.4](https://docs.rs/binary-greedy-meshing/0.6.4/binary_greedy_meshing/struct.Mesher.html)
- [TanTanDev/binary_greedy_mesher_demo](https://github.com/TanTanDev/binary_greedy_mesher_demo) (`utils.rs` `make_vertex_u32`: x | y << 6 | z << 12 | ao << 18 | normal << 21 | block_type << 25; Bevy 0.13; last push 2024-06-16)
- [nathanaelneveux/block_mesh_bgm](https://github.com/nathanaelneveux/block_mesh_bgm), [bonsairobo/block-mesh-rs](https://github.com/bonsairobo/block-mesh-rs), [finnbear/voxmesh](https://github.com/finnbear/voxmesh), [splashdust/bevy_voxel_world](https://github.com/splashdust/bevy_voxel_world)
- crates.io API (`/api/v1/crates/<name>`), queried 2026-12-09
- Bevy v0.20.1 sources: `crates/bevy_mesh/src/{vertex,mesh}.rs`, `crates/bevy_pbr/src/extended_material.rs`, `crates/bevy_pbr/src/render/{mesh,forward_io}.wesl`, `crates/bevy_camera/src/visibility/mod.rs`, `crates/bevy_color/src/srgba.rs`, `examples/shader_advanced/custom_vertex_attribute.rs` ([repository at v0.20.1](https://github.com/bevyengine/bevy/tree/v0.20.1))
- [WGSL specification](https://www.w3.org/TR/WGSL/) (integer overflow, flat interpolation of integers, `textureSampleGrad` overloads)
- Sodium (`dev` branch): `CompactChunkVertex.java`, `chunk_vertex.glsl`, `ModelQuadFacing.java`, `DefaultChunkRenderer.java` ([repository](https://github.com/CaffeineMC/sodium))
- Luanti `src/client/content_mapblock.cpp` (master, last change 2026-11-25) ([repository](https://github.com/luanti-org/luanti))
- [Veloren terrain vertex](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/render/pipelines/terrain.rs), [Exile: voxel rendering pipeline](https://thenumb.at/Voxel-Meshing-in-Exile/), [stb_voxel_render.h](https://raw.githubusercontent.com/nothings/stb/master/stb_voxel_render.h), [Acko: Teardown frame teardown](https://acko.net/blog/teardown-frame-teardown/), [Vintage Story MeshData API](https://apidocs.vintagestory.at/api/Vintagestory.API.Client.MeshData.html)
- [Greedy Meshing mod (skinmc mirror)](https://skinmc.net/project/greedy-meshing-mod), [Modrinth](https://modrinth.com/mod/greedy-meshing-mod), [source](https://github.com/programmer1o1/GreedyMeshingMod)
