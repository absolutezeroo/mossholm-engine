---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2027-01-01)
date: 2026-12-27
decision-makers: the owner
consulted: none
---

# ADR-0099: A mode is a file of rules, and each player is in one

## Context and problem statement

Until now a world that allowed cheats made its blocks free and its players safe, all of them, and its block bar listed
every block there is. The game needs survival and creative, chosen for each player, and a pack must be able to add a
mode of its own. What is a mode, who decides it, and what becomes of what a player holds?

## Decision drivers

- A pack adds a mode by writing a file; nothing in the engine knows the shipped ones (INV-16).
- The server decides, the client predicts by the same rules (INV-01).
- Cheats go back to what their name says: commands (ADR 0031).
- The owner's worlds behave as they did.
- No stack is made twice nor lost when a mode changes (INV-08).

## Considered options

1. **A file of independent rules for each mode; one component, its number, on each player.**
2. A closed enum in the engine, as ADR 0031 planned (`GameMode { Survival, Spectator }`).
3. A set of capabilities given by roles, with no mode.
4. For the catalogue: the client sends the stack it wants, whole (Minecraft).

## Decision

Option 1.

1. **`modes/<name>.ron` holds rules, each of one effect alone**, from a closed list the engine adds to. What a file
   leaves out is survival. No code asks which mode a player is in, only what one of its rules says.
2. **`PlayerMode(u8)`** is the mode's place in the table both sides have (content hash, registry snapshot). It is set by
   the server alone, replicated to everyone and predicted by its owner.
3. **Rights and modes are apart.** Building takes the mode's `builds` and the capability `mossholm.build`. Flight comes
   from the mode or from `mossholm.fly`. A mode gives no command, and flying by one's mode is no cheat.
4. **The mode in force** is the one saved with the player, else the world's, chosen at its creation. One no pack has any
   more leaves its player in the world's, and its name stays saved for the day it comes back.
5. **A world made before modes** is in the first mode whose blocks are free if it allows cheats, else in the one its
   game proposes: what its players knew.
6. **Each mode names the set of slots it holds** (`inventory`); modes that name the same one share it. What a player holds
   stays under its own owner in the database. A change puts those stacks aside and brings the others back in one
   transaction. Life, hunger, statuses and cooldowns are the player's, whatever the mode.
7. **The catalogue names an item, and the server makes it** (`SlotAction::Take`), judged at each request by the mode's
   `catalogue`, bounded by a stack. The client sends no stack, no data and no wear.
8. **One path changes a mode**, whoever asks (`ModeChanger`): mining, consuming and the open screen end, grids are given
   back, stacks are exchanged, abilities follow in the same tick.
9. **A pack changes a mode of a pack it depends on** (`rules/mode_changes/<name>.ron`, 2027-01-01), a rule at a time. Two that say
   one rule of it otherwise are refused, unless one depends on the other. Not `proposes_cheats`, which the form that makes a
   world reads before any pack is chosen. Done before the table is made: both sides know the mode as it comes out.

### Consequences

- Positive: a mode that mixes both of the shipped ones is a file. Cheats and free blocks no longer go together.
- Negative: what is thrown, or put in a chest, by who builds freely is there for the others; a pack may forbid throwing.
  A mode numbers at most 64, and a player keeps at most 32 sets of slots.
- What changes: `PaysForBlocks` and `PaidBuilding` are gone, the bar always shows the inventory, `/mode` is added, and
  placing asks for the item in hand in every mode.
- Amends ADR 0031: its closed `GameMode` is not made. A spectator that others do not see still needs its visibility
  filter; the rest of it is a mode's rules.

### Confirmation

- Each rule is tested alone, and with a mode that mixes them.
- An exchange cut at any point leaves every stack once (`game_persistence`'s kill tests).
- Called into question if a pack asks for a rule that depends on the item, the place or the hour: scripts do that.

## Pros and cons of the options

### 2. A closed enum
- Pro: the least code.
- Con: the modes are the engine's; every rule ends up asking the mode's name (171 times in Vintage Story's public code).

### 3. Capabilities alone
- Pro: nothing new.
- Con: a role is a person's rank on a server: building freely for an hour would change who may do what.

### 4. The client sends the stack
- Pro: any data on any item, at once.
- Con: the source of Minecraft's impossible items; everything it may carry has to be checked again.

## Open points and references

- A hidden spectator; copying what a block keeps when it is picked; items that break or are placed only on some blocks.
- `docs/specs/items-in-the-world.md`; ADR 0009, 0024, 0031, 0091.
