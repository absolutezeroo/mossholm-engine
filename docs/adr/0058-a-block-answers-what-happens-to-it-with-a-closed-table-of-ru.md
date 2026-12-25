---
status: Accepted (2026-12-25)
date: 2026-12-23
decision-makers: absolutezeroo
consulted: Claude Code (block components plan, step K21; research `reports/Generic block components and behaviours.md`, "A thin rule table, compiled at load, is the safe middle layer")
---

# ADR-0058: A block answers what happens to it with a closed table of rules, on the server

> Accepted on 2026-12-25: asked whether to accept it, the owner left the decision to the agent that day, with thorough research wherever there was a doubt. It was checked against the code first; the differences are in the amendment "As built, checked on 2026-12-25".

## Context and problem statement

Each component of the plan is one behaviour with its parameters: a press toggles, a block falls, a block pushes. A pack that wants two of them to work together has nothing to say it with: a plate that opens the door beside it, a button that sends a block out, a lamp lit while water touches it, a clock. Scripts (ADR 0050) will do it one day, and much more. The question is what data alone may say before then, and how it stays readable, bounded and safe on a server of 1000 players with packs nobody has read.

The research found one language of this kind that was removed (Bedrock's block events, whose weak points were a command string inside the data and conditions written as text) and one that lasts (Java's enchantment effects: hooks the engine owns, a closed list of typed effects, conditions written in place).

## Decision drivers

- Two blocks of two packs can work together without knowing each other.
- The server's cost follows activity (INV-30): a world where nothing happens costs nothing, whatever its blocks could answer.
- A stop, an unload or a crash leaves no block waiting for what will never come.
- A pack's mistakes are found when it loads, with file, line and field.
- The line to scripts is written down, so that the table never grows into a language.

## Considered options

1. **A component `responds`: a list of rules (events, states, a test, actions), every part a closed list of the engine's**, run by the server.
2. The same, predicted by the client when every part allows it.
3. A signal system of its own first (a strength carried by wires), every mechanism an input or an output of it.
4. Nothing before scripts.

## Decision

Chosen option: **1**. Option 2 puts the table in the content hash and the wire format and needs every event on the client; it can come later for rules a press starts, as nothing here prevents it. Option 3 answers one need (carrying a signal far) and will be built on `told` when it is decided (`signal` in the plan). Option 4 leaves the components side by side.

**The component.** `responds(rules: [(on: [..], when: {..}, if: .., do: [..])])`, on the type (never in a permutation: `when` says the states), at most 16 rules.

- **`on`**, at least one event of the block, each made by the engine:
  - `pressed`: a player's press was taken (`interact` or `swing`, ADR 0041);
  - `changed`: the block came to its cell or changed state, whatever did it;
  - `fluid_changed`: the fluid of its cell came, went, rose or fell, the block staying as it is (it needs `holds_fluid`, as does the test `filled`);
  - `beside(sides)`: a cell across one of its sides changed, block or fluid;
  - `told(word, from)`: a block across one of these sides told it `word`, a full name (`ns:word`) any pack may say and hear;
  - `after(ms)`: it has been in its state that long; again each `ms` while it stays in it;
  - `loaded`: its chunk came into the world (for a block of several cells, the chunk of its first);
  - `stepped_on`, `stepped_off`: a player's feet came on it, or left it; `entered`, `left`: a player came into its outline, or left it (the outline a player aims at, so a plate without collision has them).
- **`when`**: the states it answers in, as in a permutation. Every state when left out.
- **`if`**: one test, read from the world when the rule runs: `beside(blocks, when, sides, at_least)` (how many of these sides touch one of these blocks or tags, in one of these states, a fluid counting as the block it is), `filled(by)` (a fluid in its own cell), `occupied` (a player is on it or in it), `chance(percent)`, and `all`, `any`, `not` of them, at most 16 in all and 4 deep.
- **`do`**, one to eight actions, in order: `change(property, action)`, with `interact`'s own actions (`toggle`, `cycle`, `set`); `turn_into(block, keeps)`; `tell(word, sides)`.

**One event, one rule.** The rules are read in the file's order, and the first that answers the event in this state, with its test met, is run; the others are not. It is the rule of the looks by state (ADR 0022), and it makes what a rule does known when the pack loads: from each state, one state.

**A block of several cells is one block** (ADR 0056). What happens to one of its cells happens to it, once: an event is kept for its first part, its sides are the sides of every cell that touch no other cell of its own, a word goes out by all of them, `occupied` and `filled` are true when they are of one cell, and what one part becomes is not beside the others. Heard part by part, a door whose lower half touches a pressed plate and whose upper half does not would open and close for ever. `when` never names `part`.

**A rule's changes are an edit's.** They are made whole or not at all: every part of a block of several cells (ADR 0056), refused in a player's body or without room among the modified chunks, and then tried again after `revert_retry_ticks` if the event still finds a rule. They are journaled, sent and followed by their supports, falls, flows and pushes as any change. What it tells goes only once they are made.

**Never in the same tick.** What a frame's changes bring about is judged at the next one at the earliest, on the world as it then is: an event is a reason to look, never a promise. So no rule loops inside a tick, and each tick judges at most `responses_per_tick` events, dealt among the chunks (`responses_per_chunk_per_tick`), only those some client holds; a change of several cells counts as so many. A player's steps and a time that has passed (`after`), which no change of the frame makes, are judged in the tick they are seen. Blocks feel only the players who may interact (`mossholm.interact`, ADR 0041): a step is an interaction made with the feet, and a visitor would else open with a plate what they may not open by hand. No block closes on anyone, felt or not.

**An event waits once.** One already waiting for the same block is not one more: both are judged together, at the first of their ticks. So blocks that answer each other faster than a tick can judge leave no more waiting than each has things to be told, and a pulse shorter than a tick may be missed. What waits is bounded in all and by chunk; past either bound an event is lost, counted, and the operator told once.

**A chain ends.** Each event carries how many rules it comes from. Past `max_response_chain` (256) it is dropped, counted, and the operator is told once: a pair of blocks that answer each other for ever stops after some seconds. What starts a chain anew is what no rule did itself: a player, `after`, a chunk that loads, and what a change brings about by the engine's other mechanisms (a push, a flow, a fall, a support lost), each held to its own budget; `interact`'s `revert` too, which is a press' own end. So a loop through one of them is a clock, not a chain: a signal a mover pushes away, comes back for and pushes again goes on as long as its chunk is held, at the pace of the pushes. A clock costs what its players keep loaded, and nothing when they leave.

**A block at rest owes nothing.** `after` never answers in a type's default state, the one the world is made of: refused when the pack loads. All `after` that answer in one state wait the same time, and a block has `after` or `interact`'s `revert`, never both, so a cell owes one change at most (of a block of several cells, the first alone) and shares the schedule of the reverts (ADR 0052). What is owed is read from the state: a chunk that loads finds it, and waits the whole time again.

**What is lost, and how a pack makes up for it.** Events are not stored. A stop between a change and its answer loses the answer, and a word told to a cell that is not loaded is not heard. A rule that must hold reads the world instead of trusting the event: `on: [beside(), changed, loaded], if: beside(..)`: `changed` for the block that is placed, or pushed, where the thing already is, `loaded` for the chunk that comes back. The pack's own blocks are written so: its door and its pistons answer the blocks of the tag `mossholm_survival:signals` whose `pressed` is true, and remember in a property of theirs (`powered`) that they did, so that a press by hand holds until the signal comes or goes. A piston does not look at its front, where it would push the signal away and start again. A test that reads a cell not loaded is not answered: the event waits for that chunk. Two blocks in one cell (`half_cell`) answer nothing, as neither has the cell's sides to itself.

**Server data.** The table is outside the registry, its hash and the snapshot: a client sees blocks change, and needs no new message.

**The line to scripts.** The table grows by events, tests and actions the engine implements, each with a fixed cost. Never by loops, variables, arithmetic, a search whose cost the file does not bound, a cell named by its position, or text run as code: those are ADR 0050's.

**Two tests of what is further** (2026-12-23, with `timed`, ADR 0053). `near(blocks, when, within, up, down, at_least)` is `beside` for the cells up to 4 away; the cells all the `near` of a rule look at are counted when the pack loads, 512 at most, a `sky_open` for 32 of them, so a rule's cost is still known before it runs; and an event whose rules look far takes that much more of the tick's budget (64 cells for one event). `sky_open` reads the open sky the server already keeps (ADR 0042): the cells above the block in its own chunk as they are, the chunks above as the tick before left them. Neither is an event: a change three cells away, or a roof built far above, tells the block nothing, and a rule looks when another event has it look. For a `timed` block they are looked at again when what they read changes (K16).

## Amendment: As built, checked on 2026-12-25

The decision is what the code does. Its bounds, said in full:

- **What a file may write**: `after` from 100 ms to 24 h; `chance` from 1 to 99; a word of at most 64 bytes; at most 16 names in a test; `near` with `within` from 1 to 4, `up` and `down` from 0 to 4, counted around the first cell of a block of several cells, its own left out.
- **`change`** writes a property the file declares, or the way the block faces; not that one for a block of several cells or one that pushes. **`turn_into`** comes once, alone, and never on a block of several cells. A rule that would change nothing in the states it answers in is refused.
- **Never with** `branching`, `collapse` nor `fluid`.
- **What waits**: 65,536 events in all and 4,096 in a chunk, constants of the code. Those that wait for a chunk not loaded count among the first alone.
- **What starts a chain anew** counts two more: a change made by `timed` or by `spreads`, each within its own budget.
- **The content report** lists no rule yet.

## Consequences

- Good: blocks of different packs work together through tags and words; one place to read what a block does.
- Good: no change of protocol, of stored format or of content hash.
- Bad: a plate whose outline gets lower when pressed lets go of a player held between the two heights and takes them again, until the chain ends: a pack that wants none of it keeps one outline.
- Bad: what a rule does comes a round trip after the press that caused it; the press itself is predicted.
- Bad: two blocks can still make a machine no one can predict, as in every game of the kind. Bounds, not proofs, keep it harmless.
- For later, each an entry of a closed list: sounds and particles (they need their systems), damage and loot (health, items), a neighbour's change (spreading, K17).

## Confirmation

- INV-37 and its tests: twice in a frame, a chain without end, a chunk not loaded, a player in the way, an unload, an idle world that costs nothing.
- `game_content`'s tests: each mistake of a file is named at its line; hostile sizes are refused.
- To look at again if packs copy the same rules from block to block (a named rule: it is so since the pack's door and its two pistons, see the open questions), or if the delay of an answer to a press is felt in play (option 2 for that case).

## Open questions

- Whether rules of a block in a chunk no client holds should run while another chunk of the same machine is held: today the machine stops at the edge of what players see.
  - Recommendation of 2026-12-25: keep it so. INV-30 has cost follow the players, and a rule that must hold already looks again when its chunk comes back (`loaded`).
  - Elsewhere too a machine stops where the world does not tick, and what goes on is asked for by name: `/forceload` and other tickets in Minecraft ([Chunk](https://minecraft.wiki/w/Chunk)), `core.forceload_block` in Luanti, 16 map blocks at most by default ([lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)). If machines must run unseen here, it is by such a bounded right to hold a chunk, in an ADR of its own.
- Whether `max_response_chain` should count in blocks of a line, once a signal exists.
  - Recommendation of 2026-12-25: no, it goes on counting rules. A line told from block to block takes a tick for each and ends at 256 blocks, 8.5 seconds away: that is what a signal is for. Its ADR should work out a whole line in one evaluation, as one event, as Minecraft's experimental wire does: turning off a line of 15 took the old one, wire by wire, 64 changes of strength where 15 do ([analysis of 24w33a](https://gist.github.com/SpaceWalkerRS/25052d03ff956b988c50a75a08619545)).
  - For scale, Minecraft Java stops at 1,000,000 updates in a chain by default (`max-chained-neighbor-updates`, [server.properties](https://minecraft.wiki/w/Server.properties)).
- Settled on 2026-12-25 by ADR 0075 (Proposed): the signal has its own component, a whole line is one event, and the door and the pistons read it instead of holding the same two rules, so that the named rule below has no use left in the game pack.
- **A named rule.** The condition above is met: `oak_door`, `piston` and `sticky_piston` hold the same two rules. Recommendation of 2026-12-25, not built: rules written once in a file of the pack and named by the blocks, put in their place when the pack loads, so that nothing changes when they run. To be decided with the signal, which may make those two rules needless.
- Whether the operator should see each block's rules in `cargo xtask content-report` with their cost: the rules are listed as written since format 17 (2026-12-25), with every other component; their cost is known when the pack loads and is not shown.
