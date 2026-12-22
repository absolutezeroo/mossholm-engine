# Paint cuboids at sixty-four pixels per block

Of the three readings of "low poly pixel 3D" the owner asked about, only the Hytale/Blockbench one fits Mossholm. That reading is textured cuboids and planes, hand-painted pixel textures and one fixed texel density. It is the only one designed for a free first- and third-person camera. It is the look the owner already admires. It is also the most moddable, because every part is a box with a picture on it. The t3ssel8r look is a rendering pipeline, not a way of modeling, and its stability depends on an orthographic camera: two commercial pixelation tools and a March 2026 arXiv paper agree that pixel creep cannot be removed in perspective. At most it becomes an optional "pixel size" filter. PS1-style free meshes work with any camera, but they cost skinning, edge loops and pixel-aligned UV unwrapping, and their crunchy, muted look fights the soft, clean painting the owner asked for. The recommendation changes one structural rule of the current voxel pipeline: **geometry and texture stop being locked at one texel per 1/32 voxel**. Characters keep the 11-bone rigid skeleton, the regions, `hides` and anchors. They are now built from about 30 to 80 boxes on a 1/64-block texel grid and painted at Hytale's 64 px per block, with soft occlusion and form gradients but no directional light. Most of the added modularity comes from data, not geometry:
- slots defined by packs;
- a body-region bitmask;
- coverage variants for every slot, not just hair;
- wardrobe rules;
- 2 or 3 body silhouettes;
- a layered face;
- tinting through grey textures and hue-shifted gradient ramps, replacing the six multiplicative key shades.

No public tool generates modular, tintable cuboid characters that follow the project's conventions. The gains come from verification: a UV and texel lint, glTF-Validator and contact sheets rendered by Bevy. Retro Diffusion's low-poly 3D MCP is the only generator worth one paid trial. The biggest risk is aesthetic, not technical. The project's own history records a 22-box figure rejected as "too simple" and a painted version rejected for fighting the toon shader. A side-by-side prototype of one head and torso must therefore come before any catalogue is converted.

Background: this report builds on `reports/Professional voxel character craft.md` (craft, rig, animation and export rules) and `reports/Optimized modular voxel characters.md` (`MeshTag` palette tinting, rigid parts per bone, batching in Bevy 0.20). The rules from those reports that still hold are not repeated. The table in the second section lists what changes.

## Only the cuboid reading survives a free perspective camera

The three candidates are not three variations of one idea. Each puts the "pixel" somewhere else.

**Hytale-style cuboids** put the pixels in the texture. Hytale's art director defines the style as "a modern, stylized voxel game, with retro pixel-art textures". Models use only boxes and two-sided quads. Characters, cosmetics, tools and weapons are textured at **64 px per block**, props and blocks at 32. UV size is locked to face size, and per-axis stretch stays **between 0.7x and 1.3x**, beyond which "pixels visibly stretch" ([Hytale, T. Frick, 2025-12-22](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale)). Faces get special care because they are "seen up close, especially in first person", which shows the style was built for the same camera Mossholm uses ([Hytale](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale)). The official Blockbench plugin enforces the rules in the tool: a model has at most **255 nodes**, "UVs must match their face dimensions", and a built-in player model and first-person view serve as checks ([Hytale Blockbench plugin, JannisX11](https://cdn.jsdelivr.net/gh/JannisX11/blockbench-plugins@master/plugins/hytale_plugin/about.md)).

**The t3ssel8r reading** puts the pixels in the framebuffer. The scene renders at low resolution, gets flat toon bands and 1-pixel depth and normal outlines, then the camera snaps to a texel-sized grid and the upscaled image shifts back by the snap error ([David Holland, 2024, updated 2025](https://davidholland.netlify.app/articles/3d-pixel-art-rendering)). The method only holds still with an orthographic camera. UPixelator says that "only the orthographic camera has the benefit of pixel creep reduction" ([UPixelator docs](https://github.com/Radivarig/UPixelator_Documentation)). ProPixelizer says creep "can only ever be solved for orthographic projections", and Ebert's texel-splatting paper repeats that verdict ([Ebert, arXiv:2603.14587, March 2026](https://arxiv.org/html/2603.14587v1)). Texel splatting does stabilize perspective, at under 4 ms on an RTX 4090. Its limits are disocclusion, a shimmering eye probe, and animated geometry, which it lists as future work ([Ebert](https://arxiv.org/html/2603.14587v1)). The only game that claims stable first-person 3D pixel art, Project Shadowglass, has not published its technique and calls the style "somewhat uncharted territory" ([80.lv, 2026-05-19](https://80.lv/articles/interview-how-project-shadowglass-creates-its-impossible-fully-3d-pixel-art-look)). The first-person games that look pixelated accept the shimmer. Lethal Company reportedly renders into an 860x520 texture and then applies a posterize and outline filter (per mod pages, a secondary source) ([Thunderstore HDRender](https://thunderstore.io/c/lethal-company/p/lukecripwalker/HDRender/)). A Short Hike added a "Pixel Size" option that players can turn off, because some found the look "less endearing" ([PlayStation Blog, 2021](https://blog.playstation.com/2021/08/05/crafting-a-tiny-open-world-a-look-behind-the-scenes-at-the-creation-of-a-short-hike/)).

**The PS1 reading** puts the pixels in small textures on a free-form, usually skinned mesh. Main characters of that era had "roughly a few hundred to about 1,000 triangles", per a vendor blog ([3D AI Studio, 2026-10-29](https://www.3daistudio.com/blog/ps1-graphics-how-to-make-ps1-style-3d-models)). A press figure gives FF7's Cloud **about 900 polygons** ([GamesRadar](https://www.gamesradar.com/final-fantasy-7-remake-devs-put-special-effort-into-creating-clouds-hair-half-of-the-characters-total-polygon-count-in-fact)). The textures were 4- or 8-bit palettized pages of at most 256x256 ([PSX GPU gist](https://gist.github.com/jbreckmckye/8a900ed1cfea0654f2e0a13aaa0da95a)). The craft rules are joint topology (three edge loops per bend, no pole on a deformation line) and pixel-aligned UV islands ([Blender topology wiki](https://michael-vl.github.io/learning-wiki/blender/topology/); [Pixel Unwrapper](https://github.com/noio/Pixel-Unwrapper)). The look is traditionally "muted, slightly dirty", and "clean saturated colours look more like modern low poly" ([3D AI Studio](https://www.3daistudio.com/blog/ps1-graphics-how-to-make-ps1-style-3d-models)).

The table compares the three against Mossholm's constraints. **[S]** marks a sourced fact (the source is cited in this section or the next ones). **[I]** marks an inference or a calculation.

| Criterion | (1) Hytale/Blockbench cuboids + painted pixel textures | (2) Low poly rendered as pixel art (t3ssel8r) | (3) PS1-style free low poly + small pixel textures |
|---|---|---|---|
| Free first/third-person perspective camera | **Designed for it** [S]: faces detailed for first-person close-ups, first-person preview built into the plugin | **Poor** [S]: creep-free only with an orthographic camera; perspective stabilization is research or private | **Good** [S/I]: any camera; affine wobble and vertex jitter are optional effects to skip |
| Owner's taste (Hytale's soft, clean painting) | **Exact match** [S]: the official rules call for soft brushes, tinted shadows, no noise and no pure black or white | **Weak** [I]: hard-edged pixels, 1-px dark outlines and posterization go against "no dark lines" | **Weak** [S/I]: "muted, slightly dirty" palette and crunchy textures read as horror or nostalgia |
| Modularity and moddability | **Highest** [S/I]: "Flexible" pillar (primitives players can edit), cosmetics as attachments, packs add slots as files (Clothier) | **Neutral** [I]: a render filter, not an asset model; characters must be simplified until faces disappear | **Medium** [S/I]: a skinned shared-skeleton kit works (KayKit, Quaternius, Synty), but modders need topology and weight painting |
| Production cost for a solo dev + Claude | **Medium** [I]: the Python `.bbmodel` generator already exists; painting 64 px textures well is the hard part | **Low for a filter, a research project for the real thing** [I] | **High** [I]: edge loops, skinning, pixel-aligned UV unwrap; Blender tooling is alpha or GPL with telemetry |
| Tooling | Blockbench + `blockbench` MCP + Python generator + `check_glb.py`, all already in place [S/P] | Bevy 0.20.1 `pixel_grid_snap` example, `bevy_smooth_pixel_camera` 0.6 (2D-oriented) [S] | Blender + mcp-for-blender, Pixel Unwrapper (alpha), Crocotile 3D ($29.99) [S] |
| Performance | **Lower than today** [I]: 60 boxes ≈ 720 triangles, versus 964 for the current default outfit; 4x more texels per unit of area | Fragment cost ÷16 at 480x270 versus 1080p; vertex and draw cost unchanged [S/I] | Same triangle band as today (500 to 1,500) [S/I]; skinning is batched on storage-buffer platforms [S] |
| Fit with a voxel world of 32 px blocks | **Good** [S]: Hytale itself pairs 64 px characters with 32 px blocks | **Poor** [I]: pushes blocks back toward 8 to 16 px or flat colors | **Medium** [I]: free-form organic meshes clash with a world of boxes |

The verdict follows from the first row. A survival sandbox for 100 to 1,000 players needs a free camera, and only (1) and (3) keep a stable image there. Between them, (1) wins on the owner's taste, on moddability and on cost. It also keeps continuity with the current pipeline, which already writes boxes and textures to `.bbmodel` files. Rejecting (2) as the base direction is not rejecting it outright. A low-resolution render with nearest upscaling, the existing depth/normal outline post-process and a high-resolution UI layer is cheap to try as an optional client setting judged on screenshots at 4, 10 and 30 blocks. But that is A Short Hike's filter, not t3ssel8r's style (inference from the pixel-rendering note). Style (3) contributes ideas, not a pipeline. Painted faces with texture swaps, mitten hands where fingers are never seen ([Creative Bloq](https://www.creativebloq.com/how-create-character-models-games-18-top-tips-9113050)) and KayKit's single gradient atlas ([KayKit Adventurers](https://kaylousberg.itch.io/kaykit-adventurers)) all transfer to cuboids.

One counter-argument deserves an answer: the current voxel characters are already "low poly pixel". In a sense they are, since one texel per voxel face is pixel art in 3D. But that lock means every visible detail is a geometry step. The skill's own budget table shows `hair/messy` alone took 36% of the 1,000-triangle budget (from the craft report). Hytale's approach separates the two: geometry carries only the silhouette and paint carries everything inside it. That is the "more modular" lever the owner is after. Cheaper parts allow more parts, more variants and more coverage states within the same budget.

## Unlocking texels from voxels changes eight current rules

Most of the craft report still applies: bone names as an API contract, pivots at joint centers, in-place clips, hide-and-replace, the grip convention, client-side springs and the glTF export traps. So does the runtime architecture of the optimization report: a shared toon material, the `MeshTag` row, rigid parts as children of bones, and skinning only after measurement. Eight rules change.

| Current rule (skill `voxel-character-art`) | New rule | Why |
|---|---|---|
| 1 voxel = 1/32 block = 0.5 BB unit, one texel per voxel face | 1 texel = **1/64 block = 0.25 BB unit** (64 px/block); main masses stay on the 1/32 grid (even texel counts) | Hytale's official character density [S]; keeps current proportions |
| The silhouette is sculpted in voxels; greedy mesh per region | Silhouette from **30 to 80 boxes and quads**; interior detail is painted | "Add geometry only where it improves the silhouette" [S] |
| Uniform density: "a bigger head, not a mixel" (craft report) | Characters at 64, blocks at 32, **by class of object**, never mixed within a model | Hytale's split by object class [S]; the craft report's argument applied within a class |
| Six multiplicative shades per tint slot (`DEEP` to `LIGHT`), exact key colors | **Grey tintable texels plus a channel mask, mapped through hue-shifted gradient ramps** | Soft painting needs 10 or more close values per material; key colors cap it at 6 [I]; Hytale tints gradients over grey [S, 2020 post marked outdated] |
| "No painted directional light, but ambient occlusion" | Unchanged in spirit; adds **one large soft form gradient** (top lighter, bottom darker) and tinted contact shadows | Hytale paints AO and volume [S]; the toon shader still owns the light direction [P] |
| Hair states `full` / `covered_half` / `covered_full` | **Coverage variants for any slot** (tucked trousers, sleeves under gloves, collar under coat) | Clothier's "switch to a different model when covered" [S] |
| Fixed list of 6 tint slots in `humanoid.ron` | **Slots, categories and tint channels as pack data** | Hytale packs add slots and categories as files (Clothier) [S]; invariant 10 [P] |
| Face = one `face/*` part | **Layered face**: eyes, brows, mouth, markings as separate swappable layers; blink and expressions by visibility or UV offset | Hytale exposes separate eye, brow, mouth and face slots [S]; the plugin animates visibility and UV offset [S] |

The triangle budget and the "isolated voxel costs ten triangles" rule become irrelevant, because a box costs 12 triangles no matter how much detail is painted on it. Shimmer moves closer to the camera, though: at 64 px per block, a texel drops below one screen pixel beyond about 12 blocks at 1080p, versus about 24 blocks today (calculation in the next section). Mipmaps become a requirement where the current skill could skip them.

## How to build a 64 px cuboid character

Everything here is a rule for the generator (`tools/voxel_models/`) and the skill. Each rule is marked as sourced [S], an inference to validate [I], or derived from the project's files [P].

### Texel density, grid and the distance budget

Blockbench uses 16 units per block, so 64 px per block is **4 texels per Blockbench unit**. A face's UV rectangle, in texture pixels, is exactly its size in units × 4 [I, from Hytale's "UVs must match their face dimensions", [plugin](https://cdn.jsdelivr.net/gh/JannisX11/blockbench-plugins@master/plugins/hytale_plugin/about.md)]. Box faces land on multiples of 0.25 unit. Major masses (torso, limbs, head) stay on multiples of 0.5 so that the approved proportions carry over unchanged: **116 texels tall** (58 old voxels), a **24-texel head**, about 4.8 heads [P/I]. Pivots and anchors land on multiples of 0.125, that is a texel edge or center [I]. Textures are multiples of 32 px on each side, and non-square is allowed ([Hytale](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale)). UVs are per face, never box UV. Box UV "cannot preserve the mapping" under rotation and breaks when the texture size changes, and inflate keeps UVs while growing the box, which creates mixels ([Blockbench wiki, Overview & Tips](https://www.blockbench.net/wiki/guides/blockbench-overview-tips)). So the rule stays: no inflate. A clothing layer sits a whole number of texels proud of the body, 1 or 2 texels per layer [I]. Stretch is only for animation (squash on landing) and for discrete body-type bone scales, always within 0.7x to 1.3x ([Hytale](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale)).

The distance budget is a calculation, not a citation. It assumes a 70° vertical FOV: a block covers about H / (1.4·d) pixels at distance d for a framebuffer H pixels tall. At 1080p, that is 154 px per block at 5 blocks (2.4 px per character texel), 77 at 10 blocks (1.2 px), 39 at 20 (0.6 px) and 26 at 30 (0.4 px). Character texels therefore go sub-pixel beyond about **12 blocks**, versus about 24 with the current 1/32 voxels. Two consequences follow [I]. First, the albedo needs mipmaps, which Bevy 0.20 can generate through its automatic mip generation or `CompressedImageSaver` ([Bevy 0.20](https://bevy.org/news/bevy-0-20/); details in the optimization report). Second, anything that must read at 10 blocks (hair color, shirt and trousers, held tool) is a large color field, not a texel-scale motif, which matches TF2's rule of large value shapes and visual rest ([Valve, GDC 2008](https://cdn.fastly.steamstatic.com/apps/valve/2008/GDC2008_StylizationWithAPurpose_TF2.pdf)).

### Geometry: silhouette from boxes, nothing below a texel

The order is Valve's: "silhouette, interior shapes, model sheet, 3D model, skin", solving "design problems using silhouette only" in a three-quarter pose ([Valve, GDC 2008](https://cdn.fastly.steamstatic.com/apps/valve/2008/GDC2008_StylizationWithAPurpose_TF2.pdf)). The rules:
- Only boxes and quads. No spheres, pyramids or edge loops, and no staircase of boxes faking a curve; a rotated element "needs to be justified" ([Blockbench Minecraft Style Guide](https://www.blockbench.net/wiki/guides/minecraft-style-guide/)).
- Nothing smaller than one texel, and no detail that does not fit the grid: "either the entire texture needs to be reevaluated or the detail is not necessary" ([Blockbench style guide](https://www.blockbench.net/wiki/guides/minecraft-style-guide/)).
- Quads for hair locks, cape ends, ear tips and fringes are double-sided ([Hytale Modding Handbook, community data](https://inkthorne.github.io/hytale-modding-handbook/blockymodel-format.html)).
- The generator removes faces hidden inside overlaps. This saves fill rate and prevents Z-fighting [I].

A box exports as 24 vertices and 12 triangles, because glTF "vertices are no longer shared between different faces" ([Blockbench export formats](https://www.blockbench.net/wiki/guides/export-formats)). A 60-box dressed character is therefore about 720 triangles before culling, under the 964 of the current default outfit [I/P]. A practical budget is 20 to 30 boxes for the bare body and 40 to 80 for a full outfit with hair, headwear and a held item. That stays far inside Hytale's 255-node cap [I].

Two of the project's lessons constrain the box count from below. The 22-box figure on a 1/16 grid was rejected as "too simple" (skill `voxel-character-art`, mistakes table). The cuboid answer is not fewer boxes: it is boxes where the silhouette needs them, so the nose, ears, fists, shoe toes, hair masses, collar and belt each get their own box, plus paint at four times the old resolution for everything inside [I]. The gaps also stay: at least 2 texels (one old voxel) between arm and torso and between the boots at rest [P].

Proportions stay in the "stylized adult" band. Hytale's own rule is "small, bulky, and cartoony" ([Hytale](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale)). Three heads or fewer reads young, 5 to 6 reads adult ([O'Reilly, Cartooning: Character Design](https://www.oreilly.com/library/view/cartooning-character-design/9781560109679/xhtml/ch09.html)), so the current 4.8 is right. Hands and feet can be slightly oversized so grips and gestures read [I]. With no armor on the base player, the silhouette comes from hair, headwear, held tool and back items, so those slots deserve the most design effort [I, from Riot's "defining primary characteristic", [Riot 2021](https://www.leagueoflegends.com/en-gb/news/dev/clarity-in-league/)].

### Painting: an illustration under a toon shader

Hytale's rule is to "treat each texture as an illustration": bake shadows, AO and highlights; avoid noise, heavy grain and perfectly flat surfaces; never use pure white or black; and add color to shadows ("a hint of purple"). It also names the brushes: a pencil with opacity for detail and a soft round brush with opacity pressure for volume ([Hytale](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale)). In shipped Hytale assets, about **37,000 of 47,000 shapes use the `flat` shading mode** ([Hytale Modding Handbook, community data](https://inkthorne.github.io/hytale-modding-handbook/blockymodel-format.html)). That suggests most of Hytale's lighting is painted, with engine lighting deliberately weakened [I].

Mossholm cannot copy that wholesale. The project already rejected a "painted version" whose gradients and highlights fought the shader's bands (skill mistakes table). The reconciliation is to split the light into what the paint may carry and what the shader owns [I]. The paint carries:
- ambient occlusion at contacts: under the chin, armpits, under the belt and collar, inner thighs, and the inner faces of overlapping parts;
- one large, low-amplitude form gradient per part, with tops and fronts lighter and bottoms and backs darker. Blockbench's guide requires exactly this for entities ([Blockbench style guide](https://www.blockbench.net/wiki/guides/minecraft-style-guide/));
- material cues: seams, weave, leather edges, hair strands.

The shader owns the light direction, the bands, the tinted shadow and the rim. The test is to place the painted part under the real toon shader next to a Hytale reference screenshot before showing it. If the bands double the painted volume, the open option is a Hytale-style flat or low-contrast mode for character materials. That option is untested, so it is listed in the gaps.

The ramp rules come from Slynyrd: start from the midtone, hue-shift each step by up to **20°** ("20 is about as high as I go"), warm toward the light and cool toward the shadow, saturation peaking in the midtones and never at 0 or 100, and never combine high saturation with high brightness ([Slynyrd, Pixelblog 1](https://www.slynyrd.com/blog/2018/1/10/pixelblog-1-color-palettes)). Blockbench's guide bans:
- banding, which "reveals the pixel grid";
- pillow and pancake shading;
- inconsistent dithering;
- noise, which "adds no information" ([Blockbench style guide](https://www.blockbench.net/wiki/guides/minecraft-style-guide/)).

The owner's approved textures add the project-specific bar: narrow value ranges per material, small steps between neighboring texels, low-frequency variation instead of per-texel noise, and no dark creases or outlines (project history, grass and plant textures). The TF2 conventions fit that taste exactly: "shadows go to cool, not black", "extreme lights and darks are reserved for edge lines and highlights", and silhouettes emphasized "with rim highlights rather than dark outlines" ([Valve, GDC 2008](https://cdn.fastly.steamstatic.com/apps/valve/2008/GDC2008_StylizationWithAPurpose_TF2.pdf)). So selective edges, if any, are one shade darker and colored, never black lines (selective outlines: [Lospec](https://lospec.com/articles/pixel-art-outlines-part-2-using-color)).

For the base outfit, the design note proposes a material vocabulary [I]:
- a light, low-saturation linen shirt with large soft folds and one seam or collar line;
- mid-value wool trousers with a sparse 1 to 2 texel pattern;
- leather belt and shoes as the darkest values on the body (not black), with a 1-texel highlight on top edges and the buckle as the one specular accent.

This reproduces TF2's gradient "from dark feet to light chest" with the "highest contrast at chest level, where weapon is held" ([Valve, GDC 2008](https://cdn.fastly.steamstatic.com/apps/valve/2008/GDC2008_StylizationWithAPurpose_TF2.pdf)).

The face gets the most care. On a 24-texel head, a workable layout is [I]:
- eyes of 3x3 to 3x4 texels with one highlight texel and the pupil toward the inside;
- brows of 1 to 2 texels in the hair channel;
- a 1-texel mouth line, absent at rest so it can appear for emotions;
- soft cheek color;
- no outline around the face.

Hytale gives characters their density precisely so that skin, tattoos and "eye and mouth motion" are possible ([Hytale](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale)). In first person the player never sees their own face, but other players see it at 2 to 10 m, and so do the creator and the inventory preview [I].

### Rig and joints: the same skeleton, smoother joints

The 11 bones, `hair_tail` and the 4 anchors stay as they are. Their names remain an API contract [P]. A pivot "should not be placed randomly", and parenting goes from proximal to distal ([Blockbench Overview & Tips](https://www.blockbench.net/wiki/guides/blockbench-overview-tips)). Rotations go on groups, never on cubes. Elbows and knees split into upper and lower boxes: the lower box runs 2 texels into the upper one, or the parent gets a slightly wider cap box, with the pivot at the overlap center, so the outer notch stays hidden up to about 90° [I]. Community projects use the same joint-block fix for exactly this wedge gap ([BlocksBeyondTheStars #3885](https://github.com/marceld23/BlocksBeyondTheStars/issues/3885)). An inset crease box in the darker ramp color can sell the joint [I].

Animation follows the craft report, with three additions taken from what Hytale's format can express:
- Scale keys (shape stretch) for squash on landing and impacts, within 0.7x to 1.3x [S/I].
- Visibility keys and UV-offset keys for blinks and mouth shapes ([plugin](https://cdn.jsdelivr.net/gh/JannisX11/blockbench-plugins@master/plugins/hytale_plugin/about.md)).
- Smooth, eased interpolation on most tracks [I]. Do not adopt the stepped, low-frame-rate animation of the pixel-art reading: it exists to match a low-resolution framebuffer ([ProPixelizer tips](https://propixelizer.github.io/docs/usage/tips); [Cascadeur interview with t3ssel8r](https://cascadeur.com/blog/general/making-an-animation-for-a-3d-pixel-art-game)).

### A modular system that scales through data

The current system already has regions, `hides`, hair states, anchors, key-color tinting and a palette row per character. The references show five ways to go further. All of them live in pack data and the client, and none adds draw calls per player [I].

**Slots and categories become pack data.** Hytale's built-in cosmetic slots, as listed by a mod that extends them, are Haircut, Eyebrows, Eyes, Facial Hair, Ears, Face, Mouth, Head, Face Accessory, Ear Accessory, Undertop, Overtop, Gloves, Pants, Overpants, Shoes, Underwear, Body Characteristic and Cape. Packs add their own slots and categories as files ([Clothier, CurseForge](https://www.curseforge.com/hytale/mods/clothier)). For Mossholm that means a slot list in `humanoid.ron` that a pack can extend, with each part declaring its slot, the tint channels it uses and its coverage behavior. Gear slots (head, chest, legs, feet, hands) go through the same pipeline [I].

**Coverage becomes a body-region bitmask plus coverage variants.** Baldur's Gate 3 marks body regions with vertex colors (Torso, upperarm, lowerarm, hands, Thighs, knees, shins, feet...), and garments list the regions they hide. Its wiki warns that hiding Thighs under short pants leaves gaps ([bg3.wiki, VertexColorMaskSlots](https://bg3.wiki/wiki/Modding:VertexColorMaskSlots)). Clothier lets a cosmetic "switch to a different model when armor or another cosmetic covers" it, and hide other slots while worn ([Clothier](https://www.curseforge.com/hytale/mods/clothier)). Translated to Mossholm [I]:
- the existing `regions` become bits of a `u32`;
- each part declares `covers: [regions]`, `hides_slots: [slots]` and, optionally, `imposes: { slot: coverage_level }`;
- the hair state machine generalizes, so a shoe can impose `tucked` on trousers, gloves `under_glove` on sleeves, and a coat `under_coat` on a collar.

The client computes visibility once per outfit change, never per frame.

**Wardrobe rules and body types are validated at pack load.** Synty's December 2026 Sidekick added "wardrobe rules that can force parts on or off, triggered by a specific part", plus species whose base parts differ ([Sidekick changelog](https://syntystore.com/pages/sidekicks-changelog)). Minecraft handles body types with separate models (4 px versus 3 px arms) rather than blend shapes, and Bedrock scales height and arm size discretely ([Minecraft Wiki, Skin](https://minecraft.wiki/w/Skin)). For cuboids, blend shapes would break the texel grid. So the plan is [I]:
- 2 or 3 width silhouettes (slim, standard, broad torso and arms), with height as a discrete bone scale inside 0.7x to 1.3x;
- every clothing part either provides a mesh per silhouette or declares a fallback that triggers a load-time warning;
- wardrobe rules are checked statically: no cycles and no slot conflicts.

**The face becomes layers.** Hytale mods edit eye shapes, mouth shapes and faces separately, which points to separate assets ([CurseForge, Damis avatar faces](https://www.curseforge.com/hytale/mods/damis-avatar-faces-for-wardrobe/install)). Eyes, brows, mouth and markings (scars, freckles, tattoos) become thin quads a fraction of a texel in front of the head [I]:
- each is swappable as its own slot;
- a blink toggles an eyelid quad's visibility;
- expressions shift UVs within a small expression strip.

Per-instance UV offsets need data beyond the current `MeshTag` palette row. One option is to pack a few expression bits into the `u32` next to the row index. Another is a per-row data texture. Both are to be measured [I]. Compositing a per-player face texture, as Vintage Story's Texture-type parts do, gives each player a unique texture and loses instancing (optimization report), so it is not recommended.

**Tinting moves from key colors to gradients.** Exact-match key colors cap a tintable material at six shades, while soft painting needs many close values [I]. Hytale's answer, from 2020 and now marked as outdated, was tintable grey areas plus a gradient drawn from a shared pool, adopted because one texture per color "massively inflated" the texture count ([Hytale, May 2020](https://hytale.com/news/2020/5/progress-update-may-30-2020)). Hytale still paints the player texture grey and tints it dynamically ([Hytale, 2025](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale)). The proposal for Mossholm [I]:
- Each part ships an albedo texture (fixed colors painted normally, tintable areas painted in grey) and a nearest-sampled channel mask, unmipped because indices cannot be averaged.
- The toon material looks up `gradient[channel_choice(row, channel)][grey]` in a small gradient atlas. Each gradient is a hue-shifted ramp of about 32 texels, authored as pack data per gradient set (skin, hair, cloth, leather, metal), which is the closed list the server validates.
- The palette row read through `MeshTag` keeps its role but stores gradient indices instead of RGB colors.
- Hue shift now comes from the ramp itself. The current multiplicative shades only approximate it, and the "channels ≤ 219" rule disappears.

**Cosmetic and gear stay separate, and the server decides what is displayed.** Hytale keeps cosmetics purely visual and lets servers override appearance while connected ([All Things How](https://allthings.how/hytale-avatar-customization-explained-early-access/)). Players repeatedly ask for per-slot "hide helm" toggles ([Blizzard forums](https://us.forums.blizzard.com/en/wow/t/hide-helmcloak-returned/2342738)). Under invariants 1 and 2, the client sends the *chosen* appearance as bounded identifiers. Hytale strings like `Scavenger_Hair.PitchBlack` and Veloren's `u8` indices validated per species show the pattern ([blockymodel-merger](https://pkg.go.dev/github.com/hytale-tools/blockymodel-merger@v0.4.0); [Veloren humanoid.rs](https://gitlab.com/veloren/veloren/-/raw/master/common/src/comp/body/humanoid.rs)). The server computes the *displayed* appearance from equipped gear, cosmetic overrides, hide toggles and server rules, so a client cannot show gear it does not own [I]. A sketch is `Appearance { species: u16, body_type: u8, proportions: [u8; K], slots: bounded Vec<(SlotId, PartId, variant: u8)>, gradients: [u8; C], hide_flags: u32 }`. It would weigh about 40 to 60 bytes, sent on entering the area of interest and on change, never per tick [I].

The server validates that:
- the slot exists and the part belongs to it;
- the species and body type are allowed;
- the part is unlocked;
- each index is in range;
- the wardrobe rules hold;
- changes are rate-limited to an in-world mirror or barber interaction.

It is a new message and new semantics, so it goes through `add-network-message`, the `server-authority-review` checklist, a `PROTOCOL_VERSION` bump and an ADR. A part id missing after a pack removal falls back to the slot default, like missing blocks under ADR 0037, and is logged [I/P].

A RON sketch of the new data, not a schema:

```ron
// content/mossholm_survival/characters/humanoid.ron (sketch of the additions)
slots: [
    (id: "haircut", category: "hair", default: "hair/buzz"),
    (id: "undertop", category: "torso"),
    (id: "gloves", category: "hands", coverage_levels: ["under_glove"]),
],
gradient_sets: { "cloth": "gradients/cloth.png", "skin": "gradients/skin.png" },
parts: {
    "boots/tall": (slot: "shoes", tint: ["leather"], covers: ["calf_r", "calf_l", "foot_r", "foot_l"],
                   imposes: { "pants": "tucked" }, silhouettes: ["standard", "broad"]),
},
wardrobe_rules: [ (when: "overtop/robe", force_off: ["overpants"]) ],
```

### Export and machine checks

The pipeline stays code-first: the Python generator writes `.bbmodel`, Blockbench exports `.glb`, and `check_glb.py` verifies. Three format details change. First, the generator writes cube elements with per-face UVs. The current code writes greedy-meshed mesh elements, which cuboids no longer need [P/I]. Second, `.bbmodel` has no full specification. Blockbench points to example files and `js/io/formats/bbmodel.js`, and generic models now store UV size per texture instead of a project-wide `resolution` ([Blockbench wiki, .bbmodel](https://www.blockbench.net/wiki/docs/bbmodel)). The generator must therefore write the current format version and per-texture UV size. Third, glTF supports "pixel-perfect filtering", but outside compatible programs "chances are your texture will look completely blurry" ([Blockbench export formats](https://www.blockbench.net/wiki/guides/export-formats)). The existing NEAREST check stays and extends to the mask texture.

The new automatic checks [I]:
- every face's UV rectangle has integer texel coordinates and exactly 4 texels per unit, with no rotation-induced stretch;
- texture sizes are multiples of 32;
- no `#000000` or `#FFFFFF`;
- every masked texel is grey and every mask value is a declared channel;
- no two parts of an outfit have coplanar faces with the same orientation;
- hidden faces are culled;
- the box count is within the category budget;
- coverage variants exist for every level a part can receive.

Each exported `.glb` also goes through **glTF-Validator** (Apache-2.0, maintained) ([KhronosGroup/glTF-Validator](https://github.com/KhronosGroup/glTF-Validator)).

## Tools: verification beats generation

No public skill, MCP server or AI generator produces modular, part-swappable cuboid characters that follow Mossholm's anchors, regions and tint conventions. The project's `voxel-character-art` skill is already more specific than anything public (inference from the tools note). The inventory below lists what exists. Repository statistics are as read from the GitHub API on 2026-12-20.

| Tool | Kind | Licence | Maturity (2026-12-20) | Use for Mossholm |
|---|---|---|---|---|
| `voxel-character-art` (project) | Claude skill | repository | in use | **Update** to the new density, painting, tint and coverage rules |
| `pixel-art-studio` (installed) | Claude skill (Pillow, no Aseprite) | user skill | in use | Ramps, palettes and 2D previews; its sprite defaults (outlines, dithering) go against soft painting, so use it as a library |
| anthropics/skills | Official skills | per skill, many Apache-2.0 | 210k stars, active | No 3D, Blockbench or pixel skill; `skill-creator` helps maintain the project skill ([repo](https://github.com/anthropics/skills)) |
| jasonjgardner/blockbench-mcp-plugin | MCP (the configured `blockbench` server) | GPL-3.0 | 681 stars, pushed 2026-12-19, v1.10.1, 147 tools (44 stable) | **Keep** for preview, cameras, screenshots and export; HTTP has no authentication and `risky_eval` runs arbitrary JS ([repo](https://github.com/jasonjgardner/blockbench-mcp-plugin); [API](https://jasonjgardner.github.io/blockbench-mcp-plugin/)) |
| jasonjgardner/blockbench-mcp-project skills | Claude skills | Apache-2.0 | 36 stars | Borrow ideas: `blockbench-use` (list tools, then verify), `blockbench-animation`, `blockbench-hytale` ([skills](https://github.com/jasonjgardner/blockbench-mcp-project/tree/main/skills)) |
| sosadly/blockbench-mcp | MCP | MIT | 140 stars, pushed 2026-12-09, 86 tools | Ideas for checks: `check_sides`, `check_rig`, `fix_z_fighting`, `screenshot_views`; do not run alongside the current plugin ([repo](https://github.com/sosadly/blockbench-mcp)) |
| RenasDemirbas/BlockBenchMCP | MCP | GPL-3.0 | 57 stars, pushed 2026-11-30 | Ideas: `capture_multi_view`, `validate_model`, `unwrap_mesh` with `pixel_density`; versions ≤ 1.6.0 let websites reach the bridge ([repo](https://github.com/RenasDemirbas/BlockBenchMCP)) |
| Hytale Blockbench plugin | Blockbench plugin | (Blockbench plugin repo) | official | Reference for the rule set (UV = face size, stretch limits, node cap); its format is Hytale's, not a target ([about](https://cdn.jsdelivr.net/gh/JannisX11/blockbench-plugins@master/plugins/hytale_plugin/about.md)) |
| Blockbench | Editor | GPL-3.0 | 6.4k stars, active | Stays the preview and export tool ([repo](https://github.com/JannisX11/blockbench)) |
| KhronosGroup/glTF-Validator | CLI | Apache-2.0 | 504 stars, pushed 2026-11-24 | **Add** as a gate on every `.glb` ([repo](https://github.com/KhronosGroup/glTF-Validator)) |
| Retro Diffusion MCP | Hosted MCP + service | docs MIT; outputs per ToS (not read) | 55 tools, 13 low-poly 3D | Rigged low-poly models with 16 to 256 px pixel textures, `.bbmodel`/`.glb` export, from **$0.10** (Lite) to $0.25-3.00 per model; **one trial** for concept and reference after reading the ToS ([repo](https://github.com/Retro-Diffusion/retro-diffusion-mcp)) |
| PixelLab MCP | Hosted MCP | commercial | ~100 tools | 2D sprites only; at most concept turnarounds ([docs](https://api.pixellab.ai/mcp/docs)) |
| diivi/aseprite-mcp | MCP | MIT | 1.2k stars, active | Only if Aseprite enters the pipeline ([repo](https://github.com/diivi/aseprite-mcp)) |
| willibrandon/pixel-plugin | Claude plugin (Aseprite) | MIT | stale since 2025-10 | Skip ([repo](https://github.com/willibrandon/pixel-plugin)) |
| ahujasid/mcp-for-blender | MCP | **GPL-3.0 since v2.4.0** | 40k stars, active | Only for style (3); telemetry is on by default and opted-in data "may be used ... to train AI models" ([repo](https://github.com/ahujasid/blender-mcp)) |
| arjun988/blender-skills | Claude skills | MIT | 8.8k stars but 18 commits, no output tests | Only for style (3) ([repo](https://github.com/arjun988/blender-skills)) |
| kltyton/blender-blockbench-modeling-skill | Claude skill | **none** | 0 stars | Cannot be reused legally ([repo](https://github.com/kltyton/blender-blockbench-modeling-skill)) |
| Meshy / Tripo / Rodin | Hosted 3D generators | per vendor | mature services | Triangle meshes, not cuboids; Meshy free tier reportedly CC BY 4.0, Tripo free tier reportedly non-commercial (third-party summaries) ([supavoxel](https://supavoxel.com/compare/meshy-vs-tripo)) |
| Hunyuan3D open weights | Model | Tencent community licence | repo inactive since 2025-10 | **Unusable in the EU**: the territory excludes "the European Union, United Kingdom and South Korea" ([licence](https://huggingface.co/tencent/Hunyuan3D-2/blob/main/LICENSE)) |
| Pixel Unwrapper / Pixel Art Studio | Blender add-ons | free (alpha) / paid | alpha "CAN CRASH BLENDER" | Only for style (3) ([GitHub](https://github.com/noio/Pixel-Unwrapper)) |
| Crocotile 3D | Tile-based editor | $29.99 | v2.7.0, 2026-05 | Bones and glTF, but no scripting; not needed ([site](https://www.crocotile3d.com/)) |
| `bevy_smooth_pixel_camera` 0.6 | Bevy crate | MIT/Apache | Bevy 0.20 | Code reference only for an optional pixel filter; 3D use unverified ([repo](https://github.com/doonv/bevy_smooth_pixel_camera)) |

Two cautions apply across the list. Every serious MCP exposes an arbitrary-code tool (`risky_eval`, `execute_script`, `eval_code`, `execute_blender_code`), and none authenticates local callers beyond loopback or Origin checks, so a prompt injected through a file or image can drive them ([jasonjgardner](https://github.com/jasonjgardner/blockbench-mcp-plugin); [mcp-for-blender](https://github.com/ahujasid/blender-mcp)). The GPL-3.0 of a tool does not reach the assets it produces, but code copied from it would be GPL (inference from the tools note).

In order of value, the additions to the pipeline are [I]:
1. A UV, texel and palette lint inside the generator. No public tool exists for this.
2. glTF-Validator on every `.glb`.
3. Contact sheets rendered by Bevy: front, side, three-quarter and back, a silhouette pass, a greyscale pass, and renders at 5, 10 and 30 blocks under the real toon shader through `debug_remote`. These replace dependence on a running Blockbench window and prove the in-engine look.
4. A Python painting module with Slynyrd ramps, soft-brush and AO operations on box contacts, and the value metrics already in `study.py`.
5. Verification tools from sosadly and Renas, rewritten as scripts (ideas only).
6. A single Retro Diffusion trial, judged on box regularity and texel alignment.

The owner already compared one Retro Diffusion generation with the current humanoid in December 2026 and judged them on par (project history). The open question is therefore whether its `.bbmodel` is regular enough to re-grid, not whether it looks good.

## Evaluation checklist

**Automatic (generator, `check_glb.py`, glTF-Validator)**
- [ ] 11 bones, `hair_tail` and 4 anchors present with the right parents; no unknown group; rotations only on groups.
- [ ] Every face's UV rectangle has integer texel coordinates and exactly 4 texels per Blockbench unit; texture sides are multiples of 32; no inflate.
- [ ] Main masses on 0.5-unit multiples, all faces on 0.25, pivots and anchors on 0.125; symmetric parts mirrored around x = 0.
- [ ] Stretch on scale keys and body-type bone scales stays within 0.7x to 1.3x.
- [ ] No `#000000`/`#FFFFFF`; every masked texel is grey; every mask value is a declared channel; the mask texture is NEAREST with no mips; the albedo has mips.
- [ ] Hidden faces culled; no coplanar same-orientation faces between parts of one outfit; face layers sit in front of the head with no Z-fighting.
- [ ] Box count within the category budget (body 20 to 30, full outfit 40 to 80); triangles below the current 964 for the default outfit.
- [ ] Every coverage level a part can receive has a variant; every body silhouette has a mesh or a declared fallback; wardrobe rules have no cycles.
- [ ] glTF-Validator reports no errors; sampler NEAREST on the mask; clips only in `body.glb`; looping clips have equal end keys.

**Visual (Bevy renders, reviewed by the owner)**
- [ ] Flat black, front, side, three-quarter and back: recognizable, with gaps between arms and torso and between the legs; no two variants confusable in a lineup.
- [ ] Greyscale: 3 to 4 value groups, darkest at the feet and belt, lightest at the chest and face, materials still separate after a blur.
- [ ] Under the toon shader: painted AO and form gradients do not double the bands; shadows stay tinted; no painted highlight contradicts the light.
- [ ] Next to a Hytale reference: same softness, narrow values, no noise, no dark creases.
- [ ] At 5 blocks the expression reads; at 10 blocks hair color, top, bottom and held tool read; at 30 blocks the silhouette plus 1 or 2 color fields identify the player; no shimmer at any distance.
- [ ] Crowd of 10 to 20 randomized players, by day and by night (no light, torch, colored RGB light), including a deuteranopia simulation: count the confusable pairs.
- [ ] In `walk`, `run`, `jump_*` and `break`: no notch at the elbows or knees, nothing poking through, blinks and expressions swap cleanly.
- [ ] Each headwear with each haircut, each top with and without a cape, each shoe with each pair of trousers (tucked variant).

## Open gaps to verify before building

| Gap | Why it matters | How to close it |
|---|---|---|
| The owner's verdict on cuboids at 64 px | A 22-box figure and a painted version were both rejected before | Prototype one head and torso in both styles; show them in game, side by side with a Hytale screenshot |
| Painted AO and form gradients under the toon bands | Hytale weakens engine lighting (`flat` on most shapes); the meaning of `flat` versus `standard` is not officially documented | A/B the current shader against a low-contrast or Half-Lambert character variant on the prototype |
| Shimmer and mips at 64 px | Texels go sub-pixel beyond about 12 blocks at 1080p (calculation); the mask cannot be mipmapped | Fly-bench captures at 10 to 30 blocks with and without albedo mips |
| Materials per part texture | Each distinct part texture is a batch set; more parts means more sets | Measure batch sets with 100 varied players; compare against a per-category atlas or texture array |
| The gradient tint shader and `MeshTag` bit packing | New shader path; per-instance expression data does not fit the current row index | Shader prototype plus a headless test over the gradient lookup |
| Blockbench export of per-face-UV cubes | Per-texture UV size is a recent format change; glTF filtering defaults can blur | Export one prototype, run glTF-Validator and `check_glb.py`, inspect in a second viewer |
| Hytale's exact proportions | No official head size or bone sizes; the "~121 units tall" player figure comes from a single unverified source | Keep the approved 4.8 heads; do not chase Hytale numbers |
| Retro Diffusion's terms and quality | ToS unread; no independent review of box regularity or UV alignment | Read the ToS, then one $0.10 to $0.25 trial |
| Appearance on the wire | New message and semantics | ADR, `PROTOCOL_VERSION` bump, golden test, `server-authority-review` |
| Optional pixel filter in Bevy 0.20 | `bevy_smooth_pixel_camera` with `Camera3d` and prepasses rendering into an `Image` are unverified | Only after the character work; a branch with `pixel_grid_snap` as the model |

The direction itself is an art decision that changes a skill rule held since December 2026 (one texel per 1/32 voxel) and the tint data format. It belongs in an ADR once the owner has approved the prototype, with the skill updated through `.agents/skills/` and `cargo xtask sync-skills`.

## Conclusion

The research reframes "more modular". The current characters are expensive to vary because every detail is geometry, so each new hairstyle or garment spends triangles and needs bespoke coverage handling. Moving detail into a 64 px painted texture on few boxes makes each part cheap. That shifts the work of modularity to where it scales: contracts in data (slots, regions, coverage levels, wardrobe rules, gradient sets) that packs can extend and the server can validate. The art problem and the modding problem turn out to be the same one, and Hytale's "Flexible" pillar, simple primitives that players can understand and edit, names it.

The real uncertainty is in the brush, not the pipeline. Generators, MCP servers and Bevy all have what this style needs. No tool paints a soft, clean, Hytale-grade texture on its own, and the project's history shows texture painting is where its quality has been won or lost. Investment should therefore go first into measurable painting rules and in-engine review images, and only then into converting the catalogue.
