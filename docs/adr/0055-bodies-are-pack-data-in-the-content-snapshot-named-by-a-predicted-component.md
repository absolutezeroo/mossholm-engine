---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-22
decision-makers: the owner
consulted: Claude agent (research `reports/Data driven bodies and movement.md`, notes `research_notes/Data driven bodies and movement/`); plan `docs/specs/bodies.md`
---

# ADR-0055: Bodies are pack data in the content snapshot, named by a predicted component

## Context and problem statement

The owner said on 2026-12-22 that blocks have a rich vocabulary while the player has nothing. A player's box, eyes, reach, walk, jump, gravity, step, swimming and flight are constants of `game_sim`, so no pack can change them, and creatures would need a second set. How does a pack define a body, how do both sides simulate it identically, and how can a body change size without going through a wall?

## Decision drivers

- Prediction and replay stay exact (INV-05), and today's player does not move by one unit.
- One format for players now and creatures later; every useful parameter from the first version (the owner's rule for block components).
- Authors write what they mean (blocks, blocks per second), without knowing the tick rate.
- No pack can cause an overflow, a way through a wall or an unbounded cost (INV-30).
- Two packs that touch the player do not silently erase each other.

## Considered options

1. **Bodies beside the block registry in one hashed snapshot; outcomes authored, integers derived in `game_sim`; a small predicted component names the body and its posture.**
2. Bodies inside `BlockRegistry`.
3. Replicated resolved values (box, speeds) on each player.
4. Movement fields in `characters/player.ron`, the character's look.
5. Change nothing: a body waits for server scripts (ADR 0050).

## Decision

Chosen option: **1**, because it is the only one that keeps one source of truth for both sides, lets a client predict its own change of posture, and gives the sky and the gauges a place to live next.

> Summary: in the context of predicted integer movement, facing a player no pack can change, we choose bodies as validated pack data in the hashed snapshot, derived into per-tick integers by shared code and named by a small predicted component, to get one modifiable format for players and creatures with identical prediction, accepting a wider content container, a hash and protocol bump, and a rule for growing.

### The data

- A pack's `bodies/<name>.ron` holds typed parts, all optional: `postures`, `walk`, `air`, `jump`, `fall`, `swim`, `climb`, `fly`, `reach`, `feels`, `can`. The fields, units and bounds are the table of `docs/specs/bodies.md`.
- **An omitted field is the engine's exact integer**, not a rounded default. Today's jump, for example, rises 1.293 blocks: writing 1.25 gives another velocity. An empty file is therefore today's player, bit for bit.
- Authored values are outcomes. Lengths travel as 1/4096 block, speeds as thousandths of a block per second; `game_sim` derives the per-tick values with integers only, once, when content is installed.
- The game pack's manifest names the players' body (`player_body`), beside `player_character`. The look stays a separate file: it is read from each client's disk and never hashed.
- `based_on` copies one parent, field by field. Another pack changes some fields through `body_changes/`. Two packs setting **the same field to different values are refused**, both files named, unless one depends on the other (the owner's choice of 2026-12-22, the rule of world generation's fragments).
- Blocks and fluids keep the speeds they own (climbing, swimming, surfaces): a body scales them. What the server permits stays in `MoveAbilities` (ADR 0026, ADR 0031): a mode needs both the body's `can` and the grant. Comfort (head bob, field of view, smoothing) is the client's.

### The state

- `BodyState { body, posture }` is replicated to everyone and predicted by its owner. Index 0 is always the engine's body.
- Postures are a closed set: `standing`, `sneaking`, `swimming`, `flying`; a slot left out uses the standing box.
- **A body never grows without room.** `move_aabb` ignores a block the box already overlaps, so a box enlarged beside a wall could walk through it. A larger posture or body is taken only if its box is free at the same feet; a solid or unloaded cell keeps the current one, asked again next tick. Nothing is pushed or lifted.
- A change made by the server is written after the tick's simulation, where `follow_rights` writes abilities, and costs its owner one correction.

### Limits

Refused at load: values out of bounds, a speed so small that `damp` holds the body still, an apex never reached, and a body whose worst sweep reads more than 512 cells. The limits are provisional until benched; raising one later breaks no pack, lowering one does.

### Consequences

- Positive: a pack or a mod shapes the player and later creatures without code; every reader of the size, eyes and reach asks the body, so none can disagree; the snapshot can take the sky and the gauges the same way.
- Negative: a new `CONTENT_HASH_VERSION` and a protocol change (the next free numbers when each lands); the callers of the hash and the snapshot take the bodies beside the items (no container: three arguments are clear enough); retuning a body changes the content hash, so every client downloads the content again (the chunks a world generates are judged on its blocks alone, whatever its items and bodies).
- Negative: a pack that depends on the game is not loaded today (`pack_set`), so `body_changes/` waits for a world's list of extra packs, a separate ADR after this work (the owner's choice of 2026-12-22).
- The survival pack's player keeps today's movement. The lower sneaking box, the edge guard and the flat swimming box ship off, then the owner tries them one at a time.
- For agents and code: amends ADR 0008 (box and step height are no longer fixed constants), ADR 0026 (fly speeds belong to the body; the level table stays the engine's) and ADR 0051 (ordinary ground's constants are the engine body's); each gets its dated amendment with the step that applies it. `crates/game_sim/AGENTS.md`, `DESIGN.md` and the glossary follow with each step.

### Confirmation

- Two goldens recorded before the first change, unchanged at every step: `crates/game_sim/tests/golden_trajectory.rs` (long courses, compared on every OS) and `golden_movement_rules.rs` (each movement rule on its own, to the tick, and what it became when it differs).
- Each derived integer of the engine's body equals its constant; a proptest over valid bodies keeps the sweep under the computed bound.
- Growing beside a wall, under a ceiling and beside an unloaded chunk; removing the room test must make these fail.
- Client and server from the same snapshot bytes with another body give identical states.
- Revisit if a body change costs more than one correction, or if the bench shows the cell limit does not bound the tick.

### Amendment of 2026-12-30, awaiting the owner's approval

A body has one part more, `cling` (`speed`, `sprint`), and one switch more, `can.cling`, the only one that is off when it is left out: a file that says nothing stays as it was, and so does the player (ADR 0097 has the rest).

### Note of 2026-12-31, on the owner's word

`body_changes/<name>.ron` is written, the add-on packs being there (ADR 0072). A file names the bodies it changes, of packs that its own depends on (through others too), and what changes, in the words of a body's own file; so the players' own body, which is a file of the game pack, can be changed by an add-on.

- What is `based_on` a changed body has the change, unless its own file says otherwise.
- The rule above holds field by field, inside `walk` or a posture too: two files that say one field otherwise are refused, both named, unless the pack of one depends on the other's, which then has the last word. Two that say it alike are no clash. The order in which packs load never decides.
- A change is made before the bodies are checked and numbered: both sides get the bodies as they come out, in a snapshot whose layout, hash version and protocol do not move. A set of packs that changes nothing gives the same bytes as before.
- What a changed body comes to is held to the same rules as any other (a value in its range as its file is read, the rest by `game_sim` at the server's start), and what is wrong of it names its own file and those that changed it.
- Left out: nothing takes a field back to the engine's own exact value, and a pack that is no game names no body for players.

## Pros and cons of the options

### 1. Beside the registry, named by a component (chosen)
- Pro: one hash for what both sides play with; swapping an id rolls back safely. Con: the container's call sites.

### 2. Inside `BlockRegistry`
- Pro: no signature changes. Con: a block registry holding what is not blocks, and the sky and gauges would follow.

### 3. Replicated resolved values
- Pro: simplest to read. Con: every value becomes wire format, and a client cannot predict a change it causes itself.

### 4. In the character's look
- Pro: one file per character. Con: that file is generated, never hashed and read by each client from its own disk, so the two sides could move differently.

### 5. Change nothing
- Pro: no work. Con: scripts run on the server only, so every changed movement would mispredict.

## Open points and references

- lightyear 0.31.0 was read, not run: whether a confirmed value for the replayed tick itself is written before that tick needs a test (`docs/specs/bodies.md`, step 5).
- A body's own half-life on a slippery surface: the floor multiplies it by what it multiplies the engine's by, and leaves the same share of the speed (step 4, 2026-12-24). A slow body may then gain too little to leave its rest on such a floor: not refused. The engine's own body has the same fault, sneaking diagonally on the slipperiest floor a pack may write: the mend would move it, so the choice is the owner's (`docs/specs/bodies.md`, step 7).
- Reports: `reports/Data driven bodies and movement.md`. Related: ADR 0007, 0008, 0012, 0026, 0031, 0039, 0043, 0051.
