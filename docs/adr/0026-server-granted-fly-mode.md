---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted
date: 2026-12-09
decision-makers: project owner
consulted: research agent (reports/Debug tooling.md, research_notes/Debug tooling/debug_tooling_design.md, section 4)
---

# ADR-0026: Server-granted fly mode: a held input bit simulated in `game_sim`, gated by a replicated capability

> Amended by ADR 0031 (proposed, 2026-12-12): flight becomes the capability `core.fly` with a per-role `max_fly_speed` quota (`FlightPolicy` folds into roles), noclip is a granted ability held like `FLY` in a new `MoveInput.modes` field, and spectator a server-set `GameMode`.

## Context and problem statement

The developer needs to travel fast over the world to test on-demand generation and chunk streaming (does the game lag when a lot is generated?). The F4 free camera (D2) cannot do it: it only moves the render camera, and the server streams chunks around the **player** (INV-18). The player itself must fly. With an authoritative server and client prediction, flying cannot be a client decision (INV-01): if the client flies and the server does not, every tick is a misprediction; if the client could declare "I am flying", the server would accept a state. Minecraft grants flight as a server ability and the client only reports `is_flying`; Veloren sends fly as an input to its simulation; Luanti grants privileges but simulates on the client, which we must not copy (research notes, section 4). `MoveInput.buttons` has one free bit (bit 7), masked by the simulation until now.

## Decision drivers

- INV-01 / INV-02: the server decides who may fly and simulates the flight itself; nothing the client sends can exceed the rules.
- No misprediction: client prediction and the server must run the same rule on the same data (INV-05), including during rollback replays.
- INV-22: fly speeds are simulation rules the prediction depends on, so they live in `game_sim` next to the walk constants, never in a server-only setting.
- Smallest protocol change that works now, and still fits the later command system with roles (`/fly`, noclip, spectator).
- Usable today in single player, opt-in on a dedicated server.

## Considered options

1. **Held "wants fly" bit in `MoveInput` (bit 7) + replicated, predicted `MoveAbilities { fly }` capability.** The client keeps a local toggle and sends it as a held bit every tick; `step_player` flies iff the bit is set **and** the capability allows it.
2. **A `ClientIntent::SetFlying(bool)` toggle message** on the reliable `IntentChannel`; the server validates it against the capability and sets a replicated, predicted movement mode component.
3. **Mode set by the server only** (a future `/fly` command toggles a replicated `MoveMode`), no client toggle.
4. **Client-decided flight** (Luanti model). Listed to be rejected: it violates INV-01.

## Decision

Chosen option: **1**, because the toggle travels with the tick it applies to: inputs are tick-stamped, redundant and replayed during rollback, so the client predicts exactly what the server simulates, with no new message, handler or rate limit. The server stays the only judge: without the capability the bit is masked away before anything reads it, so a modified client setting it gains nothing.

> Summary: in the context of fast travel for streaming tests, facing an authoritative server with client prediction, we decided for a held fly bit in `MoveInput` simulated by `game_sim` only when a server-granted, replicated `MoveAbilities` capability allows it, to get mispredict-free flight with no new message, accepting a protocol bump (v5) and that a capability change costs one rollback.

The rules (all in `game_sim::step_player`, integer math, ADR 0007):

- **Gate**: `flying = MoveInput::FLY held && abilities.fly`. Without the capability, `FLY` is cleared from the buttons first, so the state (including `prev_buttons`) is exactly the one without the bit. `MoveState::flying()` reads `FLY` from `prev_buttons` (masked the same way), so the wire format of `MoveState` does not change.
- **Flying**: no gravity; JUMP (Space) = up, SNEAK (Ctrl) = down, both or neither = no vertical push; SPRINT (Shift) speeds up the horizontal motion only; SNEAK does **not** slow the horizontal motion while flying (semantic change of SNEAK, hence INV-06). Velocity keeps `FLY_MOMENTUM` (0.8 per tick, Q16) and accelerates towards the wish direction: top speeds ≈ 10.9 m/s (`FLY_ACCEL`, about 2× sprint), ≈ 21.8 m/s sprinting (`FLY_SPRINT_ACCEL`), ≈ 7.5 m/s vertical (`FLY_VERTICAL_ACCEL`). The jump buffer and coyote time are cleared, so leaving flight never triggers a stale jump.
- **Collision stays on** (`move_aabb` as when walking). **No noclip** in this step: it is deferred to the command system and stays admin-only.
- **Landing does not exit flight.** Flying down into the ground stops there (`on_ground` set as usual) and the player stays in fly mode until it toggles it off. Exiting on landing (Minecraft) would make the simulation override the client's held toggle, which the client would then have to read back; deferred until it is wanted.
- **Unloaded chunks**: unchanged rule, the move freezes when the swept box touches an unloaded chunk. Flying faster than generation and streaming keep up shows as a stop at the edge of the loaded area: that is the behaviour this feature exists to observe.

Who gets the capability (server only, `game_server::FlightPolicy`, applied when the player is spawned):

- the **integrated server** (`game` binary, single player) grants it to its host (the local netcode client id), like Minecraft's "cheats allowed";
- the **dedicated server** grants it to every player only if `allow_flight: true` in `server.ron` (default `false`, file only, through the ADR 0020 config layer, in the generated template). Changing it needs a restart until there are commands.

Client: a double tap of Space within `FlyControls::double_tap_window` (300 ms, `fly.double_tap_window_ms` in the client's `client.ron`) toggles the local "wants fly" state, only while the local player's replicated capability allows it; the state is cleared when the capability is missing. The bit is sent even while the F4 free camera is on (it is a mode, not a key), so detaching the camera does not drop the player. The F3 overlay shows `FLY`.

### Consequences

- Positive: no new message, channel or handler; the bit is replayed with the inputs, so toggling never mispredicts; the capability is ordinary replicated state, ready for a `/fly` command and roles (a change at tick T is seen by the client as a confirmed value differing from its history: one rollback, then agreement).
- Positive: speeds are shared constants: the server needs no separate speed check, its own simulation is the cap (INV-01).
- Negative: protocol v5: `MoveInput` bit 7 gets a meaning and `MoveAbilities` is a new replicated component (registration order golden). `MoveAbilities` is replicated to every client that sees the player (who can fly is public, nothing private).
- Negative: fast flight puts more load on generation and streaming; the existing caps (generation tasks, byte budget, in-flight window) still bound the work per tick, the player freezes at the edge instead.
- For the code and agents: `step_player` reads `PlayerState::abilities`; `player_bundle` includes `MoveAbilities::default()` (no flight); a new client control that writes `MoveInput` must keep sending `FLY` from the toggle; noclip, spectator and exit-on-landing need a new ADR or an amendment.

### Confirmation

- `game_sim` tests: the bit without the capability is ignored bit for bit (unit and proptest over random input sequences); no gravity, up/down, speeds, collisions with floor, ceiling and walls, determinism of a scripted flight, ECS wiring reads `MoveAbilities`.
- `game_server` in-memory client + server test: a player without the capability holding `FLY | JUMP` jumps once and lands; with `FlightPolicy` allowing it, it rises and `MoveState::flying()` is set on the server.
- Goldens: `MoveInput` (a `FLY` case), `game_net` component bytes (`MoveAbilities`) and registration order; `cargo xtask protocol-check`; `cargo xtask config-template --check` for `allow_flight`.
- Called into question if flight shows sustained mispredictions in play (rollbacks while flying without capability changes), or if streaming tests show the speeds are useless (too slow to stress, too fast to be playable).

## Pros and cons of the options

### 1. Held bit + replicated capability (chosen)
- Pro: tick-stamped and replayed with the inputs: prediction and server agree by construction; no new wire type beyond one component; nothing new to rate limit (inputs are already bounded, `validate_inputs`).
- Con: uses the last free bit of `buttons` (a later need will add a field, protocol bump); the client keeps a toggle that the server may ignore (the capability gates it locally too).

### 2. `ClientIntent` toggle message
- Pro: explicit, auditable request; does not use the input bit.
- Con: the reliable intent channel is not ordered with the input channel: the server applies the toggle at the tick it reads it, the client at the tick it pressed, so each toggle is a misprediction and a rollback (or the client waits a round trip before flying); needs a handler, rejection counters and a rate limit; the mode becomes server-set state the client must not predict ahead of the server.

### 3. Server-only mode (command)
- Pro: simplest client; the natural shape for admin noclip and spectator.
- Con: needs the command system, which does not exist; no in-game toggle for the developer. Compatible with option 1 later: a command can flip `MoveAbilities` or force the mode.

### 4. Client-decided flight
- Con: violates INV-01; the server would accept a client state; rejected.

## Amendment (2026-12-09, cold review before merge)

The decision is unchanged; three points found by a review are settled here.

- **The world border is a wall.** `move_aabb` reads a cell outside the world (`BlockPos::is_in_world`: the ceiling at `WORLD_MAX_Y`, the floor at `WORLD_MIN_Y`, the horizontal border at `±WORLD_HALF_EXTENT`) as solid, before the "unknown chunk" test. Those chunks are never generated nor sent, so the old rule froze a player flying up against the ceiling forever, with its upward velocity: SNEAK (`0.8 × 1025 − 205 > 0`) or releasing FLY could not bring it back. Walking or flying into the border now stops there like against any block. Deterministic, same code on both sides, no wire change. Tests: `the_world_ceiling_is_solid_not_unknown` (`collision.rs`), `flying_up_stops_at_the_world_ceiling_and_comes_back_down` and `the_horizontal_world_border_is_a_wall_walking_and_flying` (`player.rs`).
- **A frozen player keeps no velocity.** Inside the world, a move that touches an unloaded chunk still freezes the player (ADR 0008: "the tick does not move the entity"; Veloren's choice, better for prediction than reading the unknown as solid like Luanti, `reports/Local playable voxel loop.md`). Nothing required keeping the velocity: ADR 0008 only says the entity does not move. Kept, it pointed towards the missing chunk at every tick, so the player could not turn back until the chunk arrived. `step_player` now keeps the position and the movement state (`MoveState`, so jump edges and timers are as before) and zeroes the velocity: the next tick's input decides, and backing off works at once. The "Unloaded chunks" rule above reads accordingly: the player stops at the edge of the loaded area, with no speed. Test: `a_frozen_player_can_turn_back_at_once`.
- **Host identity before "open to LAN".** The integrated server recognises its host as `PeerId::Netcode(1)` (`FlightPolicy::host`). Under `Authentication::Manual` the client chooses its own `client_id`, so on a LAN server anyone could claim id 1 and get the host's abilities. Safe today: the link is in memory, `max_clients` is 1 and the session key never leaves the process. Before ADR 0018's "open to LAN" ships, the host must be identified by something a remote peer cannot claim: the server-side entity of the in-memory link (known when the integrated server spawns it), or host-issued connect tokens whose ids the host assigns. Added to ADR 0018's open points. **Closed by step S4c-4 (2026-12-11)**: `FlightPolicy::host` is now a flag, and the host is the link the `game` binary marks with `HostLink` (resolved to the `local_host` identity); client id 1 without the marker is an ordinary development client.

## Amendment (2026-12-09, owner's request: adjustable fly speed with the mouse wheel)

The owner asked for "a way to set the fly speed with the mouse wheel, like the free camera". The decision above stands (held bit, replicated capability, simulation in `game_sim`); the speed becomes a **level** the client requests and the server caps, on the same model as the bit.

- **The client requests, the simulation caps.** `MoveInput` gains `fly_speed: i8`, appended at the end (protocol **v6**): the requested level, 0 = the base speed above (the `Default`). `MoveAbilities` gains `max_fly_speed: i8`, appended at the end: the fastest level the server grants, replicated and predicted with `fly`. While flying, `step_player` uses `fly_speed_level(requested, max)` = the requested level capped by the grant, both clamped to the table: any `i8` is valid, nothing is trusted, and since the grant is predicted state and the level is in the tick-stamped input, prediction, rollback replays and the server compute the same speed (no misprediction, no new message, handler or rate limit). Rejected: a `ClientIntent` "set speed" message (the same ordering and misprediction problems as option 2 above); a speed in blocks per second on the wire (a float or a free integer would need its own bounds and would tie the wire to the tuning); a server-only speed (no wheel).
- **The table** (`game_sim::FLY_SPEED_FACTORS`, Q16, integer math, ADR 0007): levels -4 to 6, factor `2^(level/2)` rounded (×0.25, ×0.354, ×0.5, ×0.707, ×1, ×1.41, ×2, ×2.83, ×4, ×5.66, ×8). Steps of √2, like the free camera's wheel (×1.22 per line): one notch is felt, 4 notches double twice. Level 0 is exactly `Q16_ONE`, so a client that never touches the wheel flies bit for bit as before. The factor scales `FLY_ACCEL`, `FLY_SPRINT_ACCEL` and `FLY_VERTICAL_ACCEL` (vertical included: climbing to the build limit at 7.5 m/s was as slow as crossing the map); SPRINT still doubles the horizontal speed, so it is worth exactly two levels. Top speeds: ≈ 2.7 m/s at -4, 10.9 m/s at 0, 87 m/s at 6 (175 m/s sprinting, 5.8 blocks per tick; 60 m/s vertical, 2 blocks per tick).
- **Bounds.** Per tick, at level 6: at most ≈ 23 840 units (5.8 blocks) horizontally and 8 200 (2 blocks) vertically. `move_aabb` stays exact (it clamps against every solid block of the whole swept region, no tunnelling at any speed); its cost grows with the swept volume, a few hundred cells at most, and every product stays far from `i32`/`i64` overflow. A faster player also freezes a few blocks earlier at the edge of the loaded area (the swept box touches the unloaded chunk sooner): the behaviour this feature exists to observe. Proptest `flight_speed_is_bounded` checks the bounds for any inputs, any requested levels and any grant.
- **Who gets which maximum** (`FlightPolicy::abilities`): the integrated server's host gets `FLY_SPEED_MAX` (6); a dedicated server grants `max_fly_speed` from `server.ron` (ADR 0020 layer, file only, range -4..=6, refused outside, in the generated template) to the players `allow_flight` lets fly. **Default 2** (×2: 21.8 m/s, today's sprint flight; 43.6 m/s sprinting): a little above the base so the wheel is useful when an operator turns flight on, while the generation and streaming load per flying player stays within twice what sprint flight already asks for. A player who may not fly keeps the default abilities (`max_fly_speed` 0, unused).
- **Client** (`game_client::player::control`): `FlySpeed` holds the requested level (in memory, 0 at start; the client `client.ron` may persist it later). While the local player flies (`MoveState::flying()`) and the F4 free camera is off, each whole wheel line (pixel deltas accumulate, touchpads) changes the level by one, up = faster, within the table and the replicated grant; the orbit camera zooms only when not flying, so each line goes to exactly one of them. The level is sent at every tick, also while the free camera is on (a mode, like `FLY`). The F3 overlay shows `Fly speed: level / max  x factor  top speed`, `game/status` reports `fly_speed_level`, `fly_speed_requested`, `max_fly_speed`, `fly_speed_scale` and `fly_top_speed`.
- **Wire cost**: one raw byte per input (postcard `i8`), so a `MoveInput` is at most 5 bytes instead of 4, sent with lightyear's redundancy; `MoveAbilities` is 2 bytes. Goldens: `move_input__golden_wire_format.snap`, `wire_format__golden_component_bytes.snap` (registration order unchanged).
- Tests: `game_sim` (table and clamping, speeds scale per level, sprint = two levels, the grant caps the request as a unit test and a proptest, bounds per grant, determinism with levels, the ECS reads the grant), `game_server` (`a_fly_speed_above_the_grant_flies_at_the_grant_only`, `a_granted_fly_speed_is_honoured_on_the_server`, host gets level 6, config bounds), `game` (the host's predicted abilities hold level 6), `game_client` (the wheel sets the level only while flying, zooms otherwise; the level is sent, also with the free camera).

## Amendment (2026-12-24): the base fly speeds are a body's

ADR 0055 (Proposed), bodies steps 2 and 3. `FLY_ACCEL`, `FLY_SPRINT_ACCEL`, `FLY_VERTICAL_ACCEL` and
`FLY_MOMENTUM` are the values of the engine's own body (`BodyMotion::fly`), unchanged. The table of
levels stays the engine's, and what a player may do stays `MoveAbilities`, the server's grant.

## Open points and references

- Fly speed levels (amendment above): is ×8 enough or too much for streaming tests, is ×2 the right dedicated default? Tune with `cargo xtask fly-bench` at several levels; persist the client's level in `client.ron`; a `/flyspeed` command with roles may change `max_fly_speed` live (replicated, one rollback).

- Exit flight on landing (Minecraft) or keep the current "stay flying" rule? Revisit with feel testing.
- Host identity for LAN (amendment above): identify the host by its link entity or by host-issued connect tokens before "open to LAN". **Closed by S4c-4 (2026-12-11)**: the host is the link marked `HostLink`.
- Speed values are a first guess for streaming tests (10.9 / 21.8 / 7.5 m/s at level 0, scaled by the level since the amendment above); tune by measuring generation and streaming throughput.
- Noclip, spectator, `/fly` and roles: with the command system (D5 in `reports/Debug tooling.md`).
- Double tap of Space versus a dedicated key: double tap chosen for Minecraft muscle memory and because it takes no new key (F3/F4 chords, WASD/ZQSD, Space, Shift, Ctrl are taken); the window is a client setting.
- `reports/Debug tooling.md` ("Flying: free camera now, true fly with roles"), `research_notes/Debug tooling/debug_tooling_design.md` section 4; ADR 0007 (fixed point), ADR 0008 (kinematic controller), ADR 0018 (integrated server), ADR 0020 (configuration).
