# Block interaction, doors and gates, and data-driven state transitions in voxel engines other than Minecraft Java (Luanti, Vintage Story, Bedrock, Hytale)

Scope: how the engines route an "interact" action to a block, how doors and gates are stored and toggled, who is allowed to toggle, what the client predicts, how state transitions are described as data, and what happens with concurrent or duplicate requests. Sources were read in December 2026 (Luanti `master`, Minetest Game `master`, vssurvivalmod `master`, Microsoft Learn). Code is described only, never copied. Line numbers are not given because the fetch tool could not report them reliably; function names are given instead.

## Q1. Luanti (Minetest): node callbacks, the Minetest Game doors and gates, protection, prediction

### Takeaway
In Luanti, all mod logic runs on the server. "Interact" is the place key aimed at a node: the engine runs the wielded item's `on_place`, and the default `on_place` hands over to the node's `on_rightclick` unless the player is sneaking. Minetest Game doors and gates are pairs (or quads) of distinct node names, toggled by `swap_node`. Doors check ownership and protection. Fence gates check nothing. The client predicts only placing and digging, never `on_rightclick`, and the server corrects a wrong guess by resending that single node.

### Cited Findings
**Callbacks (API reference)**
- `on_rightclick(pos, node, clicker, itemstack, pointed_thing)` is "called when clicker (an ObjectRef) used the 'place/build' key (not necessarily an actual rightclick) while pointing at the node". It must return the leftover itemstack. `pointed_thing` may be nil when a mod calls the function. Unlike `placer` and `user` in the item callbacks, the doc does not say `clicker` may be nil. — [Luanti API: definition tables](https://api.luanti.org/definition-tables/)
- `on_punch(pos, node, puncher, pointed_thing)` defaults to `core.node_punch`, which runs the `core.register_on_punchnode` callbacks. `on_dig` defaults to `core.node_dig`. `can_dig(pos, [player])` returns false to forbid digging. — [Luanti API: definition tables](https://api.luanti.org/definition-tables/)
- Item callbacks:
  - `on_place(itemstack, placer, pointed_thing)` runs when place is pressed while pointing at a node.
  - `on_secondary_use` is the same when not pointing at a node.
  - `on_use` runs on the punch/dig key. Defining it "disables normal client-side punch/dig behavior" and the interaction is forwarded to the server.
  - `placer`/`user` may be nil.
  — [Luanti API: definition tables](https://api.luanti.org/definition-tables/)
- "Mods are contained and ran solely on the server side". Definitions and media are sent to the client automatically. — [Luanti lua_api.md](https://raw.githubusercontent.com/luanti-org/luanti/master/doc/lua_api.md)
- Item fields:
  - `range` (default 4.0) is the pointing range while the item is held, and itemstack metadata can override it.
  - `pointable` takes `true`, `false` or `"blocking"`, and an item's `pointabilities` can override it.
  - The doc warns that "a client may point at non-pointable nodes" because the server does not check this.
  - `walkable` controls collision. `collision_box` may hold several boxes.
  — [Luanti API: definition tables](https://api.luanti.org/definition-tables/)

**Dispatch in builtin Lua**
- `core.item_place` handles a node target, a non-nil placer and a placer that is not sneaking. In that case it looks up the pointed node and calls its `on_rightclick` if one is defined, and returns that result, or the original stack if the callback returns nothing. With a nil placer the right-click path is skipped. Otherwise a node item falls through to `core.item_place_node`. — [builtin/game/item.lua](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/game/item.lua)
- `core.item_place_node` and `core.node_dig` call `core.is_protected` and, on a violation, `core.record_protection_violation`. Both log and refuse. `node_dig` also honours `diggable=false` and `can_dig`. No range check exists at this Lua layer. — [builtin/game/item.lua](https://raw.githubusercontent.com/luanti-org/luanti/master/builtin/game/item.lua)
- `core.is_protected(pos, name)`: "Returning true restricts the player name from modifying". "This function should be overridden by protection mods". Overriders should "cache and call the old version of this function if the position is not protected by the mod", so protection mods chain. `core.record_protection_violation` calls the functions registered with `core.register_on_protection_violation`. — [Luanti API: core namespace](https://api.luanti.org/core-namespace-reference/)
- `core.swap_node` "keeps the metadata intact and will not run con-/destructor callbacks". `core.set_node` deletes existing metadata. — [Luanti API: core namespace](https://api.luanti.org/core-namespace-reference/)

**Server packet handler (engine C++, `Server::handleCommand_Interact`)**
- The packet carries an action (start digging, stop digging, digging completed, place, use, activate), a hotbar index, a pointed thing and a piggybacked player position. — [serverpackethandler.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/serverpackethandler.cpp)
- Checks run in this order:
  1. A dead player: the prediction is fixed up and `on_cheat("interacted_while_dead")` fires.
  2. A hotbar index out of range is rejected.
  3. A missing `interact` privilege: the prediction is fixed up and the request is rejected.
  4. With the `AC_INTERACTION` anticheat flag, outside singleplayer, `checkInteractDistance` compares the distance with the tool range plus a 2.6-node margin. On failure the server logs "too far", fires `on_cheat("interacted_too_far")` and fixes up the prediction.
  5. The *activate* action is not distance-checked.

  — [serverpackethandler.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/serverpackethandler.cpp)
- *Place* on a node calls `item_OnPlace`, which reaches `on_rightclick` through the Lua layer above, then calls `fixupNodePrediction`. *Digging completed* re-validates that the dig start position matches, that the tool can dig, and the dig time (`dug_too_fast` and similar cheat events), then calls `node_on_dig`. — [serverpackethandler.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/serverpackethandler.cpp)
- `fixupNodePrediction` resends the real node with a single `TOCLIENT_ADDNODE`, not the whole mapblock: the node under, plus the node above for *place*. It also resends changed metadata. It runs when the prediction failed or the block is still on the wire. The source comment says this is done on purpose by "not sending the entire mapblock". — [serverpackethandler.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/serverpackethandler.cpp)
- The interact packet has no sequence number, acknowledgement or idempotency key. Packets are processed in arrival order. The only per-interaction server state is the anti-cheat dig start position and time. — [serverpackethandler.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/serverpackethandler.cpp)
- Prediction is declared per item:
  - `node_placement_prediction`: nil on a node item means automatic, nil on a non-node item means none, `""` means none, and any other value is the node name the client places immediately.
  - `node_dig_prediction`: defaults to `"air"`, and `""` means none.
  - In both cases the server "will always update with actual result shortly".

  — [Luanti API: definition tables](https://api.luanti.org/definition-tables/)

**Minetest Game `doors` mod (described from `mods/doors/init.lua`)**
- Each door type registers four node names, `_a`, `_b`, `_c` and `_d`, plus a shared invisible upper half `doors:hidden`. The hidden half is not pointable or diggable and has a thin hinge collision box. A `state` integer in node metadata encodes the door: even is closed, odd is open, 0–1 is left hinge, 2–3 is right hinge. A `transform` table maps (state, param2 facing) to (suffix, new param2). The open/closed status is therefore stored twice, once in the node name (which selects the mesh and collision) and once in meta. — [doors/init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/doors/init.lua)
- `door_toggle(pos, node, clicker)`:
  1. Reads `state`. If it is missing, for example on a mapgen-placed door, it infers the state from the suffix.
  2. Migrates the legacy owner meta.
  3. If a clicker is given and `default.can_interact_with_node` fails, it returns false. A nil clicker (mod or automation call) skips the check.
  4. Flips the state's parity.
  5. Validates the param2 lookup.
  6. Plays the open or close sound at the door with `max_hear_distance = 10`.
  7. Calls `swap_node` to the new suffix and param2, keeping the meta, then writes the new `state`.

  — [doors/init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/doors/init.lua)
- Door `on_rightclick` calls `door_toggle` with the clicker and returns the itemstack. A definition may supply its own `on_rightclick`. — [doors/init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/doors/init.lua)
- On placement:
  - The door craft item's `on_place` first defers to the pointed node's own `on_rightclick` when the player is not sneaking.
  - It checks `minetest.is_protected` on both halves and derives the facing from the placer's look direction.
  - It picks the right hinge (`_b`) automatically when the side neighbour is in group `door`, so that two doors make a double door.
  - Protected types store an `owner`.

  — [doors/init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/doors/init.lua)
- Protected doors (`protected = true`, for example steel) get `can_dig = can_dig_door` and immunity to explosions (`on_blast` is a no-op). Keys can open them (`on_key_use`), and only the owner may set a `key_lock_secret` with the skeleton key. Others trigger a protection violation. — [doors/init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/doors/init.lua)
- `doors.get(pos)` returns an object with `open`, `close`, `toggle` and `state`. `open` and `close` act only if the state must change, so they are idempotent. `toggle` always flips. Passing a nil player skips the permission check. — [doors/init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/doors/init.lua)
- Fence gates:
  - `doors.register_fencegate` registers `<name>_closed` and `<name>_open`, two meshes. The open one is hidden from the creative inventory.
  - `on_rightclick` swaps between them through a `_gate` field and plays `_gate_sound` at gain 0.15 with `max_hear_distance = 8`.
  - Gates have no protection or owner check.
  - The closed gate's collision box grows upward by 3/8 when the `enable_fence_tall` setting is on.
  - The open gate collides through two boxes: a thin panel along one edge and a low hinge block.

  — [doors/init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/doors/init.lua)
- Trapdoors use two node names, the base and `_open`, with different nodeboxes. Toggling swaps the name and keeps param1 and param2. — [doors/init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/doors/init.lua)

### Inferences
- Opening a door in Luanti costs a full round trip. The client has no prediction hook for `on_rightclick` (prediction is only `node_placement_prediction` and `node_dig_prediction`, and mod code runs only on the server), so the door visibly changes only when the server's node update arrives.
- `door_toggle` is a blind flip. If two players' place packets for one door are processed in the same server step, the two flips cancel out and the door ends where it started. Two sounds play. A duplicated packet behaves the same way. Neither the engine nor the mod offers a compare-and-set. The idempotent forms exist only as Lua API (`doors.get(pos):open()` and `:close()`).
- Permission is layered:
  - engine: the `interact` privilege and a distance check;
  - builtin: `is_protected` for place and dig only;
  - mod: `can_interact_with_node` for doors, an ownership check written per mod.

  `on_rightclick` is not protection-checked by the engine. Each node decides, which is why gates are open to everyone.
- The data model is "state = a different node name" (swap) plus redundant meta. Hinge side and facing are stored state chosen at placement, not derived.

### Gaps
- The body of `default.can_interact_with_node` (in the `default` mod) was not read. From its name and use, it presumably combines owner meta with `is_protected`. Unverified.
- No line numbers. The exact Luanti release tag was not pinned (`master` was read).
- No Luanti statement was found on what happens when two players' interact packets for the same node arrive in the same server step, beyond sequential processing.

## Q2. Vintage Story: the interaction lifecycle, door and gate implementation, storage, client and server

### Takeaway
Vintage Story runs block interaction as a client-first lifecycle: `OnBlockInteractStart`, then `OnBlockInteractStep` every frame, then `OnBlockInteractStop` or `OnBlockInteractCancel`. The client runs the method locally and syncs to the server only if it returned true, so the same code runs on both sides and doubles as prediction. Fence gates (`BlockFenceGate`) keep open/closed in the block's variant code and swap blocks with `ExchangeBlock`. Modern doors keep `opened` in a block entity behaviour (`BEBehaviorDoor`), synced through tree attributes, with an animation and rotated collision boxes. Access is governed by land claims, where a dedicated "Traverse" level allows opening doors without full "Use" rights.

### Cited Findings
**Lifecycle (official API docs, `Block`)**
- `OnBlockInteractStart`: "When a player does a right click while targeting this placed block". Return "False if the interaction should be stopped. True if the interaction should continue". "If you return false, the interaction will not be synced to the server." — [VS API: Block](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.Block.html)
- `OnBlockInteractStep`: "Called every frame while the player is using this block. Return false to stop the interaction." `OnBlockInteractStop`: "always called once an interaction is over". `OnBlockInteractCancel`: "When the player released the right mouse button". Returning false denies the cancellation. — [VS API: Block](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.Block.html)
- `Activate(world, caller, blockSel, activationArgs)` is a separate, non-player entry: "When a Command Block, console command or (perhaps in future) non-player entity wants to activate this placed block". — [VS API: Block](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.Block.html)
- `OnBlockPlaced` and `OnBlockRemoved` run "except during worldgen or via ExchangeBlock()". `ExchangeBlock` is the swap that skips the place and remove hooks, the analogue of Luanti's `swap_node`. — [VS API: Block](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.Block.html)
- `OnGettingBroken` "is called only client side, every 40ms during breaking". `OnBeingLookedAt` is "Called by the server and the client". — [VS API: Block](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.Block.html)

**Shared door base (`BlockBaseDoor`)**
- `OnBlockInteractStart`:
  1. Asks every block behaviour through `DoesBehaviorAllow`, which runs each behaviour's `OnBlockInteractStart`. For a two-tall `BlockDoor` it also checks the other half. A behaviour that handles the event vetoes the open.
  2. Calls the abstract `Open` and plays the `triggerSound` attribute, default `sounds/block/door`, passing the player.
  3. Calls `TryOpenConnectedDoor`, except for `roughhewnfencegate`.
  4. Triggers a client-only first-person hand animation.
  5. Returns true.

  — [vssurvivalmod BlockBaseDoor.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Block/BlockBaseDoor.cs)
- `TryOpenConnectedDoor` opens the paired door only if the link is mutual: the partner is the same door `type` and points back. — [vssurvivalmod BlockBaseDoor.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Block/BlockBaseDoor.cs)
- `BlockBaseDoor` implements `IClaimTraverseable`. — [vssurvivalmod BlockBaseDoor.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Block/BlockBaseDoor.cs)

**Fence gate (`BlockFenceGate`): state as variant codes**
- Variants:
  - `type`: `n` or `w` (the axis);
  - `state`: `opened` or `closed`;
  - `knobOrientation`: `left` or `right` (the hinge);
  - `cover`: drops use `free`.
- `Open()` builds the opposite `state` with `CodeWithVariant` and calls `ExchangeBlock`.

— [vssurvivalmod BlockFenceGate.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Block/BlockFenceGate.cs)
- `Activate()` honours an `"opened"` argument and does nothing if the gate already has the requested state. This is a set-to-target, idempotent entry, unlike the toggling player path. — [vssurvivalmod BlockFenceGate.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Block/BlockFenceGate.cs)
- Placement (`TryPlaceBlock`) does the following:
  - picks the axis from the player's orientation;
  - picks the hinge with `GetSuggestedKnobOrientation`, which mirrors a neighbouring gate to form a double gate or looks at fence neighbours and free space;
  - copies the neighbour gate's open state.

  `GetRotatedBlockCode` swaps axis and hinge on rotation. — [vssurvivalmod BlockFenceGate.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Block/BlockFenceGate.cs)

**Door (`BEBehaviorDoor`): state in a block entity**
- The persisted fields are `opened`, `rotateYRad`, `invertHandles`, `leftDoorPos` and `rightDoorPos`, plus lock fields `LockedByKey`, `KeyId`, `RoomCode` and `StoryLockedCode`. They live in tree attributes (`ToTreeAttributes` and `FromTreeAttributes`). — [vssurvivalmod BEBehaviorDoor.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockEntityBehavior/BEBehaviorDoor.cs)
- `OnBlockInteractStart` refuses when the block's `handopenable` is false, outside Creative ("cannot be opened by hand"). Otherwise it calls `ToggleDoorState(byPlayer, !opened)` and sets `PreventDefault`. — [vssurvivalmod BEBehaviorDoor.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockEntityBehavior/BEBehaviorDoor.cs)
- `ToggleDoorState`:
  1. On the server, rolls `breakOnTriggerChance`, which may break the door.
  2. Sets `opened` and animates the wing (an animation keyed `"opened"` with `easingSpeed`, default 10).
  3. Plays the sound at pitch 1.1 when opening and 0.9 when closing.
  4. Toggles the paired wing.
  5. On the server, fires neighbour updates across the door's width and height on its swing side.
  6. Calls `MarkDirty(true)`.

  The client rebuilds the mesh and animation when new tree data arrives. — [vssurvivalmod BEBehaviorDoor.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockEntityBehavior/BEBehaviorDoor.cs)
- Collision and selection boxes switch between `boxesOpened` and `boxesClosed`. They are rotated by `RotateYRad`, and the open boxes are rotated ±90° depending on `invertHandles`. `IsSideSolid` reports the solid face for each state. — [vssurvivalmod BEBehaviorDoor.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockEntityBehavior/BEBehaviorDoor.cs)
- The lock fields are persisted, but neither `OnBlockInteractStart` nor `ToggleDoorState` in this file checks them. The enforcement lives elsewhere and was not found. — [vssurvivalmod BEBehaviorDoor.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockEntityBehavior/BEBehaviorDoor.cs)

**Access (land claims)**
- `IClaimTraverseable` is implemented on a Block, BlockBehavior, BlockEntity or BlockEntityBehavior "to allow it to be traversed for players with Traverse permissions to the land claim". `AllowTraverse()` defaults to true. — [VS API: IClaimTraverseable](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.IClaimTraverseable.html)
- Player-facing levels: Traverse allows opening doors and trapdoors (command `/land claim allowtraverseveryone true`). Use includes Traverse and adds interacting with blocks and containers. The wiki was last verified around 1.21.x. — [VS wiki: Land claiming](https://wiki.vintagestory.at/Land_claiming)

### Inferences
- The client-first lifecycle gives Vintage Story prediction "for free": the client already ran `Open` or `ToggleDoorState` locally and played the sound and animation before the server confirms. Server correction then comes through normal block and block entity sync (`MarkDirty`). This fits a shared `game_sim` approach, but it requires the interaction code to be deterministic and side-aware.
- Two storage strategies coexist in one game:
  - A cheap gate keeps the state in the block id (a variant), so changing state means exchanging the block.
  - A rich door keeps the state in a block entity (animation, pairing, locks), so changing state means writing a field and syncing the entity.

  The variant approach keeps the state in the chunk palette and needs no per-block object, which matches the ADR 0029 cost model better.
- The player path for doors computes the target as `!opened` at the time it runs, a blind toggle. Two players toggling within one tick: as in Luanti, both requests flip the door one after the other, so the door returns to its starting position. `Activate` with an explicit target is the idempotent alternative.
- The "Traverse" permission tier shows that "may open a door" is commonly separated from "may modify blocks" and from "may use containers". That separation is a strong precedent for Mossholm's "who may change which property" rule.

### Gaps
- `BlockBehaviorDoor.cs` (where lock and claim enforcement probably sits) was not read. Where the engine calls `world.Claims.TryAccess(..., EnumBlockAccessFlags.Use/Traverse)` before `OnBlockInteractStart` lives in the closed-source engine (VintagestoryLib) and was not verified.
- The client→server interaction packet format, any sequence numbering, and how the server reconciles a client that predicted a refused interaction are not documented publicly. I found no source.
- Whether `PlaySoundAt(..., byPlayer)` suppresses the server-sent sound for the acting player (to avoid a double sound after prediction) is common VS modding lore, but unverified here.

## Q3. Hytale

### Takeaway
The only official material found is a 2019 dev blog: an opened door is a different block whose model plays an animation, and modders were promised state changes on interaction. Current (2026) APIs are known only from community documentation, which is unverified.

### Cited Findings
- Interacting with a door changes the underlying block to an "opened door" block, and the game plays an animation on that block's model. The same approach covers trapdoors, chests, levers and lanterns. Modders "will be able to create custom blocks that change state when interacted with". The page itself is flagged as outdated. — [Hytale: Exploring Hytale's block tech (2019)](https://www.hytale.com/news/2019/2/exploring-hytale-s-block-tech)
- UNVERIFIED (community skill guide, not official):
  - Blocks are JSON `.blocktype` assets in a plugin asset pack.
  - An `Interactions` map keys triggers (`Use`, `Attack`) to namespaced interaction ids.
  - Door examples map state keys such as `open=true,facing=north,half=lower` to models.

  — [hytale-custom-blocks community guide](https://skills.sh/mnkyarts/hytale-skills/hytale-custom-blocks)
- UNVERIFIED (one community mod): LockDoors API cycles through blocked, open-in and close-in states, with a configurable relock time. — [CurseForge: LockDoors API](https://www.curseforge.com/hytale/mods/lockdoors-api)

### Inferences
- The official design matches Luanti's and Vintage Story's gates: open/closed is part of the block's identity, and the animation is presentation layered on top.

### Gaps
- No official current Hytale documentation on the interaction API, prediction or permissions was found. A CurseForge "Block State Changing" support article was listed in the search results but not read.

## Q4. Data-driven state transitions: declaring states, conditions and transitions; stored versus derived

### Takeaway
None of the engines examined declare transitions ("from state A, on interact, go to B, if permitted") purely in data.
- Bedrock declares the state space in JSON: enumerated states, and permutations whose components are selected by Molang conditions over states. It has moved transitions into script through "custom components" (`onPlayerInteract`, then `setPermutation(withState(...))`), with JSON parameters per permutation.
- Vintage Story declares variants in JSON and transitions in C# classes.
- Luanti declares nothing: transitions are Lua callbacks.

A declarative transition table with an expected source state would go beyond these precedents.

### Cited Findings
- Bedrock block states: the values are bool, int or string arrays, or an int range `{min,max}`. "The first item in the values array is used as the default". There are at most 16 values per state. States require format version 1.19.70+. — [Bedrock Wiki: Block States](https://wiki.bedrock.dev/blocks/block-states) (community wiki, widely used)
- Bedrock permutations: the count is the product of the number of values of each state. "the number of permutations your block has is based on the states it has, not the number of items in the permutations array". — [Bedrock Wiki: Block Permutations](https://wiki.bedrock.dev/blocks/block-permutations)
- Bedrock permutation conditions are Molang over states, for example `q.block_state('minecraft:connection_north')` in the connection trait example. That trait needs 1.21.130+ and an experimental toggle. — [Microsoft Learn: connection trait](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/traits/connection)
- Custom components (V2):
  - A script registers them in `system.beforeEvents.startup` through `blockComponentRegistry.registerCustomComponent(name, impl)`. They are attached in block JSON like native components.
  - "a component on a permutation overrides the component on the base block".
  - The JSON parameters reach the script, so one component behaves differently per permutation.
  - "all the event notifications are stateless".
  - With several custom components, events are delivered in listed order.

  — [Microsoft Learn: Introducing Custom Components](https://learn.microsoft.com/en-us/minecraft/creator/documents/customcomponents)
- State changes in Bedrock: `BlockPermutation.withState()` returns a new permutation with one state changed, which is applied with `Block.setPermutation()`. The commands `setblock` and `fill` accept state arguments. — [Bedrock Wiki: Block States](https://wiki.bedrock.dev/blocks/block-states); [Microsoft Learn: BlockPermutation](https://learn.microsoft.com/minecraft/creator/scriptapi/minecraft/server/blockpermutation)
- Vintage Story keeps states as variant codes in JSON (gate `state: opened|closed`). Transitions are code (`CodeWithVariant` + `ExchangeBlock`). Rich state goes into block entity tree attributes. — [vssurvivalmod BlockFenceGate.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Block/BlockFenceGate.cs); [BEBehaviorDoor.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockEntityBehavior/BEBehaviorDoor.cs)
- Luanti stores states as distinct node names plus param2 and meta. Transitions are Lua callbacks (`swap_node`). — [doors/init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/doors/init.lua)
- Stored versus derived, as each engine handles it:
  - Vintage Story gates store the hinge (`knobOrientation`), chosen at placement from neighbours, and copy a neighbour gate's open state at placement. Both are stored, not derived at read time. — [BlockFenceGate.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Block/BlockFenceGate.cs)
  - Luanti doors store the hinge (suffix `_b`) chosen at placement from a door neighbour. Mapgen doors without meta get their state re-derived from the suffix: the node name is the source of truth and meta is a cache. — [doors/init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/doors/init.lua)
  - Bedrock's connection trait exposes neighbour connections as states (`minecraft:connection_north` and so on) that the engine maintains from neighbours. The data reads them like stored states. — [Microsoft Learn: connection trait](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/blockreference/examples/traits/connection)

### Inferences
- Bedrock's split is the closest precedent to Mossholm's model of enumerated properties with components per state:
  - the state space and the per-state components live in data;
  - behaviour lives in a server-side component with data parameters.

  The Mossholm addition would be a declarative "interaction rule" in RON, roughly: which property, the allowed source values, the target value, the required permission, and the sound. Without it, every gate or door needs code.
- An explicit expected-from value in the rule (or in the client intent) turns the blind toggle seen in Luanti and Vintage Story into compare-and-set. Vintage Story's gate `Activate("opened")` and Luanti's `doors.get():open()` show that the engines already needed an idempotent "set to X" form beside the toggle, though only for non-player callers.
- Derived properties (fence connections, double-door pairing, hinge mirroring) should not be client-settable. Both Vintage Story and Luanti compute them at placement and store them. Bedrock lets the engine maintain them as trait states. A rule that only "interactable" properties may be the target of an interact intent keeps derived and presentation state out of the client's reach.

### Gaps
- I did not confirm the exact Bedrock format version at which the old JSON block `events`/triggers (including `set_block_state`) were removed with the end of Holiday Creator Features. The Bedrock Wiki links a "Block Event Migration" page that was not read.
- No current official per-block or per-world permutation limit figure was found.
- No engine found exposes a data-only transition graph (state machine) for blocks. Third-party data-driven door mods were not surveyed.

## Q5. Conflict resolution and duplicate requests

### Takeaway
Neither Luanti nor Vintage Story (as far as the source shows) protects a block interaction with sequence numbers, idempotency keys or expected-state checks. Luanti processes interact packets one by one in arrival order and repairs a wrong client prediction by resending the single node. Toggles are blind, so two concurrent or duplicated toggles cancel out.

### Cited Findings
- Luanti has no sequence, acknowledgement or idempotency on `TOSERVER_INTERACT`. Each packet is handled as it arrives. — [serverpackethandler.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/serverpackethandler.cpp)
- Luanti's prediction repair is per node, by `TOCLIENT_ADDNODE`, deliberately not the whole mapblock, and also when the block is still in flight. — [serverpackethandler.cpp](https://raw.githubusercontent.com/luanti-org/luanti/master/src/network/serverpackethandler.cpp)
- Luanti `door_toggle` flips parity from the current meta value. `doors.get():open()` and `:close()` check the current state first. — [doors/init.lua](https://raw.githubusercontent.com/luanti-org/minetest_game/master/mods/doors/init.lua)
- The Vintage Story door's player path targets `!opened`. The gate's `Activate` with a target state is a no-op when the state already matches. — [BEBehaviorDoor.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/BlockEntityBehavior/BEBehaviorDoor.cs); [BlockFenceGate.cs](https://raw.githubusercontent.com/anegostudios/vssurvivalmod/master/Block/BlockFenceGate.cs)

### Inferences
- For an authoritative server that processes the intents of one tick in a deterministic order, the safest pattern from these precedents is the following:
  1. The intent names the cell, the property and the expected current value (or the target value).
  2. The server applies the first matching intent in its tick order.
  3. A later intent in the same tick whose expectation no longer holds is a no-op or a typed rejection, not a second flip.
  4. The rejected client is corrected with a per-cell resend, as in Luanti's `fixupNodePrediction`, rather than a chunk resend.

  This makes duplicates harmless without a per-request id. An "expected -> target" intent is naturally idempotent.
- If the client predicts (the Vintage Story style), the client must roll back the predicted cell when the server state differs. Luanti shows the cheapest correction channel: resend only the affected cell.
- Range and permission checks belong on the server before any callback, as Luanti does with `checkInteractDistance` plus the privilege. Note Luanti's gap: the "activate" action is not distance-checked, and pointability is not checked server-side. Those are precedents of holes to avoid.

### Gaps
- No public source describes Vintage Story's engine-side ordering of concurrent interactions or any idempotency. No engine examined documents a deliberate "two players, one tick" policy. The cancelling-toggle outcome is inferred from the code paths, not documented.
