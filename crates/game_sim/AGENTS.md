# game_sim: local rules

Shared simulation: the server runs it to be authoritative, the client runs it to predict the local player. A divergence between the two shows up as visible corrections (rubber-banding).

- **Determinism**: same state + same inputs + same seed = same next state.
  - No `Instant::now`/`SystemTime::now`, no std `HashMap`/`HashSet`, no transcendental float functions (`sin`, `cos`, `atan2`, `powf`, `exp`, `ln`…, and `mul_add`): their result depends on the platform's libm. `sqrt` remains allowed (exact IEEE rounding). These rules are enforced by `crates/game_sim/clippy.toml` (`disallowed-methods`/`disallowed-types`).
  - The world as seen by the simulation is the `VoxelWorld` resource: `block()` returns `None` for an unloaded chunk, which means "unknown", never "air".
  - Time is the `Tick` and the fixed `dt` of `Time<Fixed>`. Randomness will come from a seeded RNG resource (`SimRng`, ChaCha, planned) and never from `thread_rng`.
  - Iterate in a stable order (sorted by identifier) when the order affects the result.
- Units: positions in 1/4096 of a block, velocities in 1/4096 of a block **per tick**, factors in Q16. The constants in `player.rs` are expressed per tick at 30 Hz: changing `TICK_HZ` requires rederiving all of them. Drag on the absolute value (`>> 16` on a negative value stays stuck at −1). Direction from yaw: `trig::sin_q16`/`cos_q16`, never `f32::sin`.
- Movement logic lives in pure functions (`move_aabb`, `step_player`); ECS systems only copy components into `PlayerState` and back. Any state that affects the next tick (coyote, jump buffer, `prev_buttons`) is in `MoveState`, never in a `Local`.
- All gameplay systems run in `FixedUpdate`, grouped in `SystemSet`s (`SimSet::Input`, `SimSet::Movement`, `SimSet::Combat`, …). Ordering is **explicit** (`.chain()`, `.after()`). Bevy 0.20 uses "weak" ordering in some built-in schedules.
- No network, rendering, I/O or database here: `game_net`, `game_server` and `game_client` plug into it through plugins.
- **Block properties**: they come from the `Blocks` resource (a `BlockRegistry` from `game_voxel`), never from hard-coded ids or properties. `SimPlugin` does not insert it: the application provides it (content loaded or received from the server), tests use `test_app::test_registry()`. Pure functions (`move_aabb`, `step_player`, `try_edit`) receive the registry as an explicit parameter; systems read `Res<Blocks>`.
- Block edits: all rules (`SOLID` support, free cell = air, chunk loaded, inside the world, player inside, `BREAKABLE`, known and `PLACEABLE` id, cooldown in ticks) go through `edit::try_edit`, a pure function called identically by client prediction and by the server. Do not duplicate these rules elsewhere. Range and line of sight are **not** in it: the caller checks them (the server from the server-side eye); only the shared constants `EYE_HEIGHT` and `EDIT_REACH` live here. The `Edit` type is the protocol one (`game_protocol::Edit`), re-exported: the client predicts exactly what it sends.
- Logic that must **not** be predicted (loot, final damage, economy) goes in `game_server`, not here.
- A system can return `Result`, and that is preferable to `unwrap`. `Query::single()` returns a `Result`: handle the empty case.
- **Tick**: `SimPlugin` is a plugin group; `LocalTickPlugin` advances `Tick` in `FixedFirst`. When lightyear drives time (ADR 0002 amended), `game_net` adds `SimPlugin.build().disable::<LocalTickPlugin>()` and copies `LocalTimeline` into `Tick`. `TICK_DURATION` is derived from `TICK_HZ`.
- Tests: headless App via `test_app::sim_app()` (`MinimalPlugins` + `SimPlugin`, `TimeUpdateStrategy::FixedTimesteps(1)`: one `app.update()` = exactly one tick), N calls to `app.update()`, assertions on the state. Also check ordering with `test_app::sim_app_shuffled(seed)` over several seeds (Bevy `debug` feature, enabled as a dev-dependency).

Procedure: skill `add-gameplay-system`.
