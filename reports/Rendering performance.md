# Rendering performance: measurement, main thread, meshing, GPU

Flying fast exposed frame spikes while chunks stream in. The first cause, chunk sampling on the main thread, is fixed and measured (`reports/Debug tooling.md`, "First finding"). This report gathers the next steps from three research notes in `research_notes/Rendering performance/` (`cpu_pipeline.md`, `meshing.md`, `render_pipeline.md`). Their claims are tagged there: checked in the Bevy 0.20.1 / wgpu 30 sources of the local registry, checked on the web, or unverified estimates. Nothing in this report was measured beyond the fly runs already recorded.

## Measure first, with a benchmark that compares like with like

- `game/key` holds keys for a number of **frames**, but movement advances per 30 Hz **tick**, so a faster build flies a shorter distance per request and two runs do not cross the same terrain. `game/key` needs a duration in milliseconds (or ticks), and the flight a fixed heading.
- A std-only `cargo xtask fly-bench` replays the same flight on two builds, alternately, and prints mean / p95 / worst frame, chunks streamed and distance.
- Missing metrics, as Bevy diagnostics (they then flow into the telemetry JSONL): visible chunks, vertices and triangles, meshes skipped, upload time per frame, GPU time per pass (`RenderDiagnosticsPlugin`; pipeline statistics need `WGPU_BACKEND=vulkan` in wgpu 30). Neither Bevy nor wgpu counts draw calls.
- CI gets no timing thresholds on shared runners: deterministic work counts (quads, vertices, bytes per chunk) in tests, and divan benches in `game_voxel` compared by hand in PRs, as the crate's rules already require.
- Judge frame pacing in release or `profiling`; dev builds (`opt-level = 0` for workspace crates) multiply main-thread costs and are for finding hot spots.

## Main thread and thread pools (client and integrated server)

1. **One shared task pool in `game`.** Bevy's task pools are process-wide and sized by the first app (the client). On a 16-thread machine, client meshing and server generation share 4 AsyncCompute threads in one FIFO: a mesh can wait behind up to 128 generation jobs, so terrain appears late. Fix: a dedicated generation pool on the server (a `server.ron` setting), the client's in-flight cap derived from the pool's thread count, and stale generation jobs cancelled when the player moves on.
2. **Edits still sample on the main thread.** `remesh_now` reads 34³ blocks through `VoxelWorld::block` for each of up to 8 chunks per edit: the pattern that cost up to ~190 ms a frame in dev. Fix: the same `Neighbourhood`, and the edited chunks meshed in parallel within the frame (a scoped compute task), which keeps "chunk and neighbours change in the same frame".
3. **The Bevy `Mesh` is built on the main thread** (`to_bevy_mesh`, three `powf` per vertex). Build it in the task, with linear tints precomputed per block when appearances load.
4. **Uniform chunks:** all-air needs no task and no neighbour wait; a fully buried opaque chunk has an empty mesh.
5. **`Arc<ChunkStorage>` in `VoxelWorld`** (`Arc::make_mut` on edit): a mesh job then shares the 27 chunks instead of copying them. Determinism is unchanged.
6. **Time-budgeted uploads** (milliseconds with a running per-item estimate and a minimum rate) instead of `UPLOAD_BUDGET = 8`, and a view-direction bonus in the mesh queue's priority.
7. **Dev profile:** `opt-level = 3` for `game_voxel` and `game_worldgen` in `[profile.dev.package]`; generic closures compile at the caller's level, so the hot loops need non-generic entry points in `game_voxel`.
8. Smaller: `decode_chunk` validates the palette instead of 32,768 voxels; the server's interest order comes from a precomputed offset table.

## Greedy meshing, and what it needs first

- **Speed and size.** Published binary greedy meshers (u64 column masks) mesh a 32³ chunk with a border in about 25–100 µs, sometimes faster than one-quad-per-face, with far fewer quads. No crate handles our per-face texture layers, AO and position-hashed rotation together (`block-mesh` unreleased since 2022, `voxmesh` needs nightly): we write our own and use `binary-greedy-meshing` 0.6.4 (MIT) only as a bench baseline. It accepts 32³ chunks since 0.5.0, so the "requires 62³" remarks in `Cargo.toml` and ADR 0005 are out of date.
- **AO stays exact.** Merging only faces with identical AO at all four corners reproduces `mesh_naive`'s shading exactly (derived from `vertex_ao`); faces with uneven AO merge only into 1-wide strips, and the diagonal flip never matters on a merged quad.
- **Random rotation blocks merging.** With the quarter turn in the merge key, neighbours match one time in four, so grass, stone and dirt would barely merge. The rotation has to move to the fragment shader, computed from the world position: the integer hash ports to WGSL bit for bit (u32 wrapping), sampling uses `textureSampleGrad` with the gradients rotated the same way (otherwise mip seams), and `UV_0` carries chunk-local projected coordinates. **This changes ADR 0022's rotation amendment and needs the owner's decision.**
- **Proof of equality.** Split every greedy quad into unit faces and compare the set, and each face's attributes, with `mesh_naive` (proptest plus fixed chunks); divan benches report time, quads, vertices and bytes per chunk.
- **Vertex size.** We send 56 bytes per vertex (248 per quad with indices). Bevy 0.20's built-in mesh compression reaches 24 bytes with no shader change (chunk-border cracks to check); packed integer attributes (`Uint32x2`) with our own vertex, prepass and shadow shaders reach 8 bytes, after a short prototype.

## GPU side (Bevy 0.20 already does a lot)

- One shared, non-bindless material keeps every opaque chunk in one batch per mesh slab: one multi-draw-indirect call per pass, GPU preprocessing and GPU frustum culling (also on DX12, despite an outdated Bevy doc comment: check the "GPU preprocessing is fully supported" log line). What breaks it: a second material instance, mixed vertex layouts (compressing only some chunks), a per-chunk material. Translucent draws are sorted, one per water chunk.
- `NoCpuCulling` (0.19+) on chunk entities stops camera turns from re-extracting chunks. Dropping the CPU copy of meshes (`RenderAssetUsages::RENDER_WORLD`) keeps culling working.
- Opaque chunks are not drawn front to back: a `DepthPrepass` removes shading overdraw and the toon outlines need it anyway. Bevy's GPU occlusion culling builds on it; experimental, keep only if measured faster.
- Stage D of ADR 0022: leaves need a custom `prepass_fragment_shader` (otherwise solid square shadows); water gets `NotShadowCaster`.
- Later: cave culling (Checchi's per-chunk face connectivity, Sodium's graph), computed in the mesh task, driving `Visibility`. Far terrain must be pushed by the server (INV-18): heightfield tiles as in ADR 0016 step L1, with an ADR and a protocol bump.

## Recommended plan

Each step is one focused change, measured with the fly benchmark (release) or a divan bench, before and after.

| Step | Content | Decision needed |
|---|---|---|
| P0 | `game/key` duration in ms, `cargo xtask fly-bench`, new diagnostics (visible chunks, vertices, upload ms, GPU ms), divan bench of `mesh_naive` | — (done, see below) |
| P1 | Main thread: edits through `Neighbourhood` in parallel, `Mesh` built in the task, uniform-chunk fast paths, dev `opt-level` for hot crates | — (implemented, see below) |
| P2 | Thread pools: dedicated server generation pool (setting), client cap from pool size, stale generation cancelled | — |
| P3 | `Arc<ChunkStorage>`, time-budgeted uploads, view-direction priority, `NoCpuCulling` | — |
| P4 | Random rotation in the fragment shader (ADR 0022 amendment), identical pixels checked by screenshot | yes |
| P5 | Binary greedy mesher with exact AO merging, equality proof against `mesh_naive`, benches | — |
| P6 | Vertex compression (24 B), then a packed 8 B format if measured worth it | — |
| P7 | Toon material with depth prepass (skill `toon-rendering`), shadow cascades, stage D shaders | style choices |
| P8 | Cave culling; LOD ADR (server heightfield tiles) | ADR |

**P0 status: done (merged 2026-12-09).** `game/key {duration_ms}` (1 to 60000 ms, exclusive with `frames`), `game/look {yaw, pitch?}` (the orbit camera, hence the movement heading), `frame_times_ms` in each telemetry line, `cargo xtask fly-bench` (`crates/xtask/src/fly_bench.rs`: start, wait for an empty mesh queue, fly a fixed heading for a fixed real time, percentiles; `--compare` for two builds), diagnostics `client/mesh/vertices`, `client/mesh/triangles`, `client/chunks/visible`, `client/mesh/upload_ms` and `render/<pass>/elapsed_gpu` (`RenderDiagnosticsPlugin`, `DebugSettings::gpu_timings`, on with `debug_remote`), and `cargo bench -p game_voxel --bench mesher`. Baselines after the chunk-sampling fix:
- fly-bench, release, 40 s north at 21.7 blocks/s: frame mean 5.88 ms, p95 6.23, p99 6.53, worst 7.19, none over 33 ms; 1.31 M vertices / 0.65 M triangles uploaded, 94 chunks visible on average; GPU main opaque pass 0.22 ms.
- mesher bench (median per chunk, `mesh_naive`): flat 1024 quads 0.39 ms, noisy 4760 quads 0.94 ms, all-stone 0 quads 0.55 ms (no uniform fast path yet), checkerboard 98304 quads 12.4 ms; sampling 34³ alone 0.14 to 0.22 ms.

**P4 status: done (merged 2026-12-09, 7d18ca3).** The decision is the ADR 0022 amendment of 2026-12-09 (accepted by the owner): the mesher emits unrotated UVs and `FaceFlags::RANDOM_ROTATION`, `terrain.wesl` turns each block cell from the world position with `textureSampleGrad`. Before/after screenshots from three fixed cameras with the same content: visually identical; only isolated pixels lying exactly on block edges take the neighbouring cell's texel (0.08 % of pixels at a grazing angle), no seam.

**P2 status: server side done (merged 2026-12-09).** The server generates chunks on its own `TaskPool` (`generation_threads` in `server.ron`, 0 = a quarter of the cores, at least 1), never on the shared `AsyncComputeTaskPool`, and cancels the task of a chunk no stream retains any more (ADR 0014 amendment of 2026-12-09). The client in-flight mesh cap from the pool size came with P1.

**P1 status: implemented, measurements pending (2026-12-09).** Measured after merge (release fly-bench, 40 s, same heading as P0/P5): frame mean 5.88 ms, p95 6.29, p99 6.67, worst 13.4 (one isolated frame); upload time per frame max 0.94 -> 0.08 ms now that the Bevy `Mesh` is built in the task; vertices on screen identical to P5 (same meshes); screenshots identical to P5 apart from the animated player (0.01 % of pixels over 8 levels).
- Edits: `ChunkMeshes::remesh_now` takes all the chunks of an edit (or of a frame's server changes) and meshes them in parallel in a `ComputeTaskPool::scope` that the frame waits for (Bevy 0.20.1 `TaskPool::scope`, the calling thread helps), each task borrowing its 27 chunks from `VoxelWorld` through `Neighbourhood<&ChunkStorage>`: no 34³ `VoxelWorld::block` reads and no copy on the main thread, and the chunk and its neighbours still change in the same frame. Stale async work of those chunks is still cancelled (`MeshQueue::meshed_now`).
- The Bevy `Mesh` (`Send + Sync` as an `Asset`) is built in the task (`chunks::build_mesh`) on both paths; an upload is only `Assets::add`/`insert` and a spawn. Linear tints are computed once per block when the appearances load (`chunks::BlockLooks`), equal to the old per-vertex `powf` conversion within 1e-6 (test over 256 values).
- Uniform fast paths: `meshing::known_empty` (outside the world, or `game_voxel::mesh_known_empty`: all air whatever the neighbours, or uniform opaque with 6 uniform opaque face neighbours) gets no task, no neighbour wait and no task slot; `client/mesh/skipped` is their running total. An edited air chunk becomes paletted and is meshed again. `MeshQueue::take_ready` sorts the pending chunks once per frame and stops at the first ready chunk without a slot, so a burst of sky chunks costs no quadratic scan.
- In-flight cap: 2 × `AsyncComputeTaskPool::thread_num()` (one running, one queued per thread, so a thread finishing between frames does not idle), instead of cores − 1: on a 16-thread machine with Bevy's default pool (4 threads), 8 instead of 15.
- Dev profile: `game_voxel` and `game_worldgen` at `opt-level = 3` (root `Cargo.toml`). Generic functions compile at the opt-level of the crate that instantiates them, so a closure passed to `PaddedChunk::sample` from `game_client` ran at opt-level 0. The hot loops are now non-generic entry points in `game_voxel`: `PaddedChunk::from_neighbourhood` (the sampling loop and `Neighbourhood::block` are instantiated inside `game_voxel`) and `mesh_greedy`; what stays generic in callers is cheap (`Neighbourhood::collect`, 27 calls; `mesh_known_empty`'s closure, at most 6). `game_worldgen::generate_chunk` was already non-generic.
- To measure: fly-bench in release before/after (frame mean, p95, worst, `client/mesh/upload_ms`, `client/mesh/skipped`), a dev-build flight and a burst of edits at chunk corners (frame time per edit), and `cargo build --timings` before/after the profile change.

**P5 status: done (merged 2026-12-09).** `game_voxel::mesh_greedy` (`crates/game_voxel/src/mesher/greedy.rs`): bit-column face culling, then greedy merging per slice on (layer, flags, tint, 4-corner AO); `mesher/unit_faces.rs` proves it equal to `mesh_naive` face by face (9 fixed chunks, 2 proptests). The client meshes with it. Measured:
- bench (quads naive -> greedy): cube 6144 -> 6, flat 1024 -> 1, terraces 1477 -> 289, caves 10632 -> 2365, rough 8763 -> 8535, checkerboard unchanged; time per chunk about the same as naive (0.3 to 1.5 ms, off the main thread), so not yet the 25-100 us of published binary meshers: a later speed pass if meshing throughput ever limits streaming.
- fly-bench, release, 40 s: vertices on screen 1.31 M -> 0.80 M (-39 %), max 1.52 M -> 1.08 M; GPU main opaque pass 0.22 -> 0.20 ms; worst upload 2.34 -> 0.94 ms; frame time unchanged (mean 5.88 ms, worst 7.5 ms). Real terrain is mostly "rough" (uneven AO), hence the modest vertex gain.
- screenshots from the three fixed cameras: at most 0.05 % of pixels differ by more than 8 levels (the animated player and isolated edge pixels), no T-junction sparkles.
