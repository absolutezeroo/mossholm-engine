# Let packs define bodies without desync

A pack should describe a body in **outcomes** (blocks, blocks per second, milliseconds, shares), the server should validate it once and send the resulting bounded integers in the hashed content snapshot, and `game_sim` should derive the per-tick values with the same integer code on both sides. **An omitted field must mean the engine's own integer**, never a rounded authored default: that is what keeps today's player unchanged bit for bit. Bodies belong in a container **beside** the block registry. One small predicted component names the body and its current posture; what the server permits stays in `MoveAbilities`; the look stays a separate, unhashed file. The most dangerous exploit is **growing next to a wall**: the source confirms that a box already overlapping a block ignores it and can walk out the far side, so a larger posture must be granted only when it fits. The finding most likely to change the plan is that **a pack built on top of the game pack is never loaded today**, so "another pack changes the player's body" first needs a way for a world to add packs. A golden trajectory recorded from today's code comes before any refactor.

**How to read this report.** *Checked* means read in the source of this worktree (branch `content/bodies`, `92808d2a`) while writing. *Computed* means a small Python copy of the integer formulas, run outside the repository; no project code was compiled or run. *Proposed* means a value or rule suggested here that nobody has measured. *[page summary]* and *[title only]* keep the notes' marks for web pages read through a summarising tool, or known only by their title; the Minecraft Wiki pages cited here are all of the first kind. `U` is 4,096 units, one block; the tick rate is 30 Hz.

## What the source says today, including where the notes were wrong

The research left several claims about this repository open or in conflict. Each one below changes a recommendation.

| Question | Finding | Consequence |
|---|---|---|
| Does sneaking have a ledge guard? | **No** (checked). SNEAK picks the slower acceleration, uses a floor's sneaking bounce, holds on climbables and sinks in fluids. The ground snap still follows a drop of up to a step while sneaking ([player.rs](../crates/game_sim/src/physics/player.rs)). An earlier report says the same ([Automatic step up](Automatic%20step%20up.md)). | A guard is a new mechanism, off by default. |
| Does fall damage exist? | **No** (checked). There is no health, fall distance or damage in the simulation. A fluid's `contact` data parses `damage` and `resets_fall`, documented as "acting once health and fire exist" ([components.rs](../crates/game_content/src/blocks/components.rs)). | Safe fall height belongs to the Gauges step, not to this format. |
| Does `move_aabb` ignore blocks the box already overlaps? | **Yes** (checked in the documentation and in `clamp_axis`: a solid stops a move only if the box is entirely on one side of it). Computed: a 0.6-wide body touching a wall moves 0; the same body grown to 0.9 on the spot moves the full distance into it ([collision.rs](../crates/game_sim/src/physics/collision.rs)). | Growth needs a fit test. |
| Can another pack reach the player's body? | **Not if it depends on the game** (checked). `pack_set` loads the engine pack, the game pack and what the game depends on, nothing else ([packs.rs](../crates/game_content/src/blocks/packs.rs)). A pack the game depends on cannot depend back: cycles are refused. No note saw this. | See "How another pack changes one part". |
| Do rounded authored speeds reproduce today's constants? | **The notes disagree; the speeds do** (computed). With `a = V - damp(V, m)`, 4.31, 5.59 and 1.28 blocks/s give exactly 196, 254 and 59. A jump of 1.25 gives 1,117, not 1,138: today's jump really rises **1.293 blocks**. The `LEDGE_REACH` constant truncates to 2,457 where rounding gives 2,458. | The omitted-field rule stays necessary. |
| Must a server-side change be written before the tick's movement? | **Not here** (checked). `follow_rights` runs *after* the tick's simulation, "so the next step flies with them" ([session.rs](../crates/game_server/src/session.rs)). lightyear restores the end of tick T and replays from T + 1, so both sides first use the value at T + 1. | A body change follows the `follow_rights` pattern, not the note's rule. |
| Which hash version? | The notes say 11. The branch has 10; 11 is taken by the block components work. | Bodies use **`CONTENT_HASH_VERSION` 12**. |
| Is a smaller swimming box coming with the water work? | Step W10b is done and "the simulated body stays upright" ([water.md](../docs/specs/water.md)). | The smaller box is this work's to provide. |

Two smaller facts matter to whoever writes the code. The comment on `AIR_ACCEL` gives a top speed of about 535 units per tick; computed from rest, it is **575** (4.21 blocks/s), so do not copy the comment into a test. And `damp` zeroes anything under 8 units, which creates **dead zones**. A ground acceleration under 12 never builds up: straight ahead, 11 settles at 0.08 blocks/s and 12 at 0.25. A diagonal needs 17. Gravity has the same trap: at 8 units or less, a body falls forever at 8 units per tick or less, so gravity cannot go below 2 blocks/s² (9 units).

## Recommended architecture: shared data, one predicted name, separate permission

### What other games teach

The engines with predicted movement share a structure: immutable data known to both sides, a small replicated state that points to it, and server-only causes whose result is replicated. Photon Quantum, the closest analogue (fixed point with rollback), says that changing an asset's values at run time is not deterministic, while swapping the reference is safe because the reference rolls back ([Quantum](https://doc.photonengine.com/quantum/v3/manual/assets/assets-simulation)) [page summary]. Quake III keeps everything prediction needs in one shared player state ([q_shared.h](https://raw.githubusercontent.com/id-Software/Quake-III-Arena/master/code/game/q_shared.h)).

No moddable game studied offers one complete body format for both players and creatures. Bedrock comes closest, but its player file has no field for eyes, jump, step or reach ([player.json](https://github.com/Mojang/bedrock-samples/blob/main/behavior_pack/entities/player.json)), and a custom player box was reported as still using the default size in places ([MCPE-173378](https://mojira.dev/MCPE-173378)). Most reported defects have one cause: a size known in one place and assumed in another. Luanti's placement code assumed a two-block player ([#17483](https://github.com/luanti-org/luanti/issues/17483)), and Pehkui's hitbox differs between clients ([#557](https://github.com/Virtuoel/Pehkui/issues/557)).

### The pieces

| Piece | Where | Role |
|---|---|---|
| `Body`, `Bodies` | `game_content` (`game_sim` already depends on it) | Validated integers as authored, each field an `Option`. Index 0 is always the engine's default body, written in code, as `BlockId::AIR` is fixed. |
| `SharedContent { blocks, bodies }` | `game_content` | What is hashed, sent, verified and installed together. |
| `BodyMotion` | `game_sim` | Per-tick integers of one body, derived **once** when content is installed. Both sides run the same function. |
| `BodyState { body, posture }` | `game_sim`, registered last in `game_net` | Replicated to everyone and predicted by its owner. Integers only, so exact equality detects a mismatch. |
| `MoveAbilities` | unchanged | What the server grants. A mode needs both the body's `can` and the grant. |
| `player_body` | the game pack's `pack.ron` | Names the players' body, beside `player_character`. Without it, players use the engine's default. |

Lengths should travel as simulation units (1/4096 block), rounded once on the server: 0.5625 block is then exactly 2,304, which thousandths of a block cannot express. Speeds should travel in thousandths of a block per second, as `Climb` and `FluidMotion` do, and go through the existing `per_tick`.

`step_player` receives the body as a parameter, as it receives the registry. A missing `Bodies` resource means the engine's default, so bots and most tests need no change.

### Alternatives rejected

| Choice | Rejected alternative | Why |
|---|---|---|
| Container beside the registry | **Bodies inside `BlockRegistry`.** It keeps every signature: only about 15 non-test calls and some 100 test calls use the hash and snapshot functions (counted by text search). | A block registry would hold things that are not blocks, and the sky and gauges would follow it in. The cost is mechanical and paid once. |
| | A second snapshot and hash for bodies | Two handshakes that can disagree. "What the server plays with and what its clients receive can never differ" holds because there is one. |
| Body apart from the look | Movement fields in `characters/player.ron` | That file is generated, read from each client's own disk and never hashed ([codebase note](../research_notes/Data%20driven%20bodies%20and%20movement/codebase_inventory.md)). A hashed body could not verify a reference to it either, so the manifest names both. |
| Id and posture in a component | **Replicate resolved values** (speeds, box) | Simplest, and Quake III does it for speed. But every value becomes wire format, and the client cannot predict a change it causes itself, such as a posture. |
| | One body for all, as a resource only | Enough for players today, but postures need a predicted component anyway, and creatures would force a second protocol change. |
| Body apart from permission | Put `fly` and `noclip` grants in the body | A grant changes with commands and roles; a body is immutable content. A pack could then give flight to everyone, whatever the server's roles say. |
| Authored outcomes | Raw per-tick coefficients | They tie packs to 30 Hz and mislead: Luanti documents gravity as 9.81 but doubles it in the client ([clientenvironment.cpp](https://github.com/luanti-org/luanti/blob/master/src/client/clientenvironment.cpp)). |
| Derivation on both sides | Send derived values | ADR 0051 already chose derivation in `game_sim` for surfaces, so nothing derived can differ. |

This amends ADR 0008, 0026 and 0051, which call these values simulation constants. It respects INV-22, which forbids *server-only* rules, not shared data. The new ADR is number 0054 if no other branch takes it first.

### Postures, and the only safe way to grow

A closed set of posture slots, each with a box and an eye height, covers what packs ask for. Free names would have no trigger. The first version has **`standing`, `sneaking`, `swimming`** (sprinting in a fluid, off the ground) and **`flying`**; `seated` arrives with the block component `seat`. A slot left out uses the standing box, so today's sneaking player does not shrink. Crawling on a key is left out: all eight button bits are used, so it needs a new bit in `modes` (seven are free).

At the start of a tick, inside `step_player`:

1. The input and the state give the wanted posture.
2. If its box lies inside the current one, take it.
3. Otherwise test it at the same feet with `overlaps_solid`. Free: take it. Solid **or not loaded**: keep the current posture and ask again next tick.
4. Never push, lift or teleport to make room. While its body cannot stand, a player keeps the small box and moves at sneaking speed. Only noclip skips the test; leaving it inside blocks already follows the "stay inside" rule, which must then read the new box.

Quake III and Source do the same: stand only if the tall box fits, otherwise stay down ([bg_pmove.c](https://raw.githubusercontent.com/id-Software/Quake-III-Arena/master/code/game/bg_pmove.c), [gamemovement.cpp](https://raw.githubusercontent.com/ValveSoftware/source-sdk-2013/master/src/game/shared/gamemovement.cpp)). The feet stay the anchor, so saved positions remain valid. The eye used by the rules changes at once; only the camera is smoothed.

A server-side change of **body** follows the same fit rule and is written where `follow_rights` writes abilities. It costs the owner one correction, as an ability change does. Login and respawn use the existing `place`, which already lifts a player out of blocks, once it takes a body.

### Bounds and cost

The cost of a move is the number of cells its sweep reads, so size matters more than speed. Computed for one sweep, worst alignment, with the row below included:

| Body (width × height) | Walking, all axes 0.13 | Sprinting at terminal fall | Fastest sprint flight, diagonal |
|---|---|---|---|
| 0.6 × 1.8 (today) | 16 | 24 | **216** |
| 1 × 2 | 45 | 54 | 343 |
| 2 × 3 | 96 | 112 | **512** |
| 3 × 4 | 175 | 200 | 729 |

**Proposed: refuse a body whose worst sweep passes 512 cells**, computed at load from its largest posture, its own speeds and the engine's largest multipliers (surface × 2, fly level × 8). A large creature that cannot fly passes easily. The number is a starting point: these are counts, not timings, and one tick can sweep several times (move, step, snap, climb, ledge).

Nothing can tunnel at any speed, because `move_aabb` clamps against every cell of the sweep. A speed cap is therefore a cost bound, not a correctness one. Resolved values are clamped to engine limits once, at the end, so future effects from several packs cannot exceed them together. Creatures will also need a budget in cells per tick, and to simulate only near players (INV-30); that belongs to their own ADR.

## The complete parameter table

Every field is optional. "Omitted" is the exact engine integer in use today. All bounds are **proposed**. Shares are written as decimals and stored in thousandths.

**Rules for deriving.** An omitted field short-circuits to its integer, as `GroundMotion::accel` already does on ordinary ground. A top speed `V` and a momentum `m` give the acceleration `V - damp(V, m)`. A half-life gives `m` through `retention`, which exists in [swim.rs](../crates/game_sim/src/physics/swim.rs). A jump height gives a velocity through `velocity_to`, which searches with the real step ([surface.rs](../crates/game_sim/src/physics/surface.rs)).

### Shape, per posture

| Field | Unit | Omitted | Bounds | Derives to |
|---|---|---|---|---|
| `width` | blocks | half-width 1,229 | 0.2 to 4 | half-width, rounded; the box is square |
| `height` | blocks | 7,373 | 0.2 to 4 | box height |
| `eyes` | blocks above the feet | 6,636 | above 0, below `height` | reach origin, camera, light sample |

Other postures inherit each missing value from `standing`. If a posture sets a lower `height` without `eyes`, validation asks for `eyes` rather than guess.

### Ground: `walk`

| Field | Unit | Omitted | Bounds | Derives to |
|---|---|---|---|---|
| `speed` | blocks/s | acceleration 196 (4.31) | 0.4 to 12 | walking acceleration |
| `sprint` | × walk | 254/196 of the walk (254) | 1 to 3 | sprinting acceleration |
| `sneak` | × walk | 59/196 of the walk (59) | 0 to 1 | sneaking acceleration |
| `backward`, `sideways` | × speed | 1 | 0.1 to 1 | scale on the wish direction |
| `half_life_ms` | ms | momentum 43,780 (about 57 ms) | 15 to 1,000 | momentum; a surface's slip lengthens it in proportion |
| `stop_half_life_ms` | ms | same as `half_life_ms` | 15 to 1,000 | momentum without input |
| `step_up` | blocks | 2,304 | 0 to 2, below `height` | `step_up` height |
| `step_down` | blocks | same as `step_up` | 0 to 2 | ground snap |
| `edge_guard` | `never`, `sneaking`, `always` | `never` | – | refuses a move whose drop exceeds `step_down` (new mechanism) |

Half-lives match the vocabulary of `FluidMotion`. The report translates them for the author: 57 ms is 90 % of the speed in about 0.19 s and a stop in 0.28 block (computed).

### Air, jump and fall

| Field | Unit | Omitted | Bounds | Derives to |
|---|---|---|---|---|
| `air.speed` | × walk | 36/196 of the walk acceleration (36; about 0.98 of the walk speed) | 0 to 2 | air acceleration |
| `air.sprint`, `air.sneak` | × air speed | 1 | 0 to 3 | same |
| `air.half_life_ms` | ms | momentum 61,542 (about 367 ms) | 50 to 5,000 | air momentum |
| `jump.height` | blocks | velocity 1,138 (rises 1.293) | 0 to 8 | `velocity_to` with the body's gravity |
| `jump.min_height` | blocks | same as `height` | 0 to `height` | rise if JUMP is released at once (new; one predicted flag) |
| `jump.sprint_boost` | blocks/s | 0 | 0 to 10 | forward speed added by a sprinting jump (new) |
| `jump.coyote_ms` | ms | 3 ticks | 0 to 500 | ticks, rounded |
| `jump.buffer_ms` | ms | 4 ticks | 0 to 500 | ticks, rounded |
| `fall.gravity` | blocks/s² | 126 (27.7) | 2 to 100 | units/tick²; also the minimum rebound, twice that |
| `fall.falling` | × gravity | 1 | 0.5 to 3 | gravity while going down |
| `fall.max_speed` | blocks/s | 8,192 (60) | 1 to 60 | terminal speed |

Gravity is authored directly and the time to the apex is only reported. Accepting height, gravity and time together would give three numbers for two unknowns. Vertical drag (64,659) stays an engine constant, because `max_speed` and `gravity` already express its visible effects.

### Fluids, climbing, flight, reach

| Field | Unit | Omitted | Bounds | Derives to |
|---|---|---|---|---|
| `swim.speed`, `swim.sprint`, `swim.rise`, `swim.current` | × the fluid's | 1 | 0 to 3 | multiplied before `per_tick` |
| `swim.sink` | × the fluid's | 1 | -1 to 3 | negative: the body floats up |
| `swim.wade_depth` | blocks | 1,638 | 0 to `height` | deepest fluid it jumps from |
| `swim.ledge_reach` | blocks | 2,457 | 0 to 2 | how high it looks for a way out |
| `swim.ledge_kick` | blocks/s | 819 (6) | 0 to 12 | speed out of the fluid |
| `climb.up`, `climb.down`, `climb.sideways`, `climb.sneak_down` | × the block's | 1 | 0 to 3 | multiplied before `per_tick` |
| `fly.speed` | blocks/s | 298 (10.9) | 2.5 to 12 | flight acceleration at level 0 |
| `fly.sprint` | × fly speed | 596, exactly 2 | 1 to 2 | same |
| `fly.vertical` | blocks/s | 205 (7.5) | 2 to 7.5 | vertical acceleration |
| `fly.half_life_ms` | ms | momentum 52,429 (about 104 ms) | 30 to 2,000 | flight momentum |
| `reach` | blocks from the eye | 20,480 (5) | 0.5 to 8 | client aim; the server adds its one-block slack |

### Response to blocks, and modes

| Field | Unit | Omitted | Bounds | Derives to |
|---|---|---|---|---|
| `feels.slip`, `feels.bounce`, `feels.drag`, `feels.carries`, `feels.lift` | share of the block's effect | 1 | 0 to 1 | 0: that block component does nothing to this body |
| `can.walk`, `can.sprint`, `can.sneak`, `can.jump`, `can.climb`, `can.swim`, `can.fly`, `can.noclip` | `bool` | `true` | – | a mode the body is capable of |

A switch says "cannot"; a zero stays an ordinary value. Roblox gives the same advice for jumping ([Humanoid](https://github.com/Roblox/creator-docs/blob/main/content/en-us/reference/engine/classes/Humanoid.yaml)). A body with `can.swim: false` still feels the fluid's sinking and current but cannot rise by itself.

### What is not a body parameter

| Thing | Where it belongs | Why |
|---|---|---|
| The right to fly, noclip, maximum fly level | `MoveAbilities`, from roles | Permission, granted by the server. The level table stays an engine constant because role and server settings read it. |
| Edit cooldown, reach slack, rate limits | engine and `server.ron` | Rhythm of play and network tolerance, not anatomy. |
| Head bob, field-of-view effect, eye and step smoothing, hold or toggle | `client.ron` | Comfort. Xbox's guideline 117 asks that players can turn such effects off ([XAG 117](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/117)); a pack must not force them. Any speed effect is relative to the body's own walk. |
| Slip, bounce, climbing speeds, drag, belts, updrafts | block components | They describe the block. The body only scales them. |
| Swimming speeds, half-lives, current | the fluid's motion | Same reason. |
| Health, breath, safe fall height, fall damage | Gauges | No gauge exists yet. |
| Timed boosts and slows | Gauges and effects | They need named sources, an end tick and a cap. |
| Extra jumps, wall jump, glide, dash, mantle, slide | one later component each | Each is a mechanism with its own predicted state, not a number of every body. |
| Turn rate | Creatures | A player's heading is the input itself. |
| Weight, pushing, knockback, selection box | Creatures and combat | Bodies do not interact today. |

## Authoring: a file, a parent, a change, a verdict

### Example (proposal, not a format that exists)

`content/mossholm_survival/pack.ron` gains one line, `player_body: "player"`, and `bodies/player.ron` is empty, which gives today's player exactly:

```ron
// PROPOSAL. Every field omitted: the engine's body, bit for bit.
()
```

A heavier body in a neutral namespace, `bodies/heavy.ron`:

```ron
// PROPOSAL. Illustrates the format; values to be play-tested.
(
    // based_on: "ns:other",   // one parent: this pack's, or that of a pack it depends on
    postures: (
        standing: (width: 0.9, height: 2.4, eyes: 2.2),
        sneaking: (height: 1.9, eyes: 1.7),      // width from standing
    ),
    walk: (
        speed: 3.6, sprint: 1.5, sneak: 0.35, backward: 0.7,
        half_life_ms: 110,
        step_up: 0.5625,
        edge_guard: sneaking,
    ),
    jump: (height: 1.15, coyote_ms: 100),
    fall: (gravity: 32.0),
    swim: (speed: 0.8, sink: 1.5),
    climb: (up: 0.7),
    feels: (lift: 0.4),
    reach: 5.5,
    can: (fly: false),
)
```

Computed for this body: walking acceleration 94, 90 % of the speed in 0.37 s, and a jump that really rises 1.148 blocks in 8 ticks.

### How another pack changes one part

There are two cases, in the order they should ship.

**A new body from an existing one.** `based_on` copies a parent field by field. There is one parent, a depth limit (proposed 4), and cycles are refused. An omitted field stays omitted through the chain, so exactness survives. This lets a **variant game pack** depend on the survival pack and name its own `player_body`. `pack_set` already loads that combination, although such a pack must today also bring its own `worldgen.ron` and character file.

**A change to a body of another pack.** A file in `body_changes/` names its target and sets only some fields:

```ron
// PROPOSAL: content/other_pack/body_changes/jump.ron
(of: "mossholm_survival:player", set: (jump: (height: 2.2)))
```

The pack must hard-depend on the target's pack. Changes apply before children read their parent, so a body based on the player inherits them. The merged body is validated whole, and an error names every file that contributed.

**The conflict rule.** Two packs that set *different* fields both apply. Two packs that set the *same* field to different values are **refused at load, naming both files and both values**, unless one hard-depends on the other: then the dependent wins, because its author chose to. This follows the repository's own worldgen fragments, whose conflicts are "never settled by load order" ([fragments.rs](../crates/game_content/src/worldgen/fragments.rs)), and ADR 0040, which dropped `replace` because the winner would follow alphabetical names. The counter-examples are clear: Bedrock tells add-on authors not to override the player, since one pack wins and the other may stop working ([guidelines](https://learn.microsoft.com/en-us/minecraft/creator/documents/practices/guidelinesforbuildingcooperativeaddons)), and Luanti's raw override lets each mod erase the previous one ([docs](https://docs.luanti.org/for-creators/player-physics/)).

**The blocker.** This second case cannot work for a third-party pack until a world can list extra packs: such a pack depends on the game, and `pack_set` ignores it. Worldgen fragments have the same gap. It deserves its own small ADR, because it also affects ids, `world.ron` and removal.

Combining effects ("+10 % from this, +20 % from that") is not a file change. It belongs to Gauges, with named sources, summed percentages and one final clamp, as Minecraft's attributes and Unreal's GAS do ([Attribute](https://minecraft.wiki/w/Attribute), [GASDocumentation](https://github.com/tranek/GASDocumentation)).

### Validation: refuse, warn, report

Refuse only what cannot work, since many odd bodies are legitimate creatures. Report every problem of every file at once, each with the file, field, value, limit and a fix.

| Verdict | Cases |
|---|---|
| **Refused** | Unknown field or posture; NaN, infinity or a value out of bounds. |
| | Eyes at or above the head; `step_up` not below the smallest height; `min_height` above `height`. |
| | Unknown parent, cycle or too deep a chain; a parent or target outside the pack's dependencies; two packs in conflict. |
| | A **resolved** speed in a dead zone, checked by simulating from rest, straight and diagonal, for walk, sneak, air and flight at its slowest level. A share of exactly 0 is allowed and means no movement. |
| | A worst sweep over 512 cells; an apex not reached within 1,024 ticks; more than 256 bodies (proposed). |
| | `player_body` outside a game pack, or naming no body. |
| **Warning** | `step_up` at or above the real jump; a real jump between 0.9 and 1.0 block, just short of a full block. |
| | A posture larger than `standing` on any axis (it will often be refused in play). |
| | `can.jump: false` with a jump height, or any field a switch makes useless. |
| | A width above 1 block: floors, belts and currents are read under the middle only. |
| | Narrower than the camera's near plane: Luanti lets such a view see through walls ([#17103](https://github.com/luanti-org/luanti/issues/17103)) *[title only]*. |
| **Reported only** | Each value with its origin (engine, parent, change); real jump height and time to apex; time to 90 % and stopping distance. |
| | Widest gap walking and sprinting, from the simulation; lowest opening per posture; cells of the worst sweep. |
| | Speeds outside the walk and run clips' range; box height against the model's. |

The client repeats the range checks when it decodes the snapshot, with a bounded count read before allocating (INV-19), and refuses a non-canonical encoding as it does for blocks. An unknown body id received later is a typed error and a disconnection, never an index.

## Failure modes, and the test that prevents each

**The golden trajectory comes first.** INV-05 still lists it as planned, and today's determinism tests only compare two runs of the *same* build, so a refactor that changed both runs alike would pass. Record position, velocity and `MoveState` for every tick, from today's code, over scripted inputs: walk, sprint, sneak, diagonal, jump, coyote, buffer, step up and down, slippery floor, bounce, climb, web, belt, updraft, wade, swim, ledge, flight at several levels, noclip and leaving it. A human accepts it (INV-15).

| Failure | Test |
|---|---|
| The refactor changes the player | The golden, unchanged. Each derived integer of the default body equals its constant. A proptest runs the old step (kept in test code) against the default body over random worlds and inputs. |
| Growth passes through a wall | Beside a one-block wall, under a ceiling, at the world's edge, beside an unloaded chunk: grow, push for 60 ticks, stay on the same side. Mutation check: remove the fit test and see it fail. |
| One caller keeps the old size, eye or reach | An end-to-end client and server test with a second body: placing a block at its head, reaching from its eye, login inside blocks, rescue from noclip. Then remove `player_aabb(feet)` and the public constants, so the compiler finds what is left. |
| A tall or wide body spawns inside blocks | First spawn goes through `place`; test a 2-wide body beside a rise. |
| Client and server derive different values | `snapshot_determinism.rs` with a non-default body, through the real snapshot bytes, 600 ticks. |
| A server-side body change desyncs | In-memory client and server: exactly one rollback per change, none for a posture chosen by input; one case with a client lead beyond 20 ticks. |
| Posture edges | SNEAK pressed and released on consecutive ticks; a change on the tick of a jump, landing, step or fluid entry. |
| A hostile or broken pack | One rejection test per row of the validation table; arbitrary snapshot bytes never panic. |
| Unbounded cost | A proptest over random valid bodies: the sweep stays under the bound computed at load. Then a bench at 0.6, 1, 2 and 4 blocks wide. |
| Overflow | The extremes of every range together, in debug (which panics on overflow) and release. |
| Slow bodies stand still | The dead-zone check at the exact boundary: ground 11 and 12 straight, 16 and 17 diagonal; gravity 8 and 9. |
| Pack order changes the result | The same packs in every discovery order give the same bytes; a conflict is refused in both orders. |
| A saved player's body disappears or grows | Load with a missing body (engine default, with a warning) and with a larger one (lifted, or the spawn point). |
| A fly grant bypasses the body, or the reverse | The four combinations of grant and `can.fly`. |

## Implementation steps

Each step is one small change with its own gate. **No field parses before it acts**, so the pack format opens late, complete.

1. **ADR and golden.** The ADR (amending 0008, 0026, 0051), a glossary entry separating **Body** (moving box and movement) from ADR 0043's *body shape* (the look), and the golden trajectory.
2. **The body as a parameter.** `Body::DEFAULT` and `BodyMotion` in code; `step_player`, `motion_at`, the walk, swim and flight branches take it. *Gate: golden unchanged.*
3. **Every other reader.** Placement, rescue, edits, aim, camera, light samples, animation thresholds, debug boxes. First spawn uses `place`. *Gate: no public size, eye or reach constant left.*
4. **Derivation.** Outcomes to integers, dead-zone and cell checks, composition with surfaces. *Gate: proptests over the whole range; default exact.*
5. **`BodyState`.** The component, replicated and predicted, appended last; still only the default body. *Gate: both wire goldens reviewed, changelog entry, rollback tests.*
6. **Postures.** Slots, growth rule, camera smoothing outside replay. *Gate: the wall tests; `reviewer`.*
7. **New movement rules, one change each.** Edge guard; minimum jump height and sprint boost; backward and sideways; `feels`, `swim` and `climb` shares; `can`. *Gate: golden unchanged each time.*
8. **The pack format.** `bodies/*.ron`, `based_on`, `player_body`, `SharedContent`, snapshot, `CONTENT_HASH_VERSION` 12, byte accounting. *Gate: preimage golden reviewed; hostile values.*
9. **The author's tools.** Bodies in `cargo xtask content-report`; a second body played on the real game; then reload of body files in single player.
10. **Changes from other packs.** After the decision on extra packs: `body_changes/` and the conflict rule.

Step 8 has a side effect: a changed content hash makes the server judge generated chunks again when a world opens (checked in [startup.rs](../crates/game_server/src/startup.rs)). Tuning a jump would then trigger a check meant for blocks. If that becomes noticeable, store a blocks-only hash for that purpose.

## Decisions left to the owner

1. **How does a world add a pack that depends on the game?** *Recommendation:* a list of extra packs in `world.ron`, in its own ADR, after step 9. Until then, a variant game pack covers the need.
2. **Two packs change the same field: refuse, or let the last win?** *Recommendation:* refuse, unless one depends on the other.
3. **Should the survival pack's player use the new possibilities (a lower sneaking box, an edge guard, a flat swimming box)?** *Recommendation:* not in this work. Ship them off, then try each in game; Minecraft's sneaking box is 1.5 blocks high ([Hitbox](https://minecraft.wiki/w/Hitbox)).
4. **Limits: 4 blocks on a side, 512 cells per sweep, reach 8?** *Recommendation:* accept as provisional and confirm with the bench. Raising a limit later breaks no pack; lowering one does.
5. **Half-life, or "time to 90 % of the speed", for acceleration?** *Recommendation:* half-life, as fluids already use, with the other figure in the report.
6. **Does the component name a body from the first version?** *Recommendation:* yes. Postures already require a predicted component, and one number more avoids a second protocol change for creatures.
7. **Fold into protocol version 14?** *Recommendation:* yes if it is still unreleased, as its changelog says; otherwise 15.

## What remains unverified

**In this repository.** Nothing was compiled: every signature here is a sketch, and the computed figures come from a Python copy of the formulas. The composition of a body's own half-life with a slippery surface has no existing code and needs its own proof. `move_aabb` has never been timed against width, so 512 cells is a guess at a safe ceiling. The shipped model's exact height was not measured. The call-site counts are a text search, not a compiler's answer.

**In lightyear 0.31.0.** Its behaviour was read, not run. One point needs a test: during replay, a confirmed value for exactly the replayed tick is written *before* that tick is simulated. That is harmless when replay starts at the last confirmed tick, and was not proven otherwise. Corrections deeper than 20 ticks are ignored, so a very late client could keep a stale body. When remote players become interpolated, `BodyState` must change at the displayed time too, or they will shrink too early.

**In the outside evidence.** Quantum's statements are *[page summary]*. The parameter ranges come from no published standard, and no controlled study was found comparing outcomes with coefficients for modders, or comparing jump values. No published movement cost for 1,000 players in a comparable game was found. No source states directly that a step height above the jump makes jumping pointless; that warning is reasoning.

## Conclusion

The work is less about adding numbers than about removing assumptions. Most of the mechanism already exists for blocks: authored outcomes, a hashed snapshot, integer derivation, exact defaults. What bodies add is the first simulated value that can change *size*, and with it the first way through a wall. That is why the growth rule and its tests deserve more care than any parameter.

The question also reaches beyond bodies. The shared container is where the sky and gauges will live, and the missing "extra packs" list limits every future mod, not only one that wants a higher jump. Settling those two early is worth more to the modding goal than any single field in the table.
