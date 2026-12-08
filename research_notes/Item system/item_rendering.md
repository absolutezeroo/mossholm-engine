# Item rendering: held items, dropped items and inventory icons (Bevy 0.20, Blockbench)

Scope: the client-side rendering of items for the voxel MMO. Primary sources are web pages (URLs) and local files: Bevy 0.20.1 sources in `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/` and repository files. Measurements of the six wooden tools come from a Python read of the `.bbmodel` JSON, run during this research.

## Q1. What does the artist's current material contain (audit of the six wooden tools)?

### Takeaway
The six tools are sound low-poly blockouts, with 4 to 9 cubes and 48 to 108 triangles each, all under the 120-triangle held-item budget. They do not yet follow the project conventions. They use a different unit from the character: each Blockbench unit carries 1 texel, against 2 for the character. Their origin is the handle end, not the grip. Their striking edges point in inconsistent directions, the shovel is upside down compared with the others, and they use inflate.

### Cited Findings
- All six files are Bedrock-format `.bbmodel` (`meta.model_format: "bedrock"`, `box_uv: true`), with `resolution` 64×64 and one embedded 64×64 PNG each. No file has a `display` block — `content/core/assets/models/items/*.bbmodel`.
- Measured per file (units are Blockbench units, Y up):

  | File | Cubes | Triangles | Bounding box (units) | Opaque texels | Distinct colours | Max channel |
  |---|---|---|---|---|---|---|
  | wooden_axe | 7 | 84 | x −3..8, y 0..19, z −1..1 | 432 | 312 | 226 |
  | wooden_hammer | 6 | 72 | x −6..6, y 0..18, z −3..3 | 752 | 473 | 207 |
  | wooden_hoe | 4 | 48 | x −2..2, y 0..18, z −8..1.5 | 304 | 198 | 237 |
  | wooden_pickaxe | 9 | 108 | x −10..10, y 0..17, z −2..2 | 396 | 295 | 197 |
  | wooden_shovel | 5 | 60 | x −4..4, y 0..26, z −2..2 | 410 | 253 | 217 |
  | wooden_sword | 5 | 60 | x −4..4, y 0..25, z −1..1 | 360 | 232 | 210 |

  Source: `content/core/assets/models/items/*.bbmodel`.
- Handles and shafts are 2×2 units in cross-section and start at y = 0. The sword starts with its pommel at y = 0. The shovel instead has its blade at y = 0..9 and its shaft at y = 9..26: its head points to −Y while every other tool's head points to +Y — `wooden_shovel.bbmodel`.
- The striking edges point different ways. The axe blade is at +X (`blade_edge` x 6..8). The pickaxe arms and hammer heads extend along ±X. The hoe blade is at −Z (z −8..−3) — same files.
- Rule breaks against the skill: `inflate` 0.5 on the axe's rope bindings, `inflate` −0.05 on several cubes (axe head, hammer binding, shovel binding), and element rotations of 180° (Z, handles) and 90° (pickaxe arm tips, hoe blade). Every rotation is a multiple of 90°, so the geometry stays on the grid — same files. The skill states: "No stretching, no inflate, no element rotation" — `.agents/skills/voxel-character-art/SKILL.md`.
- The character uses a different format: `body.bbmodel` is `model_format: "free"` (Generic), with `mesh` elements, per-face UV and a 128×128 texture. A 5-unit face maps to 10 texels, so 2 texels per unit, i.e. 1 texel per voxel at 0.5 unit per voxel — `content/core/models/humanoid/body.bbmodel`. The skill confirms: "1 voxel = 1/32 of a block = 0.5 Blockbench unit, with one texel per voxel face" — `.agents/skills/voxel-character-art/SKILL.md`.
- The character skeleton's anchors, in units: `item_r` at (5, 9.75, −0.75), `item_l` at (−5, 9.75, −0.75), `back_slot` at (0, 20.5, 2.5), `head_slot` at (0, 27.5, 0). `head_slot` sits on the skull, about 28 units ≈ 56 voxels up — `body.bbmodel` groups. (The skill quotes `item_r` as (10, 19.5, −1.5), the same point expressed in voxels.)
- Blockbench's glTF export scale defaults to 16 units per glTF unit (`new Setting('model_export_scale', {category: 'export', value: 16, ...})`) — [Blockbench setup_settings.js](https://github.com/JannisX11/blockbench/blob/master/js/interface/setup_settings.js). The codec divides geometry by it (`scale_factor: 1/options.scale`) — [Blockbench gltf.js](https://github.com/JannisX11/blockbench/blob/master/js/formats/standards/gltf.js).

### Inferences
- **The unit mismatch is the main finding.** Exported at the default scale (16 units = 1 block), the tools carry 1 texel per unit, i.e. 16 px per block. That is half the texel density of the character and of the 32 px block textures. The sword would be 25 units = 50 voxels, ≈ 0.86 × the 58-voxel character, against a one-handed maximum of 0.6×. The pickaxe head would be 40 voxels wide, wider than the character's shoulders (arms at x = ±5 units → ~24 voxels).
- **Read as 1 unit = 1 voxel, everything fits.** The 2-unit handles become 2 voxels, matching the skill's "handle 2 to 3 voxels thick". One texel per unit becomes one texel per voxel, i.e. 32 px per block, the same as the character and the blocks. The sword becomes 25 voxels ≈ 0.43 × the character, the shovel 26 voxels ≈ 0.45 ×. The artist probably modelled "1 unit = 1 voxel" in a Bedrock project, where the default grid suggests 16 units = 1 block.
  - Fix A: export these files with glTF scale 32.
  - Fix B: rebuild them at 0.5 unit per voxel like the character.
  - Either way, one rule must be written down, and a check must compute texel density from the `.glb`, because a wrong export scale fails silently.
- Under that reading, inflate 0.5 makes half-voxel bumps (off-grid). Inflate −0.05 is a z-fighting workaround: replace it with the skill's "1-voxel inset" rule.
- At 198 to 473 distinct colours on 300 to 750 texels, the textures are largely unique per texel, which points to noise or gradient painting. Two textures exceed the ≤ 219 channel cap (axe 226, hoe 237). Review them against the skill's "structured micro-detail, never random" rule. This is a by-eye check, not proven.
- Texture use is low: 7–18 % of each 64×64 texture is opaque. A shared atlas, or 32×32 textures, would waste less.

### Gaps
- The artist's intent (Minecraft scale versus 1 unit = 1 voxel) cannot be confirmed from the files. Ask them.
- The forearm and fist dimensions of the current body were not measured. The "handle 1 voxel inset inside the fist" check needs those dimensions.
- Location conflict: the files are in `content/core/assets/models/items/`, while the skill says `content/core/models/items/`. The repository has both `content/core/blocks/*.ron` and `content/core/assets/blocks/*.ron` (a layout migration seems in progress; see `research_notes/Content file layout/`). Not resolved here.

## Q2. Which Blockbench format and export path should items use?

### Takeaway
Keep `.bbmodel` as the source and a binary `.glb` as the runtime file, the same pipeline as the character. The Generic ("free") format is the most flexible: it has meshes, per-texture UV size, multiple textures and bone rotations. The Bedrock entity format allows only one texture and has no Display mode. Java Block/Item is the only format with a Display mode, but it is capped at 3×3×3 blocks, rotates cubes on one axis and has no bone rotations. Blockbench's glTF export does not carry display settings.

### Cited Findings
- Blockbench format table — [Blockbench Format Features](https://www.blockbench.net/wiki/blockbench/formats):
  - Java Block/Item: cube rotation on 1 axis ("Limited to multiples of 22.5° before 1.21.6"), no bone rotations, size limit 3×3×3 blocks, multiple textures, no model animations.
  - Bedrock Model: 3-axis cube rotations, bone rotations, unlimited size, single texture, animations.
  - Generic Model: 3 axes, bone rotations, multiple textures, animations.
  - Every format exports `.obj`, `.gltf` and `.bbmodel`.
- Format flags in source:
  - Generic: `meshes: true`, `rotate_cubes: true`, `bone_rig: true`, `optional_box_uv: true`, `per_texture_uv_size: true`, `uv_rotation: true`, `animation_mode: true`, and no `display_mode` — [generic.ts](https://github.com/JannisX11/blockbench/blob/master/js/formats/generic.ts).
  - Java Block: `display_mode: true` — [java_block.ts](https://github.com/JannisX11/blockbench/blob/master/js/formats/java/java_block.ts).
  - Bedrock entity: `single_texture: true`. Bedrock block: `display_mode: true` — [bedrock.js](https://github.com/JannisX11/blockbench/blob/master/js/formats/bedrock/bedrock.js).
- glTF codec export options: `encoding` (ASCII or Binary), `scale` (default `model_export_scale`), `embed_textures` (default true), `armature` (default false), `animations` (default true). The exporter passes `forcePowerOfTwoTextures` and `embedImages` when embedding. No display settings are exported — [gltf.js](https://github.com/JannisX11/blockbench/blob/master/js/formats/standards/gltf.js).
- Blockbench's Display mode has built-in reference scenes for slots: `ground`, `head`, `on_shelf`, `thirdperson_righthand`, `fixed`, `gui`, and others, plus `handheld` and `rod` presets — [display_mode.js](https://github.com/JannisX11/blockbench/blob/master/js/display_mode/display_mode.js).
- Bevy 0.20.1 `Gltf` exposes `named_nodes: HashMap<Box<str>, Handle<GltfNode>>`. `GltfNode` has `transform`, `children`, `mesh` and `extras: Option<GltfExtras>` — `bevy_gltf-0.20.1/src/assets.rs` (lines 34, 98–115).
- The character pipeline already exports `.glb` (gltf codec, binary, embedded textures, `armature` unchecked) and checks it with `check_glb.py`. A trap is documented: exporting before the texture is decoded embeds an empty 16×16 texture — `.agents/skills/voxel-character-art/SKILL.md` step 7.
- ADR 0022 reserves the Java Block/Item format plus an import tool to RON element boxes for non-cube *blocks*, and glTF for animated block entities — `docs/adr/0022-block-appearance.md` line 43.

### Inferences
- Use Generic for new items, so that items and characters share one format, unit and UV convention (per-face UV, one texel per voxel), and the existing `check_glb.py` logic can be reused. Bedrock box UV is acceptable for simple tools, but it ties UV layout to cube size and allows a single texture.
- Do not author display transforms in Blockbench Display mode. Only Java Block/Item and Bedrock block have it, the glTF export drops it, and the Java format's limits (3×3×3, 1-axis rotation) do not fit polearms. Put transforms in the item's RON data. If an editing aid is wanted later, an in-game dev gizmo is closer to Vintage Story's `.tfedit` approach (see Q3).
- Packs: `<pack>/…/models/items/<name>.{bbmodel,glb}` next to the item definition RON. The `.bbmodel` is the source, the `.glb` the runtime asset, the same split as the humanoid parts. Follow whichever layout the in-progress content-layout migration settles on.

### Gaps
- Whether Blockbench's glTF exporter names empty groups and locators as glTF nodes was not verified end to end for items. `Locator` creates `new THREE.Object3D()` named by uuid, not by name ([locator.js](https://github.com/JannisX11/blockbench/blob/master/js/outliner/types/locator.js)). The body's empty anchor groups (`item_r`…) do come out as named nodes (`reports/Optimized modular voxel characters.md` reports 4 anchor nodes in the player glb). So use **empty groups**, not locators, for any grip or anchor node.

## Q3. Bake the in-hand orientation into the model, or keep models upright plus per-context display transforms in data?

### Takeaway
Every reference engine keeps **one canonical model plus per-context transforms in data, with inherited defaults**:
- Minecraft: `display` with `thirdperson_righthand`, `gui`, `ground`, `fixed`, `head`…, inherited from parents such as `item/handheld`.
- Vintage Story: `tpHandTransform`, `guiTransform`, `groundTransform`, `fpHandTransform`, `toolrackTransform`, with per-type defaults.
- Veloren: a per-item offset in a manifest; orientation comes from per-ability animation code acting on the `main` and `second` bones.

Baking the in-hand pose (the skill's current convention) only works for the hand. Every other context (back slot, ground, rack, icon) would then need an inverse transform anyway.

### Cited Findings
- **Minecraft display transforms.**
  - Positions are `thirdperson_righthand`, `thirdperson_lefthand`, `firstperson_righthand`, `firstperson_lefthand`, `gui`, `head`, `ground`, `fixed` (item frames) and `on_shelf`, each with `rotation`, `translation` and `scale`.
  - Translation is clamped to ±80 and scale to ≤ 4. "Translations are applied to the model before rotations."
  - In item models, a position that sets only some of the three fields does not inherit the missing ones from the parent.
  - `gui_light` is `"front"` (flat item) or `"side"` (block-like shading).

  Source: [Minecraft Wiki – Model](https://minecraft.wiki/w/Model).
- `item/handheld` (parent of all tools): `thirdperson_righthand` rotation [0, −90, 55], translation [0, 4.0, 0.5], scale 0.85; the left hand mirrors it as [0, 90, −55]; `firstperson_righthand` rotation [0, −90, 25], translation [1.13, 3.2, 1.13], scale 0.68 — [handheld.json 1.21.4](https://raw.githubusercontent.com/InventivetalentDev/minecraft-assets/1.21.4/assets/minecraft/models/item/handheld.json).
- `item/generated`: `ground` translation [0, 2, 0], scale 0.5; `head` rotation [0, 180, 0], translation [0, 13, 7]; `thirdperson_righthand` translation [0, 3, 1], scale 0.55; `fixed` rotation [0, 180, 0]; `gui_light: "front"` — [generated.json 1.21.4](https://raw.githubusercontent.com/InventivetalentDev/minecraft-assets/1.21.4/assets/minecraft/models/item/generated.json).
- `block/block` (parent of block items): `gui` rotation [30, 225, 0], scale 0.625; `ground` translation [0, 3, 0], scale 0.25; `fixed` scale 0.5; `thirdperson_righthand` rotation [75, 45, 0], translation [0, 2.5, 0], scale 0.375; `firstperson_righthand` rotation [0, 45, 0], scale 0.40 — [block.json 1.21.4](https://raw.githubusercontent.com/InventivetalentDev/minecraft-assets/1.21.4/assets/minecraft/models/block/block.json).
- A tool's own model is only `{"parent": "minecraft:item/handheld", "textures": {"layer0": "minecraft:item/wooden_pickaxe"}}`. Since 1.21.4 an item definition in `assets/<ns>/items/` points to it (`{"model": {"type": "minecraft:model", "model": "minecraft:item/wooden_pickaxe"}}`) — [wooden_pickaxe.json model](https://raw.githubusercontent.com/InventivetalentDev/minecraft-assets/1.21.4/assets/minecraft/models/item/wooden_pickaxe.json), [items/wooden_pickaxe.json](https://raw.githubusercontent.com/InventivetalentDev/minecraft-assets/1.21.4/assets/minecraft/items/wooden_pickaxe.json), [Minecraft Wiki – Model](https://minecraft.wiki/w/Model).
- **Vintage Story `ModelTransform`.**
  - Fields: `Translation`, `Rotation` (degrees), `Origin` (rotation and scale pivot, default 0.5, 0.5, 0.5), `Scale` (uniform) or `ScaleXYZ`, and `Rotate`. `Rotate` means "for Gui Transform: whether to slowly spin in gui item preview; for Ground Transform: whether to apply a random rotation to the dropped item".
  - The matrix order is translate, then translate to origin, then rotate X, Y, Z, then scale, then translate back from origin.
  - The doc comment says: "Use '.tfedit' in game to help customize these values" — an in-game transform editor.

  Source: [vsapi ModelTransform.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Collectible/ModelTransform.cs).
- Vintage Story defaults by type, from the same file:
  - `ItemDefaultTp`: translation (−1.5, −1.6, −1.4), rotation (0, −62, 18), scale 0.33.
  - `ItemDefaultFp`: translation (0.05, 0, 0), rotation (180, 90, −30).
  - `ItemDefaultGui`: no rotation, `Rotate = false`.
  - `BlockDefaultGui`: rotation (−22.6, −45.3, 0).
  - `BlockDefaultTp`: translation (−2.1, −1.8, −1.5), rotation (0, −45, −25), scale 0.3.
  - `BlockDefaultGround`: rotation (0, −45, 0), origin (0.5, 0, 0.5), scale 1.5.
- Vintage Story item JSON: `fpHandTransform`, `tpHandTransform`, `guiTransform`, `groundTransform` ("rendered as a dropped item on the ground") and `toolrackTransform`. `shape`: "If left empty the item will instead use the texture assigned to it and turn it into a shape by default". `heldTpHitAnimation` and `heldTpIdleAnimation` select per-item hold and hit animations — [VS wiki – Item Json Properties](https://wiki.vintagestory.at/Modding:Item_Json_Properties) (the page says it is outdated).
- **Veloren.** Each weapon in `biped_weapon_manifest.ron` has a `vox_spec: (model, (x, y, z) offset)`, for example `("weapon.sword.greatsword.bronze-2h", (-1.5, -4.0, -4.0))` — [biped_weapon_manifest.ron](https://gitlab.com/veloren/veloren/-/raw/master/assets/voxygen/voxel/biped_weapon_manifest.ron). The character skeleton has `hand_l`, `hand_r`, `main`, `second`, `lantern` and `hold` bones. `main_mat = control_l_mat * main` and `second_mat = control_r_mat * second`: the weapon is driven by a "control" transform, and the hands are posed relative to it. Back carry is hard-coded per `ToolKind` and hand count (for example `self.main.position = Vec3::new(0.0, -5.0 - self.back_carry_offset, 6.0)`) — [veloren voxygen/anim/src/character/mod.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/anim/src/character/mod.rs).
- **Hytale** (community docs, not official). Item JSON has `Model` (a `.blockymodel` path), `Icon` (a PNG under `Common/Icons/ItemsGenerated/`) and `PlayerAnimationsId` ("Axe", "Item"…), which picks the animation set used while the item is held — [Hytale JSON Asset Guide](https://ijaco25.github.io/guides/hytale_json_systems_review/), [hytale-modding-docs tutorial](https://hytale-moddings.github.io/hytale-modding-docs/tutorials/beginner/create-an-item/). The official Blockbench Hytale plugin handles "Attachments … anything from hairstyles to clothing items and weapons" — [Hytale plugin about.md](https://cdn.jsdelivr.net/gh/JannisX11/blockbench-plugins@master/plugins/hytale_plugin/about.md).

### Inferences
- **Recommendation: an upright canonical "item space" plus per-context transforms in data, with defaults by hold class.** This is the Minecraft parent / Vintage Story defaults pattern.
  - A modder draws an item once, upright, and gets hand, back, ground, rack and icon placement for free from the item's class (`tool`, `sword`, `polearm`, `block`, `flat`).
  - Per-item overrides are optional and partial, field by field: the opposite of Minecraft's all-or-nothing per position.
  - A model is reusable across items: a gold pickaxe reuses the pickaxe geometry with another texture.
- Proposed item-space convention, which preserves the skill's in-hand result:
  - Origin at the **grip centre**: where the fist closes, not the handle end.
  - **+Y** along the long axis toward the head or blade.
  - The striking edge (axe blade, pick tip, hoe blade, sword edge) toward **−Z**.

  With this convention the default `hand` transform is a single `rotate_x(−90°)`. It maps +Y → −Z (long axis forward when the arm hangs) and −Z → −Y (head down), which is exactly the skill's "long axis −Z, head toward −Y". The swing then happens in the YZ plane, the plane of the `arm_r`/`forearm_r` X-only rotations used by `break`, so the edge leads the swing.
  - Today the axe, pickaxe and hammer put their edges on ±X and would strike sideways. They need a 90° Y turn, or an `edge` override in data.
- Keep a uniform `scale` field but default it to 1.0 for held tools: the skill forbids scaling, for texel-density consistency. Only block items and flat items should use scale ≠ 1, as Minecraft does with 0.375 for a block in hand and 0.25 on the ground.
- Mirroring for `item_l`: use a per-context `left_hand` transform defaulting to the mirror of `hand`, as Minecraft's left hand mirrors the right. This replaces the skill's rule "keep it symmetric around x = 10", which only works for symmetric items.
- Transforms are client-only presentation data (never in `game_sim`, never sent as state). They belong in the item's content RON, which `game_content` validates (bounded translation, finite numbers, scale in (0, 4]), in the Minecraft clamp spirit.

### Gaps
- The exact meaning of Hytale's held-item attachment (bone name, offsets) is undocumented in official sources. The community docs conflict on paths and should be treated as unverified.
- Veloren's per-ability hand and weapon offsets live in many animation files (`alpha.rs`, `wield.rs`…). Only `mod.rs` was read.

## Q4. How do held items attach to the hand in Bevy 0.20, including two-handed tools?

### Takeaway
Spawn the item's mesh as a rigid child entity of the `item_r` (or `item_l`) anchor entity found in `CharacterBones`, with the item's `hand` transform as its local `Transform`. Transform propagation makes it follow the animation for free, exactly like the existing parts. Two-handed tools stay attached to one hand; the other hand is placed by a two-handed clip set selected by the item's hold class, the Veloren, Vintage Story and Hytale pattern. Inverse kinematics (IK) is not needed at first.

### Cited Findings
- The client already stores skeleton nodes by name, anchors included, in `CharacterBones(BTreeMap<String, Entity>)`, with the comment "read by the hair spring and held items, next steps". Parts are spawned as `(Name, Mesh3d, MeshMaterial3d, Transform, ChildOf(bone))` — `crates/game_client/src/character/spawn.rs`.
- `item_r` and `item_l` are attach points in `humanoid.ron` (`attach_points: ["head_slot", "back_slot", "item_r", "item_l"]`) — `content/core/characters/humanoid.ron`.
- The report on modular characters: "Held items stay rigid children of `item_r`/`item_l`", and animation keys only the 11 bones — `reports/Optimized modular voxel characters.md` line 74.
- Veloren drives two-handed weapons through a shared "control" matrix and places the hands relative to it (`hand_l: control_l_mat * hand_l_mat`, `main: control_l_mat * main`) — [veloren character/mod.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/anim/src/character/mod.rs).
- Vintage Story selects per-item held animations (`heldTpIdleAnimation`, `heldTpHitAnimation`) — [VS wiki](https://wiki.vintagestory.at/Modding:Item_Json_Properties). Hytale selects an animation set per item (`PlayerAnimationsId`) — [Hytale JSON Asset Guide](https://ijaco25.github.io/guides/hytale_json_systems_review/) (community source).

### Inferences
- Client components: `HeldItem { item: ItemDefId, hand: Hand }` on the character. A system diffs the equipped item against the spawned child: despawn the old child, spawn `(Mesh3d, MeshMaterial3d, Transform = def.display.hand, ChildOf(bones["item_r"]))`. No `AnimationTargetId`: the item is not animated by clips.
- Equipment is replicated server state, an identifier only. The rendering is client-side presentation, consistent with INV 1 and 9 (identifiers, never entities).
- Two-handed: the item data declares `hold: one_hand | two_hand | polearm | block`. The animation graph picks the clip set for that class: the `two_hand` idle places `forearm_l` on the shaft. The item stays a child of `item_r` only. A `grip_secondary` empty group in the `.bbmodel` can be used by a check, or later by a 2-bone IK on the left arm. Since elbows rotate only in X, the IK would be constrained: defer it until a clip cannot reach the shaft.
- Back slot: a `back` display transform, defaulting per hold class, attached under `back_slot`. This mirrors Veloren's per-ToolKind back carry, but as data instead of code.

### Gaps
- No primary source compared IK against clip-placed hands for rigid voxel rigs. This is a judgement call.

## Q5. Inventory icons: pre-rendered sprites or render-to-texture at load?

### Takeaway
Generate icons from the 3D models at content load, with Bevy 0.20 render-to-texture into an **atlas image**, and allow an optional hand-drawn PNG override per item. Minecraft renders 3D item models into a GUI item atlas since 1.21.6. Veloren software-rasterises its `.vox` icons with a per-item `VoxTrans` (offset, rotation, zoom) and caches them. Hytale ships generated icon PNGs. All the Bevy APIs needed are verified in 0.20.1.

### Cited Findings
- Bevy 0.20.1 `RenderTarget` is now a **separate component**: `#[derive(Component, …)] pub enum RenderTarget { Window(WindowRef), Image(ImageRenderTarget), TextureView(ManualTextureViewHandle), None { size: UVec2 } }`. `Camera` lists `RenderTarget` in `#[require(...)]`. `ImageRenderTarget { handle: Handle<Image>, scale_factor: f32 }` — `bevy_camera-0.20.1/src/camera.rs` lines 377–385, 891–910, 987–993.
- `Camera` fields in 0.20.1: `viewport: Option<Viewport>`, `order: isize`, `is_active: bool`, `output_mode`, `msaa_writeback`, `clear_color: ClearColorConfig`, `invert_culling`, `sub_camera_view` — same file, lines 385–413. `ClearColorConfig::{Default, Custom(Color), None}` — `bevy_camera-0.20.1/src/clear_color.rs`.
- `Image::new_target_texture(width, height, format, view_format)` sets `TEXTURE_BINDING | COPY_DST | RENDER_ATTACHMENT` — `bevy_image-0.20.1/src/image.rs` line 1253.
- The official 0.20.1 example spawns:
  - `(Camera3d::default(), Camera { order: -1, clear_color: Color::WHITE.into(), ..default() }, RenderTarget::Image(image_handle.clone().into()), Transform…, first_pass_layer)`;
  - a target `Image::new_target_texture(512, 512, TextureFormat::Rgba8Unorm, Some(TextureFormat::Rgba8UnormSrgb))`;
  - isolation with `RenderLayers::layer(1)`.

  Source: [render_to_texture.rs v0.20.1](https://github.com/bevyengine/bevy/blob/v0.20.1/examples/3d/render_to_texture.rs).
- Other verified APIs:
  - `RenderLayers::layer(n)`: `bevy_camera-0.20.1/src/visibility/render_layers.rs` line 60.
  - `OrthographicProjection` and `ScalingMode`: `bevy_camera-0.20.1/src/projection.rs` lines 523 and 580.
  - `TextureAtlasLayout::from_grid`: `bevy_image-0.20.1/src/texture_atlas.rs` line 133.
  - `ImageNode { image, texture_atlas: Option<TextureAtlas>, color, flip_x, flip_y, … }`: `bevy_ui-0.20.1/src/widget/image.rs` line 18.
  - `ViewportNode { camera: Option<Entity> }`, a UI node showing a camera's render, for a live 3D preview: `bevy_ui-0.20.1/src/widget/viewport.rs` line 43.
  - GPU readback `Readback::texture(handle)` and `ReadbackOnce::texture(handle)`, to save icons to disk: `bevy_render-0.20.1/src/gpu_readback.rs` lines 85–131.
- Minecraft 1.21.6 split GUI rendering into prepare and render phases. Items are drawn into "an item atlas `GpuTexture` which the item is drawn to and then that texture is submitted as a `BlitRenderState`". Bounds are a 16×16 square unless `oversized_in_gui` — [NeoForged 1.21.6 primer](https://docs.neoforged.net/primer/docs/1.21.6) (secondary source derived from decompiled code).
- Minecraft block items use the block model's `gui` transform: rotation [30, 225, 0], scale 0.625, i.e. an isometric 3D render — [block.json](https://raw.githubusercontent.com/InventivetalentDev/minecraft-assets/1.21.4/assets/minecraft/models/block/block.json). `gui_light` `"side"` against `"front"` controls icon shading — [Minecraft Wiki – Model](https://minecraft.wiki/w/Model).
- Veloren `item_image_manifest.ron` formats: `Png(specifier)`, `Vox(specifier)`, `VoxTrans(specifier, offset, (x_rot, y_rot, z_rot), zoom)`, for example the Anvil at `(0.5, 0.5, 0.0), (0.0, 60.0, 90.0), 1.0` — [item_image_manifest.ron](https://gitlab.com/veloren/veloren/-/raw/master/assets/voxygen/item_image_manifest.ron). Icons are rasterised on the CPU with the `euc` crate (`use euc::{Pipeline, buffer::Buffer2d, rasterizer}`, `draw_voxes`, super-sampling) — [veloren ui/graphic/renderer.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/ui/graphic/renderer.rs).
- Vintage Story's `guiTransform.rotate` makes the item "slowly spin in gui item preview", i.e. live 3D rendering in the GUI — [ModelTransform.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Collectible/ModelTransform.cs).
- Hytale icons are PNGs under `Common/Icons/ItemsGenerated/` — [hytale-modding-docs tutorial](https://hytale-moddings.github.io/hytale-modding-docs/tutorials/beginner/create-an-item/) (community).

### Inferences
- **One-pass atlas bake.**
  - Put every item mesh, each with its `gui` transform, on a grid in world space on a private `RenderLayers::layer(N)`, with one light on the same layer.
  - Render once with a single orthographic `Camera3d` into one `Image::new_target_texture(cols*64, rows*64, Rgba8Unorm, Some(Rgba8UnormSrgb))`, using `ClearColorConfig::Custom(Color::NONE)` for transparency.
  - Then set `is_active = false` (or despawn the camera) and build a `TextureAtlasLayout::from_grid`.
  - UI slots use `ImageNode` with `texture_atlas`.

  The orthographic projection makes every cell identical, so there is one draw pass for all icons, and the toon shading and outline match the world. Cost: one extra frame of GPU work at load or on pack change. No per-frame cost.
- Default `gui` transforms per class:
  - `block`: Minecraft-like isometric (30°, 225°).
  - `tool`: diagonal, handle bottom-left, head top-right, like the MC sprite convention, i.e. rotate the upright model about −45° in Z, facing the camera.
  - `flat`: front view.
- Optional `icon: "textures/items/foo.png"` in the item RON overrides the bake. This covers hand-drawn icons and flat-only items.
- Disk cache keyed by content hash (`Readback` → PNG): skip it. Rendering six to a few hundred icons in one pass takes milliseconds. Add it only if load time is measured to suffer.
- Pitfall: Bevy's frustum culling and `RenderLayers` must keep icon meshes out of the main camera. The bake can share the shared item materials (Q7), so batching holds.

### Gaps
- The exact timing for reading a render-to-texture image after one frame in 0.20 (whether one or two `Update` ticks are needed before the image is valid for UI) was not verified. Test it in a headless-with-GPU run.
- The NeoForged primer is a secondary source. No official Mojang changelog describing the GUI item atlas was found.

## Q6. Flat sprites extruded into 3D (Minecraft `item/generated`) as an alternative authoring path?

### Takeaway
Minecraft and Vintage Story both turn a 2D item texture into a 3D model when no shape is given: `item/generated` with `layer0`, and Vintage Story's "If left empty the item will instead use the texture assigned to it and turn it into a shape". This is a cheap path for simple items (ingots, food, gems) and gives modders a no-Blockbench route. The extrusion code itself is not documented officially.

### Cited Findings
- "Setting `parent` to `item/generated` creates the model from the specified icon"; `layer_N` only works with `item/generated` — [Minecraft Wiki – Model](https://minecraft.wiki/w/Model).
- Vintage Story `shape`: "If left empty the item will instead use the texture assigned to it and turn it into a shape by default" — [VS wiki](https://wiki.vintagestory.at/Modding:Item_Json_Properties).
- Extrusion behaviour reported in bugs:
  - Edges were lost on translucent pixels, because only alpha 0 counts as transparent ([MC-121516](https://bugs-legacy.mojang.com/browse/MC-121516)).
  - Two-layer items render invisible internal faces ([MC-276667](https://bugs-legacy.mojang.com/browse/MC-276667)).
  - A texture touching the 16×16 border breaks the 3D rendering ([Forge forum](https://forums.minecraftforge.net/topic/31845-18-item-rendering-is-a-bit-broken)).

### Inferences
- If adopted, the extruder is ~100 lines of Rust in `game_content` or the client. For each opaque texel: emit the front and back quads (or one quad per plane with an alpha cut-out), plus side quads only where the neighbour texel is transparent, with a thickness of 1 voxel (1/32 block). A greedy merge of side runs keeps the triangle count low.
  - Treat alpha < 128 as transparent, to avoid the MC-121516 class of bugs.
  - Skip internal faces between layers.
  - Test it with insta snapshots of the triangle count.
- YAGNI for now: all six current items are Blockbench models. Add `model: Flat("textures/items/x.png")` when the first flat item (ingot, food) arrives.

### Gaps
- Minecraft's `ItemModelGenerator` algorithm was not read: no primary source was fetched.

## Q7. Dropped items in the world: rotation, bobbing, batching, LOD

### Takeaway
Render dropped items as small 3D models with a visual-only spin and bob. Minecraft uses 1 rad/s, a period of π s, +0.0625 to +0.2625 blocks, and a random phase. Show a few copies for large stacks, merge nearby stacks on the server, and hide them beyond ~16–32 blocks. Bevy 0.20 instances entities sharing mesh and material automatically, so the cost is CPU-side transform updates, not draw calls.

### Cited Findings
- **Minecraft rendering:**
  - The model rotates at 1 radian per second, visual only.
  - It bobs on a sine of period π seconds, with a Y offset between 0.0625 and 0.2625 blocks.
  - Spin and bob share one random phase.
  - Copies shown: 1 for 1 item, 2 for 2–16, 3 for 17–32, 4 for 33–48, 5 for 49+.
  - Thick models get random offsets up to ±0.15 blocks.
  - Items render out to about 16 blocks (Java "Entity Distance").
  - Hitbox 0.25 × 0.25.

  Source: [Minecraft Wiki – Item (entity)](https://minecraft.wiki/w/Item_(entity)).
- **Minecraft simulation:** stacks merge when the same type is within a 0.5 × 0.25 × 0.5 box and the total fits a stack; merges are attempted every 40 ticks; items despawn after 6000 ticks (5 min) — same page.
- Minecraft `ground` display: `item/generated` scale 0.5 and translation [0, 2, 0]; `block/block` scale 0.25 and translation [0, 3, 0] — [generated.json](https://raw.githubusercontent.com/InventivetalentDev/minecraft-assets/1.21.4/assets/minecraft/models/item/generated.json), [block.json](https://raw.githubusercontent.com/InventivetalentDev/minecraft-assets/1.21.4/assets/minecraft/models/block/block.json).
- Vintage Story `groundTransform` with `Rotate` = "apply a random rotation to the dropped item". `BlockDefaultGround` has origin (0.5, 0, 0.5) and scale 1.5 — [ModelTransform.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Collectible/ModelTransform.cs).
- Veloren item drops use `item_drop_manifest.ron` (item → voxel model) and a static `idle` pose (`next.bone0.position = …; next.bone0.orientation.rotate_x(...)`) with no spin — [item_drop_manifest.ron](https://gitlab.com/veloren/veloren/-/raw/master/assets/voxygen/voxel/item_drop_manifest.ron), [anim/src/item/idle.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/anim/src/item/idle.rs).
- **Bevy batching:**
  - Bevy has "automatic instancing for any entities that share the same mesh and material".
  - GPU-driven rendering since 0.16; multi-draw and GPU culling on Vulkan only.
  - "Spawn entities with a cloned mesh and material handle to keep automatic instancing enabled".
  - `MeshTag` adds a per-instance `u32` readable with `mesh_functions::get_tag(instance_index)`.

  Source: [Bevy 0.16 release notes](https://bevy.org/news/bevy-0-16/).
- `MeshTag { value: u32 }` exists in 0.20.1: `bevy_mesh-0.20.1/src/components.rs` line 205.
- `VisibilityRange` (distance-based visibility, a plugin running in `CheckVisibility`): `bevy_camera-0.20.1/src/visibility/range.rs` lines 29–80.
- `NotShadowCaster` and `NotShadowReceiver`: `bevy_light-0.20.1/src/lib.rs` lines 264 and 272.
- The project report notes that the real per-character cost is CPU: "each animated part changes its `GlobalTransform` every frame, and it is re-extracted and re-uploaded" — `reports/Optimized modular voxel characters.md` line 25.

### Inferences
- **Client:** one entity per dropped stack (not per copy), with `Mesh3d` and `MeshMaterial3d` cloned from the item's cached handles, so automatic instancing applies. Copies for large stacks are 1 to 3 extra child entities.
  - Spin and bob run in a client-only `Update` system from `Time` and a phase hashed from the drop's network id. Never in `game_sim`: it is presentation.
  - `VisibilityRange` hides drops beyond ~32 blocks. Optionally add `NotShadowCaster` beyond a short range.
- Ground transform defaults:
  - tools lie flat (rotate the upright model 90° about X so it rests on the ground) at scale 1.0. Tools are 0.4–0.8 block long at the 1/32 grid, already small.
  - block items at scale 0.25–0.35, like Minecraft's 0.25.
- If hundreds of drops ever cost CPU (moving `GlobalTransform`s), move the spin and bob into the item material's vertex shader. Time and phase come from `MeshTag`, so the entities become static and nothing is re-uploaded. Measure first (`performance-profiling` skill).
- **Server:** drops are a server-authoritative entity type with merge, despawn, a per-chunk cap and pickup validation. That design is outside this rendering scope but is required against flooding (INV 2).

### Gaps
- No source gave Hytale's or Vintage Story's on-ground animation parameters, beyond VS's random-rotation flag.

## Q8. Material and texture: item palette/tint, texel density, per-item textures against an atlas

### Takeaway
Items should use fixed colours (no `MeshTag` palette tint: "a different look is a different item") and the same toon material type as characters. Texel density should be 32 px per block, i.e. 1 texel per 1/32-block voxel, identical to characters and block textures. Several engines set a density per asset class: Hytale uses 64 px per block for characters and attachments and 32 for props and blocks. For batching, all items should share one material: a single item atlas texture, or a texture array like the terrain.

### Cited Findings
- The skill sets fixed equipment colours: "equipment colors are fixed, because a different look is a different item", with shades computed by `shade(color, DARK)`, "never by eye" — `.agents/skills/voxel-character-art/SKILL.md`.
- The report recommends one toon material per part *texture*, never per player, with player tint via `MeshTag`. "The total number of materials equals the number of part textures, not the number of players" — `reports/Optimized modular voxel characters.md` lines 3 and 74.
- Block textures are 32×32 in a texture array (ADR 0022). The terrain material is `ExtendedMaterial<StandardMaterial, TerrainExtension>`, with `#[texture(100, dimension = "2d_array")]`, "One instance shared by every chunk, so draws batch" — `crates/game_client/src/terrain/material.rs`.
- Hytale's official Blockbench plugin: "the center grid in a new Hytale project represents one block in-game. This measures either 32 pixels for props and blocks or 64 pixels for characters and attachments". The validator message reads "Ensure that your pixel density is 64 for characters and 32 for props". The formats are "Hytale Character" (`block_size: 64`) and "Hytale Prop" (`block_size: 32`) — [about.md](https://cdn.jsdelivr.net/gh/JannisX11/blockbench-plugins@master/plugins/hytale_plugin/about.md), [hytale_plugin.js](https://github.com/JannisX11/blockbench-plugins/blob/master/plugins/hytale_plugin/hytale_plugin.js) (lines ~846–861, 2184).
- Bevy 0.16+ custom-shader materials stay CPU-driven unless `#[bindless]` — [Bevy 0.16 notes](https://bevy.org/news/bevy-0-16/). The terrain extension is deliberately not bindless — `crates/game_client/src/terrain/material.rs` comment.
- `bevy_mod_outline` is planned but commented out in the workspace (`# bevy_mod_outline = "0.14"`) — `Cargo.toml` line 63.

### Inferences
- **Texel density:** 32 px per block everywhere (character, blocks, items). One rule: 1 texel = 1 voxel = 1/32 block. Hytale gives characters twice the prop density, but this project already chose 1/32 for characters, which equals the block density, so no split is needed. The current tools are at 16 px per block if exported at scale 16 (Q1).
- **Material:** the same toon material type as the character parts, with no tint slot, so the palette row is 0 or neutral.
  - Per-item 64×64 textures give one material per item: a separate instancing bin per item type. Fine for dozens of item types on screen.
  - A packed item atlas, built at load like the block texture array, gives one material for all items: a single bin, and the icon bake becomes one draw. Build the atlas at load from per-item PNGs extracted from the `.glb`, rewriting UVs. This is a medium-size job: defer it until profiling shows many distinct item types on screen.
- **Block items:** do not author `.bbmodel` files. Build the held, dropped and icon mesh from the block's appearance (ADR 0022 faces or element boxes) with the same vertex layout as chunks, and render it with the **shared terrain material**. It then batches with nothing extra and stays faithful to the placed block (biome tint aside). Scale it by its display transform: 0.25–0.4.
- **Texture size:** with a 1/32 grid, a 0.8-block sword is 26 voxels long and box UV needs roughly 2 × (d + w) × h texels per cube. All six tools would fit 32×32 or 64×32 textures. Keep powers of two: the Blockbench exporter forces them (`forcePowerOfTwoTextures`).
- Glowing parts: a separate emissive texture per the skill. This is rare for items, so add it when the first glowing item arrives.

### Gaps
- No primary source measured instancing-bin counts for "N distinct items × M instances" in Bevy 0.20. The batching statements are from the 0.16 release notes plus the project report.

## Q9. Authoring checklist and automated checks

### Takeaway
Extend the existing `.glb` checker to items. Most rules can be machine-checked from the `.bbmodel` and `.glb`: unit and texel density, grip origin, bounding-box length per hold class, triangle budget, grid alignment, no inflate, NEAREST sampler, texture freshness and identity. The rest (silhouette at 10–20 m, colour structure, edge direction) is visual review.

### Cited Findings
- `check_glb.py` already checks:
  - embedded texture = source on opaque texels;
  - mesh names and parents;
  - NEAREST sampler (9728);
  - clips only in body;
  - triangle count = `.bbmodel`;
  - clip names and lengths;
  - `.glb` not older than `.bbmodel`.

  Its `ROOT` is hard-coded to `content/core/models/humanoid` — `tools/voxel_models/check_glb.py` lines 1–20.
- The skill's held-item rules:
  - origin at the grip centre;
  - handle 2–3 voxels thick, 1 voxel inset inside the fist;
  - same density, never scaled;
  - maximum length 0.6× character height for one hand, 1.0× for two hands, 1.3× for a polearm;
  - triangle budget ≈ 120;
  - no inflate, no element rotation;
  - channels ≤ 219.

  Source: `.agents/skills/voxel-character-art/SKILL.md`.
- The Blockbench export pitfall (empty 16×16 texture when exported too early) and the instruction never to run two export loops in parallel — same skill, step 7.
- Hytale's plugin validates the texture resolution against the UV size and enforces density — [hytale_plugin.js](https://github.com/JannisX11/blockbench-plugins/blob/master/plugins/hytale_plugin/hytale_plugin.js) line ~2184.

### Inferences
- **Artist checklist** (per item):
  1. Generic format (or Bedrock with box UV for simple tools), 1 voxel = 0.5 unit, one texel per voxel face. Or the documented alternative "1 unit = 1 voxel, export scale 32", but pick one project-wide.
  2. Upright: +Y toward the head, striking edge toward −Z, origin at the centre of the grip (where the fist closes), not the handle end. Optional empty group `grip_secondary` for two-handed items.
  3. All coordinates on the voxel grid. No inflate. Rotations only in multiples of 90°. Coplanar faces avoided by a 1-voxel inset, not by inflate.
  4. Handle 2–3 voxels thick. Length within the hold-class limit. ≤ 120 triangles; prefer 2×2 or larger clusters.
  5. Fixed colours, structured micro-detail, channels ≤ 219, shades from `shade()`. A single accent focal point.
  6. Export: gltf codec, Binary, embed textures, scale per the rule, animations off, armature off. Wait until the texture is decoded.
  7. Run the checker. Then look at the item in hand in game at 5, 10 and 20 m, in the `break` and `walk` clips, and in the icon atlas.
- **`check_items.py`**, or generalise `check_glb.py` with a `--items` root. On top of the existing checks it should verify:
  - texel density = 32 px per block: for each face, texel extent ÷ world extent in blocks;
  - all vertex coordinates on multiples of 1/32 block after export;
  - grip at origin: the origin lies inside the handle's cross-section bounding box;
  - long axis = +Y: largest bounding-box extent on Y;
  - length ≤ hold-class limit × 58 voxels;
  - triangles ≤ 120;
  - no `inflate` key and only 90° multiples in the `.bbmodel`;
  - texture power of two and NEAREST.
- A Rust test in `game_content`: every item RON's `model` path exists, the display transforms are finite and bounded, the hold class is known, and the `icon` override (if any) exists.

### Gaps
- No public "item lint" tool for Blockbench to glTF pipelines was found; the checker must be home-grown, as it already is.

## Q10. Recommended pipeline, client code needed, and staged plan

### Takeaway
Pipeline: `.bbmodel` (Generic, 1/32 grid, upright, grip at origin, edge toward −Z) → `.glb` → item RON in the pack, with `model`, `hold` class and optional partial `display` overrides (`hand`, `left_hand`, `back`, `ground`, `gui`) on top of per-class defaults. Block items reuse block appearance and the terrain material. Icons are baked at load into one atlas by a single orthographic render-to-texture pass. Dropped items are instanced meshes with client-side spin and bob. Five small stages.

### Cited Findings
- The parent and defaults pattern: Minecraft's `item/handheld` and `block/block` ([handheld.json](https://raw.githubusercontent.com/InventivetalentDev/minecraft-assets/1.21.4/assets/minecraft/models/item/handheld.json), [block.json](https://raw.githubusercontent.com/InventivetalentDev/minecraft-assets/1.21.4/assets/minecraft/models/block/block.json)); Vintage Story's `ItemDefaultTp`, `BlockDefaultGround`… ([ModelTransform.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Collectible/ModelTransform.cs)).
- Verified Bevy 0.20.1 building blocks: `RenderTarget` component, `Image::new_target_texture`, `RenderLayers`, `OrthographicProjection`, `TextureAtlasLayout::from_grid`, `ImageNode`, `ViewportNode`, `VisibilityRange`, `MeshTag`, `Gltf::named_nodes` and `GltfNode::transform` — source paths in Q2, Q5 and Q7.
- The project rule "Content as data, mod code on the server side" (INV 10) and the content crates `game_content` (validation, no Bevy, no I/O) — `AGENTS.md`.

### Inferences
- **Item RON sketch** (names illustrative, English, validated in `game_content`):
  `(model: "models/items/wooden_pickaxe.glb", hold: Tool, display: (hand: None, ground: None, gui: None), icon: None)`
  - `None` means "use the class default".
  - A partial override per field (`translation`, `rotation_deg`, `scale`) is merged onto the default, field by field.
  - Block items have no `model`: `form: Block(BlockRef)`.
- **Client code needed** (`game_client`, one plugin per file, in `src/item/`):
  - `item/assets.rs`: loads item glbs and builds `ItemVisual { mesh, material, aabb, grip_secondary }` per item id, sharing materials (cache by `Handle<Image>`, as in the character report). Block-item meshes come from the block mesher plus `TerrainMaterial`.
  - `item/held.rs`: diffs replicated equipment and spawns or despawns the child under `CharacterBones["item_r"]` (or `item_l` or `back_slot`) with the resolved display transform. It drops the `dead_code` expect on `CharacterBones`.
  - `item/dropped.rs`: spawns dropped stacks, spin and bob, `VisibilityRange`, copies by stack size.
  - `item/icons.rs`: atlas bake (one orthographic camera with `RenderTarget::Image`, a private `RenderLayers`, `ClearColorConfig::Custom(Color::NONE)`, deactivated after one frame), then `ItemIcons { atlas: Handle<Image>, layout: Handle<TextureAtlasLayout>, index: BTreeMap<ItemId, usize> }`. Tests: a headless App asserting the grid layout and index mapping; the GPU output is verified visually.
  - The animation graph gains a hold-class layer (one-hand, two-hand, polearm, block) for idle and `break`.
- **Staged plan:**
  1. *Convention fix (art plus docs).*
     - Decide the unit (recommended: the 0.5-unit voxel, like the character; or document export scale 32).
     - Re-author or re-export the 6 tools: upright, grip origin, edge toward −Z, shovel flipped, no inflate.
     - Update the skill's held-item section: upright plus data transforms replace the baked pose; this needs the user's approval since it changes a rule.
     - Extend the `.glb` checker to items.
  2. *Item definition data* in `game_content` (model path, hold class, partial display transforms, icon override), with validation tests. An ADR, because it adds a data format (as ADR 0021 and 0022 did for blocks).
  3. *Held items:* attach under `item_r`, `item_l` and `back_slot`, with a headless test that the child is parented to the anchor with the resolved transform. A dev-only hot-reload of the item RON stands in for Vintage Story's `.tfedit`.
  4. *Icons:* atlas bake plus `ImageNode` slots. Block items use the isometric default.
  5. *Dropped items:* render, spin and bob, LOD. The server drop entity, merge and despawn go through the `add-network-message` and `server-authority-review` skills.

  Deferred until needed:
  - extruded flat items (first ingot or food);
  - shared item atlas material (when profiling shows many bins);
  - vertex-shader spin and bob (when drop counts cost CPU);
  - IK for two-handed grips (when clips cannot place the hand);
  - a disk icon cache (when load time suffers).

### Gaps
- Equipment replication, the drop entity protocol and inventory UI layout are out of scope here and not researched.
- The toon material for characters and items (outline via `bevy_mod_outline` is not yet enabled) affects how icons look. Icon look-dev should wait for it or bake with the current material and re-bake later. Re-baking is free, since bakes happen at load.
