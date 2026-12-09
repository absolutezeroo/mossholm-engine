---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted
date: 2026-12-09
decision-makers: project owner
consulted: research agent (reports/Debug tooling.md, research_notes/Debug tooling/debug_tooling_design.md, section 4)
---

# ADR-0026: Server-granted fly mode: a held input bit simulated in `game_sim`, gated by a replicated capability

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

Client: a double tap of Space within `FlyControls::double_tap_window` (300 ms, a client setting until `settings.ron` exists, step C5) toggles the local "wants fly" state, only while the local player's replicated capability allows it; the state is cleared when the capability is missing. The bit is sent even while the F4 free camera is on (it is a mode, not a key), so detaching the camera does not drop the player. The F3 overlay shows `FLY`.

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
- **A frozen player keeps no velocity.** Inside the world, a move that touches an unloaded chunk still freezes the player (ADR 0008: "the tick does not move the entity"; Veloren's choice, better for prediction than reading the unknown as solid like Luanti, `reports/Boucle jouable voxel locale.md`). Nothing required keeping the velocity: ADR 0008 only says the entity does not move. Kept, it pointed towards the missing chunk at every tick, so the player could not turn back until the chunk arrived. `step_player` now keeps the position and the movement state (`MoveState`, so jump edges and timers are as before) and zeroes the velocity: the next tick's input decides, and backing off works at once. The "Unloaded chunks" rule above reads accordingly: the player stops at the edge of the loaded area, with no speed. Test: `a_frozen_player_can_turn_back_at_once`.
- **Host identity before "open to LAN".** The integrated server recognises its host as `PeerId::Netcode(1)` (`FlightPolicy::host`). Under `Authentication::Manual` the client chooses its own `client_id`, so on a LAN server anyone could claim id 1 and get the host's abilities. Safe today: the link is in memory, `max_clients` is 1 and the session key never leaves the process. Before ADR 0018's "open to LAN" ships, the host must be identified by something a remote peer cannot claim: the server-side entity of the in-memory link (known when the integrated server spawns it), or host-issued connect tokens whose ids the host assigns. Added to ADR 0018's open points.

## Open points and references

- Exit flight on landing (Minecraft) or keep the current "stay flying" rule? Revisit with feel testing.
- Host identity for LAN (amendment above): identify the host by its link entity or by host-issued connect tokens before "open to LAN".
- Speed values are a first guess for streaming tests (10.9 / 21.8 / 7.5 m/s); tune by measuring generation and streaming throughput.
- Noclip, spectator, `/fly` and roles: with the command system (D5 in `reports/Debug tooling.md`).
- Double tap of Space versus a dedicated key: double tap chosen for Minecraft muscle memory and because it takes no new key (F3/F4 chords, WASD/ZQSD, Space, Shift, Ctrl are taken); the window is a client setting.
- `reports/Debug tooling.md` ("Flying: free camera now, true fly with roles"), `research_notes/Debug tooling/debug_tooling_design.md` section 4; ADR 0007 (fixed point), ADR 0008 (kinematic controller), ADR 0018 (integrated server), ADR 0020 (configuration).
