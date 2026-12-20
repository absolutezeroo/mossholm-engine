# Leaves: rendering and light in voxel games (options for Mossholm)

Context read first: ADR 0042 and its two amendments (light per chunk on the client, sky falling
without loss through cells that do not hide their top/bottom face, `attenuation(...)` reserved
for leaves and water, the open point "whether sky light loses a level through leaves and water,
decided when those blocks exist", and the L5 note that "trees and water, W5, must keep this true
or be counted"); `crates/game_client/src/terrain/` (one shared terrain material on a
`StandardMaterial` base, a `texture_2d_array` indexed by a layer carried in `uv_b`, a custom
main-pass vertex shader, Bevy's own prepass and shadow shaders, one vertex layout so every chunk
shares one batch).

## 1. Minecraft: fancy vs fast leaves, culling, cutout_mipped, mip coverage, overdraw

### Takeaway
Minecraft draws leaves as an alpha-tested ("cutout, mipped") layer when see-through, and as plain
opaque blocks when not; the see-through mode is a known performance sink because faces between
adjacent leaves are not culled in vanilla, which is why OptiFine "Smart Leaves" and a family of
Sodium add-on mods exist. Since 1.21.11 the toggle is its own video setting, "See-Through Leaves".

### Cited Findings
- 1.21.11 snapshot 25w41a: "The transparency of leaves is now controlled by the 'See-Through Leaves' setting" (previously part of Fast/Fancy graphics) — [Minecraft Wiki, Leaves (history)](https://minecraft.wiki/w/Leaves)
- 1.21.11: "The gaps between leaves are now dark green instead of black when the 'See-Through Leaves' video setting is disabled" (the opaque mode renders the texture's transparent pixels with a fill colour) — [Minecraft Wiki, Java Edition 1.21.11](https://minecraft.wiki/w/Java_Edition_1.21.11)
- History: 2010 "Leaves now use an opaque texture and act like opaque solid blocks" under Fast graphics; 14w25b "all transparent pixels are rendered fully opaque" in Fast — [Minecraft Wiki, Leaves](https://minecraft.wiki/w/Leaves)
- Leaves "can't be seen through with Fast graphics or fancy leaves turned off"; in Bedrock, leaves fully surrounded by full blocks render opaque — [Minecraft Wiki, Leaves](https://minecraft.wiki/w/Leaves)
- A 2021-era bug report notes the Fast graphics tooltip mentions transparency for "various blocks", but leaves are the only block affected by the setting — [Mojang bug tracker search results, MC-245854 area](https://bugs-legacy.mojang.com/browse/MC-245854) (seen as a search snippet only; unverified in full)
- Render type: `minecraft:cutout_mipped` maps to `RenderType#cutoutMipped()` for chunk rendering; leaves are the documentation's example; items use a non-mipped cutout because mipmapping makes held/dropped items look wrong — [Forge docs 1.19.x, Render Types](https://docs.minecraftforge.net/en/1.19.x/rendering/modelextensions/rendertypes/)
- Older `LeavesBlock` code returned the cutout-mipped layer with fancy graphics and the solid layer otherwise — [Forge forum, 1.15.2 thread](https://forums.minecraftforge.net/topic/86089-1152-solved-how-to-archive-transparent-leaves) (community post quoting decompiled code)
- Leaf litter shipped with non-mipped cutout in 25w02a and showed "severe aliasing" (MC-279277); MC-264150: cutout textures with translucent pixels render differently with and without mipmapping — [MC-279277](https://bugs.mojang.com/browse/MC-279277), [MC-264150](https://bugs-legacy.mojang.com/browse/MC-264150) (search snippets)
- 1.21.11 added a texture filtering option (None, RGSS shader-based, Anisotropic 2x/4x/8x) — [Java Edition 1.21.11](https://minecraft.wiki/w/Java_Edition_1.21.11)
- Leaf culling mods: Cull Leaves is "a recreation of the OptiFine feature 'Smart Leaves'", "Adds culling to leaf blocks, providing a huge performance boost over vanilla" (no numbers given) — [Cull Leaves, Modrinth](https://modrinth.com/mod/cull-leaves)
- Sodium Leaf Culling has modes: default "Solid Aggressive" renders the inside of large leaf masses as solid FAST leaves while keeping the outer ones FANCY; "Hollow" renders only the outer layers ("best performance, but terrible visuals") — [Sodium Leaf Culling, CurseForge](https://www.curseforge.com/minecraft/mc-mods/sodium-leaf-culling) (via search summary)
- Complex Leaf Culling marks faces shared between adjacent leaf blocks as invisible during mesh building — [Complex Leaf Culling, Modrinth](https://modrinth.com/mod/complex-leaf-culling) (via search summary)
- Mip coverage loss: when mipmaps average alpha, coverage drops and thin features vanish at the 0.5 cutoff ("the texture disappears" by mip 5 in the author's flower test); fixes compared: Ben Golus's shader-side `alpha *= 1 + lod*0.25`, Gebhardt's lerp toward the 2x2 max (c≈0.75, cheap, keeps shape), Castaño's coverage-preserving remap (never disappears but thins), max-downsampled SDF alpha (best shape, colour leaks unless premultiplied, breaks atlases); hashed alpha + TAA was rejected *because outlines computed from depth flicker after TAA or blur before it* — [lisyarus, Exploring ways to mipmap alpha-tested textures](https://lisyarus.github.io/blog/posts/exploring-ways-to-mipmap-alpha-tested-textures.html)
- Coarser mips used for alpha thresholding make "most fragments fail the alpha test" — [Wyman & McGuire, Hashed Alpha Testing (NVIDIA)](https://research.nvidia.com/sites/default/files/pubs/2017-02_Hashed-Alpha-Testing/Wyman2017Hashed.pdf) (search snippet)
- Alpha to coverage is the classic anti-aliasing for alpha-tested foliage; it needs MSAA — [Ben Golus, Anti-aliased Alpha Test](https://bgolus.medium.com/anti-aliased-alpha-test-the-esoteric-alpha-to-coverage-8b177335ae4f) (page returned 403; known from search snippet only), [Wikipedia, Alpha to coverage](https://en.wikipedia.org/wiki/Alpha_to_coverage)
- Vintage Story players attribute leaf cost to "transparency and inability of the game to occlude them" — [Vintage Story forum](https://www.vintagestory.at/forums/topic/17997-how-to-make-leaves-plain-blocks/) (user opinion)

### Inferences
- Vanilla Java fancy leaves render every face between two leaf blocks (no leaf-to-leaf culling), which the existence of Smart Leaves and three culling mods implies; I did not find the vanilla `LeavesBlock`/`shouldRenderFace` code that proves it (see Gaps).
- The cost of see-through leaves is three things together: no face culling inside the canopy (many more quads), overdraw through holes, and lost early-Z on shaders that may discard.
- Mossholm's culling rule already gives the "opaque leaves" behaviour for free if leaves declare all six faces occluding; the "Complex Leaf Culling" behaviour (cull shared faces between two leaves only) would need a per-type "self-culling" rule distinct from occlusion (like glass connecting to glass): faces between two cells of the same leaf type are dropped, faces against other blocks or air are kept.

### Gaps
- No primary source found for vanilla Java's exact leaf face-culling rule or `getLightBlock` body (javadoc mirror lists the override only).
- No measured numbers for leaf overdraw or for culling mods' gains.
- Ben Golus's article could not be fetched (HTTP 403); its content is cited second-hand.

## 2. Minecraft and others: light through leaves

### Takeaway
Engines disagree. Minecraft Java: leaves pass light but cost sky light 1 level each (block light unaffected); Bedrock costs 2. Luanti (Minetest Game): leaves pass light but break "sunlight without loss". Veloren: the sun column drops to a floor (9 of 24) on entering leaves and stays there, so canopies shade but never go dark.

### Cited Findings
- Java light-filtering blocks (leaves, cobweb, water, ice…) "decrease sky light by 1 level (but do not affect block light)"; sky light of 15 going straight down through a transparent block stays 15 — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)
- Bedrock: light-filtering blocks "can reduce more levels of block or sky light"; leaves reduce by 2, water by 1 — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)
- Leaves infobox transparency: "Partial (diffuses sky light)" — [Minecraft Wiki, Leaves](https://minecraft.wiki/w/Leaves)
- `LeavesBlock` (1.18.2) overrides `getLightBlock`; `propagatesSkylightDown` is not overridden (inherited from `Block`) — [Forge javadoc mirror, LeavesBlock 1.18.2](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.18.2/net/minecraft/world/level/block/LeavesBlock.html)
- Luanti `sunlight_propagates`: "If true, sunlight will go infinitely through this node" — [Luanti lua_api.md 5.10.0](https://raw.githubusercontent.com/luanti-org/luanti/5.10.0/doc/lua_api.md)
- Luanti `paramtype = "light"`: the param1 value stores light with and without sun; required for light spreading and for drawtypes that take their brightness from the stored light — [Luanti lua_api.md 5.10.0](https://raw.githubusercontent.com/luanti-org/luanti/5.10.0/doc/lua_api.md)
- Minetest Game `default:leaves` and `default:jungleleaves`: `drawtype = "allfaces_optional"`, `paramtype = "light"`, **no** `sunlight_propagates`, `waving = 1` — [minetest_game default/nodes.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/default/nodes.lua)
- Veloren `Block::get_max_sunlight` returns (minimum, attenuation): Leaves (9, 255.0), Wood/Snow (6, 2.0), Ice (4, 2.0), Water (0, 0.4), other opaque (0, 255) — [Veloren common/src/terrain/block.rs (master, fetched 2026-12-20)](https://gitlab.com/veloren/veloren/-/raw/master/common/src/terrain/block.rs)
- Veloren sun rays: per column from the top, `SUNLIGHT = 24`; at each block, if light > minimum it becomes max(light − attenuation, minimum), then spreads — [Veloren voxygen/src/mesh/terrain.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/mesh/terrain.rs)
- Veloren `is_opaque` is true for filled (non-fluid) blocks, so leaf blocks are solid, opaque voxels for meshing — [Veloren block.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/terrain/block.rs)

### Inferences
- Java's "block light unaffected" follows from the engine dropping block light by max(1, opacity) per step: opacity 1 equals air's step. Mossholm's rule ("neighbour minus one minus own attenuation") would make `attenuation(1)` cost torch light 2 per leaf, unlike Java. To match Java, attenuation should apply to the sky channel only, or be specified as "max(1, attenuation)" per step. This is the decision ADR 0042 left open.
- In Luanti, a leaf with `paramtype = "light"` and no `sunlight_propagates` lets light spread through it but stops the lossless 15 column: under a canopy the light is 15 minus the spread distance from the canopy's edge (source-reading inference from the field docs; I did not read the Luanti voxel light code).
- Mossholm's current rule ties light to face occlusion. Two traps for leaves:
  1. If leaves occlude their faces (opaque leaves, the cheapest render), they become sky **blockers** under the L5 amendment and also block block light: a forest floor would be lit only from the sides, like a cave mouth. Light must then be decoupled from meshing occlusion for leaves: occlude for meshing, pass light with `attenuation`.
  2. If leaves do not occlude (cutout), they are not blockers: sky falls through at 15 without loss and trees cast no light shadow at all unless `attenuation` is honoured on the vertical path too. The server's open-sky mask (32×32 "column has a blocker") cannot express "attenuated"; either leaves are not blockers and the client applies attenuation inside the chunks it holds (a canopy above the client's view would not shade, rarely an issue since canopies are near the surface), or the mask grows to carry a level.
- Veloren's "floor" model (drop to a fixed level on entering foliage, no further loss) gives an even, readable shade under any canopy depth and keeps the sky column simple (one clamp, not a count); Java's per-leaf loss makes thick canopies (dark oak) very dark. For a stylized toon look, a floor or a capped loss reads better and costs the same.

### Gaps
- Vintage Story, Teardown and Hytale light-under-canopy rules: no primary source found.
- Whether Luanti's sunlight that stops at a leaf re-enters below at 15 − n or at the spread value: not verified in code.

## 3. Luanti leaves: drawtypes, settings, waving, palettes

### Takeaway
Luanti makes the leaf rendering a client choice per node via `allfaces_optional`: fancy (all faces, cutout), simple (only outer faces, an alternative texture), opaque (a normal cube).

### Cited Findings
- `allfaces`: "Often used for partially-transparent nodes"; external sides of textures are visible from the inside — [Luanti lua_api.md 5.10.0](https://raw.githubusercontent.com/luanti-org/luanti/5.10.0/doc/lua_api.md)
- `allfaces_optional`: "Often used for leaves nodes"; switches between `normal`, `glasslike` and `allfaces` by the client's "Opaque Leaves / Simple Leaves / Fancy Leaves" choice; with Simple Leaves, `special_tiles` is used if present — [Luanti lua_api.md 5.10.0](https://raw.githubusercontent.com/luanti-org/luanti/5.10.0/doc/lua_api.md)
- Client setting `leaves_style` enum fancy/simple/opaque, default fancy: "Fancy: all faces visible; Simple: only outer faces; Opaque: disable transparency" (the old `new_style_leaves` boolean is not present in 5.10.0) — [Luanti builtin/settingtypes.txt 5.10.0](https://raw.githubusercontent.com/luanti-org/luanti/5.10.0/builtin/settingtypes.txt)
- `use_texture_alpha`: "opaque", "clip" (a pixel is either fully see-through or opaque, cut at 50 %), "blend"; default "clip" for drawtypes other than normal/liquid/mesh/nodebox — [Luanti lua_api.md 5.10.0](https://raw.githubusercontent.com/luanti-org/luanti/5.10.0/doc/lua_api.md)
- `waving`: 1 plants (top moves), 2 leaves (whole node moves side to side), 3 liquids; "allfaces_optional drawtype can only wave like leaves"; client setting `enable_waving_leaves` default false, requires shaders — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/5.10.0/doc/lua_api.md), [settingtypes.txt](https://raw.githubusercontent.com/luanti-org/luanti/5.10.0/builtin/settingtypes.txt)
- Palettes: `paramtype2 = "color"`: param2 selects one of 256 palette pixels; `"colorfacedir"`: 3 bits of colour (8-pixel palette) and 5 bits of facedir; smaller palettes are stretched to 256 — [lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/5.10.0/doc/lua_api.md)
- Minetest Game sets `special_tiles = default_leaves_simple.png` for the Simple style — [default/nodes.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/default/nodes.lua)

### Inferences
- "Simple" is exactly the cheap middle option: cull faces between leaves, keep outer faces cutout (Sodium "Hollow"). It uses a different, denser texture so the hollow inside is not visible.
- A per-node palette index (Luanti) stores the tint in the block state; Minecraft computes it from the biome at render time. Mossholm would choose between a state bit (costs ids, persists) and a client-side biome lookup (needs biome data on the client).

### Gaps
- When `new_style_leaves` was replaced by `leaves_style`: not checked.

## 4. Vintage Story, Veloren, Teardown, Hytale: leaf style

### Takeaway
Two families: texture-on-cube cutout (Minecraft, Luanti, Vintage Story) and solid voxels with colour variation (Veloren); Hytale uses cutout planes crossing the block, randomly rotated, with shader sway.

### Cited Findings
- Vintage Story render passes: Opaque "Backfaced culled, no alpha testing, alpha discard"; OpaqueNoCull "Backfaced not culled, no alpha blended but alpha discard"; BlendNoCull; Transparent (Weighted Blended OIT); TopSoil (climate-tinted grass overlaid on an opaque block) — [Vintage Story API docs, EnumChunkRenderPass](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.API.Client.EnumChunkRenderPass.html)
- Vintage Story leaves can be made to render like a solid block by setting `sideopaque` to true in the leaves JSON (user suggestion, untested) — [Vintage Story forum](https://www.vintagestory.at/forums/topic/17997-how-to-make-leaves-plain-blocks/)
- Hytale (2019 official post): leaf texture "bisects the block from multiple angles", each leaf block is rotated on placement, grass and leaves sway via vertex displacement that reacts to nearby entities; blocks can be RGB-tinted — [Hytale, Exploring Hytale's block tech](https://www.hytale.com/news/2019/2/exploring-hytale-s-block-tech)
- Veloren leaves are `BlockKind::Leaves`, filled opaque voxels (no texture; per-voxel colour), meshed like terrain — [Veloren block.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/terrain/block.rs)

### Inferences
- Veloren's model is the closest to Mossholm's constraints (one opaque material, greedy meshing, outlines from depth/normals): leaves cost nothing extra to render, and the light model (sun floor) still gives shade.
- Hytale's 2019 description implies cutout cross planes inside the block (more quads per leaf, alpha test); its 2026 release may differ (unverified).

### Gaps
- Teardown: no leaf-specific source found (its world is small voxels, not blocks; not comparable).
- Vintage Story: which render pass its leaves JSON uses was not verified.
- Hytale release-era (2026) leaf rendering and light under trees: no primary source found.

## 5. Bevy 0.20: cutout in a greedy-meshed terrain, prepass, shadows, outlines

### Takeaway
In Bevy 0.20.1, an `AlphaMode::Mask` material goes to the `AlphaMask3d` phases and gets `MAY_DISCARD`, so its prepass and shadow passes run a fragment shader that discards; the stock prepass samples only `StandardMaterial`'s `base_color_texture`, not Mossholm's texture array, so cutout leaves would need the terrain's own prepass vertex and fragment shaders and a second material (second batch).

### Cited Findings (local sources, `bevy_pbr-0.20.1` in the cargo registry; docs.rs for the enum)
- `AlphaMode::Mask(f32)`: "Reduce transparency to fully opaque or fully transparent based on a threshold"; `AlphaToCoverage` "requires multisample antialiasing; if MSAA isn't on, this is identical to" Mask(0.5) — [docs.rs bevy 0.20.1, AlphaMode](https://docs.rs/bevy/latest/bevy/prelude/enum.AlphaMode.html)
- `alpha_mode_pipeline_key`: `Mask(_)` → `MAY_DISCARD`; `AlphaToCoverage` → `MAY_DISCARD` with MSAA off, `BLEND_ALPHA_TO_COVERAGE` otherwise — `bevy_pbr-0.20.1/src/material.rs` lines 688–702
- `MAY_DISCARD` "Guards shader codepaths that may discard, allowing early depth tests in most cases" — `bevy_pbr-0.20.1/src/render/mesh.rs` line 3109
- Prepass: a fragment shader is required when a normal/motion target exists, or when `MAY_DISCARD` and the material provides a prepass fragment shader; a depth-only opaque prepass (no fragment stage) is used only without `MAY_DISCARD` — `bevy_pbr-0.20.1/src/prepass/mod.rs` lines 393–397, 617–624
- Stock prepass discard (`prepass_sample_color_and_alpha_discard`) reads `pbr_bindings::material.base_color`, `alpha_cutoff`, and the base colour texture at `uv`/`uv_b` — `bevy_pbr-0.20.1/src/render/pbr_prepass_functions.wesl` lines 41–70
- Shadows: `Mask`, `Blend`, `Premultiplied`, `Add`, `AlphaToCoverage` get `MAY_DISCARD`; only materials without it use the depth-only shadow draw function — `bevy_pbr-0.20.1/src/render/light.rs` lines 2585–2640
- The prepass only runs for opaque and alpha-mask meshes; transparent (blend) meshes are skipped — [Bevy 0.13 prepass docs](https://docs.rs/bevy/0.13.0/bevy/core_pipeline/prepass/index.html)
- Mossholm's terrain: the texture layer is `uv_b.x` into `block_textures: texture_2d_array`; the main pass already calls `alpha_discard`; "Bevy's own prepass and shadow shaders never" read the light attribute, and "a second layout would split the one batch every chunk shares" — `crates/game_client/src/terrain/terrain.wesl`, `crates/game_client/src/terrain/chunks.rs` (lines ~386–396), `material.rs` lines 59–60
- The character material keeps `AlphaMode::Mask(0.5)` with `StandardMaterial`'s prepass, which writes normal prepass alpha 1 so the toon outline still draws ("a prepass writing 0 hides the outline") — `crates/game_client/src/character/material.rs` lines 16–17, 175, 266–268

### Inferences
- Putting the whole shared terrain material in `Mask` mode would make every terrain fragment `MAY_DISCARD` (main, prepass, shadow), losing the depth-only prepass and shadow paths for all terrain to serve leaves. A cutout leaf layer therefore means a second terrain material instance (second batch, second set of chunk meshes or sub-meshes per chunk), plus custom `prepass_vertex_shader`/`prepass_fragment_shader` that carry the layer and sample the array; that shader also serves the shadow pass.
- Outlines: the outline post-process reads depth and normals; alpha-tested leaves put a depth/normal edge at every hole, so a canopy turns into a mesh of outline noise unless the outline is masked for foliage (e.g. a flag in the normal prepass alpha, as the character path already uses alpha) — the same reason lisyarus rejected hashed alpha with depth outlines. Mip coverage loss makes this worse with distance (holes close or open with mip level).
- Opaque "soft" leaf blocks (Hytale-soft painting, darker interior tones instead of holes, Veloren-like) keep one material, greedy merging (where light and texture are even), the depth-only prepass and shadows, early-Z and clean outlines. The silhouette can be made less boxy with geometry (a leaf block whose faces bulge or carry a few cutout tufts drawn as separate small quads only on exposed faces) rather than alpha.
- A middle option matching Luanti "simple"/Sodium "Hollow": leaves cull faces against same-type leaves (canopy hull only), outer faces cutout in the second material. Overdraw and quads fall to the hull; the prepass/outline issues remain on the hull.

### Gaps
- No measurement here of the second material's cost (draw calls, batch split) on Mossholm's `fly-bench`; must be measured.
- Whether Bevy 0.20's prepass vertex shader forwards `uv_b` to a custom prepass fragment shader without a custom prepass vertex shader: not verified.

## 6. Leaf decay without random ticks

### Takeaway
Minecraft keeps a per-leaf `distance` state (1–7) updated by neighbour block updates, and decays leaves at distance 7 on random ticks; Luanti's Minetest Game uses no stored state and no random tick: breaking a trunk starts 2–12 s node timers on nearby leaves, each checking for any trunk within a radius. The Luanti pattern fits ADR 0029 directly.

### Cited Findings
- Java states: `distance` 1–7, default 7, "How far away this block is from the nearest log or wood, in taxicab distance"; `persistent` true for player-placed leaves; Bedrock uses `persistent_bit` and `update_bit` — [Minecraft Wiki, Leaves](https://minecraft.wiki/w/Leaves)
- Leaves decay "when they receive a block tick and aren't connected to a log"; max connection distance 6 (Java), 4 (Bedrock); 18w22a raised survival distance from 4 to 6; distance updates take 1 game tick and propagate through leaves; Java tag `prevents_nearby_leaf_decay` — [Minecraft Wiki, Leaves](https://minecraft.wiki/w/Leaves)
- `LeavesBlock` overrides `isRandomlyTicking`, `randomTick`, `tick`, `updateShape`, and has a private `TICK_DELAY` — [Forge javadoc mirror 1.18.2](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.18.2/net/minecraft/world/level/block/LeavesBlock.html)
- Minetest Game `default.register_leafdecay{trunks, leaves, radius}`: overrides the trunk's `after_destruct` and the leaves' `on_timer`. On trunk removal, it scans a cube of `radius` for leaves without a running timer and not player-placed, and starts a node timer of random 2.0–12.0 s. On timer: if any trunk is within `radius`, nothing (no repeat); else the leaf is removed, drops spawned (sapling etc.), `check_for_falling` run, particles shown — [minetest_game default/functions.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/default/functions.lua)
- Player-placed leaves get `param2 = 1` in `after_place_leaves` and are skipped when timers are started — [minetest_game default/functions.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/default/functions.lua)
- Radii: apple tree 3 (2 in mapgen v6), jungle 2 (3 in v6), pine 3, acacia 2, aspen 3, bush stems 1 — [minetest_game default/nodes.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/default/nodes.lua)

### Inferences
- Minecraft's stored `distance` costs 7 states per leaf type (ids, persisted), a cascade of neighbour updates through a canopy when a log breaks, and requires world generation to write correct distances; its final decay still relies on random ticks, which Mossholm forbids.
- Luanti's check ("any trunk within radius") is cheaper than connectivity but wrong at the edges: leaves of a felled tree survive if a neighbouring tree's trunk is within radius; a bounded BFS through leaves to a trunk (Minecraft's "connected" semantics) on the timer is affordable (radius ≤ 6 → at most a few hundred cells) and computed on demand, never stored.
- For Mossholm: on a trunk-type removal event (and on any leaf removal if chains matter), enqueue the leaves within radius on the budgeted block-update queue with a randomized due tick (spreading the visual), check connectivity when due, remove with drops. Persistence: a "player placed" bit per leaf state (one extra state, Minecraft's `persistent`), or a block-entity-free alternative is impossible since the distinction must survive save/load. Pending checks when a chunk unloads must either be saved with the chunk or re-derived on load (ADR 0038's "chunk loaded" trigger: re-run the check only for chunks with a recorded pending decay, never a sweep).

### Gaps
- Exact Java `TICK_DELAY` value and whether the final decay is random-tick only in current versions: not verified from code.
- No source on how Minecraft's distance cascade performs at scale.

## 7. Biome tint for leaves

### Takeaway
Minecraft tints a grey leaf texture by multiplication with a colour picked from a 256×256 `foliage.png` colormap by the biome's temperature and downfall, with fixed colours for some trees and biome overrides; Luanti stores a palette index in param2; Hytale tints blocks' RGB.

### Cited Findings
- Three 256×256 colormaps `grass.png`, `foliage.png`, `dry_foliage.png` in `assets/minecraft/textures/colormap`; `foliage.png` covers vines and oak, jungle, acacia, dark oak, mangrove leaves; temperature on X, downfall on Y; only the lower-left half is used, values beyond it take the nearest edge — [Minecraft Wiki, Biome](https://minecraft.wiki/w/Biome)
- Overrides: swamp foliage #6a7039, mangrove swamp #8db127, badlands foliage #9e814d, cherry grove #b6db61, pale garden #878d76 — [Minecraft Wiki, Biome](https://minecraft.wiki/w/Biome)
- Spruce #619961 and birch #80a755 are not biome-affected in Java; azalea, cherry, pale oak and others use pre-coloured textures — [Minecraft Wiki, Leaves](https://minecraft.wiki/w/Leaves), [Biome](https://minecraft.wiki/w/Biome)
- "Tinted textures are made by multiplying the base texture by a tint such as the biome color" — [Minecraft Wiki, Color](https://minecraft.wiki/w/Color)
- Luanti `paramtype2 = "color"` with a 256-pixel palette selected by param2 — [lua_api.md 5.10.0](https://raw.githubusercontent.com/luanti-org/luanti/5.10.0/doc/lua_api.md)
- Hytale tools can change "the RGB tint of any block" — [Hytale block tech](https://www.hytale.com/news/2019/2/exploring-hytale-s-block-tech)

### Inferences
- A grey (luminance-only) leaf texture multiplied by a per-vertex tint fits Mossholm's existing per-vertex `color` attribute and the project's "grey tinted foliage" plant rule (owner memory), with no new texture per biome. A per-vertex tint breaks greedy merging only where the tint changes (biome edges); a smooth blend across biomes (Minecraft's biome blend) would break merging over the blend radius.
- The tint source must be known to the client: either computed from worldgen climate (the client does not run worldgen, `game_worldgen` is server-only), sent per chunk column (bytes on the wire), or baked into the block state (Luanti palette: ids, persistence). A per-chunk 32×32 biome/climate byte map sent with `ChunkData` is the analogue of the open-sky mask.

### Gaps
- Minecraft's exact colormap lookup formula (adjusted downfall × temperature) was not on the fetched part of the page.
- Minecraft biome-blend radius details not fetched.
