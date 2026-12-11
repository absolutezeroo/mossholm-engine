# Caves beyond generation: darkness, light, rendering, readability and design

Scope: what caves require once the carving exists, for a stylized (toon, low-poly voxel) online
RPG on Bevy 0.20, 32³ chunks streamed in a cylinder, authoritative server. Research date
2026-12-11. Bevy facts were checked against the **bevy_render / bevy_pbr / bevy_light /
bevy_core_pipeline 0.20.1 sources in the local cargo registry**
(`C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`), cited as "local
0.20.1 source" with the file path. Web pages are cited by URL. Older information is marked
with its date.

## Darkness: how voxel games light caves, and what to do before B4

### Takeaway
The working pattern in Minecraft, Vintage Story, Luanti-like engines and Foundry is the same:
two scalar channels per block (sky light, block light), a flood fill that drops by 1 per block,
sky light passing straight down undiminished, and the final brightness = max of the two, with
sky scaled by the time of day. Caves are dark *because sky light cannot reach them*; a game
that only has global ambient light gets caves lit at noon (Foundry's documented bug). Before
B4 exists, any "cave darkness" must approximate sky reachability; pure depth falloff is the
cheapest stand-in but is wrong at cave mouths, under overhangs and in deep open pits.

### Cited Findings
- Minecraft: 16 levels (0 to 15), two types, sky light and block light; the client's light is
  `max(sky, block)`. Block light floods out from emitters and "decreases by one for each meter
  (block) of taxicab distance from the light source" (a level-14 torch gives 13 to adjacent
  blocks, 12 diagonally). — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)
- Minecraft sky light: blocks with a vertical view of the sky get 15; level 15 passes straight
  **down** through transparent blocks unchanged and only drops by 1 when spreading sideways or
  up; opaque blocks stop it; sky light itself does not drop at night (the *internal* sky light
  is scaled instead: 15 at clear noon, 12 in rain, 10 in a thunderstorm, 4 at midnight). —
  [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)
- Minecraft filters: in Java, water, ice, leaves, cobweb, slime/honey and others reduce sky
  light by 1 and do not affect block light; Bedrock uses per-block amounts (leaves 2, water 1,
  anvil 3). Some blocks have directional opacity (slabs, stairs, dirt paths block downward
  spread only). — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)
- Minecraft emitters are data per block (beacon 15, glow-berry cave vines 14, lit furnace 13,
  nether portal 11, crying obsidian 10, enchanting table 7). — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)
- Minecraft rendered brightness is not linear in level: at the lowest brightness setting, full
  daylight is about 98 %, night about 17 % (blue-shaded) and full darkness about 5 % in the
  Overworld; the Nether's full darkness is about 25 %, the End's about 28 %. In Java Alpha each
  level was 80 % of the one above. Terrain faces also get fixed directional shading (up 100 %,
  down 50 %, east/west 60 %, north/south 80 %). — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)
- Minecraft (Java 1.18) and Bedrock 1.17.20.22 changed hostile spawning to require **block light
  0** (and internal sky light at most 7): any torch now makes an area safe. — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light); [Caves & Cliffs Update](https://minecraft.wiki/w/Caves_and_Cliffs_Update) ("The light level spawn rate of monsters had been decreased to 0")
- Light engine cost (Minecraft, server side): Starlight (Spottedleaf) was written because the
  vanilla light engine was the bottleneck on large dedicated servers, especially chunk
  generation; it stores light sections alongside chunk objects so light can run in parallel with
  generation. By 1.20 the author's own LightBench found vanilla and Starlight "close enough" on
  generation and judged block break/place light times unlikely to affect client FPS. Starlight
  is unmaintained since 2024-03-08 and lives on in Moonrise; ScalableLux states vanilla lighting
  "is still a bottleneck for high-performance chunk generation". — [Starlight GitHub](https://github.com/PaperMC/Starlight); [Starlight on Modrinth](https://www.modrinth.com/mod/starlight); [ScalableLux](https://www.github.com/RelativityMC/ScalableLux)
- Vintage Story: sunlight and block light are separate channels (block light is constant while
  sunlight follows the day cycle), block light falls off by 1 per block, lights carry an HSV
  value (coloured light); sunlight levels are also used in rendering (a mod notes fog fades from
  sunlight level 12 down to 0). These are forum/mod-page statements, not an official technical
  write-up. — [VS forum, questions about lighting](https://www.vintagestory.at/forums/topic/5611-questions-about-lighting); [VS forum, coloured lighting](https://www.vintagestory.at/forums/topic/1838-stained-glass-colored-lighting); [Transmittance mod](https://mods.vintagestory.at/transmittance)
- Veloren (client, Voxygen): the terrain mesher returns a `light_map` and a `glow_map` per chunk
  (functions world position -> light), computed on a mesh worker thread from the chunk plus a
  one-block margin of its neighbours ("like ambient occlusion and edge elision"); glow falls off
  as `sqrt(level - manhattan_distance)`; a block edit that adds/removes a glowing block forces
  remeshing of neighbours within `MAX_LIGHT_DIST` ("a lighting recalculation proportional to its
  glow radius"), and an edit can change "the way that sunlight propagates into the cavity";
  a TODO admits sprite lighting is wrong on chunk borders. — [Veloren voxygen terrain/mod.rs](https://docs.veloren.net/src/veloren_voxygen/scene/terrain/mod.rs.html)
- Foundry (Unity, 2021-02-21, older): ambient light was global, so "the day/night cycle leaked
  into the caves". Fix: custom per-chunk (32×32×256) voxel light propagation in native C++;
  every block starts black, a vertical ray from the sky marks reached blocks with full sun,
  sunlight then "bleeds" into unexposed neighbours, dimming to black; player lights use the same
  propagation and do not follow time of day; two values per block (sun, custom); uploaded as a
  sliding-window 3D texture sampled in the deferred lighting pass. "Caves are finally dark!" —
  [Foundry Dev Blog #17](https://www.paradoxinteractive.com/games/foundry/news/dev-blog-17-new-lighting-system-and-art-backlog)
- Bevy 0.20 `AmbientLight` is now a **camera component** overriding the global default
  (`GlobalAmbientLight`): "It can be added to a camera to override `GlobalAmbientLight`";
  fields `color`, `brightness` (cd/m², default 80), `affects_lightmapped_meshes`. — local 0.20.1
  source, `bevy_light-0.20.1/src/ambient_light.rs`
- Bevy 0.20 clustered forward lights: `MAX_UNIFORM_BUFFER_CLUSTERABLE_OBJECTS = 204` (the
  uniform-buffer fallback; storage buffers are used where the device supports 3 read-only
  storage buffers). — local 0.20.1 source, `bevy_pbr-0.20.1/src/cluster/mod.rs`

### Inferences
- **Our B4 split ("block light on the client, sky light from the server") matches the
  pattern**: block light is a local function of emitters (Veloren and Minecraft compute it near
  the mesher), whereas sky light depends on the whole column above, which the client may not
  have loaded (the streaming cylinder has a vertical extent). A server-provided per-column
  "highest opaque block" heightmap (or the server's sky light) is what lets the client know a
  carved void is covered. Veloren's "light = 1.0 when the chunk isn't loaded" default shows the
  failure mode if the client guesses.
- Edit cost is bounded by the max light level: a 15-level fill touches at most a 31-block
  diamond, i.e. at most the edited chunk and its 26 neighbours with 32³ chunks (one neighbour
  ring, since 15 < 32). Sky light is the expensive case: removing one roof block can relight a
  whole column down to the cave floor (Veloren's "cavity" comment), which is why Minecraft-scale
  servers found light to be a generation bottleneck.
- **Interim approaches before B4**, ordered by honesty:
  1. *Per-vertex sky visibility baked by the mesher* (a cheap, chunk-local "sky light lite"):
     for each emitted face, test whether the block column above the face is open up to the top
     of the meshed volume (34³ with borders). Wrong across chunk tops without a heightmap, so it
     needs at least a server heightmap per column; once that exists it is most of B4's sky half.
  2. *Depth below the surface heightmap* (`surface_y(x,z) - y`) → ambient multiplier and fog
     colour in the shader. Works at zero storage if the client knows the column's surface
     height. Pitfalls: a deep ravine open to the sky goes dark at noon; a cave just under the
     surface stays bright; cave mouths get a hard band; overhangs and floating islands are
     wrong. Fine as a *grade* (colour/fog), poor as *light*.
  3. *Camera-based darkening*: Bevy 0.20's per-camera `AmbientLight` plus `DistanceFog` lerped
     by "is the camera underground" (camera below its column's surface by N blocks). Cheap and
     moody, but everything on screen darkens together, so a player inside a cave looking out at a
     sunny entrance sees the entrance wrongly dim.
  4. *Voxel AO only*: AO already darkens corners but cannot darken an open cavern; it is not a
     substitute.
  The directional sun shadow map also does not solve it: cascades cover limited distance and
  depth, and the toon shadow band is "ambient × shadow_tint" (toon-rendering skill), so a cave in
  shadow still gets the full ambient term. Ambient must be modulated per fragment by some
  sky-visibility value for caves to be dark.
- Brightness mapping matters as much as propagation: Minecraft's 5 % floor in full darkness and
  non-linear curve are deliberate. For a toon look the floor should be a tinted colour (cool
  blue/purple, matching the skill's "shadow is tinted, never black"), not a black level.

### Gaps
- Minecraft's storage layout (one 2048-byte nibble array per 16³ section per channel, sent in
  the chunk packet) is well known but was not confirmed from a fetched page here.
- No official technical write-up found for Vintage Story's, Hytale's or Teardown's light engines
  (Teardown is believed to use per-object voxel volumes with ray-marched lighting; unverified).
- Luanti's light documentation page could not be fetched (docs.luanti.org returned an empty
  redirect body).
- No measured numbers found for flood-fill cost per edit in a 32³-chunk engine; would need our
  own benchmark.

## Stylized/toon caves: keeping them readable

### Takeaway
Stylized games keep caves readable by making darkness *shallow* ("a step above complete
darkness"), letting light sources and emissive materials (ores, plants, crystals) carry the
image, and using colour and sound rather than realism. Fully dark caves draw accessibility
complaints even in games built around darkness (Deep Rock Galactic). Little primary material
exists on Dungeons/Trove/Cube World cave grading; most guidance here is inference from our
toon model plus DRG.

### Cited Findings
- Deep Rock Galactic (procedural caves, Unreal): "all our levels are procedurally generated", so
  baked lighting is unavailable (Robert Friis, Ghost Ship Games). — [Unreal Engine developer interview](https://www.unrealengine.com/en-US/developer-interviews/guns-gold-and-glory-in-the-caverns-of-deep-rock-galactic)
- DRG flashlights and flares cast no shadows by design ("gets chaotic real fast … to keep the
  aesthetics"), and lighting is meant to be "a step above complete darkness" (relayed developer
  post; author role not confirmed, treat as second-hand). — [devtrackers.gg](https://devtrackers.gg/deep-rock-galactic/p/0bd9f650-all-my-issues-with-drg-flashlight-short-video-comparison-and-analysis)
- DRG reception: flares are "the star of the show", but shifting light sources make it "easy to
  get lost" and darkness "can become tiresome over time" (Game Informer); mineral surfaces catch
  the light at readable angles and sound acts as "a second pair of eyes" (GameGeeker). — [Game Informer review](https://www.gameinformer.com/review/deep-rock-galactic/deep-rock-galactic-review-off-to-work-we-go); [GameGeeker review](https://gamegeeker.com/games/deep-rock-galactic-548430/review?market=DE)
- DRG accessibility: players ask for fullbright modes (2022) and for an option to disable
  volumetric fog (2024). — [Steam thread](https://steamcommunity.com/app/548430/discussions/1/5294572213361961839); [Steam thread](https://steamcommunity.com/app/548430/discussions/3/4406291673457404886)
- Minecraft keeps even full darkness at about 5 % brightness and tints night blue; Vibrant
  Visuals (2025) adds a separate gamma option with a wider range. — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)
- Minecraft 1.18 lush caves use glow berries (cave vines with berries emit 14) as built-in cave
  light: an emissive plant as a biome feature. — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light); [Caves & Cliffs Update](https://minecraft.wiki/w/Caves_and_Cliffs_Update)
- Hytale (early access since 2026-01-13): players can carry a torch in hand to light caves
  without placing it (secondary guide; no official Hypixel lighting post found). — [Escapist](https://www.escapistmagazine.com/hytale-release-date-platforms-explained/); [Insider Gaming](https://insider-gaming.com/hytale-early-access-release-date/)

### Inferences
- Map the light value onto the **existing toon model** rather than adding a new one:
  `toon_shade` already has an ambient/shadow band (ambient × `shadow_tint`, resaturated) and a
  lit band from the sun. Sky light should scale the sun and sky-ambient terms; block light
  should add a *warm* band of its own (torch colour) quantized with the same `toon_band`, so a
  torch-lit wall reads as 2–3 flat bands, not a smooth gradient. The darkness floor should be a
  `ToonSettings` colour (tunable, INV-22), not zero.
- **Colour grading by depth** is the cheapest identity tool: fog colour and the shadow tint
  lerp from surface sky colours to a per-cave-biome tint (data in the worldgen/biome pack:
  e.g. teal for lush, amber for dripstone-like, violet for deep). Bevy's `DistanceFog` is per
  camera; underground, a short dense fog both sets mood and hides the reduced view distance.
- **Emissive features carry readability** (glowing ores, mushrooms, crystals): an emissive
  term in the terrain material bypasses lighting, gives landmarks and makes ore a visible
  reward. This is data per block (a `light_emission` property feeding both B4 propagation and
  the shader), so B1/B4 should define it once.
- Rim light and outlines help in darkness: the outline post-process works on depth/normals, so
  silhouettes survive low light; the rim term is "on the lit side" only, so in pure darkness the
  player loses it. A small view-attached rim/fill (or a held-light point light) keeps
  characters and mobs readable.
- Carried lights: a held torch as a Bevy `PointLight` per player is affordable for a handful of
  visible players (clustered forward, limit 204 in the uniform fallback), but shadows from many
  point lights are costly; DRG's "no shadows on carried lights" is a reasonable precedent.
  Torches *placed in the world* belong to the voxel block light, not to Bevy lights.

### Gaps
- No primary sources found on cave grading in Minecraft Dungeons, Trove, Cube World, or on
  Zelda-style toon cave lighting; no GDC talk on DRG readability surfaced in searches.
- No official Hytale lighting/cave-darkness post found.

## Rendering cost: cave culling and GPU occlusion culling in Bevy 0.20

### Takeaway
Caves turn a heightfield world into one where most loaded chunk geometry is hidden behind rock;
the standard answer is Tommaso Checchi's per-chunk face-connectivity graph walked by a BFS away
from the camera (Minecraft since 2014, refined by Sodium). It culls 50–99 % of geometry and
costs 15 bits per chunk. Bevy 0.20.1 also ships GPU two-phase occlusion culling (no longer under
an `experimental` module, though the depth-pyramid builder still is); it needs a depth prepass,
which our outline post-process already enables.

### Cited Findings
- Advanced cave culling (Tommaso Checchi, 2014-08-31, older but still the basis): each 16³
  section stores which pairs of its 6 faces connect through non-opaque space, "just 15 bits in
  each chunk"; built by flood-filling from each non-opaque block and connecting every face the
  fill exits through; rebuilt when an opaque block changes; rebuild about 0.1–0.2 ms, run in the
  background. Culling ratios "from 50% to 99%"; before it, with caves on, "even the latest iPad
  Mini Retina couldn't manage to render above 40 fps"; the earlier wall-opacity test culled
  "only about 1 in 100 chunks". — [Checchi, Advanced Cave Culling Algorithm](https://tomcc.github.io/2014/08/31/visibility-1.html)
- Traversal (Ryan Hitchman, 2025-11-03): BFS from the camera section, only stepping away from
  the camera (positive octant after reflection), recording entry faces and using an
  `outgoingForIncoming` table; a section is drawn if reachable and in the frustum. Known false
  visibility: the "ravine problem" (hooked paths down holes into caves light could not reach).
  Sodium adds angle refinement (about 11 % more sections culled) and frustum clamping (5–25 %
  more culled, ~60 ns per BFS step, ~0.5 ms per 8,000 sections). The author reports a vanilla
  1.21.10 bug with false *occlusions* (holes in the world) that Sodium does not show. — [cod.ifies.com, voxel visibility](https://cod.ifies.com/voxel-visibility)
- Sodium: 0.5.4 made occlusion culling "25-45% faster"; Sodium 0.9.1 (for Minecraft 26.1.2)
  introduced asynchronous occlusion culling. Mojang bug MC-70850 records occlusion culling
  occasionally failing to show chunks that should be visible. — [Sodium on Modrinth](https://modrinth.com/mod/sodium/version/vf7UgZpC); [Sodium releases](https://github.com/jellysquid3/sodium-fabric/releases); [MC-70850](https://bugs.mojang.com/browse/MC-70850)
- Bevy 0.20.1 `OcclusionCulling` lives at `bevy_render::occlusion_culling` (in 0.17/0.18 it was
  `bevy::render::experimental::occlusion_culling`); its 0.20.1 doc no longer contains the
  "experimental / known issues" warning. It is disabled by default ("Only enable it if you
  measure it to be a speedup"), requires a `DepthPrepass` (ignored otherwise), is incompatible
  with `DeferredPrepass`, and is two-phase: an early depth prepass of last frame's visible
  meshes, a hierarchical Z pyramid, bounding-box tests, a late prepass for the rest; no baking,
  dynamic objects can occlude. — local 0.20.1 source, `bevy_render-0.20.1/src/occlusion_culling/mod.rs`; for the older status: [docs.rs bevy 0.18.1 render::experimental](https://docs.rs/bevy/0.18.1/bevy/render/experimental/)
- The hierarchical-Z generation is still in `bevy_core_pipeline::mip_generation::experimental::depth`
  ("The experimental shader that downsamples depth") in 0.20.1. The original PR (#17413,
  2025-01) marked the feature experimental because of precision issues downsampling
  non-power-of-two depth buffers that could, rarely, cull visible objects, with a planned move to
  an SPD-based Hi-Z. — local 0.20.1 source, `bevy_core_pipeline-0.20.1/src/mip_generation/mod.rs`; [bevy PR #17413](https://github.onedrive11.workers.dev/bevyengine/bevy/pull/17413) (mirror)
- GPU occlusion culling is wired through GPU preprocessing (`enable_gpu_occlusion_culling`,
  per-view work-item buffers in `batching/gpu_preprocessing.rs`), i.e. it runs on the
  GPU-driven path. — local 0.20.1 source, `bevy_render-0.20.1/src/batching/gpu_preprocessing.rs`

### Inferences
- The project's toon-rendering skill still says two-phase occlusion culling is "experimental":
  in 0.20.1 the component left the `experimental` module, but the Hi-Z builder did not. Whether
  the rare false-cull issue was fixed (SPD Hi-Z) is **unverified**; treat it as "stable API,
  measure and watch for popping".
- The two techniques are complementary, not alternatives: the connectivity BFS is CPU-side,
  coarse, conservative and cheap, and also tells *which chunks to keep meshed and uploaded*;
  GPU occlusion only skips draws of meshes already resident. P8 should do the BFS (32³ chunks:
  15 bits each, recomputed in the existing async mesher job when a chunk's opacity changes) and
  measure `OcclusionCulling` separately, since our outlines already pay for `DepthPrepass` when
  enabled.
- 32³ chunks make each BFS node coarser than Minecraft's 16³: fewer nodes (cheaper walk) but a
  single cave tunnel crossing a chunk connects more faces, so culling is less precise. Per-chunk
  graphs can be extended to 2×2×2 sub-cells if measurements show leakage.
- Underground, the frustum still contains the whole far field above and around; without
  connectivity culling the GPU draws every surface chunk *behind* the rock (overdraw, vertex
  work). Hitchman's ravine problem matters for us: open ravines and sinkholes are common in
  noise caves.
- View distance underground can drop (e.g. fog closes in) to cut work, but the BFS already
  discards most of it; dropping view distance is a visual choice, not a requirement.

### Gaps
- Bevy 0.20 release notes were not fetched; whether 0.20 changed occlusion culling quality
  (SPD Hi-Z) is not confirmed beyond the module move.
- No published numbers found for GPU occlusion culling on voxel terrain in Bevy.
- Sodium's own graph-search code was not read (only changelogs and a third-party write-up).

## Server and network: streaming and interest management underground

### Takeaway
Caves change chunk contents more than streaming rules: surface-only worlds compress many
chunks to `Uniform` (all stone or all air) while carved chunks become paletted and larger.
Little public material exists on "vertical interest" in voxel MMOs; the evidence is indirect
(light depends on the column above; light engines bottleneck generation).

### Cited Findings
- Light propagation competes with world generation on servers; Starlight was written to remove
  the light engine as the large-server bottleneck, and its design stores light with chunk
  sections so generation and lighting can run in parallel. — [Starlight GitHub](https://github.com/PaperMC/Starlight); [ScalableLux](https://www.github.com/RelativityMC/ScalableLux)
- Sky light depends on every block above in the column (sky light passes straight down until an
  opaque block). — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)
- Foundry's light map follows the player as a sliding window, so lighting state exists only
  around the player. — [Foundry Dev Blog #17](https://www.paradoxinteractive.com/games/foundry/news/dev-blog-17-new-lighting-system-and-art-backlog)

### Inferences
- If the server sends sky light (B4 plan), it must have the full column above a chunk to compute
  it, which interacts with the persistence and generation pipeline (S4b acquires one chunk per
  request). A per-column surface heightmap (one `i32` per column, 4 KiB per 32×32 chunk
  column) is a cheap message that gives the client both a depth grade for caves and the input
  for client-side sky light within loaded chunks; it doubles as P8's far-field LOD source
  (ROADMAP P8 already mentions "server heightfield tiles").
- Underground, the streaming cylinder's vertical half-height becomes the binding constraint:
  a player 60 blocks down in a large cavern needs chunks below as much as around; a cylinder
  centred on the player (not on the surface) already does this. Nothing found suggests
  interest should shrink horizontally underground; but the client can *defer meshing* chunks the
  connectivity BFS proves unreachable, which is where the saving is.
- AOI for entities: rock does not block network interest; a server should not reveal entities
  through walls by design choice only if X-ray cheating matters (ores and players in caves are
  classic X-ray targets). Hiding ore positions from the client is impossible if the client has
  the chunk data; anti-X-ray in Minecraft servers (Paper's ore obfuscation) exists for this
  reason (background knowledge, not fetched: see Gaps).
- Carving raises per-chunk entropy (paletted instead of uniform), so chunk payloads and
  persistence blobs grow; S4b-10 measured about 1 MiB per 10,000 chunks on current worlds
  (ROADMAP), which caves will increase. Measure after the carving pass.

### Gaps
- No source found on vertical interest management in voxel MMOs (Hytale, Vintage Story
  servers).
- Paper's anti-X-ray (ore obfuscation) not fetched; mentioned as background only.
- No numbers found on chunk size growth from cave carving in any engine.

## Design: what makes caves fun and navigable in a sandbox/MMO

### Takeaway
Minecraft 1.18 is the main public case: large noise caves (cheese, spaghetti, noodle),
aquifers and cave biomes (lush, dripstone) with their own blocks and mobs, plus ore placement
tied to depth; feedback split between "magnificent" and "too many holes / too saturated",
and darkness plus many mobs made some players quit mining in large caves. Caves are fun when
they hold motivation (ore, unique biomes), landmarks and light, and frustrating when they are
uniform, everywhere, dark and full of spawns. Instancing versus open world is a live MMO
debate: open caves feel alive but invite blocking and resource camping.

### Cited Findings
- Minecraft 1.18 (Caves & Cliffs Part II, released 2021-11-30): cheese caves ("large sprawling
  caves with stone pillars from top to bottom, and allows for elytra flight"), spaghetti ("long,
  thin caves with smaller aquifers"), noodle ("thinner, and smaller"); aquifers generate water
  deep underground independent of sea level; stone above y=0, deepslate below y=8; lush caves
  under humid biomes (azalea, moss, dripleaf, glow berries, axolotls only there), dripstone caves
  far from oceans (copper ore, giant speleothems); large iron/copper ore veins; the Deep Dark was
  postponed to "The Wild Update" for quality. — [Minecraft Wiki, Caves & Cliffs Update](https://minecraft.wiki/w/Caves_and_Cliffs_Update)
- Mojang's description: cheese caves "like the holes in swiss cheese … often form caverns of
  various size"; aquifers make caves dry, partly flooded or fully flooded; early snapshots used
  aquifers only below y31, which turned noise cave entrances into lakes. — [Minecraft Java 1.18 release notes](https://feedback.minecraft.net/hc/en-us/articles/4415128577293-Minecraft-Java-Edition-1-18); [Caves & Cliffs Part II features](https://www.minecraft.net/article/caves---cliffs-part-ii-the-features)
- Player feedback on 1.18 snapshots (2021): "colossal holes everywhere" would make terrain
  tiresome; caves "very saturated", asking to tune the percentage; later the opposite complaint
  that huge caves became rare after cheese caves were shrunk; complaints about air boxes under
  lakes; "mining in large caves with a lot of monsters" made it impossible for one player;
  others called the caves "HUGE and just magnificent". — [Minecraft feedback thread](https://feedback.minecraft.net/hc/en-us/community/posts/4404932443405/comments/4405093413005); [comment](https://feedback.minecraft.net/hc/en-us/community/posts/4404932443405/comments/4405085470989); [comment](https://feedback.minecraft.net/hc/en-us/community/posts/4404932443405/comments/4405101346957)
- Minecraft's 1.18 spawning change (hostiles need block light 0) makes any placed light a safe
  zone: light becomes the player's tool to claim cave space. — [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)
- DRG: darkness and shifting light make it "easy to get lost"; sound and ore that catches light
  aid orientation. — [Game Informer](https://www.gameinformer.com/review/deep-rock-galactic/deep-rock-galactic-review-off-to-work-we-go); [GameGeeker](https://gamegeeker.com/games/deep-rock-galactic-548430/review?market=DE)
- MMO instancing debate: instancing a cave prevents one player blocking "the only brimstone or
  crystal node for 10 miles" and "people blocking pathways" (Conan Exiles forum proposal);
  open-world advocates value "the impression of a living world" and seeing other players
  (Pantheon forums); hybrids spawn instanced entrances in the open world like resource nodes
  (Ashes of Creation forum) or open hidden sections others can also access. Forum opinion, not
  designer statements. — [Funcom forum](https://forums.funcom.com/t/player-placed-instance-smaller-bases-limits-clutter-longer-decay/172550); [Pantheon forum](https://seforums.pantheonmmo.com/content/forums/topic/10133/instance-vs-open-world/view/page/3); [Ashes forum](https://forums.ashesofcreation.com/discussion/comment/353131); [Pantheon dungeon newsletter](https://pantheonmmo.com/newsletter/_2022/june/pantheon-dungeon)

### Inferences
- **Density is a tunable, not a constant**: the 1.18 feedback oscillated between "too many"
  and "too few" during snapshots. Cave frequency, size per type and the surface-breach
  probability belong in `worldgen.ron` (INV-22), locked per world in `world.ron`.
- **Entrances visible from the surface** are the bridge between overworld and caves: a
  controlled breach rate (some cheese caves and ravines open to the sky) makes caves
  discoverable without "holes everywhere". Aquifer handling decides whether those mouths
  become lakes (the 1.18 snapshot issue).
- **Motivation**: caves need something only they provide. In our roadmap that means ores and
  mining (I1) and cave-biome blocks/plants (G4, emissive plants as light). Without them, caves
  are empty geometry.
- **Navigation aids** that fit an MMO and a toon look: depth-tinted grading (players read depth
  by colour), emissive landmarks (crystal clusters), player-placed lights that persist (block
  light) as breadcrumbs, a depth readout, and later a map. Getting lost is acceptable only
  when lights and landmarks give a way back.
- **Multiplayer**: open-world caves are coherent with a shared voxel world; griefing vectors are
  blocking tunnels, stealing ore, trapping, and removing other players' lights. These need the
  same claim/protection rules as the surface, not cave-specific ones. Instanced caves conflict
  with a persistent editable world (edits inside an instance would not persist for others); if
  dungeons are wanted, they are a separate content type.
- **Danger** needs mobs and spawning rules tied to light (Minecraft's block-light-0 rule), which
  requires B4 and a mob system: neither exists yet.

### Gaps
- No designer-authored source found on why 1.18's cave density was tuned as it was, nor on
  final-release (post-snapshot) reception.
- No sources found on cave wayfinding studies or on cave design in Hytale/Vintage Story from
  their developers.

## Dependencies: what must exist before caves are worth shipping

### Takeaway
Caves without darkness look wrong (Foundry's "caves lit at noon"), and caves without ore, cave
blocks or danger are empty. The defensible order on our roadmap is: carving (generation only,
no exposure to players as a feature) can land early, because it only changes worldgen goldens;
but caves as a *player-facing* feature need B4 sky light (or an interim depth grade) and P8
culling, and become worth exploring only with I1 ores/mining and G4 cave plants.

### Cited Findings
- A light system that does not track sky reachability leaves caves lit during the day; Foundry
  needed a voxel propagation system to make caves dark. — [Foundry Dev Blog #17](https://www.paradoxinteractive.com/games/foundry/news/dev-blog-17-new-lighting-system-and-art-backlog)
- Without cave culling, enabling caves dropped Pocket Edition below 40 fps on then-current
  hardware; culling made caves viable on all phones. — [Checchi 2014](https://tomcc.github.io/2014/08/31/visibility-1.html)
- Minecraft 1.18 shipped caves together with cave biomes, ore veins and the spawning-light rule;
  the Deep Dark was held back rather than shipped incomplete. — [Caves & Cliffs Update](https://minecraft.wiki/w/Caves_and_Cliffs_Update); [Minecraft Wiki, Light](https://minecraft.wiki/w/Light)
- Light changes force neighbour remeshing proportional to the light radius (Veloren), so light
  is coupled to the mesher and to edit handling. — [Veloren terrain/mod.rs](https://docs.veloren.net/src/veloren_voxygen/scene/terrain/mod.rs.html)

### Inferences
- Recommended order against `docs/ROADMAP.md` phase 4:
  1. **Caves (carving)** can proceed independently (roadmap: no dependency), behind a
     `worldgen.ron` switch default-off or at low density, to measure chunk sizes, generation
     cost, mesh counts and streaming. This is engine work, not a player feature.
  2. **P8 cave culling (connectivity graph)** right after carving: caves multiply drawn
     geometry; the graph is computed in the existing async mesher and is independent of light.
     Measure Bevy's `OcclusionCulling` in the same step.
  3. **Interim darkness** (optional, only if caves are visible before B4): server per-column
     heightmap → depth-based ambient/fog grade in `toon_shade`, tunables in `ToonSettings`.
     Keep it replaceable: B4's sky light supersedes it.
  4. **B1 → B3 → B4**: block light emission as a block property (B1 behaviour composition),
     partial shapes affecting opacity (B3: slabs, directional opacity like Minecraft's), then
     light. B4 is the real enabler for dark caves, carried torches as world light, and later
     light-based spawning.
  5. **G4** cave plants (emissive ones as natural light, cave-biome identity) and **I1** ores and
     mining (the reason to go down). Caves become a *feature* here.
  6. Mobs/danger and claims/protection come later (phase 5+), as gameplay.
- The roadmap's ordering already has B4 depend on B3; caves do not need B3 to be carved, but
  cave *light* inherits B3's partial opacity rules, so B4 should be designed with caves as its
  main test scene (deep cavern, ravine, cave mouth, overhang, torch-lit tunnel).
- Write the light ADR (B4) with: two channels, 0–15 or 0–31 levels (32³ chunks could afford
  5 bits), storage per chunk (nibble arrays or palette-compressed), who computes what (client
  block light in the mesher job with a one-chunk border, server sky light or heightmap), the
  edit-cost bound, and the toon mapping curve with a tinted floor.

### Gaps
- No sources compare player retention or satisfaction for caves shipped with versus without
  ores/mobs; the ordering above is reasoned, not measured.
- Whether sky light should come from the server (protocol cost per chunk) or be derived on the
  client from a server heightmap has no published comparison; needs a spike in the B4 ADR.
