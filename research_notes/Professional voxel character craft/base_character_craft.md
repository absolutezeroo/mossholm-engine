# The craft of high-quality voxel / low-poly game characters (base body)

Scope: workflow, proportions, silhouette, faces, colour and shading, voxel/texel density, common mistakes. Target context: about 58 voxels tall (1 voxel = 1/32 block), about 1000 triangles, Blockbench or script, glTF, rendered with a toon shader, third-person camera at 5-20 m.

Source quality note: the only first-party art-direction document found for a commercial voxel game is Hytale's "An Introduction to Making Models for Hytale" (Thomas Frick, art director, 22 Dec 2025). Veloren's contributor book has only scale rules. Most of the rest is from interviews (80.lv), tool wikis (Blockbench), pixel-art tutorials (Slynyrd) and studio blogs, and is labelled as practice or opinion below.

## 1. Workflow used by pros (reference, blocking, proportions, detail passes)

### Takeaway
Documented practice in every source is the same order: (1) decide scale and density rules, (2) block the silhouette with the fewest, largest primitives, judged zoomed out and as a flat single-colour shape, (3) add geometry only where the silhouette needs it, (4) paint or colour detail last, deliberately and sparingly, (5) test in the game's own lighting.

### Cited Findings
- Hytale (documented studio guideline): "We work as simply as possible, then slightly increase geometry and polygon count when needed" to improve the silhouette; "Simplicity is key; it doesn't mean low quality." — [Hytale, An Introduction to Making Models for Hytale (T. Frick, 2025-12-22)](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale)
- Hytale geometry rules: only cubes (6 faces) and quads (2-sided planes); no spheres ("No spheres allowed!"), no triangles, pyramids or edge loops; triangle count matters because "Triangles are a major contributor to framerate (FPS) loss." — [Hytale blog](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale)
- Hytale: name every node/bone carefully, because bones named to the system animate automatically; a third-party guide adds that the "waist" bone is the hierarchy root. — [Hytale blog](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale); [SparkedHost guide (secondary)](https://blog.sparkedhost.com/hytale/how-to-create-models-in-hytale)
- Hytale: test palettes and values in-game; in-game rendering is "the best check". For Blockbench showcase renders, disable side shadows to avoid hard edges on organic curves. — [Hytale blog](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale)
- Veloren (documented community guideline): keep the model's scale relative to world blocks in mind at all times; a character is "around 22 small scale voxels tall and 10 voxels wide" (1x2 landscape blocks, 1 block = 11 voxels); armour and weapons are modelled on a shared character template in a layer-capable editor such as MagicaVoxel. — [Veloren book, Contributing Voxel Models](https://book.veloren.net/contributors/artists/voxel-models.html); [Veloren armour guide](https://book.veloren.net/contributors/guides/adding-armor/guide.html)
- Veloren creature-modelling advice: "When modelling animals, references are very important... modelling the animal is all about making directly what you see, rather than making what you know by heart." — [Veloren devblog 88](https://veloren.net/blog/devblog-88/)
- Silhouette-first (practitioner opinion, Tommy Gunardi Teguh): block in large broad shapes and stay zoomed out "to figure out the overall silhouette of the character before getting caught up with details." — [80.lv, Character Design: Shape Language and Readability (2018)](https://80.lv/articles/character-design-shape-language-and-readability/)
- Single-colour silhouette test (voxel/pixel artist Lucas Rgznsk): "I always start by making a silhouette with a single color to check that the sprite works well"; "Each pixel/voxel has to be there for a reason"; "'more' is not necessarily 'better'." He drew character sprites in Aseprite first, then imported them into MagicaVoxel. — [80.lv, Approaching Voxel & Pixel Art (2019)](https://80.lv/articles/approaching-voxel-pixel-art)
- Sir Carma (voxel artist, MagicaVoxel): rough doodle then refine progressively ("Je gribouille sans idée très précise puis je peaufine au fur et à mesure": "I doodle without a precise idea, then refine as I go"); the best voxel art stays simple. — [3DVF interview](https://3dvf.com/dossier-1398-1-rencontre-avec-sir-carma-specialiste-voxel-art-html/); [80.lv interview](https://80.lv/articles/sir-carma-magica-voxel-was-like-having-infinite-legos-in-my-computer)
- RocketBrush studio blog (opinion): check readability in greybox before detail, texturing or animation; "If they are not [readable], adding detail later will not fix the problem." — [RocketBrush, Shape Language in Game Character Design](https://rocketbrush.com/blog/shape-language-in-game-character-design-how-to-make-characters-readable-and-consistent)
- Blockbench style guide (Minecraft style, MasterianoX): keep element count as low as possible while still depicting the object accurately, but not so low the shape becomes unrecognisable; rotated elements need a justification; a round object should be a single element, not a staircase of cubes. — [Blockbench Wiki, Minecraft Style Guide](https://www.blockbench.net/wiki/guides/minecraft-style-guide)

### Inferences
- A step-by-step skill can follow: (0) collect 2-3 references (real anatomy or costume, never another game's asset) and write a one-line character concept; (1) fix the grid (58 voxels tall, head size, density); (2) block with at most about 10-15 boxes (head, neck, torso, pelvis, upper and lower arm, hand, thigh, shin, foot) on a named bone hierarchy rooted at the pelvis/waist; (3) take front, side and 3/4 orthographic renders as flat black silhouettes at game-distance size; (4) refine the silhouette (shoulders, chest, calves, hair mass); (5) colour pass (flat material blocks); (6) detail pass (folds, seams, face); (7) in-engine check with the toon shader at 5, 10 and 20 m.
- Because Hytale and Blockbench are box/quad pipelines, "sculpted silhouette" in this style means stepping box sizes and voxel layers, not smooth geometry. The Hytale "no spheres" rule supports keeping the voxel grid honest.

### Gaps
- No public written workflow from Ephtracy (MagicaVoxel author), Qubicle or Goxel teams on characters was found; their docs cover tools, not character craft.
- The MrMGames "Viking Character" Sketchfab page was not fetched, so its exact dimensions and palette are not verified here.
- No source gives a numeric box count for a blocking pass; the 10-15 figure above is an inference.

## 2. Proportions and silhouette for readability at game camera distance

### Takeaway
Head-count sets the style: about 2-3 heads is chibi, 4-5 is the usual stylized game range, 5-6 is "standard stylized", 8+ is heroic. Exaggerate the parts that carry identity (head, hands, feet, shoulders) and push one dominant shape per character. Readability must hold as a black silhouette, in greyscale, at distance and in motion.

### Cited Findings
- Head-count ranges (aggregated, varying by source): chibi about 2-4 heads; super-deformed 2-5; stylized game characters about 5-6 vs 7-8 realistic; heroic/idealized 8+ (one guide: player characters and bosses "at a more heroic 8.5-heads tall, with slightly smaller head sizes, and longer, toned limbs"); one studio style guide sets "4-5 Heads tall (excluding hat)" for general characters. — [Wikipedia, Chibi (style)](https://en.wikipedia.org/wiki/Chibi_(style)); [Toon Boom Learn, character proportions](https://learn.toonboom.com/modules/character-design/topic/character-proportions?c=9); [Unreal forums, game character proportions](https://forums.unrealengine.com/t/need-tips-on-gamecharacters-body-proportions/93217); [Google Slides style guide (unattributed)](https://docs.google.com/presentation/d/1-A2RRMG2wreZb4JhnAZqI4R2QtbcTpubdHsDNfhJv2I/htmlpresent). These figures come from a search summary and were not each verified page by page; treat them as conventions.
- Hytale (documented): character bodies "are far from realistic. They are small, bulky, and cartoony", to match the chunky look of the world. — [Hytale blog](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale)
- Blockbench style guide: the player model is deliberately bulkier than a real human; proportion changes how shapes read: a large head suggests cuteness, an exaggerated torso and arms suggest strength. — [Blockbench Wiki, Minecraft Style Guide](https://www.blockbench.net/wiki/guides/minecraft-style-guide)
- Veloren's reference character is 22x10 voxels (height to width about 2.2:1), which is very chunky. — [Veloren book](https://book.veloren.net/contributors/artists/voxel-models.html)
- Shape language (studio blog opinion, widely repeated): rounded = "friendly or safe"; square = "stability and heaviness"; triangle = "danger or aggression"; archetypes: tank = wide, blocky, low centre of gravity; fast = angular, forward-leaning; support = soft, rounded, upright. "Proportions control emphasis" (large hands, small heads, long limbs). Common mistakes: no clear dominant shape, conflicting forms, over-detailing before the silhouette is clear, shapes that don't match the role. — [RocketBrush](https://rocketbrush.com/blog/shape-language-in-game-character-design-how-to-make-characters-readable-and-consistent)
- Readability test: the character "should remain readable in grayscale, at a distance, and in motion"; colour should "enhance readability, not replace it"; if a character reads only through colour, the shape system is too weak. — [RocketBrush](https://rocketbrush.com/blog/shape-language-in-game-character-design-how-to-make-characters-readable-and-consistent)
- Disney Family Museum silhouette exercise: fill the drawing solid black to catch lost shapes; vary proportions in size, weight and height to differentiate characters. — [Walt Disney Family Museum, silhouette activity (PDF)](https://www.waltdisney.org/sites/default/files/2020-05/T%26T_Silhouette-final2.pdf)
- Negative space (gaps between arms and torso, cut-outs in clothing or armour) strengthens a silhouette. — [Creative Bloq, strong silhouettes](https://www.creativebloq.com/art/character-design/how-to-design-instantly-recognisable-characters-using-strong-silhouettes)
- Low-res limb width (pixel art, 16x16): arms about 1 px wide, because 2 px "blend into the torso". This is a 2D rule, quoted only for the principle that limbs must stay separable from the torso. — [Pixnote, How to Draw Pixel Art Characters](https://pixnote.net/en/learn/character)
- Game characters are designed around silhouette because, in games, "there is the issue of viewpoint". — [Taylor & Francis book chapter](https://www.taylorfrancis.com/books/9781482254808/chapters/10.1201/b18373-44)
- Blender Studio (Sprite Fright): appealing stylized heads rely on "many cheats in the head shape". — [Blender Studio blog, Sprite Fright: the illusion of simplicity](https://studio.blender.org/blog/sprite-fright-the-illusion-of-simplicity)
- Age read: a higher eye line relative to nose and mouth reads older; larger eyes read younger and more exaggerated. — [80.lv, Tommy Gunardi Teguh](https://80.lv/articles/character-design-shape-language-and-readability/)

### Inferences
- With 58 voxels of height and a head about 10-11 wide (so roughly 11-13 tall with hair), the target lands at about 4.5-5 heads tall, inside the "stylized game" band. That supports an adult read without going chibi. Going below about 4 heads (head of 15+ voxels) will start to read childish; above about 6 heads (head under 10 voxels) leaves too few voxels for a readable face.
- Adult vs childish read (inference from the eye-height and head-size findings): keep the eyes around or slightly above the vertical middle of the head, give a visible neck (2-3 voxels), a defined jaw or chin step, shoulders clearly wider than the head (about 1.6-2x head width for a heroic male, about 1.3-1.5x for a slimmer build), and hands and feet slightly oversized (hand about 0.6-0.7x head width) so they read at distance.
- Body-type variation should be done mostly through big-shape ratios (shoulder/hip width, torso length, limb thickness, stance) on the same skeleton, not through small details that vanish at 20 m. Hytale's character creator reportedly keeps one blocky look while body type changes proportions ([allthings.how, secondary](https://allthings.how/hytale-avatar-customization-explained-early-access/)).
- At 20 m a 58-voxel (about 1.8 block) character covers few screen pixels, so any feature smaller than 2 voxels is effectively noise at that distance. Readability must come from the 3-5 largest shapes plus 2-3 colour masses.

### Gaps
- No source gives camera-distance-based minimum feature sizes for voxel characters. The 2-voxel threshold above is an inference; it should be validated by in-engine screenshots at 5, 10 and 20 m.
- Gender read guidance specific to voxel art was not found; the inferences are general character-design practice.

## 3. Faces at low resolution

### Takeaway
The face is the focal point and gets the highest detail density (Hytale doubles texel density on characters partly for this), but at low resolution each feature is only a few voxels. Expression comes from eyes and brows, and the main failure is "lifeless" eyes that don't show mood. Voxel-specific face tutorials are scarce; most rules here transfer from pixel art and stylized 3D.

### Cited Findings
- Hytale (documented): characters use 64 px per unit vs 32 for props, so that faces, which are "seen first and up close", get enough density; this allows eye and mouth motion and more emotion. Large pixels near the camera break immersion. — [Hytale blog](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale)
- Secondary description of Hytale's style: character textures use "more pixels for eyes, mouths, and brows than a very minimalist character would". — [allthings.how, Hytale art style explained (secondary)](https://allthings.how/hytale-texture-packs-and-art-style-explained)
- Give the face slightly more rendering priority than the rest of the body because it is the focal point; for skin, shift between bluish and reddish tones to add life. — [80.lv, Tommy Gunardi Teguh](https://80.lv/articles/character-design-shape-language-and-readability/)
- Eye height and size control the age read (higher eyes = older; bigger eyes = younger). — [80.lv](https://80.lv/articles/character-design-shape-language-and-readability/)
- Small-sprite advice (Aseprite community): "the smaller your sprite is the more details will have to be left out in order to convey the main idea"; a bigger head gives more room for expressive eyes. — [Aseprite community forum](https://community.aseprite.org/t/i-cannot-figure-out-these-eyes/24563)
- Critique received by a voxel character on gamedev.net: its eyes were "lifeless" and "we can't tell which mood the character has". This is a forum critique, not a guideline. — [gamedev.net forum (search snippet; page returned 403)](https://gamedev.net/forums/topic/715354-i-could-need-some-feedback-on-a-voxel-character/5460790/)
- Stylized eye highlights: the highlight should not be symmetrical (ZBrush course), and a big white shine plus a tiny sparkle reads as glossy (anime-eye guide). Both come from high-res contexts. — [Lynda/LinkedIn ZBrush Tips & Tricks](https://www.lynda.com/ZBrush-tutorials/Making-cartoony-eyes-3D-printing/471977/670129-4.html); [DIY.org anime eyes](https://www.diy.org/challenges/design-anime-eyes-w-diy-star-longleggedlucy)
- Expression packs for small pixel characters are built as eye/brow overlays plus closed and half-closed eye frames (LPC). — [OpenGameArt, LPC base character expressions](https://opengameart.org/content/lpc-base-character-expressions)
- Roblox's official eye-texturing doc builds eyes as layers (dark base, iris colour, inner ring, pupil), with X-symmetry on and frequent checks against the full head. — [Roblox Creator Docs, Texturing eyes](https://create.roblox.com/docs/art/characters/creating/texturing-eyes)

### Inferences
- With a head about 10-11 voxels wide, a workable layout (inference, to be validated) is: each eye 2 voxels wide x 2-3 tall (white + iris/pupil column, the pupil on the inner side looking slightly forward), 1-2 voxels between the eyes, brows as a darker 1-voxel-tall bar above each eye, nose as a 1-voxel protrusion or a 1x2 darker/lighter tone, mouth as a 2-3 voxel dark line or none at rest, ears as 1-voxel side protrusions at eye/nose height. A catch-light is optional and asymmetric if used. Brows are the cheapest lever for expression and for an adult read (thick, low, angled brows read older and sterner).
- Since faces animate in Hytale through texture swaps, an engine with separate face geometry or textures (eyes, brows, mouth on their own quads or materials) keeps expressions possible later without remodelling.
- Common face mistakes (synthesis): eyes too far apart or too low (childish or doll-like); pure-white sclera with pure-black pupil (too harsh; see colour section); symmetrical, dead-centre pupils (lifeless stare); missing brows (no expression); a mouth drawn so dark and wide it dominates the face at distance.

### Gaps
- No voxel-specific face tutorial with voxel counts was found from a named professional; the layout above is inference only.
- The Slynyrd pixelblog on faces could not be located in search.

## 4. Colour and shading (palettes, hue shifting, value contrast, per-voxel variation, baked lighting vs toon shader)

### Takeaway
Use a limited palette of hue-shifted ramps (warmer and lighter toward highlights, cooler and more saturated into shadows), clear value separation between materials, no pure white or black, and very restrained noise. Hytale paints light, AO and shadow into the textures because its renderer has no PBR; with a toon shader that lights the model, baked lighting should be reduced to form cues (folds, seams, AO in crevices), or it will fight the shader's light bands.

### Cited Findings
- Hytale (documented): paint shadows, ambient occlusion and highlights into textures to simulate complex lighting; treat each texture "as an illustration"; avoid noise, heavy grain, and perfectly flat surfaces; avoid pure white and pure black, which break in-game lighting and flatten values; shadows should never be fully desaturated and can carry subtle tints such as purple; no PBR workflow, only a small set of per-node shading modes. — [Hytale blog](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale)
- Hytale brushes: a pencil brush with opacity for details, a soft round brush with pressure opacity for smoothing and volume. — [Hytale blog](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale)
- Slynyrd ramp method (pixel artist Raymond Schlitter, 2018): 9 swatches per ramp, "20 degrees of positive hue shift between each swatch" ("20 is about as high as I go"); positive hue shift "usually results in more natural colors, warming as they become brighter"; start from the most vibrant middle swatch; brightness rises steadily, with smaller steps near 100%; saturation peaks in the middle and never hits 0 or 100%; "darker colors have more saturation"; 8 ramps at 45° hue rotation make a full palette; this gives consistent colours across a whole game. — [Slynyrd, Pixelblog 1: Color Palettes](https://www.slynyrd.com/blog/2018/1/10/pixelblog-1-color-palettes)
- Straight ramps (brightness only) look dull, and beginners often miss hue shifting. — [Blockbench Wiki](https://www.blockbench.net/wiki/guides/minecraft-style-guide); [OpenGameArt, insights on colour ramps](https://lpc.opengameart.org/node/20643)
- Practitioner forum opinion: shadows more saturated and bluer, but the darkest ones less saturated and less shifted; "there are no linear relationships". — [Pixeljoint forum](https://pixeljoint.com/forum/printer_friendly_posts.asp?TID=15138)
- Blockbench texturing rules (Minecraft style): build a ramp from the midtone, add one shadow and one highlight, then more shades with balanced steps; brush noise "adds no information to the texture"; avoid pillow shading (concentric), pancake shading (light on one side, shadow on the other regardless of form) and banding; add roughness, cracks, folds or dirt after base shading; for entities, top and front faces brighter than bottom and back. — [Blockbench Wiki, Minecraft Style Guide](https://www.blockbench.net/wiki/guides/minecraft-style-guide)
- Stylized-texture practice (Teguh): keep the diffuse near-neutral in lighting, paint light only to show surface detail (patterns, bevels), use gradients, subtle bounce light and edge definition "without overdoing it". — [80.lv](https://80.lv/articles/character-design-shape-language-and-readability/)
- Detail placement: "Having detail everywhere is as good as having no detail at all"; put dense detail where the design's mass is and leave calm areas for the eye to rest. — [80.lv](https://80.lv/articles/character-design-shape-language-and-readability/)
- Voxel palettes: colours must define simplified shapes; Lucas Rgznsk reuses the same palette for years and sets limits "to avoid making the whole thing unreadable". — [80.lv, voxel dioramas tips (Gabriel de Laubier)](https://80.lv/articles/voxel-dioramas-tips-and-tricks/); [80.lv, Lucas Rgznsk](https://80.lv/articles/approaching-voxel-pixel-art)
- Overly noisy textures or high-contrast details "break the visual hierarchy". — [RocketBrush](https://rocketbrush.com/blog/shape-language-in-game-character-design-how-to-make-characters-readable-and-consistent)
- Toon-shaded games (Guilty Gear Xrd, Arc System Works, GDC 2015): in cel shading the surface "is either lit, or not, and no value in between"; artists control shading thresholds per vertex (vertex-colour attribute) rather than painting lighting into colour; outline thickness is also driven by vertex colours; shadow colour is sometimes adjusted per material. The per-vertex control detail is secondhand (Polycount post and a Japanese CGWorld report), not from Motomura's slides, which could not be fetched. — [GDC Vault, GuiltyGearXrd's Art Style](https://gdcvault.com/play/1022031/GuiltyGearXrd-s-Art-Style-The); [Polycount thread](https://polycount.com/discussion/comment/2187337/); [CGWorld Unite Tokyo 2018 report (JP)](https://cgworld.jp/feature/201806-unite-04toonshader01-2.html)

### Inferences
- For this project (toon shader with quantised light bands, tinted shadows, rim light, AO): the vertex/voxel colours should be base albedo (local colour), not a light-baked illustration like Hytale's. Bake only light-independent cues: (a) crevice darkening at seams, armpits, under the chin and belt (1 step darker); (b) fold lines as 1-step-darker voxels with an optional 1-step-lighter voxel on the upper lip of the fold; (c) material edges. Do not bake a global top-left light direction or strong top/bottom gradients, because the shader's bands will double or contradict them. A light, uniform top-to-bottom gradient (half a step) is acceptable to keep the head and shoulders the focal point. This is opinion derived from the Hytale vs Guilty Gear contrast, not a documented rule.
- Value contrast: neighbouring materials (skin vs tunic vs belt vs trousers vs boots) should differ by at least one clear value step, not hue alone, so the character reads in greyscale (RocketBrush test). Skin and hair especially need value separation, or the head reads as one blob.
- Per-voxel variation: keep random jitter small (about 2-4% in value, about 2-5° in hue) and apply it per material, not per voxel independently everywhere; at 20 m it should be invisible. Noise above that conflicts with the Hytale and Blockbench "no noise" rules. Prefer structured variation (fold lines, seams, stitches, wear on edges) over random noise.
- Palette size: about 3-5 swatches per material ramp (dark, base, light, plus optional accent and deep crevice), total about 20-40 colours for a full character. This fits the "limited palette" practice; the numbers are inference.
- Avoid pure black (#000) and pure white (#FFF): eye whites should be a slightly warm or cool off-white, pupils a very dark tinted colour (deep blue-brown).

### Gaps
- No source quantifies "how much" per-voxel noise is acceptable; the percentages above are inference to validate visually.
- Motomura's own slides on texture painting for cel shading could not be fetched (connection reset), so the "flat base colour, lighting via thresholds" claim rests on secondary sources.

## 5. Texel / voxel density consistency across body, clothes and accessories

### Takeaway
One density per asset class is the professional norm: Hytale uses exactly 64 px per unit for characters, cosmetics, tools and weapons, and 32 for props and blocks, with stretching capped at 0.7-1.3x. Mixed resolutions ("mixels") are the most-cited amateur tell.

### Cited Findings
- Hytale (documented): textures are multiples of 32 px; characters, cosmetics, tools, weapons and food use 64 px per unit; props and blocks use 32 px per unit; stretching is allowed only for small adjustments such as avoiding Z-fighting, with each node kept between 0.7x and 1.3x on any axis, beyond which pixels visibly distort. — [Hytale blog](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale)
- Blockbench style guide: "a pixel on the texture corresponds to a pixel on the model", with no squashing or stretching; avoid elements smaller than 1 unit and overly inflated elements; avoid drawing on scaled-up textures, since conflicting resolutions look "off-balance" and unpolished. — [Blockbench Wiki, Minecraft Style Guide](https://www.blockbench.net/wiki/guides/minecraft-style-guide)
- General texel density: uniform density gives a consistent look; uneven detail across a mesh usually signals unbalanced density. — [hannesdelbeke wiki, texel density](https://hannesdelbeke.github.io/wiki/texel%20density); [BlenderKit docs, proper texel density](https://blenderkit.com/docs/tutorials/most-common-upload-problems/proper-texel-density)
- Veloren: a single small-voxel scale applies to figures and objects (11 small voxels per landscape block), and armour and weapons are built on the same character template. — [Veloren book](https://book.veloren.net/contributors/artists/voxel-models.html)

### Inferences
- For this project: one voxel = 1/32 block everywhere on characters and equipment. Attachments (armour, hair, weapons) must snap to the same 1/32 grid and must not be scaled non-uniformly. If anything is scaled, keep it within Hytale's 0.7-1.3x tolerance and prefer integer re-modelling.
- Clothing layered over the body should add whole voxels (+1 voxel shell) rather than fractional inflation; the toon outline will expose any half-voxel offsets.
- An automated review can check this: every box dimension and position is an integer multiple of 1/32 block; any texture/vertex colour sampling is one colour per voxel face.

### Gaps
- No Blockbench-specific article on mixed-density mistakes beyond the style guide was found.

## 6. Common mistakes and critique checklist

### Takeaway
No single published "pro checklist" for voxel characters was found. The checklist below is assembled from the documented rules above (Hytale, Blockbench, Veloren) and practitioner advice (80.lv, RocketBrush, Slynyrd). Each item is tagged with its source type.

### Cited Findings
- Hytale "avoid" list (documented): spheres, triangles, pyramids, edge loops; pure white and pure black; stretching beyond 0.7-1.3x; noise, heavy grain, flat surfaces; PBR-style material effects. — [Hytale blog](https://hytale.com/news/2025/12/an-introduction-to-making-models-for-hytale)
- Blockbench "avoid" list (tool wiki): staircase slants and curves; unjustified rotations; mixels (sub-unit or inflated elements, scaled textures); brush noise; banding; pillow and pancake shading; overused or inconsistent dithering; straight ramps. — [Blockbench Wiki](https://www.blockbench.net/wiki/guides/minecraft-style-guide)
- Shape-language mistakes (studio blog): no dominant shape, conflicting forms, detail before silhouette, shapes that don't match the role; readability in greyscale, at distance and in motion. — [RocketBrush](https://rocketbrush.com/blog/shape-language-in-game-character-design-how-to-make-characters-readable-and-consistent)
- Detail everywhere = no detail; small details must support the main silhouette. — [80.lv, Teguh](https://80.lv/articles/character-design-shape-language-and-readability/)
- Flat single-colour silhouette check; every voxel must have a reason. — [80.lv, Lucas Rgznsk](https://80.lv/articles/approaching-voxel-pixel-art)
- Lifeless eyes, unreadable mood (forum critique of a voxel character). — [gamedev.net (snippet)](https://gamedev.net/forums/topic/715354-i-could-need-some-feedback-on-a-voxel-character/5460790/)

### Inferences
Proposed review checklist (each item phrased as a yes/no test; "[D]" = documented rule from a cited source, "[P]" = practitioner opinion, "[I]" = my inference):

Silhouette and proportions
1. [P] Rendered as a flat black shape (front, side, 3/4), is the character identifiable and is the pose readable? Are arms separated from the torso by negative space in the default pose?
2. [P] Is there one dominant shape (round, square or triangular) that matches the character's role?
3. [I] Is the head-count about 4.5-5 (for 58 voxels), and do shoulders read wider than the head?
4. [I] Do hands and feet read at 20 m (not thinner than 2 voxels)?
5. [P] Does it still read in greyscale (value separation between skin, hair, top, bottom, boots)?

Geometry
6. [D] Only boxes and 2-sided quads; no spheres, pyramids or stray triangles; triangle budget respected (about 1000).
7. [D] Every element on the 1/32 grid, no sub-voxel elements, no stretching beyond 0.7-1.3x, no inflated shells.
8. [D] Bones named to the skeleton convention, with the root at the waist/pelvis; pivots at joints.

Face
9. [D] The face has the most detail density on the model.
10. [I] Eyes at or slightly above head mid-height, separated by 1-2 voxels; distinct brows; pupils not dead-centre; no pure white or pure black.
11. [P] At 5 m, can the mood be read (neutral, determined, etc.)?

Colour
12. [D] No pure #000 or #FFF; shadows tinted, not grey.
13. [P] Hue-shifted ramps (warmer highlights, cooler shadows), 3-5 steps per material, limited total palette.
14. [D/P] Noise restrained; variation is structured (folds, seams, wear), not random grain; no banding, pillow or pancake shading.
15. [I] With a toon shader, no baked directional light in the albedo; only crevice and fold cues.
16. [P] Detail concentrated in focal areas (face, chest, belt, hands), with rest areas left calm.

Consistency and validation
17. [D] Same voxel density on body, clothing, hair and accessories.
18. [D] Checked in-engine with the real shader and lighting, not only in the editor.
19. [I] Screenshots at 5, 10 and 20 m and in motion (walk cycle) reviewed before sign-off.
20. [D/I] Built from references and original design only; no copying of another game's assets (Veloren's "model what you see", and the task constraint).

### Gaps
- No published critique checklist from a named voxel professional was found; the checklist above is a synthesis.
- Hytale's Blockbench example files and plugin docs were not inspected in detail (only the blog and plugin listing were seen), so any further density, naming or shading-mode rules they contain are not captured here.
