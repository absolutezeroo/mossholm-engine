# Biome tinting in voxel games: technique, art direction, data design

Scope: how voxel games tint grass / foliage / water per biome, how that data reaches the client, how it is blended, how it is authored, and what that implies for our data design (`blocks.ron`, paletted 32^3 chunks, server-side `game_worldgen`, client vertex colours, toon shader). Research done 2026-12-07; every claim below is backed by a fetched page unless marked "search snippet only".

## Q1. Minecraft (Java and Bedrock): colormaps, tinted blocks, overrides, transport, blending

### Takeaway
Minecraft multiplies a greyscale texture by a tint colour. Grass, foliage and dry foliage come from 256x256 colormaps indexed by the biome's *base* temperature and downfall, with a short list of hard-coded or data-driven per-biome overrides. Water has no colormap: it is a per-biome constant. The biome itself, not the colour, travels to the client, at 4x4x4 granularity per chunk section. The client then averages colours over a square of configurable radius (Java `biomeBlendRadius` 0-7, default 2, so 5x5).

### Cited Findings
**Tint mechanism and tinted blocks**
- Tinted textures are "the base texture multiplied by a tint, such as the biome color". Grass is "usually picked from a dedicated grass colormap, with some exceptions", foliage from a foliage colormap. Water colours "are always predefined, and are never picked from a colormap". Leaf Litter is the only block using the dry-foliage colormap. — [minecraft.wiki: Color](https://minecraft.wiki/w/Color)
- Colormaps are 256x256 `grass.png`, `foliage.png` and `dry_foliage.png` (Java: `assets/minecraft/textures/colormap`; Bedrock: `textures/colormap`). Only the lower-left triangle is used. The bottom-right corner is temperature = 0 and downfall = 0; temperature rises to 1.0 along X and downfall along Y. Out-of-range values clamp to the nearest edge colour. — [minecraft.wiki: Biome](https://minecraft.wiki/w/Biome)
- Users of each map: `grass.png` covers grass blocks, short and tall grass, ferns, sugar cane, bushes, and pink petal and wildflower stems. `foliage.png` covers vines and oak, jungle, acacia, dark oak and mangrove leaves. `dry_foliage.png` covers leaf litter. — [minecraft.wiki: Biome](https://minecraft.wiki/w/Biome)
- The lookup uses the *base* temperature and downfall, so altitude does not change grass colour. Altitude only lowers the effective temperature for snow: from Y=81 up, it drops by 0.00125 (1/800) per block, plus XZ noise at Y=81. — [minecraft.wiki: Biome](https://minecraft.wiki/w/Biome)
- Biome-independent constants: spruce leaves #619961 and birch leaves #80a755 in Java. Bedrock reads them from `evergreen.png` and `birch.png` colormaps instead. — [minecraft.wiki: Biome](https://minecraft.wiki/w/Biome); [minecraft.wiki: Color](https://minecraft.wiki/w/Color)

**Per-biome overrides ("special plant tints")**
- Swamp grass is #4c763c where an XZ noise value < -0.1, else #6a7039. Swamp foliage is #6a7039. Mangrove swamp uses the same grass rule with foliage #8db127.
- Dark forest grass is `(colormap colour AND #fefefe)` averaged with #28340a, which gives #507a32 in vanilla.
- Badlands grass is #90814d, foliage #9e814d. Cherry grove grass and foliage are always #b6db61. Pale garden grass is #778272, foliage #878d76. — [minecraft.wiki: Biome](https://minecraft.wiki/w/Biome)
- In Bedrock, swamp colours come from colormaps, not hard-coded values. Bedrock has more unique per-biome water colours than Java, and biome JSON files are client-side. — [minecraft.wiki: Biome](https://minecraft.wiki/w/Biome)
- Java data-pack biome fields:
  - `water_color` is required.
  - `grass_color`, `foliage_color` and `dry_foliage_color` are optional. Without them, colour "depends on downfall and temperature".
  - `grass_color_modifier` is `none` (default), `dark_forest` or `swamp`.
  - The top-level `temperature` "controls gameplay features like grass and foliage color". `downfall` "controls grass and foliage color".
  — [minecraft.wiki: Biome definition (Java Edition)](https://minecraft.wiki/w/Biome_definition_(Java_Edition))
- Version history of these fields:
  - 20w30a added the grass, foliage, water and water-fog colour fields.
  - 25w08a (1.21.5) added `dry_foliage_color`.
  - 25w42a (1.21.11) removed `fog_color`, `sky_color` and `water_fog_color` from the biome effects and added an `attributes` map of "environment attributes".
  - 25w44a lets colour fields be "a hex-string or array of red, green, blue floats" as well as a packed int.
  — [minecraft.wiki: Biome definition (Java Edition)](https://minecraft.wiki/w/Biome_definition_(Java_Edition))

**Water, fog, sky**
- Underwater fog is #050533 in most Java biomes. Default sky fog is #c0d8ff in Java and #abd2ff in Bedrock. Example overrides: mangrove swamp water #3a7a6a; Bedrock swamp water #617b64 at 65% surface opacity and warm ocean at 55%. — [minecraft.wiki: Biome](https://minecraft.wiki/w/Biome)
- Sky and fog colours are blended differently from plant colours: a Gaussian blur over a 5x5x5 area around the camera block. — [minecraft.wiki: Biome](https://minecraft.wiki/w/Biome)

**How biome data reaches the client**
- Each chunk section carries a biome Paletted Container of 64 entries, "representing 4x4x4 biome regions in the chunk section". The container is single-valued (0 bits per entry, one global biome id), indirect (1-3 bits per entry plus a local palette) or direct (7 bits per entry in vanilla, which depends on the size of the biome registry). x varies fastest and y slowest. — [minecraft.wiki: Java Edition protocol/Chunk format](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format)

**Biome Blend (client-side)**
- Java `options.txt` key `biomeBlendRadius`: "Radius for which biome blending should happen", values 0-7, default 2. — [minecraft.wiki: Options.txt (Java Edition)](https://minecraft.wiki/w/Options.txt_(Java_Edition))
- The blend "sets the side length of a square centred on a block; plant or water colours of all biomes in that square are averaged". The Biome page calls it Java Edition only. — [minecraft.wiki: Biome](https://minecraft.wiki/w/Biome)
- The Options page shows Biome Blend under Video Settings > Quality & Performance with only "3x3 (fast)" and "5x5 (normal)". This conflicts with the 0-7 radius range in options.txt. The Options page may describe a newer or different settings UI; I could not resolve which. — [minecraft.wiki: Options](https://minecraft.wiki/w/Options)
- (Search snippet only) Mojang bug MC-149181: biome blend "caused massive stuttering when loading chunks or when placing/breaking blocks", fixed in 19w45a. — [Mojira MC-149181](https://bugs-legacy.mojang.com/browse/MC-149181)
- (Search snippet only, mod author claims) Better Biome Blend allows up to 29x29 "without performance cost vs vanilla" but caps at 14x14 on Sodium "because biomes are now 3D instead of 2D". Another mod claims 31x31 using a 2D summed-area-table cache. — [Better Biome Reblend (Modrinth)](https://modrinth.com/mod/bbrb); [CurseForge: Better Biome Blend](https://www.curseforge.com/minecraft/mc-mods/better-biome-blend)

**Modding extension (OptiFine custom colormaps)**
- OptiFine supports three colormap formats:
  - "vanilla": temperature x humidity, "difficult to manipulate and is not recommended".
  - "grid": x = biome id, y = height, "each column in the colormap represents a single biome".
  - "fixed": a single colour.
- Per-block `.properties` files list `blocks=`, `source=`, `color=`, plus `yVariance` (random Y jitter before sampling, grid only) and `yOffset`. `palette.block.<image>=<blocks>` entries go in `color.properties`. Water, fog and sky use specially named PNGs (`water.png`, `underwater.png`, `fog0.png`, `sky0.png`).
- A 1-pixel-wide grid map "gives the same height-based color gradient across all biomes".
- Only the first `color.properties` among stacked packs is read.
— [OptiFine docs: Custom Colormaps](https://optifine.readthedocs.io/colormaps.html)

### Inferences
- In Minecraft the tint is *derived* data on the client: block id + biome id + biome table + colormap. The server never sends colours. For us, sending a small per-column or 4x4x4 "tint source" field (biome id or quantised climate) is the analogue. It keeps chunk payloads small and lets the client choose the blend radius.
- The fact that overrides exist at all is the key lesson. A pure temperature x downfall colormap was not art-directable enough, so Mojang layered on per-biome constants (cherry, badlands, pale garden), procedural modifiers (swamp noise, dark forest darkening) and, later, data-pack fields. A design that starts with "per-biome colour table, optional colormap fallback" skips that history.
- OptiFine's community moved from the triangular climate colormap to a "grid" (biome x height). That is evidence that authors find "one column per biome, gradient by height" easier to paint than a 2D climate triangle.
- The blend is a box average of biome colours, not of climate values. With 3D biomes, cost grows with radius cubed, hence the Sodium cap. A 2D column blend with a summed-area table or a separable box filter over a chunk-plus-border is the known fast path (mod claims, unverified).

### Gaps
- The exact pixel formula in vanilla (I recall `x = (1-T)*255`, `y = (1-T*D)*255` from memory, NOT verified on a fetched page) was not given by the pages read.
- I could not fetch the Mojira page body for blend-cost details, so I have no vanilla benchmark of per-radius cost.
- Whether Java blends with 3D biome sampling (since 1.18) or 2D sampling at the block's Y was not confirmed on a primary page.
- The Bedrock blend behaviour is unclear; the pages conflict.

## Q2. Other voxel games: Luanti, Vintage Story, Hytale, Veloren, (Valheim/Enshrouded)

### Takeaway
Luanti exposes a generic engine mechanism: a 256-entry palette image indexed by the node's `param2` byte, multiplied in hardware. Games like MineClone2/VoxeLibre store a per-node biome colour index in `param2` at mapgen. Vintage Story drives foliage and grass tint with climate and season maps. Hytale uses per-biome "Tint Provider" nodes in its worldgen and, per a third-party summary of Update 6, now blends tints across biome borders. I could not obtain primary sources for Veloren's colour code, or for Valheim or Enshrouded.

### Cited Findings
**Luanti**
- "A palette is a texture, which can contain up to 256 pixels", read left to right, top to bottom. Smaller palettes are expanded by repeating pixels: `color = palette[index / (256 / area)]`. — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- `paramtype2` modes:
  - `"color"`: full `param2` selects the colour, 256-pixel palette.
  - `"colorfacedir"`: top 3 bits pick from an 8-colour palette, low 5 bits are the rotation.
  - `"color4dir"`: 6 bits colour, 64-colour palette.
  - `"colorwallmounted"`: 5 bits colour, 32-colour palette.
  - `"colordegrotate"`: 3 bits colour.
  — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Hardware colouring "use[s] color multiplication". A per-tile static colour "overwrites every other coloring method", and white disables it.
- `overlay_tiles` are drawn on top and can take different hardware colouring. The docs' grass example comments "The dirt tile disables palette coloring" (that is, only the grass overlay is tinted), and warn that "Using too much overlays might cause FPS loss".
- `palette_index` metadata carries the colour between node and item forms when dug or placed.
— [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- MineClone2: `mcl_core:dirt_with_grass`, tall grass, ferns, reeds and clover use `mcl_core_palette_grass.png`; foliage uses `mcl_core_palette_foliage.png`; water uses `mcl_core_palette_water.png`. The maintainer describes it as a "param2 palette". This comes from an issue thread, not official docs. — [minetest-mapserver issue #369](https://github.com/minetest-mapserver/mapserver/issues/369)

**Vintage Story**
- "As the seasons change, the color of the foliage shifts. In the month before the season officially changes, foliage takes on the cast of the upcoming season." By season:
  - spring: "Trees and grass are vibrant green"
  - summer: "paler foliage"
  - autumn: foliage "turns bright red and orange"
  - winter: "pale gray"
  "The exact effect of the current season depends on the area of the map that the player is in." — [Vintage Story wiki: Seasons](https://wiki.vintagestory.at/Seasons)
- A search snippet of the official wiki says foliage colour changes do not affect flowers and crops as of 1.16. — [Vintage Story wiki: Seasons (search snippet)](https://wiki.vintagestory.at/Special:MyLanguage/seasons)
- The mod "Solaria's Sauce" describes itself as modifying "climate and seasonal foliage tints". It "adds a grass tint climate map" and makes soil blocks use it "instead of foliage tint", which implies vanilla soil/grass shares the foliage climate tint. — [Solaria's Sauce mod page](https://mods.vintagestory.at/show/mod/61077)

**Hytale**
- From the official 2019 blog post, marked outdated:
  - "Hytale's creative tools can be used to change the RGB tint of any block."
  - An example area is "composed of the same basic grass block" with "RGB balance shifted to the extremes", for example blue-shifted for mood.
  - Particles "can be tinted in the same way as blocks".
  — [Hytale: Exploring Hytale's block tech](https://www.hytale.com/news/2019/2/exploring-hytale-s-block-tech)
- In worldgen biome assets, a Tint Provider is one of five root structures: "Logical function nodes that determine a color code that can be used by certain material types. Typically this will be grasses and soils." — [CurseForge support: Hytale world-gen, how to edit and create biomes](https://support.curseforge.com/support/solutions/articles/9000273607-world-gen-how-to-edit-and-create-biomes)
- (Third-party summary, not primary) Update 6: terrain and foliage tints blend gradually across biome borders instead of switching abruptly. — [BisectHosting: Hytale Update 6 patch notes](https://www.bisecthosting.com/blog/hytale-update-6-patch-notes-new-features-revealed-launch)

**Veloren**
- The docs' `scatter.rs` ties grass *placement* to column temperature and humidity through `close()` falloffs around config targets. This is a search snippet only; I did not see the colour assignment. — [docs.veloren.net scatter.rs](https://docs.veloren.net/src/veloren_world/layer/scatter.rs.html)

**Stylized non-voxel references (vertex-colour palettes)**
- Dorfromantik: each model's faces go into "up to five vertex color channels" that "are linked to biome-specific color sets, in which we handpick the colors". This supports "smooth biome blending" with a consistent colour identity. Palettes are checked in grayscale for value first, then hue and saturation are added for mood. — [80.lv: How Dorfromantik expands its cozy world](https://80.lv/articles/how-dorfromantik-expands-its-cozy-world-through-minimalist-design)
- Halo Infinite's biome shader "predominantly used 3 color gradient mapping instead of a full albedo" (search snippet). — [80.lv: biome uber shader in Halo Infinite](https://80.lv/articles/take-a-look-at-this-biome-uber-shader-in-halo-infinite/?amp=1)

### Inferences
- Luanti's `param2` palette is the closest analogue to "tint stored in the chunk". It costs 8 bits per node and the colour is baked at mapgen, so it does not change when the biome table changes. That is fine for Luanti but rigid for us. Storing a tint *index* per block would also bloat our paletted chunks, since each (block, tint) pair becomes a distinct palette entry.
- Vintage Story and Minecraft both separate the *tint source* (climate/season map) from the *block* (which only declares that it uses map X). That separation is the pattern to copy.
- Grass in Luanti and Minecraft is "untinted dirt side + tinted grass top/overlay". With our per-vertex colours this becomes "tint applies per face": top face always, side faces only on the grass band.

### Gaps
- Veloren: the raw source of `world/src/column/mod.rs` returned 404 on both docs.veloren.net and GitLab raw. Colour constants and approach are unverified.
- Vintage Story: the official JSON property names (believed to be `climateColorMap` / `seasonColorMap`) and the map axes could not be confirmed. The wiki page and apidocs URLs tried returned 404.
- Hytale: no primary-source detail on Tint Provider fields (constant, gradient or noise) or the blending algorithm. The Update 6 blend claim is third-party.
- Valheim and Enshrouded: no primary sources found in budget (not searched specifically).

## Q3. Artistic side: making tint look good in a stylized/toon game

### Takeaway
I found little primary material specific to voxel tint art direction. What exists points to the same rules: hand-pick a curated palette per biome rather than sampling a continuous climate gradient; check value first in grayscale; let biomes bleed but iterate palettes so the mixes look good; and use lighting and atmosphere (fog, sky) as part of the biome palette.

### Cited Findings
- Dorfromantik:
  - palettes are hand-built "almost as if we were painting an image"
  - capped at five colour channels per asset to avoid noise
  - checked in grayscale for a readable value structure before adding hue and saturation
  - because biomes bleed into one another, they iterate heavily on palettes
  — [80.lv: Dorfromantik](https://80.lv/articles/how-dorfromantik-expands-its-cozy-world-through-minimalist-design)
- Sable (Shedworks): per-biome and environment customisation "added variety, changed tone, and provided the framework for the day-night cycle" (search snippet). — [Game Developer: How Shedworks refined the art of Sable](https://www.gamedeveloper.com/marketing/how-shedworks-refined-the-art-of-sable-in-pursuit-of-readability)
- Season (Scavengers Studio): shifting palettes across altitude and biomes was handled by moving from per-object shadow tints to lighting shifts (search snippet). — [Unreal Engine tech blog: the illustrative look of Season](https://www.unrealengine.com/en-US/tech-blog/creating-the-illustrative-look-of-season-using-unreal-engine)
- Minecraft's own art fixes are hand-set constants. Dark forest darkens the colormap colour (`(c AND #fefefe)` averaged with #28340a), and cherry grove and pale garden use fixed hand-picked colours. — [minecraft.wiki: Biome](https://minecraft.wiki/w/Biome)

### Inferences
- Muddy borders come from averaging two saturated, hue-distant colours in sRGB, which lowers chroma at the midpoint. Two mitigations follow: blend in linear or perceptual space (OKLab or similar), and have the artist author the pairs of biomes that actually touch so the midpoint stays on-palette. This is standard colour theory; I found no game-specific source in budget.
- For toon shading, the tint should multiply albedo *before* lighting quantisation (bands), so a biome colour shifts the whole ramp. Shadow tint and fog per biome (Minecraft's fog/sky/water per biome; Season's lighting shift) add more biome identity than grass hue alone.
- Seasons (Vintage Story) are naturally a second, global "time" axis on the same tint lookup. For an MMO with a shared world they are cheap: one uniform, not a chunk change.

### Gaps
- Not found: Horizon Zero Dawn "ecotope" colour talk, Breath of the Wild or Sea of Thieves palette talks. Targeted GDC Vault searches were not done within budget, and the generic search returned none.
- No primary source found on toon shading combined with tinted vertex colours specifically.

## Q4. Data design: expressing tint in content data, versioning, modding

### Takeaway
Every surveyed system splits tint into three things. The block declares a *tint channel* (grass, foliage, water, none), optionally per face. A biome or climate source defines the colour for each channel: Minecraft biome JSON fields, Vintage Story climate/season maps, Hytale Tint Provider. The client blends. Colormaps (2D climate textures) exist but have proven hard to author, and every system adds per-biome overrides on top.

### Cited Findings
- Minecraft's block side is "tintindex" in models (name not verified on a fetched page). The biome side uses the data-pack fields `grass_color`, `foliage_color`, `dry_foliage_color`, `water_color` and `grass_color_modifier`, with the climate colormap as fallback. — [minecraft.wiki: Biome definition (Java Edition)](https://minecraft.wiki/w/Biome_definition_(Java_Edition))
- Format evolution: the colour value went from a packed int to "hex-string or array of red, green, blue floats" (25w44a). Fog and sky moved out of biome effects into environment attributes (25w42a). This is evidence that tint and atmosphere data keep growing, so the schema should be extensible. — [minecraft.wiki: Biome definition (Java Edition)](https://minecraft.wiki/w/Biome_definition_(Java_Edition))
- OptiFine custom colormaps: per-block files map `blocks=` to a colormap source and format (vanilla, grid or fixed), which lets packs add tint channels to arbitrary blocks. Stacked packs conflict because only the first `color.properties` is read. — [OptiFine docs: Custom Colormaps](https://optifine.readthedocs.io/colormaps.html)
- Luanti: node definition `palette` + `paramtype2 = "color"`; colour index stored per node; `palette_index` preserved through item form. — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Hytale: tint lives in the biome worldgen asset (Tint Provider), not the block. — [CurseForge support: Hytale world-gen](https://support.curseforge.com/support/solutions/articles/9000273607-world-gen-how-to-edit-and-create-biomes)

### Inferences (proposed design for our stack, not sourced)
- **Blocks (`blocks.ron`).** Add `tint: None | Grass | Foliage | Water | DryFoliage`, plus an optional per-face mask (for example `tint_faces: Top` or `TopAndSideBand`). Keep `color` as the greyscale or neutral base that gets multiplied, and as the fallback when no biome data exists (inventory icons).
- **Biomes (new `biomes.ron`).** Per biome, give `grass`, `foliage` and `water` sRGB colours, plus fog, water-fog and sky. Allow an optional noise modifier (swamp-style two-colour noise) and an optional `variation` (small hue or value jitter amplitude). Explicit tables beat a 2D colormap for authoring, and a climate colormap could be added later as one *kind* of source if needed. Key biomes by a stable string name, not by numeric id, for modding and versioning.
- **Transport.** The server already knows the biome per column. Send a per-column biome id (32x32 = 1024 u8/u16) with each chunk column, or a 4x4x4 paletted container per chunk like Minecraft. Do not send colours and do not bake tint into `BlockId`, so a palette or table change needs no world migration. Adding a field to `ChunkPayload` changes the protocol (PROTOCOL_VERSION + 1, golden test). Biome ids on the wire need a registry handshake or a content hash, like block ids.
- **Client blending.** Compute a blended colour per column per tint channel over the chunk plus a border (needs neighbour biome data), using a separable box or Gaussian filter in linear RGB or OKLab, at a radius chosen by a quality setting. Cache this per chunk column, invalidate it only when a neighbour's biome data arrives, and feed it to the mesher. Vertex colour becomes base × tint × AO. Per-vertex (corner) sampling of the blended field gives smooth gradients across faces for free.
- **Seasons and time.** Apply as a global uniform shift in the shader, not in mesh data, so no remesh is needed.

### Gaps
- No primary source compared the authoring cost of colormap textures vs per-biome tables; the OptiFine "not recommended" note is the only direct evidence.
- I did not verify how Minecraft versions or synchronises the biome registry ids to the client (registry sync in the configuration phase).
