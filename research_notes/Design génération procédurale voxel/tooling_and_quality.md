# Tooling and quality evaluation for tuning procedural voxel worldgen (Rust, late 2026)

Scope: how teams iterate on worldgen, which cheap Rust tools fit `game_worldgen`, how to measure quality objectively, how to tune and version parameters, and which Bevy 0.20 debug UI crates are usable. Research date: 2026-12-07.

Project facts checked in the repo (not web sources): `WorldGenerator::column(x, z) -> Column { height, biome, climate }` is public (`crates/game_worldgen/src/lib.rs:103`, `src/column.rs:50`), so a top-down map needs no chunk generation at all. The workspace already pins `bevy = "0.20"` (default features off) and `ron = "0.12.3"` (`Cargo.toml:31,49`). `image`, `bevy_egui` and `bevy-inspector-egui` are not workspace dependencies yet. `game_worldgen` runs on the server only (crate `AGENTS.md`).

## 1. How teams iterate on worldgen, and which visualizations matter

### Takeaway
Every mature voxel game exposes the same handful of views: a top-down seed map (biomes, elevation, climate values, caves at a chosen Y), a "values at my position" readout, and a fast "regenerate only what changed" loop. Climate/biome maps and elevation shading come first; cave or density slices at a chosen Y come next.

### Cited Findings
- **Minecraft 1.18 debug screen**: 1.18 "Added three new lines: Multinoise, biome builder, and terrain". "Multinoise lists the parameters used at the player's position in order to place a biome", and "Terrain lists values related to terrain generation" — [Java Edition 1.18 (minecraft.wiki)](https://minecraft.wiki/w/Java_Edition_1.18)
- Those lines were later merged. The current debug screen has a `NoiseRouter` line, `NoiseRouter T: V: C: E: D: W: PV: PS: N:` (temperature, humidity/vegetation, continentalness, erosion, depth, weirdness, peaks-and-valleys, initial density without jaggedness, final density), plus a `Biome builder PV: C: E: T: H:` line that shows the *bucketed* category of each value (e.g. PV "Valley/Low/Mid/High/Peak", C "Deep ocean ... Far inland"). In 22w07a the "Terrain" and "Multinoise" rows were "Merged... into the 'NoiseRouter' row". Both lines belong to the debug entry `chunk_generation_stats`, which is OFF by default and hidden when `reduced_debug_info` is true — [Debug screen (minecraft.wiki)](https://minecraft.wiki/w/Debug_screen). (The PV thresholds on that page look garbled; they are not used here.)
- 1.18 also changed the data generator: "`--report` option now creates full worldgen reference files instead of just biomes" — [Java Edition 1.18 (minecraft.wiki)](https://minecraft.wiki/w/Java_Edition_1.18)
- **Chunkbase seed map** layers: Biomes (with a Y setting "Surface, Underground, Bottom (Y -51), At Y"), Elevation ("colors the map by terrain height"), Climate ("the values the game uses to place biomes") and Caves. "Some views add a Y slider on the right side of the map." It has toggleable structure overlays, deep links and screenshots — [Chunkbase Seed Map](https://www.chunkbase.com/apps/seed-map)
- **Amidst**: "display an overview of a Minecraft world, without actually creating it". It renders a map from seed + version, saves map images, and shows biome info. Biome colours come from a "biome profile", and it needs the game's own biome generator — [Amidst (GitHub)](https://github.com/toolbox4minecraft/amidst); [Using Amidst (wiki)](https://github.com/toolbox4minecraft/amidst/wiki/Using-Amidst)
- **cubiomes-viewer**: a biome map with a "wide zoom range" and per-structure toggles, a height-map view, and a "highly customizable" seed finder with hierarchical conditions and Lua filters — [cubiomes-viewer (GitHub)](https://github.com/cubitect/cubiomes-viewer)
- **Snowcapped** (third-party, by jacobsjo): a biome-layout editor for the vanilla 1.18+ "biome builder". It has a 2D view with grid and hillshade, a "Surface" view, a "Mid Slice" view, a seed field with refresh, an "Enable Splines-Editor" option and datapack export — [Snowcapped](https://snowcapped.jacobsjo.eu); [repo](https://github.com/jacobsjo/snowcapped)
- **WorldPainter** is a different approach: "an interactive map generator for Minecraft Java Edition". You paint terrain, materials and trees with brushes, then use File > Export. It is authoring by hand, not tuning a generator — [worldpainter.net](https://www.worldpainter.net/)
- **Vintage Story** `/wgen` commands (wiki page marked outdated, last verified 1.15):
  - `/wgen testmap [climate|forest|wind|gprov|landform|ore]` "Generates a sample 512x512 map using a fixed worldseed as a png".
  - `/wgen region [climate|ore|forest|wind|gprov|gprovi|landform|landformi|rockstrata]` maps the current 16x16-chunk region with the save's seed.
  - `/wgen pos [... height|cavedistort|landform|climate]` "Shows info at the current position".
  - `/wgen testnoise [octaves]` also exists.
  - Source: [List of server commands (VS wiki)](https://wiki.vintagestory.at/Special:MyLanguage/List_of_server_commands)
- **Veloren** ships a map viewer as a cargo example: `cargo run --release --example water` with `RUST_LOG="info,veloren_world=debug"`. Keys T/H toggle the temperature and humidity overlays, M shows real map colours, F4 takes a screenshot. Worldgen settings live in a `.ron` file (`map_file: Some(Save((x_lg: 10, y_lg: 10, scale: 2.0)))`), and saved maps go to `maps/*.bin` to skip regeneration. A common mistake is "forgetting to place one of the trailing commas inside the settings `.ron` file(s)" — [Veloren book: world generation](https://book.veloren.net/players/world-generation.html)
- **Hytale (V2 generator)**: biomes are edited in the in-game "Hytale Node Editor" (`/Server/HytaleGenerator/Biomes/`). Changes show only in newly generated chunks. `/viewport --radius 5` selects an area that "will live reload as you make changes to the generator"; the other options are spawning a new instance or flying to new chunks. Verification is visual only. The source is the community site HytaleModding and is not clearly official — [HytaleModding worldgen tutorial](https://hytalemodding.dev/en/docs/official-documentation/worldgen/worldgen-tutorial/README)
- Secondary coverage says V2 worlds live-reload in-game while you edit. TerraNova, an unofficial offline tool, offers a node editor, live terrain preview and side-by-side before/after comparison — [MassivelyOP](https://massivelyop.com/2026/08/06/hytale-shows-off-worldgen-v2-worldbuilding-and-explains-how-the-game-will-shift-from-v1-to-v2-at-launch/); [TerraNova mirror](https://github-users.yhajoa.workers.dev/HyperSystemsDev/TerraNova) (secondary or unofficial, treat as unconfirmed)

### Inferences
- The recurring set, in priority order for our generator:
  1. biome map (nearest climate point, flat colours);
  2. elevation with hillshade plus a water/sea-level tint;
  3. raw climate maps (each of the 4 noises as a greyscale or diverging heatmap);
  4. a horizontal slice at a chosen Y (solid/air), which serves as our "cave slice" and density-band check;
  5. a vertical cross-section (X–Y) along a line, to show overhangs and the 3D density band;
  6. an F3 line with the raw climate values, the spline outputs (height, roughness) and the chosen biome at the player's column. This is the equivalent of Minecraft's `NoiseRouter` + `Biome builder` lines.
- Minecraft shows each value twice, raw and bucketed. Our F3 should likewise print both the raw climate values and the biome or band they resolve to, because tuning bugs live at bucket boundaries.
- Vintage Story's "fixed seed, 512x512 PNG" and Veloren's "example binary with overlay toggles" are the cheapest proven patterns. Both fit a pure crate plus an `xtask`/example binary, with no engine involved.

### Gaps
- No public primary source was found on Mojang's *internal* worldgen tools during 1.18 (spline editors, debug world views). Henrik Kniberg's talks/videos are cited by third parties, but their contents were not retrieved. Snowcapped is third-party, not Mojang's tool.
- The TerraForged GitHub README does not describe its preview UI (it only says the 1.18 branch is "very stripped back") — [TerraForged GitHub](https://github.com/TerraForged/TerraForged). No primary documentation of its preview/config screen was found.
- No Veloren command that writes the world map to PNG was confirmed (only the interactive viewer with an F4 screenshot).

## 2. Cheap Rust tools to build

### Takeaway
A CLI binary (`cargo xtask worldmap` or a `game_worldgen` example) that calls `WorldGenerator::column(x, z)` over a region and writes PNGs with `image` 0.25.10 (png feature only) covers about 80% of the iteration value. Add a statistics report and a file-watch loop on `worldgen.ron`, and only then in-game overlays.

### Cited Findings
- `image` latest stable is **0.25.10** (2026-03-10). Earlier: 0.25.9 (2025-11-15), 0.25.8 (2025-09-03), 0.25.7 yanked — [crates.io API: image](https://crates.io/api/v1/crates/image)
- `image` 0.25.10 features: `default = ["rayon", "default-formats"]`, `png = ["dep:png"]`, `rust-version = "1.88.0"` (compatible with our pinned 1.100 toolchain) — [image 0.25.10 Cargo.toml](https://docs.rs/crate/image/0.25.10/source/Cargo.toml.orig)
- Bevy 0.20 asset hot reload: "To enable asset hot reloading on desktop platforms, enable `bevy`'s `file_watcher` cargo feature". It can be toggled at runtime via `AssetPlugin::watch_for_changes_override`, and the docs say hot reload is mainly a development aid — [bevy_asset 0.20.0 docs](https://docs.rs/bevy_asset/0.20.0/bevy_asset/)
- Bevy's official custom-asset example loads RON with `ron::de::from_bytes` in a custom `AssetLoader` registered via `init_asset_loader` — [Bevy example: custom asset](https://bevy.org/examples/assets/custom-asset/) (example API seen at 0.14/0.17; re-check against 0.20)
- Prior art for "values at position" commands: Vintage Story `/wgen pos ... climate|height|landform` ([VS wiki](https://wiki.vintagestory.at/Special:MyLanguage/List_of_server_commands)) and Minecraft's `NoiseRouter` debug line ([Debug screen](https://minecraft.wiki/w/Debug_screen)).
- Hytale's preview loop: a fixed "viewport" region that regenerates on every generator edit ([HytaleModding](https://hytalemodding.dev/en/docs/official-documentation/worldgen/worldgen-tutorial/README)).

### Inferences
- **Map CLI (first, cheapest)**:
  - Inputs: `--seed`, `--center x,z`, `--size N`, `--scale k` (sample every k blocks), `--layer biome|height|climate.temperature|...|slice-y=Y|section-z=Z`.
  - Output: one PNG per layer.
  - Per-pixel cost is one `column()` call for the 2D layers. Only `slice-y` and `section` need the 3D density, so call `generate_chunk` for those, or expose a crate-internal density sample.
  - Dependency: `image = { version = "0.25.10", default-features = false, features = ["png"] }` in `[workspace.dependencies]`, used only by the tool crate, never by `game_worldgen` itself, which must stay free of I/O.
  - Rendering:
    - Biome colours: a fixed table keyed by biome name.
    - Hillshade: `dot(normal, light)` on the height field. sqrt-only maths is fine outside the deterministic crate anyway.
    - Water: any height below sea level.
- **Stats report** (same binary, `--stats`): sample a grid of columns over several seeds and print or JSON-dump:
  - biome area share;
  - a height histogram (fixed bins);
  - a slope histogram (max |Δh| to the 4 neighbours);
  - the share of columns at or below sea level;
  - the number of connected biome regions and their mean size (flood fill), a "noise soup" indicator;
  - later, the cave volume share (air below the surface) from a 3D sample.
  - Write it as text or JSON so it can be diffed in PRs.
- **Hot reload of `worldgen.ron`**:
  - Where: the generator lives on the headless server, so that is where it must reload. The client never regenerates (crate AGENTS.md).
  - Cheapest path: the map CLI in `--watch` mode re-reads the file and rewrites the PNGs. A plain poll loop on file mtime needs no new dependency.
  - In-server: rebuild the `WorldGenerator` behind a dev-only command and drop unmodified chunks inside the player's radius, which is Hytale's viewport idea. The `ColumnData` cache must be keyed to or rebuilt with the generator.
  - Bevy's `file_watcher` covers the client side if the content pack becomes a Bevy asset there. Remember the server runs Bevy with default features off, so the feature would need enabling explicitly for dev.
- **In-game overlay**:
  - The server sends a dev-only debug message with the column's climate, spline outputs and biome, or the client shows server-provided values.
  - Gate it behind the `dev` feature. Anything the client sends to request it is still a client input and must stay bounded (project invariant 2).
- **Seed explorer**: the map CLI looped over N seeds, writing a contact sheet (a grid of thumbnails plus the stats line per seed). This is Chunkbase/cubiomes-viewer's "seed finder" reduced to batch mode.

### Gaps
- Not verified: `image` 0.25.10's transitive dependency footprint with `default-features = false, features = ["png"]`. Check that `cargo deny` stays green after adding it.
- AssetEvent variant names in Bevy 0.20 were not confirmed from docs (the fetched page did not list them).

## 3. Quality metrics and CI acceptance thresholds

### Takeaway
The standard PCG method is expressive range analysis (ERA): generate many samples, score each on a few emergent metrics chosen to be *far from the input parameters*, plot 2D histograms, and compare across parameter sets. For CI, assert on aggregate statistics with tolerance bands over a fixed seed set, and keep the exact golden hashes only as a determinism guard.

### Cited Findings
- Smith & Whitehead (PCG Workshop 2010) define expressive range as the "range and variety of levels that can be generated". Their method has four steps:
  1. Pick metrics "based on global properties of the levels, and ideally ... emergent qualities from the point of the view of the generator".
  2. Generate content "a large number of times to collect a representative sample".
  3. Visualize with "2D histograms, where the axes are defined by the range of metrics scores", to see "peaks of commonly created content and holes in the generative space".
  4. Compare graphs across parameter changes.
  - Their graphs use **10,000 generated levels**. Linearity is the mean absolute residual of a linear regression over platform midpoints, normalized to [0,1]. Leniency is a weighted sum of per-component scores. The authors note the two "are not sufficient on their own".
  - Source: [Smith & Whitehead 2010 (PDF)](https://www.pcgworkshop.com/archive/smith2010analyzing.pdf)
- PCG book, ch. 12 (Shaker, Smith, Yannakakis), "Evaluating content generators":
  - Top-down (expressivity statistics) vs bottom-up (players) evaluation.
  - Expressive range is "the space of potential levels that the generator is capable of creating, including how biased it is towards creating particular kinds of content".
  - Sample size: "generate increasingly large amounts of content ... stopping when the graphs begin to look the same as for the previous, smaller amount".
  - ERA charts "are not intended to be perfect, mathematical proofs of variety".
  - Key rule: "strive to choose metrics that are as far as possible from the input parameters", since a metric correlated with an input "can only ever provide confirmatory results".
  - Comparing ERA graphs across configurations is useful "during the development process itself as a debugging tool".
  - Source: [PCG book ch. 12 (PDF)](https://www.pcgbook.com/chapter12.pdf)
- Withington, Cook & Tokarchuk (2024) survey evaluation of PCG level generators. The taxonomy has four axes:
  - data gathering: computed features, simulated agents, human play;
  - metrics: fitness, solvability, diversity, ERA, controllability, ...;
  - point of comparison: with vs without the core algorithm, alternative parameterisations, ...;
  - domain.
  - They argue "it is nearly impossible to conceive of an individual heuristic that can capture the quality of a generated level". Direct comparisons with prior systems appeared "only 11 times".
  - Source: [arXiv 2404.18657](https://arxiv.org/html/2404.18657v1)
- Terrain-specific generator criteria (Lim, Tan, Bhojan 2022, citing Cantero et al. 2014 and Doran & Parberry 2010):
  - **Efficiency**: real generation time;
  - **Interactivity**: usability plus controllability;
  - **Variety**: "how much expressive power the generator has";
  - **Realism**: e.g. "floating islands or tall thin spikes" count as unrealistic in a non-fantasy setting;
  - **Independence** (setup effort).
  - Source: [arXiv 2210.14496](https://www.arxiv.org/pdf/2210.14496)
- Perceptual terrain realism metrics exist (PTRM gives a normalized realism score to a DEM, validated with user studies) — [arXiv 1909.04610](https://arxiv.org/pdf/1909.04610). A 2024 survey reviews diversity metrics for game scenarios — [arXiv 2404.15192](https://arxiv.org/html/2404.15192v3) (not read in depth).
- Vintage Story evaluates worldgen maps on a **fixed worldseed** ("sample 512x512 map using a fixed worldseed") — [VS wiki](https://wiki.vintagestory.at/Special:MyLanguage/List_of_server_commands).

### Inferences
- **Metrics for our generator**, each emergent rather than an input:
  - *Biome area share* per biome over a large sample. Acceptance: every biome above X% and none above Y%.
  - *Biome region size distribution*: median and p10 connected-region area. Tiny regions mean "noise soup"; one giant region means a dead climate axis.
  - *Biome adjacency matrix*: counts of each pair of neighbouring biome columns. Forbidden pairs (e.g. desert next to snow) must be ~0. This is a direct check of "nearest climate point" placement.
  - *Height histogram* and *slope histogram*. The p99 slope bounds unclimbable terrain; the share of columns with slope ≤1 is a traversability proxy for a walking MMO.
  - *Overhang share*: columns where the density band produces air under solid.
  - *Cave or air volume share* below the surface, once caves exist.
  - *Traversability*: the size of the largest 4-connected component of columns walkable from neighbours (|Δh| ≤ 1 block, or the step height the movement code allows).
  - *Spatial variety*: the variance of biome share across 512x512 windows. Too low means uniform; too high means a biome is missing from whole regions.
- **ERA plots for terrain**: for each of N seeds × M regions, plot (mean slope, biome entropy) or (height range, region count) as 2D histograms from the stats CLI. Compare before and after a `worldgen.ron` change, as Smith & Whitehead compare across parameters.
- **CI without brittleness**:
  - Keep `GOLDEN` hashes for determinism and cross-platform float drift. That is their stated job in the crate AGENTS.md.
  - Add a separate stats test over a fixed list of seeds and a fixed sample grid, asserting **bands** (e.g. ocean share between 20% and 45%, no biome under 2%, forbidden adjacencies == 0, p99 slope ≤ S). The test is deterministic because the generator is.
  - Choose the bands from the observed distribution across many seeds with a margin, so that intended retuning inside the design envelope does not break the test, while a broken spline or a dead noise does.
  - Proptest over random seeds suits only hard invariants (no NaN, heights within `height_bounds`, early exits agree), not soft distribution targets. Soft targets over random seeds would make CI flaky, against project policy.
  - Distribution-distance tests (KS, Earth Mover's distance against a saved baseline histogram) are an option. No source on worldgen practice using them was found (see Gaps).

### Gaps
- No primary source was found describing how a shipped game (Mojang, Hytale, Vintage Story) enforces worldgen *statistics* in CI. The band-assertion approach above is an inference.
- No source was found that defines "noise soup" quantitatively; the region-size metric is proposed here, not sourced.
- The diversity-metrics survey (arXiv 2404.15192) and PTRM were not read in depth.

## 4. Parameter tuning workflow and world compatibility

### Takeaway
Tools converge on data-driven parameters with a live preview of a bounded region (Snowcapped spline/biome editor, Hytale viewport, Veloren `.ron` settings). For compatibility, Minecraft 1.18 stores per-chunk blending data, regenerates only ungenerated chunks, and blends terrain and biomes at the old/new border. For us, "never regenerate persisted chunks + version the parameter set" is the minimal policy.

### Cited Findings
- Minecraft 1.18 upgrade of old worlds: "The biomes and terrain from old and new chunks now seamlessly blend, preventing the hard cut borders from before." The chunk format gained "`blending_data` containing data to support blending new world generation with existing chunks". "If there is no bedrock whatsoever at Y=0, the whole chunk does not get new terrain below." The old bedrock layer at Y=0–4 is replaced with deepslate — [Java Edition 1.18 (minecraft.wiki)](https://minecraft.wiki/w/Java_Edition_1.18)
- `blending_data` (added 21w43a): "This stores the heights to blend terrain to". `heights` is a "List of 16 heights ... at 16 locations on the edge of the chunk", plus `min_section`/`max_section`. A `below_zero_retrogen` tag was added "to support below zero generation". `DataVersion` is the "Version of the chunk NBT structure" — [Chunk format (minecraft.wiki)](https://minecraft.wiki/w/Chunk_format)
- 1.18 fix list includes "Adding a biome to a datapack shifts biome IDs in existing chunks" (MC-202036). Persisted biome IDs tied to registry order are a known compatibility hazard — [Java Edition 1.18 (minecraft.wiki)](https://minecraft.wiki/w/Java_Edition_1.18)
- Hytale V2: generator changes apply only to newly generated chunks; existing ones keep their content — [HytaleModding](https://hytalemodding.dev/en/docs/official-documentation/worldgen/worldgen-tutorial/README)
- Veloren keeps worldgen parameters in RON and lets you save, load or regenerate the generated world (`map_file: None | Generate | Save | Load`) — [Veloren book](https://book.veloren.net/players/world-generation.html)
- Snowcapped is the closest public "spline/biome builder editor": biome layout slices, a splines editor toggle, seed preview, datapack export — [Snowcapped](https://snowcapped.jacobsjo.eu)

### Inferences
- **Versioning**: put `version: u32` (or a content hash) in `worldgen.ron`, and store the generator version per world (and ideally per persisted chunk). Chunks already persisted (player-modified or saved) are never regenerated. Unexplored chunks generate with the current parameters. This matches what Minecraft and Hytale do for new versus existing chunks.
- **Seams**: a parameter change produces seams at the explored/unexplored border. Minecraft solves this with stored edge heights plus blending. A cheaper version for us would store the 4 chunk-edge height profiles of persisted chunks and lerp new columns toward them within K blocks. Defer it until a live world exists; before launch, worlds can simply be wiped.
- **Golden tests and parameters**: when parameters move to `worldgen.ron`, the goldens should run against a frozen test copy of the parameter file, or a hash of the shipped one, so that a content tweak shows up as an explicit golden update in review.
- Persisting biome *names* or stable IDs rather than registry indices avoids Minecraft's MC-202036 class of bug. This is consistent with the crate's existing "salts from names, not registry indices" rule.
- **Spline editing**: our splines are monotone cubic Hermite (Steffen). An in-game egui curve editor is possible but costly. A cheaper loop is editing control points in `worldgen.ron` with `--watch` regenerating the PNG and the stats, plus a tiny PNG plot of each spline (x → y), which the map CLI can emit as another layer.

### Gaps
- Minecraft's actual blending algorithm (distance, how density, carvers and aquifers are treated) was not retrieved from a primary source. The 1.18 changelog only names "biomes and terrain", and the World generation wiki page excerpts fetched did not include a blending section.
- No Mojang dev post describing their parameter-tuning workflow was found.

## 5. Bevy 0.20 debug UI crates

### Takeaway
Both are available for Bevy 0.20: `bevy_egui` **0.43.1** (bevy 0.20, egui 0.36) and `bevy-inspector-egui` **0.38.0** (bevy 0.20, bevy_egui 0.43.0). They are usable for a `dev`-feature-gated worldgen panel on the client.

### Cited Findings
- Bevy 0.20 was announced 2026-10-08 — [Bevy 0.20 release post](https://bevy.org/news/bevy-0-20/)
- `bevy_egui` versions: 0.43.1 (2026-10-10), 0.43.0 (2026-10-09), 0.43.0-rc.1 (2026-09-28), 0.42.0 (2026-08-16, Bevy 0.19) — [crates.io API: bevy_egui](https://crates.io/api/v1/crates/bevy_egui)
- `bevy_egui` 0.43.1 depends on Bevy sub-crates `= 0.20.0` (`bevy_app`, `bevy_ecs`, ...) and `egui = { version = "0.36", default-features = false }`. The full `bevy` crate is a dev-dependency only — [bevy_egui 0.43.1 Cargo.toml](https://docs.rs/crate/bevy_egui/0.43.1/source/Cargo.toml.orig)
- `bevy-inspector-egui` versions: 0.38.0 (2026-10-17), 0.37.0 (2026-06-20) — [crates.io API: bevy-inspector-egui](https://crates.io/api/v1/crates/bevy-inspector-egui/versions)
- `bevy-inspector-egui` 0.38.0 depends on Bevy sub-crates 0.20.0 (incl. `bevy_reflect`), `bevy_egui = "0.43.0"`, `egui = "0.36"` — [0.38.0 Cargo.toml.orig](https://docs.rs/crate/bevy-inspector-egui/0.38.0/source/Cargo.toml.orig); [0.38.0 Cargo.toml (normalized)](https://docs.rs/crate/bevy-inspector-egui/0.38.0/source/Cargo.toml)
- Note: the compatibility table in some bevy_egui READMEs lags behind releases (the 0.42.0 page's table ends at Bevy 0.16). Trust Cargo.toml, not the table — [bevy_egui 0.42.0 docs](https://docs.rs/crate/bevy_egui/0.42.0)

### Inferences
- Client only, behind the existing `dev` feature. The server stays headless with no UI dependency. Use `bevy_egui` 0.43.1 for a worldgen panel (values at position, seed, layer toggles). `bevy-inspector-egui` is optional and mostly useful for ECS components and `Reflect` resources, not for server-side parameters.
- Since worldgen runs on the server, a client egui panel can only *display* server-sent debug values or send dev-only commands. Live parameter editing in the client implies a dev command channel. The offline CLI + PNG + `--watch` loop needs neither networking nor egui, and should come first.
- Both crates pull Bevy sub-crates at exactly 0.20.0. Check that their Bevy feature requirements do not re-enable default features we turned off: run `cargo tree -e features` and `cargo xtask deps-check` after adding them.

### Gaps
- `cargo deny` and license status of `bevy_egui` 0.43.1 / `bevy-inspector-egui` 0.38.0 were not checked.
- Not verified whether `bevy_egui` 0.43.1 needs `bevy_render`/`bevy_winit` features beyond what `game_client` enables today.
