---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2027-01-01)
date: 2026-12-27
decision-makers: the owner
consulted: none
---

# ADR-0100: What is worn lies in slots of the player that packs declare

## Context and problem statement

An item in hand gives statuses (ADR 0086, point 13). Things to wear need places of their own, which a pack adds to
without the game knowing it, and which are kept with the player. Who names these places, where are the stacks kept, and
what does an item find again when the packs of its world change?

## Decision drivers

- The engine and the game know no slot: a mod adds its own, and the game's inventory shows it (INV-16).
- No stack is lost nor made twice, whatever pack is added or taken out (INV-08, INV-23).
- One system of bonuses: the statuses.
- What exists for stacks (moves, death, throwing, modes, labels) serves without being written again.

## Considered options

1. **A range of slots of the player's own inventory, numbered by the content, each item naming its slot.**
2. A new owner of stacks, `Worn(player)`, beside the inventory and the containers.
3. A table of the world that gives each slot's name a number for ever, as for the blocks.
4. Slots known to the engine: head, chest, legs, feet.

## Decision

Option 1.

1. **`worn_slots/<name>.ron` is a slot** `pack:name`, with its `order` and how many there are of it (`count`): 32 in all.
2. **An item names the slot it is worn in** (`worn.slot`), and goes in no other. The slot says nothing of what it takes: a
   list on each side would have two places to change for one item.
3. **What is worn is in the player's inventory from slot 8192 on**, one item a slot. The operations, the journal and the
   messages are those of every slot. What counts, pays, sorts, makes or collects reads the slots before 8192 alone;
   what a player loses, throws at its death or sets aside with its mode is all of them.
4. **No number is kept.** They follow the content's order. Whenever an inventory changes, and as its player enters, each
   stack that is not where its item is worn is put there, or goes to the inventory; with no room, it waits where it is,
   gives nothing, and is tried again when something moves. Each of these is an operation of the journal.
5. **A screen's group says `from: Worn`**, for the slots it names or for all that no other group shows. The numbers are
   worked out by the server once every pack is read, and sent with the screen.
6. **It gives statuses** (`worn.gives`), as what is in hand does, once for each item. One may move a gauge's highest
   value, which one given in hand may not.
7. **Harms wear it**: `durability.costs.harmed` names the harms that take uses from what is worn, when they took
   something from its player, those a script deals included.
8. **`by_use`** puts it on by its use, in exchange for what is there. That press does nothing else: no script is told
   of a use.
9. **Scripts** are asked before a player puts something on or takes it off, and may refuse the whole action
   (`items.on_wearing`, `on_taking_off`); what is worn otherwise than before is told after, whatever did it
   (`items.on_worn`, `on_taken_off`). No command puts anything on.
10. **The others see it** (2026-12-28). The server tells who sees a player, and that player, which items it wears, by
    their numbers (`PlayerWorn`), a few times a second at most. It knows nothing of how they look.
11. **What is seen of an item is said by its look** (`assets/items/<name>.ron`, `worn`), as skin layers and parts of the
    wardrobe (ADR 0082), put over the player's look: each in the place of the one the look has in its category or its
    slot, the first of two in the order of the worn slots. It may hide others (`hides`), never the body. Fifteen layers
    and twelve parts are drawn on one player: the body's, those of what is worn, then the look's own.
12. **An empty slot has a name and a picture**: its name is sent with the screens; its picture is a look
    (`assets/ui/worn_slots.ron`).

### Consequences

- Positive: no migration, no new owner in the database, no new message but the component the others draw by. A pack taken out leaves its player its things.
- Positive: two screens of two packs show the same slots, each its own way.
- Negative: whoever reads an inventory chooses between what is carried and all of it (`Inventory::iter`, `all`).
- Negative: a player whose inventory is full may have something in a slot where it does nothing. It is shown there,
  and can be taken out.
- Negative: an item is made for the bodies its layers are laid out for; on another, only its parts are seen.
- What is not decided here: the movements that it allows, and a player's choice not to show what it wears.

### Confirmation

`game_content`'s `worn/tests.rs`, `items/tests/held.rs` and `skins/tests/dressed.rs`; `game_server`'s `inventory/worn/tests.rs`, of which
`settling_keeps_every_stack` tries any stacks in any slots.

## The options not chosen

- **A new owner**: every path that takes, throws, sets aside or shows stacks would have a second one beside it, and an
  exchange with the inventory would be a transfer.
- **A table of the world**: it keeps the number of a slot no pack has any more, for a stack that must leave it anyway.
  The item says as much, and is right after any change of packs.
- **Slots of the engine**: a ring or a second back would wait for the engine.
