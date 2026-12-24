---
status: Accepted (2026-12-23)
date: 2026-12-07
decision-makers: project owner
---

# ADR-0002: Authoritative server, fixed-step simulation at 30 Hz

## Context and problem statement

In an MMO, a modified client can send anything. We also need to choose a simulation rate compatible with RPG-style combat (melee, ranged) and with the CPU cost of hundreds of players on a single machine.

## Decision drivers

- Security: never trust the client.
- Perceived responsiveness: prediction hides latency.
- CPU cost per tick and bandwidth.
- Simplicity.

## Considered options

1. Client authoritative over its own movement, with the server checking plausibility (Minecraft model).
2. **Server authoritative over everything, inputs-only for movement, client prediction of the local player.**
3. Peer-to-peer deterministic lockstep.

Rates considered: 20 Hz (Minecraft reference, not verified), **30 Hz** (Veloren: `const TPS: u64 = 30`), 64 Hz (bevy_replicon default), 128 Hz (competitive FPS such as VALORANT).

## Decision

Chosen option: **2 at 30 Hz**.
- The server simulates `game_sim` in `FixedUpdate` with `Time<Fixed>` set to 30 Hz (the networking libraries' default is 64 Hz: **to be overridden explicitly**).
- The client sends tick-numbered inputs (unreliable, redundant) and validated intents (reliable).
- Send rate: every tick for nearby entities, every 2 to 4 ticks for distant entities (priority accumulator, ADR 0003).

> Summary: in the context of a non-competitive voxel MMORPG, facing cheating and server cost, we choose an authoritative server at 30 Hz with local prediction to get security and responsiveness, accepting the cost of reconciliation and of a strictly deterministic shared simulation.

### Consequences

- `game_sim` must be deterministic (INV-05): that is the price of prediction without constant corrections.
- Systematic server-side validation of every intent: reach, line of sight, cooldowns measured in ticks, rate (INV-02).
- `Tick(u32)`: at 30 Hz, the counter overflows after about 4.5 years of continuous operation. Acceptable, but comparisons use `wrapping_sub` if we want to be robust.
- Overload: when the tick budget is exceeded, we prefer a controlled slowdown (TiDi-style) to a growing queue of ticks. The mechanism remains to be designed when the need arises.
- Timers that players compare with a real clock (auctions, events) use the server-side wall clock, not ticks.
- The gameplay constants of `game_sim` (gravity, drag, acceleration, jump speed, cooldowns, coyote time) are expressed **per tick** (ADR 0007). Changing the 30 Hz forces all of them to be re-derived: a drag `d` becomes `d^(30/H)`, an acceleration in blocks/tick² is multiplied by `(30/H)²`. (Added on 2026-12-07.)

### Confirmation

- "Tick duration" metric (p50, p99) exposed by the server. Budget: p99 < 50% of 33 ms under the target load.
- Replay test: the same recording of inputs produces the same final state.
- Reconsider if combat needs a hit precision that 30 Hz does not allow (measured with bots and netem).

## Amendment (2026-12-07): lightyear owns the tick, `game_sim::Tick` is a copy of it

> Direction approved by the owner on 2026-12-07: they asked for the server, networking and procedural generation, and trust the research (`reports/Network server and procedural generation.md`). Accepted on 2026-12-23.

Finding, read in the lightyear source code at tag `0.31.0` (verified on 2026-12-07):
- lightyear keeps its own counter in the `LocalTimeline` resource; it increments it in `FixedFirst` (`TimelineSystems::IncrementLocal`) "*including during rollback*" and sets the step of `Time<Fixed>` itself (`TimelinePlugin`).
- During a clock resynchronisation, the tick can **jump** by several units (`LocalTimelineShift`, "*a whole-tick discontinuity*").
- A rollback replays the whole `FixedMain` schedule (at most `max_rollback_ticks = 20` by default).
- The default step of `ClientPlugins` / `ServerPlugins` is **60 Hz** (`Duration::from_secs_f32(1.0 / 60.0)`), not 64 Hz as the decision above stated (64 Hz is the setting of lightyear's examples).

Today `SimPlugin` inserts `Time::<Fixed>::from_hz(30)` and increments `Tick` in `advance_tick`. Left as they are, the two clocks diverge at the first rollback or the first jump.

Decision:
- **`LocalTimeline` is the only source of truth for the tick** as soon as networking is plugged in. `SimPlugin` gets an option that disables `advance_tick` (and the setting of `Time<Fixed>`); `game_net` adds, in `FixedFirst` after `TimelineSystems::IncrementLocal`, a system that **copies** `LocalTimeline` into `game_sim::Tick`. `game_sim` stays free of any dependency on lightyear (INV-11). Without networking (`game_sim` tests, local loop), `SimPlugin` keeps its current behaviour.
- **`tick_duration` is derived from `TICK_HZ`** (a `TICK_DURATION` constant *(planned)* in `game_sim`) and passed explicitly to `ClientPlugins` and `ServerPlugins`. A test checks that the step of `Time<Fixed>` equals this step on both sides, whatever the order in which the plugins are added.
- lightyear's settings counted in ticks are designed for 60 Hz: **at 30 Hz, they double in real time**. Examples: `max_rollback_ticks = 20` ≈ 667 ms, `MAX_INPUT_LOOKAHEAD_TICKS = 64` ≈ 2.1 s. Every tick-based setting taken from lightyear is reviewed with this conversion.
- Every system in `FixedMain` is replayed during a rollback: no client-side side effect (sound, particle, sending an edit request) lives there. The client already edits outside `FixedMain` (`RunFixedMainLoop`).

Rejected: registering `Tick` as a rollback resource (`add_resource_rollback`) and following `LocalTimelineShift` by hand, which maintains two sources of truth for no benefit.

Confirmation: in-memory test (client + server, step N3) where `game_sim::Tick` equals `LocalTimeline` on both sides after connection; test that the fixed steps are equal; existing `game_sim` tests unchanged with the option turned off (step N1).

## Amendment (2026-12-12): the game is a survival sandbox on large servers (ADR 0029)

The context above speaks of an MMORPG with RPG-style combat. ADR 0029 turns the game into a realistic survival sandbox and keeps the scale goal: 100 players with ease, 1000 as the target. The decision stands: combat remains (creatures, survival), so does 30 Hz with an authoritative server and inputs-only movement. What changes is the budget the open point above measures: the CPU cost per tick is measured with bots at 100 and 1000 players, and every mechanic follows ADR 0029's cost model (INV-30), so that the tick's cost grows with player activity, not with the loaded world.

## Pros and cons of the options

### 1. Client-authoritative movement
- Pro: simple, no reconciliation.
- Con: teleportation and speedhacks detected after the fact, with false positives.

### 3. Lockstep
- Pro: little bandwidth.
- Con: unsuited to hundreds of players coming and going; a slow client slows everyone down.

## Open points and references

- 20 or 30 Hz? Measure the CPU cost per tick with N bots before freezing it.
- Movement fully simulated on the server, or client position checked? Proposal: inputs-only.
- Gambetta, *Client-Server Game Architecture*; Veloren `server-cli/src/main.rs`; Riot, *Peeking into VALORANT's Netcode*; CCP, *Time Dilation*.
