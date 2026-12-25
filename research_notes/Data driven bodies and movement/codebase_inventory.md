# Codebase inventory: how the player's body is defined and consumed

Read on 2026-12-22 in the worktree `bodies` (branch `content/bodies`, HEAD `92808d2a`). Nothing was compiled or run. Paths are relative to the worktree root. Abbreviations: `sim/` = `crates/game_sim/src/`, `phys/` = `crates/game_sim/src/physics/`, `client/` = `crates/game_client/src/`, `server/` = `crates/game_server/src/`, `content/src/` = `crates/game_content/src/`, `voxel/` = `crates/game_voxel/src/`. `U` = `SUB_BLOCK_UNITS` = 4096. A statement under "Cited Findings" was read at the cited line; anything deduced is under "Inferences".

## Which constants describe the body, and who reads each one?

### Takeaway

32 constants describe the body: 25 in `phys/player.rs`, 4 in `phys/swim.rs` and `phys/surface.rs`, 3 in `sim/edit.rs`. Five client `const`s, one server `const`, one bot `const` and a server test's `const` assertion are built from them at compile time, and the bounds of the sweep, the jump search and the fly speeds are written for these exact values.

### Cited Findings

**Box, ground, air, jump** (all `pub const` in `phys/player.rs` unless said)

| Constant | Value | Unit and derivation | Line | Read outside its file (non-test) | In a `const` context |
|---|---|---|---|---|---|
| `PLAYER_HALF_WIDTH` | 1229 | sub-units; 0.6 block wide = 2457.6 | 43 | `server/edit.rs:286-292` (`editor_box`) | `player_aabb` is a `const fn` (235) |
| `PLAYER_HEIGHT` | 7373 | 1.8 block = 7372.8 | 45 | `phys/motion.rs:39`, `server/edit.rs:286-292` | yes: `server/edit/tests.rs:381` `const { assert!(EYE_HEIGHT > 0 && EYE_HEIGHT < PLAYER_HEIGHT) }` |
| `GROUND_MOMENTUM` | 43,780 | Q16 per tick, `(0.6 x 0.91)^(2/3)` | 48 | `phys/surface.rs:160,191`, `client/character/animation.rs:26-27` | yes: `WALK_SPEED`, `RUN_SPEED` |
| `AIR_MOMENTUM` | 61,542 | Q16, `0.91^(2/3)` | 50 | none | no |
| `VERTICAL_DRAG` | 64,659 | Q16, `0.98^(2/3)` | 52 | `phys/surface.rs:262-268`, `phys/motion.rs:228` | no |
| `WALK_ACCEL` | 196 | units/tick² (top about 588 u/tick, 4.31 m/s) | 55 | `client/character/animation.rs:26` | yes: `WALK_SPEED` |
| `SPRINT_ACCEL` | 254 | top about 763 u/tick, 5.59 m/s | 57 | `client/character/animation.rs:27` | yes: `RUN_SPEED` |
| `SNEAK_ACCEL` | 59 | 0.3 x walk | 59 | none | no |
| `AIR_ACCEL` | 36 | `0.02 x (20/30)²` | 62 | none | no |
| `GRAVITY` | 126 | units/tick², from h = 1.25 block, t = 0.30 s | 65 | `phys/surface.rs:262` | yes: `MIN_REBOUND` |
| `JUMP_VELOCITY` | 1138 | units/tick, same derivation (real apex about 1.29 block) | 68 | `phys/surface.rs:216-224` | no |
| `TERMINAL_FALL_SPEED` | 2 U = 8192 | units/tick, 60 m/s | 71 | none | no |
| `MIN_REBOUND` | 2 x `GRAVITY` = 252 | units/tick, **derived** | 75 | `phys/surface.rs:246-258` | is itself derived |
| `VELOCITY_EPSILON` | 8 | `pub(crate)`, Minecraft's 0.003 | 78 | `phys` only | no |
| `COYOTE_TICKS` | 3 | `u8` ticks, 100 ms | 80 | none | no |
| `JUMP_BUFFER_TICKS` | 4 | `u8` ticks, 133 ms | 82 | `phys/swim.rs:231` | no |
| `STEP_HEIGHT` | 9 U / 16 = 2304 | sub-units | 86 | none (but see the camera's `step_smoothing_max` below) | no |
| `DRAGGED_SPEED` | 763 | private; hand-copied sprint top speed | 665 (used 617) | none | no |
| after-bounce coyote | literal `1` | ticks | 534 | none | no |

`INV_SQRT_2` (`player.rs:88`) is mathematics, not body.

**Flight** (`phys/player.rs`)

| Constant | Value | Line | Read outside |
|---|---|---|---|
| `FLY_MOMENTUM` | 52,429 (Q16, 0.8) | 93 | `client/debug/overlay.rs:12,425` |
| `FLY_ACCEL` | 298 (10.9 m/s) | 97 | `client/debug/overlay.rs:425` |
| `FLY_SPRINT_ACCEL` | 596 (21.8 m/s) | 101 | none |
| `FLY_VERTICAL_ACCEL` | 205 (7.5 m/s) | 104 | tests: `crates/game_server/tests/connection/movement.rs:249` |
| `FLY_SPEED_MIN`, `FLY_SPEED_MAX` | -4, 6 (`i8`) | 107, 111 | `client/player/control.rs:173-196`; `server/config/settings.rs:825-834` (range attribute of `max_fly_speed`); `server/roles/role.rs:7,45,60,210`; `server/commands.rs:42,150,198` |
| `FLY_SPEED_FACTORS` | `[i32; 11]`, `2^(level/2)` in Q16 | 123 | through `fly_speed_factor` (149): `client/debug/overlay.rs:12`; through `fly_speed_level` (143): `client/debug/status.rs:224`, `client/player/control.rs` |

The table's length is asserted at compile time against the two levels (`phys/player.rs:137`).

**Swimming, surfaces, reach**

| Constant | Value | Where | Read by |
|---|---|---|---|
| `WADE_DEPTH` | 2 U / 5 = 1638 | `phys/swim.rs:22` | `swim.rs:201`; `client/character/animation.rs:184` (swim or tread clip) |
| `LEDGE_REACH` | 3 U / 5 = 2457 | `phys/swim.rs:25` | `ledge_above`, `phys/player.rs:552` |
| `LEDGE_KICK` | 819 units/tick (6 blocks/s) | `phys/swim.rs:28` | `phys/player.rs:544` |
| `FLOOR_DEPTH` | U / 2 | `phys/surface.rs:31` (private) | `floor_below`, `surface_at` |
| `EYE_HEIGHT` | 6636 (1.62 block) | `sim/edit.rs:25` | `server/edit.rs:214-220`; `client/player/camera.rs:34` (**const**) |
| `EDIT_REACH` | 5 U = 20,480 | `sim/edit.rs:29` | `server/edit.rs:328`; `client/player/aim.rs:19` (**const**) |
| `EDIT_COOLDOWN_TICKS` | 6 (`u32`, 200 ms) | `sim/edit.rs:32` | `sim/edit.rs:45`; `server/edit.rs:73` (**const** `EDIT_REFILL_TICKS`, the default of a `server.ron` setting, `server/config/settings.rs:599`); `crates/game_bots/src/behaviour.rs:93`; `crates/game_bots/src/config.rs:27` (**const** `EDIT_INTERVAL_TICKS_RANGE`) |
| `REACH_SLACK` | U | `server/edit.rs:110` | `server/edit.rs:328` |

Swimming speeds are not body constants: they are per fluid, in `FluidMotion` (`phys/swim.rs:186`). Climbing speeds are per block, in `Climb` (`voxel/surface.rs:89`), converted by `per_tick` (`phys/surface.rs:94-99`).

**Derived `const`s in the client**
- `WALK_SPEED`, `RUN_SPEED` and `RUN_MIN_SPEED = (WALK_SPEED + RUN_SPEED) / 2` (`client/character/animation.rs:26,27,29`), read for clip playback (129-130) and the walk/run threshold (215). They use `const fn top_speed(accel, momentum)` (`client/units.rs:31`).
- `EYE_HEIGHT: f32` (`client/player/camera.rs:34`), read at `camera.rs:309` (pivot), `client/player/aim.rs:60`, `client/character/light.rs:77` (every character's light sample), `client/shading/held_light.rs:117`.
- `REACH: f32` (`client/player/aim.rs:19`), read in `within_reach` (198-200) and `aim` (111-119).

**Client values that are settings already** (`client.ron`)
- `AnimationSettings` (`client/character/animation.rs:35-69`): `idle_max_speed` 0.5, `fall_min_speed` 3.0, `playback_min` 0.5, `playback_max` 1.5, `face_min_speed` 0.5, `turn_rate` 12, `fade_ms` 200, `jump_fade_ms` 80.
- `OrbitCameraSettings` (`client/player/camera.rs:44-92`), including `step_smoothing_max` 0.5625.
- Camera limits stay `const`: `PITCH_MIN` -80°, `PITCH_MAX` 60°, `FIRST_PERSON_PITCH` 89° (`camera.rs:36-39`).

**Bounds argued from the fixed values**
- Sweep: `TERMINAL_FALL_SPEED` "Bounds the swept volume of move_aabb and keeps every product far from overflow" (`phys/player.rs:69-70`); `move_aabb` says "callers bound `delta`" (`phys/collision.rs:55`).
- Flight: at most about 23,840 units/tick (5.8 blocks) sideways and 8,200 (2 blocks) up (`phys/player.rs:118-122`; same figures in `docs/adr/0026-*.md:99`), checked by the proptest `flight_speed_is_bounded` (`phys/player/tests.rs:643-684`).
- `mul_q16`: saturation is "unreachable with the bounded velocities, drag factors ≤ 1.0 and fly speed factors ≤ 8.0 used here" (`phys/player.rs:711-714`).
- `GroundMotion::accel`: largest product below 2^90 in `u128` (`phys/surface.rs:174-193`).
- `jump_velocity` bisects up to `2 * JUMP_VELOCITY` (`phys/surface.rs:216-224`); `apex` loops until the velocity is no longer positive (268).
- `per_tick` takes a `u16` in thousandths of a block per second: at most 65.5 blocks/s, 8,946 units (`phys/surface.rs:94-99`).
- `MAX_DRAG_SPEED` is 60,000, documented as "60 blocks per second, the simulation's own bound" (`voxel/motion.rs`), which equals `TERMINAL_FALL_SPEED`.

### Inferences

- **Authored outcomes do not all give today's integers back.** By arithmetic on the values above: half-width 600, height 1800, eyes 1620, wade 400, reach 5000 (thousandths of a block), terminal speed 60 and ledge kick 6 blocks/s round to today's values. These do not:
  - `STEP_HEIGHT`: 0.5625 block is between 562 (2302) and 563 (2306) thousandths; it needs sixteenths or a finer unit.
  - `LEDGE_REACH`: 600 thousandths rounds to 2458, today's constant truncates to 2457.
  - `JUMP_VELOCITY`: 8.33 blocks/s gives 1137; 8.335 gives 1138.
  - `WALK_ACCEL`: a top speed of 4.31 blocks/s gives an acceleration of about 195.2, not 196.
  So an omitted field must mean the engine's integer itself, never a rounded authored default passed through the conversion. `GroundMotion::accel` already does this on ordinary ground (`phys/surface.rs:176`).
- `DRAGGED_SPEED`, `MIN_REBOUND`, the bisection ceiling, `WALK_SPEED`/`RUN_SPEED`/`RUN_MIN_SPEED` the server's `EDIT_REFILL_TICKS` and the bots' `EDIT_INTERVAL_TICKS_RANGE` must become values derived from a body, or stay engine constants on purpose.
- `apex` would not terminate for a body with zero gravity and a drag close to 1: gravity needs a lower bound, or the loop a cap.
- A body's terminal fall speed above 8192 would also make `Drag::NONE` (60 blocks/s) a real limit instead of none.
- `step_smoothing_max` (0.5625) equals `STEP_HEIGHT` by value only; a body with a higher step would exceed the camera's smoothing.
- Tick counts authored in milliseconds must fit the `u8` counters of `MoveState`: at most 255 ticks, 8.5 s.

### Gaps

- No measurement of `move_aabb`'s cost against box width was found; the safe ceiling for a wide body is unknown.
- Whether any player relies on the exact walk/run clip threshold was not looked into.

## Who assumes the player's box?

### Takeaway

`player_aabb(feet)` is the single box function, called by the simulation, the server's edits, placement and rescue, and the client's prediction and debug view. The pure layers under it (`move_aabb`, `step_up`, `fluid_contact`, `try_edit`, `overlaps_solid`) already take an `Aabb`. Spawn search, the character model and light sampling assume the size without reading it.

### Cited Findings

- **Definition**: `player_aabb(feet)` = `Aabb::from_feet(feet, PLAYER_HALF_WIDTH, PLAYER_HEIGHT)` (`phys/player.rs:235`); `Aabb::from_feet` is generic (`voxel/spatial/fixed.rs:66`).
- **Movement**: `step_player` builds it at `phys/player.rs:313,364`. `move_aabb` (`phys/collision.rs:56`), `step_up` (181, step height a parameter), `overlaps_solid` (295), `block_collides` (312) and `fluid_contact` (`phys/swim.rs:45`) take a box. `step_player_with` already takes `step_height` (`phys/player.rs:292-298`).
- **Middle column only**: `surface_at`, `climbs_at` and `motion_at` sample under the body's centre; `motion_at` reads the column up to `feet.y + PLAYER_HEIGHT - 1` (`phys/motion.rs:29-39`). A fluid's current is read at the middle column (`phys/swim.rs:99-111`).
- **Placement overlap**: `try_edit*` takes `players: &[Aabb]` and `actor: Option<&Aabb>` (`sim/edit.rs:114-165`). The server fills it with `player_aabb` of every player (`server/edit/systems.rs:143,196`) and `editor_box` (`server/edit.rs:286-292`); the client in `predict_edit` (`client/player/control.rs:554,559`).
- **Reach**: checked by the server from its own eye, `within_reach(eye(feet), targeted, EDIT_REACH + REACH_SLACK)` (`server/edit.rs:200,214-220,328`). `Editor` holds `feet`, `player`, `may_build`, `may_interact`, no body (`server/edit.rs:224`).
- **Returning player**: `in_world` (`server/session/placement.rs:69-71`), `place` (76-105, lifts by whole blocks up to `player_max_rise_blocks`, default 16, range 0 to 64, lines 37-39) and `place_noclipper` (111-129) all use `player_aabb`.
- **Leaving noclip**: rescue through `overlaps_solid(player_aabb(..))` (`server/session/abilities.rs:88`).
- **First spawn**: `spawn_feet_near` puts the feet at the centre of a generated column (`server/world/spawn.rs:111-140`); `nearest_clear` only checks that no feature stands above that one column (147-167). The box is never read.
- **Interest management**: by the chunk of the feet, `Cell::of(pos.0.block().chunk())` (`server/player_interest.rs:239-241`); no box. Chunk streaming reads `SimPos` (`server/streaming/stream.rs:598`).
- **Camera, aim, light**: see the derived constants above. **Debug boxes**: `client/debug/views.rs:133`. **Swim clip**: `fluid_contact` with `player_aabb` (`client/character/animation.rs:288`).
- **Character model**: the glb is spawned under the player with no scale taken from the simulation (`client/character/spawn.rs:57-76`). ADR 0043 fixes it at "16 texels per block, about 29 texels tall" (`docs/adr/0043-*.md:15`). One `CharacterKit` serves every player (`client/character/assets.rs:53-65`).
- **Name tags**: a case-insensitive search for `name_tag`, `nametag`, `nameplate` and `Text2d` in `client/` returned nothing.
- **Bots**: they never simulate and hold no content (`crates/game_bots/AGENTS.md`, "No content, no world"). `behaviour.rs` breaks the block under its feet (158) and jumps every 30 ticks "over a one-block step" (141-146).
- **Physics between players**: none; `move_players` says the order must be by stable id once players interact (`phys/movement.rs:72-73`).

### Inferences

- 29 texels at 16 per block is 1.81 block, so the model matches the 1.8 box by construction of the art, not by code. A body of another size needs its own model or an explicit scale.
- A body wider than one block could spawn overlapping a neighbouring column. Either spawn search checks the box, or the join goes through `place`, which lifts it.
- `place` tests the box at each lift, so it generalises directly once it receives a body.
- A wide body reading only its middle column can stand on a slippery edge with ordinary grip, or have a side in a web without being slowed. That is today's rule for a 0.6 body and becomes visible with larger ones.
- The load-test bots break only if the default body can no longer reach the block under its feet or clear one block.

### Gaps

- Whether any item or tool code (phase 5) will assume the reach: no such code exists yet.
- The exact height of the shipped glb was not measured; only the ADR's figure was read.

## What do MoveState, MoveAbilities and MoveInput hold, and where would a body sit?

### Takeaway

`MoveInput` is the client's intent, `MoveState` the replayed counters, `MoveAbilities` what the server permits. All but the input are replicated and predicted, and none is stored in the database except position, yaw, flying and noclip. A body is content and fits beside `MoveAbilities` as a separate value, not inside it.

### Cited Findings

- `MoveInput { yaw: u16, buttons: u8, fly_speed: i8, modes: u8 }` (`crates/game_protocol/src/input.rs:18-42`). All 8 button bits are used; `modes` uses bit 0 (`NOCLIP`) and has 7 spare.
- `MoveState { on_ground, coyote_ticks: u8, jump_buffer_ticks: u8, prev_buttons: u8, prev_modes: u8 }` (`phys/player.rs:189-204`).
- `MoveAbilities { fly: bool, max_fly_speed: i8, noclip: bool }` (`phys/player.rs:172-183`); its doc: "A new ability is a new field at the end and a protocol bump" (165-171).
- `PlayerState { pos, vel, movement, abilities }` is what `step_player` reads and writes (`phys/player.rs:224-232`).
- **Replication** (`crates/game_net/src/protocol.rs`): `SimPos`, `SimVel`, `MoveState` replicated and predicted (101-103), `MoveAbilities` too (128), `PlayerAppearance` replicated only (147). Registration is "append only, never reorder (INV-06)" (79-81).
- **Granting**: rights become abilities in `move_abilities` (`server/session/abilities.rs:37`), inserted at the join after `player_bundle` (`server/session/join.rs:635-650`), then kept up to date by `follow_rights` (`abilities.rs:129-197`). `PlayerAppearance` is inserted at `join.rs:653-659` from the `PlayerLooks` resource.
- **ECS**: `move_players` takes `Option<&MoveAbilities>`, a missing one meaning none (`phys/movement.rs:64-92`), and runs only when `Blocks` exists (`sim/lib.rs:106`).
- **Persistence**: `PlayerSnapshot { pos, yaw, flying, noclip }` (`crates/game_persistence/src/player.rs:223-232`; table in `20261211120000_players.up.sql:34-51`). A returning flyer's `MoveState` is rebuilt at `join.rs:680-695`.
- The rule: `player_bundle` holds a default `MoveAbilities`, to be replaced with `insert` after spawning, "never in the same bundle (duplicate component panic)" (`crates/game_sim/AGENTS.md`, Movement).

### Inferences

- Two ways to give a body to the step:
  1. one body for all players, from a resource installed with `Blocks`: no new component, no registration change. Enough for "players use it now".
  2. a small replicated and predicted component naming the body (an index into the session's bodies): needed as soon as two bodies coexist. Appended last in the registration, with a `PROTOCOL_VERSION` bump and both goldens (`golden_registration_order`, `golden_component_bytes`).
  In both, `step_player` receives `&Body` as a parameter, as it receives the registry.
- The step should intersect the two sources: a body says which modes it is capable of, `MoveAbilities` which the server grants, and a mode needs both. `max_fly_speed` stays a right.
- Fly levels are read by the server's config ranges and roles (`FLY_SPEED_MIN/MAX`), so the level table should stay an engine constant and a body only set the base speeds.
- A body named in a player's row would be a persistence change; nothing requires it while the game pack names the players' body.
- Changing body at tick T would cost one rollback, as an ability change does. A larger box at the same feet may overlap a block, so it needs the same check as leaving noclip.

### Gaps

- How lightyear 0.31 behaves when a predicted component is swapped with a position correction in the same tick was not looked at.

## How does block content reach the simulation on both sides, and what must change for a second kind of definition?

### Takeaway

The server parses packs into a `BlockRegistry`, whose canonical encoding is both the hashed preimage and the snapshot sent; the client decodes, re-validates and installs it. The signatures from `load_packs` to `verify_snapshot` carry only a `BlockRegistry`, so bodies need a place in it or beside it, plus a hash version bump, the report's byte accounting and the pinned golden.

### Cited Findings

**The path today**
1. `load_content` (`server/startup.rs:166`) reads each pack's `pack.ron`, `blocks/` and `block_tags/` into `PackSource { dir, manifest, block_files, tag_files }` (219-229; struct at `content/src/blocks/packs.rs:27-32`).
2. `load_packs` (`content/src/blocks/packs.rs:177-284`) parses, collects every error, and returns `LoadedPacks { registry, manifests, sources, tags, collapse, fluids, floodable }` (38-53). The last three are server-side data, "never in the registry, its snapshot or its hash".
3. Components are one closed enum (`content/src/blocks/components.rs:77`), each with a `Scope` from an exhaustive `match` (1007-1018) and a row in `RULES` (`content/src/blocks/components/rules.rs:43`).
4. The world's own ids are applied, then `insert_world_registry` builds the snapshot and inserts `ContentSnapshot`, `WorldBlocks` and `Blocks` together (`server/session/pre_game.rs:77-99`), "so what the server plays with and what its clients receive can never differ". Called at `server/main.rs:149`, `crates/game/src/integrated.rs:649` and by the test servers.
5. `encode_preimage(registry)` (`content/src/content_hash.rs:53`) writes a version byte (`CONTENT_HASH_VERSION` = 10, line 29), then a hand-written encoding (66-240) that ends with the block tags (228-239). `content_hash` is its BLAKE3 (47).
6. The client verifies and installs it (`client/net/pre_game.rs:192-235`): `verify_snapshot` (`content/src/snapshot.rs:401`) or `verify_cached` (433), then `decode_preimage` (450), in the order: decode, registry rules, nothing left over, canonical re-encoding (808), hash. `VerifiedContent { registry, hash }` (296) is the only way out.
7. The world database stores the content hash and only reports a change (`server/world/database.rs:245-259`); `content_changed` (`server/startup.rs:409`) re-judges generated chunks.

**The `surface` precedent**
- Authored: every field `Option` (`content/src/blocks/components.rs:249-264`), defaults by `unwrap_or(Surface::DEFAULT.x)` in `surface_of` (1829-1855), one message per field out of range in `surface_problems` (1859-1903).
- Floats become integers once, at load on the server: `thousandths(value, max) -> Option<u16>` (1943-1952), `speed_of` (1923-1940).
- The authored integers travel; the per-tick ones are computed by `game_sim` on both sides: `per_tick` (`phys/surface.rs:94-99`), `GroundMotion::on` (159), `jump_velocity` (216). ADR 0051's amendment: "Computed on read, by `game_sim`, not tabulated at pack load by `game_content`: the constants it starts from are the simulation's".
- The registry re-checks ranges on decode through `Surface::is_valid` (`voxel/surface.rs:60`; `voxel/registry/state.rs:527-537`), and a list where every state is the default collapses to empty (594).
- A half-life in milliseconds becomes a Q16 factor in integers in `retention` (`phys/swim.rs:271`).

**Versioning rules**
- "Any change to what `content_hash` hashes bumps `CONTENT_HASH_VERSION`. The snapshot payload **is** the hashed preimage: a layout change of `src/content_hash.rs`, `src/snapshot.rs` or `game_voxel`'s `registry.rs` is a protocol bump" (`crates/game_content/AGENTS.md`, Hash, snapshot, report).
- `PROTOCOL_VERSION` is 14 (`crates/game_protocol/src/lib.rs:58`), dated 2026-12-13; its changelog entry gathers later changes as "folded into this unreleased version" (`crates/game_protocol/PROTOCOL_CHANGELOG.md:8-48`).
- "Every preimage byte is attributed in `src/report.rs`" (same AGENTS section); the sum is tested (`content/src/report/tests.rs:48,379`).

**Everything that has to change for bodies in the snapshot and hash**

| Place | Change |
|---|---|
| `content/src/pack.rs:28-51` | a manifest field naming the players' body, valid only in a game pack, checked as `player_character` is (114-121) |
| `content/src/blocks/packs.rs:27,38,177` | `PackSource` gains the body files, `LoadedPacks` the bodies |
| Builders of `PackSource` | `server/startup.rs:222`, `client/content.rs:34`, `crates/game_content/examples/support/pack_files.rs:88`, `crates/game_worldgen/examples/worldmap.rs:771`, `content/src/test_support.rs:441-481`, plus tests in `appearance.rs:2891`, `blocks/components/tests.rs:1988`, `blocks/packs/tests.rs:23`, `blocks/tags/tests.rs:54`, `report/tests.rs:456` |
| `content/src/content_hash.rs:29,47,53` | version 11; bodies appended after the tags; signatures |
| `content/src/snapshot.rs:296,379,401,433,450` | bodies decoded with a bounded count and names, range-checked, carried by `VerifiedContent` |
| `content/src/snapshot.rs:116-156` | the test-only `ContentPreimage` mirror |
| Golden | `content/src/snapshot/snapshots/game_content__snapshot__tests__the_preimage_layout_is_pinned.snap` (human review, INV-15) |
| `content/src/report.rs`, `report/compare.rs` | byte size of the section, and the diff of an update |
| `server/session/pre_game.rs:77`, `server/world/database.rs:245` | insert the bodies with `Blocks`; hash with them |
| `client/net/pre_game.rs:209` | install the bodies with `Blocks` |
| `crates/game_protocol/PROTOCOL_CHANGELOG.md` | an entry (folded into v14, or v15 if v14 was released) |

### Inferences

- **Where to put them.** Inside `BlockRegistry`, every signature stays and `insert_world_registry` needs no change, but a block registry would hold something that is not a block. A `Bodies` value beside it is cleaner and touches about 40 call sites, most of them tests (`build_snapshot`, `content_hash`, `encode_preimage`, `verify_snapshot`). An intermediate form is a `Content { blocks, bodies }` passed to those four functions, which later domains (sky, gauges) would reuse.
- The body type belongs in `game_voxel` (as `Surface` and `Climb` do) or in `game_content`; `game_sim` may depend on both, `game_voxel` on neither. The conversion to per-tick integers belongs in `game_sim`.
- Follow `surface`: authored outcomes in the file, bounded integers in the snapshot, per-tick values derived by `game_sim`. A body is read by every player on every tick, so derive once when the content is installed rather than on each read; the derivation must stay integer-only because both sides run it.
- An omitted field should be encoded as absent (an option), so that "the engine's default" survives the trip and is exact on both sides.
- A bump of `CONTENT_HASH_VERSION` changes every world's stored hash and triggers the re-judging of generated chunks once.

### Gaps

- Whether v14 has reached any player outside development was not found; it decides between folding and version 15.
- `cargo xtask protocol-check`'s exact trigger for these files was not read.

## How are `player_character` and `characters/player.ron` loaded, and should a body be separate from the look?

### Takeaway

The look is loaded by each peer from its own files, before any handshake, and never enters the hash. A body must be identical on both sides, so it has to be a separate, hashed definition; the game pack's manifest can name both.

### Cited Findings

- `player_character: Option<String>` names a file stem in the pack's `characters/` folder (`content/src/pack.rs:44-47`); `content/mossholm_survival/pack.ron:11` says `player_character: "player"`.
- **Client**: `load_player_character` (`client/content.rs:52`) reads it from the local content folder, called at start-up (`crates/game/src/main.rs:54`, `client/main.rs:42`), before any session.
- **Server**: `load_player_looks` (`server/startup.rs:300`) gives the `PlayerLooks` resource, used to resolve declared looks.
- The format, `SkinsDef` (`content/src/skins.rs:74-98`), holds bones, shapes, palettes, layers and defaults: nothing about movement or size in the world.
- `characters/player.ron` is generated by `tools/character_models/blocky.py` and says never to edit it.
- ADR 0043 already uses the words: "Body shape: boxes per bone at 16 texels per block" (`docs/adr/0043-*.md:40`), and `SkinsDef` has a `body` map, "The body: category -> the layer every look on this shape wears there" (`content/src/skins.rs:110-114`). The glossary defines **Body shape** (`docs/GLOSSARY.md:187`).
- ADR 0039 amendment: "the player's character is named by the game pack's manifest (`player_character`), never by engine code" (`docs/adr/0039-*.md:92`).
- "Never in the registry, its snapshot or its hash: [...] appearances (`assets/blocks/`, client side)" (`crates/game_content/AGENTS.md`).

### Inferences

- Keep them separate: a `bodies/<name>.ron` file and a manifest field such as `player_body: "player"`, beside `player_character`. Putting movement in `characters/player.ron` would place simulation data in a generated file that the client reads from its own disk.
- The link between them should go from the manifest (or later a creature definition) to both, not from the body to the look: the look is not in the hash, so a hashed reference to it could not be verified.
- "Body" is taken in the character code. The new type needs a distinct name or an explicit glossary entry.

### Gaps

- What a client does when its local look and the server's body disagree in size is undefined today, since both are fixed.

## Which rules constrain the design, and which statements would a body amend?

### Takeaway

Determinism, shared data on both sides, bounded hostile input, mechanism names and the activity cost model all apply. Four written statements call these values simulation constants and must be amended in the same change.

### Cited Findings

**Binding rules**
- INV-05: "Positions and velocities in fixed-point integers (`i32` in 1/4096 of a block, ADR 0007), no `f32`/`f64` transcendental functions" (`docs/INVARIANTS.md:12`). ADR 0007: velocity must stay "bounded by a terminal velocity", products in `i64`.
- INV-06: a wire format change increments `PROTOCOL_VERSION`, with a changelog entry and golden tests (`docs/INVARIANTS.md:13`).
- INV-15: "A modified insta snapshot is accepted by a human, never by an agent" (`docs/INVARIANTS.md:22`).
- INV-16: "No hard-coded content: blocks (then items, recipes, mobs) come from packs [...] engine identifiers, strings and comments name mechanisms, never game things" (`docs/INVARIANTS.md:23`).
- INV-17: "The server never sends code to the client: only data" (`docs/INVARIANTS.md:24`).
- INV-19: decoding a peer's data is bounded "**before** allocating" (`docs/INVARIANTS.md:26`).
- INV-22: "Simulation rules client prediction depends on are never server-only settings" (`docs/INVARIANTS.md:29`).
- INV-30: "The server's simulation cost per tick grows with player activity, never with the size of the loaded world" (`docs/INVARIANTS.md:38`).
- ADR 0012: in networked play the client's registry "comes **only** from the snapshot, never from its own files" (`docs/adr/0012-*.md:38`).
- ADR 0033: "At load, components compile into per-state columns [...] The content hash covers the compiled shared columns, not the component lists" (`docs/adr/0033-*.md:44`).
- ADR 0031: a spectator mode is a separate `GameMode`, not an ability, because the alternative "mixes movement with visibility and edit rights" (`docs/adr/0031-*.md:64,83`).
- `crates/game_content/AGENTS.md`: every struct has `deny_unknown_fields`; `validate` "collects every error"; "Never in the registry [...] server-scoped components".
- `crates/game_sim/AGENTS.md`: "Pure functions (`move_aabb`, `step_player`, `try_edit`) receive the registry as a parameter; systems read `Res<Blocks>`"; "ordinary ground must give them back exactly".
- `docs/PITFALLS.md`, sections 4 to 6: one place per rule; bound everything a peer can make grow; "Every new rule gets a mutation check".
- `docs/ROADMAP.md:117`, row **Body**: "box, eyes, ground and air movement, jump, gravity, step, swimming, climbing, flight, reach, allowed modes; today's player is the default, unchanged bit for bit; creatures reuse the format".
- `docs/specs/block-components.md`, the owner's rule of 2026-12-22: "a component comes with every parameter a pack could want from its first version (each optional, bounded, its default the ordinary behaviour)".

**Statements a body definition would amend**

| Statement | Where |
|---|---|
| `STEP_HEIGHT` and `MIN_REBOUND`: "A simulation constant (client and server must agree), not a setting" | `phys/player.rs:72-74,83-85` |
| "Those are ordinary ground's: [...] the air, gravity and flight never change" | `phys/player.rs:13-15` |
| "Fly speeds are sim constants, never server settings (INV-22)"; "The constants in `player.rs` are per tick at 30 Hz"; "only the shared constants `EYE_HEIGHT` and `EDIT_REACH` live here" | `crates/game_sim/AGENTS.md`; same wording in `crates/game_sim/DESIGN.md:39-41,63` |
| "The player is an AABB (0.6 x 1.8 x 0.6 block)"; the step height, "9/16 block (2,304 units; the owner's choice)"; dimensions "fixed as `game_sim` constants" | ADR 0008, decision, amendment of 2026-12-19, open points |
| "fly speeds are simulation rules the prediction depends on, so they live in `game_sim` next to the walk constants" | `docs/adr/0026-*.md:21,56` |
| The rebound minimum is "a simulation constant like the fly speeds (never a server setting, INV-22)" | `docs/adr/0051-*.md:46` |

### Inferences

- INV-22 forbids a **server-only** value, not a data-driven one. Bodies in the hashed snapshot respect it, so these amendments change the source of the value, not the principle. This is the same move ADR 0051 made for ground grip.
- The default body must come from engine code, not from a pack: the engine pack holds only built-ins (ADR 0039), and tests and bots run without a body file.
- A new ADR is needed (a structural choice and an amendment of ADR 0008, 0026 and 0051), and `cargo xtask engine-names` applies to field names and examples.

### Gaps

- ADR 0029 has no sentence about bodies or creatures' movement cost; a budget for simulated creatures is undecided.

## Which tests pin today's movement and would prove the default body changes nothing?

### Takeaway

Many tests pin outcomes and bounds, but no stored trajectory exists: INV-05 lists it as "golden of a trajectory *(planned)*". Record one from today's code before the refactor.

### Cited Findings

- `phys/player/tests.rs`: walk top speed (78), sprint and sneak (95), diagonal (146), jump apex (177), one-block jump (184), coyote for three ticks (266), buffer for four (307), freezing (315). Flight: 400 to 576; levels: 719 to 843; world border: 886 to 941.
- `same_inputs_give_the_same_trajectory` (350) and its flight twins (569, 843) compare two runs of the same build.
- Proptests: `fly_bit_without_the_ability_changes_nothing` (609), `flight_speed_is_bounded` (643), `a_requested_level_above_the_grant_is_capped` (690).
- `phys/player/tests/step.rs`: `no_tick_ends_inside_a_box_or_rises_past_a_step` (336), `full_cubes_move_exactly_as_without_step_up` (360), which compares two step heights through `step_player_with`.
- `phys/surface/tests.rs:174`: `ordinary_ground_gives_the_constants_of_the_player`.
- `phys/swim/tests.rs:263`: `a_swimmer_stays_bounded_and_replays`. `phys/motion/tests.rs:459`: `extreme_blocks_keep_a_body_bounded` (at most 3 blocks per tick, 490). `phys/collision/tests.rs:138`: no tunnelling at terminal velocity.
- `phys/movement.rs:153-288`: `ecs_matches_step_player`, schedule shuffling.
- `crates/game_sim/tests/snapshot_determinism.rs:112`: client and server simulate 600 ticks identically from the snapshot's bytes.
- `crates/game_net/tests/wire_format.rs`: component bytes and registration order. `crates/game_server/tests/connection/movement.rs:249`: a fly top speed computed from the constants.
- ADR 0007's confirmation asks for a "Golden of the hash of a 300-tick trajectory"; INV-05 marks it planned (`docs/INVARIANTS.md:12`).

### Inferences

- The proof has three parts:
  1. before any refactor, a golden of positions, velocities and `MoveState` over scripted inputs (walk, sprint, sneak, jump, step, slippery floor, bounce, climb, swim, ledge, fly at several levels, noclip), written against today's code;
  2. a test that the default body's derived integers equal the literals of today, one by one;
  3. a proptest of the old constants (kept in test code) against the default body, over random inputs and worlds.
- `snapshot_determinism.rs` is the place for a non-default body through the real snapshot path.
- The bound proptests should read their limits from the body under test, over random in-range bodies, as ADR 0051 asks for surfaces.

### Gaps

- None of these tests was run, so their current state is not confirmed here.

## Which planned block components touch the body?

### Takeaway

`surface`, `climbable`, `drag`, `carries` and `lift` exist and scale or bound the body's own values. `one_way`, `seat`, `hurts` and `cushions` are planned; the last two wait for gauges, after bodies.

### Cited Findings

From `docs/specs/block-components.md:60-105` and `docs/ROADMAP.md:117-122`:

| Component | State | What it needs from a body |
|---|---|---|
| `surface` | written (K2 to K4) | scales the body's ground momentum, accelerations and jump |
| `climbable` | written (K5) | absolute speeds per block, in blocks per second |
| `drag`, `carries`, `lift` | written (K5b) | `drag` bounds the body's own speed to a share of `DRAGGED_SPEED` (`phys/player.rs:617`) |
| `one_way` (`from`, `sneak_drops`) | planned, "Collision" | the box's previous position |
| `seat` (`height`, `turns`) | planned, needs K9 | a seated pose |
| `hurts` (`amount`, `every_ms`, `sneaking_safe`) | planned, "Health" | contact and a gauge |
| `cushions` (`percent`) | planned, "Health" | fall distance and a gauge |

- The roadmap orders Body, Clock, Sky, Gauges, then Creatures ("Bodies with gauges, a look and behaviours. After items (phase 5)"), and says "The block components `hurts` and `cushions` need them [gauges]" (`docs/ROADMAP.md:117-122`).
- There is no fall distance or fall damage yet (ADR 0051, `climbable`).
- A horizontal swimming pose "and its smaller box" is announced for water step W10 (ADR 0008, amendment of 2026-12-22).

### Inferences

- `surface` and `drag` express shares, so they apply to any body unchanged. `climbable` and fluid speeds are absolute, so a slow and a fast body climb and swim alike unless the body carries factors (default 1000 thousandths).
- W10's smaller box and `seat` both mean a body with several boxes by pose. The format should leave room for poses even if the first version has only standing.

### Gaps

- The format of `seat` and `one_way` is only a proposal in the spec, "settled at each step".
