# Low poly 3D rendered as pixel art (the "t3ssel8r style"): pipeline, characters, fit for Mossholm, Bevy 0.20

Research date: 2026-12-20. Versions on crates.io and the Bevy tags were read through the crates.io and GitHub APIs on that day. Sources older than 2024 are marked [old]. Mossholm context: Bevy 0.20.1, a toon `ExtendedMaterial` (2-3 light bands, tinted shadow, rim), a depth/normal outline post-process already written (`crates/game_client/src/toon/outline*`, see `.agents/skills/toon-rendering/SKILL.md`), 32x32 block textures (one texel = 1/32 block), 1/32-block voxel characters of about 1000 triangles, a free perspective camera in first and third person.

Note on the primary source: t3ssel8r (the Unity developer who made the style popular, YouTube videos from about 2020) never published a written tutorial or shader code. Every pipeline detail credited to him below comes from people who replicated it, or from his interviews. One replicator says he "didn't offer any tutorial" ([kyriota, 2022, old](https://kyriota.com/2022/08/02/UnityPixelatedArtStyleInURP/)). I could not get a transcript or description of his videos (YouTube pages gave no text).

## 1. What the pipeline does

### Takeaway
The pipeline renders a low-poly 3D scene, usually with an **orthographic** camera, into a low-resolution target. It shades with flat toon bands and draws 1-pixel outlines from depth (silhouettes) and normals (convex-edge highlights). It snaps the camera to a world-space grid one texel wide, then shifts the upscaled image back by the snap error so the motion stays smooth. Stability ("no pixel creep") is only achievable with an orthographic camera. A perspective camera can be pixelated, but it shimmers, unless you use newer research methods (cubemap texel splatting, Project Shadowglass's still-private pipeline).

### Cited Findings
**Low internal resolution, upscaling**
- Common recipe: render the main camera to a downscaled render texture, then "blow that up without any antialiasing" to the target resolution (this is how A Short Hike gets its look, per a write-up that credits Robinson-Yu's GDC 2020 talk) — [j-red, Arcade Flight Sim write-up](https://j-red.github.io/arcadeflight)
- UPixelator (Unity asset): "rendering to a lower resolution render texture and upscaling to fit the screen", with a second camera rendering that output. Set the Game window scale to 1 so pixels map 1:1 — [UPixelator docs](https://github.com/Radivarig/UPixelator_Documentation)
- Holland's Godot replication gives no internal resolution for the scene. The only number he gives, 640x360, comes up in his god-ray cost discussion — [David Holland, 2024-09-24, updated 2025-05-26](https://davidholland.netlify.app/articles/3d-pixel-art-rendering)
- Bevy's official `pixel_grid_snap` example (present at tag v0.20.1, verified) renders to a 160x90 `Image::new_target_texture`, with `Msaa::Off`, `ImagePlugin::default_nearest()`, and `RenderLayers` that separate the pixel layer from the high-res layer — [Bevy v0.20.1 examples/2d/pixel_grid_snap.rs](https://github.com/bevyengine/bevy/blob/v0.20.1/examples/2d/pixel_grid_snap.rs)
- One replicator reads t3ssel8r's look as keeping pixels "moving smoothly in screen rather than making the whole screen low resolution", and suspects a custom render pipeline (an inference, not a confirmed fact) — [kyriota, 2022, old](https://kyriota.com/2022/08/02/UnityPixelatedArtStyleInURP/)

**Orthographic vs perspective, snapping, sub-pixel compensation**
- Holland: "Snap the camera to a view-aligned, texel-sized grid" (this removes pixel creep but makes movement jerky), then "take the render output and shift it back in screen space by the snap error, regaining smooth movement" — [Holland](https://davidholland.netlify.app/articles/3d-pixel-art-rendering)
- A Unity replication's algorithm: project the camera offset onto its own right/up/forward axes, scale right/up to pixel units, `RoundToInt`, convert back. The snapping alone still shows "a slight stuttering effect", so the image goes onto a quad rendered by a second camera with one pixel of margin, offset by the snap difference — [Otavio Peixoto, 3D Pixel Art Renderer (c. 2024)](https://otaviopeixoto1.github.io/portfolio/3DPixelArt)
- UPixelator: "Camera gets snapped to a grid of size of a pixel in world space". The sub-pixel offset is "applied in the game resolution based on the snap position difference". "Only the orthographic camera has the benefit of pixel creep reduction." The asset "is intended to be used with orthographic camera, even though it will pixelize a perspective camera" — [UPixelator docs](https://github.com/Radivarig/UPixelator_Documentation)
- ProPixelizer: "Pixel creep can be removed by aligning objects to the pixels of the screen before rendering them". In perspective, "the object size changes as it moves on the screen", so it cannot be fixed. Moving objects get their own snapping (`ObjectRenderSnapable`, which snaps then restores the transform), with optional angle snapping, applied "only on the root transform" — [ProPixelizer docs, Eliminate pixel creep](https://propixelizer.github.io/docs/usage/eliminate-pixel-creep)
- Ebert (arXiv, March 2026): with orthographic, one snap fixes every pixel because all of them move by the same amount. With perspective, pixels at different depths drift at different rates. Quoting ProPixelizer: "pixel creep can only ever be solved for orthographic projections" — [Ebert, Texel Splatting, arXiv:2603.14587](https://arxiv.org/html/2603.14587v1)
- The UPixelator FAQ also reports flicker on alpha-clipped edges with an orthographic camera, and that screen-space effects (skybox, large patterns) are "fixed in screen space" and therefore wrong — [UPixelator docs](https://github.com/Radivarig/UPixelator_Documentation)

**Perspective stabilization (research and in-progress work)**
- Texel splatting: rasterize the scene into cubemaps (position, normal, material, object id) from a probe origin snapped to a world grid. A compute pass shades each texel (OKLab posterization, outlines from object-id and normal discontinuities), then each texel is "splatted" as a world-space quad. Rotation is stable through cubemap indexing, translation through the grid snap. Three probes are used (eye, grid, previous) with a 4x4 Bayer crossfade. Measured: about 40 fps on an iPhone 15 and under 4 ms on an RTX 4090, at 384² per face. Limits: disocclusion ("a fixed origin cannot see all geometry"), the eye probe that fills it shimmers, animated geometry is listed as future work, and post-splat screen effects stay camera-dependent — [Ebert, arXiv:2603.14587](https://arxiv.org/html/2603.14587v1)
- The same paper cites "texel marching" (tesseractcat, Shadowglass, 2026): cubemaps from fixed origins, reprojected by depth and raymarched in screen space — [Ebert](https://arxiv.org/html/2603.14587v1)
- Project Shadowglass (Godot, first person, in development): "a stable 3D perspective camera, so it's more like walking inside a piece of 2D pixel art". "No single technique gives the overall effect". Point filtering and LUTs are "just the surface layers of deeper pixel stabilization work". The full breakdown is not public — [80.lv interview, 2026-05-19](https://80.lv/articles/interview-how-project-shadowglass-creates-its-impossible-fully-3d-pixel-art-look)

**Outlines (depth, normals, convex/concave)**
- t3ssel8r's early videos (around 2020) showed pixel-perfect outlines with edge highlights "only on convex edges" (Holland's description) — [Holland](https://davidholland.netlify.app/articles/3d-pixel-art-rendering)
- Holland: edge detection on depth + normals, a 4-neighbour kernel (up/down/left/right), 1 pixel thick. Depth gives the object outlines, normals the edge highlights. Convex edges are isolated with a cross product between neighbours and "arbitrary heuristics", tuned per scene. "Low poly models with clearly defined outer edges suit best". Lighting and lines are coupled (lines lighter or darker depending on the light) — [Holland](https://davidholland.netlify.app/articles/3d-pixel-art-rendering)
- leopeltola Godot shader (the most copied one, 2023-03-02, old): 4 neighbours. `depth_diff` = Σ clamp(neighbour − depth, 0, 1), then `smoothstep(0.2, 0.3)` (outline on the near side only). A "nearer neighbour" term removes the effects on the far side of an edge (it acts as the concave/convex filter). Normal highlights: `dot(base − neighbour, bias(1,1,1))` passed through `smoothstep(−0.01, 0.01)`, weighted by `1 − dot(n, n')`, summed, then `smoothstep(0.2, 0.8)`. Defaults: shadow 0.4 black, highlight 0.1 white. A note from the analysis: one depth term (`sign(...)`) is always 1, so it is dead code. Licence conflict on the page (MIT header vs CC0 site). Perspective variants exist (separate pages) — [godotshaders, leopeltola](https://godotshaders.com/shader/3d-pixel-art-outline-highlight-post-processing-shader/); [perspective variant](https://godotshaders.com/shader/3d-pixel-art-outline-highlight-shader-perspective-camera/)
- Kyriota (URP, 2022, old): a 1-pixel band picked by clamping the depth difference to [0,1] or [−1,0] (keeps the near or far side). Normal edges culled by a direction vector. Normal edges on concave corners suppressed with depth. Pitfall seen: depth differences that become too small when near/far are far apart (rescale) — [kyriota](https://kyriota.com/2022/08/02/UnityPixelatedArtStyleInURP/)
- Godot forum users note the lack of a linear depth buffer in Godot, which is a pain for this kind of shader — [search summary, Godot forum](https://forum.godotengine.org/t/edge-outliner-shader/115133)

**Toon lighting, palette, dithering**
- Holland: "toon lighting", flat and clean, with nothing special in the setup. Directional light attenuation smoothed to reduce shadow flicker from a moving sun. Noise added to normals (on flat surfaces) against shadow popping. Cloud shadows from a global noise texture. Grass as billboards lit "evenly" so it blends with the terrain. No palette discussion — [Holland](https://davidholland.netlify.app/articles/3d-pixel-art-rendering)
- ProPixelizer: with color grading, "create your assets while targeting a particular color palette". Low-poly models imported with "smooth normals" so the cel shading draws bands across the faces — [ProPixelizer tips](https://propixelizer.github.io/docs/usage/tips)
- Shadowglass: "Fewer colors means more cohesion and readability for big pixelated objects". Fog can stay full-spectrum. "Directional light pointing toward the camera flattens out depth if you don't have a secondary light to preserve form" — [80.lv, 2026-05-19](https://80.lv/articles/interview-how-project-shadowglass-creates-its-impossible-fully-3d-pixel-art-look)
- Texel splatting does posterization in OKLab (perceptual) and uses Bayer dithering for transitions — [Ebert](https://arxiv.org/html/2603.14587v1)
- `bevy_pixel_art_shader` (crate described in search results as toon shading + palette quantization + Bayer dithering on top of PBR, 0.2.x for Bevy 0.18). Unverified: its docs.rs page returned 404 on 2026-12-20 and its crates.io entry did not respond — [search snippet, docs.rs](https://docs.rs/crate/bevy_pixel_art_shader/latest)

### Inferences
- The "real" t3ssel8r pipeline = orthographic + low res + texel snapping with sub-pixel compensation + 1-px outlines (depth outside, normals on convex edges) + toon bands + a limited palette. The orthographic camera is what makes the image "look drawn" while still moving. It is structural, not a detail.
- Screen-space dithering (fixed Bayer on the screen) is incompatible with a moving perspective camera: the pattern stays put while the world slides under it ("shower door" effect). For a free camera, dither in world or object space, or avoid dithering in the shading and keep it for transitions only.

### Gaps
- No primary source (transcript, code) from t3ssel8r: his exact internal resolution, his snapping and his outline remain unconfirmed.
- No published numbers for "the best" internal resolution. Common practice is 1/3 to 1/6 of 1080p (320x180 to 640x360), but I found no source that states it.

## 2. Modeling and animating characters for this style

### Takeaway
The sources agree on simple, low-fidelity models without sub-pixel details, flat colors or very small textures, few viewing angles (snapped object rotation), and stepped animation (constant keys, few frames, smears for big moves). I found no published numbers for pixels per head or polygon budgets: below, everything numeric about Mossholm is a calculation, not a citation.

### Cited Findings
- ProPixelizer: "Try to avoid small features in geometry that are less than a pixel in size". Low-poly assets "like those produced by Synty" work because they have no small details. Smooth normals on low poly for the toon bands — [ProPixelizer tips](https://propixelizer.github.io/docs/usage/tips)
- ProPixelizer: "Reduce the number of keyframes in animation and use 'constant' interpolation to give it a stepped feel". "Old school sprite art typically only has a few different viewing angles; snap the angles of your objects" — [ProPixelizer tips](https://propixelizer.github.io/docs/usage/tips)
- t3ssel8r (Cascadeur interview, c. 2021-07, old): "Large actions tend to be conveyed through smears rather than interpolation", "small actions tend to rely a lot on limited animation and duplicate frames". Animating means "strategically pick which frames to keep and which to discard" while "maintaining the appearance of a low framerate". "Because we are targeting a pixel art look, our models are quite simple and low in fidelity". True 3D lets the team share weapon assets — [Cascadeur, interview with t3ssel8r](https://cascadeur.com/blog/general/making-an-animation-for-a-3d-pixel-art-game)
- 80.lv summary of a t3ssel8r video: "Animating convincingly in this style is a little different from typical 3D game animations" (no numbers) — [80.lv, 2021-06-29, old](https://80.lv/articles/tips-on-convincing-animations-for-3d-pixel-art-games)
- Shadowglass: characters and objects "sometimes have to look very different far away than they do up close" (several asset versions). "Fewer animation frames look great on far-away objects", while close-up objects need more frames — [80.lv, 2026-05-19](https://80.lv/articles/interview-how-project-shadowglass-creates-its-impossible-fully-3d-pixel-art-look)
- Holland: "Low poly models with clearly defined outer edges suit best" (for the outlines) — [Holland](https://davidholland.netlify.app/articles/3d-pixel-art-rendering)
- Dead Cells (Motion Twin): 3D models + skeleton in 3DS Max, rendered to 2D sprites by an in-house tool, so offline pre-rendering and not real time. Secondary summaries mention flickering pixels in low-res renders and exported normal maps — [80.lv interview](https://80.lv/articles/interview-with-the-developers-of-dead-cells); [Cinevva summary](https://app.cinevva.com/guides/sprites/iconic-games); [Game Developer repost via jikguard](https://www.jikguard.com/news/art-design-deep-dive-using-a-3d-pipeline-for-2d-animation-in-dead-cells)
- In hand-made pixel art, at 16 px "every pixel is expensive": put the detail in the head (a general sprite design principle, not specific to 3D) — [search summary, 80.lv Hexels tutorial](https://80.lv/articles/tutorial-creating-pixel-characters-in-hexels/?amp=1)

### Inferences (calculations for Mossholm, not sourced)
- Pixels covered by one block, perspective with a 70° vertical FOV, internal height H: px/block ≈ H / (2·d·tan 35°) ≈ H / (1.4·d). At H = 270 (480x270): 48 px/block at 4 blocks, 19 at 10, 6 at 30. At H = 360: 64, 26 and 9.
- Consequence for 1/32-block characters: one 1/32 voxel takes ≥ 1 px only closer than ~6 blocks (H = 270) or ~8 blocks (H = 360). Beyond that, most of the voxel detail (eyes, belts, 1/32 hair strands) is sub-pixel, so it shimmers, which is exactly what ProPixelizer says to avoid. At 10 blocks, a character about 1.8 blocks tall is ~35 px tall and its head (about 1/4 block) ~5 px: readable only through its silhouette and 2-3 key colors.
- Consequence for blocks: a 32x32 texture keeps 1 texel ≥ 1 px only within ~6 blocks at 480x270. Further away, block textures turn into texture noise (strong mip dependence), whereas the style asks for flat colors or very large clusters. This style would push toward 8x8 or 16x16 per block, or vertex colors, which would be a step back from the current choice (32x32, Hytale-soft painting).
- For characters in this style: work on silhouette and color zones (3-5 key colors), eliminate details smaller than ~1/8 of a block, and treat the 1000 triangles of the 1/32 voxel models as wasted detail at a distance (a far LOD or a simplified version, as Shadowglass suggests). Animation: stepped at about 12 fps (Bevy can sample the clip at a quantized time), smears on attacks.

### Gaps
- No source gives "X pixels per head" or a polygon budget for this style. The 3-5 px head figure in the question is unconfirmed.
- No published, reproducible frame rate for t3ssel8r's animations (his videos probably show it, but no transcript was available).

## 3. Known limitations and games that ship with it

### Takeaway
The full style (creep-free) is tied to an orthographic, fixed or slowly rotating camera: that is the case for t3ssel8r and for the Unity/Godot assets. The first-person games that look "low-res pixel" (Lethal Company, A Short Hike in third person) accept some shimmer: they do low-res + filter (posterize/outline), not stable pixel art. Project Shadowglass is the only one claiming stable first-person 3D pixel art, and its technique is not public (in development, 2026).

### Cited Findings
- Perspective: stability is impossible through snapping ([ProPixelizer](https://propixelizer.github.io/docs/usage/eliminate-pixel-creep); [UPixelator](https://github.com/Radivarig/UPixelator_Documentation); [Ebert](https://arxiv.org/html/2603.14587v1)).
- Snapped moving objects produce a zig-zag motion, "less noticeable with higher movement speed". Diagonal stabilization is listed as work in progress in UPixelator — [UPixelator docs](https://github.com/Radivarig/UPixelator_Documentation)
- Screen-space effects (skybox, bloom, haze) remain camera-dependent even with texel splatting — [Ebert](https://arxiv.org/html/2603.14587v1); [UPixelator](https://github.com/Radivarig/UPixelator_Documentation)
- Holland: outline quality varies with the models and the camera angles. Several features needed changes to Godot's source (shadow sampling for grass, transparent pass for water, oblique projection) — [Holland](https://davidholland.netlify.app/articles/3d-pixel-art-rendering)
- A Short Hike: pixelation adjustable, "Options > Graphics > Pixel Size", can be reduced or turned off. Robinson-Yu added the option because some players found the look "less endearing" — [PlayStation Blog, 2021-08-05](https://blog.playstation.com/2021/08/05/crafting-a-tiny-open-world-a-look-behind-the-scenes-at-the-creation-of-a-short-hike/); [Steam FAQ (search summary)](https://steamcommunity.com/app/1055540/discussions/0/1639792569850442961/?l=spanish)
- Lethal Company (first person, Unity HDRP): renders into an 860x520 texture, then a posterize/outline filter, grain and chromatic aberration (per mod descriptions, secondary source). Mods exist to raise the resolution and remove the posterization — [HDRender mod, Thunderstore](https://thunderstore.io/c/lethal-company/p/lukecripwalker/HDRender/); [No Posterization mod](https://thunderstore.io/c/lethal-company/p/Sparronator9999/No_Posterization_Shader/); [80.lv, Acerola's recreation](https://80.lv/articles/how-to-achieve-lethal-company-s-graphics-with-unity-hdrp)
- Project Shadowglass (Starhelm Studios, Godot, first-person immersive sim, not released): stable perspective camera claimed, without voxels, technique not published — [80.lv, 2026-05-19](https://80.lv/articles/interview-how-project-shadowglass-creates-its-impossible-fully-3d-pixel-art-look); [Steam](https://store.steampowered.com/app/3970690/Project_Shadowglass/)
- Shadowglass: "Readability at every angle" is a constant concern. Lighting is the hardest part. The style is "somewhat uncharted territory" — [80.lv](https://80.lv/articles/interview-how-project-shadowglass-creates-its-impossible-fully-3d-pixel-art-look)

### Inferences
- **Fit for Mossholm (free first/third-person perspective camera, large view distances, voxel world): poor for the "true" style, possible for a "low-res filter" variant.**
  - Stable creep-free pixel art requires orthographic: incompatible with first person and with a free third-person perspective camera. Stabilizing perspective calls for cubemap probe methods (texel splatting) that do not handle disocclusion or animated geometry (many characters, a dynamic voxel world, chunk streaming), or Shadowglass's private pipeline. That is a research project, outside the roadmap.
  - Large view distances: at 480x270, everything beyond ~30 blocks covers a few pixels per block. The distant world becomes noise, unless you lean on fog (which the project already uses) or on a resolution that scales with distance (impossible with a single target).
  - UI: it has to be rendered on a separate high-res camera (the `pixel_grid_snap` model), or else text and the inventory become unreadable.
  - Art: the 32x32 Hytale-soft textures and the 1/32 voxel characters are designed for full resolution. The pixel style would push the art back toward 8-16 texels/block and far simpler models, which contradicts the art decisions already made (memory notes: low-poly voxel, Hytale-soft textures).
- The variant that does fit: an **optional "Pixel Size" setting** (the A Short Hike model), with low-res render + integer nearest upscale + the existing outline post-process + toon bands, accepting the shimmer of the perspective camera. It is cheap to try and reversible, but it is a filter, not the t3ssel8r style.
- Unrailed and Kingdom Hearts were named in the question: I found no source showing that they use low-res rendering or a 3D pixel art pipeline, so they should not be cited as examples.

### Gaps
- Exact resolution and pipeline of A Short Hike: the GDC 2020 talk is referenced but was not consulted.
- Lethal Company: 860x520 comes from mod pages, not from the developer.
- No large-scale multiplayer game, or voxel game with a free camera, found that ships with this style.

## 4. Bevy implementations (state at Bevy 0.18-0.20)

### Takeaway
No crate delivers the full 3D t3ssel8r pipeline for Bevy 0.20. The building blocks are there: Bevy 0.20.1's official examples (render to texture, post-process, prepass, custom projection, `pixel_grid_snap`), `bevy_mod_outline` 0.14 (Bevy 0.20.1, already used by the project), and `bevy_smooth_pixel_camera` 0.6 (Bevy 0.20, low-res viewport + sub-pixel smoothing, oriented toward 2D). Most other crates stop at 0.13-0.19.

### Cited Findings
Versions read on crates.io on 2026-12-20 (max_version / last update / bevy dependency):
- `bevy_mod_outline` 0.14.0 / 2026-11-07 / `bevy ^0.20.1` (vertex extrusion or jump flood, per-mesh outlines) — [crates.io](https://crates.io/crates/bevy_mod_outline); [GitHub](https://github.com/komadori/bevy_mod_outline/)
- `bevy_smooth_pixel_camera` 0.6.0 / 2026-11-13 / `bevy ^0.20.0`. Renders "the main camera to a small viewport which is then rendered by a second camera", allows "a pixelated world and high resolution assets on top", smoothing "by moving the canvas in the opposite direction of the world camera's subpixel position". Compatibility table: 0.20 → 0.6.x, 0.19 → 0.5.x, 0.18 → 0.4.x. Examples: basic, how_smoothing_works, mix_high_res, high_res_toggle, picking (no 3D example visible) — [GitHub README](https://github.com/doonv/bevy_smooth_pixel_camera)
- `bevy_pixcam` 0.20.1 / 2026-10-24 / `bevy ^0.20.0`: a 2D `Camera2d` with integer scaling, the "upscale each sprite" approach, so not useful for 3D — [GitHub](https://github.com/atomicptr/bevy_pixcam)
- `bevy_pixel_camera` 0.13.0 / 2024-02-19 / `bevy ^0.13`: abandoned (bevy_pixcam is its fork) — [GitHub](https://github.com/drakmaniso/bevy_pixel_camera)
- `bevy_edge_detection_outline` 0.4.1 / 2026-07-12 / `bevy ^0.19` (no 0.20 version): post-process Sobel, Roberts Cross and "PixelArt", depth/normal/color sources, per-entity mask through the normal prepass alpha, silhouette vs crease ("silhouettes lie just outside the nearer surface"; an outward fold gets a light line if `inline_brightness` > 0). The pass sits between opaque and transparent without MSAA, after tonemapping with MSAA — [GitHub](https://github.com/Mediocre-AI/bevy_edge_detection_outline)
- `bevy_psx` 0.1.3 / 2026-03-01 / `bevy ^0.18.0` (3D low-res + nearest upscale, PS1 style) — [crates.io](https://crates.io/crates/bevy_psx)
- `pixelate_mesh` 0.5.0 / 2025-03-30 / `bevy ^0.15.0` (per-mesh pixelation, without post-process) — [GitHub](https://github.com/janhohenheim/pixelate_mesh)
- `bevy_pixel_perfect` 0.1.1 / 2023 / `bevy ^0.12`. `bevy_outline` 0.1.0 / 2022 / `bevy ^0.7` (dead) — [crates.io](https://crates.io/crates/bevy_pixel_perfect); [crates.io](https://crates.io/crates/bevy_outline)
- `bevy_pixel_art_shader`: unverified (see section 1).
- Bevy official examples present at tag **v0.20.1** (checked through the GitHub API): `examples/3d/render_to_texture.rs`, `examples/3d/post_processing.rs`, `examples/shader_advanced/custom_post_processing.rs`, `examples/shader_advanced/fullscreen_material.rs`, `examples/shader_advanced/render_depth_to_texture.rs`, `examples/shader/shader_prepass.rs`, `examples/camera/custom_projection.rs`, `examples/2d/pixel_grid_snap.rs` (160x90, `Msaa::Off`, `RenderTarget::Image`, `RenderLayers` for pixel vs high-res) — [Bevy v0.20.1 examples](https://github.com/bevyengine/bevy/tree/v0.20.1/examples)
- In the project: the outline post-process already follows `custom_post_processing` and reads the depth/normal prepasses. Bevy 0.20.1 has no built-in outline post-process, and `FullscreenMaterial` binds neither the prepasses nor anything beyond the screen and a uniform — `D:/Developpment/voxel-mmo/.agents/skills/toon-rendering/SKILL.md` (section 4)

### Inferences (implementation sketch in Bevy 0.20, not tested)
1. A `Camera3d` "world" renders into an `Image` (`Image::new_target_texture(w, h, …)`, `RenderTarget::Image`, `Msaa::Off`), sized `floor(window / pixel_size)`, recreated on resize. A `Camera2d` "screen" draws that image as a sprite scaled by an integer factor (nearest sampler), plus the UI on its own high-res layer (the `pixel_grid_snap` pattern).
2. The existing outline post-process (prepasses + `ViewTarget::post_process_write`) runs on the world camera, so at low resolution: 1-px lines come for free, and the prepasses are cheaper. Its thresholds (reverse-Z second difference, normal cosine) would need re-tuning for the pixel scale. Add the "convex = light line, silhouette = dark line" variant.
3. Orthographic (only for a fixed-angle mode: map, top-down or isometric view): snap the camera in view space to 1 texel, then offset the screen sprite by the error × pixel_size (the `bevy_smooth_pixel_camera` / Holland approach). In first person: no snapping possible. Keep a perspective camera, accept the shimmer, and offer "Pixel Size" as an option.
4. Palette: a 3D LUT or nearest-palette mapping in OKLab at the end of the post-process, before or after tonemapping (choose and document it). Dithering in world space if any.
5. Stepped animation: sample the `AnimationPlayer` at a time quantized to 1/12 s (client-side visual only, so outside `game_sim`, which keeps its determinism).
6. Do not depend on `bevy_edge_detection_outline` (Bevy 0.19 only) or on dead crates. Use `bevy_smooth_pixel_camera` 0.6 only as a code reference for smoothing (MIT/Apache).

### Gaps
- I did not check whether `bevy_smooth_pixel_camera` 0.6 works with `Camera3d` (the README and examples talk about a generic "main camera", and its demos are 2D).
- I did not measure how Bevy 0.20 behaves when a prepass camera renders into an `Image` (MSAA off, formats): to test on a branch.

## 5. Performance and interaction with the existing toon shader

### Takeaway
Rendering at low resolution divides the per-pixel cost (fragment shading, prepasses, post-process) by the ratio of pixel counts: 480x270 is 1/16 of 1080p's pixels and 1/64 of 4K's. The vertex and draw-call cost (often what dominates a voxel world) does not change. The existing toon shader composes naturally with the pixel style (bands + outlines are already its two pillars). The friction is with the textures and the voxel models, not with the shader.

### Cited Findings
- Holland: god rays measured at "~1.7ms on my 1060 laptop" (with 640x360 under discussion), a sign that even expensive effects stay affordable at low resolution — [Holland](https://davidholland.netlify.app/articles/3d-pixel-art-rendering)
- Texel splatting: under 4 ms/frame on an RTX 4090 and ~40 fps on an iPhone 15, at 384² per cubemap face, so the stable perspective method is much more expensive than a simple low-res pass — [Ebert](https://arxiv.org/html/2603.14587v1)
- ProPixelizer: cel shading looks better with smooth normals on low poly (bands across the faces). With hard normals (flat, voxel), each face gets a single band — [ProPixelizer tips](https://propixelizer.github.io/docs/usage/tips)
- Holland: the light/outline coupling (lighter or darker lines depending on the light), plus noise on the normals against shadow popping — [Holland](https://davidholland.netlify.app/articles/3d-pixel-art-rendering)
- The project's toon shader: 2-3 bands quantized with `smoothstep` softening, tinted shadow, rim; outlines from the reverse-Z depth second difference and normals; fading with distance inside the fog — `D:/Developpment/voxel-mmo/.agents/skills/toon-rendering/SKILL.md`

### Inferences
- At low resolution, set `band_softness` to ~0 (soft band edges produce gradient pixels, contrary to the style) and turn off the rim, or make it 1 px.
- Shadows: low-res shadow-map cascades produce "popping" at every sun movement. Holland's attenuation smoothing and normal noise are worth borrowing.
- Expected gain: large on GPU fill rate (4K or high-DPI laptops), none on chunk meshing or draw calls. Measure with `cargo xtask fly-bench` like with like (the project's convention) before claiming a gain.
- Overall recommendation for Mossholm: do not adopt the t3ssel8r style as the base direction (orthographic camera required, 1/32 art and 32x32 textures incompatible, first person unsolved outside research). If the look appeals, prototype an optional "Pixel Size" setting (low-res + nearest upscale + existing outlines + hard bands, UI in high res), behind a client config parameter, and judge it on screenshots taken at 4, 10 and 30 blocks.

### Gaps
- No public, measured comparison of the "low-res + upscale" cost vs native resolution in Bevy.
- No data on the cost of the extra camera + render target in Bevy 0.20 (presumably small: one full-screen sprite draw).
