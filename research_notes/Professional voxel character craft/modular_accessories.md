# Modular character accessories and equipment for voxel / low-poly games

Scope: how shipped voxel/blocky games and their tooling build hair, headgear, clothing, armour, capes/wings/backpacks and held items as separate parts on a rigid-bone character. Target context: our character is ~58 voxels tall at 1/32 block, rigid bones (root, body, head, arm/forearm, leg/shin per side), attach points `item_r`/`item_l`, `head_slot`, `back_slot`, greyscale + palette-slot tinting.

Source quality note: the best primary sources found were the Veloren book (contributor guides), the Vintage Story official API JSON docs and wiki, the official Hytale Blockbench plugin page, the Bedrock Wiki / Mcblend docs, and the Minecraft Wiki. Hytale's own cosmetic schema (e.g. hair-under-hat rules) is **not** publicly documented in anything I could retrieve; the Hytale tinting details below come from community modding tools (Wardrobe mod, blockymodel-merger), which is second-hand. Items marked **(opinion)** are artist advice, not documented engine behaviour. Items marked **(inference)** are my own conclusions.

---

## 1. Fitting clothing and armour over the base body (layering, hiding body parts, clipping)

### Takeaway
Shipped games use two complementary mechanisms: (a) the part is a separate shape parented to the *same named bone* as the body part it covers, offset/grown slightly outward, and (b) the body declares or the part declares a list of body elements to **hide** while the part is worn (Vintage Story `DisableElements`, Hytale `HiddenCosmeticSlots`). No source documented a universal "inflate by N voxels" rule; offsets are tuned per item by eye with hot-reload.

### Cited Findings
- Vintage Story: a skin part has `DisableElements` (default none): "Disables listed shape elements in entity shape when this skin part is applied." Part `Type` defaults to `Shape` (a 3D shape merged into the entity shape via `ShapeTemplate`) vs `Texture` (overlaid on a main texture via `TextureTemplate`/`TextureTarget`). — [VS API docs: SkinnablePart](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.GameContent.SkinnablePart.html)
- Vintage Story's documented example lists `"disableElements": ["hair-covered", "showshoeR", "showshoeL", "hoodtight"]` — i.e. the base shape contains *named optional elements* (a "covered" hair variant, per-side shoe pieces, a tight-hood piece) that equipment switches off. The page does not explain the semantics; the naming implies variant geometry pre-authored in the body/hair shape. — [VS API docs: EntityBehaviorExtraSkinnable](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.GameContent.EntityBehaviorExtraSkinnable.html)
- Vintage Story wearables have a `disableElements` attribute, and clothing slots are: head, face, neck, emblem, upperbodyover, upperbody, shoulder, arm, hand, lowerbody, waist, foot (note the separate `upperbody` vs `upperbodyover` layer for shirt vs coat). — [VS wiki diff (lead, not final spec)](https://wiki.vintagestory.at/index.php/Special:MobileDiff/8313)
- Vintage Story armour/clothing is attached by **step parent**: each major cube of the wearable gets a "Stepparent element" set to a named body element (e.g. upper leg, lower leg), and detail cubes are children of those. "The element names ... correspond to the exact names on the player model used in the game"; "try not to mess with the naming of the major body parts"; "you may need to modify the position of each model to properly align it to the backdrop." Same method is stated to work for "custom clothing models or hairstyles". Recommended backdrop for authoring is `seraph-hairless.json` (cleanest). — [VS wiki: Modelling Basics](https://wiki.vintagestory.at/index.php/Modelling_Basics)
- Split armour into major cubes per bone segment ("the upper and lower leg"), and attach detail under them. — [VS wiki: Modelling Basics](https://wiki.vintagestory.at/index.php/Modelling_Basics)
- A real-world failure mode: a mod's leg armour referenced a step-parent element missing from the base shape (and the `stepParentName` was placed outside its `children` array), so the item did not render at all. — [VS mod page: Children of Rot](https://mods.vintagestory.at/show/mod/34822)
- Hytale (community Wardrobe mod over the built-in Model Attachment system): cosmetics attach "a Common `blockymodel` asset to your player using the built-in Model Attachment system"; a mod item in the same slot overrides the base cosmetic; a `HiddenCosmeticSlots` field hides conflicting slots; some slots (Faces, Eyes, Ears, Underwear, Body Characteristics) cannot be hidden. Appearances can be **"Armor-Aware" / "Cosmetic-Aware"** (change based on what else is worn). — [CurseForge: Wardrobe](https://curseforge.com/hytale/mods/wardrobe)
- Veloren: armour pieces are separate `.vox` models per slot positioned purely by a per-item `(x, y, z)` offset in a RON manifest ("Adjusting the Z value moves the armour up or down until it fits"); offsets are hot-reloaded so artists tune fit live. Chest armour "includes a neck so the head doesn't look detached when turned." — [Veloren book: Adding armour](https://book.veloren.net/contributors/guides/adding-armor/guide.html)
- Veloren armour slots: Head, Neck, Tabard, Shoulder, Chest, Hand, Lantern, Belt, Ring, Back, Legs, Feet; of these Shoulder, Chest, Hand, Lantern, Belt, Back, Legs, Feet need a `.vox` model (so in Veloren the chest/legs/feet models **replace** the body segment geometry rather than layering over it — the guide does not discuss hollowing). — [Veloren book: Adding armour](https://book.veloren.net/contributors/guides/adding-armor/guide.html)
- Minecraft/Blockbench practice for armour shells: duplicate the body cube and raise its inflate; it may look oversized in Blockbench but fits in game. Vanilla Java armour uses two layers at dilation 0.5 and 1.0 (forum statement, not official doc). A very small inflate (~0.01) has been reported as enough to clear z-fighting with the skin layer. — [Forge forum thread](https://forums.minecraftforge.net/topic/84282-1152-how-do-i-make-custom-armor-model/); [MCreator forum](https://mcreator.net/node/109002)
- Hytale Blockbench format: "The stretch tool and sliders can be used to adjust cube sizes without affecting UV" and "UVs must always match the dimensions of their face" — i.e. growing a shell is done by *stretch* that keeps texel size, not by free UV scaling. — [Blockbench Hytale plugin about](https://cdn.jsdelivr.net/gh/JannisX11/blockbench-plugins@master/plugins/hytale_plugin/about.md)

### Inferences
- **(inference)** For our rigid-bone voxel character, the robust pattern is: one part file per bone it covers, reusing the exact bone name (VS step-parent, Bedrock bone parenting and Veloren per-segment models all converge on this). A coat = `body` + `arm_l/arm_r` + `forearm_l/forearm_r` pieces, never one mesh spanning two bones, because rigid bones cannot deform a spanning mesh.
- **(inference)** Prefer **hide/replace** over **shell-over**: a part declares which body sub-elements it hides (VS `DisableElements`, Hytale `HiddenCosmeticSlots`). With voxels, a 1-voxel shell over a 1-voxel-stepped body adds 2 voxels per axis per layer; three layers (shirt, coat, armour) would visibly bloat limbs. Hiding the covered body voxels lets a garment sit at the body's own surface (+0 or +1 voxel), and solves z-fighting and poke-through at once.
- **(inference)** Author the body with *named optional sub-elements* designed to be switched off (e.g. `hair_full` vs `hair_covered`, `foot_l` bare vs under-boot, `torso_upper_skin`), as VS's `hair-covered`/`showshoeR` names suggest. Keep this list small and stable since parts reference it by name (VS's missing-step-parent bug shows name drift silently breaks parts).
- **(inference)** Joint clipping on rigid bones: put an overlap "collar" of 1 voxel at each joint on the parent-side piece (shoulder pad over upper arm top, belt/tabard over hip line, knee guard on shin top) — Veloren's chest-includes-neck rule is the same idea for the neck joint. Skirts/robes: split into a short rigid piece on `body` (hips) plus per-leg panels on `leg_l/leg_r`, or a separate tabard/front-flap bone; a single rigid skirt on `body` will be pierced by thighs at large walk-cycle angles.
- **(inference)** Separate layers as slots like VS (`upperbody` vs `upperbodyover`) so a coat can hide a shirt's sleeves rather than stack on them.

### Gaps
- No primary source found for Veloren body-voxel hollowing under armour (the guide is silent); the claim "Veloren hollows voxels" in the brief could not be verified.
- Exact Minecraft inflate values (0.25/0.5 skin outer layer, 0.5/1.0 armour) are only forum-sourced, not from Mojang docs.
- Hytale's official rules for what an attachment hides (e.g. hair under helmets) are not publicly documented in retrievable sources.

---

## 2. Hairstyle design in voxels (volume, silhouette, layering under headgear)

### Takeaway
Hairstyles are separate attachment models on the head bone (Hytale and VS explicitly treat them as attachments/skin parts). The documented way to handle hats is to have a **"covered"/compressed hair variant** switched in when headgear is worn (VS `hair-covered`), not to clip the full hairstyle through the hat. Concrete voxel hair-sculpting technique is poorly documented in primary sources.

### Cited Findings
- Hytale: "Attachments are anything from hairstyles to clothing items and weapons that can alter the design of a character"; attachments are authored at **64 px per block**, same as characters (props/blocks use 32). — [Blockbench Hytale plugin about](https://cdn.jsdelivr.net/gh/JannisX11/blockbench-plugins@master/plugins/hytale_plugin/about.md)
- Vintage Story: hairstyles are authored by the same step-parent method as clothing on the seraph backdrop; the base model exposes a `hair-covered` element that headgear can disable/swap via `disableElements`. — [VS wiki: Modelling Basics](https://wiki.vintagestory.at/index.php/Modelling_Basics); [VS API docs: ExtraSkinnable](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.GameContent.EntityBehaviorExtraSkinnable.html)
- Hytale player-facing guides state head accessories render above hair and that hats/helmets/headbands/goggles "are designed to work regardless of the haircut you picked" (secondary source, no technical detail). — [allthings.how: Hytale avatar customization](https://allthings.how/hytale-avatar-customization-explained-early-access/)
- A third-party Blender voxel-figure add-on implements helmets/hats where hair "tucks under automatically" (i.e. hair is suppressed/compressed under headgear by the system). — [Voxel Figure Creator docs](https://superhivemarket.com/products/voxel-figure-creator/docs)
- MagicaVoxel avatar tutorial: fit hair by erasing hair voxels or attaching them to the head shape **(opinion/tutorial)**. — [DEV: MagicaVoxel avatar](https://dev.to/mipodi/how-to-get-started-with-magicavoxel-and-make-your-own-avatar-135d)
- Symmetric heads: start with Mirror X and use an odd scene width so a centre column exists **(opinion)**. — [Sketchfab Art Spotlight: Space Cows](https://sketchfab.com/blogs/community/art-spotlight-space-cows-mooon-landing/)
- Silhouette matters more in voxels than in smooth 3D; design silhouette first **(opinion, low-authority source)**. — [skillselion voxel-art](https://skillselion.com/skills/omer-metin/skills-for-antigravity/voxel-art)

### Inferences
- **(inference)** Give every hairstyle up to three authored states: `full` (no headgear), `covered_half` (under caps/hoods/circlets: keep only the part below the hat brim and the back/sides) and `covered_full` (under full helmets: hidden, or only a ponytail/braid that exits the helmet). Each headgear part declares which state it forces. This mirrors VS `hair-covered` and avoids the most visible clipping in blocky games.
- **(inference)** Build hair volume as a 1–2 voxel shell around the head bounding box plus 2–4 large "clumps" (fringe, side locks, back mass, tail) that break the cube silhouette; at 1/32 scale single-voxel strands vanish at gameplay distance, so represent strands with greyscale value bands (darker in the grooves) rather than geometry.
- **(inference)** Constrain hair to a max envelope (e.g. ≤ 3 voxels beyond the head on sides/back, ≤ 2 on top) so every headgear can be authored once against a known envelope; long hair (ponytails, braids) should be a separate rigid sub-part on the head bone so it can survive a helmet.

### Gaps
- No primary source (Hytale/Veloren/VS official) describing voxel hair sculpting technique (strand count, layering of fringe vs mass) was found; guidance above is inferred.
- Veloren's helmet/hair interaction is not documented (Veloren head armour notably needs **no** `.vox` per the guide, so it may not render helmets as separate models in the version documented).

---

## 3. Hats/helmets, capes, wings, backpacks: attach points, pivots, size

### Takeaway
All surveyed systems attach such items to a named bone/locator and position them with a per-item translation (Veloren offsets, Bedrock bone parenting, VS step parents, Hytale model attachments). Secondary motion for capes/wings is not documented in the voxel-game sources found; it is handled as ordinary bone animation.

### Cited Findings
- Veloren: Back items (capes) and Lanterns are armour slots with their own `.vox` and manifest offset; offset axes are X = left(−)/right(+), Y = back(−)/forward(+), Z = down(−)/up(+); hot-reloadable. Example item: `kind: Back("NewCape")`. — [Veloren book: Adding armour](https://book.veloren.net/contributors/guides/adding-armor/guide.html)
- Veloren also defines an **inventory/item-image transform** separately from the worn offset: `Armor(Back("NewCape")): VoxTrans("voxel.armor.back.new_cape-0", (0.0, 0.0, 0.0), (-90.0, 180.0, 0.0), 1.0)` — translation, rotation (degrees), scale; guidance is to reuse the worn `.vox` and copy numbers from a similar item. — [Veloren book: Adding armour](https://book.veloren.net/contributors/guides/adding-armor/guide.html)
- Minecraft Java: item models have a `display` block with per-context transforms `thirdperson_righthand/lefthand`, `firstperson_righthand/lefthand`, `gui`, `head` (when worn on the head), `ground`, `fixed` (item frame); each has `rotation`, `translation` (clamped to ±80), `scale` (max 4); "translations are applied to the model before rotations"; a context that sets only some fields does not inherit the others. (Wiki flags item models as changed in 1.21.4.) — [Minecraft Wiki: Tutorial:Models](https://minecraft.wiki/w/Tutorial:Models)
- Hytale Blockbench: models "should not have more than 255 nodes"; attachments can be locked/hidden while editing the base character, and reloaded from disk. — [Blockbench Hytale plugin about](https://cdn.jsdelivr.net/gh/JannisX11/blockbench-plugins@master/plugins/hytale_plugin/about.md)

### Inferences
- **(inference)** Pivot rules for our sockets: `head_slot` pivot at the top-centre of the skull (so hats scale/offset from the crown), `back_slot` at the spine between the shoulder blades at the body's back surface. A cape's root cube's pivot should sit exactly at `back_slot` with the cape hanging in −Y-down, so a single rotation around X gives flutter; wings pivot at their own root on `back_slot` with left/right as mirrored sub-bones.
- **(inference)** Secondary motion on rigid bones: cape = 2–3 chained segments (`cape_upper`, `cape_lower`) rotated procedurally from body velocity; this keeps the voxel look (no deformation) and limits leg clipping since the lower segment can swing back while running.
- **(inference)** Size/readability caps (to be validated in-engine): helmets ≤ +3 voxels beyond the head silhouette per side, backpacks ≤ body width and not above the head top (third-person camera over-the-shoulder clipping), capes not below the knee (stops leg intersection in run cycles), wings folded within ~1.5× body width when idle. These are design proposals, not documented numbers.

### Gaps
- No primary voxel-game source on cape/wing physics or on camera-clipping size limits.

---

## 4. Weapons and tools: grip conventions, orientation, scale, held-item transforms

### Takeaway
Every system keys a held item to a hand bone and positions it with a per-item transform (Veloren per-weapon offset in a manifest, Minecraft `display.thirdperson_righthand`, Bedrock parenting to `rightItem`/`leftItem`). Veloren's one concrete modelling rule: the handle is **at most 3×3 voxels** in cross-section; models are trimmed to their bounding box, and the grip is aligned by the manifest offset rather than by the model origin.

### Cited Findings
- Veloren weapon rules: "The handelbar for the weapon has to be at the most, three voxels long and three voxels wide." Trim empty space ("No extra space can be shaved off without sacrificing voxels"); export as `.vox`; names like `long_2h_fine-0.vox` (underscores, dash + number, counting from 0). — [Veloren book: Adding weapons](https://book.veloren.net/contributors/guides/adding-weapons/guide.html)
- Veloren `biped_weapon_manifest.ron`: entries keyed either by a modular tuple (weapon kind, material ingot/log, hand count `One`/`Two`) or by a unique tool id; value = `vox_spec: (model_path, (x, y, z))` + `color: None | Some((r,g,b))`. **No orientation field** — orientation comes from the model's authored axis and the animation. Typical two-handed sword offsets ≈ (−1.5, −2.5…−5.5, −3…−6); bows have the largest Z offset (−8.5…−16.5) because the grip is mid-length; axes the largest Y (−7…−12) because the haft is long. Files carry `-1h`/`-2h` suffixes. — [Veloren repo: biped_weapon_manifest.ron](https://gitlab.com/veloren/veloren/-/raw/master/assets/voxygen/voxel/biped_weapon_manifest.ron)
- Veloren plugins add their own RON manifest which Veloren merges at load (e.g. paddle offset (−2.5, −4.0, −4.0)). — [Veloren book: items in plugins](https://book.veloren.net/contributors/modders/items-in-plugins.html)
- Bedrock: held item models (attachables) copy the player skeleton bones and parent the item's cubes to `rightItem`; root bone binding `q.item_slot_to_bone_name(context.item_slot)` maps main hand → `rightitem`, off hand → `leftitem`. — [Bedrock Wiki: Attachables](https://wiki.bedrock.dev/items/attachables); Mcblend: "the final position of the origin of the armature should be 1.5m below the rightItem bone" (tool-specific convention). — [Mcblend: attachables](https://mcblend.readthedocs.io/en/latest/modeling/attachable_item_models/)
- Minecraft Java handheld example (torch): `thirdperson_righthand` rotation [−90, 0, 0], translation [0, 1, −3], scale 0.55 — i.e. items are authored upright in item space and rotated into the hand by the display transform. — [Minecraft Wiki: Tutorial:Models](https://minecraft.wiki/w/Tutorial:Models)
- Hytale attachments (incl. weapons) share the 64 px/block character density. — [Blockbench Hytale plugin about](https://cdn.jsdelivr.net/gh/JannisX11/blockbench-plugins@master/plugins/hytale_plugin/about.md)

### Inferences
- **(inference)** Adopt one convention and enforce it by validation instead of per-item offsets: model origin = centre of the grip where the fist closes; blade/head along +Y (up) when the arm hangs; cutting edge toward +Z (forward). Then `item_r`/`item_l` need no per-item translation, and a per-item override exists only for odd tools (bows, shields). This avoids Veloren's dozens of hand-tuned offsets.
- **(inference)** Grip cross-section ≤ 3×3 voxels at our scale is a reasonable cap borrowed from Veloren (character fist ≈ 3–4 voxels at 1/32 for a ~58-voxel character); weapons must use the **same voxel size** as the character (Hytale: attachments = character density) — never scale a model to fit, since mixed voxel sizes are the most visible style break.
- **(inference)** Keep separate transforms per context (held right, held left, worn on back/belt when sheathed, inventory icon, dropped on ground) as Minecraft `display` and Veloren `VoxTrans` do; the left hand should mirror rather than reuse right-hand data.
- **(inference)** Length budgets (proposal): one-handed ≤ ~0.6× character height, two-handed ≤ ~1.0×, polearms ≤ ~1.3×; `-1h`/`-2h` variants like Veloren.

### Gaps
- No source states Veloren's model-space axis convention for blades; orientation is implied by animation code not inspected.
- Vintage Story `tpHandTransform` details were not retrieved in this pass.

---

## 5. Colour/tint design for modular parts

### Takeaway
Both Veloren and Hytale author **greyscale** parts and apply colour at runtime: Veloren multiplies grey voxels by a single manifest RGB; Hytale maps a greyscale texture through named **gradient sets** (hand-made palettes), giving multi-tone shading per colour choice. Fixed-colour areas (metal, leather, gems) are simply non-grey.

### Cited Findings
- Veloren: "Use grayscale colours in the model, and the code applies the final colours"; manifest `color: Some((R,G,B))` recolours grey parts, `color: None` leaves them; e.g. `"Brown": (vox_spec: ("armor.chest.grayscale", (-7.0, -3.5, 2.0)), color: Some((90, 49, 43)))` — one greyscale model yields many colour variants. Skin uses palette **slot positions** (1st = light tone, 5th = dark tone): "the position matters more than the colour." — [Veloren book: Adding armour](https://book.veloren.net/contributors/guides/adding-armor/guide.html)
- Hytale: "the player texture is grey because it is dynamically tinted in-game" (developer-guide claim, via search summary). — [Blockbench Hytale plugin about](https://cdn.jsdelivr.net/gh/JannisX11/blockbench-plugins@master/plugins/hytale_plugin/about.md)
- Hytale (community Wardrobe mod): cosmetics can use "a grayscale texture with gradient sets ... built-in sets of colors provided by the game to provide handcrafted color palettes" (e.g. `Colored_Cotton`); the texture goes in `GrayscaleTexture`; every colour of the set becomes a selectable variant. "Variants" = texture/colour choices on one model; "Options" = alternative models; variant colour lists can depend on the chosen option. — [CurseForge: Wardrobe](https://curseforge.com/hytale/mods/wardrobe)
- Hytale community exporter `blockymodel-merger` reads `TintGradients/` and `GradientSets.json` to tint greyscale textures; `-no-tint` outputs raw greyscale. — [pkg.go.dev: blockymodel-merger](https://pkg.go.dev/github.com/hytale-tools/blockymodel-merger)
- Veloren voxel palette also carries per-colour block properties in MagicaVoxel, which is why MagicaVoxel is strongly recommended. — [Veloren book: voxel models](https://book.veloren.net/contributors/artists/voxel-models.html)

### Inferences
- **(inference)** Gradient-map tinting (Hytale) beats flat multiply (Veloren) for a toon style: a grey value indexes into a 3–5-stop ramp per palette entry, so shadows can hue-shift instead of just darkening. For our "greyscale + slot" scheme: encode **which slot** in one channel/palette range (e.g. primary cloth, secondary cloth, trim, hair) and **value** in grey; fixed materials (steel, gold, leather, wood, gems) use reserved non-tintable palette indices.
- **(inference)** Rule of thumb for tintable areas: large cloth/dye surfaces and hair = tintable; metal plates, buckles, straps, soles, weapon hafts, eyes = fixed. Limit any part to ≤ 2 player-tintable slots + fixed materials, so combinations stay readable.
- **(inference)** Restrict grey values to a small set (e.g. 4–5 levels) per slot so every gradient renders consistently across parts made by different authors.

### Gaps
- Exact Hytale `GradientSets.json` format and the number of stops per gradient not retrieved (linked GitHub not fetched).
- Veloren's runtime code for which palette entries are treated as tintable not inspected.

---

## 6. Naming, organisation, and quality rules for large part libraries

### Takeaway
Veloren uses `<category>/<slot>/<name>-<n>.vox` with manifests mapping style names to models; Hytale/Wardrobe separates definitions (server JSON) from common assets (models/textures/animations) and distinguishes colour variants from model options; VS distinguishes slots by layer. Quality rules that are actually documented: fixed density per asset class, trimmed bounding boxes, stable bone names, node limits.

### Cited Findings
- Veloren: models at `assets/voxygen/voxel/armor/<type>/<name>.vox`; words separated by `_`, variants numbered from 0 with a single dash (`leather_vest-0.vox`); names end with a number unless no alternatives will exist; manifest per slot maps a style key to `vox_spec` + colour; item definitions separately in `assets/common/items/armor/<type>` reference the manifest style name; invalid entries render as a pink "?" box. — [Veloren book: Adding armour](https://book.veloren.net/contributors/guides/adding-armor/guide.html)
- Veloren weapons: modular keys = (kind, material, hand count) — one geometry per kind+material, combined procedurally. — [Veloren repo: biped_weapon_manifest.ron](https://gitlab.com/veloren/veloren/-/raw/master/assets/voxygen/voxel/biped_weapon_manifest.ron)
- Veloren scale: one terrain block = 11³ small voxels; a character ≈ 22 voxels tall × 10 wide (1×2 blocks); "Objects ... can be arbitrarily scaled" (but scale should be kept consistent). — [Veloren book: voxel models](https://book.veloren.net/contributors/artists/voxel-models.html)
- Hytale: fixed densities (32 px/block props, 64 px/block characters + attachments); UVs locked to face size for texel consistency; ≤ 255 nodes per model. — [Blockbench Hytale plugin about](https://cdn.jsdelivr.net/gh/JannisX11/blockbench-plugins@master/plugins/hytale_plugin/about.md)
- Hytale/Wardrobe: definitions at `<pack>/Server/Wardrobe/Cosmetics/<id>.json` (subfolders allowed), assets under `<pack>/Common/<type>/`; custom slots and categories can be added by packs; live reload. — [CurseForge: Wardrobe](https://curseforge.com/hytale/mods/wardrobe)
- Vintage Story: skin-part codes are translated with `skinpart-` prefix; parts grouped by code with variants. — [VS API docs: SkinnablePart](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.GameContent.SkinnablePart.html)

### Inferences
- **(inference)** Proposed id scheme for our pack system: `<pack>:<category>/<slot>/<style>_<variant>` (e.g. `core:clothing/torso_over/coat_long_0`), one file per part, with a manifest per part listing: bones covered, socket (if any), hidden body elements, forced hair state, tint slots used, layer (under/over/armour), and 1h/2h for weapons.
- **(inference)** Automatable quality checks (good fit for an AI agent + CI): voxel size equals character voxel size; bounding box trimmed; every group name exists in the skeleton; grey values only from the allowed set; non-grey colours only from the fixed-material palette; weapon grip at origin and ≤ 3×3; envelope limits per slot; part count / node count under a cap.

### Gaps
- No source on LOD for voxel character parts; none of the surveyed games documents LOD variants for attachments.
- No 80.lv/ArtStation article found specifically on modular voxel equipment pipelines in this pass.
