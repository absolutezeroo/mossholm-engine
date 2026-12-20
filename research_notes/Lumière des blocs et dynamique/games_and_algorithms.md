# How voxel games and engines compute and store block light, sky light and dynamic (held) light

Scope: primary sources where reachable (Minecraft Wiki protocol/chunk pages, Starlight README and TECHNICAL_DETAILS, Luanti `lua_api.md`, `world_format.md` and engine source at tag 5.14.0, the Vintage Story API source and wiki, 0fps.net, LambDynamicLights and OptiFine docs, Veloren source docs). Behavior and algorithms are described, never copied. Researched 2026-12-20. Things that could not be checked are marked **unverified**.

Mossholm context, used only in the Inferences: 32³ chunks (32,768 cells), authoritative server, chunks streamed to clients, 100 to 1000 players, and ADR 0029 (server work follows player activity, no sweeps over the loaded world).

## Minecraft Java: light model, propagation, storage, threading, Starlight, server vs client, emission and opacity

### Takeaway
Minecraft keeps two 4-bit channels per block: block light (from emitters) and sky light (the most sky light that can reach the block, whatever the time of day). Both spread by a breadth-first flood fill that loses 1 per block, and they are stored as 2048-byte nibble arrays per 16³ section, with an extra section above and below the world. The server computes light and sends it with every chunk (`Chunk Data and Update Light`) and in delta `Update Light` packets. The client also runs a light engine for local edits. Starlight's rewrite (one push-based BFS for both channels, no hash maps, no stored engine state, light tied to the chunk) was 12 to 37 times faster on edits, and Mojang shipped a new light engine in 1.20 that the Starlight author says "copies much of Starlight's approach".

### Cited Findings
**Levels and channels**
- There are "16 light levels, specified by an integer from 0 (the minimum) through 15 (the maximum)". The two kinds are block light and sky light. The "client light" on the debug screen is max(sky light, block light). — [Minecraft Wiki: Light](https://minecraft.wiki/w/Light)
- Block light spreads by flood fill and drops by 1 per block of taxicab distance. A torch at 14 gives 13 to the floor next to it and 12 diagonally. — [Minecraft Wiki: Light](https://minecraft.wiki/w/Light)
- Sky light is 15 for blocks open to the sky and passes straight down through transparent blocks with no loss. Spreading sideways or up costs 1 per block. "Sky light is not reduced at night." — [Minecraft Wiki: Light](https://minecraft.wiki/w/Light)
- Day and night are handled at read time, not by relighting. The "internal" sky light at stored sky light 15 is 15 at clear noon, 12 in rain or snow, 10 in thunderstorms and 4 at midnight. Lower stored values subtract (15 − s). — [Minecraft Wiki: Light](https://minecraft.wiki/w/Light)
- The on-disk SkyLight array "stores the maximum sky light that reaches each block, regardless of current time". — [Minecraft Wiki: Chunk format](https://minecraft.wiki/w/Chunk_format)

**Opacity and filtering per block**
- In Java Edition, water, ice, leaves, cobwebs, slime and honey blocks, lava, beacons, shulker boxes and some others reduce sky light by 1 and leave block light alone. Glass and iron bars affect neither. Bedrock filters more and also filters block light (beacon 14, anvil 3, leaves 2, water 1). — [Minecraft Wiki: Light](https://minecraft.wiki/w/Light)
- In Java, some block shapes (dirt paths, slabs, stairs and others) let light through only in some directions. — [Minecraft Wiki: Light](https://minecraft.wiki/w/Light)
- Starlight treats these "conditionally opaque" blocks specially. Sky light passes a block in +y only if the block's opacity is 0 and it is not conditionally opaque. Otherwise the shape must be checked, and each queue entry carries a flag saying whether a shape check is needed. — [Starlight TECHNICAL_DETAILS.md](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)

**Emission per block state**
- Emission is listed per block, for example beacon 15, lit furnace 13, cave vines with berries 14, crying obsidian 10, enchanting table 7. Several entries depend on a state: the *lit* furnace, the vines *with* berries. — [Minecraft Wiki: Light](https://minecraft.wiki/w/Light)
- The redstone torch has the Java block state `lit` (default true). It emits "a light level of 7" only when lit (infobox "Yes (7) (when lit)"). In Bedrock, the lit and unlit torches are separate blocks. — [Minecraft Wiki: Redstone Torch](https://minecraft.wiki/w/Redstone_Torch)
- The Light page now has a column of colors for the experimental Bedrock "Vibrant Visuals" (fire #f39a5e, soul blocks #36d9e6), which "completely rewrites the rendered brightness algorithm" with deferred lighting and physically based rendering. Java light stays monochrome. — [Minecraft Wiki: Light](https://minecraft.wiki/w/Light)

**Storage**
- BlockLight and SkyLight are each "2048 Bytes" per section: "Light level is stored as 4 bits per block, 2 blocks sharing a byte". Blocks are ordered YZX (index = y·256 + z·16 + x), with the even index in the low nibble. — [Minecraft Wiki: Chunk format](https://minecraft.wiki/w/Chunk_format)
- BlockLight is left out when no light reaches the section. When SkyLight is missing, the reader reuses the bottom 16×16 layer of the section above, repeated, and the top section counts as fully bright. — [Minecraft Wiki: Chunk format](https://minecraft.wiki/w/Chunk_format)
- "There might be an additional section at the top and or bottom of the world used to store light, so that light travels properly over and under the world limits." Light is saved so that loading is faster than "recomputing at load time". — [Minecraft Wiki: Chunk format](https://minecraft.wiki/w/Chunk_format)
- Since 1.14, light data exists only within one section of a non-empty section. Starlight keeps that rule and "properly propagates skylight through sections, even if they don't exist". On disk, it tells an uninitialized sky light section from an absent one, which vanilla mixes up. — [Starlight TECHNICAL_DETAILS.md](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- The chunk status list contains `minecraft:initialize_light` (added in 23w16a) before `minecraft:light`, so lighting is a stage of the generation pipeline. — [Minecraft Wiki: Chunk format](https://minecraft.wiki/w/Chunk_format)

**Network: the server sends light**
- `Chunk Data and Update Light` is "Sent when a chunk comes into the client's view distance, specifying its terrain, lighting and block entities". It ends with a Light Data structure. — [Minecraft Wiki: Java Edition protocol/Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- Light Data holds four BitSets: Sky Light Mask, Block Light Mask, Empty Sky Light Mask, Empty Block Light Mask. Each has one bit per section of the world plus 2 (one below, one above). Then come the sky light and block light arrays, one per set mask bit, each "always 2048 bytes". A set "empty" bit means that section is all zeros and no array is sent. — [Minecraft Wiki: Java Edition protocol/Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)
- The separate `Update Light` packet ("Updates light levels for a chunk") uses the same format. A section can be in neither mask "if the block light does not need to be updated for the corresponding chunk section", which makes it a per-section delta. — [Minecraft Wiki: Java Edition protocol/Packets](https://minecraft.wiki/w/Java_Edition_protocol/Packets)

**Why vanilla (1.16 to 1.19) was slow, and how Starlight rebuilt it**
- Vanilla pulled light: for each queued position it recomputed the level from all six neighbours and read neighbour block states to check collision shapes. In one test update that came to about 171,739 light reads, against 24,535 for Starlight. — [Starlight TECHNICAL_DETAILS.md](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- Vanilla also had hidden overhead: propagated values in a `Long2ByteMap`, a check on every update for initialized sections, a set of changed sections, and a cancellable linked-hash-set queue. It kept light in a hashtable from section to nibble array, updated copy-on-write. It built sky light by running the general propagator from edge checks, and it propagated into unlit chunks, work that was overwritten later. — [Starlight TECHNICAL_DETAILS.md](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- Starlight "only has one light propagation algorithm". The caller picks the sources (emitters, or sky sources).
  - **Increase:** a push-based FIFO BFS. A neighbour gets the source level minus the neighbour's opacity (at least 1), and is written and queued only if that makes it brighter.
  - **Decrease:** a neighbour at or below the target is zeroed and queued for decrease. A brighter neighbour is queued as an increase, which re-floods the hole later.
  - **Pruning:** it skips the neighbour it came from, never queues level-0 propagation (light reads fell from 24,535 to 19,819 in the model), and each entry says which neighbours to check.
  — [Starlight TECHNICAL_DETAILS.md](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- **Sky light setup:** Starlight starts one block above the highest non-empty section and propagates down. On Fabric, each section keeps a bitset of the blocks that are surely opacity 0, which builds a heightmap of sources without reading every block. Profiling showed about 12% of the time reading blocks to set up sky sources, 4% reading blocks during propagation and 27% reading light levels during propagation. — [Starlight TECHNICAL_DETAILS.md](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- **Chunk lighting:** iterate the chunk's light sources, propagate, then run edge checks against the neighbours. A position is rechecked when its light does not match what its neighbours imply. "Starlight does not propagate light into chunks not marked as lit." — [Starlight TECHNICAL_DETAILS.md](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- **Measured (1.16.5, Ryzen 9 5950X):** about 12 times fewer block reads on increases and about 44 times fewer on decreases. Glowstone removal was about 28 times faster and placement about 12 times faster. At y=254, removal was about 13 times faster and placement about 37 times faster. — [Starlight TECHNICAL_DETAILS.md](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- **Threading and state:** light sections are tied directly to the chunk objects ("Starlight assumes that no updates are possible unless the chunk exists"). Because Starlight is "stateless", the chunk system can run light and generation in parallel, which is "critical to allowing the chunk system to scale beyond 10 worker threads". Paper's chunk system rewrite and Folia depend on it, because "there is no light engine state". — [Starlight README](https://github.com/PaperMC/Starlight)
- **Status:** the repository was archived on 2024-03-08 and will get no updates. TECHNICAL_DETAILS is marked obsolete for 1.20+ "because the 1.20 vanilla light engine copies much of Starlight's approach". A 1.20 LightBench run concludes that "Starlight is faster for light propagation, but … it is unlikely to affect FPS in any situation on the client." — [Starlight README](https://github.com/PaperMC/Starlight); [TECHNICAL_DETAILS.md](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- **Mojang's change:** snapshot 23w17a lists "Improved performance of the light engine". In the same snapshot, MC-172980 ("Block light updates don't cross chunk borders properly when updated") is marked fixed and MC-245819 ("Lighting can still occasionally lag behind world generation") is listed. This comes from search-result text of [minecraft.net: Snapshot 23w17a](https://www.minecraft.net/en-us/article/minecraft-snapshot-23w17a): the page itself timed out, so the exact wording is **unverified**.
- **Server benefit:** Starlight "does not perform any work for loading a chunk into the lighting engine". It helps client frame rate mostly during heavy block editing. On servers, faster updates lower the risk of falling behind, and it does not save chunks that still have pending light updates, which could otherwise be lost on restart. — [Starlight TECHNICAL_DETAILS.md](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)

**Rendering: smooth lighting and AO**
- Smooth lighting "blends light levels across block faces" and darkens corners with ambient occlusion. Faces also get a fixed brightness by direction: up 100%, down 50%, east/west 60%, north/south 80%. — [Minecraft Wiki: Light](https://minecraft.wiki/w/Light)

### Inferences
- The client runs its own light engine for local block changes. Starlight says its gain on the client shows during "heavy block editing", and its README benchmarks client FPS. Initial light, though, arrives with the chunk from the server. This is a **hybrid**: the server owns the stored light, and the client relights the same way to avoid waiting for a packet.
- Storing "max sky light regardless of time" and scaling it at render time is what makes day and night free: no relight and no network traffic when the sun sets. This fits ADR 0029 directly.
- **Bandwidth arithmetic** (inference): Minecraft uses 2 KiB per 16³ section per channel. For a Mossholm 32³ chunk at 4 bits per cell, that is 16 KiB per channel, so 32 KiB for sky plus block light before compression. The "empty" masks show that all-zero (and implicitly all-15) sections should not be sent as arrays. A uniform or paletted encoding like Mossholm's block palette would shrink these further.
- **Cost model:** the light engine is event-driven: a block edit or a chunk generation is the trigger. There is no periodic sweep. The only "world-sized" work is initial lighting at generation or first load, and that is tied to chunk generation, which is player-driven.

### Gaps
- The internals of the 1.20+ vanilla engine (`LightEngine` and its threading) are not described in a primary source I could reach. The changelog wording is unverified because minecraft.net and feedback.minecraft.net were unreachable (timeout, 403).
- No primary source found on exactly when a vanilla server sends `Update Light` after an edit (per tick? batched?) or whether the client trusts its own result or the server's packet when they disagree.

## Luanti (Minetest): light_source, paramtype "light", sunlight_propagates, day/night banks, where light is computed, mapblock borders

### Takeaway
Luanti stores two 4-bit light banks in each node's `param1`: a "day" bank (sunlight plus artificial light) and a "night" bank (artificial light only). The renderer blends them by the day/night ratio, so time of day never triggers a relight. The server computes light at map generation and after edits, with bucket queues ordered by level: unlight first, then spread. Light is sent to clients inside mapblock data. The client re-runs the same update locally when it receives a single node change. Lighting across mapblock borders is tracked by 12 per-face "lighting complete" flags and fixed up lazily when the neighbour loads.

### Cited Findings
- `paramtype = "light"`: "The value stores light with and without sun in its lower and upper 4 bits respectively." It is "Required by a light source node to enable spreading its light", and by drawtypes (nodebox, mesh, plantlike and others) that "determine their visual brightness from their internal light value". `param1` "is reserved for the engine when `paramtype != "none"`". — [Luanti lua_api.md @5.14.0](https://github.com/luanti-org/luanti/blob/5.14.0/doc/lua_api.md)
- `light_source = 0`: "Defines amount of light emitted by node … To set the maximum (14), use the value 'core.LIGHT_MAX'. A value outside the range 0 to core.LIGHT_MAX causes undefined behavior." For items, the same field "Defines texture glow when viewed as a dropped item". — [Luanti lua_api.md @5.14.0](https://github.com/luanti-org/luanti/blob/5.14.0/doc/lua_api.md)
- The engine header says light is stored as 4 bits, so 15 is the true maximum, and that brightness (`LIGHT_SUN`) "is reserved for sunlight". `LIGHT_MAX` (14) is the most an emitter can produce. — [Luanti src/light.h @5.14.0](https://github.com/luanti-org/luanti/blob/5.14.0/src/light.h)
- `sunlight_propagates = false`: "If true, sunlight will go infinitely through this node". — [Luanti lua_api.md @5.14.0](https://github.com/luanti-org/luanti/blob/5.14.0/doc/lua_api.md)
- Light data in a VoxelManip: values 0 to 255 with "`light = day + (night * 16)`". `calc_lighting([p1,p2],[propagate_shadow])` recomputes light in a mapgen VoxelManip, and `propagate_shadow` decides "whether shadows in a generated mapchunk above are propagated down". `set_lighting({day, night})` fills an area with a uniform value. Both are meant for the mapgen VoxelManip only. — [Luanti lua_api.md @5.14.0](https://github.com/luanti-org/luanti/blob/5.14.0/doc/lua_api.md)
- `core.get_node_light(pos, timeofday)` returns 0 to 15, or `nil` "when the map isn't loaded at pos". `core.get_natural_light` "tests 203 nodes in the worst case". `core.get_artificial_light(param1)` extracts the night (artificial) bank. — [Luanti lua_api.md @5.14.0](https://github.com/luanti-org/luanti/blob/5.14.0/doc/lua_api.md)
- **Display blend:** the engine blends the two banks with a daylight factor from 0 to 1000 (a linear interpolation between the day and night values), then maps the result through a decode table (a light curve). The server can override that curve per player (`TOCLIENT_SET_LIGHTING` carries `light_curve`). — [Luanti src/light.h @5.14.0](https://github.com/luanti-org/luanti/blob/5.14.0/src/light.h); [Luanti src/server.cpp](https://github.com/luanti-org/luanti/blob/master/src/server.cpp)
- **Per-mapblock flags (16³ mapblocks):**
  - `is_underground` is used to decide whether sunlight comes from the top when the block above is missing.
  - `day_night_differs`: "Only blocks that have this bit set are updated when day transforms to night", which is a re-mesh, not a relight.
  - `lighting_complete` has 12 bits, one per face and per bank: "Indicates if the light is correct at the sides of a map block. Lighting may not be correct if the light changed, but a neighbor block was not loaded at that time. If these flags are false, Luanti will automatically recompute light when both this block and its required neighbor are loaded."
  — [Luanti doc/world_format.md](https://github.com/luanti-org/luanti/blob/master/doc/world_format.md)
- **Edit-time algorithm in `voxelalgorithms.cpp`:**
  - The queue is "A fast, priority queue-like container", with one vector per light level, the brightest popped first.
  - Unlighting removes all light that may come from the changed sources. A neighbour "with at least as much light" keeps it and becomes a re-light seed.
  - Spreading then pushes light outward, lighting a neighbour "if it has less light than it should".
  - Each light bank is processed separately. Before the call, all new nodes must be set to zero light. "Nodes that are brighter than the brightest modified node was won't change", which bounds the work.
  — [Luanti src/voxelalgorithms.cpp @5.14.0](https://github.com/luanti-org/luanti/blob/5.14.0/src/voxelalgorithms.cpp); [voxelalgorithms.h](https://github.com/luanti-org/luanti/blob/5.14.0/src/voxelalgorithms.h)
- **Sunlight is columnar, separate from the BFS:** a node "gets sunlight from the node above" if the node above has it. If the block above is missing, a heuristic is used (`is_underground`). On edits, sunlight is propagated or removed straight down a column until it stops, then fed into the relight or unlight queues. Bulk updates use the steps "do unlighting → get all newly inserted light sources → do light spreading". The incoming sunlight for a block is read from the block above, which "is loaded" if needed ("correcting incorrect sunlight may be even slower"). — [Luanti src/voxelalgorithms.cpp @5.14.0](https://github.com/luanti-org/luanti/blob/5.14.0/src/voxelalgorithms.cpp)
- **Border repair:** for each block with incomplete flags and a loaded neighbour, the border nodes of both blocks are checked. A node's light is correct if it equals max(its own emission, brightest neighbour − 1). Wrong nodes are unlit then re-spread. The header comment: "Only updates if the block was marked with incomplete lighting and the neighbor is also loaded". — [voxelalgorithms.h @5.14.0](https://github.com/luanti-org/luanti/blob/5.14.0/src/voxelalgorithms.h)
- **Server vs client:**
  - The header marks the bulk paths "For server use only", which covers lighting mapgen output and fixing a block's light.
  - When the client receives `TOCLIENT_ADDNODE`, `Client::addNode` calls the map's `addNodeAndUpdate` (the same incremental light update) and re-meshes the modified blocks with their edges.
  - Mapblocks sent to the client carry `param1`.
  — [voxelalgorithms.h](https://github.com/luanti-org/luanti/blob/5.14.0/src/voxelalgorithms.h); [Luanti src/client/client.cpp](https://github.com/luanti-org/luanti/blob/master/src/client/client.cpp); [network/clientpackethandler.cpp](https://github.com/luanti-org/luanti/blob/master/src/network/clientpackethandler.cpp)

### Inferences
- Luanti's day bank and night bank are exactly the "sky channel + block channel" split of Minecraft, with one difference: the day bank holds max(sun, artificial) rather than the sun alone. The client lerps between banks, so day/night costs a re-mesh of only those blocks flagged `day_night_differs`, never a relight.
- The `lighting_complete` per-face flag model is a direct answer to "light across borders when the neighbour is not loaded". The flags persist on disk, so a border fix-up happens later, when the neighbour is loaded. That is "caught up when observed", as in ADR 0029.
- The client re-runs lighting on single-node updates (a client-side prediction of light), while bulk light comes from the server.
- The level-bucketed queue (brightest first) means each node is finalized when first popped. This is an alternative to Starlight's FIFO with re-checks.

### Gaps
- I did not verify, in the 5.14 source, whether the server re-sends whole mapblocks after a large relight or only the `ADDNODE` packets, nor the exact `TOCLIENT_BLOCKDATA` serialization of `param1`. The `client.cpp` and packet handler copies were read from a cached `master` snapshot, not a tag.

## Vintage Story: colored block light, sun light, propagation, client vs server, memory

### Takeaway
Vintage Story uses 0 to 32 light levels: sun light defaults to a range of 24, and absorption values above 32 block light entirely. Block light is colored through an HSV triple per light-emitting collectible (`lightHsv`). The API decodes a packed per-vertex light value (5 bits of sun, 5 bits of block brightness, then hue, with saturation passed separately). So colored light is "one brightness plus a hue", not three RGB channels. Held items glow through `Entity.LightHsv` (the player merges both hands), and the client also has a capped list of shader point lights.

### Cited Findings
- `lightHsv`: "For light emitting blocks: hue, saturation and brightness value", a 3-byte array (used by torch, oil lamp, lantern). Valid values are on an external light wheel. The wiki page is marked outdated. — [VS wiki: Block Json Properties](https://wiki.vintagestory.at/Modding:Block_Json_Properties)
- `lightAbsorption`: "For light blocking blocks. Any value above 32 will completely block all light." The wiki lists it twice with conflicting ranges and defaults (0 to 32 with default 0, and 0 to 255 with default 99). — [VS wiki: Block Json Properties](https://wiki.vintagestory.at/Modding:Block_Json_Properties); the field and doc comment are confirmed in [vsapi Block.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Collectible/Block/Block.cs)
- `glowLevel` (0 to 255) only makes the block glow visually under bloom. Examples: torch 64, lava 128. — [VS wiki: Block Json Properties](https://wiki.vintagestory.at/Modding:Block_Json_Properties)
- `GetLightLevel` "Returns the light level (0..32)". "If the chunk at that position is not loaded this method will return the default sunlight value." The read modes include OnlyBlockLight, OnlySunLight ("unaffected by the day/night cycle"), MaxLight, MaxTimeOfDayLight = max(sunlight × sunbrightness, blocklight), and TimeOfDaySunLight. — [vsapi IBlockAccessor.cs](https://github.com/anegostudios/vsapi/blob/master/Common/API/IBlockAccessor.cs)
- `SetSunBrightness`: "Sets the default light range of sunlight. Default is 24. Has to be set before any players join or any chunks are generated." — [vsapi IWorldManagerAPI.cs](https://github.com/anegostudios/vsapi/blob/master/Server/API/IWorldManagerAPI.cs)
- Per-chunk storage is exposed as `IChunkLight` (get or set sunlight and block light per cell index, with "buffered" variants, fill or clear with sunlight). Each chunk also keeps `LightPositions`, "a list of a in-chunk indexed positions of all light sources in this chunk". — [vsapi IWorldChunk.cs](https://github.com/anegostudios/vsapi/blob/master/Common/API/IWorldChunk.cs)
- **Lighting during generation:** sun flooding is a worldgen pass. "0.95 = Sunlight flooding only inside current chunk" runs in the Vegetation pass, and `NeighbourSunLightFlood` ("Requires neighbour chunks. Does the lighting of the chunk … Sunlight flooding into neighbouring chunks") runs after it. `SunFloodChunkColumnForWorldGen` "Floods the chunk column with sunlight. Only works on full chunk columns." — [vsapi EnumWorldGenPass.cs](https://github.com/anegostudios/vsapi/blob/master/Server/Worldgen/EnumWorldGenPass.cs); [IWorldManagerAPI.cs](https://github.com/anegostudios/vsapi/blob/master/Server/API/IWorldManagerAPI.cs)
- **Edit hooks:** `MarkAbsorptionChanged(old, new, pos)` (used by chiseling) and `RemoveBlockLight(oldLightHsv, pos)`, to be called when a block entity that emitted light is broken, "That way the lighting task can still retrieve the block entity before its gone". This implies an asynchronous "lighting task". — [vsapi IBlockAccessor.cs](https://github.com/anegostudios/vsapi/blob/master/Common/API/IBlockAccessor.cs)
- **Packed light decoding:** `ColorUtil.LightUtil.ToRgba(light, lightSat)` reads the sun level from bits 0 to 4 (0 to 31), the block brightness from bits 5 to 9, the hue from bit 10 up, and the saturation from a separate argument. Zero saturation means white light. — [vsapi ColorUtil.cs](https://github.com/anegostudios/vsapi/blob/master/Math/ColorUtil.cs)
- **Held and entity light:** `Entity.LightHsv`: "If set, the entity will emit dynamic light". `EntityPlayer` builds its value from the right-hand and left-hand item stacks. `MergeLightHSV` "Mixes H and S, and Max() of V", weighting hue by each hand's brightness. Freshly spawned players also get a short glow. — [vsapi Entity.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Entity/Entity.cs); [EntityPlayer.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Entity/EntityPlayer.cs); [ColorUtil.cs](https://github.com/anegostudios/vsapi/blob/master/Math/ColorUtil.cs)
- **Shader point lights:** `IRenderAPI.AddPointLight` "Adds a dynamic light source to the scene. Will not be rendered if the current point light count exceeds max dynamic lights in the graphics settings". The default shader uniforms reserve arrays for 100 point lights (positions and colors). — [vsapi IRenderAPI.cs](https://github.com/anegostudios/vsapi/blob/master/Client/API/IRenderAPI.cs); [DefaultShaderUniforms.cs](https://github.com/anegostudios/vsapi/blob/master/Client/Render/DefaultShaderUniforms.cs)

### Inferences
- The HSV model keeps memory near a monochrome engine: one brightness level plus a hue (and saturation), instead of three independent RGB levels. The visible cost is that two differently colored lights overlapping cannot produce a true additive mix. The hue is one value per cell, likely taken from the dominant source (**unverified**: the engine's propagation code is closed source).
- The engine has two paths for "dynamic light": a voxel path (entity `LightHsv`, most likely fed into the light grid around the entity; **unverified** whether that happens client-only) and a pure shader path (`AddPointLight`, capped by a graphics setting).

### Gaps
- The exact per-cell storage layout (bits per cell for hue and saturation in `IChunkLight`), the propagation algorithm, and whether the server sends light or the client recomputes it are inside the closed engine (`VintagestoryLib`). They could not be verified from the open API.
- No official memory figures for colored light were found.

## Voxel literature: flood fill with removal queues, RGB channels, sunlight columns, borders and unloaded neighbours

### Takeaway
The reference design is a BFS propagation queue plus a BFS removal queue:
- **Removal:** a neighbour dimmer than the removed level is zeroed and queued for removal. A neighbour that is as bright or brighter becomes a seed for re-propagation.
- **Colored light:** run the same rule per channel (Ben Arnold's RGB extension).
- **Sunlight:** a downward column rule (no loss straight down) plus ordinary spreading sideways.

0fps adds word-level packing of channels to process them in parallel. The hard problems are borders with unloaded chunks and sunlight whose source column is not loaded.

### Cited Findings
- 0fps (Mikola Lysenko, "Voxel lighting", 2018-02-21):
  - Flood fill lighting approximates ambient light by BFS across the six faces, and "Minecraft is, to the best of [the author's] knowledge, the first game to use this technique".
  - Splitting sky and block channels lets daylight color change "without requiring large terrain updates".
  - Ben Arnold (Seed of Andromeda) added separate R, G, B values.
  - Storage per voxel: 1 byte (Minecraft), 2 bytes (Seed of Andromeda), 4 bytes (the post).
  - Proposals: multidirectional sunlight (extra sun coefficients sampled along several directions, 16 more bits) and word-level parallelism (packed channels compared, maxed and decremented with saturation through bit tricks).
  - The post gives no benchmarks.
  — [0fps: Voxel lighting](https://0fps.net/2018/02/21/voxel-lighting/)
- In the 0fps comments, one reader argues that multidirectional sunlight is impossible in a chunked infinite world, because opacity outside the loaded area is unknown. A 2026 comment reports that some reference links (to the old Seed of Andromeda blog) now redirect to a phishing-style page. — [0fps: Voxel lighting, comments](https://0fps.net/2018/02/21/voxel-lighting/)
- A gist citing "seedofandromeda.com/blogs/29-fast-flood-fill-lighting-in-a-blocky-voxel-game-pt-1" implements the additive RGB pass:
  - Each channel is handled independently, and a neighbour is raised only if it is at least 2 dimmer.
  - Existing light is merged by per-channel max.
  - Opaque blocks are skipped.
  - Each touched neighbour chunk is put on a delayed re-mesh queue, so light crosses chunk borders "without special-case logic".
  — [gist JuanDiegoMontoya](https://gist.github.com/JuanDiegoMontoya/383bf2cc2ad3d1b8717a42b1f0bc6a7b)
- **Secondary write-ups (search snippets only, not read in full):**
  - The `voxel-light` Rust crate uses two-phase removal (zero the dependent neighbours, keep the independent ones as boundary sources). It notes that colored removal "over-zeroes", because a voxel counts as dependent if *any* channel is below the old level.
  - The voxelize notes recommend batching removals so that overlapping waves are handled once, and keeping the removal BFS FIFO, because LIFO "can starve nodes and leave artefacts".
  — [voxel-light crate](https://docs.rs/crate/voxel-light/0.1.0); [voxelize three_pass_lighting notes](https://docs.rs/crate/voxelize/latest/source/notes/three_pass_lighting.md) (**unverified**: page bodies not retrieved)
- Starlight's decrease rule is the same two-way split, stated in primary form: zero and queue for decrease if the neighbour is ≤ target, otherwise queue it as an increase, re-checking that its level still matches when it is popped. — [Starlight TECHNICAL_DETAILS.md](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- **Sunlight columns:** Luanti propagates sunlight straight down a column and stops at the first blocker. It takes the incoming sunlight from the block above, loading it if needed, with a heuristic when that block is absent. Starlight seeds sky sources from a per-section "surely transparent" bitset, which acts as a heightmap. — [Luanti voxelalgorithms.cpp](https://github.com/luanti-org/luanti/blob/5.14.0/src/voxelalgorithms.cpp); [Starlight TECHNICAL_DETAILS.md](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- **Hytale (unofficial, from decompiled server code):**
  - Light is stored per section as four 4-bit channels: R, G, B and sky. Each section has a "local" light (from its own contents: sky 15 at or above the height map, RGB from the block or fluid light) and a "global" light (propagated in from the neighbours' local light through faces, edges and corners).
  - The flood fill drops each channel by at least 1 per step, by 1 more for semitransparent or cutout blocks, and solid blocks stop it.
  - A calculation can return `WAITING_FOR_NEIGHBOUR`.
  - A block change invalidates local light in its chunk and global light in the 3×3 neighbours, and the work is done on a daemon thread with a queue.
  - The page's own note: "This page only describes behavior that is visible in the decompiled server code."
  — [Hytale Server Docs (Unofficial): Lighting](https://hytale-docs.pages.dev/modding/content/lighting) (**unverified**, not official)

### Inferences
- For RGB plus sky at 4 bits each, a 32³ chunk costs 64 KiB raw (16 KiB per channel), against 32 KiB for monochrome block plus sky. The Vintage Story HSV approach and Seed of Andromeda's 2 bytes per voxel sit between the two. Sparse or uniform section encoding matters more than the per-voxel width, because most cells are either full sky (15) or dark (0).
- Hytale's local/global split is a clean answer to "unloaded neighbours". Each chunk's own contribution can be computed alone (during generation, on any thread). The neighbour contribution waits until the neighbours exist, then is caught up. This maps onto ADR 0029's "caught up when observed" principle.
- A removal queue that stays FIFO and is batched per tick, plus Starlight's "never queue level 0" and "don't re-read the source neighbour", are the main cheap wins.

### Gaps
- The original Seed of Andromeda article (parts 1 and 2) could not be read. The Wayback Machine is blocked for the fetch tool, and per a 0fps comment the live links now redirect to a phishing-style page, so they were deliberately not opened. Its description here comes from 0fps and from code citing it.

## Dynamic (held) light: LambDynamicLights, OptiFine, Luanti wielded_light, Veloren, Hytale

### Takeaway
There are three families:
1. **Client-only voxel relight:** override the per-vertex light lookup near moving sources and rebuild the affected chunk meshes. LambDynamicLights does this, and OptiFine's dynamic lights are probably similar.
2. **Server-side fake light blocks:** place invisible light nodes as the player moves (Luanti `wielded_light`, Paper plugins that send a fake `minecraft:light` block to the client).
3. **Shader point lights:** Vintage Story's `AddPointLight` with a capped count, and Veloren's glow and point lights.

None of the client families touch the authoritative light grid.

### Cited Findings
- LambDynamicLights (Fabric/NeoForge) is tagged "Environment: Client". Entities holding light-emitting items, burning entities and some mobs and particles emit light. Item light can be set by resource packs, and there is a developer API. — [LambDynamicLights README](https://github.com/LambdAurora/LambDynamicLights)
- **How LambDynamicLights works:**
  - It hooks the renderer's per-position lightmap lookup ("inject at TAIL into `getLightmapCoordinates` and get the vanilla value") and "if the dynamic value is higher than the block value then we replace it". Entity rendering gets the same treatment.
  - Each frame it finds the chunks around each moving source and schedules them for rebuild.
  - The dynamic level is the source luminance × (1 − distance / 7.75), keeping the maximum over the sources. The 7.75 range limits rebuilds to about 8 chunks, which the author calls "still a lot".
  - Chunk rebuilding is "the most critical part performance-wise", hence the FASTEST, FAST and FANCY modes, which throttle by time since the last update.
  - A shader approach would be smoother but "will break in the case of any other renderer registered".
  — [LambDynamicLights HOW_DOES_IT_WORK.md](https://github.com/LambdAurora/LambDynamicLights/blob/1.21.4/HOW_DOES_IT_WORK.md)
- OptiFine Dynamic Lights "allows hand-held and dropped light-emitting items, such as torches, to illuminate the blocks around them". Mods declare per-entity and per-item levels (0 to 15) in `dynamic_lights.properties`, and the feature "is not customizable for Minecraft entities/items". The docs do not describe the mechanism. — [OptiFine docs: Dynamic Lights](https://optifine.readthedocs.io/dynamic_lights.html)
- A third-party guide says OptiFine dynamic light is visual only and does not change in-world block light (so no effect on mob spawning). — [mc-mod.net guide](https://www.mc-mod.net/how-to-configure-optifine-s-dynamic-lighting/) (secondary, **unverified**)
- **Luanti:** `wielded_light` (bell07) makes held bright items light the surroundings, and dropped items emit light. The MineClonia port describes the method as placing invisible light nodes, "the same method as bell07's wielded_light". Night Vision uses the same invisible-node trick and says it needs no shaders. — [ContentDB: wielded_light](https://content.luanti.org/packages/bell07/wielded_light/); [ContentDB: mcl_wieldlight](https://content.luanti.org/packages/cora/mcl_wieldlight/); [ContentDB: Night Vision](https://content.luanti.org/packages/juha/juha_nightvision/) (from search snippets; source not read)
- **Paper plugins:** AW-DynamicLight sends a temporary fake `minecraft:light` block to the client instead of placing real blocks, and skips packets when the player's light position or brightness has not changed. — [Modrinth: AW-DynamicLight](https://modrinth.com/plugin/aw-dynamiclight) (search snippet only)
- **Veloren:**
  - Terrain light is computed on the client while meshing on worker threads (`generate_mesh` returns a `light_map` and a `glow_map`). Lookups default to sunlight 1.0 and glow 0.0 where no chunk is loaded.
  - A block change re-meshes the neighbours within `MAX_LIGHT_DIST` ("Remesh all neighbours because we have complex lighting now"). A TODO says that "if lighting is on the server" the re-meshing could be reduced.
  - Lanterns and similar blocks are gathered as "blocks of interest" from the 3×3 chunk neighbourhood for glow and sprite shading. Point shadows are limited to chunks within 128 units of the focus ("Hack that only works when only the lantern casts point shadows").
  — [Veloren voxygen scene/terrain/mod.rs](https://docs.veloren.net/src/veloren_voxygen/scene/terrain/mod.rs.html)
- A Veloren devblog describes a "point glow" effect: a halo around point lights done with the depth buffer and cheap shader math. — [This Week In Veloren 156](https://veloren.net/blog/devblog-156/) (search snippet)
- **Vintage Story** has both an entity light value (`Entity.LightHsv`, merged across the two hands for players) and capped shader point lights (`AddPointLight`, uniform arrays sized for 100). — [vsapi Entity.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Entity/Entity.cs); [IRenderAPI.cs](https://github.com/anegostudios/vsapi/blob/master/Client/API/IRenderAPI.cs); [DefaultShaderUniforms.cs](https://github.com/anegostudios/vsapi/blob/master/Client/Render/DefaultShaderUniforms.cs)
- **Hytale:** no official post on dynamic or held light was found. The unofficial decompilation page does not cover entity lights. — [Hytale Server Docs (Unofficial): Lighting](https://hytale-docs.pages.dev/modding/content/lighting)

### Inferences
- For an authoritative server with 100 to 1000 players, held light should not enter the server's light grid. Server-side "invisible light node" schemes turn every moving torch into a relight plus a chunk-delta broadcast per step, which is cost proportional to moving players times the light radius. Client-only methods cost the server nothing. The server only needs to replicate "what is held" (already replicated for rendering the item).
- On the client, LambDynamicLights shows that the voxel-relight approach is bounded by chunk re-meshing. With 32³ chunks and a radius of about 8 blocks, a moving light touches up to 8 chunks (2×2×2) each time it crosses a boundary region. A shader point-light approach (a forward-plus or clustered light list, capped count) avoids re-meshing and works best with the existing toon shader. The Vintage Story and Veloren precedents show that a hard cap from a graphics setting is the accepted answer to many lights.
- Gameplay effects of held light (for example mob spawning or a "can see" rule) must be computed by the server from the replicated held item and position, not from client shading. OptiFine's "visual only" behavior is the cautionary example.

### Gaps
- OptiFine's mechanism is undocumented (closed source).
- The code of Luanti `wielded_light` was not read (placement and removal cadence, interaction with protection).
- No official Hytale lighting documentation was found.
- Veloren's shader point-light count limit was not verified.

## Known pitfalls with primary references: light leaks, slow relights, chunk-border bugs, dark chunks while light is pending

### Takeaway
The recurring failures are these:
- **Borders:** light not crossing chunk borders when the neighbour was unloaded or updated later (Minecraft MC-172980, Luanti's `lighting_complete` flags exist for this).
- **Lag behind generation:** lighting falling behind world generation (MC-245819; vanilla 1.16 and 1.17 generation was bottlenecked by the light engine).
- **Slow relights at height or for large removals:** vanilla pulled light per neighbour.
- **Wrong defaults for unloaded areas:** dark versus bright fallbacks differ between engines.
- **Lost pending updates on save.**
- **Shape-dependent leaks:** partial blocks such as slabs and stairs need directional opacity.

### Cited Findings
- MC-172980, "Block light updates don't cross chunk borders properly when updated", fixed in 23w17a with the light engine rework. MC-245819, "Lighting can still occasionally lag behind world generation". — [minecraft.net 23w17a](https://www.minecraft.net/en-us/article/minecraft-snapshot-23w17a) (via search snippet; **unverified** wording)
- In 1.16 and 1.17, the light engine was the bottleneck for chunk generation. Starlight's faster generation can cause client FPS drops while many chunks generate. — [Starlight TECHNICAL_DETAILS.md](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- Vanilla propagated sky light into unlit chunks, work that was later overwritten. Starlight refuses to propagate into chunks not yet lit and repairs edges with edge checks when they light up. — [Starlight TECHNICAL_DETAILS.md](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- Starlight avoids saving chunks that still have pending light updates, which "could otherwise be lost on restart". It also writes its own tag and marks chunks unlit for vanilla, so worlds can move between engines and get relit. — [Starlight TECHNICAL_DETAILS.md](https://github.com/PaperMC/Starlight/blob/fabric/TECHNICAL_DETAILS.md)
- Java 1.14.2 Pre-release 4 recalculated all light when older worlds were opened: a full relight cost on a format change. — [Minecraft Wiki: Light](https://minecraft.wiki/w/Light)
- Smooth lighting does not work properly on water surfaces (MC-227302). An entity turns black when its origin is inside a block. — [Minecraft Wiki: Light](https://minecraft.wiki/w/Light)
- Partial blocks (slabs, stairs, dirt paths) limit light by direction in Java, and Bedrock treats slabs as filtering and double slabs as fully blocking. Both are sources of leaks or over-darkening if shape is ignored. — [Minecraft Wiki: Light](https://minecraft.wiki/w/Light)
- **Luanti:**
  - Light at mapblock sides "may not be correct if the light changed, but a neighbor block was not loaded at that time", which the persisted per-face flags fix later.
  - `get_node_light` returns `nil` on unloaded map.
  - Bulk lighting needs all new nodes set to zero light first, otherwise the result is wrong.
  — [Luanti world_format.md](https://github.com/luanti-org/luanti/blob/master/doc/world_format.md); [lua_api.md @5.14.0](https://github.com/luanti-org/luanti/blob/5.14.0/doc/lua_api.md); [voxelalgorithms.h @5.14.0](https://github.com/luanti-org/luanti/blob/5.14.0/src/voxelalgorithms.h)
- **Fallbacks for unloaded areas differ:** Vintage Story returns "the default sunlight value" for unloaded chunks, Veloren's client defaults light to 1.0 (bright) where no chunk is loaded, and Luanti returns `nil`. — [vsapi IBlockAccessor.cs](https://github.com/anegostudios/vsapi/blob/master/Common/API/IBlockAccessor.cs); [Veloren terrain/mod.rs](https://docs.veloren.net/src/veloren_voxygen/scene/terrain/mod.rs.html); [Luanti lua_api.md](https://github.com/luanti-org/luanti/blob/5.14.0/doc/lua_api.md)
- **Bulk updates cascade into re-meshing:** Veloren re-meshes every neighbour within the light distance on a block change, and LambDynamicLights says chunk rebuilding is its main cost. — [Veloren terrain/mod.rs](https://docs.veloren.net/src/veloren_voxygen/scene/terrain/mod.rs.html); [LambDynamicLights HOW_DOES_IT_WORK.md](https://github.com/LambdAurora/LambDynamicLights/blob/1.21.4/HOW_DOES_IT_WORK.md)
- The Hytale decompiled server marks a chunk `WAITING_FOR_NEIGHBOUR` when the neighbours' local light is missing. A block change invalidates a 3×3 chunk area. — [Hytale Server Docs (Unofficial)](https://hytale-docs.pages.dev/modding/content/lighting) (**unverified**)

### Inferences
- **"Dark while pending":** a client that meshes a chunk before its light arrives, or before neighbour borders are fixed, shows dark or wrong seams. Two remedies:
  - make light part of the chunk payload, as Minecraft does with one packet for blocks and light, so a chunk is never meshed without light;
  - choose a deliberate fallback for missing neighbours (bright sky, like Veloren and Vintage Story, instead of zero) and re-mesh the border once the neighbour's light lands.
- **Large edits:** a removal touches about (2·15+1)³ cells per removed source in the worst case, and sky light removal under a large roof can cascade through many chunks. Budget the BFS per tick, persist "pending" markers per chunk or face as Luanti's flags and Starlight's "don't save with pending updates" do, and never let a pending relight be lost on save.
- **Format changes** to light storage should come with a lazy, per-chunk relight-on-load path, not a global relight at world open, to respect ADR 0029.

### Gaps
- No primary source quantifies the worst-case relight cost of a large sky-light removal in any engine (only Starlight's single-block benchmarks).
- The Mojang bug tracker pages for MC-172980 and MC-245819 were not opened directly.
