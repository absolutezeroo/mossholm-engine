---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2027-01-01)
date: 2026-12-27
decision-makers: the owner
consulted: none
---

# ADR-0097: A creature picks among the deeds of its file, by rank then by weight

## Context and problem statement

A pack must make a creature by writing data, from a hen to a boss, and another pack must be able to change it. What form
does a mind take in a file?

## Decision drivers

- Written and read by someone who is no programmer; a mistake is named at load.
- Another pack adds a deed, or changes one, without copying the file.
- It looks alive: needs that compete, some chance, no swinging between two choices.
- Bounded: a thought costs the length of a list, whatever a pack writes.

## Considered options

1. **A flat list of deeds: a rank, a weight worked out from needs, a test, steps from a closed list.**
2. An ordered list of goals with fixed priorities (Minecraft, Vintage Story).
3. A tree of instructions or behaviours with states (Hytale, most engines).
4. A planner that finds the actions towards a goal (GOAP).
5. Scripts alone.

## Decision

Chosen: **1**.

> Summary: in the context of creatures written by packs, facing minds that are either stiff or unreadable, we choose
> ranks for what must win and weights for what competes, to get creatures that live by their needs and can be
> extended, accepting a closed list of steps and tuning by watching.

1. **Rank first**: the highest rank whose test holds wins. **Weight within it**: a product of values from 0 to 1, then a
   draw by weight; what is worth too little is not begun.
2. **What is begun goes to its end**: only a deed of a higher rank cuts it, or its own `while`. No bonus to what is under
   way, no least time: nothing to balance, and nothing that swings.
3. **Needs are gauges** (the rules of ADR 0086), written in the creature's own file since nobody else has them; moods are
   statuses. No state of a mind that only the mind knows, but whom it knows of.
4. **Steps are a closed list run by the engine**, in Rust; what the list lacks, a script does (ADR 0050), asked for when
   something happens, never at every thought.
5. **A deed has a name**, so another pack adds, replaces or takes one away, as recipes and veins do.
6. **Chance is drawn from the creature's own number and the tick**: the same world, the same choices, so a test replays it.
7. **Only the server thinks.** The client is told what is done and shows it.
8. **Every thought can be explained**: what was picked, what was not and why (`/why`). It comes with the minds, not after.
9. **A group is found, not kept**: those around, the oldest first, who leads. No list to save, to mend when one dies or to tell.
10. **Creatures speak by calls**, noises with a name that others heed by moving a gauge of their own: never an order from
    one mind to another. What one was told of somebody it does not tell again, so an alarm ends by itself.

### Consequences

- Positive: hunger, fear and sleep come together by themselves; a new deed touches no other; a thought is a short loop.
- Negative: long sequences are awkward (a list of steps, else a script); weights are found by trying.
- What changes: a field of `creatures/`, tests shared with those of the gauges.

### Confirmation

- A creature with two deeds of one rank never leaves one before its end, however its needs move (proptest over inputs).
- One need left to itself is met before its gauge ends, on ground that allows it, over a day in the tests, as many as wanted in `cargo xtask creature-lab`.
- Called into question if more than a third of the game's own creatures need a script to do an ordinary thing.

## Pros and cons of the options

### 2. Goals with fixed priorities
- Pro: the simplest to write.
- Con: the hungry and the full do the same; a second priority, to be cancelled, has to be added (Vintage Story).

### 3. A tree with states
- Pro: any sequence, seen as a drawing.
- Con: its order is one author's: another pack cannot slip a branch in; Hytale's authors link every state by hand.

### 4. A planner
- Pro: finds ways nobody wrote.
- Con: a search for each thought, and choices nobody can explain.

### 5. Scripts alone
- Pro: anything.
- Con: every creature calls a script all the time, against the budget of ADR 0050.

## Open points and references

- `docs/specs/creatures.md`: fields, steps, sources.
- Added on 2026-12-29 with F3 of `docs/specs/fauna.md`, awaiting the owner's approval with the rest of this decision: the steps `attack`, `go_home` and `hide`, and the source `creature` of a
  harm. Blows land once all have thought, by where both are then, without putting anybody back: neither side is late, both are the server's.
- Added on 2026-12-30, awaiting the same approval: to fly is a pace (`fly`, `fly_fast`) of the steps there are, not steps of its own; what flies looks for no way, it goes over. So is to swim (`swim`, `swim_fast`), for one that lives in a fluid (`ways.fluids: lives`): up and down through it, never out of it.
- Added on 2026-12-30, awaiting the same approval: to hold on to blocks is a mode of the body (`can.cling`, off unless a file says so) that the shared simulation moves, asked for by a bit of `MoveInput` (protocol 78), and `clings` of `go_to`, the pace `climb` and the test `holds_on` for minds. Nothing is remembered but that it held on: what it holds is found again at each tick. Any solid block holds it, so that no block has to say so. No way is looked for over walls: the search stays the one of the ground.
- Added on 2026-12-30, awaiting the same approval: the step `circle`, and `beside` for `go_to`. A swarm is one creature: its look draws the others, the server knows nothing of them.
- Added on 2026-12-31, on the owner's word: point 5 is `creature_changes/<name>.ron`, for a creature of a pack that this one depends on, for several or for a group. It says a creature's own fields: a deed, a gauge, a call, a
  blow or a rule of `takes` by its name, any other field whole, and adds to the lists that have no names. Two packs that say one thing otherwise are refused, both files named, unless one depends on the other and
  comes last: the order in which packs load never decides. What is `based_on` a changed creature has the change. `replaces` in `world/spawns/` does the same for where they come from, as recipes do.
