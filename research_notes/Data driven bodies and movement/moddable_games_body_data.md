# How moddable voxel and sandbox games define bodies as data

Research date: 2026-12-22. Ideas only, no code copied.

**Versions read**

| Game | Version of the source | How it was read |
|---|---|---|
| Minecraft Java | wiki "Attribute" page; its history stops at 26.2 Snapshot 5, and its sidebar names 26.4.1 as latest release | Through a summarising fetch tool, not the raw page. No Mojang page could be opened. |
| Minecraft Bedrock | `bedrock-samples` main = 1.26.70.3; Microsoft component docs (GitHub main; the component list is dated 2026-11-06) | Raw files |
| Luanti | `lua_api.md` and `settingtypes.txt` on master; the `set_physics_override` section is identical in tag 5.18.1 (latest release, Dec 2026); server code at tag 5.18.1 | Raw files |
| Vintage Story | public `vsapi` / `vsessentialsmod` master; `vsapi` head is "1.23.0-pre.4", 2026-12-14 (a **pre-release**) | Raw files |
| Hytale | official docs.hytale.com, "Release 0.8.3" | Raw HTML; NPC pages through the summarising tool |
| Terasology | `develop` branch | Raw files |
| Roblox | `creator-docs` main | Raw file |
| Pehkui (Java size mod) | branch `neoforge/1.21` | Raw file |

## 1. Minecraft Java: entity attributes

### Takeaway
Java uses one flat list of namespaced numeric attributes. Each has a default and a hard min/max, and modifiers are named and combined in three fixed stages. Size is a single multiplier (`scale`); boxes per pose and eye heights are not attributes.

### Cited Findings

**Body and movement attributes** (all from [Attribute, minecraft.wiki](https://minecraft.wiki/w/Attribute)):

| id | Default | Min | Max | Unit / meaning |
|---|---|---|---|---|
| `scale` | 1 | 0.0625 | 16 | multiplies size and hitbox |
| `step_height` | 0.6 | 0 | 10 | blocks climbed without jumping; also the drop that sneaking refuses |
| `gravity` | 0.08 | -1 | 1 | blocks/tick² |
| `jump_strength` | 0.42 | 0 | 32 | initial vertical velocity, blocks/tick |
| `movement_speed` | 0.7 (player base 0.1) | 0 | 1024 | acceleration multiplier per tick; about 43 × value = blocks/s |
| `sneaking_speed` | 0.3 | 0 | 1 | players only; multiplier when sneaking or crawling |
| `movement_efficiency` | 0 | 0 | 1 | cancels terrain slowdown (1 = none left) |
| `water_movement_efficiency` | 0 | 0 | 1 | speed and drag in water |
| `flying_speed` | 0.4 | 0 | 1024 | listed for flying mobs, not players |
| `block_interaction_range` | 4.5 | 0 | 64 | players only, blocks |
| `entity_interaction_range` | 3 | 0 | 64 | players only, blocks |
| `safe_fall_distance` | 3 | -1024 | 1024 | blocks |
| `fall_damage_multiplier` | 1 | 0 | 100 | multiplier |
| `oxygen_bonus` | 0 | 0 | 1024 | air-loss chance = 1/(value+1) |
| `submerged_mining_speed` | 0.2 | 0 | 20 | players only |
| `knockback_resistance` | 0 | -2 | 1 | horizontal knockback |
| `explosion_knockback_resistance` | 0 | 0 | 1 | |
| `friction_modifier` | 1 | 0 | 2048 | ground friction (new in 26.2) |
| `air_drag_modifier` | 1 | 0 | 2048 | air drag (new in 26.2) |
| `bounciness` | 0 | 0 | 1 | restitution on landing (new in 26.2) |
| `camera_distance` | 4 | 0 | 32 | third person; multiplied by `scale` |

- Defaults vary per entity type: step height is 1.5 for the camel and 0 for the armor stand; safe fall is 6 for horses and camels — [Attribute](https://minecraft.wiki/w/Attribute)

**Modifiers**
- Three operations, applied in this order, each total becoming the base of the next — [Attribute](https://minecraft.wiki/w/Attribute):
  1. `add_value`: base + Σ amounts
  2. `add_multiplied_base`: × (1 + Σ amounts)
  3. `add_multiplied_total`: × Π (1 + amount)
- The final value is clamped to the attribute's min and max — [Attribute](https://minecraft.wiki/w/Attribute)
- Two `add_multiplied_total` modifiers of 2 and 4 on base 3 give 45 — [Attribute](https://minecraft.wiki/w/Attribute)
- Each modifier has a namespaced id. In 1.21 (24w21a) one `id` replaced the older `uuid` + `name` pair — [Attribute](https://minecraft.wiki/w/Attribute)
- The engine's own states are named modifiers too — [Attribute](https://minecraft.wiki/w/Attribute):
  - `minecraft:sprinting`: +0.3, `add_multiplied_total`
  - `minecraft:effect.speed`: +0.2 × level, `add_multiplied_total`
  - `minecraft:effect.slowness`: -0.15 × level, `add_multiplied_total`
  - `minecraft:powder_snow`: `add_value`
  - `minecraft:creative_mode_block_range`: +0.5, `add_value`
  - `minecraft:creative_mode_entity_range`: +2, `add_value`
- Item modifiers are applied when the item is equipped in its slot and removed when it is not — [Attribute](https://minecraft.wiki/w/Attribute)

**What each version added**
- 1.20.5: `scale`, `step_height`, both interaction ranges, `gravity`, `safe_fall_distance`, `fall_damage_multiplier`, `block_break_speed`. `horse.jump_strength` became `generic.jump_strength` and applies to all living entities — [Attribute](https://minecraft.wiki/w/Attribute), [Java 1.20.5](https://minecraft.wiki/w/Java_Edition_1.20.5)
- 1.20.5 also renamed the operations (`add` → `add_value`, `multiply_base` → `add_multiplied_base`, `multiply` → `add_multiplied_total`) and replaced the trick of effect levels above 127 with attributes — [Java 1.20.5](https://minecraft.wiki/w/Java_Edition_1.20.5)
- 1.21: `burning_time`, `explosion_knockback_resistance`, `mining_efficiency`, `movement_efficiency`, `oxygen_bonus`, `sneaking_speed`, `submerged_mining_speed`, `sweeping_damage_ratio`, `water_movement_efficiency` — [Attribute](https://minecraft.wiki/w/Attribute)
- 1.21.2 dropped the `generic.` / `player.` / `zombie.` prefixes — [Attribute](https://minecraft.wiki/w/Attribute)
- 1.21.4: a player with `sneaking_speed` ≥ 0.8 can no longer sprint while sneaking or crawling — [Attribute](https://minecraft.wiki/w/Attribute)
- 26.2: `bounciness`, `friction_modifier`, `air_drag_modifier`; the minimum of `knockback_resistance` became -2 — [Attribute](https://minecraft.wiki/w/Attribute)

**Poses and eyes**
- Player boxes (height × width): standing 1.8 × 0.6, sneaking 1.5 × 0.6, gliding/swimming 0.6 × 0.6, sleeping 0.2 × 0.2. Standing eye height 1.62 — [Hitbox](https://minecraft.wiki/w/Hitbox)
- Sneaking lowers the eyes by 0.35 block — [Sneak](https://minecraft.wiki/w/Sneak)
- A player is forced to sneak in a gap under 1.8 but not under 1.5 blocks high, and keeps the small box until there is room to stand — [Sneak](https://minecraft.wiki/w/Sneak)
- Eye height also decides submersion, suffocation inside a block, and whether entities see each other — [Hitbox](https://minecraft.wiki/w/Hitbox)

**Size bugs**
- At scale under 0.06, standing on almost-full blocks showed the suffocation overlay with no damage (fixed in 24w03a) — [MC-267417](https://mojira.dev/MC-267417)
- An enlarged entity in a vehicle has a box that goes into terrain; closed as a duplicate of MC-80877, still open — [MC-268237](https://mojira.dev/MC-268237)

**FOV**
- The Speed effect widens the FOV — [Speed](https://minecraft.wiki/w/Speed)
- Client mods named "Speed FOV Limiter" and "No Swiftness FOV" exist to limit or stop it (seen in search results only; pages not opened, so no link is given)

**Pehkui, the mod that covered size before 1.20.5**
- It splits size into linked types: `base`; `width` and `height`; `eye_height`, `hitbox_width`, `hitbox_height`, `model_width`, `model_height`; `third_person`; `motion`, `step_height`, `falling`, `view_bobbing`; `reach` → `block_reach`, `entity_reach`; plus independent `jump_height`, `flight`, `mining_speed` and others — [ScaleTypes.java](https://github.com/Virtuoel/Pehkui/blob/neoforge/1.21/src/main/java/virtuoel/pehkui/api/ScaleTypes.java)
- Child types inherit through modifiers (`eye_height` follows `height`, `step_height` follows `motion`). `jump_height` follows nothing by default — [ScaleTypes.java](https://github.com/Virtuoel/Pehkui/blob/neoforge/1.21/src/main/java/virtuoel/pehkui/api/ScaleTypes.java)
- Reported problems: hitbox differs between the player's own client and other clients ([#557](https://github.com/Virtuoel/Pehkui/issues/557), open); eye height acting as 1 until the player sneaks ([#461](https://github.com/Virtuoel/Pehkui/issues/461)); no way to have modifiers that are not saved, wanted for modifiers recomputed elsewhere ([#464](https://github.com/Virtuoel/Pehkui/issues/464), open)

### Inferences
- Before 1.20.5, data packs had no attribute for size, step height, gravity, reach or fall distance. Giants, dwarfs, low gravity and long reach therefore needed a mod or an effect trick.
- Hard-coded in Java: the set of poses, each pose's box, eye height per pose, and which pose applies when. No attribute covers them.
- `scale` is not documented as changing speed, jump, step or reach. A pack that scales a body has to set those itself.
- `add_multiplied_total` grows without a cap other than the attribute's max (1024 for speed). Sprint + Speed II is ×1.3 × 1.4 = 1.82.
- Units are awkward for authors: `movement_speed` 0.1 means about 4.3 blocks/s, and `jump_strength` is a velocity whose height depends on `gravity`.

### Gaps
- No changelog entry was found for attributes after 26.2. "No change in 26.3 to 26.4.1" is not confirmed.
- Exact eye heights for swimming, gliding and sleeping were not in the text read.
- Whether modifiers can be transient or saved, and the FOV formula, were not in the text read.
- No report was found of a player getting stuck by growing with `scale` in place.

## 2. Minecraft Bedrock: entity JSON components

### Takeaway
Bedrock uses typed components: presence of a component grants the ability, and named component groups are swapped by events. The player file can be overridden, but Microsoft tells add-on authors not to, and several player overrides are ignored or were buggy.

### Cited Findings

**Components** (fields and defaults from the [Microsoft component docs](https://github.com/MicrosoftDocs/minecraft-creator/tree/main/creator/Reference/Content/EntityReference/Examples/EntityComponents); overview in the [component list](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/entityreference/examples/componentlist)):

| Component | Fields (default) |
|---|---|
| `minecraft:collision_box` | `height` (1.8), `width` (0.6); blocks; negative is treated as 0; documented range ±100000000 |
| `minecraft:custom_hit_test` | `hitboxes[]`: `height`, `width`, `pivot` (melee and ranged hits, separate from collision) |
| `minecraft:physics` | `has_collision` (true), `has_gravity` (true), `push_towards_closest_space` (false: push out when stuck in a block) |
| `minecraft:scale` | `value` (1): documented as a **visual** size multiplier |
| `minecraft:movement` | `value` (number or `range_min`/`range_max`), `max` |
| `minecraft:movement.*` | one move control: `basic`, `amphibious`, `dolphin`, `fly`, `generic`, `glide`, `hover`, `jump`, `skip`, `sway` |
| `minecraft:jump.static` | `jump_power` (0.42, initial vertical velocity) |
| `minecraft:jump.dynamic` | `regular_skip_data`, `fast_skip_data`: `height`, `distance_scale`, `jump_delay` (ticks), `animation_duration`; needs `movement.skip` |
| `minecraft:horse.jump_strength` | `value` or range |
| `minecraft:variable_max_auto_step` | `base_value`, `controlled_value`, `jump_prevented_value` (all 0.5625 blocks) |
| `minecraft:flying_speed` | `value` (0.02 blocks/tick) |
| `minecraft:underwater_movement` | `value` (no default) |
| `minecraft:water_movement` | `drag_factor` (0.8) |
| `minecraft:friction_modifier` | `value` (1) |
| `minecraft:push_through` | `value` (0 blocks) |
| `minecraft:breathable` | `total_supply` (15 s), `suffocate_time` (-20), `inhale_time` (0 s), `breathes_air` (true), `breathes_water` (false), `breathes_lava` (true), `breathes_solids` (false), `breathe_blocks`, `non_breathe_blocks`, `can_dehydrate` (false) |
| `minecraft:can_climb`, `minecraft:can_fly`, `minecraft:block_climber` | marker components |
| `minecraft:navigation.*` | pathfinder flags such as `can_jump`, `can_swim`, `can_sink`, `can_breach`, `is_amphibious`, `avoid_water` |

- `friction_modifier` was corrected in format version 1.26.20 so that higher means more friction, on ground only, and works on players and other client-predicted entities. The old behaviour needs the opt-in `minecraft:uses_legacy_friction` — [friction_modifier](https://github.com/MicrosoftDocs/minecraft-creator/blob/main/creator/Reference/Content/EntityReference/Examples/EntityComponents/minecraftComponent_friction_modifier.md)

**Component groups and events**
- Component groups "are a way to add and remove a set of components from the entity at any time". Events add or remove them, and can pick one at random — [Creating New Entity Types](https://learn.microsoft.com/en-us/minecraft/creator/documents/introductiontoaddentity)

**The vanilla player file** — [player.json, 1.26.70.3](https://github.com/Mojang/bedrock-samples/blob/main/behavior_pack/entities/player.json)
- It uses the same format as creatures: `collision_box` 1.8 × 0.6, `movement` 0.1, `physics` with `push_towards_closest_space: true`, `can_climb`, `block_climber`, `breathable` (15 s, `inhale_time` 3.75), `exhaustion_values`.
- It has **no** component for eye height, jump, step height, reach, sneaking, swimming or sprinting.

**Limits of overriding it**
- Microsoft: "you should also NOT override `minecraft:player`". Two packs that override one entity resolve by pack order: one wins, the other may stop working — [Cooperative Add-Ons](https://learn.microsoft.com/en-us/minecraft/creator/documents/practices/guidelinesforbuildingcooperativeaddons)
- A custom player `collision_box` was reported as still using the default box in places: choppy movement near blocks, stops in mid-air, clipping, damage in one-block gaps. Confirmed over many versions from 1.20 to 1.21.60 previews; closed 2025-07 with no stated reason — [MCPE-173378](https://mojira.dev/MCPE-173378)
- `has_collision: false` has no effect on players: closed "Works As Intended" — [MCPE-124262](https://mojira.dev/MCPE-124262)
- A modified player.json was reported as ignored on Realms while other entities worked; closed "Incomplete" — [MCPE-171608](https://mojira.dev/MCPE-171608)
- Request for an eye-height component, because the first-person camera does not follow the collision box — [feedback post](https://feedback.minecraft.net/hc/en-us/community/posts/46323864344717-Add-eye-height-component-to-control-player-camera-position) (page refused access; known from the search result only)

**Server authority** — [server.properties](https://learn.microsoft.com/en-us/minecraft/creator/documents/bedrockserver/server-properties) (page dated 2025-06-25)
- `server-authoritative-movement-strict` (false): when true, tracks position more strictly, at the cost of feel under latency.
- `player-position-acceptance-threshold` (0.5): allowed gap between client and server positions; above 1.0 raises the chance of cheating.
- `server-authoritative-block-breaking-range-scalar` (1.5): squared, then multiplied by the default range.

### Inferences
- Bedrock's player and creatures share a format but not a movement implementation. The missing player fields and the "works as intended" answer suggest the player's movement is mostly native code.
- `scale` (visual) and `collision_box` are separate, so authors must keep them in step by hand.
- One whole-file override per entity is the main cause of pack conflicts. Several packs need a way to add to the player without replacing it.
- The friction change shows the cost of a field whose behaviour did not match its name: a format-version gate and a permanent legacy flag.

### Gaps
- Not verified: what wins when a base component and an active group both define the same component, or when two active groups do.
- No primary source found on how a server-side change of the player's box or speed is synchronised with client prediction.

## 3. Luanti (Minetest)

### Takeaway
Luanti separates body properties (`set_properties`) from movement multipliers (`set_physics_override`). A single overwritable table made mods fight; the community fixed it with named factors multiplied together, but only for mods that opt in.

### Cited Findings

**Body properties** — [lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md), player defaults from [player_sao.cpp, 5.18.1](https://github.com/luanti-org/luanti/blob/5.18.1/src/server/player_sao.cpp) and [constants.h](https://github.com/luanti-org/luanti/blob/5.18.1/src/constants.h)

| Property | Player default | Note |
|---|---|---|
| `collisionbox` | {-0.3, 0, -0.3, 0.3, 1.77, 0.3} | nodes from position; never rotates |
| `selectionbox` | copies the collision box if unset | may rotate |
| `eye_height` | 1.625 | nodes above the feet, players only |
| `stepheight` | 0.6 | object default is 0 |
| `zoom_fov` | 15 in creative, 0 in survival | degrees; 0 disables zoom |
| `hp_max` / `breath_max` | 20 / 10 | |

**`set_physics_override` fields** (all multipliers, default 1, unless noted) — [lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)
- `speed` (multiplies all speeds **and** accelerations), `speed_walk`, `speed_climb`, `speed_crouch`, `speed_fast`
- `jump`, `gravity`
- `liquid_fluidity` (values below 1 unsupported), `liquid_fluidity_smooth`, `liquid_sink`
- `acceleration_default`, `acceleration_air`, `acceleration_fast`
- Booleans: `sneak` (true), `sneak_glitch` (false), `new_move` (true). The last two exist to reproduce old movement quirks.
- `speed_climb`, `speed_crouch`, the liquid fields, `acceleration_default` and `acceleration_air` arrived in 5.8.0 (feature flag `physics_overrides_v2`).

**Global base values** — [settingtypes.txt](https://github.com/luanti-org/luanti/blob/master/builtin/settingtypes.txt)

| Setting | Default | Unit |
|---|---|---|
| `movement_speed_walk` / `_crouch` / `_fast` / `_climb` | 4.0 / 1.35 / 20.0 / 3.0 | nodes/s |
| `movement_speed_jump` | 6.5 | nodes/s, initial vertical speed |
| `movement_acceleration_default` / `_air` / `_fast` | 3.0 / 2.0 / 10.0 | nodes/s² as documented |
| `movement_gravity` | 9.81 | nodes/s² as documented |
| `movement_liquid_fluidity` / `_smooth` / `_sink` | 1.0 / 0.5 / 10.0 | |

- Advice in the docs: set the game's base through `movement_*`, and use the override only for per-player changes — [lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)

**The conflict and its fixes**
- `set_physics_override` sets raw values, so each call erases the previous one. Example: a potion mod and a boost block overwrite each other — [Player physics, Luanti docs](https://docs.luanti.org/for-creators/player-physics/)
- An engine-level fix ("Player physics modifiers", PR 7269) was opened in 2018 and closed unmerged in December 2019. The docs say it had strong community support — [PR 7269](https://github.com/luanti-org/luanti/pull/7269), [docs](https://docs.luanti.org/for-creators/player-physics/)
- `playerphysics`: `add_physics_factor(player, attribute, id, value)` and `remove_physics_factor(player, attribute, id)`. The result is the product of all factors; the same id replaces itself — [API.md](https://codeberg.org/Wuzzy/minetest_playerphysics/src/branch/master/API.md)
- It works only if **no** mod calls `set_physics_override` directly for numbers — [API.md](https://codeberg.org/Wuzzy/minetest_playerphysics/src/branch/master/API.md)
- `player_monoids` generalises it: each piece of state declares `combine`, `fold`, `identity` and `apply`. Speed, jump and gravity multiply; `fly` is a boolean OR — [README](https://github.com/minetest-mods/player_monoids), [standard_monoids.lua](https://github.com/minetest-mods/player_monoids/blob/master/standard_monoids.lua)
- Its own caveats — [README](https://github.com/minetest-mods/player_monoids):
  - Each state has only one combination rule. "Only the strongest boost counts" needs a nested group that feeds one value to the parent.
  - Combination order may be unpredictable, so rules should be commutative.
- It also has "branches": separate sets of modifiers, one active at a time, for minigames — [README](https://github.com/minetest-mods/player_monoids)
- Modders also ask for a readable default value, because restoring "normal" is guesswork today — [#14764](https://github.com/luanti-org/luanti/issues/14764), open

**Trust in the client** — [player_sao.cpp, 5.18.1](https://github.com/luanti-org/luanti/blob/5.18.1/src/server/player_sao.cpp)
- The client simulates movement; the server only checks speed. A code note says the server should really run the same physics.
- The check uses base speed × override, and tolerates twice the jump speed because bouncy blocks are not modelled.
- Downward movement is not checked. The check is skipped in singleplayer and while attached.
- On failure the server resets the player to the last good position. `anticheat_movement_tolerance` is 1.0 — [settingtypes.txt](https://github.com/luanti-org/luanti/blob/master/builtin/settingtypes.txt)

**Size problems**
- Block placement assumed a two-block-tall player: a small player could not build above themselves, a three-block player could build into their own head — [#17483](https://github.com/luanti-org/luanti/issues/17483), 5.17.0, closed
- Shrinking the box on crouch to pass under a slab still collided, through the sneak edge guard — [#10706](https://github.com/luanti-org/luanti/issues/10706), closed
- Small boxes or a wide FOV let the camera see through walls (near plane) — [#17103](https://github.com/luanti-org/luanti/issues/17103), open (title only)
- The engine does not detect or resolve a player ending up inside a solid block — [#16279](https://github.com/luanti-org/luanti/issues/16279), open

### Inferences
- An opt-in fix never fully works: one mod that writes the raw value breaks all the others. The engine must offer only the named-modifier path.
- The anti-cheat depends on the same body data as movement. If the server knows the final body values, it can derive its limits instead of using tolerances.

### Gaps
- The documented units for acceleration and gravity were not checked against the real client movement code.

## 4. Vintage Story

### Takeaway
Vintage Story mixes flat body fields on the entity type with typed "behaviors" that carry their own parameters. Runtime changes go through stats keyed by category and source code, summed by default.

### Cited Findings

**Entity type fields** — [EntityType.cs](https://github.com/anegostudios/vsessentialsmod/blob/master/Loading/EntityType.cs)

| Field | Default | Meaning |
|---|---|---|
| `Habitat` | `Land` | also decides whether gravity applies |
| `CollisionBoxSize` | 0.5, 0.5 | x = width and length, y = height |
| `DeadCollisionBoxSize` | 0.5, 0.25 | box once dead |
| `SelectionBoxSize`, `DeadSelectionBoxSize` | same as the collision boxes | targeting box |
| `EyeHeight` | 0.1 | |
| `SwimmingEyeHeight` | = `EyeHeight` | |
| `Weight` | 25 | kg |
| `CanClimb`, `CanClimbAnywhere` | false | |
| `ClimbTouchDistance` | 0.5 | |
| `FallDamageMultiplier` | 1 | |
| `KnockbackResistance` | 0 | |
| client `Size`, `SizeGrowthFactor` | 1, 0 | model size, growth with age |

**Physics behavior `controlledphysics`** — [BehaviorControlledPhysics.cs](https://github.com/anegostudios/vsessentialsmod/blob/master/Entity/Behavior/BehaviorControlledPhysics.cs)
- `stepHeight` (0.6), `stepUpSpeed` (0.07), `climbUpSpeed` (0.07), `climbDownSpeed` (0.035), `climbAnywhereStepThreshold` (0.375), `maxWalkableSlopeGrade` (1 = 45°, from [PhysicsBehaviorBase.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Entity/PhysicsBehaviorBase.cs))
- Players use a subclass, `playerphysics`, run client-side at 60 updates per second — [BehaviorPlayerPhysics.cs](https://github.com/anegostudios/vsessentialsmod/blob/master/Entity/Behavior/BehaviorPlayerPhysics.cs)
- Behaviors are listed separately for client and server. `BehaviorConfigs` gives shared values merged into both sides — [EntityType.cs](https://github.com/anegostudios/vsessentialsmod/blob/master/Loading/EntityType.cs)

**Global constants** — [GlobalConstants.cs](https://github.com/anegostudios/vsapi/blob/master/Config/GlobalConstants.cs)
- `BaseMoveSpeed` 1.5, `BaseJumpForce` 8.2, `SneakSpeedMultiplier` 0.35, `SprintSpeedMultiplier` 2.0, `GravityPerSecond` 0.37, `AirDragAlways` 0.983, `AirDragFlying` 0.8, `WaterDrag` 0.92, `DefaultPickingRange` 4.5

**Stats** — [EntityStats.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Entity/EntityStats.cs)
- `Set(category, code, value, persistent = false)`, `Remove(category, code)`, `Remove(code)` (removes one source from every stat), `GetBlended(category)`
- Every stat starts with an entry `base` = 1. An unknown stat reads as 1.
- Blend types: `FlatSum`, `FlatMultiply`, `WeightedSum` (default), `WeightedOverlay`
- Non-persistent entries are sent to the client but not saved.
- Player stats include `walkspeed`, `hungerrate`, `miningSpeedMul`, `armorWalkSpeedAffectedness` — [EntityPlayer.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Entity/EntityPlayer.cs)
- `walkspeed` is clamped to 0..999, then multiplied with sneak, sprint, liquid (÷ 2.5) and block factors — [EntityPlayer.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Entity/EntityPlayer.cs), [EntityAgent.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Entity/EntityAgent.cs)
- `jumpHeightMul` is a **height** factor: the engine takes its square root to get the velocity, after flooring it at 1 — [PModuleOnGround.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Entity/Physics/Normal/PModuleOnGround.cs)

**Poses** — [EntityPlayer.cs](https://github.com/anegostudios/vsapi/blob/master/Common/Entity/EntityPlayer.cs)
- Factors on eye height and box height are written in code: sneaking 0.8 and 0.8, sitting on the floor 0.5 and 0.55, dead 0.25 and 0.25.
- Eyes and box move smoothly to the new pose. A player who cannot stand up stays in the sneaking size.

### Inferences
- With the default blend, +10% and +20% give 1.3, not 1.32. Summing keeps stacking linear.
- Flooring `jumpHeightMul` at 1 means a mod cannot lower the jump through that stat.
- `FlatMultiply` appears to apply the first entry twice. It is invisible only because `base` is 1.
- Documented and real defaults drift apart: `climbAnywhereStepThreshold` is documented 0.355 and coded 0.375; box size is 0.5 in the loader and 0.2 in the runtime class. Generating docs from the code's default would avoid this.
- Smoothing the collision box over time makes collision depend on frame time, which is a poor fit for deterministic prediction.

### Gaps
- The game's own JSON for the player and creatures is not in these repositories, so shipped values were not read.
- The wiki still uses the older name `hitboxSize`; its behavior page is marked outdated ([Entity Json Properties](https://wiki.vintagestory.at/index.php/Modding:Entity_Json_Properties)).
- No modder complaints about stats were searched in depth.

## 5. Hytale

### Takeaway
Hytale is officially documented and splits a body over three assets: the model (box, eyes, offsets), the movement config (64 numeric player fields), and typed motion controllers for NPCs. Players and NPCs do **not** share a movement format.

### Cited Findings

**Model asset**, `Server/Models/*.json` — [Models](https://docs.hytale.com/assets/models/)
- `HitBox` {`Min`, `Max`} (vectors), `EyeHeight` (0.0), `CrouchOffset`, `SittingOffset`, `SleepingOffset` (0.0 each)
- `MinScale` 0.95, `MaxScale` 1.05: presumably random size per individual (not explained on the page)
- `PhysicsValues`: `Mass` (1.0), `DragCoefficient` (0.5), `InvertedGravity` (false)
- `DetailBoxes`: named lists of extra boxes; `Camera` settings

**MovementConfig**, `Server/Entity/MovementConfig/*.json` — [MovementConfig](https://docs.hytale.com/assets/entity/movementconfig/)

| Group | Fields |
|---|---|
| Speed | `BaseSpeed`, `Acceleration`, `MinSpeedMultiplier`, `MaxSpeedMultiplier`, `VelocityResistance` |
| Per gait and direction | `Forward`/`Backward`/`Strafe` × `Walk`/`Run`/`Crouch` + `SpeedMultiplier`; `ForwardSprintSpeedMultiplier` |
| Jump | `JumpForce`, `SwimJumpForce`, `JumpBufferDuration`, `JumpBufferMaxYVelocity`, `VariableJumpFallForce`, `FallJumpForce` |
| Air | `AirDragMin/Max(+Speed)`, `AirFrictionMin/Max(+Speed)`, `AirSpeedMultiplier`, `AirControlMin/MaxSpeed`, `AirControlMin/MaxMultiplier` |
| Climb | `ClimbSpeed`, `ClimbSpeedLateral`, `ClimbUpSprintSpeed`, `ClimbDownSprintSpeed` |
| Fly | `Fly` (`Disabled` / `Allowed` / `Forced`), `HorizontalFlySpeed`, `VerticalFlySpeed` |
| Slide and roll | `MinSlideEntrySpeed`, `SlideExitSpeed`, `RollTimeToComplete`, `MinFallSpeedToEngageRoll`, and others |
| Terrain | `MaxSlopeAngleDegrees`, `MaxWallAngleDegrees`, `AutoJumpObstacle*`, `CollisionExpulsionForce` |

- No gravity, step height or reach field appears on that page.
- `Fly` unset means the capability comes from the game mode — [MovementConfig](https://docs.hytale.com/assets/entity/movementconfig/)
- A game mode's `MovementConfigId` applies a config on entry; leaving restores the player's default — [GameMode](https://docs.hytale.com/assets/entity/gamemode/)
- Every asset has `Parent`. A child field replaces the parent's; nested structures merge field by field; some fields may merge differently — [MovementConfig](https://docs.hytale.com/assets/entity/movementconfig/)
- Entity effects carry `HorizontalSpeedMultiplier`, `KnockbackMultiplier`, and `MovementEffects` with `SpeedMultiplier`, `DisableAll`, `DisableSprint`, `DisableJump`, `DisableCrouch` and per-direction switches — [Effects](https://docs.hytale.com/assets/entity/effects/)

**NPC motion controllers** (`MotionControllerList`, marked work in progress) — [NPC doc](https://hytalemodding.dev/en/docs/official-documentation/npc-doc), read through the summarising tool

| Type | Main fields (default, constraint) |
|---|---|
| `Walk` | `MaxWalkSpeed` (3, >0), `Acceleration` (3), `Gravity` (10), `MaxFallSpeed` (8), `MaxSinkSpeedFluid` (4), `MaxClimbHeight` (1.3), `JumpHeight` (0.5, above climb height), `JumpForce` (1.5), `MaxDropHeight` (3), `MaxRotationSpeed` (360°/s) |
| `Fly` | `MaxHorizontalSpeed` (8), `MaxClimbSpeed` (6), `MaxSinkSpeed` (10), `Acceleration` / `Deceleration` (4), `Gravity` (40), `MaxTurnSpeed` (180), `MinHeightOverGround` (1), `MaxHeightOverGround` (20) |
| `Dive` | `MaxSwimSpeed` (3), `MaxDiveSpeed` (8), `MaxSinkSpeed` (4), `SwimDepth` (0.4; -1 = box bottom, 0 = eyes, +1 = box top), `MinWaterDepth` (1) |

- Constraints between fields are declared, such as `MinWalkSpeed` ≤ `MaxWalkSpeed`. Role fields include `Inertia` (1.0), `KnockbackScale` (1.0), `BreathesInAir` (true), `BreathesInWater` (false), at least one of which must be true — [NPC doc](https://hytalemodding.dev/en/docs/official-documentation/npc-doc)
- NPC templates are `"Type": "Abstract"` with `Parameters` (value + description), read by `{ "Compute": "Name" }`. A `"Type": "Variant"` names its `Reference` and changes parameters under `Modify` — [Templates](https://hytalemodding.dev/en/docs/official-documentation/npc/2-getting-started-with-templates)

### Inferences
- Abstract templates with declared parameters are safer than free inheritance: the parent states what a child may change.
- `SwimDepth` relative to the body, not in blocks, keeps working when the body changes size.
- "Defaults to 0.0" throughout MovementConfig is the schema's fallback. A config without a `Parent` would probably not move at all, so the useful defaults live in a parent asset.
- The schema accepts `Infinity` and `NaN` strings for numbers. A validated format should refuse them.

### Gaps
- Shipped MovementConfig values were not found in any source. Numbers seen in circulation are unverified.
- How several effects' speed multipliers combine is not stated.
- Hosting of the "official" NPC pages is by the community site hytalemodding.dev.

## 6. Terasology and Roblox

### Takeaway
Terasology puts one component on every character, with movement modes in code and a base/add/multiply/post-add event for changes. Roblox shows a clear author-facing choice (jump **height** in distance) and the danger of a client-writable speed.

### Cited Findings

**Terasology**
- `CharacterMovementComponent` serves all characters: `height` 1.6, `radius` 0.3 (capsule), `speedMultiplier` 1, `runFactor` 1.5, `jumpSpeed` 10, `stepHeight` 0.35, `slopeFactor` 0.6 (cosine of the steepest slope), `baseNumberOfJumpsMax` 1, `mode` WALKING — [source](https://github.com/MovingBlocks/Terasology/blob/develop/engine/src/main/java/org/terasology/engine/logic/characters/CharacterMovementComponent.java)
- The player prefab only overrides `height` 1.8, `radius` 0.3, `jumpSpeed` 12 and footstep distance — [player.prefab](https://github.com/MovingBlocks/Terasology/blob/develop/engine/src/main/resources/org/terasology/engine/assets/prefabs/player/player.prefab)
- `MovementMode` is a code enum of WALKING, CROUCHING, PRONING, CLIMBING, SWIMMING, DIVING, GHOSTING, FLYING and NONE. Each sets gravity scale, inertia, collision, grounding and max speed (walking 3, crouching 1.5, swimming 2, flying 3) — [MovementMode.java](https://github.com/MovingBlocks/Terasology/blob/develop/engine/src/main/java/org/terasology/engine/logic/characters/MovementMode.java)
- Changes are gathered by event: result = (base + Σ modifiers) × Π multipliers + Σ post-modifiers, floored at 0 — [AbstractValueModifiableEvent.java](https://github.com/MovingBlocks/Terasology/blob/develop/engine/src/main/java/org/terasology/engine/entitySystem/event/AbstractValueModifiableEvent.java)

**Roblox** — [Humanoid.yaml](https://github.com/Roblox/creator-docs/blob/main/content/en-us/reference/engine/classes/Humanoid.yaml)
- `WalkSpeed` 16 studs/s; `JumpHeight` 7.2 studs **or** `JumpPower` 50 (0..1000), chosen by `UseJumpPower` (default true); `MaxSlopeAngle` 89° (0..89); `HipHeight` in studs
- To forbid jumping, the docs prefer disabling the Jumping **state** over setting the height to 0.
- `WalkSpeed` is replicated from the client and can be modified locally, so the docs warn against relying on it.
- Size comes from six scale values (`BodyHeightScale`, `BodyWidthScale`, `BodyDepthScale`, `HeadScale`, `BodyProportionScale`, `BodyTypeScale`), applied when `AutomaticScalingEnabled` is true.

### Inferences
- Terasology's event has no source ids: values are recomputed each time they are needed, so nothing can be left behind, but nobody can list who changed what.

### Gaps
- Neither community's complaints were researched.

## 7. Common patterns

### Takeaway
No game studied has one complete body definition shared by players and creatures. The most robust parts are: typed components for abilities, a small list of numeric attributes with hard bounds, named modifiers with fixed stages, and poses with their own box and eyes.

### Cited Findings

| Question | Java | Bedrock | Luanti | Vintage Story | Hytale | Terasology |
|---|---|---|---|---|---|---|
| Shape | flat attributes | typed components | flat properties + multipliers | flat fields + behaviors | three assets | one component |
| Same format for player and creatures | yes, some player-only ids | yes, player limited | properties yes, physics players only | mostly, separate physics behavior | no | yes |
| Eye height as data | no | no | yes | yes, plus swimming | yes | not in this component |
| Pose boxes as data | no | no | by script | dead only; others in code | offsets only | no |
| Bounds in the format | yes, min/max | loose | few | few | declared constraints | no |
| Modifier source id | namespaced id | none (groups) | none in the engine, id in mods | code per stat | not stated | none |
| Combination | add, then summed %, then product | replace | overwrite; product in mods | sum | not stated | add, product, post-add |
| Inheritance | not found | not found | no | variants | `Parent`, abstract templates | prefab over code defaults |

Sources: sections 1 to 6. Cells marked "not found" or "not stated" mean the pages read did not say.

### Inferences (design guidance for a RON body)
1. **One body format for players and creatures**, made of optional typed parts (`shape`, `eyes`, `walk`, `jump`, `swim`, `fly`, `climb`, `breath`, `reach`, `fall`). A missing part means the ability is absent, as in Bedrock, rather than a zero.
2. **Author in readable units**: blocks, blocks/s, blocks/s², jump **height** in blocks. The engine converts to its own units. Java's 0.1 and 0.42 are the counter-example.
3. **Poses as data**: each pose has a box, an eye height and a speed factor. No game studied offers this fully, and it is what modders hit first (Java, Bedrock).
4. **Named modifiers only**: attribute, namespaced source id, operation, value, and saved or temporary. Same id replaces itself. No "set raw value" call, which is the Luanti lesson.
5. **Fixed stages**: add, then summed percentages, then product, then clamp. Prefer summed percentages for ordinary bonuses and keep the product for states such as sprinting.
6. **Two bounds**: a hard engine limit per attribute, and an optional tighter limit per body.
7. **Abilities as switches, not zeros**: combine with "any source denies" or "any source grants", as `player_monoids` does for flying and Roblox advises for jumping.
8. **Inheritance by `parent` with field-by-field merge**, and later abstract bodies with declared parameters.
9. **Additive packs**: a pack must be able to modify the default player body without replacing the file.
10. **Reject NaN and Infinity, and check fields against each other** (eyes inside the box, crouch box no taller than standing, step height below box height).

### Gaps
- The table compares documentation and source, not tested behaviour.

## 8. Pitfalls reported

### Takeaway
Most reported defects come from one value being known in one place and assumed elsewhere: box, eyes, reach or speed.

### Cited Findings

| Pitfall | Evidence |
|---|---|
| Size change leaves the body inside blocks | Luanti does not resolve a player inside a solid block ([#16279](https://github.com/luanti-org/luanti/issues/16279)); Bedrock has `push_towards_closest_space`, on for the player ([player.json](https://github.com/Mojang/bedrock-samples/blob/main/behavior_pack/entities/player.json)); Java refuses to stand up without room ([Sneak](https://minecraft.wiki/w/Sneak)) |
| Code assumes the default size | Bedrock player box ([MCPE-173378](https://mojira.dev/MCPE-173378)); Luanti placement ([#17483](https://github.com/luanti-org/luanti/issues/17483)) |
| Client and server disagree on size | Pehkui ([#557](https://github.com/Virtuoel/Pehkui/issues/557)) |
| Eyes do not follow the body | Pehkui ([#461](https://github.com/Virtuoel/Pehkui/issues/461)); Bedrock camera request (section 2) |
| Extreme scales break block checks | Java overlay ([MC-267417](https://mojira.dev/MC-267417)) |
| Mounted bodies | Java box not adjusted in a vehicle ([MC-268237](https://mojira.dev/MC-268237)) |
| Mods overwrite each other | Luanti ([docs](https://docs.luanti.org/for-creators/player-physics/)); Bedrock player file ([guidelines](https://learn.microsoft.com/en-us/minecraft/creator/documents/practices/guidelinesforbuildingcooperativeaddons)) |
| Multiplicative stacking | Java's product stage: 3 → 45 with two modifiers ([Attribute](https://minecraft.wiki/w/Attribute)) |
| A state loses its meaning at high values | Java stopped sprinting while sneaking once `sneaking_speed` ≥ 0.8 ([Attribute](https://minecraft.wiki/w/Attribute)) |
| FOV follows speed | Java Speed effect ([Speed](https://minecraft.wiki/w/Speed)) |
| Client trusted for speed | Luanti's tolerance-based check ([player_sao.cpp](https://github.com/luanti-org/luanti/blob/5.18.1/src/server/player_sao.cpp)); Roblox `WalkSpeed` ([Humanoid](https://github.com/Roblox/creator-docs/blob/main/content/en-us/reference/engine/classes/Humanoid.yaml)) |

### Inferences
- **Growing**: test the new box first. If it does not fit, keep the old size, or queue the change until there is room. Pushing out is a last resort.
- **Step height against jump**: a step height at or above the jump height makes jumping pointless and lets a body walk over one-block walls. Warn at load when a body does this. No source discusses it directly.
- **FOV**: tie it to the sprint state or a separate client setting, not to the final speed value.
- **Prediction**: the final body values must be known to both sides for the same tick, including the pose and active modifiers.
- **Reach**: measure from the body's real eye position on the server, or a tall or crouched body gets wrong results.

### Gaps
- No reliable report was found of runaway speed stacking on a real server; the risk is inferred from the formulas.
- No report was found comparing step height with jump height.
- FOV complaints were seen only through mod listings and bug titles in search results.
