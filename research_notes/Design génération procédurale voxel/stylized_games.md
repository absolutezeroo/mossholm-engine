# How stylized / cartoon voxel(-like) games design their procedural worlds

Scope note: research done 2026-12-07 with ~25 search/fetch calls. "Primary" = developer blog / official book / official wiki / developer AMA. Items taken only from search-result summaries (not a fetched page) are flagged "(search snippet)". Several PC Gamer pages could not be read (body truncated), so their content is not used.

## Hytale: how zones, biomes and prefabs are authored (V1 2020 post, V2 2026 post)

### Takeaway
Hytale's world is a hierarchy authored by technical artists/designers, not raw noise: world = patchwork of **zones**, zone = jigsaw of **biome tiles**, each biome has its own terrain shape and blends into its neighbour; detail comes from layered surface rules, "covers" and a very large library of hand-built **prefabs** (thousands), with large POI prefabs placed on Voronoi cells (~20% of space). V1 (2016-2020) hit limits, so V2 (since 2021) moves everything into a live-reloading node editor so artists "take full ownership" of worldgen, with context-aware placement rules ("heuristics" that double as gameplay hints).

### Cited Findings
- 2020 post: terrain is built from "noisemaps" combined with functions; heightmap interpretation uses extra number sets and thresholds, and changing thresholds can turn a winding waterway into river canyons. Zone 2 example = rocky plateau with river and mountain biome rules. Generation is shown in layers for explanation but "the landscape is generated all at once." — [Hytale, "A closer look at landscape generation in Hytale" (June 2020)](https://www.hytale.com/news/2020/6/a-closer-look-at-landscape-generation-in-hytale)
- 2020 post: "Layers" are noisemaps setting block depth and surface block type; "Covers" are incidental details (grass, foliage, mushrooms, crystal outcrops) attached to specific layers (dense shrubbery on grassy layers, moss on underground rock). — [Hytale 2020](https://www.hytale.com/news/2020/6/a-closer-look-at-landscape-generation-in-hytale)
- 2020 post: prefabs are block arrangements built by technical artists; trees are "incidental prefabs" placed like ground cover; larger structures/POIs are prefabs too; the team had built "thousands of prefabs" for adventure mode. Large-prefab placement uses Voronoi noise; large prefabs cover about 20% of generated space (tunable). Prefabs are configured separately so their appearance "is believable and feels special". — [Hytale 2020](https://www.hytale.com/news/2020/6/a-closer-look-at-landscape-generation-in-hytale)
- 2020 post: stated art-direction goal = combine procedural variety with hand-designed buildings/features so environments have "both dynamism and purpose"; noisemap composition described by a developer as a craft balancing complexity, performance and design. Caves, dungeons and how zones intersect were deferred to a later post. The post now carries an "outdated" notice. — [Hytale 2020](https://www.hytale.com/news/2020/6/a-closer-look-at-landscape-generation-in-hytale)
- V1 was built 2016-2020 as a prototype; it "produces playable results in exploration mode" but hit limits when creating more zones and complex biomes. V2 in development since 2021; Exploration mode launches on V1, Orbis is built on V2; V1 stops generating new chunks once replaced. — [Hytale, "The Future of World Generation" (Jan 2026)](https://hytale.com/news/2026/1/the-future-of-world-generation)
- V2 structure: "Each biome is treated as a separate tile, like a jigsaw within a zone puzzle, and each zone is treated as its own tile in the patchwork that makes up the world." Creators shape each biome's terrain independently; "In between biomes, the terrain shape transitions from one to the other, blending features seamlessly." — [Hytale 2026](https://hytale.com/news/2026/1/the-future-of-world-generation)
- V2 placement: "pattern scanning" lets creators define where props go (search for a floor, sample empty blocks below ground); these drive "Heuristics" that add immersion and gameplay hints, e.g. ash trees spawn above caves so players can locate caves. Example rule: grass won't spawn where there is "less than 10 blocks of air above". Material Provider nodes choose block types from context (depth below ground, open space above). Props are placed on a "custom procedural point grid" with rules choosing the best placement at each point; props can be prefabs or procedural. — [Hytale 2026](https://hytale.com/news/2026/1/the-future-of-world-generation)
- V2 tooling: node editor (no code), live reload in-game, APIs automatically multithreaded with full read access to surrounding world context; all Orbis biomes will be shared with the community; goal is a world that feels "carefully handcrafted while remaining infinitely procedural, with design always serving gameplay first"; artists/designers can "take full ownership of world generation"; plan to hire 15+ World Designers. — [Hytale 2026](https://hytale.com/news/2026/1/the-future-of-world-generation)
- Post-launch: WorldGen V2 docs made public for modders in Update 2 (Jan 2026); Update 6 added validation for V2 Density assets and logical Density nodes; studio called V2 "the building block for everything ahead of us". (search snippet, third-party aggregators) — [PC Gamer Update 2](https://www.pcgamer.com/games/survival-crafting/hytale-update-2-patch-notes); [BisectHosting Update 6](https://www.bisecthosting.com/it-it/blog/hytale-update-6-patch-notes-highlights-more); [MassivelyOP Aug 2026](https://massivelyop.com/2026/08/06/hytale-shows-off-worldgen-v2-worldbuilding-and-explains-how-the-game-will-shift-from-v1-to-v2-at-launch/)
- Fan wiki gives ~7,000 prefabs total (unverified fan figure). (search snippet) — [hytale.fandom.com](https://hytale.fandom.com/wiki/File:Prefabs.jpg)

### Inferences
- Hytale's answer to "doesn't look like Minecraft noise" is **authorship density**: per-biome terrain shapes + rule-based material/prop placement + huge prefab library, all in a designer tool with live reload. For us, the cheapest equivalent is data-driven biome definitions (terrain profile + surface layers + cover list) and a hot-reload loop, before any new noise.
- "Heuristics" (surface hints of what lies below) is a cheap, high-value readability trick for a voxel MMO: visible markers of caves/ores/dungeons.
- Biome-as-tile with explicit shape blending at borders is the same structure we'd need to fix "ugly biome borders"; zones above biomes map naturally onto MMO level bands.

### Gaps
- No primary numbers for zone/biome sizes, mountain heights or POI spacing in Hytale (the 2026 post explicitly defers technical specifics). The 2019 "Worldgen Introduction" post (date ambiguous 2019 vs 2020 on fan wikis) was not retrieved.
- How V2 blending works internally (density nodes) is not described in the official post.

## Cube World (Wollay): layout, why exploring felt good, criticisms

### Takeaway
Primary material on Cube World's world layout is thin; the most relevant primary source is Wollay's 2023 "New World Generation" post for Cube World Omega, which moves from noise to a **coarse logical region map** (roads, buildings, rivers, bridges, caves connected logically) that is then expanded into voxels, explicitly to be "less random". Critics praised the pretty, undulating terrain and huge caves but called the world "paper-thin" and disliked region-locked gear.

### Cited Findings
- "I developed a new technique to generate landscapes in a more meaningful, less random way." Each region gets a coarse map recording streets, buildings, rivers, bridges, trees and caves, connected logically; "From this simplified representation, a detailed voxel world is generated while the player is walking though it." Scenes shown: cave linked by path to main road, rural area (fields, windmills linked to the road, fenced wheat), river with bridge, walled village with watchtower, stone roads, street lights. Ambient life: butterflies, moths around street lights, chimney smoke. Planned: NPCs navigating between regions via the map, quests on top of it. No sizes or numbers given. — [Wollay, "New World Generation" (July 30, 2023)](https://wollay.com/blog/new-world-generation/)
- Nov 2026 update: still experimenting with procedural world generation and the Omega engine; "Much of this work is still experimental, so I'd rather not go into too much detail". — [Wollay, "A Little Development Update" (Nov 27, 2026)](https://wollay.com/blog/a-little-development-update/)
- Kotaku review: "It's a very pretty world, if you're into the blocky voxel art style thing"; "its undulating terrain and enormous caves were nice just to zone out and stroll across"; but questing is a chore given "this paper-thin world"; region-locked equipment "(you can't take stuff from one biome to another)". — [Kotaku, Luke Plunkett (Sept 30, 2019)](https://kotaku.com/cube-world-wasnt-worth-the-wait-1838609411)
- PC Gamer headline: "Cube World's infinite fantasy landscape is infinitely boring" (body not readable). — [PC Gamer](https://pcgamer.com/cube-worlds-infinite-fantasy-landscape-is-infinitely-boring)
- Steam: ~9,866 reviews, "Mixed", recent mostly negative; player complaints include gear only working in neighbouring regions and the same quest types across regions. (search snippet) — [Steam](https://store.steampowered.com/app/1128000/Cube_World/)

### Inferences
- Cube World's lesson for us: terrain beauty alone (soft rolling hills, big caves, clear colours) carries exploration for a while, but without connected, logical content (roads leading somewhere, villages, reasons to travel) the world reads as "paper-thin". Wollay's own fix (coarse logical map -> voxels) is the same direction as Veloren's sites/paths and Hytale's prefab-driven POIs.
- A "region graph first, voxels second" layer fits our deterministic chunk generator: the coarse map is a pure function of seed + region coords and can be sampled per chunk.

### Gaps
- No primary source on Cube World 2013/2019 region sizes, biome palette, or Wollay's original (wollay.blogspot.com) worldgen posts was retrieved; the old blog content did not surface in search.

## Veloren: erosion-simulated world map, rivers, sites, paths, cost

### Takeaway
Veloren precomputes a whole-world map (noise inputs -> 100 erosion iterations with uplift, thermal erosion and hillslope diffusion), then fills rivers/lakes/trees and layers local features; sites (towns, dungeons...) and paths/caves use a shared "way" system. It produces distinctive, physically coherent rivers and ridged mountains, at the price of a **finite world** and ~10 minutes of generation on a good CPU for the default 1024x1024-chunk map.

### Cited Findings
- Three stages: (1) geological: noise for altitude, rock strength, humidity, temperature -> erosion algorithm -> "an altitude map with a few other simple attributes like humidity (but not much else)", stored as a `.bin`; (2) filling at server start: places lakes and rivers, decides which depressions fill with liquid, tree density, desert dunes; (3) reshaping: local features such as cliffs and caves. "Caves and paths are actually done using the same system, known as the 'way' system", which "provides a method of connecting up long elements between chunks." — [Veloren Book, Worldgen (WIP)](https://book.veloren.net/internals/worldgen/worldgen.html)
- Why erosion: "Nobody has ever been able to figure out a way to make river networks that fit the terrain with pure noise." Method: explicit drainage-network step + implicit shear-stress solve (larger time steps), erosion scaled by upstream drainage area; plus tectonic uplift, thermal erosion (angle of repose limits steepness), hillslope diffusion (convex hills, oxbow lakes, sediment islands). Result: "very distinctive and realistic-feeling worldgen"; rivers/lakes guaranteed to flow downhill and connect; ridged mountains, gorged valleys, gentle beaches. Limits: implicit methods need global information and are hard to parallelize; noise still drives uplift, continent shape, humidity/temperature. — [This Week In Veloren 43](https://veloren.net/devblog-43)
- Steady state: uplift and erosion cancel out, so erosion can run many iterations without flattening the map. (search snippet) — [This Week In Veloren 30](https://veloren.net/devblog-30)
- World size: defaults `x_lg: 10, y_lg: 10, scale: 2.0` (1024 chunks per side); max 14 per axis "giving a square world 524 km across"; 13x13 largest attempted. Scale 4.0 ≈ Earthlike; tallest mountains are "a little taller than this value, in kilometres". "10 minutes on a good CPU is expected, for standard-sized worlds"; each doubling of a dimension roughly doubles generation time and RAM; erosion runs iterations 0-99. — [Veloren Book, Generating a custom world](https://book.veloren.net/players/world-generation.html)
- Community wiki: 10-30 minutes to generate a new world. (search snippet) — [Veloren wiki](https://wiki.veloren.net/wiki/Generating_a_Custom_World)
- Design goals for sites: world "should be internally consistent and driven by cause and effect"; sites = villages, towns, ruins, farms, hideouts, towers, caves, dungeons, magical places; planned layers antiquity -> history -> in-game simulation; variety should come from "interaction of a small number of existing elements" rather than randomization; cites No Man's Sky as randomization producing "environments without depth or meaning"; "Procedural systems are difficult to get right." — [This Week In Veloren 61 (Mar 2020)](https://veloren.net/devblog-61)

### Inferences
- 16,384 chunks -> 524 km implies 32 m per chunk side, i.e. 1 block ≈ 1 m and 32-block chunk columns (same horizontal chunk size as ours); default world ≈ 1024 x 32 m ≈ 32.8 km square (derived, not stated).
- Mountains "a little taller than scale km" at default scale 2.0 suggests ~2 km relief, far beyond our 32^3-chunk vertical budget for a cartoon MMO; the transferable idea is the *drainage-consistent river network*, not the realism.
- Erosion needs a finite, precomputed map (global solve). For an infinite-chunk deterministic generator, options are: (a) finite authored world map precomputed once offline (Veloren model), or (b) noise-only rivers (known to not "fit the terrain"). This is a real architectural fork for us.

### Gaps
- No primary screenshots/critique of what doesn't work visually in Veloren (e.g. repetitive terrain between sites); no primary data on site spacing or path density.

## Vintage Story: landforms, geologic provinces, climate, rivers

### Takeaway
Vintage Story's terrain shape is authored per **landform** (JSON: 10 octave amplitudes + thresholds, and a density-vs-relative-height curve), picked from a landform noise map; geology picks rock strata via a geologic-province map. This gives designer-tunable, clearly distinct terrain types (cliffs, flat beaches, deep lakes) from data. Vanilla river support is not documented; rivers in the community come from mods (Rivers needs oceans and flows inland -> ocean).

### Cited Findings
- Pipeline: 10 generation stages, 7 noise maps (Climate, Flower, Bush, Forest, Beach, Geologic province, Landform); landforms chosen from a landform noise map, some also use the climate map; rock type chosen partly from the geologic-province map; strata are sedimentary/metamorphic (optional) over always-present igneous. — [Vintage Story wiki, Terrain Generation](https://wiki.vintagestory.at/index.php/Terrain_Generation)
- Landform definition example ("humongous mountain ... with caverns"): `terrainOctaves` (always 10 values, low octaves = smooth, high = rugged), `terrainOctaveThresholds` (an octave thresholded at 0.7 is active ~30% of the time -> flat terrain with occasional bumps), `terrainYKeyPositions` / `terrainYKeyThresholds` (density vs relative height: 0 = always solid, 1 = always air). Sharp position change with unchanged density -> cliffs; density rising fast near sea level -> flat beaches; default sea level at 0.43 of world height; density held at 1 below a height -> deep lakes. Hot reload via `/wgen regen 5`; a visual landform curve editor exists. Page verified for 1.19.8; world height 256 implied. — [Vintage Story wiki, WorldGen Configuration](https://wiki.vintagestory.at/index.php/Modding:WorldGen_Configuration)
- No official full list/description of landforms exists ("Not really"), as of a Jan 2025 forum reply. (search snippet) — [VS mods/forums search result](https://mods.vintagestory.at/landformpatcher)
- Rivers mod: "Adds rivers, which are flowing bodies of water, and lakes at the ends of them"; "Oceans are required to generate rivers"; river may come from inland and flow to an ocean; config `minSize` 25, `maxSize` 60, `maxValleyWidth` 150; rivers randomly create a valley or a cave; land scale multiplier for larger continents; padding so two rivers don't overlap. — [Vintage Story mod "Rivers"](https://mods.vintagestory.at/rivers)

### Inferences
- The landform model is very close to what we already have (climate -> splines -> 3D density band) but makes each terrain *type* a named, tunable data asset. Porting this idea (biome/landform = density-vs-height curve + octave mask) would give us cliffs, mesas, flat beaches, plateaus as authored shapes rather than emergent noise.
- Rivers being a popular mod rather than vanilla suggests it is hard to retrofit rivers on a local-noise generator; plan the river representation early if we want them.

### Gaps
- No official 1.20/1.21 changelog text on worldgen or rivers retrieved; landform scale values and geologic province list not found in primary sources.

## Other relevant games (Enshrouded, Valheim, Zelda BotW as design reference)

### Takeaway
The highest-rated "stylized voxel exploration" game of recent years (Enshrouded) deliberately rejected procedural worlds after a procedural one "didn't really feel like a place" (Portal Knights); it hand-sculpts biomes and uses procedural tools only to fill. Valheim gets strong biome identity from simple distance-from-centre bands (numbers community-derived). Nintendo's BotW talk gives the clearest primary-ish rules for readable terrain: triangles of three sizes, reveal chains, "gravity" between structures.

### Cited Findings
- Enshrouded world team (official AMA recap): biomes start as "a very rough 3d model"; added as sub-biome scenes; "bit by bit smaller poi subscenes are added as placeholders"; connecting terrain "plastered with hand placed voxel stamps"; "Most of the poi-defining assets are being placed by hand"; less important details via "Whiteboxes" that pick from a pool of asset options; detail pushed to "as much detail as the voxel resolution can display"; world was 8x8 km, later 10x10 km; difficulty foreshadowed "with locations that look more dramatic"; fog zones as soft gating. — [Enshrouded, World Design Team Reddit AMA recap (Dec 2024)](https://enshrouded.com/de-DE/news/enshrouded-world-design-team-reddit-ama-recap)
- Enshrouded creative director: hand-built world chosen for relevant discoveries; lesson from Portal Knights where a procedural world didn't really feel like a place; ~25 km² at the time. (search snippet) — [Wccftech Q&A](https://wccftech.com/enshrouded-qa-keen-games-explains-all-about-its-zelda-meets-valheim-game/); [MeinMMO interview](https://mein-mmo.de/en/enshrouded-dcp-interview-antony-christoulakis,1475032)
- Valheim: world is a disc ~10,000 m radius; approximate bands: Meadows near centre, Swamp ~2,000-6,000 m, Mountains/Mistlands ~6,000-10,000 m, Ashlands ~8,000 m south; biomes assigned by the same 9 ordered rules at every point. Community-derived, sources disagree on exact distances. (search snippet, non-primary) — [metabot.gg map](https://metabot.gg/en/valheim/map); [Valheim fandom Zones](https://valheim.fandom.com/wiki/Zones)
- BotW (CEDEC 2017, translated summary): triangles give the choice to go over or around and block view; three sizes: largest = landmarks/visual markers, medium = hide what's behind, smallest = pacing; rectangles fully hide; reveal chains (hill -> bridge -> tower each hiding the next); early "towers evenly spread with events between" plan "didn't feel appealing"; playtests: "Players felt they were being guided, that the game was too linear"; fix = "gravity": structures of differing visibility pull players in different directions, producing back-and-forth wandering; structures ranked by attention strength. Map split into 120 dynamically loaded sections. — [CEDEC 2017 translation (gist of Matt Walker's translation)](https://gist.github.com/idbrii/e39fe96279aa1670319bfa521d907399); triangles of different sizes also reported by [Nintendo Life](https://www.nintendolife.com/news/2017/10/zelda_breath_of_the_wilds_ingenious_design_is_all_about_triangles_apparently)

### Inferences
- The industry trend in stylized exploration games is "procedural fills, authors place": Hytale V2 (designer-owned rules + prefabs), Enshrouded (hand-sculpted + stamps + shuffled whiteboxes), Wollay (logical region map). For a solo dev MMO, a hybrid is realistic: procedural terrain at large scale + a placement layer for authored prefabs/POIs with a visibility/attraction hierarchy.
- BotW's three-size rule translates into worldgen parameters: a sparse layer of large landmark features (visible spires, giant trees, mesas), a mid layer of view-blocking hills, and a fine layer of small obstacles; POIs should vary in visibility rather than be uniformly spaced.
- Valheim shows biome identity can come from very coarse, legible macro-structure (rings/distance bands) — attractive for MMO level progression (safe centre, harder periphery), as Hytale zones and Enshrouded fog zones also do.

### Gaps
- Trove, Dragon Quest Builders, Lego Worlds, Teardown, Minecraft Dungeons: no primary sources retrieved within the call budget. Teardown is level-based (not procedural) as far as known — unverified, so not used.
- No primary Valheim (Iron Gate) numbers.

## What makes a stylized world readable, and concrete numbers

### Takeaway
Across primary sources, readability comes from (1) coarse, named macro-structure (zones / distance bands / landforms) with distinct terrain shapes per biome, (2) authored or rule-placed content with logical connections (roads, rivers, sites), (3) a hierarchy of landmarks that both attract and hide, and (4) visible surface hints of hidden content. Common failures: "paper-thin" worlds with nothing connecting places (Cube World), randomization "without depth or meaning" (Veloren dev on NMS), worlds that don't "feel like a place" (Keen on Portal Knights), and over-guided linear layouts (BotW playtests).

### Cited Findings
- Biome borders: Hytale V2 explicitly blends terrain shape between independently-authored biome tiles. — [Hytale 2026](https://hytale.com/news/2026/1/the-future-of-world-generation)
- POI density number: large prefabs ~20% of generated space (Hytale V1, tunable). — [Hytale 2020](https://www.hytale.com/news/2020/6/a-closer-look-at-landscape-generation-in-hytale)
- Prop clearance rule example: no grass with < 10 blocks of air above. — [Hytale 2026](https://hytale.com/news/2026/1/the-future-of-world-generation)
- Surface hints: ash trees above caves. — [Hytale 2026](https://hytale.com/news/2026/1/the-future-of-world-generation)
- World sizes: Enshrouded 8x8 km -> 10x10 km hand-built — [Enshrouded AMA](https://enshrouded.com/de-DE/news/enshrouded-world-design-team-reddit-ama-recap); Veloren default 1024 chunks/side, max 524 km — [Veloren Book](https://book.veloren.net/players/world-generation.html); Valheim ~10 km radius (community) — [metabot.gg](https://metabot.gg/en/valheim/map).
- Terrain smoothness is a tunable per landform (low octaves = smooth, high = rugged; thresholded octaves = flat with occasional bumps). — [VS wiki](https://wiki.vintagestory.at/index.php/Modding:WorldGen_Configuration)
- Difficulty foreshadowed by more dramatic-looking locations. — [Enshrouded AMA](https://enshrouded.com/de-DE/news/enshrouded-world-design-team-reddit-ama-recap)
- Cube World praise centred on "undulating terrain and enormous caves", criticism on a "paper-thin world". — [Kotaku](https://kotaku.com/cube-world-wasnt-worth-the-wait-1838609411)

### Inferences
- For our generator, the highest-leverage changes are probably not more noise but: per-biome terrain profiles (VS landform / Hytale biome tile) with explicit border blending; low-octave-dominated (smooth, broad) terrain for cartoon readability, with roughness reserved for a few landforms; a landmark layer with 3 size classes; a coarse logical region map (roads/rivers/sites) feeding chunk generation.
- Feature scale: Enshrouded's ~10 km hand-built world and Valheim's ~2-4 km-wide biome bands suggest biome regions on the order of hundreds of metres to kilometres for walking-speed exploration; ours at 1 block = 1 m should likely target biome regions of several hundred blocks minimum (inference, no source gives a cartoon-voxel-specific number).

### Gaps
- No primary source gives concrete inter-POI distances, view-distance assumptions, or biome sizes for a cartoon voxel game. r/VoxelGameDev and GDC talks specific to stylized voxel worldgen were not covered within the call budget.
- No primary player-survey data on "ugly biome borders" or "empty land" complaints; those are supported only indirectly (Cube World reviews, Veloren/Keen developer statements).
