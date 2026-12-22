# Architectures for entirely modular terrain

Research date: 2026-12-22. Question: how a pack defines the shape of the land in data, and how several mods change it together, without engine changes.
Read with `our_generator_audit.md` (what is fixed in code today) and `evaluation_and_tools.md` (evaluator speed, tools): neither is repeated here.

Marks: **[S]** stated by the linked source or read in its code; **[I]** inference or arithmetic made here; **[U]** not verified.
Third-party code was read at the head of its default branch on 2026-12-22; links to `HEAD` may drift. Nothing was compiled or measured.

## Summary

1. Recommendation: **a small closed set of typed nodes for 2D fields, feeding a few named slots of a pipeline that stays engine code**. Not a free 3D density graph, not scripts.
2. The rule that keeps our speed: **packs compose freely in 2D; 3D noise only enters as a value in [-1, 1] times a 2D amplitude**. The band proof in `density.rs` then holds for any pack.
3. Mods do not wrap each other's functions. They add **contributions** to a slot (`Scale`, `Add`, `Raise`, `Lower`), folded in fixed phases, so load order never matters. Replacing needs a hard dependency, as ADR 0011 already demands.
4. Biomes may shape terrain through weights computed **from climate**, not by blurring neighbours: no seam, no neighbour reads.
5. Minecraft confirms ADR 0015's fear: its format changed again in 26.2, 26.3 and 26.4. But most of that churn is in things we would not expose [I].

---

## 1. Minecraft Java

### What the format is now
Latest release: 26.4.1, 2026-12-17; no newer snapshot exists ([version manifest](https://piston-meta.mojang.com/mc/game/version_manifest_v2.json)) [S].

- About 45 density function types: arithmetic, noise, spline, conditionals, `upscale`, `cache`, `slice`, `domain_warp`... ([wiki, Density function](https://minecraft.wiki/w/Density_function)) [S].
- The router keeps 8 slots: `final_density`, `chunk_surface_level`, and six used only to place biomes. Terrain comes from `final_density` alone ([wiki, Noise router](https://minecraft.wiki/w/Noise_router)) [S].
- Surface rules became **material rules** with their own registries for rules and conditions, so parts can be referenced by id ([26.3 notes](https://www.minecraft.net/en-us/article/minecraft-java-edition-26-3)) [S].

### What changed in 2026

| Version | Change | Kind [I] |
|---|---|---|
| 26.2 (06-16) | `interval_select` replaces `weird_scaled_sampler`; `clamp` accepts references | vocabulary |
| 26.3 (09-15) | `cache_2d`, `flat_cache`, `cache_all_in_cell` removed; `cache_once` renamed `cache` | evaluation strategy |
| 26.3 | cell size moves from noise settings into `interpolated` | evaluation strategy |
| 26.3 | aquifer and ore functions leave the router; beardifier no longer implicit; `preliminary_surface_level` renamed | engine internals used as slots |
| 26.3 | `argument1/2` become `left/right`, `argument` becomes `input`; `shifted_noise` folds into `noise`; `y_clamped_gradient` becomes `gradient`; noise format redone | naming, vocabulary |
| 26.3 | double to **single precision**, with a developer's note that some packs relied on rounding | numeric semantics |
| 26.4 (12-08) | `interpolated` becomes `upscale` with five modes per axis; `default_block` removed; `domain_warp` added | strategy, vocabulary |

Sources: official notes [26.2](https://www.minecraft.net/en-us/article/minecraft-java-edition-26-2), [26.3](https://www.minecraft.net/en-us/article/minecraft-java-edition-26-3), [26.4](https://www.minecraft.net/en-us/article/minecraft-java-edition-26-4) [S].

Lesson [I]: caches, interpolation and pipeline internals leaked into the public format, so every engine optimisation broke packs. A format naming only *meanings* (height, amplitude) avoids those kinds. Naming and vocabulary churn remains possible.

### Cost trap
[MC-268145](https://mojira.dev/MC-268145): generation got slower "at an exponential rate" as density functions referenced each other, because `cache_once` did not work. The reporter called it the biggest limit on complex terrain. Fixed in 26.3 snapshot 10 [S].
Mojang also warns that `domain_warp` may degrade performance significantly (26.4 notes) [S].
Lesson [I]: sharing must be a guarantee of the engine, not a marker the author places.

### Bounds
Misode's open-source port gives **every** density function a `range()` interval, and uses it to skip the second operand of `min`/`max` ([deepslate, DensityFunction.ts](https://github.com/misode/deepslate/blob/main/src/worldgen/DensityFunction.ts)) [S]. So bounds are derivable from a closed node set. Whether Mojang's own code skips whole chunks with them: [U].

### How packs coexist

- **By default they do not.** For one file in two packs, the last pack wins; only tags merge ([wiki mirror, Data pack](https://wiki.ronlab.site/content/minecraftwiki_en_all_maxi_2025-11/Datapack)) [S]. Lithosphere says packs changing the overworld are incompatible with it unless they point at its `final_density` ([CurseForge](https://www.curseforge.com/minecraft/data-packs/lithosphere)) [S, search extract].
- **Tectonic + Terralith**: a hand-written overlay of 13 JSON files, `overlay.terratonic`, in [Tectonic's repository](https://github.com/Apollounknowndev/tectonic). Its base terrain is `max(tectonic:sloped_cheese, terralith:overworld/extra_terrain_sum)`: a named hook in one pack, joined with `max` in the other [S].
- **Silent loss**: with both installed, a player's edits to Terralith's noise scales did nothing. The fix was new config options in Tectonic ([issue 222](https://github.com/Apollounknowndev/tectonic/issues/222)) [S].
- **Lithostitched** adds modifiers: `wrap_density_function`, `wrap_noise_router`, `add_surface_rule` (prepends by default), add/remove features ([source](https://github.com/Apollounknowndev/lithostitched/tree/HEAD/src/common/main/java/dev/worldgen/lithostitched/worldgen/modifier)) [S].
  - Order is an integer `priority`, default 1000, removals 2000 (`WorldgenModifier.java`) [S].
  - Modifiers are collected in a `HashMap` then sorted by priority only (`ModifierManager.java`) [S]. Two wraps of equal priority therefore have no meaningful order, and wraps do not commute [I]. No conflict is reported [S, absent from that code].
- **Biomes**: TerraBlender gives each mod a weighted region ([wiki](https://github.com/Glitchfiend/TerraBlender/wiki/Getting-started)). Biolith scales competing replacement proportions so they sum to 1 ([wiki](https://github.com/TerraformersMC/Biolith/wiki/Biome-Replacement)). Lithostitched has weighted regions too (`RegionManager.java`) [S]. All three make conflicts into *shares*.

### What authors complain about
Found: MC-268145 (cost), MC-252814 (`clamp` refused references, fixed in 26.2), issue 222. No broad survey of author opinion found [U].
Upkeep: per the Modrinth API, Tectonic had no 26.4 file on 2026-12-22 and was still in beta for its 3.1 on 26.3; Terralith's newest file is for 26.3 ([Tectonic](https://api.modrinth.com/v2/project/tectonic/version), [Terralith](https://api.modrinth.com/v2/project/terralith/version)) [S]. 26.4 is two weeks old, so this proves little [I].

## 2. Hytale, world generation V2

First-party texts: the [developer post of 2026-01-05](https://hytale.com/news/2026/1/the-future-of-world-generation) and technical pages "written by Hypixel Studios", hosted by [HytaleModding](https://hytalemodding.dev/en/docs/official-documentation/worldgen/technical-hytale-generator/density).

- **Biomes own their terrain.** Each biome has its own density graph. A World Structure picks the biome from one density field cut into ranges ([World Structure](https://hytalemodding.dev/en/docs/official-documentation/worldgen/technical-hytale-generator/world-structure)) [S].
- **Seams**: terrain is interpolated over `DefaultTransitionDistance`, 32 blocks by default; larger costs more (same page). In the transition the terrain is computed once per biome ([Optimization](https://hytalemodding.dev/en/docs/official-documentation/worldgen/worldgen-tutorial/optimization-wip)) [S].
- **Shared contract**: a `Framework` holds named constants (such as `Base`), and works only if the biomes "correctly interpret" them (World Structure page) [S].
- **Nodes** (Density page): noise, cell noise on position sets, shapes, curves, mix, warps, rotators, `Exported`/`Imported` names, manual `Cache` and `YSampled`. By default each import makes a new instance of the tree [S].
- **No derived bounds in the docs.** Density is computed for every block, and authors are told to mask by hand: a constant -1 above the highest terrain, +1 underground (Optimization page) [S]. Our early exits do this automatically [I].
- **Stability**: early access; the asset structure "will change frequently", with deprecation preferred to removal (developer post) [S].
- **Tooling**: the node editor has live reload, but no noise preview ([concepts page](https://hytalemodding.dev/en/docs/official-documentation/worldgen/worldgen-tutorial/world-generation-concepts)) [S].
- **Conflicts**: same asset id means one overrides the other ([CurseForge guide](https://blog.curseforge.com/hytale-asset-editor-guide/)) [S, search extract]. The community wrote merge tools because of it: [Hytalor](https://www.curseforge.com/hytale/mods/hytalor), now unmaintained in favour of Patchly [S].
- V2 has been in development since 2021; at the January 2026 launch, V1 still generated the main world (developer post) [S]. Whether V2 has replaced it since: [U]. A full graph system is a multi-year product even for a studio [I].

## 3. Other engines

| Engine | Who shapes the land | Mods combine by | Lesson |
|---|---|---|---|
| **Factorio** | Named noise expressions; a map setting maps each *property* (elevation, moisture...) to an expression name | Global prototypes; map settings override a property | **Closest precedent**: slots + named fields |
| **Vintage Story** | `landforms.json`: per landform, octave amplitudes and a height-to-threshold curve | JSON patches by path; code mods | Parameters go far, but patches by array index are fragile |
| **Luanti** | C++ mapgens with noise settings; or Lua from nothing (`singlenode`) | Registered biomes, ores, decorations; `on_generated` callbacks in order | Scripts are powerful, last, and unbounded |
| **Terra** | A sampler expression per biome, 3D plus 2D | Whole config packs; addons in Java | Blend by averaging neighbours is costly |
| **TerraFirmaCraft** | A Java height function per biome | Java registry; features through tags | River profile chosen per biome |
| **ReTerraForged** | Fixed list of 9 landforms, 4 numbers each | Presets | Family (a), and its limit |
| **Veloren** | Rust simulation with constants | None | Not a modularity model |

Details and sources:

- **Factorio** ([noise expressions](https://lua-api.factorio.com/latest/auxiliary/noise-expressions.html), [MapGenSettings](https://lua-api.factorio.com/latest/concepts/MapGenSettings.html), [PropertyExpressionNames](https://lua-api.factorio.com/latest/concepts/PropertyExpressionNames.html)) [S]:
  - closed list of built-in functions, constant folding, and **compile-time removal of duplicates**, so no cache node;
  - `if` evaluates all branches;
  - an override can be a plain number;
  - player controls (`control:moisture:bias`) are constants the expressions read.
- **Vintage Story** ([WorldGen Configuration](https://wiki.vintagestory.at/Modding:WorldGen_Configuration), last checked for 1.19.8):
  - landform weights are interpolated from a map, and each column sums the thresholds of the landforms present ([GenTerra.cs](https://github.com/anegostudios/vsessentialsmod/blob/HEAD/Systems/WorldGen/Standard/ChunkGen/1.GenTerra/GenTerra.cs)) [S]. That removes seams with a weighted sum [I];
  - "mutations" inherit unset fields from a parent landform; a duplicate code **stops the server** ([NoiseLandform.cs](https://github.com/anegostudios/vsessentialsmod/blob/HEAD/Systems/WorldGen/Standard/ChunkGen/0.GenMaps/NoiseLandform.cs)) [S];
  - patches use paths such as `/server/behaviors/10/...`, and a wrong index fails with a log line ([JSON patching](https://wiki.vintagestory.at/Modding:JSON_Patching)) [S];
  - geologic provinces choose rock strata, not shape (`2.GenRockStrata/GeoProv`) [I from file layout].
- **Luanti** ([lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)) [S]: ore and decoration order is registration order; the biome definition has layers and limits but no terrain field; since 5.9 scripts run in the generator threads and see only their own chunk ([custom mapgen](https://docs.luanti.org/for-creators/mapgen/custom-lua-mapgen/)).
- **Terra**: the default blend averages the density of 7×7 biome samples, 4 blocks apart ([BiomeNoiseConfigTemplate.java](https://github.com/PolyhedralDev/Terra/blob/HEAD/common/addons/chunk-generator-noise-3d/src/main/java/com/dfsek/terra/addons/chunkgenerator/config/noise/BiomeNoiseConfigTemplate.java), [ChunkInterpolator.java](https://github.com/PolyhedralDev/Terra/blob/HEAD/common/addons/chunk-generator-noise-3d/src/main/java/com/dfsek/terra/addons/chunkgenerator/generation/math/interpolation/ChunkInterpolator.java)) [S].
- **TerraFirmaCraft**: 11 river profiles (canyon, floodplain, terraces, cave...) as an enum; each biome names one, and profiles are mixed by weight after the biome's height ([RiverBlendType.java](https://github.com/TerraFirmaCraft/TerraFirmaCraft/blob/HEAD/src/main/java/net/dries007/tfc/world/river/RiverBlendType.java), [ChunkNoiseFiller.java](https://github.com/TerraFirmaCraft/TerraFirmaCraft/blob/HEAD/src/main/java/net/dries007/tfc/world/ChunkNoiseFiller.java)). Addons change features through tags, without rewriting biomes ([docs](https://terrafirmacraft.github.io/Documentation/1.21.x/worldgen/biomes)) [S].
- **ReTerraForged**: weight, base, vertical and horizontal scale for each of 9 named landforms ([TerrainSettings.java](https://github.com/racoonman2/ReTerraForged/blob/HEAD/common/src/main/java/raccoonman/reterraforged/data/preset/settings/TerrainSettings.java)). A tenth needs code [I].
- **Veloren**: `world/src/config.rs` is a Rust constant; assets hold on/off switches ([config.rs](https://gitlab.com/veloren/veloren/-/blob/master/world/src/config.rs), [features.ron](https://gitlab.com/veloren/veloren/-/blob/master/assets/world/features.ron)). The [plugin interface](https://gitlab.com/veloren/veloren/-/blob/master/plugin/wit/veloren.wit) has events, actions, information and animation, no generation interface [S].
- **fidget** (Rust, implicit surfaces) proves regions empty or full by interval evaluation of a closed expression set, and drops the inactive branches ([docs](https://docs.rs/fidget/latest/fidget/)) [S]. This is our "uniform chunk" proof, generalised [I].

---

## 4. The three families compared

Judgement for our engine [I], based on the evidence above.

| Criterion | (a) Fixed pipeline, more parameters | (b) Closed typed nodes | (c) Scripts |
|---|---|---|---|
| Expressiveness | What we foresaw; a new landform = engine change | High in 2D; 3D as far as slots allow | Total |
| Cost bound at load | Exact | Exact: sum over distinct nodes | None statically; fuel stops a slow script, does not make it fast |
| Determinism | Ours | Ours, if every node is IEEE-exact (no `pow`, `log`, `sin`) | Needs a pinned runtime; ADR 0050 plans it |
| Bounds for uniform chunks | By hand, as today | Derived per node | None, unless the script declares its box and we clip to it |
| Format stability | Good, but every feature adds a field | Good if caches and internals stay out | An API to version forever |
| Merging mods | Two mods, one number: conflict | Named contributions combine | Order-dependent passes |
| Authoring | Easiest | Medium; needs previews | Hard; full language |
| Hostile pack | Safe | Safe with caps | Sandbox needed |

The families nest: (a) is (b) with the graph frozen. Writing today's formula as nodes gives (a)'s simplicity in the shipped file and (b)'s openness.

---

## 5. Recommendation

### 5.1 Layers

```
fields (2D, pure, named)          pack data
  -> climate axes -> biome weights   data picks fields and boxes; engine computes weights
  -> slots: height, amplitude, overhang   data, plus mods' contributions
  -> range clamp                     engine
  -> channels: global map, carve, water levels   engine; parameters in data
  -> band density, bounds, exits     engine
  -> surface rules                   data, closed conditions
  -> caves, features, fluids         engine kinds, data parameters (as today)
```

Each layer reads only the ones above it. A biome's box can never depend on height, so there is no cycle.

`channels` is a neutral word: `river` and `ocean` are in `game_words.txt` and may not appear in engine identifiers.

### 5.2 Node set, version 1

| Node | Bounds | Note |
|---|---|---|
| `Const(v)` | exact | |
| `Field("ns:name")` | the field's | computed once per column |
| `Noise(...)` | [-1, 1] | already clamped in `noise.rs`; optional `warp: (x, z, blocks)` |
| `Sum`, `Product` | interval sum; corner products | left fold, order as written |
| `Min`, `Max`, `Abs`, `Clamp` | standard | `Abs` of noise gives ridges |
| `Spline(of, points)` | range of the points | our Steffen splines never overshoot |
| `Mix(a, b, t)` | hull of `a` and `b` | `t` clamped to [0, 1], result clamped to the hull |
| `Fit("ns:biome")` | [0, 1] | the biome's climate weight (5.4); slots and masks only |

Left out on purpose [I]:
- **Cache and interpolation nodes**: engine strategy, the main source of Minecraft's churn.
- **General domain warp, slope, blur**: they evaluate a subgraph at other positions, so cost multiplies. Warp exists only as a noise's sampling offset, as Minecraft's `noise` has since 26.3. Cost stays a **sum** over nodes.
- **`pow`, `log`, `sin`**: ADR 0015's float rule. **Division**: no bound if the divisor crosses 0.
- **Arbitrary 3D nodes**: see 5.3.

IEEE rounding is monotone, so bounds computed with the same operations in the same order hold after rounding too [I]. `Mix` is the exception, hence its clamp.

### 5.3 Data format, base pack

Today's shipped shape, rewritten. Evaluated in this order, the arithmetic is the one in `column.rs` and `density.rs`, so the goldens should not move [I, to prove first].

```ron
(
    format: 2,
    version: 15,
    fields: {
        // `salt` left out: the field's name. Kept here because it fixes existing terrain.
        "core:continentalness": Noise(period: 1024.0, octaves: 3, gain: 0.5, lacunarity: 2.0),
        "core:erosion": Noise(period: 2048.0, octaves: 2, gain: 0.5, lacunarity: 2.0),
        "core:temperature": Noise(period: 8192.0, octaves: 2, gain: 0.5, lacunarity: 2.0),
        "core:humidity": Noise(period: 8192.0, octaves: 2, gain: 0.5, lacunarity: 2.0),
        "core:detail": Noise(salt: "core:height", period: 128.0, octaves: 4, gain: 0.5, lacunarity: 2.0),
        "core:base": Spline(of: Field("core:continentalness"), points: [(-1.0, -48.0), /* ... */ (1.0, 48.0)]),
        "core:roughness": Spline(of: Field("core:erosion"), points: [(-1.0, 72.0), /* ... */ (1.0, 3.0)]),
    },
    // Names other packs may read or replace. The rest is private and may change freely.
    exports: ["core:continentalness", "core:erosion", "core:base", "core:roughness"],
    climate: (
        temperature: "core:temperature",
        humidity: "core:humidity",
        erosion: "core:erosion",
    ),
    shape: (
        height: (
            value: Sum([Field("core:base"), Product([Field("core:detail"), Field("core:roughness")])]),
            range: (-120.0, 120.0),
        ),
        amplitude: (
            value: Product([Field("core:roughness"), Field("core:roughness"), Const(0.005)]),
            range: (0.0, 26.0),
        ),
        // The only 3D input: one noise in [-1, 1], multiplied by `amplitude`.
        overhang: (salt: "core:density", period: 48.0, octaves: 1, gain: 0.5, lacunarity: 2.0, y_scale: 0.5),
    ),
)
```

- **Why 3D is restricted**: `density = height - y + 0.5 + amplitude × overhang` is solid below `height - ceil(amplitude)` and air above `height + ceil(amplitude)`, whatever the 2D fields are. Per-chunk bounds then come from the evaluated columns, as now. A free 3D graph would need intervals per chunk, which are loose, so fewer chunks would be proved uniform [I].
- **`range`**: the engine clamps to it after all contributions. No mod can push the world out of its limits, and the global exits always have a sound bound. If the derived interval exceeds the range, the content report warns that land may be cut flat.
- **Floating or hollow land** later: a list of extra *bodies*, each `(center, half_thickness, overhang)`. Each has its own band, so proofs stay exact.

### 5.4 Biomes that shape terrain, without seams

A biome may give an offset. Its weight comes from the distance `d` between the column's climate and the biome's box:

`w = max(0, 1 - d² / blend²)` and `height = base + Σ(w × offset) / max(1, Σw)`

- `d` is continuous in climate and climate is continuous in space, so the height has no step anywhere, even where boxes overlap [I].
- No neighbouring column is read, unlike Terra or Hytale. Feature anchors and far tiles, which ask for single columns, stay cheap [I].
- Bounds: the correction stays in the hull of 0 and every offset [I].
- Limit: steepness follows the climate gradient. A large offset with a small `blend` gives a steep but continuous slope. The world report should measure it.
- Limit: the *surface* border stays sharp (nearest box), while the *shape* fades across it. A plateau with cliffs exactly on its border is not possible this way; use a spline on erosion instead.

### 5.5 A mod fragment

```ron
(
    fields: {
        "highlands:ridges": Noise(period: 300.0, octaves: 3, gain: 0.5, lacunarity: 2.0),
        "highlands:crest": Sum([Const(1.0), Product([Const(-1.0), Abs(Field("highlands:ridges"))])]),
    },
    biomes: [
        (
            name: "highlands:moor",
            climate: (temperature: -0.2, humidity: 0.5, erosion: -0.3,
                      spread: Some((temperature: 0.2, humidity: 0.2, erosion: 0.15))),
            top: "highlands:turf",
            filler: "highlands:peat",
            shape: Some((blend: 0.15, height: Product([Const(30.0), Field("highlands:crest")]))),
        ),
    ],
    contribute: {
        "highlands:softer_moor": (slot: amplitude, op: Scale, value: Const(0.3), mask: Fit("highlands:moor")),
        "highlands:sills": (slot: height, op: Raise, value: Const(6.0), mask: Field("highlands:crest")),
    },
    // Needs `depends` on the game pack in pack.ron, and an exported field.
    replace: {
        "core:roughness": Spline(of: Field("core:erosion"), points: [(-1.0, 90.0), (1.0, 2.0)]),
    },
)
```

### 5.6 Composition rules

1. **Phases are fixed**: slot value → `Scale` → `Add` → `Raise` → `Lower` → `range` clamp → engine carve.
2. **Contributions of one phase read the phase's input, never each other**:
   - `Scale`: multiply by `Π mix(1, s, mask)`
   - `Add`: add `Σ mask × v`
   - `Raise`: add `max(mask × max(0, v - h))`
   - `Lower`: subtract `max(mask × max(0, h - v))`
3. **Fold by sorted contribution name.** Float addition is not associative, so a canonical order makes the bytes independent of load order.
4. **Replace**: one field, whole, exported, and only by a pack with a hard dependency on its owner (ADR 0011). Two packs replacing one field, neither depending on the other: refused, naming both. That is what `fragments.rs` does for placements; ADR 0011 itself lets the last in load order win, so the ADR must say which applies here.
5. **Names** are in the pack's namespace, as `fragments.rs` checks today.
6. **Compatibility packs** depend on both mods and may disable or replace a contribution of either. This is Terratonic's role, made explicit. It also fixes audit defect 7.
7. **Everything is validated merged**: caps, bounds, octave budget. An error lists each pack's share of the budget.
8. **Biome ties**: today a mod biome inside a shipped box never wins (audit defect 1). Prefer the smaller box, then the name. This may change shipped borders; check against the goldens.

Compared with Lithostitched: no priorities to negotiate, and no silent winner. The price is that a mod cannot express "after everyone else", except by a compatibility pack.

**Two mods that each want to replace the whole land** cannot be merged by arithmetic. Later option: weighted **regions** (TerraBlender), each with its own height field and soft edges. Until then, refusing is honest.

### 5.7 Surface rules, water channels, caves, features

- **Surface rules**: an ordered list, first match wins, with closed conditions: biome, depth under air, height range, slope, shore band, a field above a threshold. Mods add rules in named stages (`before`, `main`, `after`), sorted by name inside a stage. They only turn solid into solid, within `surface_depth`.
- **Strata** below the surface break "uniform default block". Declare them with height ranges: a chunk wholly inside one stratum stays uniform.
- **Water channels**: routing, carve and still water are engine code (ADR 0016). Data gives a `rain` field, a minimum catchment, width factors, and **named profiles as splines** (distance over width → share of the depth). A biome names its profile. This is TerraFirmaCraft's enum, as data. The global map reads the final `height` slot, so a mod's mountains move the water.
- **Caves and features**: already closed kinds with parameters. Extend fragments to cave terms and biomes. A cave term may take a field as mask instead of its own noise.

### 5.8 Cost bound

- Merge identical nodes at load, so each distinct node is evaluated once per column. Cost = Σ octaves + a small sum over other nodes.
- Today: 13 octaves in 2D. From about 23 to 36 ns per octave and column (audit's 0.30 to 0.48 ms per 1,024 estimates), a cap of **40 octaves** gives about 0.9 to 1.5 ms per cold chunk column, and 1 to 1.5 s for the 1.05 M nodes of the global map, single-threaded [I, extrapolated].
- `worldgen-surface-cold` is already over budget (1,500 µs, accepted debt 2,100). Set the cap after a benchmark; the shipped pack should not use more octaves than now.
- Also cap node count, nesting depth, points per spline, fields, contributions and file size, before any merge work.

### 5.9 What must stay engine code, and why

| Part | Reason |
|---|---|
| Node arithmetic, noise, hashing | Determinism; goldens |
| Order of layers, merge phases | Order independence; no cycles |
| Band density, lattice, exits | Proof of uniform chunks; free to optimise without breaking packs |
| Biome weights and nearest box | Continuity guarantee |
| Global map, carve, water levels | Global computation; still water is an invariant (INV-33) |
| Cave seals, feature pull | Proofs across chunk borders |
| Caps and validation | A pack is not trusted |

Scripts keep the place ADR 0015 gave them: a later pass per chunk, on its own buffer. It must declare its height range and mask, or every uniform chunk is lost [I].

### 5.10 Keeping the format stable

- Each world stores its settings verbatim, so **old formats must stay readable**: a pure function turns format 1 into format 2, tested by the goldens.
- Add nodes, never change one's meaning. A changed meaning is a new node name.
- Single precision from day one; f32 semantics are part of the format.
- Only `exports` are a public contract between packs.
- `exports` and the slot list are what ADR 0015 lacked: it refused a *public density graph*. This is a public list of 2D fields and three slots. It still needs a new ADR amending 0015.

### 5.11 Suggested order

1. Fix unchecked bounds (audit defect 3) and the world written before `OutOfWorld` is known (defect 2). Both become reachable by mods.
2. Fields and slots, shipped file converted, **goldens unchanged**. No new power for mods yet.
3. Map tool: draw any field, slot or contribution; load fragments. Hytale's missing preview shows the need.
4. Contributions, exports and replace in fragments.
5. Biome shapes. 6. Surface rules. 7. Channels.

---

## 6. Strongest counter-argument

**We may be building a platform before the land.** There is no outside modder yet. Family (a) with five more parameters (ridges, warp, a third spline, biome offsets, river profiles) would give most of the visible gain. Its bounds are trivial and its public surface is small. Each world snapshots its settings, so every node shipped must be readable and bit-identical for as long as worlds live. Hytale has spent since 2021 on its graph, and Mojang still reworks its own.

Answer [I]: step 2 costs little more than those five parameters, because it only names what exists, and the 2D limit removes the parts that hurt others (caches, 3D graphs, warps). But if step 2 moves the goldens or costs more than about 10 % of a cold chunk, stop there and take family (a).

## 7. Not verified

- Speed of an interpreted field program in our crate; the octave cap.
- That the rewritten shipped file is bit-identical.
- That the smaller-box rule leaves shipped biome borders unchanged.
- Steepness produced by biome offsets with the shipped climate noises.
- Hytale: whether its code derives bounds internally; how biome packs merge beyond same-id override.
- Lithosphere's and the Hytale guide's statements: read as search extracts, not on the page.
- Broad opinion of Minecraft pack authors on the 26.x changes.
