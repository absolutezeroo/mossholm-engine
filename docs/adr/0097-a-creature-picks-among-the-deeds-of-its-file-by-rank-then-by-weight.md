---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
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

1. **Rank first**: the highest rank whose test holds wins. **Weight within it**: a product of values from 0 to 1; what is
   far below the best is left out, then a draw by weight.
2. **What is under way is kept**: it weighs more, and is not left before its least time but for a higher rank.
3. **Needs are gauges, moods are statuses** (ADR 0086): no state of a mind that only the mind knows.
4. **Steps are a closed list run by the engine**, in Rust; what the list lacks, a script does (ADR 0050), asked for when
   something happens, never at every thought.
5. **A deed has a name**, so another pack adds, replaces or takes one away, as recipes and veins do.
6. **Chance is drawn from the creature's own number and the tick**: the same world, the same choices, so a test replays it.
7. **Only the server thinks.** The client is told what is done and shows it.
8. **Every thought can be explained**: what was picked, what was not and why, in the inspector. It comes with the
   minds, not after.

### Consequences

- Positive: hunger, fear and sleep come together by themselves; a new deed touches no other; a thought is a short loop.
- Negative: long sequences are awkward (a list of steps, else a script); weights are found by trying.
- What changes: a field of `creatures/`, tests shared with those of the gauges.

### Confirmation

- A creature with two equal deeds does not change more than once in its least time (proptest over inputs).
- One need left to itself is met before its gauge ends, on ground that allows it, over a thousand days (`creature-lab`).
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
