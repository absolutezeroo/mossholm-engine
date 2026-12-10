# Stylized grass on grass blocks (Bevy 0.20.1 client)

Scope: decorative grass "in the style of" the A+ Grass Unity asset (4ydam) on top of our grass blocks: techniques, the Bevy 0.20 ecosystem, the stylized look, integration with our chunk pipeline, a recommendation and a staged plan. No cargo command, build or game run was done for this note: everything comes from reading the repository, the Bevy 0.20.1 sources in the local cargo registry, and the web.

Markers:
- **[V-src]**: verified in the local registry sources (`~/.cargo/registry/src/index.crates.io-*/bevy*-0.20.1`, `wgpu-types-30.0.2`), file named inline.
- **[V-repo]**: read in this repository.
- **[V-web]**: verified on the cited page, repository or API (crates.io API, GitHub API, raw files).
- **[U]**: unverified: my estimate or reasoning, or a secondary source I could not check against the primary one. Needs a measurement or a check.

## 0. Summary

- A+ Grass is **textured cards** (a patch of quads sampling a 2D grass sprite), coloured by a gradient and a noise texture, swayed by two blended wind noises, bent by interactors, faded and culled with distance. That technique family (GPU Gems 1, ch. 7, "star" cards with per-object wind) fits a voxel world better than per-blade geometry: few vertices, pixel-art sprites from our texture array, and it can be baked per chunk like the terrain mesh.
- **Recommendation: build it ourselves**, as a per-chunk "grass cover" mesh of sprite cards generated client-side from chunk data (top face of a grass block with air above), drawn with **one shared `GrassMaterial`** (`ExtendedMaterial<StandardMaterial, GrassExtension>`, `AlphaMode::Mask`, custom vertex shader for wind/interaction/fade, custom prepass vertex + fragment shaders), only within a client-set radius (default ≈ 48 blocks), receiving but not casting shadows. Bevy's mesh slabs + multi-draw-indirect + GPU culling then batch every grass chunk into one extra draw per pass, with no render-graph code.
- **Do not adopt** a crate: `bevy_grass` 0.20.6 (MIT, Bevy 0.20, compute-generated blades, excellent) grows grass on a **heightfield** (one surface per column; "the underside of an overhang or a bridge gets none"), would need its heightmap rebaked on every chunk stream and edit, draws realistic Bézier blades with its own PBR shading, and integrates deeply with Bevy's render internals (upgrade risk). It is the best **reference implementation** (trample texture, rank-ordered thinning, wind once per blade, shadow modes). `bevy_feronia` targets Bevy 0.18/0.19 and calls itself experimental; `warbler_grass` is Bevy 0.13.
- Plan: G0 look-dev spike → G1 static cards in production shape → G2 wind, perspective lean, toon lighting → G3 interaction (interactor list, then trails) → G4 content data and plant blocks in a "foliage" bucket (ADR 0022 amendment) → G5 optimisations only if measured.

## 1. The reference: A+ Grass (4ydam, Unity URP)

What the pages state ([itch.io page](https://4ydam.itch.io/unity-a-grass-shader), [overview docs](https://4ydam.com/assets/a+grass/overview/), [technical](https://4ydam.com/assets/a+grass/technical/), [interactivity](https://4ydam.com/assets/a+grass/interactivity/), [devlog 1.2.0](https://4ydam.itch.io/unity-a-grass-shader/devlog/1636322/version-120)) [V-web]:
- URP only (Forward, Forward+, Deferred, Deferred+), Unity 6000.3+ (tested back to 2022.3); $15 on itch.io, also on the Unity Asset Store; v1.2.0 of 2026-08-21. No licence text beyond the store's.
- **Geometry: "a grass patch made of multiple quads, with three LOD levels": LOD0 84 vertices / 21 faces, LOD1 44 / 11, LOD2 8 / 2.** The LOD component reduces quads with distance and culls the patch off-screen. So: cards (4 vertices per quad), not blades, not a geometry shader. Placed as prefabs (Pin / Brush with radius and density / Eraser).
- Sprites: "any 2D sprite" sampled by the material (1024² grass textures, 9 grass + 3 flower presets).
- Colour: a 128×8 colour ramp (gradient), a colour-noise texture (1024²) for variation.
- Wind: two wind-noise textures with two blend modes, global settings in a Grass Manager.
- Interaction: interactors with detection radius, push rate that **accumulates** up to a maximum, movement threshold, recovery speed and delay, "Recover on idle", and a Grass Manager "Active Area Size" with a "Recenter Threshold" that follows the view, plus `ResetGrass()` that clears stored bend data. That is the signature of a **world-space interaction texture recentred around the camera that persists and decays** [U: inferred, the mechanism is not documented].
- Writes depth through the DepthOnly and DepthNormals passes (so it is in the depth prepass), SRP Batcher on, GPU instancing and dynamic batching off; "Shadow strength" adjustable.
- "Perspective correction" is listed without explanation [U: most likely leaning cards toward the camera when seen from above, where vertical cards collapse to lines; see section 5.6].

What to take from it: the **look recipe** (sprite cards + gradient ramp + colour noise + two-noise wind + interaction with accumulation and recovery + distance fade) and the **cost model** (a few dozen quads per m² at full detail). What not to take: prefab placement with a brush (our cover is derived from blocks).

## 2. Our starting point (read in the repository) [V-repo]

- Terrain: one entity per non-empty 32³ chunk, greedy mesh (`game_voxel::mesh_greedy`), built with the Bevy `Mesh` in an `AsyncComputeTaskPool` task (`chunks::build_mesh`), uploaded under `UPLOAD_BUDGET = 8` per frame; edits remesh synchronously in a `ComputeTaskPool::scope` (`ChunkMeshes::remesh_now`) so a chunk and its neighbours change in the same frame (`crates/game_client/src/terrain/{chunks,meshing}.rs`, `crates/game_client/AGENTS.md`).
- One shared `TerrainMaterial = ExtendedMaterial<StandardMaterial, TerrainExtension>` (binding 100 texture array, 101 sampler), fragment shader only (`terrain.wesl`), no custom vertex or prepass shader; vertex layout `UV_0` tiling UVs, `UV_1` (layer, `FaceFlags`), `COLOR.rgb` tint (linear), `COLOR.a` AO (`0.55 + 0.45 × ao / 3`).
- `content/core/assets/blocks/grass.ron`: `top_bottom_side(top: "grass_top", ..)`, `tint: (faces: [up], color: "#9aa82e")`, `random_rotation: [up, down]`. Biome tint (ADR 0019, proposed) will replace the colour per vertex from a 33×33 corner lattice per column.
- `content/core/assets/textures/blocks/short_grass.png`: 32×32 RGBA, greyscale, binary alpha (0/255), 194 opaque texels, a tuft occupying **rows 20–31 only** (the bottom 12/32 of the image), unused so far (`game_content/src/appearance.rs` test lists it as unused until stages D/F). Measured here: mean **linear** value of the opaque texels 0.815, against **0.411** for `grass_top.png`. With the same tint, tufts would be about twice as bright as the ground they stand on: the gradient's base colour must be matched to the top face (section 5.1).
- ADR 0022: three render buckets planned (opaque, cutout `Mask(0.5)`, translucent), stage F box/cross models for `short_grass`; "Water, leaves and short grass have textures but no block yet". The cutout bucket needs its own `prepass_fragment_shader` (otherwise square shadows and solid depth) (`research_notes/Rendering performance/render_pipeline.md` §4.4).
- Camera: MSAA 4× (default), `DistanceFog` linear 90–250, one `DirectionalLight` with 4 cascades to 150 blocks, 2048² maps; no `DepthPrepass` yet; toon material, depth/normal outlines and `DepthPrepass` planned (step P7, skill `toon-rendering`).
- Measured terrain budget (P5, release fly-bench): 0.80 M vertices on screen on average, GPU main opaque pass ≈ 0.20 ms, frame mean 5.88 ms (`reports/Rendering performance.md`).
- Client settings land at step C5 (`docs/specs/0020-configuration.md`: `ClientSettings` in `client.ron`, recoverable). Until then tunables live in `Default` impls of resources, like `DebugSettings`.

## 3. Techniques, and their fit for a streamed voxel world

### 3.1 Survey

| Technique | How | Look | Cost profile | Fit here |
|---|---|---|---|---|
| **Cross / star cards** (Minecraft short grass, GPU Gems 1 ch. 7) | 2–3 crossed alpha-tested quads per object, sprite with many blades in alpha, upper vertices displaced by wind | Painterly, sprite-driven; edge-on from some angles if linear | 4 vertices per card; cost is **pixels** (alpha test, overdraw) | **Best**: sprites from our texture array, bakeable per chunk, voxel-friendly |
| **Billboards / Y-billboards** | Cards turned toward the camera (around Y) | No edge-on cards; "swim" when the camera turns | Same as cards + vertex math | Partial: use a **view-dependent lean** rather than full billboarding (5.6) |
| **Per-blade geometry, instanced** (Ghost of Tsushima, bevy_grass, Acerola's "3D model grass") | Each blade a strip of 3–15 vertices on a Bézier, per-instance data, often compute-generated and culled | Realistic or stylized blades, best close up | Millions of blades need GPU generation + indirect draws; pixel-bound | Heavy for a voxel look; needs render-graph code in Bevy |
| **Compute-generated + indirect** (GoT, bevy_grass) | Compute pass culls tiles and appends visible blades to an instance buffer; vertex pulling | As above | CPU ≈ 0; one indirect draw per LOD | Possible later, but needs a heightfield or a site buffer and custom render plumbing |
| **Geometry-shader grass** (Roystan-style tutorials, Acerola's "don't use it") | GS emits blades per triangle | — | Slow on many GPUs | **Impossible**: wgpu 30 `ShaderStages` are `VERTEX`, `FRAGMENT`, `COMPUTE`, `TASK`, `MESH` only (`wgpu-types-30.0.2/src/binding.rs`) [V-src] |
| **Mesh shaders** (AMD GPUOpen sample) | One workgroup per patch, ≤ 32 blades × 8 vertices | Blades | Fast, but `EXPERIMENTAL_MESH_SHADER` + `PASSTHROUGH_SHADERS` features (`bevy-0.20.1/examples/shader_advanced/mesh_shader_intro.rs`) [V-src] | Not portable; rejected (bevy_grass also declines it: pixel shading dominates) |
| **Shell texturing** (Acerola fur/grass, Spider-Man 2 2004, Star Fox Adventures) | N copies of the ground offset along the normal, each alpha-tested by a noise mask | Fuzzy carpet, good at distance | Few vertices (works on greedy quads!) but N× full ground fill | Poor on voxels: shells read as slices at grazing angles and at every 1-block step edge [U]; maybe an experiment for mid-distance fuzz |
| **Impostor / colour carry** | Far grass = ground colour matching the grass (Tsushima "distant terrain colour blends toward the grass top colour", bevy_grass `FarGrassMaterial`) | Seamless horizon | Free | **Yes**: our grass top already *is* the impostor; match its colour to the cards' base |

Sources: [GPU Gems 1 ch. 7](https://developer.nvidia.com/gpugems/gpugems/part-i-natural-effects/chapter-7-rendering-countless-blades-waving-grass) [V-web: three crossed quads in a star, back-face culling off, "Each of our techniques moves only the upper vertices", per-object wind with the object centre stored in vertex data = "few draw calls, undistorted textures, and local variation", distant objects faded in and out]; [GPUOpen mesh-shader grass](https://gpuopen.com/learn/mesh_shaders/mesh_shaders-procedural_grass_rendering/) [V-web: 32 blades × 8 vertices per patch, fractional blade count with widening to hide popping, colour from world-space Perlin noise, normal blended 25% toward up]; [Acerola, GarrettGunnell/Grass](https://github.com/GarrettGunnell/Grass) (MIT, last push 2023-01; GPU instancing, GPU frustum culling, chunked position buffers, LOD, scrolling noise wind, quad grass and blade models; videos [quad grass](https://www.youtube.com/watch?v=Y0Ko0kvwfgA), [model grass](https://youtu.be/jw00MbIJcrk)) [V-web]; [Acerola, Shell-Texturing](https://github.com/GarrettGunnell/Shell-Texturing) [V-web]; [80.lv on shell texturing](https://80.lv/articles/classic-video-games-trick-for-rendering-grass-fur/) [V-web: Spider-Man 2 (2004) grass, Star Fox Adventures; "especially at a distance"].

### 3.2 Ghost of Tsushima (GDC 2021, Eric Wohllaib)

The talk ([YouTube](https://www.youtube.com/watch?v=Ibe1JBF5i5Y), [GDC Vault](https://gdcvault.com/play/1027214/contactUs)) is members-gated for slides; facts below come from re-implementations that attribute them to the talk [U: secondary]:
- Blades generated on the GPU per tile, drawn with indirect instancing; quadratic/cubic Bézier blades with more vertices toward the tip; normals tilted outward to fake roundness; edge-on blades stretched in view space; Voronoi "clumps" with per-clump parameters; at distance, fewer but wider blades, normals blended toward the terrain normal, terrain colour blended toward the grass tip colour, base AO faded ([2Retr0/GodotGrass](https://github.com/2Retr0/GodotGrass), MIT, 713 stars; [Cain Rademan, Unity-Grass](https://cainrademan.github.io/Unity-Grass/)) [V-web for what those pages say].
- Figures often quoted (≈ 83,000 blades on screen, ≈ 2.5 ms) come from a secondary blog [U].
- Takeaways for a stylized voxel game: the **distance tricks** (normals → ground normal, ground colour → grass colour, density down/width up) apply to cards too; the per-blade machinery does not.

### 3.3 Voxel games

- **Veloren** (the closest architecture to ours): sprites (grass, flowers) are small voxel models **instanced per chunk**: the chunk mesh worker gathers `SpriteInstance`s, one set per sprite LOD (`SPRITE_LOD_LEVELS = 5`), stored with the chunk (`voxygen/src/scene/terrain/mod.rs`) [V-web]. The sprite vertex shader (`assets/voxygen/shaders/sprite-vert.glsl`) [V-web]: per-instance packed position and metadata; a per-model `wind_sway` (0–1, set per sprite in `sprite_manifest.ron`, [Veloren book](https://book.veloren.net/contributors/guides/adding-sprites/guide.html)); wind = global wind velocity × 0.35 + two `wind_wave` terms from the position; **interaction = push away from the nearest entity, found by looping over the small list of entity positions already uploaded for shadows** (`nearest_entity`, `PUSH_FACTOR = 5`, within 1 unit), no trail; **distance fade = vertices collapsed** when beyond `sprite_render_distance − 12` (`FADE_DIST = 12`). So: per-chunk instances built with the mesh, a uniform list of interactors, vertex-collapse fade. Exactly the shape proposed here, minus trails.
- **Vintage Story**: wind is a **per-vertex flag** in the block model's vertex data (`VertexFlags.WindMode`), `EnumWindBitMode`: `NoWind`, `WeakWind` ("Wiggle + Height bend based on ground distance"), `NormalWind`, `Leaves`, `Bend`, `TallBend`, `Water`, `ExtraWeakWind`, `Fruit`, `WeakWindNoBend`, `WeakWindInverseBend`, `WaterPlant` ([API docs](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.EnumWindBitMode.html)) [V-web]. Lesson: wind response is **data on the model** (per plant, even per vertex), one shared shader.
- **Minecraft**: short grass is a cross model in the cutout layer, biome-tinted ([minecraft.wiki: Biome](https://minecraft.wiki/w/Biome), cited in `research_notes/Teinte des biomes voxel/tinting_games_and_art.md`); vanilla has no wind; shader packs add "waving plants" by tagging blocks in `block.properties` and displacing in the terrain vertex shader ([binnie-mods issue 414](https://bitbucket.org/binnie567/binnie-mods/issues/414/shader-incompatible), [Shrimple](https://github.com/Null-MC/Shrimple)) [V-web, partial; exact `mc_Entity` code not read].
- **Cube World, Teardown**: no public technical source found for their grass [U: not researched further].

## 4. Bevy 0.20 ecosystem: build or adopt

Checked through the crates.io API (`/api/v1/crates/<name>` and `/<version>/dependencies`) and the GitHub API on 2026-12-09 [V-web]:

| Crate | Latest | Bevy | Licence | Activity | Verdict |
|---|---|---|---|---|---|
| [`bevy_grass`](https://github.com/GEMI/bevy-grass) | 0.20.6 (2026-10-24) | `^0.20` | MIT | 38 stars, pushed 2026-11-08, "pre-release" | Reference, not adopted (below) |
| [`bevy_feronia`](https://github.com/NicoZweifel/bevy_feronia) | 0.8.4 (2026-06-22) | `^0.18` on crates.io; `dev` branch bumped to 0.19 (2026-08-20) | MIT/Apache-2.0 (repo says Apache-2.0) | 90 stars; README: "early development … I wouldn't personally use this in production" | Wrong Bevy version (AGENTS.md forbids) |
| [`warbler_grass`](https://github.com/EmiOnGit/warbler_grass) | 0.6.1 (2024-06-21) | `^0.13` | MIT/Apache-2.0 | 139 stars, last push 2024-07 | Dead for us |
| `bevy_procedural_grass` | 0.2.0 (2023-12) | `^0.12.1` | MIT/Apache-2.0 | — | Dead |
| `frosty_grass` | 0.0.1 (2024-01) | `^0.12.1` | MIT/Apache-2.0 | — | Dead |
| `bevy_foliage_tool` | 0.16.2 (2025-07) | `^0.16` | MIT | — | Wrong version, heightmap painting |
| `feathrise_environment` | 0.2.0 (2026-11-08) | `=0.20.1` | MIT/Apache-2.0 | 1 star; needs `[patch]`es of `bevy_render`, `bevy_core_pipeline`, `wgpu-hal`… | Rejected (patched Bevy) |

**`bevy_grass` 0.20.6 in detail** ([README](https://github.com/GEMI/bevy-grass/blob/v0.20.6/README.md), [design](https://github.com/GEMI/bevy-grass/blob/v0.20.6/docs/design.md), [terrain](https://github.com/GEMI/bevy-grass/blob/v0.20.6/docs/terrain.md), [rendering](https://github.com/GEMI/bevy-grass/blob/v0.20.6/docs/rendering.md), [trampling](https://github.com/GEMI/bevy-grass/blob/v0.20.6/docs/trampling.md), [performance](https://github.com/GEMI/bevy-grass/blob/v0.20.6/docs/performance.md), [roadmap](https://github.com/GEMI/bevy-grass/blob/v0.20.6/docs/roadmap.md), `Cargo.toml`) [V-web]:
- Bevy features `std, bevy_asset, bevy_log, bevy_render, bevy_core_pipeline, bevy_pbr`; deps `bytemuck`, `ron 0.12`, `serde`; `bevy_rapier3d`/`avian3d` optional; Rust ≥ 1.97.1; compute shaders and ≥ 10 storage buffers per stage required.
- "No blades are stored": fields cut into 16 m chunks of 32 bytes; per camera a compute cull of chunks, a compute generation pass appending 16-byte instances; **three indirect draws per camera**; LOD 15/7/3 vertices per blade dithered per blade; density thins in a fixed rank order and survivors widen; wind sampled once per blade in compute; trampling stamped into **one 256 × 256 texture per camera (25 cm cells, toroidal addressing), ≈ 0.02 ms for 1 or 512 interactors, recovery ≈ 1.5 s**; shadows `Off`/`Near`/`Full` (Near: first cascade only, ≈ 0.4 ms vs 2.4 ms for all); draws into the depth/normal/motion prepass and the deferred G-buffer; `toon_bands` and toon presets (`STYLIZED`, `CEL_FIELD`, `COZY_PASTEL`).
- Performance: 3.4 ms (NVIDIA T1200 laptop) / 0.32 ms (RTX 4070 Ti) GPU for a perspective flythrough at High, 1080p, MSAA 4×, shadows on; "Most of the cost is shading pixels, not geometry"; flat colour instead of PBR lighting took the main pass from 3.7 to 1.7 ms.
- **Ground model: a heightmap per field** (file, height function, or a mesh baked on the CPU to one height per half metre). "On the highest surface over each point, so the underside of an overhang or a bridge gets none." Images "are read on the CPU when the field changes"; density edits upload only touched rows, height changes need a rebake.
- Non-goals: impostor cards, occlusion culling, other vegetation.

Why we build instead of adopting [U: judgement]:
1. **Ground model mismatch.** Voxel terrain has overhangs, caves open to the sky, floating islands, 1-block steps; a single height per column misses or misplaces grass, and every chunk load, unload and block edit would rebake a heightmap image covering the streamed area.
2. **Look mismatch.** The owner wants A+ Grass sprites (pixel-art cards from our pack); bevy_grass draws procedural Bézier blades. Its toon option is its own shading, not our terrain's toon function.
3. **Coupling to Bevy's renderer.** It touches render internals enough to keep a "porting.md"; one maintainer, pre-1.0, 938 downloads. Our upgrade path (skill `bevy-upgrade`) would wait on it.
4. **Content as data** (INV-10): sprites, density, colours must come from packs; easier with our own appearance format.
5. What we lose: GPU-generated density at no memory cost, polished trails, prepass/motion vectors. The first does not matter at our radius (section 7); the others are copied as ideas (MIT, credit in comments).

A short **look comparison spike** with bevy_grass's `CEL_FIELD`/`STYLIZED` presets in a throwaway crate outside the workspace (never in `Cargo.toml` of the workspace) is cheap if the owner hesitates between cards and blades [U].

## 5. The stylized look: a recipe for cards on voxel tops

### 5.1 Colour: tint, gradient, match with the top face
- **Root colour = the colour of the grass top under it**: same biome tint (ADR 0019 lattice, interpolated at the card's root, or the block tint today), same AO (the top face's corner AO interpolated at the root), and the top texture's average value. Then blades grow *out of* the ground instead of sitting on it (bevy_grass "ground tint", Tsushima's distant colour blend) [V-web for the idea].
- **Gradient root → tip** in value and temperature (darker, cooler base; lighter, warmer tip), applied as factors of the tint so biomes keep working: `base = tint × base_value`, `tip = tint × tip_value + tip_warmth`, interpolated by the sprite's v (height on the card). A+ Grass uses a 128×8 ramp texture; three stops in RON are enough at first and keep data readable [U]. Hue-shifted ramps match the `toon-rendering` art direction.
- Our sprite is greyscale with mean linear 0.815 while `grass_top` averages 0.411 [V-repo, measured]: either repaint the sprite darker or set `base_value ≈ 0.5` so the base matches the ground; check with a before/after screenshot.
- **Colour noise**: low-frequency world-space noise (clumps 1–4 blocks) modulating value/hue, plus "one clump in five drier" style variation (bevy_grass) [V-web for their choice]. Computed from the **world position only** (an integer hash like `random_quarter_turns`, different constants), never the world seed (ADR 0022 rule: the client must not learn the seed).

### 5.2 Lighting: toon bands with the ground's normal
- Light cards with the **ground normal (up)**, not the card normal: then grass gets the same toon band as the top face it stands on, cards do not flicker light/dark as they rotate, and the band edges of the ground continue through the grass. Sources: Tsushima's distant normal blend (via Rademan) [U], GPUOpen's 25% blend toward up [V-web], Polycount/Unity/Unreal threads recommending terrain normals for stylized grass and the billboard-lighting pitfall ([Godot forum](https://forum.godotengine.org/t/lighting-issues-when-billboarding-mesh-with-shader/3201)) [V-web, community].
- The shared toon function (bands, cool shadow tint) belongs in a WESL module imported by both `terrain.wesl` and `grass.wesl`, so step P7's toon work covers grass too [U: design].
- **Backlight / rim**: a small tip glow when looking toward the sun (`saturate(dot(-V, L))` × tip mask), the stylized version of blade translucency (bevy_grass "translucency", GodotGrass "subsurface") [V-web for the idea].
- **AO at the base**: root darkening along the card's v (gradient) × the top face's vertex AO at the root; fades with distance (Tsushima via Rademan [U]).

### 5.3 Shadows
- **Receive**: yes (trees, players, cliffs must darken grass like the ground). Sampled at the fragment's world position; with an up normal the bias behaves like the ground's [U].
- **Cast**: no at first (`NotShadowCaster`, `bevy_light-0.20.1/src/lib.rs` [V-src]). Thin alpha-tested shadows blink when blades are narrower than a shadow texel (bevy_grass rendering doc: texel ≈ `1.5 × first cascade depth ÷ map size`; with our 10-block first cascade and 2048 maps that is ≈ 0.7 cm, fine near, but cascades 2–4 are coarse) [V-web for the formula]; casting into 4 cascades multiplies the vertex and pixel cost of grass (bevy_grass: 2.4 ms for all cascades vs 0.4 ms first-cascade-only) [V-web]. The root gradient + AO already reads as self-shadowing. Revisit with a "near only" option if the art calls for it.

### 5.4 Wind (two noises, world space, deterministic per position)
- Per-card displacement computed **once per card from its root** (GPU Gems per-object wind) [V-web], applied to the upper vertices with a height curve (`offset × v²`) so the root stays planted and the sprite does not distort.
- Two scrolling world-space noises: a large slow **gust** field and a smaller faster **sway**, sampled at the root, the second rotated and scaled so gusts never line up with the block grid (bevy_grass turns its second sample; GodotGrass samples one noise at two frequencies) [V-web]. A per-card phase from the position hash avoids lockstep. Noise either from a small tiling texture (one more binding) or analytic value noise in the shader [U: measure].
- **Stiffness from data**: per sprite or per plant (`wind_response`), like Veloren `wind_sway` and Vintage Story wind modes.
- **Time**: Bevy's `globals.time` wraps every hour (`DEFAULT_WRAP_PERIOD = 3600 s`, `bevy_time-0.20.1/src/time.rs`; `bevy_render-0.20.1/src/globals.rs` uses `elapsed_secs_wrapped`) [V-src] → a visible jump once an hour. Use our own wrapped time uniform whose period is a whole number of noise scroll periods (ADR 0022 already plans "our own wrapped time" for animated textures) [U: design].
- Wind direction and strength are a client resource for now (a later weather system may drive it; the server is never needed for looks).

### 5.5 Interaction (bend and push)
- **v1, interactor list (Veloren)**: up to N (8–16) positions + radii in the material uniform: the local player (predicted position), replicated players and later NPCs within the grass radius, nearest first. Vertex shader pushes upper vertices away and down within the radius. No trail, no persistent state, O(N) per vertex [V-web for Veloren's loop].
- **v2, trail texture (A+ Grass / bevy_grass)**: a toroidal world-space texture around the player (e.g. 128 × 128 cells of 0.25 block = 32 blocks, RG8: push direction + strength), stamped every frame from the interactors and decayed over ≈ 1–1.5 s, sampled once per card root in the vertex shader. Cells addressed with a power-of-two mask so the texture never shifts (bevy_grass) [V-web]. CPU-side update is cheap (32 KB) and **Bevy 0.20.1 rewrites a modified `Image` or `ShaderBuffer` in place when its size and usage are unchanged** (`render_queue.write_texture` / `write_buffer` on the previous GPU resource: `bevy_render-0.20.1/src/texture/gpu_image.rs`, `storage.rs`) [V-src], so the material's bind group keeps the same texture. A tiny compute pass is the alternative if the CPU stamp ever shows in profiles [U].
- Accumulation + recovery delay + "recover on idle" (A+ Grass settings) are simple per-cell rules in the stamp/decay step [U].

### 5.6 Distance fade, culling, LOD, perspective correction
- **Fade by shrinking**, per vertex: card height scaled to 0 between `fade_start` and `fade_end` (Veloren collapses vertices; GoT/bevy_grass shrink and thin) — no alpha blending, no sorting, no ring [V-web]. Optional rank-ordered thinning: each card has a rank from the position hash; at distance d, cards with rank above `density(d)` shrink first, and survivors widen slightly (bevy_grass, GPUOpen fractional count) [V-web]. Never reshuffle, so nothing pops.
- **Culling**: chunk-level frustum culling comes free from Bevy (GPU culling in `Culling` mode, `NoCpuCulling` option, `render_pipeline.md` §1.3). Cards beyond `fade_end` are degenerate (zero area) and cost only vertex work; chunk grass meshes outside `fade_end + margin` are despawned.
- Bevy's `VisibilityRange` dithers whole entities (`VISIBILITY_RANGE_DITHER` is a `MeshPipelineKey` bit, `bevy_pbr-0.20.1/src/render/mesh.rs`, `material.rs`) [V-src]: a whole 32-block chunk fading as one unit looks worse than per-vertex shrink and adds pipeline variants. Not used.
- **Perspective correction** [U: design]: vertical cards seen from above become lines and the ground shows through. Two cheap fixes in the vertex shader: lean the card's top toward the camera by an amount that grows with the view's pitch, and/or widen cards that are edge-on to the view (Tsushima's view-space stretch [U]). Random yaw per card + 2–3 crossed cards per cluster already avoid most edge-on cases. Full billboarding is avoided (cards swim when the camera turns).
- **Alpha mips**: averaging alpha in mips pushes thin blades below the cutoff, so grass thins and vanishes with distance ([lisyarus](https://lisyarus.github.io/blog/posts/exploring-ways-to-mipmap-alpha-tested-textures.html), [Ben Golus](https://bgolus.medium.com/anti-aliased-alpha-test-the-esoteric-alpha-to-coverage-8b177335ae4f)) [V-web, secondary for Golus]. Our CPU mip builder (`terrain/textures.rs`) should get **coverage-preserving alpha** for cutout layers (scale each mip's alpha so the fraction above the cutoff stays that of mip 0) [U: small change]. `AlphaMode::AlphaToCoverage` (opaque phase, works with MSAA) is the softer-edge option to compare with `Mask` (`render_pipeline.md` §4.4) [V-src there].

## 6. Integration with our architecture

### 6.1 Where grass comes from
- A **grass site** = a block whose appearance declares a cover, whose top face is visible with **air** above (not water, not a plant block, not a slab later). Sites are found in the mesh task, which already has the 34³ `PaddedChunk` (so the y = 31 top layer sees the chunk above) [V-repo]. Purely client-side: the server is never involved, nothing goes on the wire, `game_sim` is untouched, no determinism constraint beyond "same position → same card" (the position hash).
- Each site yields K cards (e.g. 2–4, from the cover definition) with position, yaw, scale, sprite layer and rank from `hash(BlockPos, card index)`; root tint and AO from the top face's data. Same hash for the same block, so **an edit never moves the other cards** of the chunk.

### 6.2 Meshes, buffers, batching
- **One grass mesh per chunk** (a separate entity, like the terrain chunk entity) with **one shared `GrassMaterial` instance**. Bevy's mesh allocator puts all grass meshes (same vertex layout) in shared slabs; batch set key = (pipeline, draw function, material bind group, slabs) → **all grass chunks in one multi-draw-indirect call per pass**, GPU-culled (`render_pipeline.md` §1.1–1.6) [V-src there]. It adds one batch set to the main pass and one to the prepass; none to shadow passes (not a caster).
- Rejected alternatives:
  - **Bevy's custom-instancing example** (`examples/shader_advanced/custom_shader_instancing.rs`): queues into `Transparent3d` and needs `NoIndirectDrawing` **on the camera** because it uses `draw_indexed` instead of indirect draws [V-src: the example's own comment], which would also turn off indirect drawing for the terrain. Rejected.
  - **One global buffer + compute generation** (bevy_grass-style): no per-chunk meshes and no memory growth, but custom render-graph nodes, our own indirect args, prepass and shadow integration, and maintenance at every Bevy upgrade. Kept as the G5 path if per-chunk meshes are ever measured too costly.
  - **Cards inside the terrain mesh** (cutout bucket): the terrain material has no vertex shader (no wind) and greedy-mesh memory would grow for every streamed chunk. Rejected.
- **Vertex format** [U: design]: the vertex shader needs the root (for per-card wind and fade), the corner, the sprite layer, a seed/rank, the tint and the root AO. Either standard attributes (`POSITION` = root, `UV_0` = corner/v, `UV_1` = layer/seed, `COLOR` = tint + AO: ≈ 44 B per vertex) for the prototype, or a packed custom layout (`POSITION` f32x3 + one `Uint32` + `Unorm8x4` = 20 B) through `MaterialExtension::specialize` and `MeshVertexAttribute::new` (pattern of `examples/shader_advanced/custom_vertex_attribute.rs`) [V-src for the API].
- **Bounds**: if `POSITION` holds roots, Bevy's automatic `Aabb` is flat and chunks would be culled while their cards are still on screen; insert the chunk's `Aabb` (chunk box + card height + max wind offset) and `NoAutoAabb` (`render_pipeline.md` §1.3) [V-src there].
- **Shaders** (all embedded like `terrain.wesl`): `MaterialExtension` exposes `vertex_shader`, `fragment_shader`, `prepass_vertex_shader`, `prepass_fragment_shader`, `enable_prepass`, `enable_shadows`, `alpha_mode`, `specialize` (`bevy_pbr-0.20.1/src/extended_material.rs`) [V-src]. The prepass vertex shader must apply the **same** wind/interaction/fade displacement (shared WESL function) and the prepass fragment must sample the array and discard, otherwise the depth prepass holds solid, unmoving quads.
- **Phase order**: `AlphaMask3d` is drawn in the same `main_opaque_pass_3d` render pass, right after `Opaque3d` (`bevy_core_pipeline-0.20.1/src/core_3d/main_opaque_pass_3d_node.rs`) [V-src]: terrain first, so grass hidden behind terrain is early-Z rejected; the GPU timing `render/main_opaque_pass_3d/elapsed_gpu` includes both, so grass cost is measured by toggling grass (paired runs).

### 6.3 Lifecycle: streaming, radius, edits
- The async mesh task returns, besides the terrain mesh, the chunk's **site list** (≈ 8 B per site, ≤ 8 KB per chunk; most chunks have none) kept in a `GrassSites` map [U: design]. Cheap to keep for every loaded chunk.
- A `GrassField` system builds (async, budgeted like uploads) the grass mesh of chunks entering `fade_end + margin` around the camera from their stored sites, nearest first, and despawns those leaving `fade_end + 2 × margin` (hysteresis). A mesh appearing beyond `fade_end` is invisible (shrunk), so late builds never pop.
- **Edits**: `remesh_now` already remeshes the edited chunk and its neighbours synchronously; it also rebuilds their sites and, for chunks in range, their grass meshes in the same scope, so a placed block removes the grass under it in the same frame and a broken one removes its cards [U: design, consistent with `crates/game_client/AGENTS.md`]. Unload: drop sites and grass mesh with the chunk.
- **Settings** (a `GrassSettings` resource with documented `Default`, overridden by `client.ron` since C5, never a tunable `const`, INV-22): `enabled`, `distance` (fade end, blocks), `density` (0–1, rank thinning), `wind` (strength multiplier), `interaction` (off / list / trails), `quality` tier. A change of `distance` only changes the build radius; `density` and `wind` are uniforms (no rebuild).
- **Content** (client appearance, ADR 0022 "appearance is client-side, texture packs override"): a `cover` field in `assets/blocks/grass.ron` [U: proposed syntax]:
  ```ron
  cover: (
      sprites: ["short_grass"],       // texture names, cutout layers of the array
      cards_per_block: 3,
      height: (0.35, 0.6),            // blocks, random per card
      gradient: (base: 0.5, tip: 1.1, tip_warmth: "#20140000"),
      wind_response: 1.0,
  ),
  ```
  validated like the rest (`AppearanceEntry`, unknown names reported with file and line). Plant blocks (`short_grass`, flowers; stage F) should share the same material and shaders, so they sway and bend like the cover: that is a fourth bucket (**"foliage": cutout + wind vertex shader**) next to ADR 0022's opaque/cutout/translucent, hence an **ADR 0022 amendment** to decide.
- **Debug**: an F3 chord to toggle grass (2 and 3 are reserved; e.g. F3+V, binding in `DebugSettings`), diagnostics `client/grass/chunks`, `client/grass/cards`, `client/grass/build_ms`, the same values in the F3 overlay and `game/status` through `status::StatusSource::gather` (client rule), and a `cargo xtask fly-bench --compare` run with grass on/off.
- **Fairness** [U]: grass is client-only, so a player can turn it off. Keep the cover low (≤ ≈ 0.6 block) so it never hides players, items or ore; anything that must conceal is a gameplay feature on the server, not this.

## 7. Cost estimates [U: arithmetic, to be measured]

Assumptions: 1 card = 4 vertices + 6 indices; 3–4 cards per grass top; flat meadow (worst case: every block in the disc is a grass site).

| | Prototype layout (≈ 44 B/vertex, `u32` indices) | Packed (20 B/vertex, `u16` indices) |
|---|---|---|
| Per card | 200 B | 92 B |
| Full grass chunk, 4 cards × 1024 tops (16,384 vertices) | ≈ 820 KB | ≈ 377 KB |
| Radius 48 blocks: 7,238 tops, 28,952 cards | 116 k vertices, 58 k triangles, ≈ 5.8 MB | ≈ 2.7 MB |
| Radius 64 blocks: 12,868 tops, 51,472 cards | 206 k vertices, 103 k triangles, ≈ 10.3 MB | ≈ 4.7 MB |

- Vertex work: +14 % (r = 48) to +26 % (r = 64) of today's 0.80 M terrain vertices in the worst case, less after frustum culling. Not a concern.
- **Pixels are the cost**: alpha-tested cards near the camera overlap; bevy_grass measured grass as pixel-bound and lighting as half of it [V-web]. Our toon shading is cheaper than PBR [U]. Budget target: ≤ 0.5 ms GPU on the dev machine at r = 48 [U: to measure with `RenderDiagnosticsPlugin` on/off pairs]; levers: fewer, larger cards near the camera, card height, MSAA level, `AlphaToCoverage` vs `Mask`, depth prepass.
- CPU: building a chunk's cards is a loop over ≤ 1024 sites (well under a millisecond, off the main thread) [U].
- For scale: A+ Grass LOD0 patch = 21 quads; GPU Gems clusters = 3 quads; Veloren sprites are voxel models (more vertices than cards).

## 8. Recommendation, staged plan, risks

### 8.1 Recommendation
Build a **per-chunk sprite-card grass cover** with one shared `GrassMaterial` (Mask, custom vertex + prepass shaders), client-only, generated from chunk data in the existing mesh task, within a settings-driven radius, receiving but not casting shadows; colour matched to the grass top; two-noise world-space wind; interactor list first, trail texture second. Use bevy_grass, Veloren, GPU Gems ch. 7 and the Tsushima tricks as references. This keeps the terrain's batching intact (one extra batch set), needs no render-graph code, no network, no server, and maps every A+ Grass feature except the placement brush (replaced by data rules).

### 8.2 Staged plan (each step one focused PR with before/after screenshots and a fly-bench pair)
| Step | Content | Decision needed |
|---|---|---|
| G0 | Look-dev spike behind a debug flag: static cards on grass tops with `short_grass`, `GrassMaterial` with custom vertex/prepass shaders, colour matched to the top; GPU cost on/off; optional throwaway bevy_grass comparison | Cards vs blades look (owner) |
| G1 | Production shape: sites from the mesh task, `GrassField` build/despawn radius with hysteresis, edits via `remesh_now`, `Aabb`, `NotShadowCaster`, per-vertex shrink fade, rank thinning, `GrassSettings` defaults, F3 toggle, diagnostics; tests: site extraction (air above, chunk top layer, water, edits), pinned position hash table checked against the shader (as `material.rs` does) | ADR 0022 amendment (foliage bucket, `cover` field) |
| G2 | Wind (gust + sway, own wrapped time), perspective lean, toon module shared with terrain (with P7), tip glow, coverage-preserving alpha mips | Art values |
| G3 | Interaction v1 (interactor uniform list), then v2 trail texture with accumulation/recovery | Trails worth it? |
| G4 | Content: `cover` in appearance files, validation, more sprites/flowers; plant blocks (stage F) in the foliage bucket | — |
| G5 | Only if measured: packed vertex, density LOD meshes, `AlphaToCoverage`, near-cascade shadow casting, GPU-generated path | — |

### 8.3 Risks
- **Fill rate / overdraw** of alpha-tested cards (main risk): measure early (G0), tune card count/size near the camera.
- **Outlines** (P7): dense cards create depth/normal edges everywhere. Options: write the up normal into the normal prepass so normal edges vanish, tune depth thresholds, or keep grass out of the prepass (`enable_prepass() = false`), in which case the outline pass may draw terrain edges *over* grass pixels [U: prototype with P7].
- **Prepass consistency**: wind displacement must be identical in main and prepass shaders (one shared function), or depth fights and holes appear.
- **Alpha mip thinning** at distance (fix in the mip builder).
- **Colour mismatch** with the grass top (sprite twice as bright as the top today) and later with biome blending: one screenshot check per palette change.
- **Hourly time wrap** of `globals.time`: own wrapped time.
- **Bevy upgrades**: custom vertex/prepass shaders import Bevy WESL modules (`mesh_functions`, prepass io) that change between minors; far less exposure than a render-graph integration, but listed in the `bevy-upgrade` checklist.
- **Chunk streaming pops**: avoided by building beyond the fade end; verify while flying fast (fly-bench).
- **Gameplay leakage**: low cover only; nothing gameplay-relevant in a client-only visual.

## 9. Sources

Repository [V-repo]: `AGENTS.md`; `crates/game_client/AGENTS.md`; `docs/adr/0022-block-appearance.md`; `docs/adr/0019-teinte-des-biomes.md`; `docs/specs/0020-configuration.md`; `crates/game_client/src/terrain/{material.rs, chunks.rs, meshing.rs, terrain.wesl}`; `reports/Rendering performance.md`; `research_notes/Rendering performance/render_pipeline.md`; `.agents/skills/toon-rendering/SKILL.md`; `content/core/assets/blocks/grass.ron`; `content/core/assets/textures/blocks/{short_grass,grass_top}.png` (measured with Pillow).

Bevy 0.20.1 / wgpu 30 sources [V-src]: `bevy-0.20.1/examples/shader_advanced/{custom_shader_instancing.rs, custom_vertex_attribute.rs, mesh_shader_intro.rs, compute_mesh.rs}`, `examples/shader/{automatic_instancing.rs, storage_buffer.rs, gpu_component_array_buffer.rs}`; `bevy_pbr-0.20.1/src/{extended_material.rs, material.rs, render/mesh.rs, render/mesh_functions.wesl, prepass/mod.rs}`; `bevy_camera-0.20.1/src/visibility/range.rs`; `bevy_core_pipeline-0.20.1/src/core_3d/main_opaque_pass_3d_node.rs`; `bevy_render-0.20.1/src/{globals.rs, storage.rs, texture/gpu_image.rs}`; `bevy_time-0.20.1/src/time.rs`; `bevy_light-0.20.1/src/lib.rs`; `wgpu-types-30.0.2/src/{binding.rs, features.rs}`.

Web [V-web unless marked]:
- A+ Grass: [itch.io](https://4ydam.itch.io/unity-a-grass-shader), [overview](https://4ydam.com/assets/a+grass/overview/), [technical](https://4ydam.com/assets/a+grass/technical/), [interactivity](https://4ydam.com/assets/a+grass/interactivity/), [devlog 1.2.0](https://4ydam.itch.io/unity-a-grass-shader/devlog/1636322/version-120), [Unity Asset Store](https://assetstore.unity.com/packages/package/369444).
- bevy_grass: [repo](https://github.com/GEMI/bevy-grass), docs at tag v0.20.6 ([design](https://github.com/GEMI/bevy-grass/blob/v0.20.6/docs/design.md), [terrain](https://github.com/GEMI/bevy-grass/blob/v0.20.6/docs/terrain.md), [rendering](https://github.com/GEMI/bevy-grass/blob/v0.20.6/docs/rendering.md), [trampling](https://github.com/GEMI/bevy-grass/blob/v0.20.6/docs/trampling.md), [performance](https://github.com/GEMI/bevy-grass/blob/v0.20.6/docs/performance.md), [roadmap](https://github.com/GEMI/bevy-grass/blob/v0.20.6/docs/roadmap.md)); [live demo](https://gemi.github.io/bevy-grass/) (not run).
- Other crates: [bevy_feronia](https://github.com/NicoZweifel/bevy_feronia), [warbler_grass](https://github.com/EmiOnGit/warbler_grass), [feathrise_runtime](https://github.com/feathrise/feathrise_runtime); crates.io API `https://crates.io/api/v1/crates/<name>`.
- Techniques: [GPU Gems 1 ch. 7](https://developer.nvidia.com/gpugems/gpugems/part-i-natural-effects/chapter-7-rendering-countless-blades-waving-grass); [GPU Gems 2 ch. 1](https://developer.nvidia.com/gpugems/GPUGems2/gpugems2_chapter01.html) (batched grass billboards, not read in full [U]); [GPUOpen mesh-shader grass](https://gpuopen.com/learn/mesh_shaders/mesh_shaders-procedural_grass_rendering/); [Acerola Grass](https://github.com/GarrettGunnell/Grass); [Acerola Shell-Texturing](https://github.com/GarrettGunnell/Shell-Texturing); [80.lv shell texturing](https://80.lv/articles/classic-video-games-trick-for-rendering-grass-fur/); [Jahrmann & Wimmer 2013](https://www.cg.tuwien.ac.at/research/publications/2013/JAHRMANN-2013-IGR/JAHRMANN-2013-IGR-paper.pdf) (not read [U]); [lisyarus on alpha-tested mips](https://lisyarus.github.io/blog/posts/exploring-ways-to-mipmap-alpha-tested-textures.html); [Ben Golus, alpha to coverage](https://bgolus.medium.com/anti-aliased-alpha-test-the-esoteric-alpha-to-coverage-8b177335ae4f) (via secondary quotes [U]).
- Ghost of Tsushima: [talk video](https://www.youtube.com/watch?v=Ibe1JBF5i5Y), [GDC Vault](https://gdcvault.com/play/1027214/contactUs) (gated), [2Retr0/GodotGrass](https://github.com/2Retr0/GodotGrass), [Cain Rademan Unity-Grass](https://cainrademan.github.io/Unity-Grass/), [SimonDev, How do Major Video Games Render Grass?](https://www.youtube.com/watch?v=bp7REZBV4P4) (not watched [U]).
- Stylized lighting threads: [Godot billboard lighting](https://forum.godotengine.org/t/lighting-issues-when-billboarding-mesh-with-shader/3201), [Unreal BotW grass style](https://forums.unrealengine.com/t/botw-grass-style/437647) (community, BotW internals unverified [U]).
- Voxel games: Veloren [`sprite-vert.glsl`](https://gitlab.com/veloren/veloren/-/raw/master/assets/voxygen/shaders/sprite-vert.glsl), [`scene/terrain/mod.rs`](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/terrain/mod.rs), [adding sprites](https://book.veloren.net/contributors/guides/adding-sprites/guide.html); Vintage Story [`EnumWindBitMode`](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.EnumWindBitMode.html); Minecraft [Biome tint](https://minecraft.wiki/w/Biome), [Shrimple shader](https://github.com/Null-MC/Shrimple).
