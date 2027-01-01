---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2027-01-01)
date: 2026-12-28
decision-makers: the owner
consulted: none
---

# ADR-0102: What a player does to a creature is a rule of its file, and what comes of it is saved with it

## Context and problem statement

Creatures live by themselves (ADR 0096, ADR 0097) and no player can do anything to them. Raising them (step V7 of `docs/specs/creatures.md`)
asks for four things the engine lacks: a press aimed at a creature, a feeling for one player that outlives a restart, young ones that
grow, and something passed from parents to young. How are they made without the engine knowing what a farm is?

## Decision drivers

- A pack makes its own farm animal, pet or machine-beast by `.ron` alone; the engine names mechanisms.
- The client says what it does, never what comes of it (INV-01). What is in hand and what comes out never double, nor vanish, in a crash.
- What is saved stays small, and nothing is worked out for creatures nobody is near (INV-30).
- One mechanism rather than one for each animal.

## Considered options

1. **Rules in the creature's file (`takes`), gauges for all that fills and empties, and another kind for each age.**
2. Components of the engine, one for each thing: `milkable`, `shearable`, `tameable`, `breedable`, `ageable`.
3. Events alone, and scripts that do the rest.

## Decision

Chosen: **1**.

> Summary: in the context of players who raise creatures, facing packs that will want others than ours, we choose rules, gauges and kinds that
> files put together to add no word of farming to the engine, accepting that a young one is a file of its own.

1. **The message** is `ClientIntent::UseOn { tick, item, creature }`: what is in hand, and which creature the client drew under its crosshair. Unlike a blow (ADR 0101)
   it names it: nothing is won by naming another within reach. The server checks reach, with a margin for how late it is drawn, and that no block
   is between; that the player may interact; the area's rules; the item in hand.
2. **`takes`** is a list in the creature's file; the first rule that fits the item, the creature and the player is done. It moves gauges and trust, takes the
   item, leaves another in its place, gives from a loot table, makes the creature another kind, and begins a deed that only such a rule may begin (`asked`).
   It is no use of the item elsewhere: no cooldown of the item, no script.
3. **What fills with time is a gauge**: milk, wool, an egg, the wish to breed. Gauges are already worked out from the clock, bounded and saved.
4. **Trust** is a number from 0 to 100 for one creature and one player, kept for 8 players at most, saved. Files read it by whom they speak of:
   `trusted(least)` and `stranger(under)`.
5. **An age is a kind.** `grows: (into, after_s)` makes one another kind when its time has come, in the same row, with its number, trust and traits. `based_on` lets
   the young one's file say only what differs. For clients the grown one is another creature: no message says that a kind changed.
6. **Traits** are numbers a file names, drawn from a creature's own number, or had from both parents when it was born, which is all that is saved of them. Each multiplies what
   moves one gauge, or what is given.
   **Two that are ready** by their own files (`breeds`) have young by a step of a deed. It asks; the birth is judged once all have thought, and paid by both only if one is born.
7. **What may be seen** of one besides what it does (its wool is gone) is a list of names in its file (`shows`), each with a test: the first that holds is told to the
   clients that know it (`CreatureEvent::Shows`), and its look says by which other look it is drawn then (`shown`). It is no other kind: it lasts as long as a gauge says,
   and what the creature is does not change.
8. **Saved** in the tick's batch, with the stacks that changed hands: all of it, or none.

### Consequences

- Positive: taming, milking, shearing, ageing, curing and a creature that a mod's fuel wakes are the same few rules.
- Positive: nothing new runs at each tick.
- Negative: a kind that has young is two files, two looks and two bodies.
- Negative: rests of deeds are not saved, so that what must last over a restart has to be a gauge. The pack reference says so.
- What changes: a protocol version; migrations (two tables, four columns of `creature`); fields of `creatures/` and of `assets/creatures/`. Creatures are not in the content hash:
  a client is told, for each kind it meets, which items that kind takes.

### Confirmation

- A test for each row of the cases of V7; the `server-authority-review` list for `UseOn`; the kill tests of `game_persistence` over a press that gives.
- `cargo xtask creature-lab --scene farm`: 500 fed in one tick keeps every tick under 16 ms.

## Pros and cons of the options

### 2. A component for each thing
- Pro: short files. Con: each new idea is Rust; the engine would speak of milk and wool (INV-16).

### 3. Scripts
- Pro: anything. Con: the first farm of every pack would be code; the same checks written again in each, and what is saved left to them.

## Open points and references

- What one that lives gives is drawn as what blocks and the dead give (ADR 0092), and lies where it stands: the bag is asked only for what takes the place of what was in hand.
- For the owner: nobody owns a creature; areas protect a farm. An owner (nobody else shears it) could be one more test, later.
- `docs/specs/creatures.md`, "V7: raising": fields, cases, sources.
