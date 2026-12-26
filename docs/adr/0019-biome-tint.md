---
status: Accepted (2026-12-23)
date: 2026-12-08
decision-makers: project owner
consulted: Claude agent (notes `research_notes/Voxel biome tint/tinting_games_and_art.md` and `tinting_engineering.md`)
---

# ADR-0019: Biome tint: per-column biome ids in `ChunkData`, colours in the content, blended client-side into the vertex colour

> Owner's decision on 2026-12-08: per-biome tint (the same grass block tinted according to the biome) is wanted, and done well. Accepted on 2026-12-23.

## Context and problem statement

Today, each block has a fixed colour (`color` in `blocks.ron`), converted to linear and multiplied by the AO in `ATTRIBUTE_COLOR` (`crates/game_client/src/terrain/chunks.rs`). A plain and a savanna would therefore have the same grass, unless a block is created per biome. All the games studied separate three things: the block declares a tint **channel** (grass, foliage, water); the biome gives the colour of each channel; the client blends the colours at borders (Minecraft, Vintage Story, Hytale, Dorfromantik). The biome is only known to the server (`game_worldgen`, ADR 0015): we must decide what travels, in which form, how the client blends, where the tint enters rendering, and how it is written in packs. Adding a field to `ChunkData` changes the wire format (INV-06).

## Decision drivers

- Bandwidth and caps: a `ChunkData` is capped at 65,538 bytes (ADR 0005, INV-19).
- The client regenerates nothing and does not know the seed (ADR 0015, INV-21).
- No seams at chunk edges, no extra remeshing to manage.
- Rendering cost: no new vertex attribute, a single shared material (`crates/game_client/AGENTS.md`).
- Art direction: colours chosen by hand per biome, changeable without a world migration or a protocol change.

## Considered options

What travels:
1. **2D biome ids per column, at block resolution (32 × 32), paletted, in each `ChunkData`.**
2. 3D 4 × 4 × 4 grid per chunk, like Minecraft before 26.4.
3. RGB colours computed by the server (per column, or per block).
4. Tint written into the block id (`grass@plains`, `grass@desert`), Luanti style (`param2`).
5. The client recomputes climate and biome from the seed.

Where the tint enters:
- V. **Multiplied into `ATTRIBUTE_COLOR` at meshing.**
- S. Per-column tint map in a `ShaderBuffer` read by the shader (`MeshTag`).

## Decision

Chosen options: **1 and V**.

**Data model (packs, `game_content`).**
- Block: new `tint` field (`none` by default, `grass`, `foliage`, `water`, `dry_foliage`) and optional face mask `tint_faces` (`all` by default, `top` for a grass whose top only is tinted). The registry (`game_voxel`) keeps these two values per `BlockId`, like the colour: they are data, not flags.
- The `color` of a tinted block becomes the **neutral base** (light, low saturation) multiplied by the tint; for an untinted block, nothing changes.
- Per-biome colours in a pack data file (`tints.ron` *(planned)*), separate from `worldgen.ron`: colour belongs to art, climate to generation. Biomes are designated there by their **stable namespaced name** (`core:plains`), the same as in `worldgen.ron`. Each entry gives one sRGB colour per channel; a `default` entry serves inventory icons and any display outside the world. A biome of `worldgen.ron` without an entry is an error collected by the validation (no silent fallback).
- Later, without changing anything on the wire: a per-biome noise modifier (two colours chosen by a position noise, like Minecraft's swamp), computed client-side from the position alone, **never from the seed**; a **colour map** (climate → colour texture) as an authoring tool, converted into a table at load time.
- The client receives the tint table (biome names and colours, never the climate points or the surface rules) in the registry snapshot (ADR 0012); it is part of the content hash. As long as the snapshot does not exist (step N8), the client reads `tints.ron` from its local pack, the same temporary deviation as the one in the amendment of ADR 0012.

**Transport (`game_protocol`).**
- `ChunkData` gains a `biomes` field *(planned)*: the biome ids of the 32 × 32 block columns of its chunk column, as `Uniform(BiomeId)` or paletted (1, 2 or 4 bits per entry, bounded palette), with a direct variant if a column exceeds the palette. Variants and caps set at implementation; bounded decoding before any allocation (INV-19), palette indices checked, ids checked against the received table (an unknown id makes the chunk invalid: log and drop, like an unknown `BlockId`).
- `BiomeId` *(planned)*: index into the snapshot's tint table, ordered deterministically (pack load order then name). It is **never persisted**: the server derives it from `game_worldgen`'s `ColumnData` for each chunk sent, including a chunk read back from the database.
- Sizes (calculations from the notes, 32³, default view of 197 columns × 9 layers = 1,773 chunks): a single-biome column costs a few bytes; a column at 2 bits per entry, 256 bytes. Sent **once per column**, the map would cost at most ≈ 50 KB for the whole view; **repeated in each `ChunkData`**, as decided here, at most ≈ 454 KB in the worst plausible case, much less in practice since most columns have only one biome. That is at most 1.6 % of a chunk at the cap. We accept this redundancy (× 9) because it avoids a per-column interest state on the server side and a second "neighbours ready" criterion on the client side.
- Modified format: `PROTOCOL_VERSION` + 1 (the exact number depends on the network PRs in progress), entry in `PROTOCOL_CHANGELOG.md`, golden, round-trip proptest, fuzz target. If the registry snapshot is already on the wire, adding the tint table and the `tint` fields changes it too (same increment).

**Client-side blending (`game_client`).**
- The client keeps the biome map of each present column. All chunks of a column carry the same map: a different map for an already known column is a protocol error (log then disconnection, like a revision gap, ADR 0014).
- **Once per column**, per channel: a padded map of (32 + 2r)² biomes → colours, taken from the column and its 8 horizontal neighbours, then a separable box blur with sliding sums (Sodium model, constant cost per texel whatever r). The radius r is a quality option (0 = sharp edges); r ≤ 32 only needs the 8 neighbours. Default value to be tuned by eye (Minecraft: r = 2, i.e. 5 × 5).
- Blending space: **linear RGB** first (it is the space of vertex colours, interpolated by the GPU, at no extra cost), Oklab if an art review sees dull midpoints; a single place in the code. Sums are done in integers, so that two neighbouring columns compute **exactly** the same corner on their shared edge.
- Result stored as a **33 × 33 corner lattice** per column and per channel (each corner = average of the 4 block columns that touch it, integrated into the blur): each vertex reads its colour directly, and chunk edges match by construction. Memory on the order of 2.5 MB for 197 columns × 3 channels in RGBA8 (calculation from the notes); exact format to be chosen at implementation (8-bit linear can create banding in the darks).
- Computed in async tasks (`AsyncComputeTaskPool`), cached per column, invalidated only when one of the 9 columns is unloaded or when the quality option changes (then everything is remeshed, which is rare).
- **Remeshing**: no new rule. A chunk is only meshed if its 26 neighbours are present (ADR 0014), so the 8 neighbouring columns already have their map, since it travels in each chunk.

**Entry into rendering.**
- Vertex colour = linear base of the block × tint (lattice corner, if the block has a channel and if the face is in `tint_faces`) × AO light. Nothing changes for untinted blocks. No new attribute, no shader or material change. Water (`tint: water`, ADR 0017) goes through the same path, in its list of translucent faces.
- The vertex colour is the albedo: the tint is therefore applied **before** the band quantisation of the future `ToonMaterial`, and shifts the whole ramp.
- **Greedy meshing** (when it arrives): two faces only merge if all their vertex attributes are equal. As for AO, they only merge if the tint is uniform over the quad: the interior of biomes merges, the blend bands (2r + 1 blocks) do not.
- **Seasons**, later: a global shader uniform, without remeshing or per-chunk messages. Tinted vertices will need to be marked (for example via the alpha channel of the opaque material's colour): to be designed with the `ToonMaterial`, not decided here.

**Art rules (`toon-rendering` skill to be completed by the implementation PR).**
- One palette chosen by hand per biome, not a continuous climate gradient (lesson from Dorfromantik and from Minecraft's successive overrides).
- Check values in greyscale before adding hue and saturation; keep a value contrast between grass, foliage and ground.
- Choose together the colours of biomes that touch, so that the midpoint of the blend stays within the palette; avoid mixing two saturated colours of opposite hues (dull midpoint).
- Light neutral bases, the colour comes from the table; a per-position value variation (hash of (x, z), without networking) can give a "patchy grass" look.
- Before/after capture in each PR that touches the table (client rule).

> Summary: in the context of a cartoon voxel world in which only the server knows the biomes, facing the need for grass, foliage and water that change colour according to the biome without seams or network overhead, we choose to send per-column biome ids, paletted, in each `ChunkData`, to keep per-biome colours in the packs, and to blend once per column on the client side into a corner lattice multiplied into the existing vertex colour, to get a tint that artists can tune and that is independent of the protocol, accepting a protocol increment, a map repeated in the chunks of a same column and limited face merging in the blend bands.

**Amendment (2026-12-08, ADR 0022):** tint and AO are no longer multiplied together into `ATTRIBUTE_COLOR`: `COLOR.rgb` carries the blended biome tint and `COLOR.a` the AO, and a flag in `UV_1` tells the shader where the tint applies (tinted faces, overlay layer such as the grass side), so that only the overlay of a face can be tinted.

**Amendment (2026-12-26, Proposed, waiting for the owner's approval; ADR 0080):** nothing of this ADR was built then; its transport, as changed here, is since the same day (protocol 35, `docs/specs/sky.md` step 10), neither compiled nor tested yet. Its drawing half describes a vertex that no longer exists: there is no `ATTRIBUTE_COLOR` and no `ToonMaterial` any more, a packed vertex names its block's tint in a table (ADR 0022, amendment of 2026-12-21). What is kept, and what changes:

1. **Kept: the transport.** Each `ChunkData` carries the biomes of its 32 × 32 columns, one value or runs of columns (at most 1,024, naming each column once, refused at decode otherwise; about 100 bytes where biomes meet, no larger than a palette there, with one thing to check instead of three), filled from the generator's per-column query, never persisted. The skies need it first.
2. **Changed: what an id is.** An index into the biomes that the world's hashed sky rules list (`skies/*.ron`, ADR 0080), 0 for a biome not listed. A client reads an index past the list as 0: it draws nothing wrong, and there is nothing to drop a chunk for. It replaces an index into a tint table. A world keeps its own copy of the generation's settings, so a table built from the packs could name other biomes than the world has. A tint table, when it comes, adds its biomes to the same list.
3. **Withdrawn: how the tint is drawn** (the corner lattice multiplied into the vertex colour, its remeshing and its greedy rule). A blended tint is a new design, made when the tint itself is built.

### Consequences

- Positive: the wire only carries ids; changing a colour requires neither a migration nor a protocol increment (only a new content hash).
- Positive: blending tunable on the client side, seams impossible by construction, no new remeshing rule.
- Negative: `PROTOCOL_VERSION` + 1; a few hundred KB at worst for a full view, because of the per-chunk repetition.
- Negative: the server must know the biome of each column sent, even for a chunk read back from the database (`game_worldgen`'s `ColumnData` gives it, to be cached).
- Negative: with V, greedy meshing will merge less in the blend bands; option S remains the fallback.
- Code and agents (implementation PR, not this ADR): `game_content` (`tint`, `tint_faces` fields, `tints.ron`, cross-validation with the biomes); `game_voxel` (registry); `game_protocol` (`BiomeId`, `biomes` field); `game_server` (filling from `ColumnData`); `game_client` (maps, lattice, multiplication); terms added to `docs/GLOSSARY.md` with this ADR.

### Confirmation

- `game_protocol` tests: golden, round-trip proptest, maximum size of the `biomes` field, invalid palette and ids refused without allocation; fuzz target.
- Pure blending test: two neighbouring columns give identical corners, bit for bit, on their shared edge; r = 0 renders the exact biome colours; a uniform map renders a uniform colour.
- `game_content` test: a biome without a tint entry, an unknown channel or an invalid mask are collected errors.
- Visual check: capture of a biome border with no seam at chunk edges, and review of the palettes in greyscale.
- To be called into question if the repetition of the map weighs more than a few percent of the measured streaming traffic (then send it once per column), or if greedy meshing loses too much in the blend bands (switch to S).

## Pros and cons of the options

### 2. 3D 4 × 4 × 4 grid
- Pro: cave biomes possible; proven model.
- Con: ≈ 227 KB for the view even at 2 bits; forces the client to interpolate before blending (Minecraft seems to be abandoning it in 26.4); surface tint is 2D in practice (Minecraft's `ColorResolver(biome, x, z)`, Sodium's 2D slices).

### 3. Colours computed by the server
- Pro: no table on the client side.
- Con: in 2D, three times the cost of ids per channel (≈ 0.6 to 1.8 MB for the view) and the format coupled to the art (a palette tweak resends everything); in 3D per block, 98,304 bytes per channel, beyond the 65,538-byte cap of a `ChunkData`; no blending setting on the client side.

### 4. Tint in the block id
- Pro: zero bytes of biome data.
- Con: multiplies the registry entries, enlarges the palettes of border chunks, makes editing ambiguous (place which grass?); a palette entry applies to the whole block, hence sharp edges without blending.

### 5. Climate recomputed by the client
- Pro: nothing to transport.
- Con: forbidden by ADR 0015 (`game_client` does not depend on `game_worldgen`) and by INV-21; the client would have to know the seed (map and ores predictable for a cheater); generation and data kept in phase across versions and mods; `f32` noise identical to the bit on all platforms, not guaranteed.

### S. Tint map in the shader
- Pro: the tint no longer depends on the geometry (greedy meshing crosses gradients), a biome change does not remesh.
- Con: shader extension, slot allocation, `MeshTag` may conflict with a `GpuComponentArrayBuffer`, bindless compatibility not verified. To be revisited if V limits merging too much.

## Open points and references

- **Not verified**: Minecraft 26.4 would move biomes to block resolution (wiki *Chunk format*, `/fillbiome` "*with block accuracy*", issue chunky-dev #1914); the content of the chunk network packet in 26.4 is not confirmed (the wiki page only talks about storage).
- **Not verified**: actual cost of blending in Rust (only operation counts exist); actual sizes of the maps on our generation (synthetic zlib figures).
- **Not verified**: the visual comparison linear / sRGB / Oklab (only the Better Biome Blend mod claims Oklab); Hytale's tint blending at biome borders (Update 6) is only known through a third-party summary.
- Default radius and cap of the quality option; storage format of the lattice; maximum size of the biome palette per column.
- Omitting the map in some chunks (for example uniform air): ruled out for now, because a neighbouring air column without a map would deprive the blending of data.
- Fog, sky and shadow tint per biome: outside this ADR.
- Sources: notes `research_notes/Voxel biome tint/` (minecraft.wiki *Biome*, *Color*, *Chunk format*, *Java Edition protocol/Chunk format*; Sodium `LevelColorCache.java` and `BoxBlur.java`; Luanti `lua_api.md`; Vintage Story wiki *Seasons*; 80.lv on Dorfromantik; Better Biome Blend; Bevy 0.20.1 sources `bevy_color`, `bevy_mesh`, `bevy_pbr`).
