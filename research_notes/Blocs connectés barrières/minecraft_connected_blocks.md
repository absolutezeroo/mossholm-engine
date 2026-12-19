# Minecraft connected blocks (fences, fence gates, walls, glass panes / iron bars): rules, data, shapes

Scope: Java Edition (wiki pages last edited Oct 2026; current code names from mappings.dev 1.21.6) and Bedrock Edition (up to the 26.50 previews and the `minecraft:connection` trait, format 1.21.130+). Genre reference only: mechanisms are described, no code or assets copied. Items marked **[unverified]** come from prior knowledge of the decompiled game and could not be confirmed in a fetched primary source during this session.

## 1. Java block states and connection rules

### Takeaway
In Java every connection is an ordinary block-state property (fence/pane: four booleans + `waterlogged`; wall: four `none|low|tall` + `up` + `waterlogged`), recomputed by the block's `updateShape` hook whenever a neighbour changes and at placement, and then **stored** in the chunk's block-state palette like any other property. Fences connect to same-family fences (tag-driven), to fence gates oriented across the link, and to solid faces, with an exception list; walls connect to walls, panes/bars, fence gates and solid faces but not to fences.

### Cited Findings
**Fence**
- Java states: `north`, `east`, `south`, `west` (`false` default / `true`: "When true, the fence extends from the center post to the east", etc.) and `waterlogged` (`false`/`true`) — [Fence, minecraft.wiki](https://minecraft.wiki/w/Fence)
- A fence "automatically connects to any solid block that is placed next to it"; wooden fences connect to other wooden fences but not to Nether brick fences; Nether brick fences do connect to wooden fence gates; mobs cannot pass between a Nether brick fence and a wooden fence, players can — [Fence](https://minecraft.wiki/w/Fence)
- Since 1.12 (17w15a) fences connect to the solid back sides of stairs (i.e. the rule is face-based, not "full block"-based) — [Fence](https://minecraft.wiki/w/Fence)
- Since 1.13 (17w47a) a fence can be placed inside a corner of three fences to form a ring of four — [Fence](https://minecraft.wiki/w/Fence)
- Fences connecting to barrier blocks was treated as a bug and fixed in 14w10c (MC-46432) — [MC-46432 search result, bugs.mojang.com](https://bugs-legacy.mojang.com/browse/MC-46432) (title/resolution seen via search snippet only)
- Shulker boxes: "Fences, walls and panes do not connect to blocks in this tag" (special behaviour of `#minecraft:shulker_boxes`) — [Block tag (Java Edition)](https://minecraft.wiki/w/Block_tag_(Java_Edition))
- Crimson and warped fences initially did not connect to overworld or nether brick fences; resolved in 20w13a (MC-171286) — [MC-171286](https://bugs-legacy.mojang.com/browse/MC-171286) (via search snippet)
- A fence connecting to an open door was reported and closed as Works As Intended (MC-269546); different fence/wall types not connecting to each other closed as Works As Intended (MC-2938) — search snippets of [MC-269546](https://bugs-legacy.mojang.com/browse/MC-269546), [MC-2938](https://bugs-legacy.mojang.com/browse/MC-2938) (page fetch failed: ECONNRESET)
- Current method surface of `FenceBlock` (extends `CrossCollisionBlock`): `connectsTo(BlockState, boolean, Direction)` (Yarn name `canConnect(state, neighborIsFullSquare, dir)`), `private isSameFence(BlockState)` (Yarn `canConnectToFence`), `getStateForPlacement`, `updateShape(BlockState, LevelReader, ScheduledTickAccess, BlockPos, Direction, BlockPos, BlockState, RandomSource)` (Yarn `getStateForNeighborUpdate`), `createBlockStateDefinition`, plus separate `getOcclusionShape`, `getVisualShape`, collision shape, `getCullingShape`, `isPathfindable` — [mappings.dev 1.21.6 FenceBlock](https://mappings.dev/1.21.6/net/minecraft/world/level/block/FenceBlock.html). The boolean parameter is literally "neighbour face is a full square", confirming the face-sturdiness test.
- **[unverified]** Logic of `connectsTo`: connect if (not an exception block AND the neighbour's face toward the fence is sturdy/full) OR `isSameFence` OR the neighbour is a fence gate whose hinge axis lines up (`FenceGateBlock.connectsToDirection`: gate facing axis perpendicular to the link direction). `isSameFence(n)` = `n` is in `#minecraft:fences` AND (`n` in `#minecraft:wooden_fences`) == (self in `#minecraft:wooden_fences`). This is why oak↔crimson connect but oak↔nether brick do not. Exception list (`Block.isExceptionForConnection`, name confirmed in [NeoForge 1.20.6 javadoc listing](https://nekoyue.github.io/ForgeJavaDocs-NG/javadoc/1.20.6-neoforge/net/minecraft/world/level/block/FenceBlock.html)): leaves, barrier, carved pumpkin, jack o'lantern, melon, pumpkin, shulker boxes — only shulker boxes and barrier are confirmed above.

**Walls**
- Java states: `north/east/south/west` ∈ {`none` (default), `low`, `tall`} ("How the wall extends from the center post"); `up` (default `true`, "When true, the wall has a center post"); `waterlogged` — [Wall](https://minecraft.wiki/w/Wall)
- The tri-state sides replaced booleans in 1.16 (20w06a): "Walls no longer have gaps when stacked vertically. Their blockstates now use 'none' 'low' and 'tall'…" — [Wall, history](https://minecraft.wiki/w/Wall)
- Tall side: the top of a connected side "rises slightly to support any block immediately above if it covers the 2-pixel-wide area" on the wall top — [Wall](https://minecraft.wiki/w/Wall)
- Post (`up`): always present if covered by a banner, pressure plate, ground torch / soul torch / redstone torch, sign, tripwire, or another wall with a post; a block covering the four centre pixels also forces a post unless it would make the wall raise its top on two opposite sides; otherwise a post appears "unless connecting to only two opposite sides or all four sides" — [Wall](https://minecraft.wiki/w/Wall)
- Walls connect to "any horizontally adjacent connectable block surface, bars or glass pane"; they do NOT connect to fences, but do connect to fence gates — [Wall](https://minecraft.wiki/w/Wall)
- History: walls connect to stair backs (17w15a); "Walls now connect to the bottom and sides of glass panes and iron bars" (20w15a); "Walls now properly connect to pressure plates, banners, and string" (20w17a); in 1.9 (15w43b) wall models reworked for model combining — [Wall history](https://minecraft.wiki/w/Wall)

**Glass panes / iron bars**
- Java states identical in shape to fences: four booleans + `waterlogged` — [Glass Pane](https://minecraft.wiki/w/Glass_Pane)
- "All glass panes now connect to glass" and to iron bars (1.7.2, wiki flags [verify]); since Beta 1.9-pre4 panes attach to some non-full blocks (slabs, stairs, pistons, farmland, doors, signs, fences); 17w15a: connect to stair backs; 20w15a: walls connect to the bottom and sides of panes — [Glass Pane](https://minecraft.wiki/w/Glass_Pane)
- Isolated pane: since 15w31a (1.9) "Glass panes without any connections are now a basic central post, rather than a plus shape"; footprint 2×2 pixels; never horizontal — [Glass Pane](https://minecraft.wiki/w/Glass_Pane)
- Panes and iron bars do not connect to fence gates: "Wooden fences, nether brick fences and walls connect to fence gates, but glass panes and iron bars do not." — [Fence Gate](https://minecraft.wiki/w/Fence_Gate)
- **[unverified]** Panes and bars share a "same family" rule via `IronBarsBlock` (panes extend it) plus a `#minecraft:walls` check, so any pane/bars connects to any other pane/bars regardless of colour/material.

**Fence gates**
- Java states: `facing` (N/E/S/W; for a closed gate the placer's facing or the last swing direction), `open`, `in_wall` ("If true, the gate is lowered by three pixels, to accommodate attaching more cleanly with walls"), `powered` — [Fence Gate](https://minecraft.wiki/w/Fence_Gate)
- A placed gate "automatically faces toward the player who placed it, regardless of any other fences around it"; hand-opened gates swing away from the player — [Fence Gate](https://minecraft.wiki/w/Fence_Gate)
- The wiki does not state the `in_wall` rule. **[unverified]** `in_wall` is true when a wall (`#minecraft:walls`) is adjacent on either side of the gate's hinge axis (the two neighbours perpendicular to `facing`), recomputed on neighbour change.

**Storage and update**
- Chunk sections store a palette of block states whose compound entries carry `id` + `properties` (renamed from `Name`/`Properties` in a 26.3 snapshot) and a packed array of 4096 palette indices, minimum 4 bits/entry; a single-entry palette omits the data array — [Chunk format](https://minecraft.wiki/w/Chunk_format). Since connection booleans are properties, they are saved to disk.
- Historically (14w11a) block states were "Only used in the game engine, not saved in world files" — [Block states](https://minecraft.wiki/w/Block_states)
- **[unverified]** Pre-1.13, fence/pane/wall connections were "actual state" computed at read time (`getActualState`) from neighbours and never written to the world (metadata held only the wood type); the Flattening (1.13) made them stored properties maintained by `updateShape`. I could not reach the relevant 1.13 changelog paragraph (page truncated).

### Inferences
- State counts (arithmetic from the listed properties): fence/pane = 2⁴×2 = **32** states per block; wall = 3⁴ sides × 2 `up` × 2 `waterlogged` = **324** (the "162" figure in the brief is 3⁴×2 without waterlogged); fence gate = 4×2×2×2 = **32**.
- Java's rule set is effectively a matrix of "families": wooden fences, nether-brick-type fences, walls, panes/bars, fence gates, plus "sturdy face" as a universal accept. Two non-wooden fences in `#fences` but not in `#wooden_fences` (nether brick + a mod's metal fence) would connect to each other — the tag is a boolean, not a family id. A game designing this fresh should model the family explicitly (a set/enum id) instead of a single wooden/non-wooden bit.
- For the target design ("derive at read time, never store"), the Java decision function is a pure function of (self, neighbour block type + neighbour's facing face shape, direction) for fences/panes, plus the block above for walls (tall/low, post). Everything needed is the 4 horizontal neighbours (+1 above for walls), which fits a 34³ meshing border.

### Gaps
- Exact Java `connectsTo` body and full exception list (leaves etc.) not verified from a fetched source.
- The `in_wall` determination rule and the pane "same family" rule not verified.
- No primary-source quote for the pre-1.13 computed-state behaviour.

## 2. Shapes and multipart models

### Takeaway
Fence post is 4×4 px centred (6..10), visual/selection height 16, collision 24 (1.5 blocks); walls also collide at 1.5 blocks; panes are 2 px thick with collision = shape. Java's `multipart` blockstate composes a always-on post plus one rotated "side" model per true direction, reducing a fence from 5 models + 16 variants to 2 models.

### Cited Findings
- Fence: visual and hitbox height 1 block, entity collision box 1.5 blocks; since 1.9-pre5 the selection area matches the collision box footprint — [Fence](https://minecraft.wiki/w/Fence)
- Walls: "1.5 blocks tall for player or mob collisions, and 1 block tall for all other purposes" — [Wall](https://minecraft.wiki/w/Wall)
- Closed gate: "a barrier one and a half blocks high"; open gate "completely non-solid, similar to a sign or a torch" — [Fence Gate](https://minecraft.wiki/w/Fence_Gate)
- Pane: isolated = 2×2 px post; "The collision box is identical to the shape of the pane." — [Glass Pane](https://minecraft.wiki/w/Glass_Pane)
- `CrossCollisionBlock` (shared base of fences and panes/bars) constructor takes five floats: two widths/radii (post, extension), two bounding heights (post, extension) and a collision height — [mappings.dev 1.17 CrossCollisionBlock](https://mappings.dev/1.17/net/minecraft/world/level/block/CrossCollisionBlock.html) (via search snippet). **[unverified]** Fence values: (2, 2, 16, 16, 24) → post x/z 6..10, arms 6..10 wide extending to the edge, visual 16, collision 24; panes (1, 1, 16, 16, 16) → 7..9.
- Concrete community fence (Bedrock wiki tutorial, pixel units): post cube 4×16×4 centred; rails two per side, 2 px wide × 3 px tall × 6 px long at y 6..9 and 12..15; collision post box [6,0,6]→[10,24,10], arm boxes 4 px wide and 24 tall reaching the block edge (e.g. north [6,0,0]→[10,24,10]); selection 16 tall — [Bedrock Wiki: Custom Fences](https://wiki.bedrock.dev/blocks/custom-fences)
- Separate shapes per purpose in Java: occlusion, culling, visual, collision, camera-collision — [mappings.dev FenceBlock](https://mappings.dev/1.21.6/net/minecraft/world/level/block/FenceBlock.html)
- Multipart format: `multipart` is used "instead of variants to combine models based on block state attributes"; `when` unset → "the model always applies"; `OR` / `AND` lists ("Cannot be set alongside other cases"); a value may be `a|b` to match several; `apply` carries `model`, `y` rotation (multiples of 90) and `uvlock` — [Tutorial:Models](https://minecraft.wiki/w/Tutorial:Models)
- Fence example: `oak_fence_post` with no condition plus four `oak_fence_side` cases (`north/east/south/west = true`) with `y` 0/90/180/270 and `uvlock: true`; "the fence post, is always used, the other models are used only if certain conditions are met"; this reduces the models to two, versus "five models and 16 variants used in Java Edition 1.8" — [Tutorial:Models](https://minecraft.wiki/w/Tutorial:Models)
- Multipart was added in 15w31a ("Models can now be put together based on block state attributes, such as fences"), and the vanilla model set shrank by almost 300 models — [Model](https://minecraft.wiki/w/Block_model)
- Wall connecting part sits 2 px below the post top since 15w31a (was 3) — [Wall history](https://minecraft.wiki/w/Wall)

### Inferences
- Wall per-side shape: low side top ≈ 14/16, tall side and post 16/16, collision 24/16 (low height inferred from "2 px below"; the 4 px post width / side width are [unverified]).
- Mapping for the target engine: shapes on a 1/16 grid with a `collision_height: 24` override for posts and arms is exactly the Minecraft model; a composition of "post + rotated arm × connected directions" needs only 2 (fence), ~3 (wall: post, low side, tall side) or ~2–5 (pane) part definitions, with collision as the union of boxes — no need to enumerate 16/81 combinations as Bedrock add-ons must (see §3).

### Gaps
- Exact Java numeric shapes for walls and panes not confirmed from a fetched source.
- Java pane multipart part list (post, side, side_alt, noside, noside_alt) [unverified].

## 3. Bedrock

### Takeaway
Bedrock historically did not store fence connections (client-only computation); fences, panes and custom blocks are now moving to explicit `minecraft:connection_*` states (vanilla fences in the 26.40/26.50 previews; custom blocks via the experimental `minecraft:connection` trait since 1.21.130), which change "when the block or neighboring blocks change". Walls already store `wall_connection_type_*` and `wall_post_bit`.

### Cited Findings
- Vanilla fence states `minecraft:connection_east/north/south/west`: added in Preview 26.40.22, removed in 26.40.30, restored in 26.50.22, where "fence connection changes now trigger neighbor block updates for parity with Java"; worlds with `base_game_version` below 1.26.50 keep "the earlier client-only update behavior". No waterlogged state — [Fence](https://minecraft.wiki/w/Fence)
- Glass panes on Bedrock list the same `minecraft:connection_*` states; unconnected pane became a central post in beta 1.2.0.2 — [Glass Pane](https://minecraft.wiki/w/Glass_Pane)
- Walls: `wall_connection_type_east/north/south/west` ∈ {`none`, `short`, `tall`}, `wall_post_bit`, "Metadata is not supported"; walls connect to panes/bars since beta 1.16.0.63 and to glass blocks and trapdoors since 1.16.20.50 — [Wall](https://minecraft.wiki/w/Wall)
- Fence gates: `minecraft:cardinal_direction` (default `south`), `in_wall_bit` (0x8), `open_bit` (0x4); no `powered` state — [Fence Gate](https://minecraft.wiki/w/Fence_Gate)
- Trait docs: "The `minecraft:connection` block trait contains information about whether the block connects to other blocks, and if so, on what faces. The values of the states will change when the block or neighboring blocks change or move." Requires Bedrock 1.21.130+ and the "Upcoming Creator Features" experimental toggle; the only `enabled_states` value is `minecraft:cardinal_connections`, giving four boolean states read with `q.block_state('minecraft:connection_north')` in permutation conditions (page updated 2025-11-11) — [Microsoft Learn: Block Traits: connection](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/traits/connection)
- Community add-on recipe (format 1.26.70): trait as above; tag `minecraft:has_fence_connections` "tells vanilla wooden fences that they can connect to the block"; `minecraft:connection_rule` with `accepts_connections_from: "only_fences"` prevents bars, panes and walls from connecting; geometry has a `post` bone and four rail bones toggled by `bone_visibility` on the connection states; because collision/selection boxes "cannot be individually enabled/disabled based on block states", 14 permutations (4 single, 2 straight, 4 corner, 3 T, 1 cross) list the boxes explicitly; base collision 24 units tall — [Bedrock Wiki: Custom Fences](https://wiki.bedrock.dev/blocks/custom-fences). The page states no experimental toggle; Microsoft's page says the trait is experimental — the two disagree or the wiki is newer.
- Bug: Bedrock nether brick fences connect to fence gates though not to wooden fences (MCPE-188800) — [MCPE-188800](https://bugs.mojang.com/browse/MCPE-188800) (search snippet)

### Inferences
- Bedrock's "client-only" legacy behaviour is the closest precedent for "derive at read time, never store"; Mojang moved away from it for **parity with Java's neighbour updates** (gameplay that reads the state server-side, e.g. collision/pathfinding), not because derivation was unworkable. A derived design must make the server compute the same function for collision.
- The 14-permutation boilerplate is a direct cost of not being able to compose collision from parts; a native engine should compose collision from the same part list as the visual.

### Gaps
- Legacy Bedrock fence aux data (wood type in the data value) [unverified].
- Exact semantics of `minecraft:connection_rule` and the full list of Bedrock connection tags not fetched from Microsoft docs.

## 4. Cross-mod connection

### Takeaway
In Java the cross-mod link is purely data: a modded fence in `#minecraft:fences` + `#minecraft:wooden_fences` connects to vanilla wooden fences (and to any other mod doing the same), because tag files from all packs are merged additively. Bedrock's equivalent is the `minecraft:has_fence_connections` tag plus a `connection_rule`.

### Cited Findings
- Tag file: `replace` (optional, default false) and `values`, entries being ids, `#tag` references, or `{id, required}` objects where `required` is "true by default" — [Tag (Java Edition)](https://minecraft.wiki/w/Tag_(Java_Edition))
- NeoForge: "Overriding tag files is generally additive instead of replacing"; `replace: true` removes pre-existing entries; optional entries "will be ignored if absent", while a missing required entry means "the tag will not load"; mod-added common tags use the `c:` namespace — [NeoForge docs: Tags](https://docs.neoforged.net/docs/resources/server/tags/)
- `#minecraft:fences` and `#minecraft:fence_gates` also feed other behaviour tags (e.g. `blocks_motion_no_leaves`) — [Block tag (Java Edition)](https://minecraft.wiki/w/Block_tag_(Java_Edition))
- The 20w13a crimson/warped fix (MC-171286) shows the failure mode: a fence not placed in the right tag silently fails to connect — [MC-171286](https://bugs-legacy.mojang.com/browse/MC-171286)
- Bedrock: `minecraft:has_fence_connections` lets vanilla wooden fences connect to a custom block — [Bedrock Wiki: Custom Fences](https://wiki.bedrock.dev/blocks/custom-fences)

### Inferences
- For witness T4 ("a link between two packs"): mirror the tag approach — a pack declares membership in a named, namespaced connection group owned by another pack (e.g. `core:wooden_fences`), merge additively at content load, treat a reference to an absent pack's group as a validation error unless marked optional (Java's `required: false`). Test: pack A fence + pack B fence both in the group connect; a fence in a different group does not; removing pack B leaves A's fence valid and unconnected.
- Because Java stores connections, a pack update that changes group membership leaves stale arms in saved chunks until a neighbour update; a read-time derivation avoids this class entirely.

### Gaps
- Fabric docs on tags not fetched (NeoForge used as the representative loader doc).

## 5. Documented pitfalls

### Takeaway
Stored connections go stale whenever blocks are written without neighbour updates (worldgen structures, tools, version changes); rule-set inconsistencies are long-lived bug reports; state counts grow multiplicatively.

### Cited Findings
- Oak fences in Stronghold libraries generate unconnected (feedback post, 26.40 era, said to predate it) — [Minecraft Feedback post](https://feedback.minecraft.net/hc/en-us/community/posts/46625497599885-Oak-fences-in-libraries-in-the-Stronghold-are-not-connected-This-is-a-bug) (community feedback, not a confirmed bug)
- Bedrock 26.50.22 had to keep old worlds (`base_game_version` < 1.26.50) on the old update behaviour — a versioning burden created by changing how connections are updated — [Fence](https://minecraft.wiki/w/Fence)
- Inconsistency bugs: nether brick fence ↔ gate (MCPE-188800), crimson/warped (MC-171286), fence ↔ open door (MC-269546, WAI), fence ↔ barrier (MC-46432, fixed) — links above.
- Wall states went from booleans to `none/low/tall` (20w06a), tripling per-side values — [Wall](https://minecraft.wiki/w/Wall)

### Inferences
- 324 wall states × every wall material, all present in the global state table; a derived design keeps one stored state per block (or per waterlogged flag) and computes the rest.
- Cost of Java's approach: each block change fires `updateShape` on 6 neighbours, which may change their state and cascade; a read-time design moves the cost to meshing/collision queries (4–5 neighbour lookups per connected block), which scales with what is observed, consistent with an activity-bound cost model.

### Gaps
- No quantitative Mojang data on neighbour-update cost; no Mojang bug found specifically about WorldEdit/structure-block stale fences (search returned none).
