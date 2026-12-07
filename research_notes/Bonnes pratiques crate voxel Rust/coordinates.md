# Coordinate system design for a Rust voxel MMO (BlockPos / ChunkPos / LocalPos, world bounds, float precision)

Scope: newtypes `BlockPos` (i32 world), `ChunkPos` (i32, `world >> 5`), `LocalPos` (0..32 in a 32^3 chunk, index `x + z*32 + y*1024` as `u16`), neighbors, iteration, world limits. Meshing algorithms and palette storage are out of scope. Source code was read on 2026-12-07 from the default branches of each repo.

## 1. How Rust voxel projects define coordinate newtypes (IVec3 wrapper vs custom struct, euclid vs shift/mask, u64 keys)

### Takeaway
Rust projects split into two camps. Minecraft-protocol servers/clients (Valence, Azalea, Pumpkin) use dedicated structs with named `i32` fields, one per coordinate space (block, chunk column, chunk section, local-in-section). Engine-style projects (bevy_voxel_world, Veloren) use a raw math vector (`IVec3`, `vek::Vec2/Vec3<i32>`) with free functions. Both `div_euclid`/`rem_euclid` and `>>`/`&` are used, and both are correct for negatives. `/` and `%` are not. Packing into a u64 for hashing is common (Azalea), as is a range-checked bit-packed wire format (Valence, Pumpkin).

### Cited Findings
- **Azalea** (`azalea-core/src/position.rs`): `BlockPos { x: i32, y: i32, z: i32 }`, `ChunkPos { x: i32, z: i32 }` (a column), `ChunkSectionPos { x, y, z: i32 }`, `ChunkBlockPos { x: u8, y: i32, z: u8 }`, `ChunkSectionBlockPos { x: u8, y: u8, z: u8 }` (doc: range `0..=15`). So there is one struct per space, with no generic vector. — [azalea position.rs](https://raw.githubusercontent.com/azalea-rs/azalea/main/azalea-core/src/position.rs)
- Azalea derives chunk coordinates with shift/mask, not euclid: `ChunkPos { x: pos.x >> 4, z: pos.z >> 4 }`, local `(pos.x & 0xF) as u8`. Its test `BlockPos::new(5, 78, -2)` maps to `ChunkPos::new(0, -1)`, which shows floor rounding for negatives. Conversion from `Vec3` uses `.floor()`. — [azalea position.rs](https://raw.githubusercontent.com/azalea-rs/azalea/main/azalea-core/src/position.rs)
- Azalea packs `ChunkPos` into a u64 as `(x as u64) | ((z as u64) << 32)`, with a custom `Hash` that hashes that single u64 ("optimized hash that only calls hash once"). It implements `nohash_hasher::IsEnabled` ("lets us have IntMap<ChunkPos, _> which is significantly faster than a normal HashMap"). The local section position packs to a u16 as `((y << 4 | z) << 4) | x`, i.e. YZX order. — [azalea position.rs](https://raw.githubusercontent.com/azalea-rs/azalea/main/azalea-core/src/position.rs)
- **Valence** (`valence_protocol/src/block_pos.rs`): `BlockPos { x: i32, y: i32, z: i32 }` derives `Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash`. It has `get_in_direction(Direction)` for the 6 face neighbors (Down/Up/North/South/West/East) and `offset(x, y, z)` with plain `+`. — [valence block_pos.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_protocol/src/block_pos.rs)
- Valence wire packing: `BlockPos::packed()` returns `Result<PackedBlockPos, Error>`. It matches `(-0x2000000..=0x1ffffff, -0x800..=0x7ff, -0x2000000..=0x1ffffff)` and otherwise errors, so out-of-range positions become a typed error, not silent truncation. `PackedBlockPos` is a `#[bitfield(u64)]` with y:12 bits, z:26 bits, x:26 bits. — [valence block_pos.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_protocol/src/block_pos.rs)
- Valence `ChunkPos { x: i32, z: i32 }` derives `Ord, Hash` and converts with `pos.x.div_euclid(16)`. From `DVec3` (f64 entity position) it uses `(pos.x / 16.0).floor() as i32`. `distance_squared` widens to `i64` before subtracting to avoid overflow: `other.x as i64 - self.x as i64`. — [valence chunk_pos.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_protocol/src/chunk_pos.rs)
- **Pumpkin** (`pumpkin-util/src/math/position.rs`): `pub struct BlockPos(pub Vector3<i32>)`, a tuple newtype over its own generic `Vector3`. Chunk/local conversion uses `div_euclid(16)`, `rem_euclid(16)` and `div_rem_euclid(&16)`. A helper `get_local_cord(cord) = cord & 15` exists alongside. `as_long()` packs as `((x & 0x03FF_FFFF) << 38) | ((z & 0x03FF_FFFF) << 12) | (y & 0xFFF)`, and decoding sign-extends via shifts (`v << 26 >> 38`). — [pumpkin position.rs](https://raw.githubusercontent.com/Pumpkin-MC/Pumpkin/master/crates/pumpkin-util/src/math/position.rs)
- **bevy_voxel_world 0.20.0** (targets Bevy 0.20; depends on `ndshape 0.3.0`, `block-mesh 0.2.0`): uses raw `IVec3` for voxel and chunk positions. `CHUNK_SIZE_U: u32 = 32` with `const _: () = assert!(CHUNK_SIZE_U.is_power_of_two())`. `chunk_containing(voxel_position: IVec3) -> IVec3 { voxel_position >> CHUNK_SIZE_SHIFT }`. Chunks are keyed by `ChunkKey { position: IVec3, lod_level }`. The padded meshing shape is `ConstShape3u32<34, 34, 34>` (32 + 2). It hashes with `bevy::platform::hash::FixedHasher`. — [bevy_voxel_world chunk.rs](https://raw.githubusercontent.com/splashdust/bevy_voxel_world/main/src/chunk.rs), [Cargo.toml](https://raw.githubusercontent.com/splashdust/bevy_voxel_world/main/Cargo.toml)
- **Veloren** uses `vek::Vec2<i32>` / `Vec3<i32>` everywhere, with no newtypes. `TERRAIN_CHUNK_BLOCKS_LG: u32 = 5` (32-block chunks). The comment warns: "It is highly unlikely that a value greater than 5 will work, as many frontend optimizations rely on being able to pack chunk horizontal dimensions into 5 bits each". `wpos_to_cpos` uses `e.div_euclid(sz)`. `VolGrid2d::chunk_offs` uses a mask `e & (sz - 1)`. — [veloren terrain/mod.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/src/terrain/mod.rs), [veloren vol_grid_2d.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/src/volumes/vol_grid_2d.rs)
- **glam 0.34.3** (Bevy's math crate) `IVec3` provides `div_euclid`, `rem_euclid` (both "will panic if any rhs element is 0 or the division results in overflow"), `impl Shr<i32>`, `impl BitAnd<i32>`, plus `wrapping_add`, `saturating_add` and `checked_add -> Option<Self>`. — [docs.rs glam IVec3](https://docs.rs/glam/latest/glam/i32/struct.IVec3.html)
- The Rust Reference guarantees `>>` is an "Arithmetic right shift on signed integer types" (example `assert_eq!(-10 >> 2, -3)`, i.e. floor). Integer operators "will panic when they overflow when compiled in debug mode", controlled by `-C overflow-checks`. — [Rust Reference, operator expressions](https://doc.rust-lang.org/reference/expressions/operator-expr.html)

### Inferences
- For our 32^3 chunks, `b >> 5` and `b & 31` are exactly `b.div_euclid(32)` and `b.rem_euclid(32)` for every i32 (arithmetic shift = floor division by 2^k; two's-complement mask = non-negative remainder). Pick one style and keep it inside the newtype constructors so no caller ever writes `/ 32` or `% 32`. Truncating `/` and `%` give `-1 / 32 == 0` and `-1 % 32 == -1`, which is the classic negative-coordinate bug. Shift/mask also never panics, unlike `div_euclid` on `i32::MIN / -1`, which is irrelevant here since the divisor is constant.
- Recommended shape, matching the project spec: `#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)] pub struct BlockPos(pub IVec3)` or named fields `{x, y, z: i32}`. `ChunkPos` has the same shape. `LocalPos(u16)` is constructed only via `LocalPos::new(x, y, z)`, which takes `u8`/`u32` values `< 32` (checked, returns `Option` or debug-asserts) or via `BlockPos::split() -> (ChunkPos, LocalPos)`. With `x | z << 5 | y << 10`, the index `x + z*32 + y*1024` fits in 15 bits (max 32767). Note that `game_voxel` forbids Bevy, so it cannot use `bevy::math::IVec3`. Either depend on `glam` directly (if it is in workspace deps) or use plain named `i32` fields like Valence and Azalea. That keeps `game_voxel` dependency-free; a `From<BlockPos> for IVec3` can live in the client.
- Named-field structs (Valence/Azalea style) make each space a distinct type, so the compiler rejects mixing a chunk coordinate with a block coordinate. That is the main point of newtypes; Veloren's raw `Vec2<i32>` loses it.
- Follow Valence's `packed() -> Result` pattern for any compact encoding: a range check gives a typed error instead of masking silently, which aligns with invariant 3 (invalid input gives a typed error).

### Gaps
- Feather (feather-rs) is archived and was not inspected. I did not fetch the block-mesh-rs source; only ndshape's docs were read.
- No benchmark source compares `div_euclid(32)` against `>> 5` codegen. That LLVM lowers a constant power-of-two `div_euclid` to a shift is likely but not verified here.

## 2. Pitfalls: negative coordinates, i32 overflow at extremes, chunk-key hashing (hasher, Morton), sort order for determinism

### Takeaway
Negative coordinates are solved by floor semantics (section 1). The real remaining risks are overflow near the i32 extremes when adding offsets or converting chunk to block (`c << 5`), hash choice (fast non-DoS-resistant hashes are standard for chunk maps, justified because clients do not choose keys freely), and determinism (`HashMap` iteration order). Derive `Ord` and iterate sorted (`BTreeMap` or a sorted Vec) in simulation code.

### Cited Findings
- Debug builds panic on integer overflow and release builds don't by default (`-C overflow-checks`), so `BlockPos + offset` near `i32::MAX` behaves differently per profile. — [Rust Reference](https://doc.rust-lang.org/reference/expressions/operator-expr.html)
- glam offers `checked_add` (returns `None` on overflow) and `wrapping_add`/`saturating_add` on `IVec3`. — [docs.rs glam IVec3](https://docs.rs/glam/latest/glam/i32/struct.IVec3.html)
- Valence widens to `i64` for chunk distance (`other.x as i64 - self.x as i64`) to avoid overflow. — [valence chunk_pos.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_protocol/src/chunk_pos.rs)
- Minecraft caps the world well inside i32. The world border is at X/Z ±29,999,984, teleport is capped at ±29,999,999.5 ("hard-coded"), and blocks become invisible at ±33,554,432 "due to the use of a simplified coordinate system which has a limit of 2^25". — [minecraft.wiki World boundary](https://minecraft.wiki/w/World_boundary)
- Veloren's chunk map is `hashbrown::HashMap<Vec2<i32>, Arc<V>, GridHasher>`. `GridHasher` is a custom xor/multiply hasher (`self.0.wrapping_mul(113989) ^ self.0 ^ x as u64`) that panics on arbitrary bytes. Its comment reads: "It's extremely unlikely that the spatial grid can be used to viably DOS the server given that clients only have control over their player and a handful of entities in their near vicinity. For this reason, we just use an xor hash". — [veloren grid_hasher.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/src/util/grid_hasher.rs), [vol_grid_2d.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/src/volumes/vol_grid_2d.rs)
- Azalea uses `nohash_hasher` (identity hash) on a packed u64 `ChunkPos`. — [azalea position.rs](https://raw.githubusercontent.com/azalea-rs/azalea/main/azalea-core/src/position.rs)
- bevy_voxel_world uses Bevy's `FixedHasher` (fixed-seed, so deterministic across runs). — [bevy_voxel_world chunk.rs](https://raw.githubusercontent.com/splashdust/bevy_voxel_world/main/src/chunk.rs)
- rustc-hash 2.1.4 (FxHash) is "A speedy, non-cryptographic hashing algorithm used by rustc". Its docs add: "In the compiler we're not really worried about DOS attempts, so we use a fast non-cryptographic hash." — [docs.rs rustc-hash](https://docs.rs/rustc-hash/latest/rustc_hash/)
- Roblox terrain storage is simply `HashMap<Vector3int32, Chunk> chunks;` (32^3 chunks), a plain 3D integer key with no Morton code. — [zeux.io, Voxel terrain: storage](https://zeux.io/2017/03/27/voxel-terrain-storage/)
- A GPU voxel hash table (NVlabs WarpConvNet) packs coordinates into a u64 and runs each key through Splitmix64 before masking. That is the "strong mixer on a packed key" pattern. — [WarpConvNet packed hash table](https://nvlabs.github.io/WarpConvNet/user_guide/packed_hash_table/)
- Valence derives `Ord` on `BlockPos` and `ChunkPos`, so sorting is lexicographic by field declaration order (x, then y, then z for BlockPos). — [valence block_pos.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_protocol/src/block_pos.rs)
- Z-order (Morton) keys give better spatial locality, but are "not as good at preserving locality" as Hilbert curves. — [eisenwave voxel-compression-docs, space-filling curves](https://eisenwave.github.io/voxel-compression-docs/rle/space_filling_curves.html)

### Inferences
- Overflow exposure for our design:
  - `BlockPos -> ChunkPos` (`>> 5`) can never overflow.
  - `ChunkPos -> BlockPos` (`c << 5` or `c * 32`) overflows if `|c| > 2^26`.
  - `BlockPos + face offset` overflows at `i32::MAX`.
  - Squared distances overflow i32 beyond about 46,340 blocks.

  The lazy, robust fix is a single `WORLD_LIMIT` constant (see section 4), enforced when a position enters the system (server validation, world-gen bounds, decode). Inside those bounds, plain `+` is safe, and the only extra guard needed is widening squared distances to `i64`. Don't sprinkle `checked_add` everywhere.
- Hasher: chunk/block keys on the server derive from server-validated positions, which are bounded and near players, so a fast hasher (FxHash via `rustc-hash`, or Bevy's `FixedHasher`/foldhash) is the norm and acceptable, per Veloren's documented reasoning. Avoid identity hashing (`nohash`) on a packed `x | z << 32` u64 with hashbrown: hashbrown takes control bits from the top of the hash and bucket bits from the bottom, so an identity hash leans on the x bits for buckets. This is my own reasoning, unverified by benchmark. Hashing the derived struct with FxHash is simpler and fine. Morton keys add complexity and only help locality-sensitive iteration or disk layout, so YAGNI for a HashMap.
- Determinism (invariant 5): `game_sim` must not iterate a `HashMap` of chunks. Either use `BTreeMap<ChunkPos, _>`, or keep a HashMap for lookup and sort the keys before any order-sensitive iteration. Deriving `Ord` on the newtypes is required for this. Decide the field order consciously, because `derive(Ord)` compares fields in declaration order: `{x, y, z}` sorts by x first. A `{y, z, x}` order would match the YZX block layout, but either choice is deterministic.

### Gaps
- No source benchmarked FxHash vs foldhash vs ahash specifically for chunk keys.
- No primary source documents a hash-flooding attack on a voxel server's chunk map. Veloren's comment is the only explicit reasoning found.

## 3. Index layout: x + z*32 + y*1024 (Y-major, Minecraft YZX) vs others; cache/meshing implications

### Takeaway
Minecraft orders a section's blocks YZX (`index = y*256 + z*16 + x`), and states it does so "for compression purposes". Azalea's u16 local packing follows the same order. The proposed `x + z*32 + y*1024` is that layout scaled to 32: X fastest, each Y-layer (32x32 = 1024 entries) contiguous. This favors horizontal-layer operations (uniform air/stone layers, top-down scans, layer-wise compression). Vertical column scans stride by 1024. Generic Rust tooling (ndshape) defaults to `x + X*y + X*Y*z`, which is X-fastest but uses a different second axis.

### Cited Findings
- Minecraft chunk format: "Each section is a 16×16×16-block area". Block states are "ordered YZX for compression purposes", with pseudocode `int BlockPos = y*16*16 + z*16 + x;`. Overworld chunks are 16×384×16, and the lowest section Y is e.g. `-4` in 1.18 (24 sections covering Y -64..319, which is my arithmetic from the 384 height). Heightmaps are 256 values at 9 bits each, stored per column. — [minecraft.wiki Chunk format](https://minecraft.wiki/w/Chunk_format)
- Azalea `ChunkSectionBlockPos -> u16`: `(((y << 4) | z) << 4) | x`, the same YZX order. — [azalea position.rs](https://raw.githubusercontent.com/azalea-rs/azalea/main/azalea-core/src/position.rs)
- ndshape 0.3.0 (used by block-mesh-rs and bevy_voxel_world): `linearize([x, y, z]) = x + X_SIZE * y + X_SIZE * Y_SIZE * z`. `ConstPow2Shape3u32` "allows us to use bit shifting and masking for linearization", with X bits lowest. — [docs.rs ndshape](https://docs.rs/ndshape/latest/ndshape/)
- bevy_voxel_world meshes on a padded `ConstShape3u32<34, 34, 34>`, i.e. 32 plus a 1-voxel border on each side, so meshing reads neighbor data copied into the border. — [bevy_voxel_world chunk.rs](https://raw.githubusercontent.com/splashdust/bevy_voxel_world/main/src/chunk.rs)
- Veloren is Z-up. Its sub-chunk size is `x: RECT_SIZE.x, y: RECT_SIZE.x, z: RECT_SIZE.x / 2` (32x32x16), and sub-chunks stack along z. — [veloren chonk.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/src/terrain/chonk.rs)

### Inferences
- With Bevy Y-up, `x + z*32 + y*1024` is Minecraft's YZX at 32. In-chunk neighbor offsets are constants: ±1 (x), ±32 (z), ±1024 (y), valid only when the coordinate is not at 0 or 31 on that axis. Expose `LocalPos::neighbor(face) -> Result<LocalPos, (Face, LocalPos)>` (or an `Option` plus a wrap-around helper) so the boundary case is explicit.
- The layout choice barely matters for the 34^3 padded meshing buffer, which is its own array. It matters for storage scans: "is this Y-layer all air?", skylight/heightmap from the top down, and layer-RLE all touch contiguous 1024-entry runs. Column-wise algorithms (per-(x,z) vertical scans) pay a 1024-entry stride. A 32^3 u16 chunk is 64 KiB, so either fits in L2. Don't spend design time on it; pick YZX for parity with Minecraft docs and tooling.
- If `ndshape` is used for the padded buffer, note that its axis order (x, y, z) differs from the storage order (x, z, y). Keep conversion in one function and cover it with a round-trip test (`delinearize(linearize(p)) == p` for all 32768 positions).

### Gaps
- No measured comparison of YZX vs XYZ vs Morton intra-chunk layouts for meshing throughput was found within the time budget.

## 4. f32 precision vs distance from origin; large-world techniques (floating origin, big_space, f64); recommended MMO world limits

### Takeaway
f32 resolution is 2^-7 = 0.0078 at 65,536 units, 2^-3 = 0.125 at 1,048,576, and 1.0 at 16,777,216. Godot names [32768; 65536] the "Maximum recommended single-precision range for any 3D game". For an MMO with f32 client transforms, keep the playable world within about ±32,768 blocks (Veloren's default world is 32,768 blocks on a side) unless you adopt camera-relative/floating-origin rendering. On the server, keep authoritative positions in fixed-point or f64. Integer block coordinates (i32) are never the bottleneck.

### Cited Findings
- Godot precision table (single-precision step):
  - [1024; 2048] about 0.0001
  - [8192; 16384] about 0.001
  - [32768; 65536] about 0.0039, noted "Maximum recommended single-precision range for any 3D game" and "Double precision (large world coordinates) is usually required past this point"
  - [65536; 131072] about 0.0078

  It notes a "first-person 3D game" at [2048; 4096]. Far from the origin, objects "vibrate" and physics glitches appear. "Origin shifting" is the single-precision alternative, but it adds game-logic complexity, "especially in multiplayer". — [Godot docs, Large world coordinates](https://docs.godotengine.org/en/stable/tutorials/physics/large_world_coordinates.html)
- My arithmetic (IEEE-754 f32, 24-bit significand): the spacing in [2^k, 2^(k+1)) is 2^(k-23). So 65,536 gives 0.0078125, 1,048,576 gives 0.125, and 16,777,216 gives 1.0, where integers stop being exact. This matches Godot's 65536 row.
- Minecraft Bedrock: a player reported "the jitter point at 2,097,152 blocks". In Java, items "may jitter slightly" beyond ±30,000,000. — [minecraft.wiki World boundary](https://minecraft.wiki/w/World_boundary)
- Valence (a Java-protocol server) converts f64 `DVec3` entity positions to chunks, so Minecraft Java entity positions are f64. — [valence chunk_pos.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_protocol/src/chunk_pos.rs)
- **big_space** 0.13.0: "Chunks the world into nestable integer grids, from i8 up to i128". "The Transform is used to position the entity relative to the center of its GridCell". "the GlobalTransform of all entities is computed relative to the floating origin's grid cell". With an i32 grid you get "64 bits of precision: 32 bits to address into a large integer grid, and 32 bits of floating point precision within a grid cell". It is "especially useful for multiplayer - the server needs a source of truth for position that doesn't drift over time". It advises "Avoid setting position absolutely, instead prefer applying a relative delta." — [docs.rs big_space](https://docs.rs/big_space/latest/big_space/)
- The big_space README lists Bevy 0.19 → big_space 0.13 as the latest supported pair. Bevy 0.20 support is not listed. — [big_space README](https://raw.githubusercontent.com/aevyrie/big_space/main/README.md)
- Veloren's default world is `MapSizeLg (10, 10)`, i.e. 2^10 chunks per side × 32 blocks = 32,768 blocks per side. Out-of-bounds chunk lookups return a configured "Default voxel for use outside of max map bounds". — [veloren world/src/sim/mod.rs](https://raw.githubusercontent.com/veloren/veloren/master/world/src/sim/mod.rs), [vol_grid_2d.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/src/volumes/vol_grid_2d.rs)
- Roblox terrain: "worlds do not have set size limits", so storage is sparse. — [zeux.io](https://zeux.io/2017/03/27/voxel-terrain-storage/)
- Minecraft hard border at ±29,999,984 / ±30,000,000. — [minecraft.wiki World boundary](https://minecraft.wiki/w/World_boundary)

### Inferences
- Recommendation for this project: a finite world with a single `const WORLD_HALF_EXTENT_BLOCKS: i32` (e.g. 16,384 to 32,768 horizontally) and an explicit vertical range (e.g. Y ∈ [-512, 512)). This is enforced:
  - in the server movement and edit validation (invariant 2),
  - in world generation,
  - at decode of any network-supplied `BlockPos`/`ChunkPos`, as a typed error like Valence's `packed()`.

  Within ±32,768, f32 client transforms keep sub-4mm precision, so no floating origin is needed.
- That bound also caps chunk counts (±1,024 chunks per axis), so chunk-to-block multiplications and i32 squared distances in chunk units cannot overflow.
- If a bigger world is wanted later: big_space has no confirmed Bevy 0.20 release (as of the README read), so the simpler upgrade path is camera-relative rendering (subtract the camera's chunk origin, in integer math, before converting to f32). Keep server positions as i32 block plus f32 offset, or f64. Defer this until needed.
- Server authority and determinism: for `game_sim`, a position stored as `(ChunkPos/BlockPos integer, f32 local offset)` or as fixed-point avoids precision varying with location, which matters for prediction/reconciliation equality. Within the recommended bound, plain f32 world positions are also acceptable.

### Gaps
- big_space's Bevy 0.20 compatibility status as of December 2026 is unconfirmed: the README lists only 0.19 → 0.13.
- No primary source gives a recommended world size for voxel MMOs specifically. The figures above are an inference from Godot's guidance, Veloren and Minecraft.

## 5. 3D stacked chunks vs columns for vertical height (Minecraft, Veloren, Vintage Story, Cubic Chunks, Roblox); streaming/AOI trade-offs

### Takeaway
The market has converged on cubic storage units (16^3 or 32^3), grouped differently:
- Minecraft: full-height columns of 16^3 sections, 384 blocks tall.
- Vintage Story: columns of stacked 32^3 chunks plus a per-column "map chunk", default height 256.
- Veloren: 32×32 columns with 32×32×16 sub-chunks over a variable z-range.
- Cubic Chunks and Roblox: fully 3D, independently loaded cubes with no practical height limit.

For a 32^3 MMO with moderate height, 3D `ChunkPos(x, y, z)` storage and streaming with a bounded Y range plus optional per-column metadata (heightmap) is the flexible choice that matches the existing spec.

### Cited Findings
- Minecraft: sections of 16×16×16, overworld columns 16×384×16, column-level heightmaps (256 values × 9 bits). — [minecraft.wiki Chunk format](https://minecraft.wiki/w/Chunk_format)
- Minecraft data packs allow min Y "between -2032 and 2031 and be a multiple of 16" and height "between 16 and 4064 and be a multiple of 16". — [minecraft.wiki World boundary](https://minecraft.wiki/w/World_boundary)
- Azalea models this as `ChunkPos {x, z}` (column) plus `ChunkSectionPos {x, y, z}` plus `ChunkBlockPos {x: u8, y: i32, z: u8}`. — [azalea position.rs](https://raw.githubusercontent.com/azalea-rs/azalea/main/azalea-core/src/position.rs)
- Vintage Story: "Chunk: An data structure that holds 32x32x32 blocks... chunks do not span the world height". A "Map chunk" holds per-column info such as rain height. A chunk column at world height 256 is "8 vertically stacked chunks". `ServerChunkSize` defaults to 32. — [VS wiki, WorldGen Concept](https://wiki.vintagestory.at/index.php/Modding:WorldGen_Concept), [VS wiki, Chunk Data Storage](https://wiki.vintagestory.at/index.php/Chunk_Data_Storage), [VS wiki, Server Config](https://wiki.vintagestory.at/index.php/Server_Config) (via search summaries; pages not fetched directly)
- Veloren: chunks are 2D columns (`VolGrid2d` keyed by `Vec2<i32>`). Each column (`Chonk`) has a `z_offset`, a `below` and an `above` default voxel, and a Vec of 32×32×16 sub-chunks. Uniform space above and below the stored range costs nothing. — [veloren chonk.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/src/terrain/chonk.rs), [vol_grid_2d.rs](https://raw.githubusercontent.com/veloren/veloren/master/common/src/volumes/vol_grid_2d.rs)
- Cubic Chunks (Forge mod): "extends Minecraft height and depth. The only limitation is size of 32-bit integer". Per secondary descriptions, it generates, saves, sends and draws the world in 16×16×16 cubes loaded around players. — [OpenCubicChunks GitHub](https://github.com/OpenCubicChunks/CubicChunks), [Modrinth CubicChunks](https://modrinth.com/mod/cubicchunks)
- Roblox: 32^3 storage chunks in a `HashMap<Vector3int32, Chunk>`. Other subsystems use their own sizes: network replication sends 16^3 initially and 4^3 for updates, physics uses 8^3, rendering started at 32×16×32 and later varied from 16^3 to 256^3. Larger chunks waste memory on empty voxels; smaller ones cost more hash lookups and metadata. — [zeux.io](https://zeux.io/2017/03/27/voxel-terrain-storage/)

### Inferences
- Columns (Minecraft/Azalea) make per-column data (heightmaps, skylight, biome) trivial and halve the AOI key dimension, but force sending or keeping full height. Fully 3D chunks let AOI be a cylinder (horizontal radius R, vertical ±V chunks), so caves and sky cost nothing until approached, and edits stream per 32^3 chunk.
- Roblox's lesson is that storage, network-update and render granularities can differ. Don't force the network delta unit to equal the 32^3 storage chunk; single-block edit messages can carry `BlockPos` plus `BlockId`.
- Recommendation: 3D `ChunkPos{x, y, z}` with a bounded Y (e.g. 32 chunks = 1,024 blocks), plus an optional `ColumnPos{x, z}` only when a heightmap or skylight feature needs it. That would be Vintage Story's "map chunk" pattern. Don't add it speculatively.

### Gaps
- I found no reliable primary source on Roblox's world bounds or voxel size in studs beyond the zeux article, which says there are no set limits.
- The Vintage Story wiki pages were seen only through search snippets (the direct fetch of a guessed URL returned 404).

## 6. Neighbor addressing helpers (face/edge/corner) and which chunks an edit invalidates (1/2/4/8)

### Takeaway
Standard practice: a `Direction`/`Face` enum with 6 face offsets (Valence `get_in_direction`), an `offset(dx, dy, dz)`, and padded (34^3) meshing buffers that copy a 1-voxel border from neighbors (bevy_voxel_world). A block edit at local coordinate `l` invalidates its own chunk plus every neighbor whose padded border contains it. With AO/corner-aware meshing that is 2^k chunks, where k is the number of axes on which `l` is 0 or 31: 1, 2, 4 or 8. With face-culling only, it is 1 + k (max 4).

### Cited Findings
- Valence `BlockPos::get_in_direction(Direction)`, with 6 variants Down/Up/North/South/West/East mapping to ±1 on y/z/x, and `offset(x, y, z)`. — [valence block_pos.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_protocol/src/block_pos.rs)
- bevy_voxel_world: `PADDED_CHUNK_SIZE = CHUNK_SIZE + 2` and `PaddedChunkShape = ConstShape3u32<34, 34, 34>`. The mesh input includes a 1-voxel ring from neighboring chunks (faces, edges and corners of the 34^3 cube). — [bevy_voxel_world chunk.rs](https://raw.githubusercontent.com/splashdust/bevy_voxel_world/main/src/chunk.rs)
- Pumpkin has a compact relative-offset packing `((x_diff + x_radius) & 0xFF) << 16 | ((y_diff + y_radius) & 0xFF) << 8 | ((z_diff + z_radius) & 0xFF)` for neighborhood indexing. — [pumpkin position.rs](https://raw.githubusercontent.com/Pumpkin-MC/Pumpkin/master/crates/pumpkin-util/src/math/position.rs)

### Inferences
- The 1/2/4/8 rule is derived from the 34^3 padding, not from an external source. A voxel at local `l` appears in neighbor chunk `c + d` (d ∈ {-1, 0, 1}^3) iff for each axis, `d = 0`, or (`d = -1` and `l = 0`), or (`d = +1` and `l = 31`). The count is therefore 2^k:
  - interior: 1
  - face: 2
  - edge: 4
  - corner: 8

  If meshing uses face culling only, without vertex AO, only face neighbors read the border, so it is 1 + k. A minimal helper is `fn affected_chunks(pos: BlockPos) -> impl Iterator<Item = ChunkPos>`: per axis compute `{0}`, `{0, -1}` or `{0, +1}`, then take the Cartesian product. Unit-test the 4 cases with negative coordinates, e.g. `BlockPos(-1, 0, 0)` is local x = 31 of chunk x = -1, so it touches chunk x = 0.
- Neighbor helpers to provide (minimal set):
  - `Face` enum (6) with `const fn offset() -> (i32, i32, i32)`
  - `BlockPos::neighbor(Face)`
  - `ChunkPos::neighbor(Face)`
  - `ChunkPos::neighbors26()` for AO/lighting
  - `LocalPos::try_neighbor(Face) -> Option<LocalPos>` (None means it crosses into the neighbor chunk)

  Edge and corner enums are unnecessary; a `(dx, dy, dz)` triple over `-1..=1` covers them.
- Iteration: `LocalPos::all()` should iterate in index order (y outer, z middle, x inner) so storage access is sequential. `ChunkPos` ranges for AOI should iterate in a fixed order (e.g. y, z, x, or sorted by distance with a deterministic tie-break on `Ord`) so server streaming order is reproducible.

### Gaps
- I found no primary source stating the 1/2/4/8 invalidation rule explicitly. It is derived above from padded-mesh geometry and should be locked in by unit tests.
- How Minecraft's client decides which neighbor sections to re-render after a border block update was not verified from source.
