# game_worldgen: local rules

Procedural world generation (ADR 0015): `WorldGenerator::with_fluids(seed, &settings, &registry,
&fluids)` (`new` for settings without courses) then `generate_chunk(pos)`, from the settings of the
game pack's `worldgen.ron`. Runs **only on the
server**: the client receives chunks and never regenerates anything. This file holds the crate's
**rules**. How each module works, and the tests, goldens and benches that pin it, is in its `//!`
doc and in [`DESIGN.md`](DESIGN.md): read the section you change first (it is not loaded
automatically), and update it in the same commit when the behaviour changes.

Bench: `cargo bench -p game_worldgen`. Map tool: `cargo run --release -p game_worldgen --example
worldmap -- --help`.

## Purity and determinism (ADR 0015)

- No Bevy, no network, no rendering (`cargo xtask deps-check`), no I/O, no clock.
- `generate_chunk` takes only `&self`: same seed + same settings + same registry = same bytes,
  regardless of order or thread. The shared state is the per-chunk-column caches
  (`ColumnCache`) and the courses, memos of pure functions of the seed (a `Mutex` held for a lookup,
  never during a computation; a `OnceLock` for the courses, computed once), and the work counters,
  which change no output.
- Randomness = position hash (`hash::column`, `hash::cell`). Salts come from a **name** written in
  `worldgen.ron` (`hash::salt`), never from a registry index. No `DefaultHasher`, no stateful RNG,
  no `HashMap` iteration (a `HashMap` is looked up, never iterated).
- Never rename a salt or a biome name: a salt fixes the terrain, and every world keeps a copy of
  these settings.
- Floats: only `+ − × ÷`, `sqrt`, `abs`, `min`/`max`/`signum`, `floor`/`ceil`/`trunc` and
  conversions. Never `sin`/`cos`/`powf`/`exp`/`ln`/`mul_add`. `clippy.toml` refuses them, the
  clock and hash maps (`#[expect]` for a map only looked up).
- One evaluator for the land (`src/fields.rs`): whatever reads the terrain's shape or climate goes
  through a `Program`, never through a second copy of the formula. A new node gets its bounds in
  `FieldGraph` first.
- `src/noise.rs` is the only module that names `fastnoise_lite`.
- Where generated content overlaps, the larger key wins (a maximum): neither the order of chunks
  nor of features may change a byte. A feature's keep test reads only its anchor's own block
  column and pure noises, never another feature (pull, never push).

## Settings and blocks (ADR 0020)

- A terrain setting goes in `worldgen.ron`, not in a constant; the code keeps the structure and the
  validation bounds.
- A world generates with the snapshot of the settings it was created with (`world.ron`, written
  once), never with the pack's current file.
- Blocks by name, resolved once when the generator is made: an invalid setting is
  `WorldGenError::Invalid`; never a panic or a hard-coded id. Only `BlockId::AIR` is fixed. A new
  rule for the settings goes in `game_content::worldgen::validate_worldgen`, never here alone:
  `content-report` and the start-up check only run that.
- The biome chooses the surface layers and the features, never the shape, to stay seamless at
  borders; but for a field that weighs it and is 0 at its border.
- Cave air stays below each column's terrain band (sealed from above): only an entrance's descent
  breaches the surface.
- A vein writes a full cube in the place of another and never a column's top block
  (`src/veins.rs`): what reads tops, supports or seals counts on it.
- Generated fluid is still (ADR 0047): no source may have a dry cell that lets it in beside or
  under it. What carves or removes blocks near the sea keeps `no_generated_fluid_can_flow`
  passing.

## Generator version and goldens

- `GENERATOR_VERSION` (`src/lib.rs`) is the version of the generator's **code**: bump it with any
  intended change of the chunks generated for the same seed and settings, a correction included
  (`moved_goldens_ask_for_a_new_generator_version` fails when goldens move without it; a change
  no golden shows needs the bump all the same). Keep the old algorithm
  behind a version switch (`SUPPORTED_GENERATOR_VERSIONS`) only if existing worlds must keep
  their land; otherwise each opens once a person agrees to a seam (ADR 0020). Changing a cave proof is a version bump.
- Any change to the shipped `worldgen.ron` that changes chunks bumps its `version`.
- Goldens (`tests/generate.rs`) are computed with the **frozen copies** in `tests/data/`: an
  intended generation change updates the copy and the goldens together. The sea, the courses, the
  entrances and the pools have theirs in `tests/generate/water.rs`, blocks and fluids, and what the
  courses make of the land in `rivers.rs` beside it: a new kind of water gets its settings in
  `worldgen_water.ron` or `worldgen_rivers.ron` and its place in the test; what lies in the rock has
  `worldgen_rocks.ron` and `rocks.rs`. Only update goldens for an **intended** change in generation or format, and flag it for human review. A mismatch on a
  single OS is float drift: investigate it, never copy it over.
- Work counts (`src/work.rs`, `WORK_GOLDEN`) are pinned like a golden: a change is either
  intended, with its reason in the commit, or a regression. A new expensive step gets its counter
  and its line in a scenario.

## Early exits and supports

- Any new pass must widen the early-exit bounds, otherwise uniform chunks become wrong (a test
  compares the exits with the full fill). Cave proofs are part of the output.
- The generator never writes a block that does not stand (ADR 0038): `tests/supports.rs` holds
  the rule, and new generated content must keep it passing.

## Performance and tools

- Before/after numbers in the commit message for any optimization; budgets in `perf/budgets.json`
  (`worldgen-*`).
- Judge a setting on the map before committing it; the map's PNGs are never committed.

## Where to look

| Area | Code | `DESIGN.md` section |
|---|---|---|
| Generator, settings, version | `src/lib.rs`, `src/build.rs`, `src/chunk.rs`, `src/tops.rs` | Scope and settings |
| Caches, position hash, draws for a piece of land, noise facade | `src/column.rs`, `src/hash.rs`, `src/pieces.rs`, `src/noise.rs` | Determinism |
| Goldens and work counts | `tests/generate.rs`, `tests/generate/`, `tests/data/`, `src/work.rs` | Determinism; Tools and performance |
| The sea and its seals, watercourses, surface rules | `src/sea.rs`, `src/courses.rs`, `src/courses/`, `src/surface.rs` | Terrain |
| Fields, climate, splines, density, biomes, early exits | `src/fields.rs`, `src/climate.rs`, `src/spline.rs`, `src/density.rs`, `src/biome.rs`, `src/places.rs` | Terrain |
| Supports | `tests/supports.rs` | Terrain |
| Features (anchors, views, pipe model, cover) | `src/features.rs`, `src/features/` | Features |
| Caves, cave biomes, decorations, entrances | `src/caves.rs`, `src/caves/` | Caves |
| Veins in the rock | `src/veins.rs` | Veins |
| Far view tiles | `src/far.rs`, `src/far/` | Far view tiles |
| Map tool, the land from above, benches | `examples/worldmap.rs`, `examples/worldmap/`, `src/overview.rs`, `benches/` | Tools and performance |
