# Performance baseline (2026-12-21)

The state of performance after the light, the trees, the caves (C1 to C10), the characters and the ground-reaching streaming, measured before any new optimisation: what costs, where, and in what order to work on it. The last measurements before this were those of `reports/Rendering performance.md` (2026-12-09), before all of these.

## How it was measured

- **Benches** (release, divan, `cargo bench -p game_worldgen --bench generate`, `-p game_voxel --bench mesher`, `greedy`, `light`), run once while another agent session compiled (discarded) and once with it idle (the numbers below).
- **Flights** (`cargo xtask fly-bench`, `--profile profiling` with `debug_remote`): a fresh world `bench-42` each run, noclip, fly speed level 4, the client asking a view distance of **32 chunks** (the extreme the owner asked for), 40 s north. Three flights over the surface (`--rise-ms 6000`), one under it (`--rise-ms 0 --descend-ms 4000`, at y −111). The game runs with its integrated server, so the client and the server share the machine.
- `fly-bench` could not run since the title's menus (step M0): it waited for a player that never came. It now opens its world through the menus (with cheats allowed: the host flies only there), runs on worlds and a `server.ron` of its own, and gained `--fresh`, `--noclip`, `--fly-speed`, `--descend-ms` and `--view-distance` (the client's debug channel gained `game/fly`).

## Generation (server, per chunk, release)

| Bench | Median | Before | Note |
|---|---|---|---|
| `surface` (warm, shipped pack) | 0.14 to 0.59 ms | 0.13 ms (P0, no caves) | the dearer chunks have caves under them |
| `surface_cold` (first chunk of a chunk column) | 3.1 to 4.8 ms | 0.43 to 0.66 ms (before the shipped trees) | **×7**: a tree's view needs the 3×3 chunk columns' terrain |
| `forest_cold` | 3.3 to 4.2 ms | 3.2 to 4.1 ms (W5) | unchanged |
| `caves` (warm, shipped pack) | 1.0 to 1.3 ms | 0.49 to 0.73 ms (frozen file, C4) | biomes, decorations, the reach window |
| `uniform` | 10 ns to 8.5 µs | — | the exits work |

## Meshing and light (client, per chunk, release, off the main thread except arrivals' light)

| Bench | Median | Before | Note |
|---|---|---|---|
| naive, `noisy` | 1.95 ms | 0.94 ms (P0) | **×2**, cause not found yet |
| naive, `flat` | 0.79 ms | 0.39 ms (P0) | ×2 |
| greedy, `rough` | 2.67 ms | 0.3 to 1.5 ms (P5) | ×2 |
| sampling 34³ | 0.12 ms | 0.14 to 0.22 ms | not the cause |
| light, a surface chunk arriving | 0.23 ms | — | on the main thread |
| light, a canopy chunk arriving | 0.71 ms | 0.70 ms (L4) | |
| light, a chunk of 100 torches arriving | 3.4 ms | — | a hitch on the main thread |
| light, a chunk made only of lamps | 18.8 ms | — | the worst a hostile server can send |

## Flights at a view distance of 32 chunks

| Flight | Frame mean | p50 | p95 | p99 | Worst | > 33 ms | Distance | Visible chunks | Vertices resident |
|---|---|---|---|---|---|---|---|---|---|
| surface 1 | 16.4 ms | 16.4 | 19.5 | 22.3 | 27 ms | 0 | 1,633 (stalled on chunks) | 1,219 | 32 M (last) |
| surface 2 | 13.7 ms | 13.8 | 17.4 | 21.0 | 103 ms | 1 | 3,474 | 1,153 | — |
| surface 3 | 15.7 ms | 15.4 | 20.8 | 22.7 | 30 ms | 0 | 3,474 | 1,015 | 48 M mean, 56 M max |
| underground (y −111) | 9.7 ms | 9.4 | 13.9 | 16.4 | 26 ms | 0 | 3,474 | 32 | 61 M mean, 71 M max |

- **GPU**: 3.5 ms a frame over the surface (main opaque pass 1.4, early prepass 0.6, uniform allocation 0.6, bin unpacking 0.3), 0.6 ms underground. Not the limit.
- **CPU**: the frames are 10 to 16 ms while the GPU passes and the render world's CPU passes take a few tenths of a millisecond: the main world's systems (and the integrated server's thread beside them: 63,000 chunks loaded after 40 s) are the cost. No trace yet says which.
- **Cave culling works**: 32 visible chunks underground against 1,000 to 1,500 over the surface.
- **Video memory is the wall at 32 chunks**: 48 to 71 million vertices resident, at 28 bytes each plus their indices, about 1.6 to 2.4 GB for the terrain meshes alone; more underground (cave walls are meshed even when hidden). A 4 GB card cannot hold it.
- The first flight stalled on chunks not loaded yet (noclip still stops at an unloaded chunk): compare flights of equal distance only.

## Step 1a done: the packed vertex (2026-12-21)

ADR 0022 amendment of 2026-12-21: a terrain vertex is one `Uint32x3`, 12 bytes instead of 28, unpacked by the terrain's own vertex shaders; the normal, the UV and the tint (a table by block id) are derived on the GPU. Same flights as above (fresh `bench-42`, noclip, fly speed 4, view distance 32, 40 s north), the old build (`434ce4b`) and the new one alternated, two flights each:

| Flight | Frame mean | p50 | p95 | p99 | Worst | > 33 ms | Vertices resident (last) | Main opaque pass (GPU) |
|---|---|---|---|---|---|---|---|---|
| before 1 | 13.2 ms | 12.5 | 19.9 | 28.3 | 42 ms | 7 | 24.1 M | 1.02 ms |
| after 1 | 17.2 ms | 17.1 | 21.3 | 27.2 | 34 ms | 2 | 48.9 M | 1.18 ms |
| before 2 | 13.6 ms | 13.9 | 18.1 | 20.1 | 28 ms | 0 | 32.5 M | 1.58 ms |
| after 2 | 14.0 ms | 14.4 | 18.1 | 23.6 | 49 ms | 2 | 32.6 M | 1.50 ms |

- **Frame times**: unchanged within the spread between flights of one build (the frame is CPU-bound, step 2 below); the resident vertex count differs between flights by up to ×2 (how far streaming got), so compare the second pair, which held the same 32.5 M vertices.
- **Video memory** (computed from the layout, `get_vertex_size()` tested at 12): 32.6 M vertices take 391 MB instead of 913 MB, 49 M take 587 MB instead of 1.37 GB: −57 % of the vertex data. Indices (`u32`, 1.5 per vertex) are unchanged: 6 bytes a vertex.
- **Image**: four fixed cameras on a seed 42 world, before and after: the terrain is the same to the pixel or within 4/255; leaves differ in their self-shadow texels (the cutout shadow pass now turns leaf textures as the main pass does) and the player by its idle animation.

## Video memory: half of it was empty (2026-12-24)

The game filled an 8 GB card after a minute of flight at view distance 32 (other programs held up to 3 GB) and closed. Same flights as above (fresh `bench-42`, noclip, fly speed 6, view distance 32), on Linux with an RTX 3060 Ti, the card's memory read with `nvidia-smi` and wgpu's own account with the new `game/memory`:

| Moment | Vertices | In use | Taken from the card, before | After |
|---|---|---|---|---|
| flying, chunks still arriving | 91 M | 1.9 GiB, then 1.6 | 3.5 GiB | 1.9 GiB |
| all 32 chunks loaded | 130 to 133 M | 2.7 GiB (mesh buffers), then 2.2 | 4.7 GiB | 2.5 GiB |

- **Half-empty blocks**: a full mesh buffer was exactly 128 MiB, wgpu makes a vertex buffer a few bytes longer, and it takes the card's memory in blocks of 256 MiB: one buffer a block. The buffers are now trimmed and the blocks their size (`terrain::slabs`).
- **Indices in 2 bytes** where they fit (ADR 0022 amendment of 2026-12-24): 584 MiB became 296 at 91 M vertices.
- Frame times are the same (mean 16.7 ms in both flights while chunks arrive).
- **What is left**: the vertices doubled since 2026-12-21, and the cutout ones (leaves) are half of them, nearly all in one layer of chunks. Leaves drawn more simply far from the player are the next saving. Nothing bounded the memory on a card with 4 GB or less that day, where 32 chunks do not fit; since the second audit (CLIENT-01) the view distance goes down past `video.memory_limit_mib`.

## Where the main thread goes (2026-12-21, `fly-bench --profile`)

A profiling build with `bevy/trace` (per-system spans, `game/profile`), view distance 32, noclip, 20 s north over a world already streamed (`bench-42`, 9.8 M vertices resident; spans cost a little, so the frame times of this build are not comparable with the others: mean 10.1 ms, p99 18.2 ms). Milliseconds per frame, the `update` span 10.7 ms:

| ms/frame | System |
|---|---|
| **4.48** | `game_client::terrain::sight::hide_unseen_chunks` (cave culling's walk) |
| 4.40 | `bevy_render::run_render_schedule` (the render world, its own systems inside) |
| 1.81 | `bevy_render::renderer::render_system` |
| 1.33 | `game_client::net::world_sync::apply_world_messages` (arrivals, budgeted) |
| 0.93 | `submit_pending_command_buffers` |
| 0.19 | `game_client::terrain::meshing::run_meshing` |
| 0.36 | every integrated server system together (`collect_generated` 0.19) |

- **Cave culling's walk is the client's largest cost**: 40 % of the main thread while flying. It walks every reachable chunk again whenever the camera changes chunk, a connectivity changes or chunk entities change, and while streaming chunk entities change every frame. Fix first (ROADMAP Perf, the main thread): walk only when the camera changes chunk or on a budget, or update incrementally.
- The render world and the GPU submission take about 7 ms of the frame together; the shadow and outline passes leave the base game (the owner's decision of 2026-12-21) before they are measured again.

## What to work on, in order (each measured before and after)

1. **Video memory and meshes far away**: the packed vertex format planned as P6 step 2 (28 bytes to 8 to 12: about ÷2.5), then a far-field LOD (P8, its ADR: server heightfield tiles or coarse meshes) so that 32 chunks need not be full meshes; meanwhile, chunks no camera path reaches underground need not stay meshed.
2. **The client's main-thread CPU at 32 chunks**: a trace (`bevy/trace_chrome` in a profiling build, a short flight) to name the systems; the suspects are per-frame work over the ~11,000 chunk entities (visibility, the sight walk, transforms) and the integrated server competing for the cores.
3. **The meshing regression (×2 since P5)**: find the cause (light per vertex, shapes, the cutout split) in the bench before optimising; it slows the world filling in when flying.
4. **Cold generation (×7 since the trees)**: the trees' view builds the 3×3 chunk columns' full terrain (density lattice included) where heights and biomes would do; and the caves' warm cost.
5. **Light arrivals with many emitters on the main thread**: off the thread, or budgeted, if a trace shows them.
6. **The load test** (`cargo xtask load-test`), still to run on this state: the server's capacity verdict (F08) waits for it.
