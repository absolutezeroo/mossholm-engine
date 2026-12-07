# Testing, benchmarking and common pitfalls for a Bevy-free Rust voxel crate (coordinates, 32^3 paletted chunks, greedy mesher + AO), state as of Dec 2026

Status legend: claims with a link were checked in this session (2026-12-07). Claims marked "(unverified)" come from prior knowledge and are listed under Inferences or Gaps.

## Q1. Property-based testing of chunk storage with proptest

### Takeaway
The pattern used in real projects is model-based testing: apply random edits to a plain `[BlockId; 32768]` reference array and to the paletted container, then check that every read matches, including after compaction. Valence does exactly this. Commit the `proptest-regressions/` files.

### Cited Findings
- proptest's latest stable version is **1.12.0**, updated on crates.io 2026-10-10 — [crates.io API](https://crates.io/api/v1/crates/proptest). Fedora and Debian packaged 1.11.0 in March/April 2026, and Debian flags 1.12.0 as newer upstream — [Debian tracker](https://tracker.debian.org/pkg/rust-proptest); [Fedora](https://packages.fedoraproject.org/pkgs/rust-proptest/rust-proptest-devel/fedora-rawhide.html). `proptest-macro` 0.5.0 (Feb 2026) exists upstream — [Red Hat Bugzilla 2437018](https://bugzilla.redhat.com/show_bug.cgi?id=2437018).
- Valence's paletted container (Single / Indirect / Direct) is tested by `random_assignments`, which works like this — [valence paletted_container.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_server/src/layer/chunk/paletted_container.rs):
  - each iteration calls `fill(init)` and checks the container against a reference array;
  - it then does `LEN*10` random writes. Each write asserts `p.get(idx) == p.set(idx, val)` (set returns the old value) and `val == p.get(idx)`, and updates the reference;
  - **`shrink_to_fit()` runs after every write**, then a full comparison `(0..LEN).all(|i| p.get(i) == s[i])`. This shows that compaction never changes observable contents;
  - values come from `0..64` over 100 slots, so the test exceeds the 16-entry palette and exercises the Indirect to Direct upgrade. It never asserts which variant is active, and it has no tests for encoding.
- Valence's compaction rules are a useful reference for the expected behaviour:
  - Indirect rebuilds its palette from the stored values and drops unused entries;
  - one unique value left collapses to `Single`;
  - Direct goes back down to Indirect when there are 16 or fewer unique values — [same source](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_server/src/layer/chunk/paletted_container.rs).
- proptest failure persistence works as follows — [proptest book: failure persistence](https://proptest-rs.github.io/proptest/proptest/failure-persistence.html):
  - failing cases are saved under a `proptest-regressions/` tree named after the source file;
  - saved cases are replayed before new cases are generated;
  - the docs recommend committing these files to VCS so CI replays them too;
  - the file stores the **seed**, not the value, so changing a strategy can make an old seed produce a different value;
  - by default all tests in a crate share one file; `Config::failure_persistence` can split it.
- Coordinate conversion should use Euclidean division, so that block -1 maps to chunk -1 at the last local offset, not to chunk 0. Example: `voxel_split` in roxlap-scene — [docs.rs roxlap-scene](https://docs.rs/roxlap-scene/latest/roxlap_scene/addr/fn.voxel_split.html). Other crates use `div_euclid(16)` / `rem_euclid(16)` for this — [cuberef_core coordinates.rs](https://docs.rs/crate/cuberef_core/latest/source/src/coordinates.rs); [all-is-cubes chunking.rs](https://docs.rs/crate/all-is-cubes/0.5.0/source/src/chunking.rs).

### Inferences
- Invariants worth writing as proptests for `game_voxel`:
  1. **Set then get:** `set(p, b); get(p) == b`, and all other positions are unchanged (model comparison against a reference array).
  2. **Compaction keeps the data:** `compact()` leaves `get` identical for all 32768 positions. Also `palette.len() <= distinct_blocks_in_chunk()` afterwards, and the palette has no entry with refcount 0.
  3. **Palette bounds and representation:**
     - `bits_per_index == ceil(log2(palette.len()))` (or the chosen bucket, e.g. 1/2/4/8 bits);
     - all-same contents means Uniform after compaction;
     - more than the Direct threshold of distinct blocks means Direct.
  4. **Serialization round trip:** `decode(encode(c)) == c` at the block level, comparing all 32768 `get`s rather than internal layout, because two valid layouts can encode the same chunk. If the encoding is canonical (encode after compaction), also check `encode(decode(bytes)) == bytes`.
  5. **Coordinates:**
     - `BlockPos -> (ChunkPos, LocalPos) -> BlockPos` is the identity over the full `i32` range, using a strategy that includes `i32::MIN`, `-1`, `-32`, `-33`, `31`, `32`;
     - `LocalPos` is always in `0..32`;
     - linear index to `(x,y,z)` round-trips for `0..32768`.
  6. **Mesher vs naive mesher:** see Q3.
- Strategies for generating chunks, with cheapest and most useful first:
  - **Sparse edits** (best default): `prop::collection::vec((0u16..32768, block_strategy()), 0..256)` applied to a Uniform chunk. Shrinking works well because it removes edits.
  - **Small block alphabet** (2 to 4 distinct ids) produces long runs, which exercises greedy merging.
  - **Wide alphabet** (300+ ids) forces palette growth past the bit-width thresholds and the Direct mode.
  - **Full random 32768-element arrays** shrink badly and are slow. Keep them for a few cases with low `cases`.
  - Use `prop_oneof!` with weights to mix the three.
- Config (unverified): the default is 256 cases; you can override it with the `PROPTEST_CASES` env var or `#![proptest_config(ProptestConfig::with_cases(N))]`. A typical setup is fewer cases in fast local runs and more in a nightly CI job.

### Gaps
- I could not fetch the proptest "Configuring" chapter in this session. Defaults (`cases = 256`, `max_shrink_iters`, `PROPTEST_CASES`, fork/timeout) are from memory, not verified.
- I found no public proptest suites for Veloren, Pumpkin or bevy_voxel_world chunk storage in the time available. Valence's test is a hand-rolled randomized model test (rand), not proptest.

## Q2. Snapshot testing meshes with insta

### Takeaway
Snapshot small, human-readable summaries, not full vertex buffers: quad counts per face direction, sorted quad lists for tiny fixtures (2 to 4 blocks), and ASCII slices of AO values. insta is at 1.49.0. Project rule: never `cargo insta accept`, review by hand.

### Cited Findings
- insta's latest stable version is **1.49.0** (crates.io, updated 2026-10-03) — [crates.io API](https://crates.io/api/v1/crates/insta); [docs.rs insta 1.49.0](https://docs.rs/insta/=1.49.0/). Debian accepted 1.48.0 in July 2026 — [Debian tracker](https://tracker.debian.org/rust-insta).
- insta 1.45.1 added **non-interactive snapshot review and reject modes for non-TTY environments ("LLMs, CI pipelines, scripts")**. This is useful when an agent produces `.snap.new` files and a human reviews them — [dependabot PR quoting insta release notes](https://github.com/aws/amazon-q-developer-cli/pull/3576).
- The insta docs cover snapshot types, serializers, redactions, filters, settings, globbing (`glob!`) and the `cargo insta` tool — [insta.rs docs index](https://insta.rs/docs/).

### Inferences
- What to snapshot, in order of reviewability:
  1. `Debug` of a sorted list of `(face_dir, x, y, z, w, h, block, ao[4])` for fixtures such as single block, 2x1 slab, L-shape, block next to the chunk border, and a staircase (AO).
  2. Per-direction quad counts plus total triangle count for a generated terrain chunk with a fixed seed. These are small numbers, but a count change after a mesher refactor is a red flag.
  3. ASCII render of one Y slice of AO values (`0..3` digits) or of covered faces (`#`/`.`). Reviewers see diffs visually in PRs.
- Sort quads before snapshotting so that iteration order changes don't churn snapshots. Keep vertices as integers (local voxel units), not floats, to avoid formatting noise.
- Avoid snapshotting raw vertex/index buffers of real chunks: thousands of lines nobody reviews. Prefer property checks (Q3) for big inputs.
- (unverified) insta does not write snapshots when the `CI` env var is set (`INSTA_UPDATE` defaults to `no` on CI), and `cargo insta test --check` fails on mismatch. This matches the repo's command table (`cargo insta test --check`). `cargo insta test --unreferenced=reject` catches orphan snapshots.

### Gaps
- The `insta.rs/docs/cargo/` page returned 404 in this session, so I could not cite the exact CI behaviour or the `--unreferenced` flag.
- I found no voxel project that publicly uses insta for meshes. The snapshot recommendations above are my synthesis.

## Q3. Mesh correctness checks

### Takeaway
Use the naive culled mesher as the reference implementation. For any chunk, greedy output expanded into unit faces must equal the set of naive unit faces, with no overlaps and no internal faces. AO must be computed from a padded 34^3 view, merging only faces whose four AO values match, and with the quad diagonal flipped by the 0fps rule.

### Cited Findings
- 0fps vertex AO formula, for side1, side2 and corner each 0 or 1 — [0fps: AO for Minecraft-like worlds](https://0fps.net/2013/07/03/ambient-occlusion-for-minecraft-like-worlds/):
  ```
  if side1 && side2 { 0 } else { 3 - (side1 + side2 + corner) }
  ```
- **Anisotropy fix:** if `a00 + a11 > a01 + a10`, flip the quad's diagonal; otherwise generate it normally — [0fps](https://0fps.net/2013/07/03/ambient-occlusion-for-minecraft-like-worlds/).
- **Greedy + AO:** "we just need to merge facets which have the same ambient occlusion value across each of their vertices" — [0fps](https://0fps.net/2013/07/03/ambient-occlusion-for-minecraft-like-worlds/).
- block-mesh-rs `greedy_quads` padding — [block-mesh greedy.rs](https://docs.rs/block-mesh/latest/src/block_mesh/greedy.rs.html):
  - the doc says "A 3x3x3 kernel will be applied to each point on the interior, hence the extra padding required on the boundary";
  - the code meshes only `extent.padded(-1)`, so the border layer is read but never meshed;
  - its only tests in that file are two `should_panic` out-of-bounds tests. It has no greedy-vs-naive test there.
- binary-greedy-meshing (Rust port of cgerikj's C library) — [GitHub Inspirateur/binary-greedy-meshing](https://github.com/Inspirateur/binary-greedy-meshing):
  - input is a flattened `u16` 64^3 array (a 62^3 chunk padded with neighbour data);
  - output is quads packed in `u64`, per face direction.
- The C-derived binary greedy mesher's input "includes duplicate edge data from neighboring chunks which is used for visibility culling and AO" — [remorses/binary-greedy-meshing](https://github.com/remorses/binary-greedy-meshing).
- bevy_meshem's smooth lighting takes neighbouring chunk slices so AO can read across boundaries (`apply_smooth_lighting_with_connected_chunks`) — [bevy_meshem pbs.rs](https://docs.rs/crate/bevy_meshem/latest/source/src/pbs.rs).
- Veloren's greedy mesher special-cases chunk edges: there, "vertical faces at chunk boundaries would otherwise be rendered twice". It uses one fewer plane along x/y — [Veloren greedy.rs](https://docs.veloren.net/src/veloren_voxygen/mesh/greedy.rs.html).
- 0fps's original greedy code had a strip-width loop that reads the mask before the bounds check. It is harmless in JS but crashes in other languages — [0fps meshing part 2, comments](https://0fps.net/2012/07/07/meshing-minecraft-part-2/).

### Inferences
- Concrete tests:
  1. **Greedy vs naive (proptest):** expand each greedy quad into its `w*h` unit faces, keyed by `(dir, x, y, z)`. Then check:
     - the multiset equals the naive mesher's set (same covered surface, no duplicates, so no overlapping quads);
     - each unit face's block type matches;
     - each unit face's AO matches what naive would compute.
  2. **No internal faces:** every emitted face has a solid voxel on one side and a non-occluding voxel on the other, checked via the padded 34^3 view.
  3. **Watertight / closed surface:** for a fixture fully inside the chunk (e.g. a random blob not touching the border), the unit faces form a closed 2-manifold: each unit edge is shared by exactly 2 faces. Easiest done on the naive-expanded set.
  4. **Area sanity:** total quad area equals the number of exposed faces (count by scanning voxels).
  5. **Border / AO seam test:** build two adjacent chunks from one 64x32x32 world array.
     - Mesh each with padding taken from the other, then also mesh the world array as one region with a naive reference.
     - Faces and AO on the shared plane must match. No face at the shared boundary between two solid blocks, and exactly one face where solid meets air.
     - Repeat for diagonal neighbours (AO corners use up to 26 neighbours, but face culling needs only 6).
  6. **Quad diagonal flip:** a fixture where `a00 + a11 > a01 + a10`. Assert the index order that was chosen.
  7. **Edge chunk with missing neighbour:** decide on a policy (treat missing as air or as solid) and test it explicitly. See pitfalls in Q6.

### Gaps
- No public Rust voxel repo I fetched has a greedy-vs-naive equivalence test. The idea follows from the papers and code above but has no source for its use.

## Q4. Benchmarking: divan, criterion, CI regression detection

### Takeaway
divan 0.1.21 still works and has the nicer API (args, generic types, allocation counting), but it has had no release since 2025-04-10. criterion 0.8.2 (Feb 2026) remains maintained. For CI, use instruction-count tools for stable PR checks: CodSpeed through `codspeed-divan-compat` 6.1.0 (Nov 2026), or gungraun 0.20.1 (Nov 2026, successor of iai-callgrind). Wall-clock numbers on shared CI runners are noise.

### Cited Findings
- Versions from the crates.io API on 2026-12-07 — [crates.io API](https://crates.io/api/v1/crates/divan):

  | Crate | Version | Date |
  |---|---|---|
  | divan | 0.1.21 | 2025-04-10 |
  | criterion | 0.8.2 | 2026-02-04 |
  | codspeed-divan-compat | 6.1.0 | 2026-11-20 |
  | gungraun | 0.20.1 | 2026-11-28 |

- divan setup: `divan = "0.1.21"` in dev-deps, `[[bench]] harness = false`, `fn main() { divan::main() }`, `#[divan::bench(args = [...])]`. It requires Rust 1.80+ — [docs.rs divan](https://docs.rs/crate/divan/latest).
- divan API from the author's announcement — [divan blog](http://nikolaivazquez.com/blog/divan/):
  - `divan::black_box`;
  - `bencher.with_inputs(|| ...).bench_values(...)` / `.bench_refs(...)` for per-iteration inputs;
  - `#[global_allocator] static ALLOC: AllocProfiler = AllocProfiler::system();` to count allocations and bytes (since 0.1.6);
  - counters `BytesCount`, `CharsCount`, `ItemsCount` via `.counter(...)` / `.input_counter(...)`;
  - attribute options `max_time`, `sample_size`, `types = [...]`, `consts = [...]`.
- The author's rationale: Criterion is "the current go-to Rust benchmarking library" that "works very well", and divan aims at "a simpler API while being more powerful" (generic benchmarks, allocation measurement) — [divan blog](http://nikolaivazquez.com/blog/divan/). I found no independent head-to-head comparison.
- CodSpeed with divan — [CodSpeed divan docs](https://codspeed.io/docs/benchmarks/rust/divan):
  - install with `cargo add --dev codspeed-divan-compat --rename divan`. It passes through to normal divan under `cargo bench`;
  - run with `cargo codspeed build` then `cargo codspeed run`;
  - modes are `simulation` (default, simulated CPU, deterministic), `walltime` and `memory`;
  - CI uses GitHub Action `CodSpeedHQ/action@v5` with OIDC;
  - limitation: the same benchmark can't run twice in one run;
  - the page does not mention pricing.
- gungraun — [Gungraun docs, comparison with Iai](https://gungraun.github.io/gungraun/latest/html/comparison/iai.html); [compiler-builtins PR #1033](https://github.com/rust-lang/compiler-builtins/pull/1033/files):
  - it is the successor of iai-callgrind and is based on Valgrind/Callgrind (instruction counts, Linux);
  - the library and `gungraun-runner` versions must match;
  - a `setup-gungraun` GitHub Action installs the runner and Valgrind;
  - compiler-builtins migrated from iai-callgrind to gungraun.
- binary-greedy-meshing's published numbers (Ryzen 5 5500) — [GitHub Inspirateur/binary-greedy-meshing](https://github.com/Inspirateur/binary-greedy-meshing):
  - `fast_mesh` about 100 µs, `mesh` about 700 µs per 62^3 chunk;
  - block-mesh-rs about 3 ms (about 30x slower);
  - "timings depend heavily on geometry; fuller, flatter geometry mesh faster".

### Inferences
- Standard bench inputs for a 32^3 mesher and storage, as `args`:
  - **empty** (all air, measures the fast path);
  - **full** (all solid, only the 6 outer faces are visible if neighbours are air);
  - **terrain** (fixed-seed heightmap, the realistic case);
  - **checkerboard 3D** (worst case: no merging, maximum faces, 32768/2 * 6 faces);
  - **random noise with 2 / 16 / 300 block types** (palette widths);
  - **single block edited in a large palette** (cost of `set` with palette growth, then `compact`).
- Use `ItemsCount::new(32768)` to report voxels/s, and `AllocProfiler` to catch allocations inside the mesh loop. The skill `performance-profiling` already suggests divan or criterion.
- Because divan has not been released in 20 months, `codspeed-divan-compat` (actively released) is the practical way to keep divan syntax with CI regression tracking. Alternative: gungraun on Linux CI for deterministic instruction counts with no SaaS. Windows devs can't run Valgrind locally.

### Gaps
- I did not verify whether divan is officially unmaintained. There was no release in 2025-04 to 2026-12 according to crates.io, but I did not check repo activity.
- I did not verify CodSpeed pricing or its free tier for open-source/private repos.

## Q5. Fuzzing chunk deserializers

### Takeaway
Use cargo-fuzz 0.13.2 with libfuzzer-sys 0.4.13 and arbitrary 1.5.0. Write one target that feeds raw bytes to `Chunk::decode`: it must never panic, and anything that decodes must re-encode and decode to the same blocks. Add a second structured target that builds chunks via `Arbitrary`.

### Cited Findings
- Latest versions on crates.io — [crates.io API](https://crates.io/api/v1/crates/cargo-fuzz):

  | Crate | Version | Date |
  |---|---|---|
  | cargo-fuzz | 0.13.2 | 2026-06-09 |
  | libfuzzer-sys | 0.4.13 | 2026-06-04 |
  | arbitrary | 1.5.0 | 2026-10-06 |
  | bolero (alternative harness, can run libfuzzer/AFL/honggfuzz, also as a test) | 0.13.7 | 2026-10-03 |

- libfuzzer-sys 0.4.13 has an `arbitrary-derive` feature that enables the derive support of `arbitrary` — [libfuzzer-sys 0.4.13 Cargo.toml](https://docs.rs/crate/libfuzzer-sys/0.4.13/source/Cargo.toml.orig). libfuzzer-sys 0.4.0 moved to `arbitrary` 1.0 — [libfuzzer-sys CHANGELOG](https://docs.rs/crate/libfuzzer-sys/0.4.9/source/CHANGELOG.md).

### Inferences
- Targets to write:
  1. `decode_chunk(&[u8])`: never panics, never allocates more than a bound. Check palette length ≤ 32768, bits-per-index ≤ 16, and payload length == expected for the declared bits, before allocating.
  2. Round trip: if decode succeeds, then `decode(encode(c))` gives the same blocks.
  3. Decompression (lz4/zstd) with a max-output cap to avoid decompression bombs.
- Typical decoder bugs that fuzzing finds:
  - palette index ≥ palette length (out-of-bounds lookup);
  - bits-per-index 0 or > 16 (shift overflow);
  - truncated packed array;
  - huge length prefixes that cause OOM;
  - `usize` overflow in `len * bits / 64`.
- This repo forbids `[i]` on network data and panics in `game_protocol`, so fuzzing is the enforcement check.
- cargo-fuzz needs nightly and does not support Windows MSVC well (unverified). On a Windows dev machine, run fuzz in WSL/CI, or use `bolero`, which can also run its targets as ordinary `cargo test` property tests.

### Gaps
- I did not verify the current cargo-fuzz Windows support or its nightly requirement in this session.

## Q6. Classic voxel engine pitfalls

### Takeaway
The recurring bugs are:
- truncating division on negative coordinates;
- seams and wrong AO at chunk borders (meshing without neighbour padding, or before neighbours load);
- stale async mesh results overwriting newer ones;
- edits not re-dirtying the neighbours.

T-junction cracks are real but minor for axis-aligned integer geometry. The other items in the brief have little sourcing and are listed as inferences.

### Cited Findings
- **Negative coordinates:** truncating `/` and `%` put block -1 in chunk 0 — [9minecraft guide: negative coordinates break chunk maths](https://www.9minecraft.net/tools/guides/negative-coordinates-break-chunk-maths-twice/). Correct crates use `div_euclid` / `rem_euclid` (floor toward -inf) — [roxlap-scene](https://docs.rs/roxlap-scene/latest/roxlap_scene/addr/fn.voxel_split.html); [all-is-cubes](https://docs.rs/crate/all-is-cubes/0.5.0/source/src/chunking.rs).
- **Seams / AO at borders:** the standard fix is a 1-voxel neighbour border (34^3 for 32^3, 64^3 for 62^3) used for culling and AO — [block-mesh](https://docs.rs/block-mesh/latest/src/block_mesh/greedy.rs.html); [binary-greedy-meshing](https://github.com/remorses/binary-greedy-meshing); [bevy_meshem](https://docs.rs/crate/bevy_meshem/latest/source/src/pbs.rs). Veloren had to avoid emitting boundary vertical faces twice — [Veloren greedy.rs](https://docs.veloren.net/src/veloren_voxygen/mesh/greedy.rs.html).
- **Stale async results / flicker:** examples from project issues and PRs, not established documentation:
  - ft_vox keeps the previous GPU mesh visible until the replacement commits, so a full staging ring "must cause stale rendering, not missing rendering". Superseded results are rejected by generation/revision checks — [ft_vox #177](https://github.com/gkehren/ft_vox/issues/177);
  - the same PR documents a **seam race**: neighbours remesh independently. If the edited chunk commits first, a temporary hole appears at the seam; if the target commits first, the neighbour's stale mesh still has the newly exposed face culled — [ft_vox PR #178](https://github.com/gkehren/ft_vox/pull/178);
  - VoxelWorlds tags in-flight jobs with a serial and discards superseded results, and adds a watchdog for stuck jobs — [VoxelWorlds PR #70](https://github.com/draquel/VoxelWorlds/pull/70);
  - an edit restales the seams of chunks that are pending or mid-mesh, and a Meshing chunk re-meshes when its result lands — [VoxelWorlds PR #123](https://github.com/draquel/VoxelWorlds/pull/123);
  - ft_vox validates async results against chunk *incarnation* and *revision*, so late results from unloaded or reused chunks are dropped — [ft_vox #207](https://github.com/gkehren/ft_vox/issues/207).
- **T-junctions with greedy meshing:**
  - Lysenko could not reproduce visible cracks and was "not sure that there is actually a problem", but later was "convinced that there is something to the whole T-junction thing, but it is pretty difficult to replicate consistently" — [0fps meshing part 2](https://0fps.net/2012/07/07/meshing-minecraft-part-2/);
  - commenters there attribute the cracks to roundoff, hardware-dependent and more visible with MSAA off. They note that axis-aligned integer coordinates are less affected — [same](https://0fps.net/2012/07/07/meshing-minecraft-part-2/);
  - Cubiquity notes that T-junctions between chunks are hard to fix, and workarounds hide them — [Cubiquity issue #77](https://bitbucket.org/volumesoffun/cubiquity-for-unity3d/issue/77/t-junctions-in-cubic-mesh-cause-single).
- **Greedy + AO:** merging faces with different AO gives wrong shading. Merge only when all 4 vertex AO values match — [0fps AO](https://0fps.net/2013/07/03/ambient-occlusion-for-minecraft-like-worlds/).
- **Palette growth without compaction:** Valence calls `shrink_to_fit` explicitly. Without it, palettes keep dead entries and stay at a wider bit width (or in Direct) after blocks are removed — [valence paletted_container.rs](https://raw.githubusercontent.com/valence-rs/valence/main/crates/valence_server/src/layer/chunk/paletted_container.rs).

### Inferences
- **Meshing before neighbours load:** meshing with missing neighbours treated as air creates border faces. When the neighbour arrives without a remesh, those faces stay as hidden geometry, or they flicker away when it remeshes. Possible fixes:
  - delay meshing until all 6 face neighbours are present (26 for exact AO);
  - or mesh provisionally and mark the chunk dirty when any neighbour loads.
- **Edit at a border:** editing a block at local x = 0 or 31 must re-dirty the neighbour across that face. A corner edit can affect up to 7 other chunks for AO (26-neighbourhood).
- **u16 index overflow:** worst case for a 32^3 chunk is a 3D checkerboard: 16384 solid voxels × 6 faces × 4 vertices = 393,216 vertices. That is far above 65,535, so `u16` indices overflow without splitting. Use `u32` indices or split buffers. Greedy meshing doesn't help in the checkerboard case. Add a test that meshes a checkerboard and asserts that vertex count fits the index type.
- **Z-fighting:** comes from emitting both faces between two solid blocks of different chunks, or from transparent/water faces coplanar with solid faces. Cull boundary faces with neighbour data; offset or separately-pass transparent geometry.
- **Endian / layout in serialization:**
  - postcard uses varints and is endian-independent for integers;
  - hand-packed `u64` words (bit-packed indices) must be written with `to_le_bytes`;
  - the bit layout must be pinned: whether entries can span word boundaries (Minecraft ≥ 1.16 does not span, older versions did; unverified);
  - linear index order (XZY vs XYZ) is part of the wire/disk format, so add a golden test.
- **Hashing / iteration determinism:** iterating a `HashMap` of chunks to schedule remeshes is non-deterministic, which matters for `game_sim` (invariant 5).

### Gaps
- I found no postmortem source for u16 index overflow, z-fighting or endian bugs in voxel engines specifically. The points above are analysis only.
- I did not check Pumpkin's, bevy_voxel_world's or Veloren's test suites in detail, for lack of time.
