---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted
date: 2026-12-20
decision-makers: project owner (accepted 2026-12-20)
consulted: Claude agent (research `reports/Interaction and gates.md`, notes in `research_notes/Interaction and gates/`)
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
- References: ADR 0013, 0014, 0029, 0031, 0033, 0034 (and its amendment of 2026-12-19), 0035, 0038, 0039, 0040; `reports/Interaction and gates.md`.

## Amendment (2026-12-22, block components K1; status Accepted, 2026-12-25): `interact` toggles, cycles or sets one property

Accepted by the owner on 2026-12-25; the decision above stays as accepted (the interact edit, the expected state, one owner per property, `swing`, never closing on a player). Plan `docs/specs/block-components.md` (K1 step C, built at K9 and K10); research `reports/Generic block components and behaviours.md` ("`interact` generalises `swing`") and `research_notes/Generic block components and behaviours/surfaces_and_toggles.md` part B. On 2026-12-22 the owner chose richer engine components before scripts (ADR 0050). A lever, a lamp, a momentary switch or a block with modes all need "a press changes one property"; today only `swing` does that, for one three-value gate. Every engine studied reads the state, computes the next value of one property and writes it; Vintage Story's `ExchangeOnInteract` does it as data.

- **The component.** `interact(property: "…", action: toggle | cycle | set("value"), revert_after_ms: None | Some(n))`, per type (root list only), at most one per block. `toggle` needs a `bool` property and flips it; `cycle` writes the next declared value, wrapping; `set` writes one declared value, and a state already holding it gives nothing to do (`NotInteractive`). `revert_after_ms` (milliseconds, as the fluids' `delay_ms`) is compiled to ticks at load (rounded up, a bounded range, an error at its line). It is allowed only with `toggle`, or with `set` to a value other than the **rest value**, the property's value in the type's default state. With `cycle` it is a load error, since a timed cycle is a `set`. Visible effects (light, shapes, appearance, ADR 0051's surfaces) come from the new state's permutations, never from the action. The engine names no property (ADR 0039).
- **One owner.** Its `RULES` row needs nothing (a lamp has no facing) and excludes `swing`, because one press makes one transition: a block holds one of the two, so they never own the same property. `fluid`'s row also gains `interact`. `RULES` names components, not their arguments, so the property-level rule stays the load check beside it: a property named by two owners (`swing`, `interact`, ADR 0053's `timed`, later a script's transition) is an error at the second owner's line. Properties that traits generate are already reserved.
- **One shared resolution.** `resolve_interact` keeps its order and its checks: a loaded single cell, `expected`, the hit on the selection, a transition, and no player in the new state or around its neighbours. Its transition step asks `swung`, then the new pure `interact_result(registry, state) -> Option<BlockId>`, both in `game_sim`, which the client's prediction and the server run alike. Compare-and-set: of two players in one tick, the first applies; the second finds another state and gets `Stale`, the existing refusal (`EditResult::Rejected` with the actual state), and its client rolls back. A retransmitted intent meets the same refusal and changes nothing. A press on a timed interact in its pressed state does nothing: `interact_result` gives none, so the client predicts nothing either.
- **Timed revert.** On apply, the server queues a scheduled block event (ADR 0052) in the cell's chunk: due at now plus the revert ticks, carrying the cell and, as its expected state, the pressed state just written. When it fires, a cell that no longer holds exactly that state drops it (broken, replaced, or changed by another path). Otherwise it writes the same state with the property at rest, through the server's own edit path: journaled, `BlockChanged`, neighbour updates and ADR 0038's supports. It needs no capability and does not count against a player's edit caps. If the reverted state would hold a player (the same `state_obstructs` and `neighbours_obstruct` test), the revert is queued again after `revert_retry_ticks`, at most `revert_retries` times, then skipped. The client predicts the press, never the revert: a predicted revert that the server dropped or delayed would flicker. There is **no persisted queue**: the pressed state is the record of what is owed. When a chunk loads, or the server starts, the acquire task's scan (ADR 0052) queues a revert due at once for every cell in a pressed state. It reads the palette first, so a chunk whose palette holds no pressed state costs no cell read. The remaining time is not kept, so a press cut short by an unload reverts early. Reverts fire only in observed chunks, within the scheduler's budget, so the cost follows presses, never loaded blocks (ADR 0029).
- **Server limits.** The existing checks stay: `mossholm.interact`, reach from the server's eye, a loaded chunk, the edit bucket and the modified-chunk caps. New in `server.ron` (ranges and defaults at K9 and K10, `config-template`):
  - a per-player interact bucket (`interact_burst`, `interact_refill_ticks`), spent on top of the edit token, because each toggle makes every client in view relight and remesh, and the server do neighbour updates and write a journal row;
  - `max_reverts_per_chunk`: when a timed press cannot queue its revert, the press is refused, so a block is never pressed without a revert owed;
  - the two retry settings above.
- **Protocol.** `Edit::Interact { block, face, hit, expected }` already carries enough, so no field and no variant is added. The action comes from the content, `swing`'s side from the server's own copy of the player position, and the press reads only the cell. Two things change:
  - The registry snapshot gains each type's interact: `0`, or `1` then the property's index, the action's tag, `set`'s value index and a timed flag. The delay is not sent, because the client never predicts the revert. This means `CONTENT_HASH_VERSION` + 1 and the preimage golden.
  - `Interact` now has a wider meaning, so a client and a server of different builds would disagree on which blocks answer.

  Both go into `PROTOCOL_CHANGELOG.md`: folded into v14 if it is still unreleased at K9 (as this ADR's own changes were), else `PROTOCOL_VERSION` + 1 with the golden updated for the owner's review. `EditResult::Rejected` carries no reason, so the new refusals (a full revert queue, the interact bucket) add no bytes.
- **A replay after a revert.** The expected state guards against a duplicate only while the cell differs, and a revert brings it back. The intent channel is `OrderedReliable`, so lightyear removes transport duplicates. A hostile client could still replay a press once per revert period, within its interact bucket. K9 closes that by refusing an `EditRequest` whose `seq` is not above the session's last one; the field exists, so no byte changes.

Considered options: (1) keep `swing` only and add one special component per kind of toggle: each would be a new snapshot field, rule row and resolver for the same read, compute and write; (2) **this generic `interact`**, chosen: one rule set, data only, and `swing` kept beside it for its away-from-the-player choice (folding it in is a later owner decision); (3) a full trigger, condition and action layer now: rejected for now. Bedrock removed its data-only event language after an experiment of about eight years. The plan places a thin, closed rule layer (K21, its own ADR) after the four core components, on this same transition core and scheduler.

Confirmation (tests first, K9 and K10):
- Load: each action's load errors (a `toggle` on a non-bool, a `set` value not declared, a timed `cycle`, a timed `set` to the rest value, a delay out of range), `interact` beside `swing` refused, and a second owner refused at its line.
- Resolution: two presses on one cell in one frame (the second `Stale`, both clients end on the server's state), a duplicate, a press in the pressed state (`NotInteractive`, nothing predicted), a press into a state that would hold a player refused, and prediction equal to the server's result in-process.
- Revert: it fires at its tick, a stale entry is dropped after a break or a replacement, a player in the way gets the bounded retries then the skip, a full queue refuses the press, a chunk unloaded while pressed reverts at once on load, a kill test (an interrupted world owes the same reverts), an idle world costs zero, and a replayed `seq` is refused.
- Called into question if a timed block needs its remaining time across an unload, or if the interact bucket proves too tight for ordinary play.

Open questions for the owner:
- After a revert is skipped (a player stood in the way through every retry), the block stays pressed until its chunk next loads, and a press on it does nothing. Should such a press queue the revert again (server-only, no state change), or should the skip be enough?
- Should `cycle` accept an explicit order (a subset of the values, as Vintage Story's `exchangeStates`), or keep the declared order in v1?
- Rest value = the property's value in the default state: is that acceptable, or should the component name the value it reverts to?

**As built (2026-12-22, K9; for the owner's reading):**

- The action is compiled at load into one table, what a press writes from each value of the property (or nothing): `toggle`, `cycle()` with optional `values` and `wraps: false`, and `set(value)` with an optional `from` are the same to the registry, the snapshot (`CONTENT_HASH_VERSION` 11: the property, the table, the faces, a sneaking byte) and `BlockRegistry::pressed`, which stands for the `interact_result` above.
- Two parameters more than planned, by the owner's rule that a component comes with all of its own: `faces` (sides of the local frame, turned with the block) and `sneaking` (`refused`, `either`, `required`). The faces are a rule of the shared resolver; sneaking is the client's gesture only, since the edit does not say it and nothing depends on it.
- A press that changes nothing (a one-way `set` already done) is refused by the client's own prediction, never sent, and places no block instead.
- The timed revert, its settings and the refusal of a replayed `seq` are K10's: without a revert, `expected` alone stops a replay.

**As built (2026-12-22, K10; for the owner's reading):**

- The file writes `revert: (after_ms: 1500, to: "false")`. `to` names the value gone back to and may be left out (the default state's): this answers the open question on the rest value. The range is 100 ms to a day.
- A timed `cycle` is allowed, unlike above: every press starts the time again, and the property goes back to `to` once nobody pressed for that long (a dial that winds down). A timed `set` to the value it goes back to stays an error.
- **Nothing goes to the client.** A timed `toggle` is compiled into a table that answers at rest only, so the client predicts exactly the presses the server accepts; the time and `to` are the server's, beside `collapse` (`ServerRules::reverts`). Neither the snapshot nor `CONTENT_HASH_VERSION` changes, and the timed flag above is not needed.
- What a cell is owed follows its state, not the press: any change of a frame that leaves a pressed state (a press, a placement) owes a revert, any other drops it. A block placed pressed, where `to` is not the default's value, therefore goes back too.
- `max_reverts_per_chunk` became `max_scheduled_per_chunk` (1024 by default): the presses of one frame may exceed it by themselves, never a later one.
- **A revert is never given up**, unlike the bounded tries above: since a timed press answers at rest only, a skipped revert would leave the block pressed for good in a chunk that never unloads. It tries again every `revert_retry_ticks` (10) while a player stands in the way; the cost follows the players there, within the tick's budget. `revert_retries` is not built, and the first open question is moot.
- A revert that finds no room among the modified chunks waits for it. Being no player's change, it shares with the flows a bound of one client's quota (a review of K10: blocks left pressed in many chunks would else fill the server's cap as they load again), so a flood can delay the reverts of chunks just loaded, never those of a press made since.
- The value gone back to must be one a press answers from: anything else is a load error.
- A replayed `seq` is dropped unanswered where the intents are read, and counted with the other dropped requests.
- `cooldown_ms` (in the plan's parameter list) is not built: only the server would know it, so each refused press would flicker on the client that predicted it. A `revert` gives the pause between two presses, and the press rate bounds a player.
- The first user is the survival pack's `stone_button`.

## Amendment, 2026-12-26 (Proposed): `use`, a press that changes nothing

A mod's block opens a screen on a right click without a state to change (ADR 0050). The action `use` compiles to the press table with property 255 and no value: the client predicts the state it had, the server accepts it, saves and tells nothing, and the scripts hear it. It names no `property` and has no `revert`. The snapshot's layout does not change.

## Amendment, 2026-12-27 (Proposed): `worked`, a press that depends on what is in hand

A block's `worked` component lists what things in hand make of it (`docs/specs/item-components.md`, C3): an item, a tag or a class of tools with its least tier, then another block (`into`) or other values of its properties (`set`), and if wanted the `faces` pressed, the states it is for (`when`), `above: clear`, how many of the item go (`takes`), the item left for them (`leaves`) and a loot table that comes out of the block (`gives`). The first rule that fits is the one.

- **It is an ordinary `Edit::Interact`**, with its expected state, reach and rates: no new message. The names are resolved at load into `WorkedTable`, which travels with the recipes in the registry snapshot (`CONTENT_HASH_VERSION` 30), so both sides follow the same function (`game_sim::worked_by`). `gives` and `leaves` are the server's alone.
- **The block's own answer goes first** (`swing`, `interact`), and nothing is worked while sneaking, which is the client's gesture as before.
- **The message does not say what is in hand.** The server uses the stack it counts in the slot selected; where blocks are free no stack is held, and the item the client last said it holds counts, since nothing is taken. A slot changed in the few ticks before a press is applied may have it refused: it is undone like any other.
- **To work a block takes the right to build** as well as the right to interact, and an area whose blocks may be used does not let them be worked: it changes the block as a break and a placement would.
- What it costs is in the tick's transaction with the block: uses (`costs.work`, 1 without it), or the items taken. What is left for them goes in the inventory, else lies where the block is.
- What would not stand once worked is refused, unlike a press, whose states are one block's.
- A fluid taken or poured with what is in hand is not a press of a block but two edits of their own (ADR 0047, amendment of the same day), which come after the block's answer and what works it.
- Not built: a half of a mixed cell, sounds and particles of its own, and a mod's say of its own before it. Until then a script is asked `blocks.on_using`, as for any press, and cannot tell that the block will change: one that guards a place with `on_breaking` and `on_placing` alone does not guard it from that. An area does.
