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
2. Our newtypes for identifiers and quantities (`Tick`, `PlayerId`, `Health(u32)`).
3. If the component must be replicated, predicted or interpolated, register it in `game_net` (skill `netcode-prediction`). Check that it contains nothing private, because it will be sent to every client that sees the entity.
4. Cooldowns are counted in **ticks** (`ready_at: Tick`), not in floating-point seconds or `Instant`.

## 3. Write the system (deterministic)

`game_sim` rules, partly enforced by `crates/game_sim/clippy.toml`:

- Time: `Res<Time<Fixed>>` (constant `dt`) and the `Tick` resource. Never `Instant::now()`, `SystemTime`, or `Time<Real>`.
- Randomness: the `SimRng` resource (ChaCha, seeded from the world seed and the tick). Never `rand::thread_rng()`. On the server only, a non-shared RNG is acceptable if the result is not predicted.
- Iteration order: the order of a `Query` is not guaranteed to be stable. If the order affects the result (two entities targeting the same cell), sort by stable identifier before processing.
- Collections: `BTreeMap`/`BTreeSet`, or a sorted `Vec`. No std `HashMap`/`HashSet`.
- Floats: same operations in the same order on client and server. Avoid `sin`/`cos`/`powf` in predicted state logic if a table or an approximation is enough: their precision can vary by platform. The server remains the arbiter anyway.
- No I/O, no networking, no expensive logging. No `unwrap`: the system returns `Result`.

Skeleton:

```rust
pub fn apply_movement(
    tick: Res<Tick>,
    time: Res<Time<Fixed>>,
    mut q: Query<(&PlayerInputState, &mut SimPosition, &mut SimVelocity)>,
) -> Result {
    let dt = time.delta_secs();
    for (input, mut pos, mut vel) in &mut q {
        vel.0 = input.wish_dir() * MOVE_SPEED;
        pos.0 += vel.0 * dt;
    }
    Ok(())
}
```

## 4. Register in the plugin, with an explicit order

```rust
impl Plugin for SimPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(FixedUpdate, (SimSet::Input, SimSet::Movement, SimSet::Combat).chain())
           .add_systems(FixedUpdate, apply_movement.in_set(SimSet::Movement));
    }
}
```

- Every system belongs to a `SimSet`. The order between sets is fixed by `configure_sets(...).chain()`.
- Bevy 0.20 introduces "weak" ordering (`chain_weak`, `before_weak`, `after_weak`), and some built-in schedules use it. If your system depends on another one without a data access conflict, add an explicit `.after(...)`.
- `Commands` (spawn, insert) are only applied at the next sync point. A system later in the same tick does not necessarily see them.
- `Query::single()` returns a `Result`: handle the missing and duplicate cases.

## 5. Server side: wire up the intents

If the mechanic is triggered by a player action, the intent arrives through a message validated by `game_server` (skill `add-network-message`, checklist `server-authority-review`), then feeds the state or the events that the `game_sim` system reads. The simulation system never reads a network message directly.

## 6. Tests (mandatory)

Tests on a headless App, in `crates/game_sim/tests/` or in a `#[cfg(test)]` module:

```rust
fn sim_app() -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)          // no window, no rendering
       .add_plugins(SimPlugin)
       .insert_resource(SimRng::from_seed(42));
    // Advance time by exactly one fixed step per update:
    // TimeUpdateStrategy::ManualDuration(dt) (check the name in 0.20).
    app
}

#[test]
fn player_moves_forward_one_tick() {
    let mut app = sim_app();
    let e = app.world_mut().spawn((SimPosition::ZERO, SimVelocity::ZERO, PlayerInputState::forward())).id();
    app.update();
    assert!(app.world().get::<SimPosition>(e).unwrap().0.z > 0.0);
}
```

Always test:
- **Nominal case and edge cases** (cooldown not ready yet, dead target, maximum value).
- **Determinism**: run the same scenario twice (same inputs, same seed, N ticks) and compare the full final state. This test catches most future mispredictions.
- **Order**: in CI, run the tests with several schedule shuffle seeds. This is Bevy 0.20's `debug` feature with the `shuffle_seed` field of `ScheduleBuildSettings`. A test that breaks under shuffling reveals an implicit order dependency: add the explicit order.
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
