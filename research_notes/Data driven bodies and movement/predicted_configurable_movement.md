# Predicted, configurable movement parameters and body size

Research date: 2026-12-22. Nothing was compiled or run. Conventions used below:

- **Cited findings** carry a source. Engine sources were read directly (Quake III Arena and Source SDK 2013, `master` on that date; line numbers are of that date). lightyear was read in the local cargo registry, exact version 0.31.0: `REG` = `C:/Users/Ctuto/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f`.
- **[page summary]** marks a web page read through a summarising fetch tool: the meaning is reliable, the wording may not be verbatim.
- **Inferences** are this note's own engineering reasoning. The formulas there were worked by hand, not executed: turn each into a test.
- Units: `U` = 4096 units per block, 30 Hz, Q16 factors, `damp(v, m)` = `v*m/65536` truncated towards zero, then set to 0 when the magnitude is below 8 (`crates/game_sim/src/physics/player.rs`).

## 1. How do engines separate static per-class parameters from dynamic ones?

### Takeaway
Every engine studied has the same three layers: immutable asset data known to both sides and referenced by an id; a small per-entity state that is replicated and rolled back; and server-only causes whose *result* is replicated. A parameter that can change at run time must be in the second layer, never edited in the first.

### Cited Findings

**Quake III**
- `playerState_t` is defined as "the information needed by both the client and server to predict player motion and actions"; "nothing outside of pmove should modify these, or some degree of prediction error will occur". It contains `gravity`, `speed`, `pm_flags` (ducked), `viewheight` and `powerups[]` next to origin and velocity — [q_shared.h](https://raw.githubusercontent.com/id-Software/Quake-III-Arena/master/code/game/q_shared.h) (l. 1137-1203)
- The server writes the *resolved* speed each client think: `ps.speed = g_speed.value`, then `*= 1.3` with the haste powerup; `ps.gravity = g_gravity.value` — [g_active.c](https://raw.githubusercontent.com/id-Software/Quake-III-Arena/master/code/game/g_active.c) (l. 840-853). The client's `pmove` only reads `ps->speed`; crouch and water scales are applied inside `pmove` — [bg_pmove.c](https://raw.githubusercontent.com/id-Software/Quake-III-Arena/master/code/game/bg_pmove.c) (l. 308, 754-766)
- `powerups[]` stores "level.time that the powerup runs out": the end time is in the predicted state — [q_shared.h](https://raw.githubusercontent.com/id-Software/Quake-III-Arena/master/code/game/q_shared.h) (l. 1203)
- Other entities' boxes are packed into one integer "for client prediction" (half-width, down, up, each clamped to 1..255) — [sv_world.c](https://raw.githubusercontent.com/id-Software/Quake-III-Arena/master/code/server/sv_world.c) (l. 222-247); the client unpacks it to collide its predicted move — [cg_predict.c](https://raw.githubusercontent.com/id-Software/Quake-III-Arena/master/code/cgame/cg_predict.c)

**Source / Team Fortress 2**
- World-wide parameters are replicated server variables (`FCVAR_REPLICATED`): `sv_gravity`, `sv_maxspeed`, `sv_accelerate`, `sv_airaccelerate`, `sv_friction`, `sv_stepsize`, `sv_maxvelocity` — [movevars_shared.cpp](https://raw.githubusercontent.com/ValveSoftware/source-sdk-2013/master/src/game/shared/movevars_shared.cpp)
- Per-player maximum speed is a networked *and* predicted field: `DEFINE_PRED_FIELD_TOL( m_flMaxspeed, FIELD_FLOAT, FTYPEDESC_INSENDTABLE, 0.5f )`. Duck flags, duck timers and `m_flStepSize` are predicted fields too — [c_baseplayer.cpp](https://raw.githubusercontent.com/ValveSoftware/source-sdk-2013/master/src/game/client/c_baseplayer.cpp) (l. 345-371)
- TF2 starts from per-class data (`GetPlayerClassData( playerclass )->m_flMaxSpeed`), applies conditions, weapons and item attributes in shared code, then stores the result with `SetMaxSpeed`. It is recomputed on events (`TeamFortress_SetSpeed()` is called from the condition add/remove handlers), not declared every tick — [tf_player_shared.cpp](https://raw.githubusercontent.com/ValveSoftware/source-sdk-2013/master/src/game/shared/tf/tf_player_shared.cpp) (l. 10839-11150)
- One boost (`TF_COND_SPEED_BOOST`) is inside `#ifdef GAME_DLL`: the client does not compute it and relies on the replicated maximum — same file, l. 10920-10932
- Body size is a class table multiplied by a networked scale: `VEC_HULL_MIN_SCALED( player )`, view height `g_TFClassViewVectors[class] * GetModelScale()` — [gamemovement.cpp](https://raw.githubusercontent.com/ValveSoftware/source-sdk-2013/master/src/game/shared/gamemovement.cpp), [tf_player_shared.cpp](https://raw.githubusercontent.com/ValveSoftware/source-sdk-2013/master/src/game/shared/tf/tf_player_shared.cpp) (l. 12749)

**Photon Quantum 3** (closest analogue: deterministic fixed point with rollback)
- The character component holds `Velocity`, `Grounded`, a `Config` asset reference and `MaxSpeed`. `MaxSpeed` "is a cached value after initialization" and may be changed at run time (dash example). Acceleration, gravity, jump impulse, radius, maximum slope stay in the config asset — [Quantum KCC manual](https://doc.photonengine.com/quantum/v3/manual/physics/kcc) [page summary]
- Assets are "immutable data containers during runtime"; "changing the values of properties of a data asset is NOT DETERMINISTIC", and such changes are never rolled back. Swapping the *reference* is safe: "asset_ref is a rollback-able type which hence can be part of the game state" — [Quantum assets in simulation](https://doc.photonengine.com/quantum/v3/manual/assets/assets-simulation) [page summary]
- A search extract of the API reference says radius and height start from the asset and can be overridden per entity — [CharacterController3D API](https://doc-api.photonengine.com/en/quantum/v3/struct_quantum_1_1_character_controller3_d.html). *Unverified*: the page itself was behind a browser check.

**Unreal**
- CharacterMovementComponent: the client stores each move (`FSavedMove_Character`), the server re-runs it and compares. Custom movement data must be added to the saved move and to `FCharacterNetworkMoveData` — [Epic, networked movement in CMC](https://dev.epicgames.com/documentation/en-us/unreal-engine/understanding-networked-movement-in-the-character-movement-component-for-unreal-engine) [page summary]
- Mover: settings objects are shared between decoupled movement modes (`UCommonLegacyMovementSettings`: maximum speed, step height, friction); sync states are "snapshots that describe an actor's movement at a point in time"; movement modifiers "adjust the movement simulation's parameters without producing movement" and are the recommended tool for crouch and stance — [Mover concepts](https://dev.epicgames.com/documentation/unreal-engine/mover-features-and-concepts-in-unreal-engine) [page summary]
- Epic's sprint tutorial *mutates* the shared settings in `OnStart` and restores `MaxSpeed` from the class default object in `OnEnd` — [Mover sprint modifier](https://dev.epicgames.com/documentation/unreal-engine/mover-02-sprint-movement-modifier) [page summary]

**Overwatch**
- `MovementState` keeps a ring buffer of past states used for comparing predictions, interpolating remotes and rewinding targets. Entity definitions are asset resources referenced by a handle — Chinese transcripts of Tim Ford's GDC 2017 talk: [Juejin](https://juejin.cn/post/6844903635864780813), [Sohu](https://www.sohu.com/a/148848770_466876) [page summary, secondary source]; original talk: [GDC Vault](https://gdcvault.com/play/1024001)

**Unity Character Controller 1.0 / Netcode for Entities**
- Documented fields to synchronise: `LocalTransform.Position` and `.Rotation`, `KinematicCharacterBody.IsGrounded` and `.RelativeVelocity` (plus parent fields for moving platforms) — [Unity networking page](https://docs.unity3d.com/Packages/com.unity.charactercontroller@1.0/manual/networking.html) [page summary]
- The configuration sits in a separate component, `KinematicCharacterProperties` (snap distance, maximum slope, iteration caps), built from authoring data — [API page](https://docs.unity3d.com/Packages/com.unity.charactercontroller@1.0/api/Unity.CharacterController.KinematicCharacterProperties.html). The networking page does not mention it [page summary].

### Inferences
- Direct translation for a content-driven game: `BodyDef` and `MovementDef` in an immutable registry built at load; one predicted component holding a **definition id** (plus what varies per entity); a pure `resolve(definition, dynamic state)`. Because the id is rolled back and the registry never changes, replay always reads the right numbers.
- Do not copy the Mover tutorial pattern (mutate shared settings, restore the default on end). "Restore the default" is wrong as soon as two modifiers overlap, and the mutated object is outside the rolled-back state unless the framework handles it. Quantum's documentation forbids exactly this.
- Quake shows the cheapest correct first version: replicate the *resolved* number. It is always right after one correction, but the client cannot predict changes to it.
- The repository already contains the precedent: `MoveAbilities` is set only by the server and registered `.replicate().predict()` (`crates/game_net/src/protocol.rs`, item 6).

### Gaps
- Rocket League: the talk exists ([GDC Vault](https://www.gdcvault.com/play/1024972/)), but no primary text on parameter handling was found. Nothing is claimed about it here.
- Unity: no official statement on what to do when `KinematicCharacterProperties` changes at run time.
- Whether Mover modifiers are rolled back is not stated on the two pages read.
- The Valve developer wiki refused automated access (402/403); the SDK source was used instead.

## 2. Changing a parameter in the middle of prediction

### Takeaway
Anything the movement step reads that can change must be in the rolled-back state and applied at a defined point of a defined tick. Changes the client can foresee (its own input, an expiry tick) then cost no correction. Changes it cannot foresee (another player's slow) cost exactly one correction, and no design removes that one.

### Cited Findings
- The author of a widely used CMC extension warns that its stamina setters "run outside of prediction and will make you de-sync if used during gameplay critical situations" — [PredictedMovement README](https://github.com/Vaei/PredictedMovement)
- That plugin distinguishes three kinds of modifier: *Local Predicted* (driven by input or state the client controls), *Local Predicted + Correction* (the server corrects the modifier state itself), and *Server Initiated* (damage-driven snares; the client cannot predict them, so they "will result in de-sync") — [Modifiers wiki](https://github.com/Vaei/PredictedMovement/wiki/Modifiers) [page summary]
- GAS can predict applying an effect but not removing it; a suggested workaround is predicting the inverse effect — [GASDocumentation](https://github.com/tranek/GASDocumentation) (l. 2573)
- Epic's Dave Ratti, quoted there: "character movement still has an internal saved move buffer that does not know anything about the ability system and possible movement speed modifiers... It is still possible to get into correction feedback loops". Removing a slow gives a visible snap of position — same source, l. 3329-3335
- The same project does sprint and aim-down-sights by sending a **flag** through the movement component, not through an attribute — same source, sections 5.2 and 5.3
- Overwatch: a stun or freeze known to the server but not yet to the client is the standard misprediction; the client restores the last confirmed state and replays stored inputs — [Sohu transcript](https://www.sohu.com/a/148848770_466876) [page summary, secondary]
- Quake III hides the remaining error by decaying it over several frames (`cg.predictedError`) — [cg_predict.c](https://raw.githubusercontent.com/id-Software/Quake-III-Arena/master/code/cgame/cg_predict.c) (l. 533-571)

### Inferences

**What must be inside the rolled-back state**

| Data | Where |
|---|---|
| Definition numbers (accelerations, drag, box sizes) | immutable registry, never in a component |
| Which definition the entity uses | predicted component |
| Active stance / requested stance | predicted component |
| Active modifiers: source id, amount or definition id, **end tick** | predicted component, fixed capacity |
| Sprint, sneak, crouch wish | the input (already replayed) |
| Resolved numbers | recomputed from the above, or cached and rebuilt when it changes |
| Cosmetic data (tint, animation) | never in the predicted component: with exact equality any difference triggers a rollback |

**Three classes of change**
1. *Input-driven* (sprint, crouch): send the wish, let the shared step decide. Zero misprediction.
2. *Scheduled* (a buff ending): replicate the **end tick**, not a removal event. The client stops the buff on the right tick by itself. This fixes the GAS removal problem, and Quake's `powerups[]` already stores an end time.
3. *Imposed by the server*: one rollback of about the client's lead. Options: accept and smooth it, or start it a few ticks later (`start_tick = now + k`), which removes the correction for clients whose lead is below `k` and delays the effect for everyone. Use the delay only where it is acceptable (a potion, a transformation), never for a combat stun.

**Order inside a tick**: apply parameter changes *before* the movement of that tick, on both sides. If the server changes a value after its movement ran, a client replaying that tick uses the new value one tick early (mechanism in section 7). In the repository, rights are settled in the `Commands` stage; keep every new writer at or before that point.

**Trust**: the client never sends a parameter, a body size or a modifier. It sends wishes; the server decides which are honoured.

### Gaps
- No primary source was found that documents "future start tick" for buffs; it is standard reasoning, presented as inference.

## 3. Modifier stacking, order independence, rounding, caps

### Takeaway
Use fixed buckets (base, sum of additions, sum of percentages, then a product), stable source ids, one final clamp, and integers throughout. Sums are order-independent; products of rounded integers are not, so they need a canonical order.

### Cited Findings
- GAS: `((InlineBaseValue + Additive) * Multiplicitive) / Division`. All multipliers are **summed** first (`Sum += Magnitude - Bias`), so two ×1.5 give ×2, not ×2.25 — [GASDocumentation](https://github.com/tranek/GASDocumentation) (l. 933-960)
- GAS keeps a permanent `BaseValue` and a derived `CurrentValue` — same source, l. 510. The sample clamps movement speed to 150..1000 when `CurrentValue` changes, and keeps only the most negative slow with all boosts (`MostNegativeMod_AllPositiveMods`) — same source, l. 760-818
- Minecraft-style attributes have three operations: `ADD_VALUE`; `ADD_MULTIPLIED_BASE` (value × base, added); `ADD_MULTIPLIED_TOTAL` (value × running total, added). Every modifier has a namespaced id that must be semantically unique; adding a duplicate throws unless the add-or-update variant is used. Attributes are ranged with minimum, maximum and default: `scale` [0.0625, 16], `step_height` [0, 10]. Permanent modifiers are saved, transient ones are not — [NeoForge attributes](https://docs.neoforged.net/docs/entities/attributes/) [page summary]
- TF2 has no buckets: a long sequence of `*=`, `MIN`, `Max` and one class-specific cap ("Prevent other speed modifiers like GRU from making berzerker mode too fast"), plus a re-entrancy guard because two medics matching each other's speed would recurse — [tf_player_shared.cpp](https://raw.githubusercontent.com/ValveSoftware/source-sdk-2013/master/src/game/shared/tf/tf_player_shared.cpp) (l. 10862-10876, 11070-11085)
- PredictedMovement offers a stacking rule per modifier family: Stack, Max, Min, Average — [Modifiers wiki](https://github.com/Vaei/PredictedMovement/wiki/Modifiers) [page summary]

### Inferences

**Recommended resolution** (all in `i64`):

```
a = base + sum(add_i)                              # order-independent
b = a * (1000 + sum(percent_i)) / 1000             # one rounding, order-independent
c = b * f_1 / 65536 * f_2 / 65536 ...              # ordered by source id
result = clamp(c, floor, cap)                      # the engine's bounds
```

- Why the product needs an order: `floor(floor(x*p)*q)` can differ from `floor(floor(x*q)*p)` by a unit. Sort by the stable **source id**, never by insertion order (which differs between server and client). If the third bucket is not needed at first, leave it out: then nothing depends on order.
- Choose one rounding rule (nearest, on the magnitude) and use the same helper everywhere.
- Clamp **once at the end**, plus a bound on each input at load. Clamping between steps brings order dependence back.
- **Resolve authored quantities, not per-tick ones**: multiply top speed and jump height, then derive the acceleration. Multiplying the acceleration works for speed (at fixed drag, top speed is proportional to it), but multiplying jump *velocity* by 1.5 raises the *height* by about 2.25.
- **Named sources**: key `(namespace:name)` interned to a small id; the same source replaces itself, it does not stack unless declared stackable with a maximum.
- **Fixed capacity** (for example 8 active movement modifiers per entity): it bounds replication, history and CPU, and gives a clear rule when full (refuse the newest). An unbounded list is a denial-of-service path through content.
- **Resolved or recomputed?** Replicate the causes and recompute locally. A pure function over at most 8 entries is cheap, and there is no second copy to desynchronise. A cache is fine if it is rebuilt from change detection. Replicate the resolved value only for quantities the client cannot compute (server-only rules), as TF2 does for one boost.
- No parameter may depend on another entity's resolved parameter (the TF2 recursion case).

### Gaps
- NeoForge's page does not give an explicit formula for the application order; other search results agree on the order add, multiplied base, multiplied total, but were not verified against game code.

## 4. Changing body size at run time

### Takeaway
Shrinking is immediate. Growing is a *request* granted only when the new box fits, retried each tick, with stance and request both in predicted state. The eye height used by game rules changes at once; only the camera is smoothed.

### Cited Findings
- Quake III: standing up runs a trace with the tall box at the current origin and clears the ducked flag only if it is not solid; otherwise the player stays ducked and tries again on the next move — [bg_pmove.c](https://raw.githubusercontent.com/id-Software/Quake-III-Arena/master/code/game/bg_pmove.c) (l. 1282-1309)
- Source: `CanUnduck()` traces the standing hull from the current to the new origin and refuses on any contact. On the ground the feet stay; in the air the origin moves by the height difference, so the head stays and the legs extend down — [gamemovement.cpp](https://raw.githubusercontent.com/ValveSoftware/source-sdk-2013/master/src/game/shared/gamemovement.cpp) (l. 4150-4185)
- Source calls `FixPlayerCrouchStuck` after ducking: up to 36 one-unit nudges upwards, then it restores the origin and gives up — same file, l. 4123-4148
- Unreal: `Crouch` "Checks if new capsule size fits (no encroachment)". On clients that do not own the character it runs with `bClientSimulation = true` when the replicated `bIsCrouched` arrives, only to update the collision cylinder and offset — [UCharacterMovementComponent::Crouch](https://dev.epicgames.com/documentation/unreal-engine/API/Runtime/Engine/UCharacterMovementComponent/Crouch)
- Quake III sets `viewheight` instantly in the predicted state and smooths only the rendered view ("smooth out duck height changes") — [cg_view.c](https://raw.githubusercontent.com/id-Software/Quake-III-Arena/master/code/cgame/cg_view.c) (l. 395-400)
- Source lag compensation records each player's box minimum and maximum per tick, interpolates them with the position, applies them with `SetSize`, and restores them afterwards. History is capped by `sv_maxunlag` (1 s) — [player_lagcompensation.cpp](https://raw.githubusercontent.com/ValveSoftware/source-sdk-2013/master/src/game/server/player_lagcompensation.cpp) (l. 34, 316, 527, 619-629)
- Very small scales in Minecraft (0.0625) let the camera see through blocks: reported as a near-plane problem — [MC-267376](https://mojira.dev/MC-267376) [search extract]
- **Repository fact with a security consequence**: `move_aabb` documents that "a box already overlapping a block ... ignores that block and can walk out of it" (`crates/game_sim/src/physics/collision.rs`)

### Inferences
- **Never force growth into a wall.** With the rule above, a box grown into a wall ignores the blocks it overlaps, so a scale change next to a one-block wall becomes a way *through* it. This is the most important exploit of run-time size in this code base. Write the failing test first: grow beside a wall, push, must stay on the same side.
- **Algorithm**, at the start of the tick, before movement:
  1. `wanted` comes from the input and the modifiers; `current` is predicted state. Equal: nothing to do.
  2. New box inside the old one on every axis: accept.
  3. Otherwise test the new box at the same feet with the shared collision rule. Free: accept. Solid: keep `current`. **Unknown cell: keep `current`** (unknown is never air).
  4. Optional for widening: try a small fixed list of horizontal offsets (at most the half-width difference), in a fixed order, each reached by a *sweep* of the old box and then checked for fit. Never teleport to a free place found by search.
- Change height and width as two separate questions, so a player in a one-wide corridor can still stand up.
- **Anchor at the feet everywhere.** Source's air behaviour lets a crouch-jump reach higher ledges; the feet anchor avoids that extra rule and keeps saved positions valid for any size.
- **Server-imposed morph that does not fit**: keep the request pending, show it, let it expire. Do not lift or push automatically. A lift is acceptable only where the placement code already does it (login, teleport, respawn).
- **Spawn, teleport, load**: these paths must take the body as an argument. Today `placement.rs` and `abilities.rs` call `player_aabb(feet)` with the constants. A pack update that enlarges a body is equivalent to blocks placed around a saved player: the existing lift / spawn-point path covers it once the size is a parameter.
- **Anything using the eye** (edit reach, line of sight) must read the eye of the *predicted current stance* on both sides. `EYE_HEIGHT` is today one shared constant used by the server's edit check (`crates/game_server/src/edit.rs`) and the camera.
- **Client smoothing**: keep a visual offset `old_eye - new_eye` decaying over about 100-150 ms. Compute it from the change of the predicted stance outside rollback replay, or it restarts at every correction. Clamp the smoothed eye inside the current box so that the camera never enters a ceiling.
- **Lag compensation** (when combat exists): history entries need position *and* body/stance id. Pick the stance of the sampled tick instead of blending sizes, because stances are discrete here.
- **Other players' bodies** matter wherever the server refuses to place a block in them and wherever the client predicts that refusal: the body id must therefore be replicated to everyone who sees the entity, not only to its owner.
- **Minimum size**: the smallest half-width should stay above the camera's near-plane distance (with its corner factor), or the view clips through walls.

### Gaps
- Unreal's `UnCrouch` source was not read; documentation mirrors say it silently stays crouched when blocked.
- No primary source found on gradual scaling (many small steps). The per-tick fit test above handles it, at one overlap test per tick during the change.

## 5. Bounds, denial of service and scale

### Takeaway
The cost of a move is the number of cells its swept box touches, which can be computed from the content before the world opens. Compute it per body with the caps applied, refuse the pack above a limit, and budget creatures in cells per tick, not in number of entities.

### Cited Findings
- Source bounds each velocity component to `sv_maxvelocity` (3500) and zeroes NaN — [movevars_shared.cpp](https://raw.githubusercontent.com/ValveSoftware/source-sdk-2013/master/src/game/shared/movevars_shared.cpp) (l. 93), [gamemovement.cpp](https://raw.githubusercontent.com/ValveSoftware/source-sdk-2013/master/src/game/shared/gamemovement.cpp) (`CheckVelocity`)
- Quake III bounds the time a client may claim: command time is limited to +200 ms / -1000 ms around server time, and one move to 200 ms — [g_active.c](https://raw.githubusercontent.com/id-Software/Quake-III-Arena/master/code/game/g_active.c) (l. 772-792)
- Unity bounds work per character: `MaxContinuousCollisionsIterations` and `MaxOverlapDecollisionIterations` — [KinematicCharacterProperties](https://docs.unity3d.com/Packages/com.unity.charactercontroller@1.0/api/Unity.CharacterController.KinematicCharacterProperties.html)
- Quantum limits one step to 10-90 % of the radius (continuous collision setting) — Photon's KCC add-on documentation ([movement page](https://doc.photonengine.com/quantum/v3/addons/kcc/movement)) [search extract: the exact page was not confirmed]
- Repository facts: `move_aabb` clamps against every solid cell of the swept region, so "nothing can tunnel through a block, whatever the speed", and "cost grows with the swept volume: callers bound `delta`" (`collision.rs`). The world is ±32 768 blocks horizontally and ±512 vertically (`crates/game_voxel/src/spatial/coords.rs`)

### Inferences

**Cells per sweep.** For a box of size `L` moving `D` units on an axis, in the worst alignment:

`cells(axis) = ceil((L + |D|) / 4096) + 1`; the total is the product of the three axes, plus one row (`cells_x * cells_z`) for boxes rising from below.

| Case | Per axis (x, y, z) | Cells |
|---|---|---|
| 0.6 × 1.8 body, sprinting (0.19 b/tick) along x | 2, 3, 2 | 12 (+4) |
| same, falling at the 2 b/tick cap | 2, 5, 2 | 20 (+4) |
| same, fastest sprint flight, 5.8 b/tick along x and 2 up | 8, 5, 2 | 80 (+16) |
| 3 × 3 × 3 creature walking diagonally, 0.2 b/tick per axis | 5, 5, 5 | 125 (+25) |
| 4 × 4 × 4 creature at 2 b/tick on the three axes | 7, 7, 7 | 343 (+49) |

- A tick may do several sweeps: the move, the ground snap, the step-up candidates, the climb probe, the ledge test. Budget with a measured multiplier.
- Order of magnitude for one sweep per tick at 30 Hz: 1000 walking players = 0.36 M cell reads/s; 1000 of the 3-block creatures = 3.75 M/s; 1000 of the worst 4-block creatures = 10.3 M/s. **Creature size matters more than player count.** These are operation counts, not timings: benchmark them.
- Creatures need their own rule from the project's cost model (cost follows player activity): only creatures near a player step at full rate.

**No tunnelling** comes from the algorithm at any speed. A speed cap is therefore a *cost* and *chunk loading* bound, not a correctness one. The two remaining ways through a wall are growth into it (section 4) and a teleport without a fit check.

**Overflow.** The world edge is 2^27 units, so `i32` leaves a factor of 16. With sizes and displacements of at most a few dozen blocks, `position + size + delta` cannot overflow. Products (velocity × Q16) stay in `i64`, as today. Validation arithmetic itself should be in `i64` with checked operations, because it handles values not validated yet.

**Checks at load** (refuse the pack, naming file, field, value and limit):
1. Each authored number is within its engine range (integers, or decimals parsed to integers; no NaN possible).
2. Structure: half-width ≥ 1 unit and above the camera minimum; eye inside the box for every stance; step height below body height; every stance reference exists; a **default stance** exists; sneaking not faster than sprinting (warning only).
3. Factors: 0 ≤ drag < 1.0 (at 1.0 there is no top speed); gravity ≥ 1; terminal speed ≤ cap.
4. Derived values: section 6's simulation, with a tick limit.
5. **Worst case with modifiers**: resolve with the largest modifiers *the engine cap allows*, not the largest the pack declares, since packs combine. Then compute the swept cells and compare with the per-body limit.
6. Reachability: warn if a stance fits nowhere the default can leave (larger than the default in every axis).

The key property: because the engine clamps the *resolved* value, checks 3-5 hold for any combination of packs. Load-time checks then exist to give good messages, and the run-time clamp gives the guarantee.

- Suggested shape of the limits (starting points to tune, not sourced): body ≤ 8 blocks on each side; ≤ 512 cells per sweep; ≤ 8 stances; ≤ 8 active movement modifiers.
- **Client-side cost**: rollback multiplies the local player's cost by up to 20 replayed ticks in one frame (section 7), so the local body's bound matters on the client too.
- **Rate limits**: a stance toggle costs one fit test per tick at most. A failed growth retried forever costs the same: bounded, no extra rule needed.

### Gaps
- No published per-entity movement cost at 1000 players for a comparable voxel server was found. The project's own bench and load test are the right source.

## 6. Deterministic derivation at load

### Takeaway
Accept outcomes (jump height, top speed, optional times) and derive per-tick integers with integer arithmetic only: closed form for a first guess, then a **monotone search on the real step function**, then a simulated check whose result is reported to the author. The repository already does this for block surfaces.

### Cited Findings
- Continuous formulas: `v0 = 2h/t`, `g = 2h/t²`, with a separate fall gravity as an option — [GDQuest jump formulas](https://www.gdquest.com/library/kinematic_jump_formulas); original talk: Kyle Pittman, "Building a Better Jump", GDC 2016 — [GDC Vault](https://gdcvault.com/play/1023148/)
- The continuous formula is inexact in a discrete simulation. Repository: designed for 1.25 blocks in 0.30 s, the real apex is "≈ 1.29 block (tested), not 1.25" (`player.rs`, `JUMP_VELOCITY`)
- Prior art for authored outcomes solved in integers, in the repository: `surface.rs` computes a cube root by integer bisection (`momentum`), simulates the rise with `apex(velocity)` using the same `damp` and gravity, and finds the velocity for a target height by binary search (`velocity_to`, `jump_velocity`)
- Minecraft's vertical recurrence is `v(n) = (v(n-1) - g) * drag`, `h(n) = h(n-1) + v(n)`; the community note says the closed computation is not exact because of floating point — [MC-273676](https://mojira.dev/MC-273676)
- Rust has exact integer square roots: `isqrt` returns the root "rounded down"; `isqrt`/`checked_isqrt` are stable and `const` since 1.84.0 — standard library source, `library/core/src/num/int_macros.rs` (l. 1921-1939, 3150), local toolchain 1.100

### Inferences

**Vertical, without drag.** With `v0 = N*g` and moves `v0, v0-g, ...`, the apex is `H = g*N*(N+1)/2`. Therefore for height `H` in `N` ticks:

`g = 2H / (N*(N+1))`, `v0 = 2H / (N+1)`.

The continuous formula overshoots by the factor `(N+1)/N`: 11 % at `N = 9` (0.3 s at 30 Hz) before drag. This explains the direction of the 1.29 measured today; drag brings it back down.

**Vertical, with drag `d`.** The step is `v' = d*v - g`. With `S_n = 1 + d + ... + d^(n-1)`:

- velocity zero at tick `N`: `v0 = g * S_N / d^N`
- height: `H = v0 * S_N - g * (S_0 + ... + S_(N-1))`

Both are linear in `g`, so `g = H / C(d, N)`. Computing `C` in `u128` fixed point is possible, but it is only a first guess. Recommended procedure:

1. Compute `g` from the drag-free formula, or take it as authored.
2. Bisect `g` so that the simulated *time to apex* is `N` ticks. Skip this if gravity is authored directly.
3. Bisect `v0` with the existing `velocity_to(target, max, apex)`: the largest velocity that does not exceed the target. `apex` is strictly increasing in `v0`, because `damp` is monotone, so the search is exact and unique.
4. Report the achieved height and ticks; refuse if the error exceeds a tolerance.

Give the simulation a **tick limit** (for example 1024): a tiny gravity with a large velocity would otherwise loop for a very long time at load.

**Authoring choice**: take `jump_height` and `gravity` as the primary fields, with `time_to_apex` as an alternative to `gravity` (exactly one of the two). Gravity is easier to share between bodies, and asking for all three over-determines the problem.

**Horizontal.** The step is `v' = damp(v, m) + a`. For a target `V`:

`a = V - damp(V, m)` makes `V` an exact fixed point.

- Check with today's constants: `V = 589`, `m = 43 780` gives `damp = 393`, `a = 196` = `WALK_ACCEL`.
- **Truncation band**: `v - floor(m*v)` is a non-decreasing staircase, so several neighbouring speeds are fixed points. From rest, the body settles on the *lowest* one, up to `1/(1-m)` units below `V`: 3 units on the ground (hence "≈ 588"), about 16 in the air, about 50 at `m = 0.98`. To settle nearest to `V`, search `a` with a simulation from rest.
- **Dead zone, an actual trap for slow creatures**: `damp` returns 0 below 8 units. At the ground momentum, any `v < 12` is damped to 0, so an acceleration under 12 never builds up. A creature authored at 33 units/tick (0.24 m/s) would get `a = 11` and move at 11 units/tick, a third of what was asked. The simulated check from rest catches it. Either refuse such speeds with a clear message or make the epsilon a function of the body.
- **Diagonals and scaled steps**: `mul_q16(accel, wish)` truncates per axis; small accelerations lose more. Simulate one diagonal direction too and check the ratio.
- **Drag from a time**: for "90 % of top speed in `n` ticks", `m^n = 0.1`; find the largest Q16 `m` with `pow(m, n) <= 0.1` by bisection, like the existing cube root. No logarithm needed.
- **Terminal fall speed**: `g / (1-d)`, then the cap. Today: 126 / 0.0134 ≈ 9 400 units/tick (2.3 blocks) before the 2-block cap, as the source comment says.

**Unit conversion at load**: parse decimals as text into integer thousandths (or accept integer thousandths). If the file format yields `f32`/`f64`, one conversion `(x * 1000).round()` on a range-checked value gives the same result on every platform (correctly rounded IEEE operations). Then `units/tick = mm/s * 4096 / (1000 * 30)`, rounded to nearest, in `i64`. Do not derive on the server and send results if the client can derive them: run the same function on the same bytes, and cover the *derived* table with a hash or a golden test.

**Compatibility rule**: ordinary bodies must give back today's constants exactly, as `surface.rs` does for ordinary ground (early return on the default). Otherwise every recorded trajectory test changes. Rounded authored values (4.31 m/s) will *not* reproduce 196/254/59 by themselves: choose the authored numbers by search, or allow an exact per-tick override used by the default body.

**Properties to test**: derived values are monotone in each input; the achieved outcome is within tolerance over the whole allowed range; no overflow at the range ends; the default body equals the constants; same result in debug and release.

### Gaps
- No published prior art was found for *integer* inversion of a jump with drag. The formulas above are this note's derivation and should be confirmed by tests.

## 7. lightyear 0.31.0: replicating an id or parameters to predicted and interpolated copies

### Takeaway
A small mutable component registered with `.replicate().predict()` is all that is needed for the owner: lightyear stores confirmed values per tick, compares with `PartialEq`, and re-applies confirmed values during replay. Remote copies receive it immediately by default, so it needs a stepwise interpolation rule once remote positions are delayed.

### Cited Findings (all from the 0.31.0 sources under `REG`)

**Registration and bounds**
- `predict()` needs `SyncComponent`: `Component<Mutability = Mutable> + Clone + PartialEq + Debug`. **An immutable component cannot be predicted** — `REG/lightyear_prediction-0.31.0/src/lib.rs` l. 54
- `app.component::<C>().predict().with_rollback_condition(f)` replaces the default `PartialEq::ne` — `lightyear_prediction-0.31.0/src/registry.rs` l. 254-258, 862-896
- `local_rollback::<C>()` rolls back a component that is not replicated; `add_resource_rollback` does it for a resource — same file, l. 1322-1332
- Replication variants: `replicate()`, `replicate_once()`, `replicate_filtered()`, `replicate_as::<T>()`, `replicate_with(rule_fns)` — `lightyear_replication-0.31.0/src/registry/replication.rs` l. 196-323

**How a server-side change reaches a predicted entity**
- On a `Predicted` entity the value goes to `ConfirmedHistory<C>`, *not* to the live component (`write_history`). Mismatches are decided later, at a completed checkpoint — `registry.rs` l. 1405-1456
- At each newly completed checkpoint, **every** predicted component of every predicted entity is compared; one mismatch rolls back all of them — `rollback.rs`, `check_rollback`
- Rollback restores each component's value at the checkpoint and discards later predicted values — `rollback.rs`, `prepare_rollback_component`
- During replay, `snap_to_confirmed_during_rollback` runs in `FixedPreUpdate` and overwrites the component when a confirmed value exists for **exactly that tick** — `predicted_history.rs` l. 482-560, `plugin.rs` l. 265-277
- Replay runs the whole `FixedMain` schedule once per tick — `rollback.rs`, `run_rollback`
- Restoring and snapping go through `write_component_with_change_detection`, so `Changed<C>` fires — same files
- The predicted history gets an entry only when the component `is_changed()` — `predicted_history.rs` l. 107-126
- A component first inserted on an already predicted entity is handled: history is seeded with "absent", then rollback inserts it — `registry.rs`, `record_confirmed`

**Limits**
- Default policy: state check, input check, `max_rollback_ticks: 20`; `maximum_predicted_ticks` can lower it. A request beyond the limit is **ignored with a warning** — `manager.rs` l. 40-71, `rollback.rs` (`do_rollback`). The repository does not override the default. At 30 Hz, 20 ticks is 667 ms.

**Interpolated copies**
- History markers for interpolation are installed only for components that have an interpolation rule — `lightyear_interpolation-0.31.0/src/registry.rs` l. 975-987
- `InterpolationFns::interpolate(f)` keeps the history and applies `f(start, end, t)` at the delayed time. With one known sample it returns the start value — `rules.rs` l. 268-294, `registry.rs` l. 541-584
- `history_only()` stores history and does not write the component, for a custom system; `disabled()` turns the work off — `rules.rs` l. 309-410
- Insertion and removal of the live component also wait for the interpolation time — `interpolate.rs` l. 289-307
- A bundle rule samples several components at shared ticks (`interpolate_bundle_with`) — `lightyear_interpolation-0.31.0/src/registry.rs`

**Current repository use**: `SimPos`, `SimVel`, `MoveState` and `MoveAbilities` are `.replicate().predict()`. Remote players are drawn at their last replicated position, without interpolation (`crates/game_client/src/net/players.rs`).

### Inferences

**Registration sketch** (not compiled):

```rust
// Appended last: components are numbered in registration order (INV-06).
app.component::<BodyState>().replicate().predict();
// Only once remote positions are interpolated: hold the value of the tick being shown.
app.interpolate_with::<BodyState>(InterpolationFns::interpolate(|start, _end, _t| start));
```

- `BodyState` = body id, current stance, wanted stance if it is not derivable from the input, and later the fixed modifier array. Integers only, so exact equality is right.
- **One component or several?** Checks and restores happen at the same checkpoint for all components, so splitting is safe for consistency. Split by change frequency: the rarely changing definition id apart from per-tick `MoveState`.
- **Keep the component present for the entity's whole life** and mutate it. Insertion and removal work but take the more complex paths above.
- **Write with `set_if_neq`** on the server. An unconditional write marks it changed each tick: replication traffic and a history entry per tick.
- **Rollback cost of a server-side change**: one rollback of the client's lead per change, for the owner only. After that, client and server agree.
- **Why the change must precede movement** in the server tick: replay writes the confirmed value of tick `T` *before* simulating `T`. If the server wrote it after its own movement in `T`, the client replays `T` with a value the server did not use.
- **Expiry by tick**: when shared `FixedUpdate` code clears an expired modifier from predicted state on both sides, both write the same value on the same tick and the check finds no mismatch.
- **Derived cache**: plain local component rebuilt on `Changed<BodyState>` *inside* `FixedUpdate`, before movement; or `local_rollback`. Building it in `Update` or in an observer outside the fixed schedule breaks replay. Recomputing in the step is simplest.
- **Lead over 20 ticks**: corrections are refused, so a player at very high latency could keep a stale parameter while its later checks are refused too. Decide between raising the limit and disconnecting; test it with a parameter change.
- **Remote copies today** get the body id immediately, and their position immediately too: consistent. The day positions become interpolated, the body id must get the step rule in the same change, or a player will visibly crouch or grow about one interpolation delay before it reaches the place where it did so.
- **Ids on the wire** must be numbered by the shared content (same content hash, or the table the server sends). Decode with `get()`, and treat an unknown id as a typed error, never as an index.
- This adds a replicated component: `PROTOCOL_VERSION` + 1, changelog and golden test, by the project's rules.

### Gaps
- Behaviour was established by reading, not by running. Three tests would confirm it: (a) a parameter changed by the server at `T` gives exactly one rollback; (b) a predicted expiry gives none; (c) a change with a lead above 20 ticks.
- docs.rs pages for 0.31.0 were not opened; the local registry holds the published sources of that version.
- bevy_replicon in use is 0.45.11 (`Cargo.lock`).

## 8. Synthesis for this project

### Takeaway
Definitions in an immutable registry, an id and stance in one predicted component, a pure resolver with engine caps, growth only when it fits, and derivation by simulation at load. Modifiers and creatures then add data, not new mechanisms.

### Cited Findings
- Each element has a direct precedent: asset reference in rollback state ([Quantum](https://doc.photonengine.com/quantum/v3/manual/assets/assets-simulation)); state shared by prediction only ([Quake III](https://raw.githubusercontent.com/id-Software/Quake-III-Arena/master/code/game/q_shared.h)); growth only when it fits ([Quake III](https://raw.githubusercontent.com/id-Software/Quake-III-Arena/master/code/game/bg_pmove.c), [Source](https://raw.githubusercontent.com/ValveSoftware/source-sdk-2013/master/src/game/shared/gamemovement.cpp)); base value apart from temporary modifiers ([GAS](https://github.com/tranek/GASDocumentation)); ranged attributes with named modifiers ([NeoForge](https://docs.neoforged.net/docs/entities/attributes/)).

### Inferences

**Suggested order of work**
1. Pass `&MovementDef` and `&BodyDef` to `step_player` and the box helpers; the default definition equals today's constants bit for bit; all current tests unchanged. No protocol change.
2. Load definitions from content, with derivation, validation and an author-facing report.
3. Add the predicted component with the body id; parameterise placement, rescue, edit reach and camera.
4. Stances (crouch, crawl) with the growth rule.
5. Modifiers with end ticks and caps.
6. Creatures, with a cell budget.

**Failure modes to write as tests first**
- Growing beside a one-block wall, under a ceiling, next to an unloaded chunk, at the world border.
- Crouch pressed and released in the same tick; stance change on the tick of a jump, a step-up or a landing.
- Two modifiers from one source; more than the capacity; two modifiers added in opposite order on the two sides.
- A modifier expiring during a rollback window.
- A pack with drag 1.0, gravity 0, a very slow creature (dead zone), a huge body, maximum modifiers.
- A saved player whose body no longer exists, or became larger, after a pack update.
- An unknown body id received by the client.

**Main risks, in order**: growth into walls (exploit); a constant left behind in one of the callers of `PLAYER_HALF_WIDTH` / `PLAYER_HEIGHT` / `EYE_HEIGHT` / `player_aabb` (present in `game_sim`, `game_server` and `game_client`), so that client and server disagree; the dead zone of slow bodies; resolved values that depend on insertion order.

### Gaps
- Suggested numeric limits (section 5) are starting points and need the project's own benchmarks.
