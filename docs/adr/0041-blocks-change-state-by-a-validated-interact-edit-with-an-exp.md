---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted
date: 2026-12-20
decision-makers: project owner (accepted 2026-12-20)
consulted: Claude agent (research `reports/Interaction et portillons.md`, notes in `research_notes/Interaction et portillons/`)
---

# ADR-0041: Blocks change state by a validated interact edit with an expected state

## Context and problem statement

The owner's audit asks for the first block a player changes without breaking it, a fence gate, and before it, the rule its item D04-3 names: "permutations are not transitions: who may write a property, from which state". The audit's questions: who decides the opening, how a closing on a player is refused, how two simultaneous actions are arbitrated; the opening is persisted state, the side connections a derived variant (ADR 0034); a property has one owner, a change starts from an expected state and goes to an allowed result, one author wins, a presentation rule never writes a property; mutually exclusive variants are an enum.

The research found that Minecraft Java, Luanti and Vintage Story all flip whatever value they find: two players in one tick, or a duplicated packet, cancel each other out (our transport is UDP: duplicates are ours to handle). None refuses to close a door or gate on an entity; Minecraft's tracker holds years of players stuck, forced prone or crawling. Only Minecraft Java predicts on the client and acknowledges (since 1.19), which our edits already do (`EditRequest`, `EditAck`, `PredictedEdits`, ADR 0014). No engine describes transitions as data.

The owner's choices of 2026-12-20: the gate opens away from the player (as Minecraft), a gate joins walls of any material besides its own fences, and only players (not visitors) may open.

## Decision drivers

- Server authority: the client sends an intent, the server decides the result (INV-01, INV-02).
- Same answer on client and server: the change is predicted by the shared simulation.
- Concurrency and duplicates resolved by rule, never by packet order luck.
- Never trap a player in a block.
- Content as data: the engine names no property and no gate (ADR 0039).

## Considered options

1. **An `Edit::Interact` carrying the state the client expects; a transition declared by a component of the block; the server's checks shared with the client's prediction; a closing on any player refused.**
2. A blind toggle (`Edit::Interact` without an expected state), as Minecraft, Luanti and Vintage Story.
3. A transitions table in data (every allowed from/to pair) from the start.
4. Interaction through scripts only (ADR 0013), no engine rule.

## Decision

Chosen option: **1**.

- **The intent.** `Edit::Interact { block, face, hit, expected }` appended to `Edit` (variant 3): the aimed cell, its face and hit point as a placement's, and `expected`, the state id the client sees there. It rides the existing path: `EditRequest`, the rate limit, reach from the server's eye, loaded chunk, the modified-chunk caps (a change is an edit: it counts), the saves, `EditAck`, `BlockChanged`, the journal; the build cooldown is shared. Protocol: folded into the unreleased v14 (changelog, golden), as this version's other changes are.
- **The rule (D04-3).** A property has **one owner**, checked at load: its trait (`orientable`, `half`, `slab`...) or the one transition component that names it; a second owner is a load error. A transition writes only its property, only **from the expected state** (the request's `expected` must equal the cell's state, else a typed refusal answered with the actual state), only to a value its component allows. Within a frame, requests apply in order: the first wins, a later one on the same cell sees another state and is refused, so a duplicate packet is harmless without request ids. A presentation rule (permutations' components, appearances, connected variants) never writes a property. Mutually exclusive variants are one enum property, never two booleans.
- **The transition as data: `swing`.** A per-type component `swing(property: "open")` names an enum property of exactly three values, closed first, then the two open sides (`closed`, `front`, `back` in the pack's words; the component reads them by position, the engine knows no name). From closed, an interact opens it **away from the player**: the server chooses the side from the player's position it holds (never a value the client sends) relative to the block's facing; the client predicts with the same function and its own position, a disagreement corrected by the ack. From either open value, an interact closes it. The facing keeps its one writer (placement: the gate faces the player who places it, `placement_state`).
- **Never closing on a player.** A closing whose new collision would overlap any player's box (the toggler's included) is refused (`ObstructedByPlayer`), with the same overlap test placement uses, factored into one function in `game_sim`. Opening never obstructs.
- **The gate block.** An ordinary `orientable(family: horizontal)` block with the `swing` property and shapes per state through permutations: closed, a collision one block tall (fences' rule) and a selection; open, no collision, a selection still aimed at (the swung leaf's box toward the chosen side). It is not `connected`: its local left and right sides **offer a connection** to a list of groups (`connects_to: ["…:wood", "…:stone"]`, declared tags, ADR 0040), read by fences and walls when they derive their variant (`connection_mask` gains one clause: a neighbour offering a connection to my group on the touching face). The offer does not depend on the opening, so a swing never changes a neighbour's shape. A wooden gate offers to wood and to stone (the owner's choice: it joins walls of any material); a gate beside a wall is drawn lower (`in_wall`, a derived variant, never stored), in a later step.
- **Permissions.** A new capability `mossholm.interact`, held by the `player` role and above (not `visitor`, the owner's choice), checked before reach; refused as the usual `EditAck` refusal. The existing gap (`mossholm.build` registered but checked nowhere) is closed in the same step: `Place`, `Break` and `BreakPart` check it.
- **Persistence.** Nothing new: the property is the block's state, journaled and sent as any change. A block standing on a gate may fall when it opens (ADR 0038) unless the gate declares a constant `support`.
- **Mods.** A script's transitions (ADR 0013) will be owners of the properties they declare, under the same one-owner rule and the same expected-state check.

> Summary: in the context of the first block a player changes without breaking it, facing blind toggles that cancel each other, duplicated UDP packets and doors that trap players, we choose an interact edit carrying the expected state, transitions declared as data with one owner per property, the opening side chosen by the server away from the player, and a closing refused on any player, to make the result a rule of the server shared with the client's prediction, accepting a protocol change and a gate that is not a connected block.

### Consequences

- Positive: two players and duplicate packets resolve deterministically; nobody is trapped; D04-3's rule exists and is checked at load.
- Positive: interaction reuses every edit check, the prediction and the rollback; a mod's gate or door is data.
- Negative: a protocol change (v14 golden), a new capability; the open side as stored state means three values where a visual swing would have needed two.
- What changes for the code and agents: `game_protocol` (`Edit::Interact`), `game_sim` (`resolve_interact`, the shared overlap test), `game_server` (capability checks), `game_client` (right click on a block with a transition sends `Interact`, sneak places), `game_content` (`swing`, `connects_to`, the one-owner check), `game_voxel` (`connection_mask`'s clause, the offer per state). `GLOSSARY.md` gains *transition* and *interact edit*.

### Confirmation

- Tests: two interacts on one cell in one frame (the second refused, both clients end on the server's state), a duplicate request refused, a closing on the toggler and on another player refused, the open side chosen away from the player on both sides of the gate, a stale `expected` refused with the actual state, an interact on a block without a transition refused, a second owner of a property refused at load, a visitor refused, prediction equal to the server's result (in-process client and server), a fence and a wall joining a gate whatever its opening, across a chunk border.
- Called into question if a block needs more than one writer for a property (redstone-like power and a player): then a later ADR orders the owners.

## Pros and cons of the options

### 1. Interact with an expected state, transitions as data
- Pro: deterministic under concurrency and duplicates; predicted; no new channel.
- Con: a protocol change; a component per kind of transition.

### 2. Blind toggle
- Pro: simplest.
- Con: two players or a duplicate cancel out; the client cannot tell what it changed.

### 3. A transitions table from the start
- Pro: general.
- Con: no engine has one; no content needs one yet (the first three-value enum is this gate, served by `swing`).

### 4. Scripts only
- Pro: no engine rule.
- Con: no prediction (scripts run on the server), no rule for D04-3 before the Wasm host exists.

## Open points and references

- Steps (each its own PR): **I1** the protocol variant and `resolve_interact` in `game_sim` with the shared overlap test; **I2** the server (capabilities, checks) and the client (gesture, prediction); **I3** `swing`, the one-owner check, `connects_to` and `connection_mask`'s clause; **I4** the oak gate in the families with its looks, and the witnesses; then `in_wall`.
- Later: doors (two cells), trapdoors, power, locks and protection (a capability per claim), sounds and animation. Protection must count an interact that makes blocks fall (a block standing on a gate that opens, ADR 0038) as a change of the claim, not only as an interaction (review of I1-I2).
- References: ADR 0013, 0014, 0029, 0031, 0033, 0034 (and its amendment of 2026-12-19), 0035, 0038, 0039, 0040; `reports/Interaction et portillons.md`.
