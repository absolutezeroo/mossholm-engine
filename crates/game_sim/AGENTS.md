# game_sim: local rules

Shared simulation: the server runs it to be authoritative, the client runs it to predict the local
player. A divergence between the two shows up as visible corrections (rubber-banding). This file
holds the crate's **rules**. How each module works, and the tests that pin it, is in its `//!` doc
and in [`DESIGN.md`](DESIGN.md): read the section of the module you change first (it is not loaded
automatically), and update it in the same commit when the behaviour changes.

Tests: `cargo nextest run -p game_sim`; a headless App is `test_app::sim_app()` (one
`app.update()` = exactly one tick), ordering is checked with `test_app::sim_app_shuffled(seed)`
over several seeds. Procedure: skill `add-gameplay-system`. Bench (divan): `cargo bench -p game_sim
--bench step_player`, before and after a change of what a player's step reads.

## Determinism (INV-05, ADR 0007)

- Same state + same inputs + same seed = same next state.
- No `Instant::now`/`SystemTime::now`, no `HashMap`/`HashSet` (std's, `bevy::platform`'s,
  `EntityHashMap`; the one exception is `world/chunks.rs`, looked up, and walked only sorted), no transcendental float functions (`sin`, `cos`, `atan2`, `powf`, `exp`,
  `ln`…, under std's or `bevy::math::ops`' name, and `mul_add`): their result depends on the
  platform's libm. `sqrt` remains allowed (exact IEEE rounding). These rules are enforced by
  `crates/game_sim/clippy.toml` (`disallowed-methods`/`disallowed-types`), and by the same lists
  in `game_voxel` and `game_worldgen`: change the three together.
- Time is the `Tick` and the fixed `dt` of `Time<Fixed>`. Randomness will come from a seeded RNG
  resource (`SimRng`, ChaCha, planned), never from `thread_rng`.
- Iterate in a stable order (sorted by identifier) when the order affects the result.
- `tests/golden_trajectory.rs` pins scripted bodies on every OS: its goldens move only with an
  intended change of how bodies move, reviewed by a human, and with a new `PROTOCOL_VERSION`
  (`MOVEMENTS` in that file). A new way to move gets its leg
  (`tests/support/course.rs`), which the bench `step_player` then measures too.
- Units: positions in 1/4096 of a block, velocities in 1/4096 of a block **per tick**, factors in
  Q16. The constants in `player.rs` are per tick at 30 Hz: changing `TICK_HZ` requires rederiving
  all of them. Drag on the absolute value (`>> 16` on a negative value stays stuck at −1).
  Direction from yaw: `trig::sin_q16`/`cos_q16`, never `f32::sin`.

## What belongs here

- No network, rendering, I/O or database: `game_net`, `game_server` and `game_client` plug into
  it through plugins.
- Logic that must **not** be predicted (loot, final damage, economy) goes in `game_server`.
- Cost model (ADR 0029, INV-30): no system here steps every loaded block or block entity. A
  lasting process (growth, spoilage, cooling) is a pure catch-up function of its stored state and
  the elapsed ticks; it may live here when the client must compute the same result, called by
  the server when the process is observed or its chunk loads.

## The world and blocks

- `VoxelWorld::block()` returns `None` for an unloaded chunk: "unknown", never "air". Every write
  goes through `set_block`/`set_cell`/`write_cell`/`set_fluid` (`Arc::make_mut`): never add a path that mutates a shared
  chunk in place.
- A move touching an unknown cell freezes the player; a cell outside the world (`is_in_world`) is
  solid, a border wall, never unknown (ADR 0026 amendment).
- Block properties come from the `Blocks` resource, never from hard-coded ids or properties.
  Pure functions (`move_aabb`, `step_player`, `try_edit`) receive the registry as a parameter;
  systems read `Res<Blocks>`. `SimPlugin` does not insert it: a new system reading `Blocks` goes
  in a gated set or gets `run_if(resource_exists::<Blocks>)`.

## Movement

- Movement logic lives in pure functions (`move_aabb`, `step_player`); ECS systems only copy
  components into `PlayerState` and back. Any state that affects the next tick (coyote, jump
  buffer, `prev_buttons`) is in `MoveState`, never in a `Local`.
- A movement function reads the box, the speeds and the timers from the `BodyMotion` it is given
  (ADR 0055), never from the constants of `player.rs`: those are the engine's own body's. A new
  value gets its change in `every_value_of_a_body_moves_it`. Outside `physics/`, in every crate,
  what measures a player (box, eyes, reach, speeds) asks `Bodies::of` with the player's
  `BodyState`: never a constant, nor `BodyMotion::DEFAULT` outside tests.
- Movement, `overlaps_solid` and the server's placement of a player share one collision rule
  (`block_collides`).
- Fly and noclip (ADR 0026, ADR 0031): a mode bit is honoured only with the server-granted,
  replicated `MoveAbilities` (noclip also only while flying), otherwise cleared before anything
  reads it. The requested fly speed level is never trusted: only the grant caps it. Fly speeds
  are sim constants, never server settings (INV-22). A larger level or factor must keep the
  per-tick displacement within what `move_aabb` sweeps cheaply (update the bounds proptest).
- Noclip: the world's border still stops, an unloaded cell still freezes (never outrun
  generation).
- What a floor does to a walker (ADR 0051) is read by `surface_at` alone, never reimplemented; a
  floor in an unloaded chunk freezes the player, never counts as ordinary ground. The constants
  of `player.rs` are ordinary ground's, and `physics/surface.rs` derives the others from them in
  integers: ordinary ground must give them back exactly.
- What a fluid does to a body is read by `fluid_contact` alone, from the fluid layer: never compute
  a flow here, never take an unloaded cell for dry. Its speeds are the pack's, reached exactly.
- `player_bundle` holds a default `MoveAbilities` (no flight): replace it with `insert` after
  spawning, never in the same bundle (duplicate component panic).

## Edits (ADR 0033, ADR 0035, ADR 0041)

- All edit rules go through `edit::try_edit`, a pure function called identically by client
  prediction and by the server. Do not duplicate these rules elsewhere. Range and line of sight
  are **not** in it: the caller checks them (the server from the server-side eye); its
  eyes and reach are its body's (`BodyMotion`).
- The `Edit` type is the protocol one (`game_protocol::Edit`), re-exported: the client predicts
  exactly what it sends.
- `placement_state` is the only author of a placed block's state: pure, integers only; its output
  is always a state of the requested block.
- An aim's hit off the aimed state's selection is `EditError::TargetChanged`, never a redirect.
- An edit never leaves a player inside a shape: the state written, a neighbour's corner or
  connected arm, a gate closing (`ObstructedByPlayer`). The one exception is a block the server
  breaks by itself (its support lost, a collapse): it always goes, even if a neighbour's shape
  then closes on a player, who walks out of it (`leaves_a_block_it_already_overlaps`).
- A new rule in the placement resolver gets its `PlaceStep`; an observer never changes the result.
- An edit writes a list of cells, whole or not at all (ADR 0056): a rule reads the world as it
  will be (`edit/writes.rs`), and a block's state changes in all its parts by `change_whole`.

## Schedule and systems

- All gameplay systems run in `FixedUpdate`, grouped in `SystemSet`s (`SimSet`; a new set is
  added with its systems). Ordering is **explicit** (`.chain()`, `.after()`): Bevy 0.20 uses
  "weak" ordering in some built-in schedules. No ambiguity between our systems (`ambiguities`,
  `src/ambiguity.rs`; the server's `tests/schedule.rs`).
- A system can return `Result`, and that is preferable to `unwrap`. `Query::single()` returns a
  `Result`: handle the empty case.

## Where to look

| Area | Code | `DESIGN.md` section |
|---|---|---|
| Determinism lints, fixed-point trig | `clippy.toml`, `src/physics/trig.rs` | Determinism |
| `VoxelWorld`, two-part cells, `Blocks` | `src/world.rs`, `src/world/chunks.rs` | The world |
| Units, collision, step-up, ground snap, fly, noclip, swimming | `src/physics/` | Movement and physics |
| Edit rules, placement resolver, traces, interact | `src/edit.rs`, `src/edit/` | Edits |
| Placed state | `src/placement.rs` | Edits |
| Stages of a block that changes with time | `src/timed.rs` | Time |
| What hour it is | `src/day.rs` | Time |
| Gauges: a value as time passes, what a player is doing (ADR 0086) | `src/gauges.rs` | Time |
| Statuses: what lasts on a body, and changes how it moves (ADR 0086) | `src/physics/statuses.rs` | Time, "Statuses" |
| What a body touches, how far it fell (ADR 0086) | `src/physics/touch.rs` | Time, "Touching and falling" |
| Stacks lying in the world, their motion (ADR 0091) | `src/physics/lying.rs` | Movement and physics |
| Who a blow strikes, for the server and for the client's button (ADR 0101) | `src/strike.rs` | Time, "Who a blow strikes" |
| The way of what flies (ADR 0106) | `src/flight.rs` | Movement and physics, "What flies" |
| What a block draws or pushes away, and where such blocks are (ADR 0093) | `src/physics/fields.rs`, `src/world/fields.rs` | Movement and physics, "Fields" |
| Mining time and harvest (its `//!`) | `src/mining.rs` | - |
| Tick, system sets, ambiguity check, test apps | `src/lib.rs`, `src/ambiguity.rs`, `src/test_app.rs` | Schedule, plugins and tests |
| Client registry from the snapshot | `tests/snapshot_determinism.rs` | Schedule, plugins and tests |
| Players' looks | `src/appearance.rs` | Players' looks |
