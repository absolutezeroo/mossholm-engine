# Mossholm · World generation and exploration

Engineering review and implementation brief · [e0ce294c](https://github.com/absolutezeroo/mossholm-engine/tree/e0ce294c60dc8b077d8fe64a99c9590b89c8b7da) · generator 3 · Survival settings 22

## Decision

Keep the generator. First establish how often a player can leave spawn, read the terrain, choose a promising direction and return with something useful. Then spend one content iteration on the surface. Defer a general structure system until a specific landmark has proved valuable.

The strongest design is that water has a destination across a whole world, while individual chunks can still be requested independently. The main uncertainty is local. A sea can look convincing at continental scale while a player walks for ten minutes over the same ground. No freshly rendered seeds, timings or player runs were available for this review. Counts below describe the base file before pack fragments.

## Evidence at the reviewed revision

Paths and line numbers refer to the pinned tree above. Recheck them when taking a ticket.

| Area | Evidence | Consequence |
|---|---|---|
| Terrain | `content/mossholm_survival/world/worldgen.ron` lines 29–221 and 397–421 combine base height, detail × roughness and sea relief. Shape height is clamped to −160…160 and overhang amplitude to 0…32. | Preserve continuous shape across climate boundaries. Those bounds describe inputs, not the highest and lowest reachable blocks. |
| Regions | Lines 424–561 define 11 land and 8 marine biomes. Marine depth bands split at 32/33. `crates/game_worldgen/src/biome.rs` chooses the nearest climate box, then the smaller box and declaration order on ties. | Check pack overrides for regions lost to overlap. A declared biome can have very little playable area. |
| Surface | Lines 326–388 give five named rules to seas and one to river beds. Seven land entries use grass as their default top, including savanna, jungle and dark forest. Jungle already has a mud shore. | Ground identity is a promising, cheap experiment. Trees, tint, shores and plants still differentiate these places. Similarity needs a blind visual check. |
| Rivers | `src/courses.rs`, `courses/channel.rs`, `courses/settle.rs` in game_worldgen handle drainage, bends and settled fluid. Lines 225–268 of the pack set scatter 1, blend 24, empty bed and bank curves, fall_from 4. | Empty curves select defaults. Test existing curves before extending R4b. Preserve the course graph and fluid invariants. |
| Vegetation | The features section starting at line 570 includes 17 placements and 19 scatters, including understory, giants, kelp and ice. `src/features.rs` derives anchors locally from stable cells. | Compare gaps and traversability. Adding density everywhere risks a wall of foliage and more expensive chunks. |
| Underground | Lines 1823–1969 define mossy, dripstone and crystal caves, entrances, lava and water pools. `src/caves.rs` protects the surface and fluid seal. | Verify useful routes, safe descents and sightlines in actual blocks. A cave can contain much air yet be hard to navigate. |
| Mining | Lines 1979 onward contain seven vein definitions for coal, copper, iron and gold, including desert gold and two regional lodes. `src/veins.rs` reconstructs crossing veins independently. | Compare reachable exposure to total ore. The estimate in `docs/specs/veins.md` used a Python model without caves on seed 42. It cannot settle the balance of today's game. |
| Spawn | `crates/game_server/src/world/spawn.rs` searches dry estimates around origin up to 4096 blocks in steps of 32, then inspects local tops including fluid. `session/placement.rs` handles later obstacles. | The nearest clear column can be isolated. On search exhaustion the code falls back to origin or the top there. Test forced all-water and crowded cases before changing behavior. |

## Where measurements can mislead

1. **World centre and spawn differ.** Record the server's final feet and initial view for every run. Compare an origin atlas with a spawn atlas only when their coordinates agree.
2. **An entrance count depends on chunk boundaries.** In `crates/game_worldgen/examples/worldmap/census.rs`, entrances collects breached columns per horizontal chunk and reports a mean. Two holes can merge into one record and one hole can yield two records. A mean can be solid. Keep this useful locator and add a distinct measurement below.
3. **A passing golden protects a particular input.** `tests/generate.rs` freezes fixtures, checks hashes, order and concurrency, and validates shipped settings separately. Add a small observational report on the merged shipping pack. Keep the frozen tests.
4. **Historical timings have a scope.** The R3 notes in `docs/specs/worldgen.md` report about 2 ms for a cold chunk near a course, about 50% more than before that change. Hardware, code, settings and workloads matter. Do not copy this number into a release gate.
5. **Preview is selective.** `src/overview.rs` samples 2D fields. Use it for coast and drainage. Use sections, real chunks and client captures for caves, thin features and near/far transitions.

## Work order

Each ticket is independently reviewable. Budgets and sample sizes below are proposed starting points. Record the baseline before setting acceptance bands.

### WG-01 · P0 · Establish a repeatable atlas

Run the attached helper from repository root with Python 3.9+, Git and the repository's Rust toolchain. Use a fresh output directory for each run. Its default centre is the origin.

```sh
python WORLDGEN_ATLAS.py --dry-run
python WORLDGEN_ATLAS.py --seeds 42,7 --out target/atlas-base
cargo test -p game_worldgen
```

The helper invokes existing commands, stores stdout, stderr, exit status, revision, dirty flag and base RON digest. Wall times include Cargo. Use a clean checkout and record active fragments, machine, profile and toolchain separately. Read global/report.md, then compare local biome, height, trees, section, slice at Y −80 and oblique view. Climate, entrances and census are text. A radius of 2 over layers −8 through 4 samples 325 chunks. For alternate settings use the existing comparison path.

```sh
cargo xtask world-report --seeds 42,7 --against trial.ron --out target/atlas-compare
```

Repeat one seed with `--center X,Z` using measured block coordinates. Use `--center=-120,300` for negative X with the helper. Capture a mountain pass, forest edge, confluence, coast and cave mouth in game with matched position, yaw, weather, FOV and time. Keep a second set of ordinary locations picked before seeing the maps. A handpicked gallery alone gives a biased result.

**Done when** the same settings reproduce the same block evidence, the reviewed scenes have relocatable coordinates and the slowest or least convincing cases have a named owner. Report visual judgments separately from hashes.

### WG-02 · P0 · Measure playable starts

Add a diagnostic at the server or integration-test boundary. Keep game_worldgen independent of server, Bevy and player rules. Reuse actual spawn selection. Record whether dry search and local clearance exhausted their candidates. Compute a bounded walk using the real movement rules, including headroom, step, fall and swimming constraints. Give the player bot only ordinary observations. Keep an omniscient route search separate to diagnose failures.

- Start with 42 and 7, then 30 fixed unseen seeds. Keep failures even when a later version moves the spawn. Tag natural islands, cliffs, dense canopy and hostile starts.
- Measure dry footing, reachable area at 64 blocks, path cost to usable wood and stone, first craft and first shelter before dark. Record unavailable resources, timeouts, bot errors and deaths separately. Resolve resources through the active recipes and pack rules.
- Replay a failure with identical settings and reduced danger if supported. Separate poor terrain access from predators, darkness and navigation. Never score a bot crash as terrain failure.
- Include all-water and entirely covered synthetic packs. Define a documented fallback per scenario. Avoid forcing every survival seed into a forest.

**Done when** every failure has seed, final feet, action trace, cause and replay command. Any reproducible invalid body placement in normal Survival blocks release. Treat scarcity as a design decision. If real starts consistently fail, compare a bounded ranking of already valid candidates on new worlds only. Preserve existing spawn and return behavior.

### WG-03 · P0 · Count mouths and usable caves

In the map tool, label 4-connected components of breached XZ cells across chunk borders. Add a one-cell halo, mark components touching the outer survey edge as censored and report them separately. Select an actual breached cell nearest the component centre with a stable X,Z tie break. This counts surface openings. For each, use a separate bounded 3D traversal with body clearance, then test a return route. Two openings may reach one system.

**Fixtures** include one split mouth, two mouths in one chunk, diagonal contact, a ring whose centre is solid, negative coordinates, a clipped edge and a one-way shaft. Translating an interior fixture across a chunk boundary must preserve counts. Keep the existing command output stable for consumers.

Report walkable depth, first junction, returnability, visible ore faces adjacent to reachable air and unique exposed ore blocks. Count visibility from a real camera separately. Break down by depth, host biome and distance travelled. Track blocks obtained per tool use. Distinguish an exhausted search budget from a sealed cave.

### WG-04 · P1 · Make the land readable at eye level

Build a pack-only trial using existing surface predicates and coherent patches. Start with two neighbouring landscapes. In birch woods, let sparse gravel appear on exposed rises. In dark forest, let pockets of podzol continue into the understory. Keep grass across the shared edge. Use existing block IDs and validate support and soil rules for every affected plant. Start with a low coverage and an unchanged control.

Show paired views looking down, then at the horizon, with identical lighting and no labels. Ask which biome the player thinks they are entering and which way they would travel. Retain the change only if ground cues help recognition without visible borders, lost trees, excessive noise or broken spawn rules. Record surface coverage and tree survival before and after.

### WG-05 · P1 · Give rivers different journeys

Use R4b as the implementation home. First compare the shipped smooth profile with a broad floodplain and a narrow rocky cut as separate settings files. The current width curve already grows with drainage. If both alternatives work in different contexts, propose selecting or blending a profile continuously from relief and drainage. Avoid switching profiles at a biome ID boundary.

At the same source, bend, junction and mouth, check bank height, walkable crossings, water steps, floating edges, dry bridges of land and distant visibility. Re-run settled-fluid tests and a cold generation benchmark. If a global profile wins everywhere, keep the simpler pack change.

### WG-06 · P1 · Give one region a memorable route

Prototype a single **split ridge**. Two exposed stone shoulders frame a low pass above a stream. From the first shoulder the player sees a second landmark on the opposite bank. A short detour below the pass reveals an existing cave mouth when one is present. Start by locating naturally occurring candidates offline and testing the walk. Never promise a cave from a 2D estimate.

Only after a successful playtest consider a bounded placement rule. Use stable regional ownership, independent salts, finite footprints and deterministic overlap selection. Reject unsupported sites, blocked channels, breached seals and terrain outside the world. Assemble each chunk independently. Avoid runtime scans for generated neighbours. Test creation order, negative borders, missing support and conflicts between packs. Leave a general structure editor for a second proven use case.

## Release evidence and safeguards

- Compare baseline and candidate at identical world coordinates and separately at each version's actual spawn. Freeze the seed list before tuning. Report raw failures and median and p95 over repeated measurements. Use a larger nightly sample for tail claims.
- Separate whole-world course construction, cold and cached chunks, river and dry land, dense vegetation, deep caves, estimated far tiles, compressed bytes and server tick time. Record repeated release builds on the same machine. Investigate a repeatable 10% regression as a provisional review trigger. Preserve existing stricter budgets.
- Follow `crates/game_worldgen/AGENTS.md`. A changed shipped pack that changes chunks bumps its settings version. Changed code that changes output at equal settings bumps the generator version even when fixtures miss it. Review work counters and water goldens. Never bless a single-platform discrepancy. Test an edited historical save on a copy and keep the seam consent flow.
- Already covered in the repository are world-report, worldmap, R4b planning, regional lodes, surface signs on the veins roadmap, biome overrides and frozen fixtures. Extend those facilities. Keep diagnostic code outside the hot chunk path.

**First assignment for an agent** — Complete WG-01, record the actual spawn on 42 and 7, and add the WG-03 fixtures before changing generation. Return coordinates, images, measurements and the smallest reproducible failure. Leave terrain and save versions unchanged during that pass.
