---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2027-01-01)
date: 2027-01-01
decision-makers: the owner
consulted: none
---

# ADR-0107: What improves a stack is a file, which the stack carries by name

## Context and problem statement

An enchantment, a gem and a rune are one thing: a stack that does more than its type says (step C8 of
`docs/specs/item-components.md`). Where is that kept, what may it change, and how do the client and the server count the same when
it changes how fast a hand mines?

## Decision drivers

- Splitting, joining, saving and losing an improved stack must not be a second set of rules (INV-23), nor a migration.
- What the client predicts (mining, reach, blows) stays the same on both sides, for its own player and for those it watches.
- Which improvements there are, how one has them and what they are called is the packs'. The engine has no table to make them.

## Considered options

1. **A file of a pack says what it changes; the stack carries its name and level in the data compartment of the engine's pack; what
   changes a body is a status.**
2. Columns of their own on a stack, and a formula of `game_sim` for each value they change.
3. Nothing in the engine: scripts keep data and give what they like.

## Decision

Chosen: **1**.

> Summary: in the context of stacks that do more than their type, facing prediction and the safety of stacks, we choose files that stacks carry
> by name, and statuses for what they do to a body, to have no second rule for either, accepting that a bonus of the hand begins when the
> server says so and not at the press.

1. **The file** `rules/improvements/<name>.ron`: the items it is `on`, its `levels`, what it `excludes` or the `group` it shares, and `changes`, a closed
   list: `strike`, `wear`, `amount_given`, `throws_more`, `gives`, `gives_struck`, each for a first level and each one more. A script reads the level for the rest.
2. **On the stack**: names and levels in the compartment `mossholm` of its data (ADR 0050), 16 at most, in name order: two stacks improved alike have
   the same bytes, and join. A name no pack has any more stays, does nothing and is told as unknown.
3. **What changes a body is a status** (ADR 0086). `gives` gives one, once more for each level, while the item is in hand or worn. How fast it mines, how
   far it reaches and how fast its blows follow are fields of statuses that both sides count already, for every player seen. The specification had
   `mine`, `reach` and `recover` of their own: they are left out.
4. **Told**: the content hash and the snapshot carry each name, its `levels`, `on` and `excludes`, so that both sides say alike what a recipe makes. The
   improvements of a stack go with the label of its mark (`UiToClient::Label`). The others are told only that what is in a hand, lies, flies or is worn is improved (amended on 2027-01-01, protocol 84: of a hand alone until then).
5. **How it is had**: a recipe's `improves`, on the ingredient that `keeps_data`; `items.improve` of a script; `/improve`, a cheat. All ask
   `ImprovementTable::raised`, which alone says why not. A recipe that it refuses gives way to another that the same things fit, in a grid
   and in a block that works alone; where there is none, the grid shows what it would make, veiled, with the reason (amended on 2027-01-01:
   until then it showed nothing).
6. **What a block gives more** is asked of the entries of its `drops` that say `improved: true`, and refused with `itself`: a block that gives itself would be
   copied by being placed and broken.

### Consequences

- Good: no migration, no new operation on stacks, nothing new to predict.
- Good: a pack's improvement of the hand may do all that a status does.
- Bad: a bonus of the hand waits for a round trip when the item is taken, as every status of an item does.
- Bad: an improved item uses one of the statuses a body may have for each it gives.
- Bad: names in the data of each stack: a hundred bytes or so for a few improvements, within `stack_data_bytes`.

### Confirmation

- Tests of the table of cases of the specification, one each; of the two ways of a recipe, client and server; the golden files of the protocol.

## Why the other options were not chosen

- **2**: every place that counts a hand (ten of them, on both sides, for the player and for those it sees) would add a second thing up, and a
  stack would have a second rule for joining and saving.
- **3**: a script cannot change what a blow takes before it lands without being asked at each, and two mods' improvements would not know of each other.

## When to reconsider

- A bonus that must act at the very press: then statuses of the hand are to be predicted, for all of them.
