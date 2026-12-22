# PS1-style / retro low-poly textured characters: the craft

Research pass dated 2026-12-20. Source quality varies a lot in this niche. The canonical community document (Polycount "Retro 3D art FAQ") and the Blender Studio "3D pixel art in Blender" blog both returned HTTP 403 to automated fetch, so their contents are NOT summarized here; only search-snippet hints from them appear, and they are marked as such. Several numbers come from forum posts or vendor blogs (marked). Older sources are dated inline.

## Modeling: workflow, triangle budgets, joint topology, silhouette, hands, faces

### Takeaway
PS1-era and PS1-style player characters sit at roughly 300 to 1,000 triangles (one fan-cited figure for FF7's Cloud is ~900), with detail pushed into the texture and geometry spent only on silhouette and on the loops that bending joints need. Hands are mittens when fingers are not seen, and faces are painted on a simple head unless the camera gets close.

### Cited Findings
- PS1 hardware context: the GPU is a 2D rasterizer taking only integer (x, y) screen coordinates, with Gouraud (per-vertex color) and textured triangles/quads, and a GTE coprocessor for transform/lighting; 2 MB RAM, 1 MB VRAM shared by framebuffer, textures and palettes (Pikuma, Gustavo Pezzi, 2024-08-08). This is why budgets were small. — [Pikuma: How PlayStation Graphics & Visual Artefacts Work](https://pikuma.com/blog/how-to-make-ps1-graphics)
- "Main characters had roughly a few hundred to about 1,000 triangles, and props often far fewer"; recommends about 1,000 faces or fewer per asset and simple geometry with detail painted into the texture. Vendor blog (sells a PS1-asset generator), dated 2026-10-29. — [3D AI Studio: PS1 Graphics](https://www.3daistudio.com/blog/ps1-graphics-how-to-make-ps1-style-3d-models)
- Final Fantasy VII (1997): Cloud's battle model "made up of roughly 900 polygons" (press article; secondary, not from Square Enix data). — [GamesRadar](https://www.gamesradar.com/final-fantasy-7-remake-devs-put-special-effort-into-creating-clouds-hair-half-of-the-characters-total-polygon-count-in-fact)
- Metal Gear Solid's Snake "around 600 tris"; a hobbyist targets 350 to 400 for their own PS1-style character. Unsourced forum claim. — [itch.io post](https://itch.io/post/2026099)
- Forum figures: Crash Bandicoot ~532 faces; another developer keeps models under ~1,400 tris while loosely following PS1 limits (forum, unverified). — [itch.io post](https://itch.io/post/2026099)
- Polycount community guidance surfaced in search snippets: "200-400 triangles on average for characters" and "250-750" in another post; a separate thread suggests 2-3k tris "would be a better goal for a character that will be rigged". Snippets only (Polycount blocked fetch), era/platform unclear. — [Polycount retro FAQ](https://polycount.com/discussion/226167/retro-3d-art-faq-everything-you-need-to-know-to-create-ps1-n64-dreamcast-etc-3d-art); [Polycount comment](https://polycount.com/discussion/comment/2642421)
- Mobile reference: a low-poly mobile character ~500 polygons vs ~100 for a background object (Adobe Substance marketing article). — [Adobe: how to create low poly 3D models and characters](https://www.adobe.com/uk/products/substance3d/discover/how-to-create-low-poly-3d-models-and-characters.html)
- Joint topology rules of thumb (opinion, from topology guides and forum feedback): at least 3 edge loops across a bend, more for extreme poses; never put a pole on a deformation line (knee bend, eyelid); shoulder = one continuous ring around the deltoid with a 3-pole under the arm where torso and arm loops diverge; avoid a star point in the crook of the elbow; angling two loops at a joint "works a little better" than loops dead-centred on it. — [Blender topology learning wiki](https://michael-vl.github.io/learning-wiki/blender/topology/); [Polycount comment](https://polycount.com/discussion/comment/2642414/); [tech-artists.org edgeflow feedback](https://www.tech-artists.org/t/feedback-on-edgeflow-before-i-jump-in-to-rigging/10511)
- Bad elbow topology makes the bend "jagged and harsh" and can pinch. — [Creative Bloq: 18 top tips for character models](https://www.creativebloq.com/how-create-character-models-games-18-top-tips-9113050)
- Hands: "You could even use mitten-style hands if each individual finger will not be seen"; also do not model fabric detail or mouth interiors for objects seen from a distance. — [Creative Bloq](https://www.creativebloq.com/how-create-character-models-games-18-top-tips-9113050)
- Low-poly character artist Danette Beatty (80.lv, 2016-11-23, older source): blocks proportions with simple primitives, then retopologizes (Maya Quad Draw) so the silhouette reads; "each polygon should serve a purpose"; reuses one base body and one base hand across many humans. Faces in her stylized (non-PS1) work use inset eye cavities and a separate textured plane for pupils, which fakes eye tracking. — [80.lv: The Soul of Low Poly Characters](https://80.lv/articles/the-soul-of-low-poly-characters/)
- Painted detail on a simple mesh: a low-poly fan model breakdown says "the details were all painted in texture", the mesh only carries "the silhouette and shapes" needed for painting. — search snippet of [80.lv: stylizing 3D character](https://80.lv/articles/stylizing-3d-character-content-model-texture-details/)
- TomGrave3D's PS1-inspired Blender character video (covered by 80.lv, 2026-11-24): reference images, blockout, UV unwrap, texturing; explicitly "not a strict step-by-step tutorial"; article gives no numbers (files on Patreon). — [80.lv](https://80.lv/articles/how-to-model-texture-ps1-style-character-in-blender/)
- A free PSX humanoid base mesh page notes "the face texture that's unwrapped is really hard to work with" (a hint that face UV layout deserves deliberate planning). — search snippet of [itch.io low-poly human mesh](https://comp3interactive.itch.io/low-poly-human-mesh)

### Inferences
- Budget band for a modern retro-indie player character: ~500 to 1,500 triangles is consistent with all sources; under ~400 is "authentic PS1 grunt"; 2-3k is where forum advice goes when deformation quality matters. Mossholm's current ~1,000-triangle voxel characters already sit in the middle of this band, so a switch to free-form low poly would not cost triangles, it would redistribute them (fewer flat voxel faces, more loops at joints).
- Practical joint allocation under ~1,000 tris (inference from the 3-loop rule): 3 loops per elbow/knee, a deltoid ring per shoulder, 2 to 3 loops at hips/neck, and 6- or 8-sided limb cross-sections (an 8-sided arm with 3 joint loops plus ends is about 8 x 6 x 2 = ~100 tris per arm). Treat as a starting estimate to check with a pose test, not a sourced number.
- Box modeling (start from a cube/cylinder per limb, extrude, add loops only where bending or silhouette needs them) is the standard implied by "simple primitives for proportions" and "each polygon should serve a purpose"; no source in this pass gives a canonical step list.
- Faces: painted faces are the norm at PS1 scale and fit a toon shader; a modular face part (Mossholm has one) maps naturally to swapping a face texture region or a decal-like quad on the head rather than geometry.

### Gaps
- No primary-source (developer/official) triangle counts for PS1 characters other than press-reported Cloud; Snake/Crash numbers are forum claims. Lara Croft (TR1) count not found.
- The Polycount retro FAQ (the community's canonical page) could not be read (403); its specific numbers are unverified here.
- No authoritative low-poly (sub-1k) joint-topology guide found; rules above are drawn from general/higher-poly topology advice.

## Textures: size, texel density, palettes, painting, lighting, filtering, UV/pixel alignment

### Takeaway
PS1 textures were 4-bit (16-color) or 8-bit (256-color) palettized pages of at most 256x256, typically ~128x128 or smaller per asset, with lighting baked in or done per-vertex. The modern craft rule is a single consistent pixel density across the whole model, UV islands scaled and aligned to whole pixels, nearest (point) sampling, and a deliberate mip strategy.

### Cited Findings
- PS1 texture formats: 4-bit indexed (16-entry CLUT), 8-bit indexed (256-entry CLUT), and 16-bit direct (5 bits per channel, no CLUT); a texture page is 256x256 texels, texture coordinates are 8 bits per axis (0-255); CLUTs live in the 1 MB VRAM. (Emulator-dev gist copied from r/EmuDev, 2023-09-25; its text says "128 colours" for 8-bit, an arithmetic error, 2^8 = 256.) — [jbreckmckye gist: PSX GPU texture pipeline](https://gist.github.com/jbreckmckye/8a900ed1cfea0654f2e0a13aaa0da95a)
- "Max texture resolution on the ps1 was 256x256, most textures were about 128x128" (jam forum post). — [itch.io 32-bit jam thread](https://itch.io/jam/32-bit-jam/topic/981913/texture-resolution-polygon-count)
- Original hardware: textures "often 64 to 256 px, stretched over large surfaces"; modern PS1-style assets 64 to 512 px; lighting baked into the texture; muted, slightly dirty palette ("clean saturated colours look more like modern low poly"); dithering fakes more colours. Vendor blog, 2026-10-29. — [3D AI Studio](https://www.3daistudio.com/blog/ps1-graphics-how-to-make-ps1-style-3d-models)
- PS1 had no mipmapping; Wipeout stored several texture resolutions on CD and picked one by distance; GPU dithering was a hardware feature applied to textured polygons. — [Pikuma](https://pikuma.com/blog/how-to-make-ps1-graphics)
- Texel density is the key quantity: an 80.lv pixel-art 3D scene creator says the most important factors are "perfect UV unwrapping" and "texel density, or pixels per centimeter", tracked with the Texel Density Checker plugin (search snippet). — [80.lv: pixel style snowy Japanese town](https://80.lv/articles/take-a-look-at-this-scene-of-pixel-style-snowy-japanese-town)
- Example of a fixed standard: a commercial retro texture pack uses one density of 64 px per metre across all assets (marketplace listing, search snippet). — [Unreal forums: Mythforge Retro FPS Pixel Textures](https://forums.unrealengine.com/t/mythforge-games-retro-fps-pixel-textures/2876133.md)
- Indie devs report 64x64 or 128x128 textures on 3D assets, and 32x32 in another project, for a consistent pixel look; one notes that in 3D pixel consistency is harder because perspective changes the apparent pixel size (forum snippets). — [itch.io post](https://itch.io/post/14797949); [itch.io post](https://itch.io/post/2142518)
- A Unity forum answer lists "low texture resolution (32 max) unfiltered" as one PS1 trait (aggressive, opinion). — [Unity discussions](https://discussions.unity.com/t/where-to-start-if-i-want-create-ps1-style-game-art/714305)
- Pixel Unwrapper (Blender add-on, early alpha, "CAN CRASH BLENDER"): set Pixels Per Unit; "Unwrap Basic" scales to that density and aligns island bounds to pixel edges (internal verts not snapped); "Unwrap Grid" maps each quad row/column to whole pixels; "Unwrap to Single Pixel" for flat-colour faces; "Preserve Texture" moves painted pixels with UV edits; "Create Texture" sets interpolation to Closest. — [GitHub: noio/Pixel-Unwrapper](https://github.com/noio/Pixel-Unwrapper)
- Pixel Art Studio (paid Blender add-on): "pixel perfect texture painting" and a "Quick Unwrap" that gives new pixel-perfect UVs at a chosen pixel size. — [Superhive Market](https://superhivemarket.com/products/pixel-art-studio?variant=22067)
- Blender pain points: no true 1-px brush ("a 1px radius is not 1px"), single-pixel drawing broke after a sub-pixel precision change; Closest interpolation in the Image Texture node also applies in paint modes but only affects display, not storage. — [Blender issue T71403](https://developer.blender.org/T71403); [Blender issue T59398](https://developer.blender.org/T59398); [BlenderArtists: pixel texture painting](https://blenderartists.org/t/help-on-pixel-texture-painting/1555685)
- Flat-colour trick: scale a face's UVs to a tiny area and drag them onto the colour wanted; with nearest filtering the face takes one flat colour (palette-strip texturing). — search snippet of [Polycount comment](https://polycount.com/discussion/comment/954554)
- KayKit (Kay Lousberg, CC0) characters use "a single gradient atlas texture (1024x1024) that can be downsampled to 128x128"; rigged, FBX and glTF, 75 animations, 25+ accessories. — [KayKit Adventurers on itch.io](https://kaylousberg.itch.io/kaykit-adventurers); [Godot asset library entry](https://godotengine.org/asset-library/asset/2129)
- Vertex colours as an alternative: Danette Beatty paints vertex colours in Maya for flat-coloured characters, no UVs needed, near-finished look on day one (2016). — [80.lv](https://80.lv/articles/the-soul-of-low-poly-characters/)
- One diffuse map, no PBR, is the usual low-poly hand-painted setup (forum answer, snippet). — [OpenGameArt comment](https://lpc.opengameart.org/comment/103087)
- Export pitfall: a 30x70 NPOT pixel texture crisp in Blender looked blurred/blocky in the engine even with Nearest and no mipmaps (Defold forum). — [Defold forum](https://forum.defold.com/t/pixel-art-texture-on-3d-model-looks-blocky-blurred-in-defold-even-with-nearest-no-mipmaps-tiny-npot-texture-30x70/82468)
- Bevy 0.20.1: `ImagePlugin::default_nearest()` makes nearest the default sampler; `ImageSamplerDescriptor` has `mag_filter`, `min_filter`, `mipmap_filter`, `lod_min_clamp`/`lod_max_clamp`, `anisotropy_clamp` (must be 1 unless all filters are linear); `ImageSamplerDescriptor::nearest()` sets nearest min/mag. Per-image samplers can override the global default. — [docs.rs bevy ImageSamplerDescriptor (0.20.1)](https://docs.rs/bevy/latest/bevy/image/struct.ImageSamplerDescriptor.html); [docs.rs ImagePlugin](https://docs.rs/bevy/latest/bevy/prelude/struct.ImagePlugin.html)

### Inferences
- Choosing texel density for Mossholm: current voxel characters are 1/32 block per voxel. Keeping 32 texels per block (one texel = one former voxel edge) would make a pixel-textured character read at the same detail level as the current models and as 32-px block textures if those exist; a ~1.8-block-tall character would then need roughly 58 texels of height, which fits a 64x64 or 128x128 sheet once front/back/sides are unwrapped. This is an inference; verify against the block texture resolution actually used.
- Nearest magnification is mandatory for the look; minification is the hard part: nearest min-filter with no mips shimmers at distance, while linear mips blur pixel edges. A common compromise (inference, not sourced here) is nearest mag + nearest min + nearest or linear mipmap filter with a few mip levels, or limiting `lod_max_clamp`. Mip generation must be offline or at load since Bevy does not auto-generate mips for arbitrary images (unverified in this pass).
- For tint-able modular parts (Mossholm player tints), a palette-strip or gradient-atlas approach (KayKit-style, or the "tiny UV on a colour swatch" trick) plus a grayscale/mask region for tinted areas is easier to drive from data than fully painted per-part textures. Painted pixel detail (faces, belts, seams) can live in a small per-part region.
- Baked lighting vs engine lighting: PS1-style art bakes lighting into textures; Mossholm uses a toon shader with quantized bands and colored RGB voxel light, so textures should carry only albedo plus at most a very soft painted AO/occlusion, otherwise painted highlights fight the shader. This matches the project's "toon = shader only" art rule.

### Gaps
- No authoritative published texel density standard for retro characters; 64 px/m is one vendor's choice.
- Blender Studio's "3D pixel art in Blender" blog (likely the best first-party source) was not readable (403).
- No source in this pass verified Bevy's mip generation behaviour for nearest-sampled textures in 0.20.
- Palette/color-count guidance for modern retro characters (e.g., 16 to 32 colours per character) was not found in a citable source.

## Optional retro effects: which are worth it

### Takeaway
The PS1 "wobble" comes from integer screen-space vertex positions (no subpixel precision) and affine UV interpolation without depth; modern shaders reproduce vertex snapping, affine warping, color-depth reduction and dithering. Most PS1-style games keep only low-res textures plus nearest filtering; the wobble effects are a stylistic choice that clashes with a clean toon look.

### Cited Findings
- Polygon jitter: the rasterizer takes integer coordinates with no subpixel precision, so vertices snap to pixels (Pikuma says this, not the lack of an FPU, is the main cause). Texture wobble: affine UV interpolation with no perspective correction because depth is dropped; subdividing polygons reduced it. Depth via an ordering table with one average Z per polygon causes popping. — [Pikuma](https://pikuma.com/blog/how-to-make-ps1-graphics)
- Hackaday (2026-02-06) covers the same causes of "wobble, flicker and twitch". — [Hackaday](https://hackaday.com/2026/02/06/why-playstation-graphics-wobble-flicker-and-twitch)
- "Most PS1-style games copy only the texture and filtering traits"; adding wobble/warping "feels a lot more like the real thing"; also suggests rendering at 320x240 or 480x270 and nearest-upscaling, plus fog (vendor blog). — [3D AI Studio](https://www.3daistudio.com/blog/ps1-graphics-how-to-make-ps1-style-3d-models)
- Open shader packages list vertex snapping, affine texture warping, dithering, limited color depth, Gouraud shading and fog as the PS1 look. — [Godot PSX style demo](https://github.com/MenacingMecha/godot-psx-style-demo); [Godot PS1/PSX Visuals](https://www.godotengine.org/asset-library/asset/4557)
- An indie dev notes PSX-style visuals are very popular and that many recreation tutorials are lacking. — [itch.io VFX breakdown devlog](https://itch.io/devlog/849811/vfx-breakdown-lets-go-retro.amp)

### Inferences
- For Mossholm (cartoon toon shader, realistic survival, readability for many players on screen): skip vertex snapping and affine warping (they read as horror/nostalgia signifiers and fight crisp toon outlines); keep nearest-sampled low-res textures. Dithering/color-depth reduction is only worth it as a global post effect decision, not per character.

### Gaps
- No critical design essay (e.g., on Signalis or Dusk art direction) found in this pass weighing which effects are gimmicky; the recommendation above is inference.

## Modern references: games, artists, packs

### Takeaway
Modern low-poly packs split into two techniques: flat colours through a gradient/palette atlas (KayKit) or vertex colours, versus hand-painted pixel textures (PS1/Haunted PS1 style). The project's modular-part goals are closest to KayKit's rigged modular characters with accessories.

### Cited Findings
- KayKit: single gradient atlas, rigged, 75 animations, 25+ accessories, glTF/FBX, CC0. — [itch.io KayKit Adventurers](https://kaylousberg.itch.io/kaykit-adventurers)
- Danette Beatty (2016): shared base body and hands, primitives then retopo, painted lighting or vertex colours. — [80.lv](https://80.lv/articles/the-soul-of-low-poly-characters/)
- TomGrave3D: PS1-inspired Blender character video (2026-11). — [80.lv](https://80.lv/articles/how-to-model-texture-ps1-style-character-in-blender/)
- Free PSX hands pack ships 256x256 textures. — [itch.io PSX FPS Hands](https://niko-gillsky.itch.io/psx-fps-hands)

### Inferences
- Quaternius packs are commonly described as flat-material/vertex-colour low poly, but this was not verified in this pass.

### Gaps
- No primary devlog/postmortem found for Dusk, Signalis, or Haunted PS1 member games describing character budgets or texture sizes. Quaternius technique not verified from his own site.

## Tools, including scriptable ones

### Takeaway
Blender (with Pixel Unwrapper or Pixel Art Studio for pixel-aligned UVs and Closest interpolation) is the most complete pipeline and fully scriptable in Python; Crocotile 3D is purpose-built for tile/pixel-textured meshes and now has bones and glTF export; Blockbench supports free meshes and in-model painting with a project-wide texture resolution.

### Cited Findings
- Crocotile 3D: tile-based modeling from tilesets, UV editing on tiles, built-in paint editor, vertex colours, "Skinning and Rigging (Bones and Vertex Weights)", animated tiles/UVs; exports .obj, .gltf, .glb, .dae; imports fbx/gltf/glb/dae/obj; $29.99 licence (saving/export need a code unless Steam version). No scripting/plugin system mentioned. — [crocotile3d.com](https://www.crocotile3d.com/)
- Crocotile releases: v2.7.0 dated 2026-05-13; a Projection UVs tool added (2026-02). — [itch.io devlog](https://prominent.itch.io/crocotile3d/devlog); [Digital Production 2026-02-06](https://digitalproduction.com/2026/02/06/crocotile-3d-gets-projection-uvs-tool-and-workflow-additions.md)
- Blockbench: Paint mode paints directly on the model or in the UV window with brushes, fills and shapes. — [Microsoft Learn: Blockbench](https://learn.microsoft.com/en-us/minecraft/creator/documents/blockbench); Generic Model format "has no limitations" and allows meshes. — [Luanti docs: Using Blockbench](https://docs.luanti.org/for-creators/models/using-blockbench/); [Figura wiki](https://wiki.figuramc.org/index.php/Blockbench). Caveat: Blockbench uses the project's UV resolution, not each texture's actual size, which causes trouble with mixed-size textures. — [Figura docs](https://docs.figuramc.org/start_here/BlockBench)
- Blender add-ons: Pixel Unwrapper (free, alpha) and Pixel Art Studio (paid), see Textures section. — [GitHub](https://github.com/noio/Pixel-Unwrapper); [Superhive](https://superhivemarket.com/products/pixel-art-studio?variant=22067)
- Lospec maintains a "Blender toolkit" page for pixel-art-in-Blender resources (not read). — [Lospec](https://lospec.com/blender-toolkit)

### Inferences
- Programmatic generation: Blender's Python API (bpy/bmesh) can build meshes, UVs (with pixel snapping as plain arithmetic: UV = pixel / texture_size), vertex groups and export glTF headlessly; `.bbmodel` is a JSON file, so Blockbench models can also be generated by script. Both are general knowledge, not re-verified this pass. For Mossholm, where content is data and the project already exports from Blockbench to glTF, a generator that writes UVs on a fixed texel grid is straightforward.

### Gaps
- MagicaVoxel-to-mesh routes (and whether they keep a pixel-aligned palette texture) were not researched in this pass.
- No official Blockbench doc on mesh-mode texel density was found.

## Rigging, skinning and glTF export

### Takeaway
Free-form low-poly characters are normally one skinned mesh (or a few skinned parts sharing one skeleton) rather than rigid parts; rigid parts suit cube/voxel characters, while a continuous mesh needs joint loops and weights to bend cleanly.

### Cited Findings
- KayKit ships rigged, animated characters with separate accessories as glTF/FBX, showing the modular skinned-character pattern. — [KayKit Adventurers](https://kaylousberg.itch.io/kaykit-adventurers)
- Crocotile supports bones and vertex weights with glTF export. — [crocotile3d.com](https://www.crocotile3d.com/)
- Forum guidance: 2-3k tris is "a better goal for a character that will be rigged" (snippet). — [Polycount comment](https://polycount.com/discussion/comment/2642421)

### Inferences
- For Mossholm's modular parts (hair, top, bottom, boots, cape) on a skinned body: every clothing part should be skinned to the same skeleton (same joint names/order), modeled slightly outside the body, with body regions hidden underneath (the project's `hides` mechanism) to avoid poke-through, a technique that matches the modular-pack pattern. Rigid accessories (helmets, held items) can stay parented to a bone/anchor as today.
- glTF skinning stores up to 4 joint influences per vertex per JOINTS_0/WEIGHTS_0 set; low-poly characters typically use 1 to 2 influences per vertex, with smooth blends only across the joint loops. General knowledge, not verified this pass.

### Gaps
- No PS1-specific source on skinning (many PS1 games used rigid segmented characters; not confirmed by a citable source in this pass).
- No sourced comparison of skinned vs rigid-part characters' cost in Bevy 0.20.
