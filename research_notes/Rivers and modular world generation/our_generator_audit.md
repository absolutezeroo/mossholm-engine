# What is fixed in our generator, and what rivers would touch

Read-only audit of 2026-12-22 at `92808d2a`, by a subagent; nothing was run. **WG** = `crates/game_worldgen/src`, **GC** = `crates/game_content/src/worldgen`, **GS** = `crates/game_server/src`. "(inferred)" marks reasoning, not something the code states. Defects 1 and 3 were read again in the code and hold.

## Key points
- `ColumnSampler::sample` (WG/column.rs:124) is the one choke point for shape. `chunk_column`, `exact_column`, `estimate` and `beside`'s outer ring all use it. A carve that changes the `Shape` returned there propagates to tops, seals, cave limits, features and tiles. Only `height_bounds` (column.rs:175) is derived separately.
- Fluid has no such choke point. One global `sea_level` is read in about 10 places (section C).

## A. Decided in code, not data

| Decision | Where | What assumes it |
|---|---|---|
| Exactly 6 noises; climate = 4 values | GC.rs:179-190, WG/climate.rs:35-59 | validation, `Climate`, worldmap |
| Noise type is always OpenSimplex2 fBm | WG/noise.rs:24-28 | goldens |
| Spline inputs are the 4 climate values; one input per spline; no nesting | GC.rs:225-246 | `ClimateSpline`, column.rs:74-90 |
| Only two splines: `base_height`, `roughness` (y ≥ 0) | GC.rs:212-218, 390 | column.rs:101-104 |
| Splines are monotone (Steffen) | WG/spline.rs:21-72 | bounds = control-point range (spline.rs:79) |
| `surface = floor(base + detail × roughness)` | column.rs:125-130 | `height_bounds` |
| `amplitude = roughness² × scale`; `density = surface − y + 0.5 + amplitude × noise` | density.rs:61-86 | band = surface ± reach; everything above air, below solid |
| Lattice 4×8×4 | density.rs:41-44 | cave terms, region mask (caves.rs:55), cave proofs, 16-block minimum wavelength (GC/caves.rs:38) |
| Biome = nearest box in temperature/humidity/erosion, not continentalness; `u8` index | biome.rs:70-91, GC.rs:289 | no ocean or beach biome is possible from data |
| Biome never shapes terrain | biome.rs:1-3, AGENTS.md | gentle-border test (tests/generate.rs:389) |
| Layers: top, filler, default, by depth under air | lib.rs:594-614 | exits use `surface_depth`; no strata or slope rule |
| Shore if height ≤ `sea_level + 1` | lib.rs:727-742 | features' `ground` |
| All terrain air ≤ `sea_level` is sea | sea.rs:117, 145-166 | stillness proof |
| Caves stay `clearance` below their own column's band | caves.rs:383 | tops never change; features and spawn are safe |
| Cave biome chosen from temperature, humidity, depth below `Column::height` | caves.rs:801-815 | |
| Entrance stays inside one chunk column; max 64 legs, min run 6 | entrances.rs:28-30, 222-243 | no neighbour reads |
| Feature anchor = `height + 1`, or `max(height, sea_level) + lift + 1` | features.rs:530-537 | `up`, features.rs:285-291 |
| Stem reach ≤ 10, total reach ≤ 32 | GC/features.rs:29-36 | 3×3 anchor view |
| Floor lies at the world bottom | lib.rs:155-163 | |

Already data: `sea_level`, `surface_depth`, blocks, noise parameters, spline points, density scales, biomes, features, caves.

## B. Pipeline for `generate(pos)` (lib.rs:450)
1. World-bounds exits: air (470), deep stone (481).
2. `column_data` → `ColumnData {columns: Column{height, biome, climate}, shapes, lattice, solid_up_to, highest}` (column.rs:51, 186). Cached.
3. Above its own `highest`: reads the **3×3 ColumnData** (493-508), then the air exit.
4. `seals` ← `beside` (656-703): reads a **one-block ring outside** through 2D samples.
5. `entrance` → `Tube`, own chunk column only. `Caves::chunk` → `CaveChunk` or a proof of no cave.
6. Per-column deep exit (526).
7. `feature_view` → `FeatureView`: anchors of the **3×3 chunk columns**, each through `exact_column` plus `breached` (which can sample the neighbour's ColumnData). `dither` reads the biome up to 16 blocks away.
8. `fill_chunk` (564): terrain and layers + `Wet` marks → paste features → `Caves::apply` (pools close cells, carve, decorate) → `sea::layer`.

There are 7 FIFO caches (default 1,024 entries), each behind its own mutex (column.rs:237-300). `final_tops` generates vertical chunks for breached columns (333-402).

## C. What a carve plus inland water breaks

**Lowering the terrain**
- `min_height` becomes too high. Wrong results at the deep exit (481), the seals gate (518), the pools' `beside` gate (631) and the `OutOfWorld` check (205).
- `solid_up_to`, `highest`, lattice range, band and cave limit follow only if `Shape` itself is carved. A carve applied later in `fill_chunk` breaks all of them, plus `Column::height`, the sky (`column_tops`), anchors and spawn.
- The density band can still put overhangs or holes in banks, so amplitude must go to about 0 near water (inferred).

**Water above sea level**
- `Sea::below`, `over_air` and `mark` take one level. The three air exits (472, 506, 540) call `over_air`, so lake or river water in a chunk with no terrain is **lost**.
- `Wet::set` masks by that level. `sea::layer` accepts several fluids but no cell marked twice.
- `seal(own, beside, level)` returns no limit above the level (sea.rs:183), and `near_sea` skips seals when `y_min − 16 > level` (lib.rs:514). A cave can then open onto a neighbour's deeper bed.
- `Tube::meets_sea` checks only up to `level` (entrances.rs:166), so an entrance can be sited in a riverbed and drain it.
- Stillness (INV-33): two adjacent columns with different water levels put a source beside dry air, and it flows. This needs level reaches with solid steps, or an explicit exception. The server **never scans generated chunks** for owed flow (GS/world/acquire.rs:233), so a leak would stay frozen until an edit or content change.
- Pools: `beside` follows a `Shape` carve, but nothing keeps a pool away from river water.
- Features: `above_sea` and the lift use `sea_level` (features.rs:463, 531). Shipped trees avoid the sea because their `ground` excludes shore blocks. An inland bed keeps grass, so **trees would grow underwater**.
- Shore: an inland bed gets the biome's top block.
- Far tiles: `sea_over` (far.rs:75) serves both paths and shows the bed, not the water. Levels ≥ 2 use `estimate` (GS/far/build.rs:39) at 4+ block spacing, so narrow rivers alias.
- Spawn: `sea_surface()` is the only wet test (GS/world/spawn.rs:114-132), so players can spawn underwater inland. `prefill` uses the same function.
- worldmap: `underwater = height <= sea_level` (examples/worldmap.rs:273).

No change needed: sky prediction (reads tops) and GS/far/edits.rs (reads live fluid layers).

## D. Settings: versions, snapshot, merge, caps
- `version` in `worldgen.ron` (shipped: 14), `GENERATOR_VERSION` = 1 with a supported list (lib.rs:59-63), `WORLD_FORMAT_VERSION` = 3 (GS/world/folder/meta.rs:28).
- `world.ron` stores the base text and the fragments **verbatim**, plus an FNV-1a hash (meta.rs:60-69, 437). It is written once.
- On open (meta.rs:319-419), refused for: different game pack, hash, algorithm, explicitly set seed or cheats, or parsed base settings that differ from the pack's **current** file. Packs' current fragments are never compared; the world's own are re-merged.
- Merge (GC/fragments.rs:62-203) covers only biomes, programs, kinds, placements and `disable`. Names must be in the pack's namespace. A placement with an existing salt replaces it. Two packs touching one salt is an error naming both.
- **No fragment can touch** noises, splines, density, sea, caves, floor or blocks, nor edit or remove a biome.
- Caps: 256 biomes, 16 octaves per noise, surface depth 32; caves 8 terms and 32 octaves total, 8 pool families; features 64 kinds, 64 placements, 65,536 cells per chunk column. **No total octave budget for climate, detail or density**; terrain height is bounded only by `OutOfWorld`.

## E. Start-up
- Order (GS/main.rs:124-157; same in `crates/game/src/integrated.rs:556-660`): `load_content` → `open_world` → `open_world_store` → `generate_world` → `insert_into` → socket.
- `generate_world` (GS/startup.rs:375-405) builds **two generators**: one for chunks, shared by `Arc` across the generation pool, and one for far tiles. Both need the same `Arc<GlobalMap>`.
- Natural place: top of `generate_world`, where `world.dir`, seed and settings are available. Other `WorldGenerator::new` callers: `examples/prefill_world.rs:96`, worldmap, far_tiles, benches and many tests.
- The generation pool does not exist yet (built at the first task, GS/world/generation.rs:7). `prefill.rs` shows scoped threads. Existing synchronous start-up work: the spawn area, 203 chunks at the default radius 3.
- Persistence:
  - `refuse_foreign_files` (folder.rs:465) rejects a map written before `world.ron`.
  - The missing-content backup lists only `world.ron` and the database (missing_content.rs:420-427).
  - A crash between `world.ron` and the map leaves `created = false`, a case ADR 0016 does not cover.
- Solo: the work runs on the server thread, so the client does not freeze, but time to play grows by the full cost. `Progress` has only `Started`/`Failed` (integrated.rs:396), and a stop request waits for generation to finish (135).
- Cost estimate: the budget note gives 0.30-0.48 ms per 1,024 estimates, so 1.05 M nodes ≈ 0.3-0.5 s single-threaded, and about 4× that at 1/32. Routing not included.

## F. Tests and budgets
- **Should not move** if the current formula is re-expressed as data and evaluated in the same float order: `GOLDEN`, `TREE_GOLDEN`, `CAVE_GOLDEN` (tests/generate.rs:98, 175, 240). Rivers should be optional, with a fourth frozen file. Any byte change for the same settings needs a `GENERATOR_VERSION` bump.
- **Must be extended**
  - WG/sea/tests.rs: `no_generated_fluid_can_flow` asserts `y <= level`; also the exits, seal and far-tile tests.
  - WG/lib.rs: `early_exits_agree…`, `a_column_alone…`, `an_estimate_agrees…`.
  - WG/column.rs: `bands_stay_within_the_bounds` (pins ±146).
  - WG/far/tests.rs: estimate error ≤ 2 mean, 32 worst.
  - `MAX_STEP` 60 and `GENTLE_STEP` 4.
  - Pools, entrances and `tests/supports.rs`.
  - GS: `a_generated_coast_never_flows`, spawn, sky and folder tests.
- `WORK_GOLDEN` (generate.rs:616): needs new counters and a river scenario. Existing rows must stay when rivers are off.
- Budgets (perf/budgets.json): `worldgen-surface-cold` 1500 µs, **already in debt at 2100**; `-warm` 1000; `-caves` 2000; `far-tile-estimated` 1000; `far-tile-exact` 6000. A map-compute bench is missing. The benches use the shipped settings, so shipping rivers moves them.
- INVARIANTS: 09, 15, 21 (already names the global map), 22, 33.

## G. worldmap
- Layers: biome, height, 4 climate values, trees, slice, section.
- Options: seed, center, size, scale, y, out, worldgen, census, layers, climate, entrances, content.
- Missing for rivers: water level, drainage or accumulation, lakes, distance to river, wet surface, a whole-world view.
- Missing for modders: fragments (below), roughness/amplitude/base layers, a two-settings diff. Neither `--worldgen` nor the default path merges anything.

## H. Defects noticed
1. **Mod biomes cannot win inside a shipped box.** Fragments are appended (fragments.rs:179) and ties go to the first listed (biome.rs:84). The shipped mountains box covers all temperature and humidity for erosion −1 to −0.5, so a mod biome there never appears.
2. **`OutOfWorld` is detected after `world.ron` is written** (folder.rs:374 vs startup.rs:378), leaving a world that can never open. `validate_worldgen` does not check it.
3. **Extreme spline values can pass the bounds check in release** (inferred). `y` is only checked finite (GC.rs:386), and `height_bounds` does unchecked i32 arithmetic. With base and roughness near ±1e30 the bounds wrap to about (1, −2) and are accepted; dev builds panic. Fix before mods define shape.
4. **Any value change in the game pack's `worldgen.ron` locks every existing world**, although its snapshot could still generate (meta.rs:363). Mod fragments do not have this effect.
5. **Fragments are never checked off-game**: neither `content-report` (examples/content_report.rs:167) nor worldmap (`load_content`, 742) merges them, though worldmap's doc says it loads "as the server loads them".
6. A world whose snapshot names a removed mod's block is refused by `open_world` before the missing-content consent flow runs.
7. A pack cannot override a placement another mod added, even if it depends on that mod (fragments.rs:157-185).
8. worldmap draws ground exactly at `sea_level` as underwater; the generator does not. Its module doc also omits `slice` from the layers that generate chunks.
9. ADR 0016 still points to ADR 0017 for water; ADR 0047 supersedes it.
