---
name: add-gameplay-system
description: Use when adding or changing a gameplay mechanic, component, system or plugin (movement, physics, combat, cooldown, buff, NPC AI, game rule), or when client prediction and server desync. Covers where the code lives (game_sim, game_server, game_client), deterministic FixedUpdate systems, seeded RNG, Tick, headless App tests.
---

# Add a gameplay system

Architecture reference: `docs/ARCHITECTURE.md`. Local rules: `crates/game_sim/AGENTS.md`. The Bevy API names quoted here are from 0.20: check them in the docs for that version, because Bevy renames things often (Event/Message, `DespawnOnExit`...).

## 0. Fit the cost model first (ADR 0029, INV-30)

Servers target 100 players with ease and 1000 as the goal. Before writing a mechanic, write down what its server cost grows with: it must be player activity (players, their actions, what they observe), never the size of the loaded world.

- **No periodic sweep** over loaded blocks, chunks or block entities to make the world evolve (no "random ticks").
- **A process that lasts** (growth, spoilage, firing, cooling, decay) stores its start tick (or its last evaluated state and tick) and is computed from the elapsed ticks when a player observes it, interacts with it, or its chunk loads (catch-up). The catch-up is a pure function of (stored state, elapsed ticks, seed, climate at that position): same inputs, same result, whatever the number of evaluations. Test it: evaluating once after N ticks equals evaluating at every step in between (proptest). Bound it too: a capped number of steps and a cap on the elapsed time it replays, so a chunk loaded after a year costs the same as one loaded after a day.
- **Block updates** (falling soil, collapses, spreading) are triggered by an event (a neighbour changed, a block was placed), propagate through a bounded queue with a per-tick budget, and never poll.
- **Climate and seasons** are pure functions of position, seed and world time, never stored state advanced every tick.
- What a mechanic sends to clients counts against the per-player bandwidth budget (ADR 0003, 0014): state that only changes when observed is sent when observed.

If a mechanic cannot fit these rules, stop and ask: it needs a design decision (ADR), not a workaround.

## 1. Choose where the code lives

| If the logic... | It goes in | Examples |
|---|---|---|
| must be **predicted** by the client to feel instant, and depends only on inputs and replicated state | `game_sim` | movement, jump, collision with voxels, local cooldown animation |
| decides an outcome the client must not be able to influence or anticipate | `game_server` | final damage, drops, random reward roll, mob spawning, AI, the authoritative catch-up of lasting processes |
| is purely visual | `game_client` | particles, sounds, interpolation, UI |

When in doubt: server only. Moving logic to `game_sim` later to predict it is easy. The reverse often reveals a vulnerability.

## 2. Components and resources

1. Data only, small and focused: `#[derive(Component, Debug, Clone, PartialEq)]`.
2. Our newtypes for identifiers and quantities (`Tick`, `PlayerId`, `SubBlockPos`).
3. If the component must be replicated, predicted or interpolated, register it in `game_net` (skill `netcode-prediction`). Check that it contains nothing private, because it will be sent to every client that sees the entity.
4. Cooldowns are counted in **ticks** (`ready_at: Tick`), not in floating-point seconds or `Instant`.

## 3. Write the system (deterministic)

`game_sim` rules, partly enforced by `crates/game_sim/clippy.toml`:

- Time: `Res<Time<Fixed>>` (constant `dt`) and the `Tick` resource. Never `Instant::now()`, `SystemTime`, or `Time<Real>`.
- Randomness: a seeded `SimRng` resource (planned: add it with the first system that needs it, seeded from the world seed and the tick). Never `rand::thread_rng()`. On the server only, a non-shared RNG is acceptable if the result is not predicted.
- Iteration order: the order of a `Query` is not guaranteed to be stable. If the order affects the result (two entities targeting the same cell), sort by stable identifier before processing.
- Collections: `BTreeMap`/`BTreeSet`, or a sorted `Vec`. No std `HashMap`/`HashSet`.
- Numbers: `i32` fixed point, 1/4096 of a block (ADR 0007). `sin`/`cos`/`powf`/`exp`/`mul_add` are refused by clippy: their last bits vary by platform. Use the integer sine table (`physics/trig.rs`).
- No I/O, no networking, no expensive logging. No `unwrap`: the system returns `Result`.

Skeleton:

```rust
fn apply_drift(mut players: Query<'_, '_, (&PlayerInput, &mut SimPos, &mut SimVel)>) {
    for (input, mut pos, mut vel) in &mut players {
        // 1/4096 of a block per tick, integers only (ADR 0007).
        let dz = if input.0.pressed(MoveInput::FORWARD) { -DRIFT } else { 0 };
        vel.0 = SubBlockPos { x: 0, y: 0, z: dz };
        pos.0.z = pos.0.z.saturating_add(dz);
    }
}
```

## 4. Register in the plugin, with an explicit order

```rust
// your_mechanic.rs, then `.add_plugins(your_mechanic::plugin)` in `SimCorePlugin` (src/lib.rs)
pub(crate) fn plugin(app: &mut App) {
    app.add_systems(FixedUpdate, apply_drift.in_set(crate::SimSet::Movement));
}
```

- Every system belongs to a `SimSet`. The sets (`Input`, `Movement`) are chained once, in `SimCorePlugin`: a new set goes there.
- Bevy 0.20 introduces "weak" ordering (`chain_weak`, `before_weak`, `after_weak`), and some built-in schedules use it. If your system depends on another one without a data access conflict, add an explicit `.after(...)`.
- `Commands` (spawn, insert) are only applied at the next sync point. A system later in the same tick does not necessarily see them.
- `Query::single()` returns a `Result`: handle the missing and duplicate cases.

## 5. Server side: wire up the intents

If the mechanic is triggered by a player action, the intent arrives through a message validated by `game_server` (skill `add-network-message`, checklist `server-authority-review`), then feeds the state or the events that the `game_sim` system reads. The simulation system never reads a network message directly.

## 6. Tests (mandatory)

Tests on a headless App, in a `#[cfg(test)]` module: `crate::test_app::sim_app()` is private to the crate, one `update()` = one tick, and it holds the `Blocks` without which `SimSet::Movement` does not run.

```rust
#[test]
fn walking_forward_moves_along_minus_z() {
    let mut app = sim_app();
    app.insert_resource(floor_world()); // of `physics::player::tests`
    let player = app.world_mut().spawn(player_bundle(SubBlockPos::default())).id();
    let input = MoveInput { buttons: MoveInput::FORWARD, ..default() };
    app.world_mut().entity_mut(player).insert(PlayerInput(input));
    for _ in 0..30 { app.update(); }
    assert!(app.world().get::<SimPos>(player).unwrap().0.z < 0); // yaw 0 looks to -Z
}
```

Always test:
- **Nominal case and edge cases** (cooldown not ready yet, dead target, maximum value).
- **Determinism**: run the same scenario twice (same inputs, same seed, N ticks) and compare the full final state. This test catches most future mispredictions.
- **Order**: in CI, run the tests with several schedule shuffle seeds. `test_app::sim_app_shuffled(seed)` builds the app with one. A test that breaks under shuffling reveals an implicit order dependency: add the explicit order.
- **At scale**: a mechanic whose cost grows with players or activity gets a load scenario in `config/load-test/` whose `requires` names the server counter that proves it ran (`crates/game_bots/AGENTS.md`). One that a command can start needs only that file (`flow.ron` is the example). Running it is the owner's decision (it takes most of the CPU).
- Properties (proptest) for extracted pure functions (damage formulas, collisions).

Commands:

```sh
cargo nextest run -p game_sim
cargo nextest run -p game_sim movement::     # a group of tests
cargo clippy -p game_sim --all-targets -- -D warnings
```

## Pitfalls

- Server-only logic placed in `game_sim`: the client predicts it with incomplete data, hence constant corrections.
- Cooldown accumulated in `f32` seconds: it drifts. Use integer ticks.
- System added in `Update` instead of `FixedUpdate`: it depends on the framerate and breaks determinism.
- `Local<T>` or `static` holding hidden state: invisible to replication and rollback. Put the state in components or resources.
- `LogPlugin` can only be registered once per process: do not add it in test Apps (`MinimalPlugins` does not include it).
- Naming from old Bevy versions copied from a tutorial (`StateScoped`, `EventReader` depending on the case): check the 0.20 docs.
