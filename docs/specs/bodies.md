# Bodies: plan

A pack defines bodies as data: box, eyes, movement, reach, modes. Decision: ADR 0055. Reasons, sources and figures: `reports/Data driven bodies and movement.md`. This file is the plan and the reference for fields; update it when a step finishes.

## Decided

The owner's, on 2026-12-22 (recommendations approved as shown):

- A world's list of extra packs gets its own ADR, after step 9. Until then a pack that depends on the game is not loaded, and `body_changes/` waits.
- Two packs that change the same field are refused, unless one depends on the other.
- The survival pack's player keeps today's movement. New rules ship off; the owner tries them one at a time.

Taken with the report's recommendations: half-lives for accelerations (as fluids), a body id in the component from the first version, provisional limits (4 blocks a side, 512 cells a sweep, reach 8), the numbers of the protocol and of the content hash are the next free ones when each step lands.

## Steps

Each step is one change with its own gate. No field is parsed before it acts, so the pack format opens late, complete.

| Step | Content | Gate | Status |
|---|---|---|---|
| 1 | ADR 0055, this plan, the golden of the movement rules (`golden_movement_rules.rs`, beside the courses of `golden_trajectory.rs`) | Recorded from the unmodified simulation | Done 2026-12-24: 51 scenarios recorded on the unmodified simulation, pending the owner's review |
| 2 | The body as a parameter: `Body` and its per-tick values in code; `step_player` and what it calls take them | Golden unchanged | Done 2026-12-24: both goldens unchanged, the tick about 3 % faster on `step_player` |
| 3 | Every other reader: placement, rescue, edits, aim, camera, light samples, animation, debug boxes, first spawn | No public size, eye or reach constant left | Done 2026-12-24 |
| 4 | Derivation: outcomes to integers, dead zones, cell bound, composition with surfaces | Proptests over the ranges; the engine's body exact | Done 2026-12-25 (`game_content::bodies::Body`, `BodyMotion::of`) |
| 5 | `BodyState`, replicated and predicted, still one body | Wire goldens for the owner's review; rollback tests | Done 2026-12-25 (protocol v20; the resource `Bodies`; wire goldens approved by the owner). A body the server changes costs its owner one correction. Not tested: a correction when the client leads by more than the 20 ticks of the rollback window |
| 6 | Postures and the growing rule; camera smoothing outside replay | Wall tests; `reviewer` | Done 2026-12-25. A body kept low by a ceiling walks at its sneaking speed; a player is saved without its posture, so placement tries the low boxes where it was saved before lifting it. Not done: the drawn model does not lie down for a posture (its clips do not know them). To know: an edit held past its tick is judged from the eyes of the posture held then; a posture moving them by more than `REACH_SLACK` could have an honest edit at the limit refused |
| 7 | New movement rules, one change each: edge guard, minimum jump and sprint boost, backward and sideways, `stop_half_life_ms`, `step_down`, `air.sprint` and `air.sneak`, `fall.falling`, `feels`, shares of `swim` and `climb`, `can`; to decide: a small acceleration held by `damp` on a slippery floor (the engine's body sneaking diagonally at slip 990) | Golden unchanged each time | Done 2026-12-25, the goldens unchanged: every field of the tables below acts (`MoveState` gains `jumping` for `jump.min_height`, protocol v20). Left as it is, for the owner to decide: the slippery floor, whose mend would move the engine's own player and its golden; no shipped floor is that slippery. Before a shipped body turns the edge guard on: a leg along an edge in the `step_player` bench (about 20 sweeps a tick there, 44 at most) |
| 8 | The pack format: `bodies/*.ron`, `based_on`, `player_body`, the bodies in the snapshot, a new `CONTENT_HASH_VERSION` | Hash golden for the owner's review; hostile values | Done 2026-12-25 (`load_bodies`, `Bodies::of_packs`, protocol v21, `CONTENT_HASH_VERSION` 18), the golden approved by the owner. No container: the bodies go beside the items, one more argument |
| 9 | First, one checked way to change a player's body, with its first caller (its box free at the same feet, as a posture's; a player noclipping inside blocks rescued if the new body cannot, as when the right is lost); then the author's tools: each body in `content-report`, a second body on the real game, reload in single player | The owner's look | `/body [name]` written 2026-12-25 (a cheat, `mossholm.body`; refused where the body does not fit, so nobody needs rescuing; not saved). The right lost, the players' body comes back at once. `content-report` writes and compares every value a body says. Two bodies to try, `nimble` and `small`. Single player reads the bodies again at each Play. Left: the owner's look, on the real game |
| 10 | `body_changes/` and the conflict rule | After the extra packs | Written 2026-12-31, neither compiled nor tested: `body_changes/<name>.ron` has `bodies`, whom it changes, and `changes`, in the words of a body's own file. What is `based_on` a changed body has the change, unless its own file says otherwise. One field that two files say otherwise is refused, both named, unless the pack of one depends on the other's. The bodies are changed before they are numbered, so the snapshot, the content hash's layout and the protocol stay as they were |

## Fields

Every field is optional. "Omitted" is the exact engine integer. `game_content::bodies::Body` holds them all. All bounds are proposed, to be confirmed by the bench and by play. Shares are decimals, stored in thousandths.

### Shape, per posture

| Field | Unit | Omitted | Bounds | Derives to |
|---|---|---|---|---|
| `width` | blocks | half-width 1,229 | 0.2 to 4 | half-width, rounded; the box is square |
| `height` | blocks | 7,373 | 0.2 to 4 | box height |
| `eyes` | blocks above the feet | 6,636 | above 0, below `height` | reach origin, camera, light sample |

Other postures inherit each missing value from `standing`. If a posture sets a `height` the standing eyes no longer fit in, without `eyes`, validation asks for `eyes` rather than guess; `walk.step_up` stays below the lowest height.

### Ground: `walk`

| Field | Unit | Omitted | Bounds | Derives to |
|---|---|---|---|---|
| `speed` | blocks/s | acceleration 196 (4.31) | 0.4 to 12 | walking acceleration |
| `sprint` | × walk | 254/196 of the walk (254) | 1 to 3 | sprinting acceleration |
| `sneak` | × walk | 59/196 of the walk (59) | 0 to 1 | sneaking acceleration |
| `backward`, `sideways` | × speed | 1 | 0.1 to 1 | scale on the wish direction, in the air too; not swimming, not flying |
| `half_life_ms` | ms | momentum 43,780 (about 57 ms) | 15 to 1,000 | momentum; a surface's slip lengthens it in proportion |
| `stop_half_life_ms` | ms | same as `half_life_ms` | 15 to 1,000 | momentum without input |
| `step_up` | blocks | 2,304 | 0 to 2, below `height` | `step_up` height |
| `step_down` | blocks | same as `step_up` | 0 to 2 | ground snap |
| `edge_guard` | `never`, `sneaking`, `always` | `never` | – | cuts a move whose drop exceeds `step_down` (`physics/edge.rs`); a jump is let through, a floor or a wind that carries is not |

Half-lives match the vocabulary of `FluidMotion`. The report translates them for the author: 57 ms is 90 % of the speed in about 0.19 s and a stop in 0.28 block (computed).

### Air, jump and fall

| Field | Unit | Omitted | Bounds | Derives to |
|---|---|---|---|---|
| `air.speed` | × walk | 36/196 of the walk acceleration (36; about 0.98 of the walk speed) | 0 to 2 | air acceleration |
| `air.sprint`, `air.sneak` | × air speed | 1 | 0 to 3 | same |
| `air.half_life_ms` | ms | momentum 61,542 (about 367 ms) | 50 to 5,000 | air momentum |
| `jump.height` | blocks | velocity 1,138 (rises 1.293) | 0 to 8 | `velocity_to` with the body's gravity |
| `jump.min_height` | blocks | same as `height` | 0 to `height` | rise if JUMP is released at once; not under the jump's first tick, which is made whole (0.28 block for the engine's jump); a jump out of a fluid, a faster rebound and a lift are not cut |
| `jump.sprint_boost` | blocks/s | 0 | 0 to 10 | speed a sprinting jump adds the way it goes, never past its sprint that way and the boost: jumps in a row do not add up, turning or not; none when jumping out of a fluid |
| `jump.coyote_ms` | ms | 3 ticks | 0 to 500 | ticks, rounded |
| `jump.buffer_ms` | ms | 4 ticks | 0 to 500 | ticks, rounded |
| `fall.gravity` | blocks/s² | 126 (27.7) | 2 to 100 | units/tick²; also the minimum rebound, twice that |
| `fall.falling` | × gravity | 1 | 0.5 to 3 | gravity while going down; a bounce gives back the height it fell from, not the speed |
| `fall.max_speed` | blocks/s | 8,192 (60) | 1 to 60 | terminal speed |

Gravity is authored directly and the time to the apex is only reported. Accepting height, gravity and time together would give three numbers for two unknowns. Vertical drag (64,659) stays an engine constant, because `max_speed` and `gravity` already express its visible effects.

### Fluids, climbing, flight, reach

| Field | Unit | Omitted | Bounds | Derives to |
|---|---|---|---|---|
| `swim.speed`, `swim.sprint`, `swim.rise`, `swim.current` | × the fluid's | 1 | 0 to 3 | multiplied before `per_tick` |
| `swim.sink` | × the fluid's | 1 | -1 to 3 | negative: the body floats up; one that floats more than it can swim down holds still when it tries |
| `swim.wade_depth` | blocks | 1,638 | 0 to 4 | deepest fluid it jumps from |
| `swim.ledge_reach` | blocks | 2,457 | 0 to 2 | how high it looks for a way out |
| `swim.ledge_kick` | blocks/s | 819 (6) | 0 to 12 | speed out of the fluid |
| `climb.up`, `climb.down`, `climb.sideways`, `climb.sneak_down` | × the block's | 1 | 0 to 3 | multiplied before `per_tick` |
| `fly.speed` | blocks/s | 298 (10.9) | 2.5 to 12 | flight acceleration at level 0 |
| `fly.sprint` | × fly speed | 596, exactly 2 | 1 to 2 | same |
| `fly.vertical` | blocks/s | 205 (7.5) | 2 to 7.5 | vertical acceleration |
| `fly.half_life_ms` | ms | momentum 52,429 (about 104 ms) | 30 to 2,000 | flight momentum |
| `glide.speed` | blocks/s | 34 (8.1) | 1 to 20 | acceleration across while it glides (ADR 0086: only where a status allows it) |
| `glide.fall` | blocks/s | 205 (1.5) | 0.1 to 20 | the fastest it comes down, once slowed |
| `glide.half_life_ms` | ms | momentum 63,570 (about 760 ms) | 30 to 2,000 | momentum across |
| `reach` | blocks from the eye | 20,480 (5) | 0.5 to 8 | client aim; the server adds its one-block slack |

### Response to blocks, and modes

| Field | Unit | Omitted | Bounds | Derives to |
|---|---|---|---|---|
| `feels.slip`, `feels.bounce`, `feels.drag`, `feels.carries`, `feels.lift` | share of the block's effect | 1 | 0 to 1 | 0: that block component does nothing to this body |
| `can.walk`, `can.sprint`, `can.sneak`, `can.jump`, `can.climb`, `can.swim`, `can.fly`, `can.noclip`, `can.glide` | `bool` | `true` | – | a mode the body is capable of |
| `can.cling` | `bool` | `false` | – | holds on to solid blocks (ADR 0097) |
| `cling.speed`, `cling.sprint` | blocks/s, × | 2.5, 1.6 | 0.2 to 8, 1 to 3 | per tick |
| `noise.step`, `noise.run`, `noise.work` | blocks | 8, 16, 24 | 0 to 48 | how far creatures hear it; the server's alone, neither hashed nor sent |

A switch says "cannot"; a zero stays an ordinary value. Roblox gives the same advice for jumping ([Humanoid](https://github.com/Roblox/creator-docs/blob/main/content/en-us/reference/engine/classes/Humanoid.yaml)). A body with `can.swim: false` still feels the fluid's sinking and current but cannot rise by itself; where it wades it walks. `can.sneak: false` closes sneaking on foot only: the same key still goes down in flight, in a fluid and on a climbable. `feels.slip` leaves a floor's `speed` and `jump` as they are.
