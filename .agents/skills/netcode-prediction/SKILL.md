---
name: netcode-prediction
description: Use when adding a replicated, predicted or interpolated component, tuning interpolation or input delay, fixing rubber-banding, stutter or desync, or working on game_net and replication. Covers lightyear 0.31 prediction, reconciliation, input replay, correction smoothing, misprediction diagnosis, bandwidth, latency tests.
---

# Prediction, reconciliation, interpolation

Decision: `docs/adr/0003-networking-stack.md` (lightyear 0.31). Concepts: `docs/GLOSSARY.md`.
**The docs.rs documentation for lightyear 0.31 was not generated** (the latest online docs are for 0.30.1). Check API names with `cargo doc -p lightyear --open` or in the lightyear repository examples at the 0.31 tag. Notes and method: `references/lightyear-notes.md`.

## 1. The model (keep it in mind)

1. The client samples the input every tick, sends it (unreliable, with the last N inputs to cover losses) and applies it **immediately** to the local player with the `game_sim` code (prediction).
2. The server applies the input of tick N at tick N (jitter buffer of a few ticks). A missing input is replaced by the last known one.
3. The server replicates the authoritative state with the last processed input tick.
4. The client receives the state of tick N, goes back to that state (rollback), replays its inputs N+1… up to the present and compares the result with its prediction. If the prediction was right, nothing visibly changes.

lightyear 0.31 specifics (checked in its sources, ADR 0002 and 0003 amended):
- **lightyear owns the tick**: `LocalTimeline` advances in `FixedFirst`, including during a rollback, and can jump during a resynchronization. `game_net` copies its value into `game_sim::Tick`; `SimPlugin` does not advance its own tick when lightyear drives it. `tick_duration` is derived from `TICK_HZ` (30 Hz; lightyear's default is 60 Hz), so all its settings counted in ticks last twice as long.
- **Inputs**: `MoveInput` goes through `InputPlugin::<MoveAction>` (its transparent wrapper; `ActionState`), copied into `PlayerInput`. **Always** register `authorize_controlled_targets` (otherwise a client can control another client's entity).
- **Mispredictions**: compared with `PartialEq` by default, exact on our integer components (`SimPos`, `SimVel`, `MoveState`).
- **Pre-game**: no built-in phase; our phases, `LinkPhase` on the server and `ClientPhase` on the client (content hash, registry snapshot, `Ready`) comes before the player is created (ADR 0012 amended).
5. Other players are not predicted: the client draws them about 100 ms in the past, between two received states (`game_client/src/net/players/smoothing.rs`). lightyear's own `interpolation` feature stays off (ADR 0003, amendment of 2026-12-25: it changes the ids on the wire and writes into the component).

Lag compensation is not written (there is no combat yet): to validate a hit, the server would rewind the targets to the moment the client was seeing, within a capped window.

## 2. What to predict, what to interpolate?

| Entity or data | Mode | Why |
|---|---|---|
| Local player's position, velocity and movement state | **predicted** | control responsiveness |
| Local cooldowns, spell cast animation | predicted (visual), confirmed by the server | responsiveness |
| Other players, NPCs, mobs | **interpolated** when drawn (`smoothing.rs`; `SimPos` stays what the server sent) | smoothness, no costly rollback on hundreds of entities |
| Damage, death, loot, inventory | **never predicted**: wait for the server | otherwise we display wrong things ("do not kill a character on the client before confirmation") |
| Block edit by the local player | predicted, with cancellation if the server refuses; carries its tick, and the server applies it once it has simulated that tick (ADR 0070) | building responsiveness, the same state on both sides |

In an MMO, most entities are only interpolated. Rolling back everyone costs a lot and gains little.

## 3. Procedure: make a component predicted or interpolated

1. The component is defined in `game_sim` (shared). It implements the traits required by the library (serde, `PartialEq` for misprediction detection).
2. The system that modifies it runs in `FixedUpdate` in `game_sim` and depends only on inputs and replicated state (skill `add-gameplay-system`).
3. In `game_net`, register the component for replication, predicted if the table says so. Check the lightyear methods in the local docs.
4. For interpolation, add the value to the client's buffer (`Body` in `smoothing.rs`), never lightyear's interpolation: mix a position or a velocity, take the short way round for a heading. For discrete data (movement state), no interpolation: switch at its tick. What is drawn reads `OtherPlayer::drawn`; the simulation and the prediction read the replicated component.
5. Visual correction: the logical state is corrected immediately, but **the display** (the model's `Transform`) converges to it over a few frames, without teleporting for small errors. Above a threshold (legitimate teleport), snap directly. The local player has it: `game_client/src/player/correction.rs`, never lightyear's float correction.
6. Quantization: the server and the client simulate on identical quantized values (ADR 0004), otherwise each reception produces a micro-correction.

## 4. Diagnosing mispredictions (rubber-banding)

Instrument first: corrections per second counter and average error magnitude, shown in a debug overlay. Then look in this order:

1. **Non-determinism in `game_sim`**: clock, RNG, iteration order, `HashMap`, framerate dependency (system in `Update`). The determinism test (same scenario replayed twice) must pass.
2. **Server-only logic that modifies a predicted component**: for example a slowdown applied only on the server. Either replicate it and also simulate it on the client, or do not predict that component.
3. **Different inputs**: the client predicts with a different voxel world state (chunk not received yet, edit not applied) and the collision diverges. What a client predicts between ticks (an edit) names its tick, or the server applies it to an earlier state.
4. **Quantization** applied on one side only.
5. **Offset ticks**: input applied at the wrong tick (check the library's tick synchronization, the input delay).
6. Collisions with interpolated entities: they are in the past on the client, which gives an unavoidable divergence. Mitigate it by not blocking local movement on interpolated entities.

Never "fix" by ignoring the server state or by increasing the correction tolerance indefinitely.

## 5. Bandwidth

- The replicon default (resend all unacknowledged mutations every tick) does not scale: a new replicated entity goes through `game_server`'s `player_interest` (grid of chunk columns, radius, nearest first) and the per-client bandwidth cap (lightyear's priority accumulator).
- Indicative priorities: local player and group very high, nearby combatants high, idle and distant entities low. Each entity accumulates priority as long as it is not sent, which prevents starvation.
- Send rate decreasing with distance (every tick, then every 2 to 4 ticks).
- Measure bytes per client per second with a bot test (skill `testing-strategy`).

## 6. Tests

- Client + server integration in the same process, over an in-memory transport: a client input produces the same state on both sides after N ticks.
- Under degraded conditions (100 and 200 ms RTT, ±20 ms jitter, 1 to 10 % loss): the prediction error stays bounded and the number of corrections per second stays under a threshold. In process: lightyear's conditioner (`LinkConditionerConfig`), as in `crates/game_client/src/net/tests/conditions.rs` (step N9: the prediction comes to rest on the server's state, no edit is lost). It conditions the **receiving** side (`Link::recv.conditioner`: put one on each end), on the **wall clock** (so `Game::condition_links` also makes each step last a tick of real time), with the thread RNG (**cannot be seeded**: assert what holds for every draw, within a step budget whose failure probability is stated). Manual runs: `tc netem` (Linux), clumsy (Windows). See the skill `testing-strategy`.
- `game_sim` determinism test (replay): it is the best insurance against mispredictions.

```sh
cargo nextest run -p game_sim deterministic
cargo nextest run -p game_sim --test snapshot_determinism
cargo nextest run -p game_server --test connection
```

## Pitfalls

- Predicting remote entities: costly and wrong most of the time.
- Putting prediction state in `Local<T>` or static variables: rollback does not restore them.
- Displaying the corrected logical state directly: stutter on every correction. The display must be smoothed.
- Interpolation delay too short: entities jump on every lost packet. Too long: everything feels late. It is the client setting `other_players.delay_ms`; it must cover the longest time between two updates.
- Copying an API from an earlier lightyear version (it was rebuilt on replicon and aeronet): check against the exact version.
