# Landscape readability, world-design principles and POI pacing for a procedural cartoon voxel MMO

Scope: complements `stylized_games.md` (BotW triangles basics, Enshrouded, Cube World, Veloren) and `biomes_features_structures.md` (Skyrim/Fallout 60 s rule via Adamkiewicz, Minecraft structure spacing, Veloren spot frequencies). Facts already recorded there are not repeated unless new detail was found.

Our reference values (from the brief, not researched): walk 4.3 m/s, sprint 5.6 m/s, 1 block = 1 m, view distance about 8 chunks × 32 = 256 blocks.

Unit conversions used below: 1 yard = 0.9144 m; 1 inch = 0.0254 m.

## 1. Developer principles for readable, memorable open-world landscapes

### Takeaway
The firmest primary rules are Sucker Punch's: something should be *calling to the player* at least every 30 s of travel, using a three-tier "weenie" hierarchy (flags, short flags, breadcrumbs). Nintendo's rule is to vary the visibility of attractions ("gravity") rather than space them evenly. The Level Design Book adds that a landmark only works through local contrast and relevance, and that open-world players don't follow framed views. Kevin Lynch's five elements (paths, edges, districts, nodes, landmarks) are the vocabulary the Level Design Book uses for mental maps.

### Cited Findings
**Ghost of Tsushima (Sucker Punch, Parker Hamilton, GDC 2021, "Exploration in Ghost of Tsushima: Letting the Island Guide You")**
- Landmarks are called "weenies", a term borrowed from Disney Imagineering for tall visual landmarks that act as central attractions. — [Game Developer, "A taxonomy of weenies"](https://gamedeveloper.com/design/a-taxonomy-of-weenies-the-landmarks-that-define-i-ghost-of-tsushima-i-)
- Taxonomy — [same source](https://gamedeveloper.com/design/a-taxonomy-of-weenies-the-landmarks-that-define-i-ghost-of-tsushima-i-):
  - **Flags**: tall landmarks that stand out against the skyline (smoke signals, buildings, a red maple tree, a flock of birds), which can emerge from tree canopies. Flags have different visibility ranges depending on their priority.
  - **Short flags**: tall objects visible only within a short radius, meant to confirm the player's instinct that something is there. Hamilton was critical of them because they often can't be seen from far away.
  - **Breadcrumbs**: ground-level markers (torii gates leading to hidden shrines), spaced at intervals as a soft countdown to new content. "Breadcrumbs are great because you can discover them even in a dense forest."
- Pacing rule: players should be drawn to something "Every 30 seconds or less" while travelling. "This doesn't mean the players need to bump into something every 30 seconds, but instead can see something calling to them." The 30-second metric drove adjustments to landmark density. — [same source](https://gamedeveloper.com/design/a-taxonomy-of-weenies-the-landmarks-that-define-i-ghost-of-tsushima-i-)
- Visibility modifiers: particles (smoke, leaves, birds, fireflies) make weenies readable from afar by day and night and change as the player approaches. Landmarks change state when their content is completed. Obstructions were removed on purpose: trees were cleared to reveal the town of Komatsu, and decorative trees blocking campfire smoke were fixed. — [same source](https://gamedeveloper.com/design/a-taxonomy-of-weenies-the-landmarks-that-define-i-ghost-of-tsushima-i-)
- Region identity: each of the three prefectures has a distinct colour palette and geography. Locations suggest history through architecture (what happened here, what state it is in now, what happens when the player arrives). — [same source](https://gamedeveloper.com/design/a-taxonomy-of-weenies-the-landmarks-that-define-i-ghost-of-tsushima-i-)
- The Guiding Wind model relies on a single vector pointing from the hero toward the current goal. The minimap was removed. (search-result summary of GDC 2021 coverage; talk not read) — [GDC news](https://gdconf.com/news/see-how-ghost-tsushima’s-guiding-wind-came-life-gdc-2021); [GDC Vault session page](https://gdcvault.com/play/1027399/Exploration-in-Ghost-of-Tsushima)

**Breath of the Wild (CEDEC 2017, translated summary): new detail beyond the existing notes**
- "Gravity": the team "realized they could solve these problems with the concept they called 'gravity'" by "placing structures of varying visibility/importance in different places", which leads players in different directions and lets them get sidetracked. It became "a catalyst for 'infinite play'". A slide ranked structures by visibility. The order players pick objectives depends on play style (aggressive players go for enemy camps to get gear). — [CEDEC 2017 translation gist](https://gist.github.com/idbrii/e39fe96279aa1670319bfa521d907399)
- Triangles reveal gradually ("the structure in the distance is slowly revealed"). Rectangles hide completely ("rects are good for completely hiding something from sight"). Chain: hill → bridge structure → tower, where "the structure hides the tower in the back, so there's this chain of interest". Korok seeds are usually placed at visually striking variations. — [same source](https://gist.github.com/idbrii/e39fe96279aa1670319bfa521d907399)
- Evenly spread towers with events in between "didn't feel appealing to players". After the gravity change, heat maps showed paths "much more well distributed". The field-design section gives no numeric density, distances or heights. — [same source](https://gist.github.com/idbrii/e39fe96279aa1670319bfa521d907399)

**The Level Design Book (Robert Yang et al.)**
- Landmark = "a unique and memorable shape, mass, or location in a level". Landmarks "have to feel relevant and useful" or "they don't function as landmarks"; skybox set dressing doesn't orient players. "Hierarchy depends on local contrast and context": a tall object is special only among shorter ones. — [LDB, Composition](https://book.leveldesignbook.com/process/blockout/massing/composition.md)
- Vista = "an exceptionally deep scene composition that offers an overview of the next area". An approach is a path with a vista. Sightline = "a trajectory of empty open space that offers a possible view of another space". "The existence of a sightline does not mean the player will use it, nor even know it's there." — [LDB, Composition](https://book.leveldesignbook.com/process/blockout/massing/composition.md)
- "Shot composition fallacy": framed views and leading lines don't reliably guide players. Playtests suggest "a 99% chance the player will look somewhere else". — [LDB, Composition](https://book.leveldesignbook.com/process/blockout/massing/composition.md)
- Wayfinding = orientation (where am I) and navigation (how do I get there). The book cites Kevin Lynch's *Image of the City* elements (paths, edges, districts, nodes, landmarks), dead reckoning, and navigation strategies (route following, aiming, compassing, social navigation...). — [LDB, Wayfinding](https://book.leveldesignbook.com/process/blockout/wayfinding.md)
- Three observations: players don't look up unless something draws the eye; players look in the direction they move; players notice contrast in colour, shape, lighting and movement (Half-Life 2 Citadel framed by an exit, birds draw attention). — [LDB, Wayfinding](https://book.leveldesignbook.com/process/blockout/wayfinding.md)
- The book gives its own *non-scientific* estimates of how many players perceive each wayfinding aid: following NPCs/wildlife 7%, sound 15%, composition/sightlines 35%, lighting/colour 40%, in-world signage 40%, ground composition 55%, repetition 60%, breadcrumb trails/resources 80%, deep wide barriers (pits, lava) 95%, objective markers 97%, hard walls 98%. — [LDB, Wayfinding](https://book.leveldesignbook.com/process/blockout/wayfinding.md)
- Heavy landmarking, signposting and breadcrumbing can make a level feel like Disneyland, an "architecture of reassurance", which undermines a sense of true wilderness. Open-world and multiplayer players crisscross space non-linearly, so no single static goal guides them. — [LDB, Wayfinding](https://book.leveldesignbook.com/process/blockout/wayfinding.md)
- The book has no page on foreground/midground/background or negative space. Its only pointer for negative space is Jim Brown's GDC 2014 talk, listed under further reading. — [LDB, Composition](https://book.leveldesignbook.com/process/blockout/massing/composition.md)

**Horizon Zero Dawn (Guerrilla, Jaap van Muijden, GDC 2017): procedural placement**
- Vegetation is placed procedurally at run time on the GPU: 500+ asset types, about 250 objects placed per frame on average while moving, 100,000+ objects in the scene, about 250 µs average GPU load. — [Guerrilla GDC 2017 slides (PDF)](https://www.guerrilla-games.com/media/News/Files/GDC2017_VanMuijden_GPUBasedProceduralPlacementInHorizonZeroDawn.pdf) (via search-result excerpts)
- "Ecotopes determine asset types, asset distribution, colorization, weather, effects, sound, wildlife." Density comes from painted 2D world-data maps (e.g. `Placement_Trees`), about 4 MB/km², "about 32 bits per square meter". Design goals: "fully data driven, deterministic and locally stable". 64 pipeline instances emit one layer each, and inter-layer collisions are resolved by "layered dithering". — [same slides](https://www.guerrilla-games.com/media/News/Files/GDC2017_VanMuijden_GPUBasedProceduralPlacementInHorizonZeroDawn.pdf); [Guerrilla article page](https://www.guerrilla-games.com/read/gpu-based-procedural-placement-in-horizon-zero-dawn)

### Inferences
- The Lynch elements map directly onto generator layers. **Districts** = biomes/zones (palette + silhouette). **Edges** = coasts, cliffs, rivers, mountain ridges and biome borders. **Paths** = roads and rivers. **Nodes** = crossroads, bridges, villages, fords. **Landmarks** = peaks, giant trees, spires, ruins. A generator that emits only districts (biome noise) produces Cube-World-style "paper-thin" land. Paths, nodes and landmarks must be explicit outputs.
- "Hierarchy depends on local contrast" means a landmark rule must be *relative*: a spire must clearly exceed its neighbourhood (e.g. local max height + margin, or a unique silhouette in a radius), not exceed an absolute height. Otherwise mountainous biomes drown it.
- The Ghost of Tsushima three tiers fit our view distance. Flags must read beyond 256 blocks (a far impostor/LOD layer for landmarks only). Short flags and breadcrumbs live inside the streamed area.
- Particle "flags" (smoke columns, bird flocks, fireflies) are cheap in a cartoon style and readable over terrain silhouettes. They are a low-cost way to make a procedural POI visible from afar.

### Gaps
- No primary source read for The Witcher 3, Elden Ring/legacy dungeons, Skyrim/Fallout level design (the "60 s" figure comes from a 2012 Game Developer analysis, see `biomes_features_structures.md`, not from Bethesda directly), or Ghost of Tsushima's Guiding Wind implementation. GDC Vault videos are paywalled. The search found no free slide PDFs for those talks.
- *The Image of the City* was not read directly; it is cited here only through the Level Design Book.
- No academic wayfinding-in-games paper with measured data was retrieved.
- No primary source on macro/meso/micro composition or negative space in open worlds (Jim Brown's GDC 2014 talk was not retrieved).

## 2. Turning the principles into procedural rules; how procedural games succeed or fail

### Takeaway
Procedural worlds fail when variety is mathematical but not *perceptual*. Kate Compton calls this the "10,000 bowls of oatmeal", and critics described No Man's Sky the same way ("same basic things, just in vastly different quantities"). What works is data-driven, deterministic rules that carry meaning (Horizon's ecotopes drive assets, colour, weather, sound and wildlife together), plus a few distinct, high-contrast landmark and POI classes with varied visibility.

### Cited Findings
- Compton: "I can easily generate 10,000 bowls of plain oatmeal, with each oat being in a different position and different orientation, and mathematically speaking they will all be completely unique, but the user will likely just see a lot of oatmeal." The goal is perceptual differentiation: the viewer should see the differences. — [Rabii & Cook, "Why Oatmeal is Cheap: Kolmogorov Complexity and Procedural Generation" (arXiv 2305.02131)](https://arxiv.org/pdf/2305.02131v1.pdf) (quote as reported there and in course readings. Compton's original essay was not fetched.)
- No Man's Sky: "Every planet in No Man's Sky has the same basic things, just in vastly different quantities... not long after you begin, you will have seen them all before." — [Giant Bomb review](https://giantbomb.com/reviews/no-mans-sky-review/1900-748/) (search excerpt). Vice: planets feel the same because the formula "only has so many variables to work with". — [Vice review](https://www.vice.com/en/article/no-mans-sky-review/) (search excerpt). Before release, Murray claimed repetition would take billions of years at one planet per second; Inverse argues the variation is real but "on a much more minute scale than you may have hoped for". — [Inverse](https://www.inverse.com/article/19939-no-man-s-sky-hello-games-pc-ps4-diversity-repetition) (search excerpt). Bit-tech suggested hand-crafted ruins/interiors to break repetition. — [bit-tech](https://bit-tech.net/reviews/gaming/no-mans-sky-review/2/) (search excerpt)
- Horizon ecotopes bundle asset types, distribution, colourisation, weather, effects, sound and wildlife in one region definition. — [Guerrilla GDC 2017 slides](https://www.guerrilla-games.com/media/News/Files/GDC2017_VanMuijden_GPUBasedProceduralPlacementInHorizonZeroDawn.pdf)
- Ghost of Tsushima: distinct palette and geography per region, and a target of something visible and calling at least every 30 s. — [Game Developer](https://gamedeveloper.com/design/a-taxonomy-of-weenies-the-landmarks-that-define-i-ghost-of-tsushima-i-)
- BotW: even spacing felt guided and linear. Mixing visibility levels gave distributed wandering. — [CEDEC 2017 translation](https://gist.github.com/idbrii/e39fe96279aa1670319bfa521d907399)
- Minecraft "Large Biomes" scales biomes and climate zones ×4 per horizontal axis (×16 area), but mountains and rivers are not enlarged. — [minecraft.wiki Large Biomes](https://minecraft.wiki/w/Large_Biomes)

### Inferences
Proposed procedural rules (inference, synthesised from the sources above and the existing notes):
1. **Perceptual budget per biome**: each biome must differ from its neighbours on at least two of the cheap, large-scale channels: dominant colour (ground + foliage hue), terrain silhouette (flat/rolling/spiky/mesa), and vegetation silhouette (round/conical/none). Noise parameters alone don't count. This is the oatmeal test.
2. **Ecotope = one bundle** (Horizon): a biome definition drives blocks, feature palette, colour grading/fog tint, ambient sound and fauna together, so a border crossing reads strongly.
3. **Three-tier attraction layer** (Ghost of Tsushima + BotW sizes):
   - *Flags / large landmarks*: sparse, relative-height or unique-silhouette tests, visible beyond view distance through a far-LOD impostor. Placement on a coarse jittered grid with exclusion.
   - *Short flags*: mid POIs (ruins, camps, a single giant tree) with particle markers (smoke, birds) so they read at 100–250 blocks.
   - *Breadcrumbs*: small features along roads and rivers (shrines, signposts, stone circles) at intervals leading to the next POI.
4. **Visibility mix, not even spacing** (BotW gravity): within any region, vary the class and visibility of POIs, and avoid a uniform lattice. Minecraft-style `random_spread` with triangular offsets, mixed across several structure sets, approximates this.
5. **Coverage check** (Ghost of Tsushima 30 s rule): from any walkable point, at least one attraction (tier 1 or 2) should be visible or audible within the distance covered in 30 s: 4.3 × 30 ≈ 130 m walking, 5.6 × 30 ≈ 170 m sprinting. That is well inside our 256-block view, so it can be measured offline with the planned worldmap/stats tool (sample points, ray or height-field visibility to nearby POIs).
6. **Clear sightlines toward landmarks**: clear trees around a landmark base, or cap canopy height near it, as Sucker Punch did for Komatsu.
7. **Avoid "architecture of reassurance" everywhere**: keep some biomes sparse and wild on purpose (LDB warning), but never beyond the 60 s "meaningful interaction" ceiling (see `biomes_features_structures.md`).

### Gaps
- No primary player-feedback data (surveys, telemetry) on monotony in Valheim, Minecraft or Hytale was retrieved in this pass. Valheim's biome identity is covered only by community material in `stylized_games.md`.
- No source gives a quantitative "variety per km" metric. Rule 5 above is our own proposal.

## 3. MMO numbers: zone sizes, POI density, movement speeds, crossing times

### Takeaway
A Guild Wars 2 starter map is about 2.2 × 1.5 km (from API map bounds) and packs about 70 completion items, about 22 per km². That means one item every ~215 m on average, about 29 s at GW2 run speed or about 50 s at our walk speed. WoW zone sizes in yards are not published in an accessible table. One community value gives Ashenvale at about 5.8 × 3.8 kyd (5.3 × 3.5 km), crossed in about 14 min on foot at 7 yd/s. Our walk speed (4.3 m/s) is slower than WoW (6.4 m/s) and GW2 (7.5 m/s), so the same POI density in metres means longer gaps in seconds.

### Cited Findings
**Guild Wars 2**
- Queensdale (level 1–15): `map_rect` [[-43008, -27648], [43008, 30720]], `continent_rect` [[42624, 28032], [46208, 30464]]. — [GW2 API /v2/maps/15](https://api.guildwars2.com/v2/maps/15)
  - Derived: the map is 86,016 × 58,368 units. The continent rect is 3,584 × 2,432, so the ratio is exactly 24. If map units are inches (community convention, not stated in the API response), that is **≈ 2,185 m × 1,483 m ≈ 3.24 km²**, including unplayable borders.
- Queensdale completion contents: 17 renown hearts, 16 waypoints, 21 points of interest, 7 hero points, 9 vistas. — [GW2 Wiki, Queensdale](https://wiki.guildwars2.com/wiki/Queensdale) (from search-result excerpt; the wiki returned 403 to direct fetch. Corroborated for hearts/waypoints/POIs/hero challenges by [game-maps.com](https://game-maps.com/GW2/Queensdale-GW2-Map.asp))
- Map completion = visiting all POIs, vistas and waypoints and completing all hearts and hero challenges in a zone. — [GW2 Wiki, Map completion](https://wiki.guildwars2.com/wiki/Map_completion) (search excerpt)
- GW2 movement: 294 units/s forward out of combat, 210 in combat, strafe 180, backpedal 105, cap 400. — [GW2 Wiki, Movement speed](https://wiki.guildwars2.com/wiki/Move_speed) (search excerpt). Derived: 294 in/s ≈ **7.47 m/s**.
- The per-map completion table (counts for all maps) returned HTTP 403. — [GW2 Wiki, Map completion/table](https://wiki.guildwars2.com/wiki/Map_completion/table)

**World of Warcraft**
- Base run speed "100% (7 yd./s.)", walk 2.5 yd/s (35%), and a standard ground mount gives +60%. — [warcraft.wiki.gg, Movement speed](https://warcraft.wiki.gg/wiki/Movement_speed). Derived: run ≈ 6.4 m/s, walk ≈ 2.29 m/s, ground mount ≈ 11.2 yd/s ≈ 10.2 m/s.
- `C_Map.GetMapWorldSize(uiMapID)` "Returns the size in yards of the area represented by the map" (since 9.0.1). The page has no example values. — [warcraft.wiki.gg API](https://warcraft.wiki.gg/wiki/API_C_Map.GetMapWorldSize)
- Ashenvale in the Astrolabe addon's `WorldMapSize` table: height ≈ 3,843.7, width ≈ 5,766.7 (yards). — search-result excerpt of [WoWInterface forum thread](https://wowinterface.com/forums/showthread.php?p=99471) (**community/addon data, exact post not verified**). Derived: ≈ 5.27 × 3.51 km. Crossing the width on foot = 5,766.7 / 7 ≈ 824 s ≈ 13.7 min.
- Player stopwatch timings (community, informal): Tanaris 4 min by ground mount from Gadgetzan to the southern tip; Silithus about 3 min side to side; old Stranglethorn ≥ 5 min mounted from north to Booty Bay, "at least 10 minutes" on foot. — [Blizzard forums, "top 5 largest zones"](https://us.forums.blizzard.com/en/wow/t/what-are-the-top-5-largest-zones-in-wow/967179). Flying: Dragonblight about 2 min × 1 min 15 s, Zereth Mortis about 1 min × 2 min. — [Blizzard forums, "Debunking the postage stamp zones"](https://us.forums.blizzard.com/en/wow/t/debunking-the-postage-stamp-zones/1206750)
- Fan wikis say zone sizes vary widely, from Deadwind Pass (small) to the Barrens (one of the largest). — search summary of [warcraft.wiki.gg Barrens (Classic)](https://warcraft.wiki.gg/wiki/Barrens_(Classic))

**Old School RuneScape**
- "Players move one tile per game tick while walking, but move two tiles per game tick while running." — [OSRS Wiki, Energy](https://oldschool.runescape.wiki/w/Energy) (search excerpt). The 0.6 s game tick is not stated in the retrieved text (inferred from a community notebook). If it holds: 1.67 tiles/s walking, 3.33 tiles/s running.

**Single-player references for scale** (from existing notes): Skyrim ~37 km², with content ≤ ~60 s away. Fallout 3: nothing further than 1 min on foot. — [Adamkiewicz, Game Developer 2012](https://gamedeveloper.com/design/the-importance-of-content-spacing-and-level-design-in-free-roam-games-). Ghost of Tsushima: something calling every ≤ 30 s. — [Game Developer](https://gamedeveloper.com/design/a-taxonomy-of-weenies-the-landmarks-that-define-i-ghost-of-tsushima-i-)

### Inferences
- **GW2 density translated to our speeds** (derived): 70 items / 3.24 km² ≈ 21.6 /km², a mean spacing of √(3.24e6/70) ≈ 215 m. GW2 runners cover that in ≈ 29 s, which matches the Ghost of Tsushima 30 s rule. At our speeds, 215 m takes ≈ 50 s walking and ≈ 38 s sprinting. To keep the ~30 s rhythm, we need a mean spacing of ≈ 130 m (walk) to 170 m (sprint), i.e. **≈ 35–60 attractions/km²** when counting everything the GW2 count includes (hearts, POIs, vistas, waypoints, hero points). Or keep ~20/km² and rely on visible flags to fill the "calling" gap.
- **Zone crossing time**: Queensdale ≈ 2,185 m wide is ≈ 4.9 min for a GW2 runner. WoW Ashenvale is ≈ 13.7 min on foot (mounts exist). For us, a 2 × 1.5 km zone is ≈ 7.8 min walking / ≈ 6 min sprinting across its long axis. **A zone of ~1–1.5 km side gives a GW2-like 4–5 min crossing at our sprint speed** (1,500 / 5.6 ≈ 268 s).
- Our movement is about 0.6× GW2 and 0.7× WoW, so copying MMO zone sizes in metres would make them feel 1.4–1.7× bigger. Scale sizes down, or plan for mounts and fast travel early.

### Gaps
- No official WoW per-zone yard dimensions found (the data is in `C_Map.GetMapWorldSize` / old `WorldMapArea.dbc`, not in a public table reached here). Elwynn/Westfall sizes are unknown.
- No GW2 map-completion counts for maps other than Queensdale (wiki 403). The inches-per-unit convention for GW2 map units is community knowledge, not confirmed by an official doc here.
- Albion Online, Black Desert and Brighter Shores: no zone dimensions or POI spacing data found in this pass. Not researched further due to the tool-call budget.

## 4. Recommended biome/zone sizes, transition widths, and continent/ocean scale vs view distance

### Takeaway
No primary source gives a recommended biome size in blocks or a transition width for voxel/procedural worlds. Minecraft only documents a relative ×4 "Large Biomes" option. The numbers below are derived from the movement and pacing rules above and from our 256-block view, and are marked as inference.

### Cited Findings
- Minecraft Large Biomes: biomes and climate zones are ×4 per axis (×16 area), and mountains and rivers are not enlarged. The wiki gives no default biome size in blocks. — [minecraft.wiki Large Biomes](https://minecraft.wiki/w/Large_Biomes)
- Enshrouded world 8 × 8 km → 10 × 10 km, hand-built. Valheim about 10 km radius (community). Veloren default ≈ 32.8 km square (derived). — see `stylized_games.md` ([Enshrouded AMA](https://enshrouded.com/de-DE/news/enshrouded-world-design-team-reddit-ama-recap), [Veloren Book](https://book.veloren.net/players/world-generation.html))
- Ghost of Tsushima uses three prefectures, each with its own palette and geography, as the top-level districts. — [Game Developer](https://gamedeveloper.com/design/a-taxonomy-of-weenies-the-landmarks-that-define-i-ghost-of-tsushima-i-)
- Horizon's placement data is about 32 bits/m² (≈ 4 MB/km²), so painted per-metre density maps at km² scale are cheap in memory. — [Guerrilla slides](https://www.guerrilla-games.com/media/News/Files/GDC2017_VanMuijden_GPUBasedProceduralPlacementInHorizonZeroDawn.pdf)

### Inferences
All values below are proposals derived from our speeds and view distance, not sourced recommendations.
- **View geometry**: 256 blocks drawn means a visible disc ≈ 512 blocks across. Reaching the horizon takes ≈ 60 s walking and ≈ 46 s sprinting.
- **Biome (district) size**: for a biome to register as a *place* rather than a patch, the player should spend at least one to two "views" inside it. Target a typical connected region of **≈ 500–1,500 blocks across** (≈ 1.5–4.5 min sprint crossing), with a p10 floor of about 256 blocks (one view radius) to avoid noise soup. The `tooling_and_quality.md` region-size metric can enforce this.
- **Zone (named, levelled area)**: about **1–1.5 km side** (GW2-like 4–5 min crossing at our sprint), containing 1–3 biomes and 1–3 tier-1 landmarks.
- **Landmark spacing (tier 1)**: at least one tier-1 landmark should be visible from almost anywhere, so with a far-LOD range R_far of about 2–3× the 256-block view, a spacing ≈ 600–1,000 blocks gives at least one in sight. Without a far-LOD layer, tier-1 spacing would have to drop to ≈ 400 blocks, and they would stop being special (LDB local-contrast rule).
- **Tier-2 POIs**: mean spacing ≈ 130–215 m (30–50 s), see section 3.
- **Transition width**: unsourced. A practical starting point is 16–64 blocks (½–2 chunks) of blended terrain/colour, narrower where a Lynch "edge" is wanted (river, cliff, ridge) and wider for climate gradients. Make it a per-biome-pair parameter and tune it visually.
- **Continents/oceans**: an ocean narrower than one view (< 256 blocks) reads as a lake or strait, and an ocean wider than ≈ 2 views (> 512 blocks) hides the far shore and reads as a real sea. Continent scale should hold several zones: at least ≈ 3 × 3 zones ≈ 3–5 km across, if continents are meant as macro districts.

### Gaps
- No primary or academic source on recommended biome sizes or transition widths in blocks/metres for procedural worlds was found. Everything in this section's inferences is derived.
- No data on how players perceive biome-size changes (e.g. Minecraft Large Biomes player studies).
- Far-LOD/impostor visibility ranges for landmarks in comparable voxel games (Hytale, Vintage Story, Distant Horizons for Minecraft) were not researched here.
