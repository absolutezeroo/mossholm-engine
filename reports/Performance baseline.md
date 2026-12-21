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

## What to work on, in order (each measured before and after)

1. **Video memory and meshes far away**: the packed vertex format planned as P6 step 2 (28 bytes to 8 to 12: about ÷2.5), then a far-field LOD (P8, its ADR: server heightfield tiles or coarse meshes) so that 32 chunks need not be full meshes; meanwhile, chunks no camera path reaches underground need not stay meshed.
2. **The client's main-thread CPU at 32 chunks**: a trace (`bevy/trace_chrome` in a profiling build, a short flight) to name the systems; the suspects are per-frame work over the ~11,000 chunk entities (visibility, the sight walk, transforms) and the integrated server competing for the cores.
3. **The meshing regression (×2 since P5)**: find the cause (light per vertex, shapes, the cutout split) in the bench before optimising; it slows the world filling in when flying.
4. **Cold generation (×7 since the trees)**: the trees' view builds the 3×3 chunk columns' full terrain (density lattice included) where heights and biomes would do; and the caves' warm cost.
5. **Light arrivals with many emitters on the main thread**: off the thread, or budgeted, if a trace shows them.
6. **The load test** (`cargo xtask load-test`), still to run on this state: the server's capacity verdict (F08) waits for it.
