---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-26)
date: 2026-12-25
decision-makers: owner (asked for a common contract and for `edit` and `world` to be untangled, on 2026-12-25; accepted the shape on 2026-12-26)
consulted: Claude
---

# ADR-0078: Block mechanisms are a domain under the world and the edits, with one contract

## Context and problem statement

What blocks do on their own (support, collapse, falls, pushes, flow, timed reverts, answers, processes in time, spreading, signals) grew inside `game_server`'s `edit`, one ADR at a time. `world` asked `edit` what a chunk that comes owes, `edit` asked `world` for its chunks and its sky, so neither could be read or changed alone. Their shared shape (follow the content's rules, take what a chunk owes, forget one that leaves, stay within bounds) was a habit, spread over about eight places, one of them the world's own limits. How is a tenth mechanism added without reading the nine others?

## Decision drivers

- One place says what a mechanism is and what adding one takes.
- A forgotten step is a compile error, as it is today, never a silent hole.
- The order of a tick is a rule of the game: read in one function, not worked out.
- No change of behaviour, format, setting or metric name.

## Considered options

1. **A domain `mechanisms` under `world` and `edit`**, a small trait, and structs taken apart without `..`.
2. **A registry of `dyn Mechanism`** the server walks at each tick.
3. **A crate of its own.**
4. **Change nothing** but the documentation.

## Decision

Chosen option: **1**. Option 2 hides the order of the tick, and cannot say that a push is judged with the supports or that a signal gives events to the answers: each mechanism's step takes other things. Option 3 would fix a boundary days after it was first drawn, for state and rules only the server uses; the domain can become a crate later, since it names neither of the two above it. Option 4 leaves the two domains tied.

> Summary: in the context of mechanisms that share a shape but not a step, facing two domains that named each other, we choose a domain under both and a trait for what is really common to get one place to add a mechanism, accepting that each one's step in the tick is still written by hand.

1. **`mechanisms` holds the rules and the state**: what a type does on the world's ids, what a chunk owes as it comes, what is due and where, the bounds. It never names `world` nor `edit`: what it needs of them is given to it (`OpenSky`, the revision of a chunk).
2. **`edit::frame` makes the changes**, a file per mechanism: writing cells, the journal, the messages.
3. **The contract is `Mechanism`** (`follow` the rules, `unloaded` a chunk) **and `Bounded`** (`clamped` bounds). What differs stays out of it: what each owes on arrival, and its step.
4. **`ContentRules`, `BlockUpdates`, `MechanismLimits` and `ChunkOwes`** each have a field per mechanism and are taken apart without `..`.
5. **`MechanismLimits` is a resource of its own**, no longer part of `WorldLimits`. The settings and their names are the same.

### Consequences

- Positive: `world` no longer names `edit`; the steps to add a mechanism are in `mechanisms.rs`.
- Negative: a mechanism is in two folders, its state and its step. Some of its items are open to the crate for its step.
- What changes for agents or the code: `crates/game_server/AGENTS.md` (the rule and the map), `DESIGN.md` (paths).

### Confirmation

`cargo xtask deps-check` refuses a new pair of domains that name each other, and `game_server edit world` is out of its list. The existing tests of every mechanism pass unchanged but for their imports. A mechanism whose state fits neither `follow` nor `unloaded` would call the trait into question.

## Pros and cons of the options

### A domain and a trait
- Pro: the compiler names what is missing; the order is read in one function.
- Con: the step of a mechanism has no common signature.

### A registry of `dyn Mechanism`
- Pro: one line to add a mechanism.
- Con: the order becomes data, and those that act on each other need a way around it.

### A crate of its own
- Pro: the boundary is kept by Cargo.
- Con: one more crate to build and document, for a boundary not proven yet.

### Change nothing
- Pro: no moved file for the branches under way.
- Con: every new mechanism makes the knot tighter.

## Open points and references

- Whether the domain becomes a crate: after the next mechanism is added to it.
- ADR 0029, 0033, 0038, 0045, 0047, 0052, 0053, 0057, 0058, 0060, 0075.
