# Design quality and appeal of stylized low-poly / blocky / pixel-textured 3D characters

Research date: 2026-12-20. Scope: art direction and player experience (not pipeline or tech), for Mossholm (realistic survival voxel sandbox, toon shader, first and third person, many players on screen, base player in shirt, trousers, belt and shoes, owner prefers Hytale's soft, clean painting). Sources are marked [primary] (studio or author statement), [secondary] (press or analysis) or [community] (forums, guides). Older sources are marked with their year. Everything is ideas only: no asset is to be copied.

Note on the research itself: about 20 tool calls. Several primary pages did not load (minecraft.net timed out twice, the Kotaku GDC Overwatch article returned 404, and the hytale.com original of the art-direction post was not found). Where a finding comes from a search-engine summary and not from a page I read, it is marked "(search summary)".

## 1. Character design fundamentals applied to stylized low poly (shape, proportion, appeal, value, color)

### Takeaway
The silhouette comes first and is designed before anything else. Interior detail is then grouped into a few large value shapes, with a clear value hierarchy and "areas of visual rest". Color carries team or identity and is reserved for accents. Shadows are tinted, never black. Proportions are chosen for the reading you want: about 3 heads reads young and cute, 5 to 6 heads reads as an adult. Hytale's own rule is "small, bulky, cartoony".

### Cited Findings
**Silhouette first (verified, primary):**
- Valve's TF2 character pipeline is ordered "1. Character silhouette 2. Interior shapes 3. Model sheet 4. 3D Model 5. Character Skin 6. Final Character in game". The silhouette is the "Building block of character design" and must be "Identifiable at first read". Artists "Solve design problems using silhouette only" and "Solve interior design with shadow shapes". The design is worked out "in three quarter pose" and must "Keep it iconic". — [Mitchell, "Stylization with a Purpose", GDC 2008 slides (old, 2008), primary](https://cdn.fastly.steamstatic.com/apps/valve/2008/GDC2008_StylizationWithAPurpose_TF2.pdf)
- The silhouettes of TF2's nine classes "were carefully designed to be very distinct from one another", through body proportions, weapons, footwear, hats and clothing folds, and the characters are identifiable as pure silhouettes (search summary). — [Mitchell, Francke, Eng, "Illustrative Rendering in Team Fortress 2", NPAR/SIGGRAPH 2007 (old), primary](https://www.cs.princeton.edu/courses/archive/fall07/cos597B/papers/mitchell-team-fortress.pdf)
- Riot: silhouette is "the single most important thing for champion recognition". Each champion needs a "defining primary characteristic" that stays consistent across skins. The shape should hint at role (a bow means ranged; bulkier means tank). Facing direction should be readable from the silhouette alone. Animation is a secondary cue and must not carry recognition alone. — [Riot, "Clarity in League", 2021-03-12, primary](https://www.leagueoflegends.com/en-gb/news/dev/clarity-in-league/)
- Overwatch: at GDC, art director William Petras said identifying characters mid-battle was the team's main need. The team checked whether a new silhouette resembled an existing hero's, and an art director pushed them to exaggerate features so heroes read at a distance (search summary of press coverage of the GDC 2017 panel; the Kotaku original returned 404). — [Cook and Becker, "Designing Overwatch", secondary](https://cookandbecker.com/en/article/378/designing-overwatch.html)
- Blizzard's own material says skins must not radically change a character's silhouette (search summary). — [Overwatch blog, concept artist article, primary](https://overwatch.blizzard.com/en-gb/news/23537427)

**Interior design: value hierarchy and visual rest (verified, primary and analysis):**
- TF2 color swatch rules: "Highest contrast at chest level, where weapon is held" and a "Gradient from dark feet to light chest". — [GDC 2008 slides (old), primary](https://cdn.fastly.steamstatic.com/apps/valve/2008/GDC2008_StylizationWithAPurpose_TF2.pdf)
- TF2 adopted J. C. Leyendecker's conventions: "Shading obeys a warm-to-cool hue shift. Shadows go to cool, not black". "Saturation increases at the terminator… The terminator is often reddened". "interior details such as clothing folds are chosen to echo silhouette shapes". "Silhouettes are often emphasized with rim highlights rather than dark outlines". — [GDC 2008 slides (old), primary](https://cdn.fastly.steamstatic.com/apps/valve/2008/GDC2008_StylizationWithAPurpose_TF2.pdf)
- From Gooch shading, as cited by Valve: "Extreme lights and darks are reserved for edge lines and highlights". — [GDC 2008 slides (old), primary](https://cdn.fastly.steamstatic.com/apps/valve/2008/GDC2008_StylizationWithAPurpose_TF2.pdf)
- Analysis comparing TF2 and Overwatch: "TF2 characters have a much stricter value hierarchy". "TF2 designs have larger areas of visual rest". Several Overwatch heroes "fail to establish strict definition between light and dark values" and have "areas of visual noise that do not read well at a distance". The proposed fix is to "Eliminate the small details, or bring their values closer together". — [Xavier Coelho-Kostolny via 80.lv, 2017-09-11 (old), secondary/opinion of a professional artist](https://80.lv/articles/comparing-team-fortress-2-and-overwatch-art-direction)

**Hytale's stated principles (primary statement, but read on a mirror, not on hytale.com):**
- Four pillars. Immersive. Fantasy: each character gets its own personality, even when archetypes are reused. Stylized: models iconic and readable, "Simplicity is key; it doesn't mean low quality". Flexible: simple primitives that players can understand and edit. The style target is "A modern, stylized voxel game, with retro pixel-art textures". — [Thomas Frick (Hytale art director), "An Introduction to Making Models for Hytale", undated mirror](https://live-template.vercel.app/blog/an-introduction-to-making-models-for-hytale)
- Characters should be "small, bulky, and cartoony". Props and blocks should be "toylike, with pure, iconic shapes". Use cubes and quads only, no spheres, and add geometry only where it improves the silhouette. Stretch each node by no less than 0.7x and no more than 1.3x per axis, or the pixels look stretched. — [same](https://live-template.vercel.app/blog/an-introduction-to-making-models-for-hytale)
- Texel density: characters, attachments, cosmetics, tools, weapons and food at 64 px per unit; props and blocks at 32 px per unit. Faces get extra detail. — [same](https://live-template.vercel.app/blog/an-introduction-to-making-models-for-hytale); the figures are corroborated by [Sparked Host guide, community](https://blog.sparkedhost.com/hytale/how-to-create-models-in-hytale) and [Hytale Modding wiki, community](https://hytalemodding.dev/en/docs/established-information/server/content-categories/art-assets). The wiki says the 64 px figure for mobs is unconfirmed.
- Painting: "Treat each texture as an illustration". Paint or bake shadows, AO and highlights into the texture. Avoid noise, heavy grain and perfectly flat surfaces. Use a pencil for color blocking, a soft round brush for volume and an opacity pencil for polish. Avoid pure white and pure black, because they "break lighting and ruin values". Add color to shadows instead of desaturating them; "a hint of purple can make a model more vibrant". Hytale does not use PBR (roughness, normal maps). Models should look good without effects. — [same](https://live-template.vercel.app/blog/an-introduction-to-making-models-for-hytale)
- Hypixel says it designs "all of Hytale's characters and items with blocks and planes in mind". — [hytale.com fan art showcase, 2019 (old), primary](https://hytale.com/news/2019/7/hytale-fan-art-showcase-vol-2)

**Proportions and shape psychology (convention, secondary):**
- Characters of 3 heads or fewer read as cute and young. The average adult character is 5 to 6 heads tall. — [O'Reilly, *Cartooning: Character Design*, ch. 9, secondary](https://www.oreilly.com/library/view/cartooning-character-design/9781560109679/xhtml/ch09.html)
- Bancroft (2006), as cited in a student paper: villains are often built on dominant triangles, and contrasting proportions between characters create visual interest (search summary; Bancroft's own text was not read). — [Medium, "The Shape of Character Design", secondary](https://medium.com/media-reflections-past-present-future/the-shape-of-character-design-78c66eb97518)
- Overwatch concept art uses simple, familiar shapes such as squares and circles to evoke ideas like sturdiness (search summary). — [Overwatch blog, primary](https://overwatch.blizzard.com/en-gb/news/23537427)
- Blender Studio (*Sprite Fright*): "get back to strong shape language with details that don't undermine that". — [Blender Studio blog, primary](https://studio.blender.org/blog/sprite-fright-the-illusion-of-simplicity)
- Appeal is one of the 12 principles in Thomas and Johnston's *The Illusion of Life*. There is evidence that people respond to babylike features such as a big head and big eyes (search summary). — [Medium, secondary](https://medium.com/@watsonwelch/why-do-we-like-characters-who-are-cartoons-babylike-or-animals-99b5fa8f36b0)

### Inferences
- A consistent rule set across studios: silhouette, then a few large interior value shapes, then color accents, then small detail last and only where it does not break up the big shapes. Valve, Riot, Blizzard and Hytale order the work the same way.
- The owner's "Hytale soft" taste is consistent with the TF2/Leyendecker rules: cool, tinted shadows instead of black; extremes of value only on edges and highlights; no hard dark lines inside the form. This favors rim highlights over heavy ink outlines for silhouette separation.
- For a survival game with no armour on the base player, the silhouette has to come from body proportions, hair, headwear, held tool and the bag or cloak, not from armour. Equipment that changes the silhouette (tools, backpacks, hats) is the main identity lever, and those slots deserve the most design effort.
- Proportions: about 3 heads reads child or chibi, which conflicts with "realistic survival". Hytale-like characters (small, bulky, large head) sit at roughly 4 to 5 heads; this is my estimate, as no official figure was found. A 4 to 5 head adult keeps face readability in third person while still reading as an adult. Hands and feet slightly oversized help gestures and tool grips read.
- Shape language in a cuboid style is limited: every primitive is a box. Circle, square and triangle language has to come from the overall mass arrangement (taper, stacking, widths of the torso versus the hips), from stepped edges, and from painted shapes in the texture.

### Gaps
- Bancroft's *Creating Characters with Personality* was not read directly; the claims attributed to it are second-hand.
- No official head-height figure for Hytale's player model was found.
- The original hytale.com URL of the Frick post was not found; the mirror's content is consistent with community guides but not verified against the original.

## 2. Case studies: how blocky, low-poly and pixel-3D games make characters appealing

### Takeaway
Hytale is the best-documented and closest reference: cubes and quads, double texel density on characters (64 versus 32 px per unit), hand-painted volume with tinted shadows, no PBR, and extra pixels for eyes, mouths and brows. TF2 is the canonical source for readability rules. For most of the other listed games (Cube World, Trove, Veloren, Teardown, A Short Hike, Townscaper, DQB, Lego) no first-hand art-direction source was found within the budget.

### Cited Findings
- **Hytale**: see section 1. In addition, secondary guides say characters use more pixels for eyes, mouths and brows than a minimalist character would, so the faces can carry expressions. — [allthings.how, avatar customization (Hytale early access), secondary](https://allthings.how/hytale-avatar-customization-explained-early-access/). Hytale's art direction prompted social media debate in January 2026 ("just Minecraft forced to high resolution, or made creepy"), and the developer responded (not read; title only). — [Game*Spark, 2026-01-19, secondary](https://www.gamespark.jp/article/2026/01/19/161723.html)
- **Minecraft Legends** (2023): Mojang art lead Telemachus Stavropoulos said the goal was a balance between "grounded" and "idyllic". Creatures were keyframe-animated, not procedural like vanilla Minecraft. Familiar mobs were redesigned for the game's style (search summary; the minecraft.net page timed out). — [minecraft.net, "Minecraft Legends Dev Diary: Art and Visuals", 2023, primary](https://www.minecraft.net/en-us/article/minecraft-legends-dev-diary-art-and-visuals). Creative director Magnus Nedfors said the game had to keep a hard-to-define "Minecraft feel" (search summary). — [PC Gamer, 2023, secondary](https://pcgamer.com/minecraft-legends-brings-down-the-tempo-of-typical-strategy-games-mojang-says)
- **Sea of Thieves** (2018, old): Rare's art director Ryan Stevenson's GDC talk "Visual Adventures on Sea of Thieves" covers how "a few simple rules" across all visuals created the stylized look. — [80.lv summary of GDC 2018, secondary](https://80.lv/articles/gdc18-visual-adventures-on-sea-of-thieves). Characters were meant to be "ugly" and crooked but appealing and relatable, like figureheads carved from wood. A generator builds characters at the press of a button and players customize from there (search summary, artist portfolio). — [clapstone ArtStation, community](https://clapstone.artstation.com/projects/3oEKEg)
- **Team Fortress 2** (2007 to 2008, old): see section 1. The read hierarchy is Team (color), then Class (silhouette, proportions, weapons, hats, folds), then Selected weapon (highest contrast at chest level). — [GDC 2008 slides, primary](https://cdn.fastly.steamstatic.com/apps/valve/2008/GDC2008_StylizationWithAPurpose_TF2.pdf)
- **Cube World**: no design statement by Wollay was found. A TIGSource commenter's complaint that characters use smaller voxels than the terrain is an opinion, not a statement by the developer. — [TIGSource, community](https://www.tigsource.com/?p=24268)
- **Voxel faces in general** (Shadows of Doubt devblog): a big challenge with voxel faces is adding subtle differences to create diversity (search summary). — [ColePowered devblog, primary for that game](https://colepowered.com/?p=35199)

### Inferences
- Hytale and TF2 converge on the same ideas: hand-painted volume, tinted shadows, readable silhouette first, and effects that must not be needed for the model to look good.
- Minecraft Legends shows a "grounded yet idyllic" target compatible with Mossholm's "realistic survival, cartoon style". Keyframe animation was chosen over procedural animation for personality.
- Sea of Thieves shows that a crude, "ugly-appealing" grounded look can be very likable when the rules are consistent, and that a generator plus customization scales identity to many players.

### Gaps
- No first-hand sources found for Trove, Veloren, Teardown, A Short Hike, Townscaper, Dragon Quest Builders, Lego games or Cube World character design. Any claim about them would be from memory and is excluded.
- The Minecraft Legends and Dungeons face, eye and hand design could not be verified (the page timed out).

## 3. Faces and expressions at low resolution

### Takeaway
In cuboid and pixel styles, the face is painted, not modeled. Readability comes from spending more texels on the face (Hytale gives faces extra detail inside a 64 px per unit character) and from a modular face made of eyes, brows and mouth that can be swapped or animated for expressions and blinks.

### Cited Findings
- Hytale: faces get extra detail, because large pixels near the camera distract from the world. — [Frick, mirror](https://live-template.vercel.app/blog/an-introduction-to-making-models-for-hytale)
- Hytale's official post (search summary of its truncated text): "higher density for characters allows for details on skin, tattoos, makeup, eye and mouth motion". — via [search on the Hytale model post](https://live-template.vercel.app/blog/an-introduction-to-making-models-for-hytale)
- Hytale avatars have facial expressions and emotes tied to gameplay, some automatic. The same face structure as the Character Creator (eyes, brows, mouth lines) drives them. — [allthings.how, secondary](https://allthings.how/hytale-avatar-customization-explained-early-access/)
- Hytale mods edit vanilla faces, eye shapes and mouth shapes separately, which suggests they are separate, swappable assets. — [CurseForge, "Damis avatar faces for wardrobe", community](https://www.curseforge.com/hytale/mods/damis-avatar-faces-for-wardrobe/install)
- Roblox dynamic heads blink with rigged poses ("LeftEyeClosed" and "RightEyeClosed" combined). — [Roblox Creator Docs, primary](https://create.roblox.com/docs/avatar/dynamic-heads/animating-dynamic-heads)

### Inferences
- Three implementation families, matching the three candidate styles:
  - Cuboid with pixel texture (Hytale-like): eyes, brows and mouth as separate texture layers or thin quads layered over the head, swapped or UV-offset for blinks and emotions. This is the cheapest option and keeps the face crisp.
  - Low poly rendered as pixel art (t3ssel8r-like): at the final low render resolution the face is only a few screen pixels in third person, so the face must be extremely simple (two dark eye pixels, maybe brows) and expressions read mostly through head and body pose.
  - PS1 style: a painted face on a 64 to 128 px texture; expressions by texture swap, which is period-authentic.
- Keep the eye design the anchor of appeal: large, simple shapes with one highlight pixel, no hard black outline around the face, and the mouth often hidden at rest, so it can appear for emotions.
- In first person, the player never sees their own face. Faces matter for other players in third person at 2 to 10 m, and for the character creator and inventory preview. Beyond about 10 m only silhouette and color read.

### Gaps
- No source confirming whether Hytale's blink is a texture swap or a rigged geometry animation.
- No verified source on how Minecraft Legends animates faces.

## 4. Readability in a multiplayer survival game

### Takeaway
Use a fixed read hierarchy. At distance, identity reads from silhouette plus one or two strong color fields. At mid range, the held item reads through high contrast at chest and hand level. Up close, the face and clothing details read. Silhouettes alone fail in crowds, so color identity (player-chosen key colors) and value contrast must carry crowds, and rim light is the stylized way to separate characters from the background.

### Cited Findings
- TF2 read hierarchy: "Team: Friend or Foe? Color"; "Class: Run or Attack? Distinctive silhouettes, Body proportions, Weapons, Shoes, hats and clothing folds"; "Selected weapon: What's he packin'? Highest contrast at chest level". — [GDC 2008 slides (old), primary](https://cdn.fastly.steamstatic.com/apps/valve/2008/GDC2008_StylizationWithAPurpose_TF2.pdf)
- "Characters must be readable quickly by other players" under all lighting conditions (search summary of the 2007 slides). — [Valve NPAR07 slides (old), primary](https://cdn.fastly.steamstatic.com/apps/valve/2007/NPAR07_IllustrativeRenderingInTeamFortress2_Slides.pdf)
- Overwatch heroes are "instantly recognizable by their silhouettes" but "become unreadable next to each other". TF2's colors "ALWAYS contrast". Tracer reads because of a single bright color field. — [80.lv, 2017 (old), secondary](https://80.lv/articles/comparing-team-fortress-2-and-overwatch-art-direction)
- Riot: noise should be kept minimal, since clutter compounds in teamfights. Skins must be "clear no matter which map you're on". The attention an element grabs should match its importance. — [Riot, 2021, primary](https://www.leagueoflegends.com/en-gb/news/dev/clarity-in-league/)
- TF2 shading for readability: Half Lambert "pull[s] the light all the way around" so the form reads even on the unlit side, plus a broad rim term ("krim broad, constant exponent", rim Fresnel (1-(n·v))^4, rim mask texture) to outline the silhouette with light. — [GDC 2008 slides (old), primary](https://cdn.fastly.steamstatic.com/apps/valve/2008/GDC2008_StylizationWithAPurpose_TF2.pdf)
- 3D pixel art (t3ssel8r-like): one-pixel outlines from depth and normal edges, with highlights only on convex edges; low-poly models with clearly defined outer edges work best. — [David Holland, "3D Pixel Art Rendering", 2024-09, updated 2025-05, community/technical](https://davidholland.netlify.app/articles/3d-pixel-art-rendering)

### Inferences
- Proposed distance bands for Mossholm (my synthesis, to be validated by tests):
  - 30 m and more: a 1 to 2 color blob plus the silhouette (hat, bag, held tool). The nameplate does the identification. Clothing key colors must be large fields (shirt, trousers), not small trims.
  - 10 m: tool type, posture and animation, the primary and secondary colors, hair color.
  - 2 to 5 m: face, expression, belt, material detail.
- Telling players apart with basic clothing only: give each player two or three tintable key colors on large areas (shirt, trousers, hair), plus a hair or headwear silhouette. Keep the clothing texture values in a narrow mid range so any tint stays readable. Avoid many tiny tinted trims, which turn to noise at distance.
- Lighting (night, caves, colored RGB light): a narrow-value painted texture plus toon bands can go muddy in the dark. A Half-Lambert-like wrap and a modest rim term keep the silhouette readable. The rim tint should follow the dominant light color so it does not glow under colored light. Avoid pure black and pure white in albedo so the light engine keeps headroom (Hytale's rule).
- Outlines: TF2 and Hytale avoid dark ink outlines inside the form. For the owner's taste: no dark interior lines, a silhouette outline only if it is thin and tinted (darker than the local color, not black), or a rim highlight. In the pixel-art render style, convex-edge highlights replace both.
- In first person, the held item and hands occupy the screen, so they get the face-level texel density and the cleanest painting.

### Gaps
- No primary source on the readability of crowds of 100 or more players in a sandbox, or on nameplate versus art identification.
- No measured data on readable distances for a given texel density.

## 5. Grounded-yet-stylized clothing for "realistic survival, cartoon style"

### Takeaway
"Grounded" comes from believable materials and construction (seams, stitched patches, belts, wool versus linen versus leather value and texture differences), expressed with a few painted shapes, not with noise or PBR. Clothing folds are chosen to echo the silhouette (TF2), and materials are told apart by value, hue and pattern scale rather than micro-detail.

### Cited Findings
- "interior details such as clothing folds are chosen to echo silhouette shapes". — [GDC 2008 slides (old), primary](https://cdn.fastly.steamstatic.com/apps/valve/2008/GDC2008_StylizationWithAPurpose_TF2.pdf)
- Hytale: avoid noise, heavy grain and perfectly flat surfaces; paint volume with soft brushes; no PBR; models should look good without effects. — [Frick, mirror](https://live-template.vercel.app/blog/an-introduction-to-making-models-for-hytale)
- Hytale's art team is said to use strict guidelines so outfits look consistent. — [allthings.how, secondary](https://allthings.how/hytale-texture-packs-and-art-style-explained)
- Minecraft Legends aimed for a balance between "grounded" and "idyllic" (search summary). — [minecraft.net 2023, primary](https://www.minecraft.net/en-us/article/minecraft-legends-dev-diary-art-and-visuals)
- Sea of Thieves: crooked, "ugly" yet appealing characters, like wooden figureheads (search summary). — [clapstone ArtStation](https://clapstone.artstation.com/projects/3oEKEg)
- PS1-style guides: big color clusters replace realistic detail. — [3D AI Studio blog, community](https://www.3daistudio.com/blog/ps1-graphics-how-to-make-ps1-style-3d-models)

### Inferences
- A material vocabulary for the base outfit:
  - Linen shirt: light, low saturation, soft large folds, a visible seam or collar line.
  - Wool trousers: mid value, a slightly warmer or cooler hue, a sparse pattern of 1 to 2 px marks.
  - Leather belt and shoes: the darkest value on the body (but not black), a 1 px highlight on the top edge, a buckle as the one specular accent.
- This also gives a TF2-like gradient: shoes darkest, the waist accent at the belt, a light chest.
- Sewn patches and frayed hems tell "survival" without armour. Keep them as a few large shapes; avoid scratch noise.
- Valheim and Enshrouded are not blocky; their clothing art direction could not be sourced and should not be used as evidence.

### Gaps
- No sourced interview found on Valheim or Enshrouded character clothing (the results covered environments or general direction only).

## 6. Objective evaluation methods (and style-specific notes)

### Takeaway
Every character and accessory should pass a fixed battery of tests: silhouette blackout, front, side and three-quarter views; a greyscale value check with 3 to 4 value groups; a squint or blur test; a downscale or distance test at the game's real sizes; a crowd lineup; and lighting tests (day, night, cave, colored light). The studios cited work this way (silhouette-only design, three-quarter pose, paint-overs, in-game validation of values).

### Cited Findings
- Silhouette-only problem solving and the three-quarter view: "Solve design problems using silhouette only"; "Work out design in three quarter pose"; "Solve 3 quarter design with screenshots / paintovers"; "Match silhouette to model sheet". — [GDC 2008 slides (old), primary](https://cdn.fastly.steamstatic.com/apps/valve/2008/GDC2008_StylizationWithAPurpose_TF2.pdf)
- Overwatch's check of whether a new silhouette resembles an existing hero's, and whether abilities would add too much clutter (search summary). — [Cook and Becker](https://cookandbecker.com/en/article/378/designing-overwatch.html)
- Riot's test of how a champion looks "shrouded in darkness", and its rule that skins be clear on every map. — [Riot 2021](https://www.leagueoflegends.com/en-gb/news/dev/clarity-in-league/)
- Hytale: check each asset against the pillars; validate palettes and values in game; check the stretch limits (0.7x to 1.3x). — [Frick, mirror](https://live-template.vercel.app/blog/an-introduction-to-making-models-for-hytale)
- The 80.lv analysis method: side-by-side lineups show that strong individual silhouettes still blend in groups, and that small details should be removed or their values brought closer together. — [80.lv 2017](https://80.lv/articles/comparing-team-fortress-2-and-overwatch-art-direction)
- PS1-style guides: "validate … distant readability … using the project's camera and settings". — [Tripo3D blog, community](https://www.tripo3d.ai/blog/how-to-create-ps1-style-3d-models)

### Inferences
**Proposed checklist (synthesis; each step is cheap to automate as a render-to-PNG test in a headless or debug_remote screenshot workflow):**
1. Blackout silhouette in front, side, three-quarter and back views: is the character or variant identifiable, and is the held tool readable? Compare against every other variant in a lineup: no two silhouettes should be confusable.
2. Greyscale: the character resolves into 3 to 4 value groups. The darkest is at the feet or belt, not the face, and the lightest areas are around the chest and face. No pure black or white in the albedo. Value steps between neighboring materials are large enough to survive a blur.
3. Squint or blur test (Gaussian blur, or downscale to 1/8): only the big shapes and the face remain, without noisy speckle.
4. Distance test at real screen sizes: render at the in-game FOV at 5, 10 and 30 m. Record the character's pixel height at each distance and check the read hierarchy (section 4).
5. Crowd lineup: 10 to 20 randomized players side by side, in daylight and at night. Count confusable pairs. Check that key-color tints stay distinguishable, including for color-blind viewers (simulate deuteranopia).
6. Lighting matrix: noon, dusk, night with no light, cave with a torch, colored RGB light. The silhouette must still separate from the background (rim or wrap light).
7. Five-second test with players: show a screenshot for 5 s, then ask who was who and what they held. This is an A/B between variants.
8. Style consistency: texel density, palette and stretch limits are within the spec, and the painting rules hold (tinted shadows, no noise).

**Style-specific notes (inference):**
- **Hytale-like cuboids plus pixel textures**: the risk is pixel-density mismatch and stretched texels (keep within 0.7x to 1.3x). Silhouette variety is limited to boxes, so headwear, hair and tool shapes must carry it. The face is painted and can have high texel density. It fits the owner's "soft, narrow value" taste best, and it is the most moddable (the Flexible pillar).
- **Low poly rendered as pixel art (t3ssel8r)**: identity at distance is extremely compressed, since a character can be 20 to 40 screen pixels tall. Use big flat color fields, one-pixel outlines and convex-edge highlights. Faces nearly vanish in third person. Readability tests must be run at the final internal resolution, not on the model.
- **PS1-style low poly plus pixel textures**: 64 to 128 px textures, affine warping and vertex jitter add noise, so keep a controlled amount to protect the silhouette and face. Faces as texture swaps. The "crunchy" look fights the "soft, clean" taste; it suits a horror or retro tone more than a cozy survival one.

### Gaps
- No primary source found for a formal "5-second test" or quantitative crowd-readability metric in games; these are standard UX and art-review practice, but not sourced here.
- The "3-value rule" is a common painting heuristic; no primary game-industry source was read for it (TF2's value hierarchy and gradient are the closest sourced equivalent).
