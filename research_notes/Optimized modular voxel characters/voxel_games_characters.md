# Modular, customizable player characters in voxel games: how they are built and rendered (Veloren, Hytale, Vintage Story, Cube World)

Scope note: Veloren facts come from reading the current `master` branch source on GitLab (fetched December 2026). Hytale facts come from one official dev post (2020, now labelled outdated by Hytale), plus the official Blockbench plugin docs and community tools and guides from 2025-2026. Vintage Story facts come from the official JSON API docs. I found no primary technical source for Cube World. Speculation is labelled as such.

## 1. Veloren: how humanoid figures are built, coloured, meshed, cached, LOD'd and drawn

### Takeaway
Veloren stores a character's appearance as a few small `u8` indices. At load time it composes per-bone `.vox` segments, combining head, hair, beard, eyes and helmet into one head segment. Colour comes from material slots for skin and eyes, plus a greyscale-recolour pass for hair and armour. All 16 bones are greedy-meshed into one vertex buffer that holds 3 baked LODs, with colours in an atlas texture. The result is cached by appearance and equipment key, so identical-looking figures share one model. Each figure is drawn with one `draw_indexed` call and a per-figure uniform buffer of bone matrices.

### Cited Findings
**Appearance data model** (`common/src/comp/body/humanoid.rs`)
- `humanoid::Body` has the fields `species`, `body_type`, `hair_style`, `beard`, `eyes`, `accessory`, `hair_color`, `skin`, `eye_color` and `height_scale`. Everything except `species` and `body_type` is a `u8`. — [humanoid.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/comp/body/humanoid.rs)
- Colours are indices, not RGB values. The source says "hair colors are currently just indices into an array, not enum variants". `skin` indexes a per-species array that `Species::skin_color(val)` maps to a `Skin` enum (74 variants). `eye_color` indexes a per-species array of `EyeColor` (22 variants). — [humanoid.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/comp/body/humanoid.rs)
- Choices per species are finite. For example, Human has 20 female and 21 male hair styles, 1 female and 10 male beards, 18 skin colours, 5 eye colours and 22 hair colours. Dwarf has 23 male beards and 21 hair colours. — [humanoid.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/comp/body/humanoid.rs)
- `validate(&mut self)` clamps every index to its species and body-type maximum minus one. `random_with(rng, &species)` produces random valid bodies. — [humanoid.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/comp/body/humanoid.rs)

**Part composition** (`voxygen/src/scene/figure/load.rs`)
- The `make_vox_spec!` macro declares a `HumSpec` of asset handles to RON manifests:
  - colour: `voxygen.voxel.humanoid_color_manifest`
  - head: `voxygen.voxel.humanoid_head_manifest`
  - armour: `humanoid_armor_{shoulder,chest,hand,belt,back,pants,foot,head}_manifest`
  - lantern and glider: `humanoid_lantern_manifest` and `humanoid_glider_manifest`
  - weapons: `biped_weapon_manifest`

  — [load.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/load.rs)
- `HumHeadSpec::mesh_head` looks up a `HumHeadSubSpec` by `(Species, BodyType)`. It loads the bare head, eyes, hair, beard, accessory and an optional helmet, each with its own offset, and merges them into one head `Segment` with a `DynaUnionizer` chain (`add`, `maybe_add`, `unify_with`). The `unify_with` rule gives filled voxels from the newer piece priority, and "hollowing" voxels can cut away underlying voxels, so a helmet can remove hair. — [load.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/load.rs)
- Armour is loaded per body part. Chest and pants are unioned with an `armor.empty` base. Shoulder, hand and foot use sided specs (`left`/`right`), and the left side is loaded mirrored with `graceful_load_mat_segment_flipped`. A missing key logs an error and returns a `not_found` mesh. — [load.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/load.rs)
- A humanoid has 16 bone slots, returned as a literal array of `Option<BoneMeshes>`: head, chest, belt, back, pants, left and right hand, left and right foot, left and right shoulder, glider, active weapon, second weapon, lantern and held arrow. Several slots are `None` unless visible. — [load.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/load.rs)

**Colouring** (`load.rs`)
- `HumColorSpec::color_segment` turns a material-tagged `MatSegment` into a coloured `Segment` by mapping each `Material` slot to a colour. `Skin`, `SkinDark` and `SkinLight` come from the skin tables. `Hair` uses the chosen hair colour. `EyeLight` and `EyeDark` come from the eye tables. `EyeWhite` is fixed. — [load.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/load.rs)
- Hair, beard and eyes then go through `recolor_grey`. It changes only greyscale voxels (R = G = B) and scales them in linear space by the target colour, relative to a base grey of 178. Armour pieces with an optional `color` field use the same function. Accessories are not recoloured. — [load.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/load.rs)

**Cache key, meshing and LOD** (`voxygen/src/scene/figure/cache.rs`)
- `FigureModelCache<Skel>` maps `FigureKey<Body>` to the model, keyed by:
  - `body`: the appearance.
  - `item_key`: used for item drops.
  - `extra: Option<Arc<CharacterCacheKey>>`, which holds:
    - `third_person`: the names of the head, shoulder, chest, belt, back and pants armour.
    - `tool`: the active and second tool.
    - `lantern`, `glider`, `foot` and `head`.
    - `hand`: `None` when the hands are invisible.

  Two players with the same body and gear therefore share one meshed model. — [cache.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/cache.rs)
- The key changes with camera mode. Third-person armour is modelled only when the camera is not in first person. Tools are visible when not in first person or when the character is attacking or wielding. Hands are hidden in first person while aiming a ranged weapon. — [cache.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/cache.rs)
- On a cache miss:
  1. `BodySpec::bone_meshes` produces the per-bone segments.
  2. A single `GreedyMesh` from `FigureModel::make_greedy()` meshes all bones into one shared `Mesh<TerrainVertex>`. A comment notes that bone indices fit in a `u8` because `i < 16`.
  3. `greedy.finalize()` produces colour atlas data.
  4. The job runs on a `SlowJobPool` (`"FIGURE_MESHING"`) as `Pending`, and is uploaded on the main thread via `atlas.create_figure` when ready.

  — [cache.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/cache.rs)
- `LOD_COUNT = 3`. Each model stores `vertex_range: [Range<u32>; N]`, one range per LOD, inside the same buffer. `generate_mesh` works at scale 1.0. `generate_mesh_lod_mid` and `generate_mesh_lod_low` call `segment.scaled_by(lod_scale)` with `lod_scale = 0.6` and `0.3`, which downsamples the voxel model before meshing. — [cache.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/cache.rs)
- Eviction: `clean()` runs every 60 ticks. An entry survives while `last_used + 3600 > tick` (`delta = 60 * 60`, "about a minute at 60 fps"). Evicted entries free their atlas allocation. — [cache.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/cache.rs)

**Rendering** (`voxygen/src/render/pipelines/figure.rs`, `render/renderer/drawer.rs`, `scene/figure/mod.rs`)
- Each figure has a `Locals` uniform: `model_mat`, `highlight_col`, `model_light`, `model_glow`, `atlas_offs`, `model_pos` and `flags` (bit 0 = `is_player`). It also has a `BoneData { bone_mat, normals_mat }` constants buffer. Figures reuse the terrain vertex format (`terrain::Vertex`), and colour comes from a `col_lights` RGBA8 atlas texture (`FigureSpriteAtlasData`). The bone index is packed into bits of the vertex. — [figure.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/render/pipelines/figure.rs)
- Draw: `FigureDrawer::draw(model: SubModel, locals, atlas_textures)` binds the atlas at group 2 and locals at group 3, then issues one `draw_indexed(0..model.len()/4*6, 0, 0..1)`. That is one draw call per figure, with no instancing. A TODO in the source says "don't rebind this every time once they are shared between figures". — [drawer.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/render/renderer/drawer.rs)
- Bone matrices are uploaded once per figure with `renderer.update_consts(&mut self.meta.bound.1, &new_bone_consts[0..S::BONE_COUNT])`, and the whole model is then drawn in one call. The shadow and rain-occlusion passes draw the same `SubModel` once per figure, binding locals only. — [figure/mod.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/mod.rs)
- LOD selection happens in `get_model_for_render`. The low-detail threshold is `figure_lod_render_distance × scale × 0.75` and selects `lod_model(2)`. The mid threshold is `× 0.5` and selects `lod_model(1)`. Anything closer uses `lod_model(0)`. `figure_lod_render_distance` is a user graphics setting passed through `CameraData`. — [figure/mod.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/mod.rs)
- CPU update throttling: `MIN_PERFECT_RATE_DIST = 100.0`. Beyond it, figures are updated only on some ticks, with a power-0.25 falloff on squared distance. Figure state is dropped when `vd_frac > 1.2` and marked invisible above 1.0, though it is kept for shadow casting. Frustum culling uses a bounding sphere of radius `scale × 2.0`. Figures within 32 m stay alive even off-screen. I found no hard cap on the number of figures. — [figure/mod.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/mod.rs)

### Inferences
- The pattern is a good fit for a Bevy MMO:
  - Appearance is a tiny, validated struct of indices (`u8`). It is cheap to replicate and trivial for the server to clamp, in the spirit of "never trust the client".
  - Meshing is deterministic and keyed by appearance and gear, and runs off the main thread.
  - The skinned mesh is one buffer per unique key, holding all LODs, so appearances are shared across players.
- Veloren does not instance figures. Each figure costs one draw call plus a small uniform upload, which it accepts. This is my inference from the drawer code. For a Bevy app with hundreds of players, Bevy's own skinned-mesh batching or GPU instancing may beat this. That is speculation and needs measuring.
- Greyscale recolouring (`recolor_grey`, base grey 178) is a voxel-space equivalent of Hytale's gradient maps. It is applied at mesh-bake time, so each distinct colour combination becomes a distinct cached model. This fragments the cache when players pick many colours. Doing the tint in a shader would avoid that (inference).

### Gaps
- I did not read the default value of `figure_lod_render_distance` in Veloren's settings.
- I did not read the exact `Material` enum and `Material::to_rgb` code, which were outside the fetched excerpt.
- I did not inspect the triangle counts of Veloren humanoid meshes.
- I did not check Veloren devblogs for a design write-up of the figure system.

## 2. Hytale: character creator and cosmetic tinting

### Takeaway
Hytale splits every cosmetic into a model, a greyscale texture and a gradient. Grey areas of the texture are mapped through a gradient chosen from a shared pool of palettes, while non-grey areas keep fixed colours. Cosmetics are separate Blockbench `.blockymodel` attachments ("collections") merged onto a base player model. The player's look is stored as a list of `AccessoryId.Color.Variant` strings.

### Cited Findings
- Official dev post (May 2020, now marked outdated by Hytale): each asset is split into (1) a model, (2) a texture whose greyscale areas mark where colour can be applied, and (3) a colour gradient file chosen from a shared pool. A texture can keep some colours fixed. Their example is trousers whose dark blue is fixed while a green stripe is customizable. — [Hytale Progress Update, May 30 2020](https://hytale.com/news/2020/5/progress-update-may-30-2020)
- Gradients can represent material types, from "coarse fabrics" to "high-contrast metallics" and "soft textures like hair". — [Hytale Progress Update, May 30 2020](https://hytale.com/news/2020/5/progress-update-may-30-2020)
- The stated motivation: before, each new colour required a new texture, which "massively inflated the amount of textures needed while ultimately limiting how many options we could offer to players". Modders can author gradient-mappable textures and add custom gradient maps. — [Hytale Progress Update, May 30 2020](https://hytale.com/news/2020/5/progress-update-may-30-2020)
- Official Blockbench plugin for the `.blockymodel` and `.blockyanim` formats:
  - "Attachments are anything from hairstyles to clothing items and weapons that can alter the design of a character", and they are built on collections.
  - Models are made of "Nodes" (a group plus a cube), and "Models should not have more than 255 nodes."
  - Characters and attachments use 64 px per block, against 32 px for props and blocks.
  - "UVs must always match the dimensions of their face."

  — [Blockbench Hytale plugin about.md](https://cdn.jsdelivr.net/gh/JannisX11/blockbench-plugins@master/plugins/hytale_plugin/about.md)
- Community tool `blockymodel-merger` (not official) "Takes a base player model and merges accessories (clothing, hair, face features, etc.) based on a character configuration file", and applies "gradient tinting to textures". Its `-no-tint` flag outputs "raw greyscale".
  - The game assets it reads are laid out as `Characters/`, `Cosmetics/` and `TintGradients/`, with registries such as `Haircuts.json` and `GradientSets.json`.
  - Skin values use the format `AccessoryId.Color.Variant`, for example `"haircut": "Scavenger_Hair.PitchBlack"` and `"underwear": "Boxer.Turquoise"`.

  — [blockymodel-merger v0.4.0](https://pkg.go.dev/github.com/hytale-tools/blockymodel-merger@v0.4.0)
- A community list built from game files (build 0.6.4-b27) counts 752 creator options and groups them by palette type, such as "Faded Leather" and "Pastel Cotton". — [hytale.source.gs cosmetics](https://hytale.source.gs/cosmetics/)
- Early Access creator (guide updated 14 January 2026):
  - Categories: race, Masculine or Feminine body type, layered face expressions, eye shapes, hairstyles (chosen and then coloured), facial hair layers, shirts, overtops, gloves, shoes and lower-leg wear, jewellery, and head accessories layered above hair.
  - It uses presets and a randomizer. "The Character Creator exposes the results of that work rather than every possible color value."
  - Servers can override a player's appearance while they are connected.

  — [All Things How, Hytale avatar customization](https://allthings.how/hytale-avatar-customization-explained-early-access/)
- The Wardrobe mod supports gradient sets that apply palette colours to a greyscale texture, and texture variants for cases where a gradient set is not wanted. — [CurseForge Wardrobe](https://www.curseforge.com/hytale/mods/wardrobe)

### Inferences
- Hytale stores colour as a named gradient ID chosen from a curated palette set, not as free RGB. This bounds the input space (easy server validation) and keeps the art coherent. A voxel MMO could use per-slot palette IDs (skin, hair, eyes, shirt, pants, boots) that index a gradient or ramp texture.
- The game's runtime tinting path (shader gradient lookup versus baked texture at load) is not documented officially. The merger tool bakes the tint, but that is an offline tool. It is unknown which method the client uses.

### Gaps
- I found no official 2025-2026 Hytale developer statement on character rendering performance, draw-call batching or LOD for players.
- I found no official spec of the gradient texture format (size, how the grey value maps to the ramp).

## 3. Vintage Story and Cube World

### Takeaway
Vintage Story defines player customization in JSON with `skinnableParts`. Each part is either a Shape part (attached geometry, which can disable elements of the base shape) or a Texture part (a texture template blitted onto the main texture at an offset). The result is a per-player composited texture plus attached shapes. For Cube World, I found no primary technical documentation.

### Cited Findings
- `EntityBehaviorExtraSkinnable` (code `"extraskinnable"`) requires `EntityBehaviorTexturedClothing`. Its properties are `mainTextureCode` (default `"seraph`", the base texture onto which Texture-type parts are overlaid) and `skinnableParts`. Example: a `baseskin` part of type `texture` with variants `skin1` to `skin20` pointing to `entity/humanoid/seraphskinparts/body/skinN`. The attribute `disableElements: ["hair-covered", "showshoeR", ...]` is also shown. — [VS API: EntityBehaviorExtraSkinnable](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.GameContent.EntityBehaviorExtraSkinnable.html)
- `SkinnablePart` properties:
  - `Code`, `Colbreak`, `Hidden` and `UseDropDown` (UI only).
  - `Type` (`EnumSkinnableType`, default Shape).
  - `ShapeTemplate`: used for Shape parts.
  - `DisableElements`: hides named elements of the base shape while the part is applied.
  - `TextureTarget`, `TextureTemplate` and `TextureRenderTo` (a Vec2i offset): used for Texture parts.

  — [VS API: SkinnablePart](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.GameContent.SkinnablePart.html)
- Skin colour in vanilla Vintage Story is a fixed set of texture variants (20 in the example). The community mod "Extended Skin Colors" adds a hex colour scroller and depends on Player Model Lib. — [VS API: EntityBehaviorExtraSkinnable](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.GameContent.EntityBehaviorExtraSkinnable.html); [Extended Skin Colors mod](https://mods.vintagestory.at/show/mod/60770)
- Cube World: models are `.cub` voxel files that modders replace, for example with the Vox2Cub converter for "weapons/armor, hair, monsters". Some races can change hair style and colour at creation. I found no official documentation of the format or the colouring method. — [Nexus Mods Vox2Cub](https://www.nexusmods.com/cubeworld/mods/10); [Gamepressure races guide](https://gamepressure.com/cubeworld/races/z1525e)

### Inferences
- Vintage Story's `DisableElements` is the same idea as Veloren's "hollowing" voxels and Hytale's layering: an equipped part must be able to hide base geometry (hair under a hood, shoes under boots). A data-driven part manifest should include a "hides" list.
- Vintage Story's texture-overlay approach composites a per-player texture. That costs memory per unique look, compared with shader tinting of a shared greyscale texture (inference).

### Gaps
- I found no primary source on how Vintage Story batches or renders many players, or on its LOD.
- Cube World's colour mechanism (palette swap versus material colour slots) is undocumented. Do not rely on claims about it.
- I did not research Minecraft or Luanti in depth because of the tool-call budget. Both are known to use a single skin texture on a fixed model, which is less relevant to swappable parts. This comes from general knowledge, not from a source fetched here.

## 4. Common technique patterns, and what to take for a Bevy voxel MMO with ~1000-triangle characters

### Takeaway
All the sourced systems converge on a few techniques:
- appearance as small, bounded IDs;
- swappable parts as separate assets attached per bone or slot, with the ability to hide base geometry;
- colour through greyscale-plus-ramp (Hytale gradients, Veloren `recolor_grey`) or material slots (Veloren `Material::Skin`/`Hair`/`Eye*`);
- baking a whole figure into one mesh buffer at load, keyed and cached by appearance (Veloren);
- discrete distance LODs produced by downsampling voxels (Veloren 1.0, 0.6 and 0.3 scale, switched at 0.5× and 0.75× of a configurable distance).

### Cited Findings
- Material-slot colouring, where voxels are tagged with a semantic slot that is resolved to a colour at bake time: Veloren `HumColorSpec::color_segment`. — [load.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/load.rs)
- Greyscale tint, where only grey voxels or texels are recoloured: Veloren `recolor_grey` (base grey 178, linear space) and Hytale's grey areas mapped through a gradient. — [load.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/load.rs); [Hytale 2020](https://hytale.com/news/2020/5/progress-update-may-30-2020)
- One mesh per figure and one draw per figure, with bones in a uniform buffer: Veloren. — [cache.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/cache.rs); [drawer.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/render/renderer/drawer.rs); [figure/mod.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/mod.rs)
- Appearance-keyed model cache with time-based eviction (3600 ticks) and asynchronous meshing: Veloren. — [cache.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/cache.rs)
- Distance-based LOD with three levels stored as vertex ranges in one buffer: Veloren. — [cache.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/cache.rs); [figure/mod.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/mod.rs)
- Distance-based reduction of the animation and update rate: Veloren `MIN_PERFECT_RATE_DIST = 100.0`. — [figure/mod.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/figure/mod.rs)
- Curated palettes rather than free RGB: Hytale gradient sets and named colours (`Scavenger_Hair.PitchBlack`); Veloren per-species colour arrays with `validate()` clamping. — [blockymodel-merger](https://pkg.go.dev/github.com/hytale-tools/blockymodel-merger@v0.4.0); [humanoid.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/comp/body/humanoid.rs)

### Inferences
These are design suggestions for this project and are not confirmed by any source.
- Colour handling: keep part meshes shared and colour-agnostic, with per-vertex slot IDs (skin, hair, eyes, shirt, pants, boots). Resolve colours in the shader from a small per-player palette (six colours) passed as instance or material data. Unlike Veloren's bake-time recolour, distinct colour choices then do not create distinct cached meshes. This also matches the project's single bindless toon material.
- Merging and caching: merge part meshes per character into one skinned mesh, or keep one mesh per part with a shared skeleton. Cache the merged mesh keyed by part IDs only, without colours, so many players reuse it.
- LOD: at ~1000 triangles, a low LOD from voxel downsampling (Veloren-style 0.6 and 0.3) or a simple impostor beyond ~0.75 of view distance is likely enough. Throttling animation updates by distance (Veloren) is a cheap CPU win.
- Validation: represent appearance on the wire as bounded `u8` or `u16` IDs that index content-pack registries. This follows the project's invariants 2 and 10, and the server validates the IDs as Veloren's `validate()` does.

### Gaps
- I found no sourced benchmarks of how many characters each game renders at what frame rate.
- I found no developer talks or postmortems on Hytale's or Vintage Story's character renderers.
- I did not check Bevy-specific batching of skinned meshes in 0.20 here; that is out of scope for this note.
