---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2027-01-01)
date: 2026-12-26
decision-makers: the owner
consulted: Claude
---

# ADR-0086: Gauges, harm and statuses are pack data the server judges, that scripts may read and change

## Context and problem statement

Nothing measures a player: no life, no breath, no poison. Fluids already declare harm that acts on nothing (ADR 0047), and the block components `hurts` and `cushions` wait for it. The owner wants all of it in `.ron` files, any pack making its own gauge or status, and asked on 2026-12-26 that it be designed with the Luau scripts being built (ADR 0050). Who describes a gauge, who computes it, and what is left to a script?

## Decision drivers

- A pack adds a gauge, a status or a kind of harm without engine code and without replacing another pack's.
- The server decides (INV-01); what changes the way a body moves is predicted exactly (INV-05).
- The cost follows what happens, not how many gauges exist (INV-30).
- A script that fails, is slow or is absent never stops a rule of the world.

## Considered options

1. **Rules as data run by the engine; scripts hear what happens and ask for changes.**
2. Scripts compute the gauges (what Vintage Story does with code mods).
3. Fixed life and hunger in the engine, with numbers to tune.

## Decision

Chosen option: **1**. Option 2 calls every script for every player all the time, against the budget of ADR 0050, and cannot be predicted: scripts never run on the client. Option 3 gives no pack its own gauge.

> Summary: in the context of packs that own every rule, facing scripts that are bounded and never predicted, we choose gauges, harm and statuses as pack data computed by the engine, with events and commands for scripts, to get rules that hold whatever a script does, accepting that a rule the files cannot say waits for a script's reaction, one tick later.

1. **Three kinds of files**: `gauges/`, `harms/`, `statuses/`. The content hash holds what a client reads of a gauge (its name and bounds), and nothing of a harm nor of a status: what a client predicts of a status is carried by the player that has it, so changing one asks nothing of a client. The word "effect" stays that of particles (ADR 0083), in files and in the script API.
2. **A gauge is a value, a rate and the tick they were true at.** Its present value is worked out when asked. The server acts only when a rate changes or a bound or a mark is reached, at a tick known in advance. It counts the world's clock (ADR 0052) while its player is in the world.
3. **Changes of a status add up whatever their order**: amounts first, then percentages of a same value summed together, then the bounds.
4. **What changes a movement is a status**, replicated and predicted with the tick it ends at. No script and no gauge writes a speed. A gauge a movement spends (a sprint) is computed in `game_sim` on both sides; the others are the server's, sent when their rate changes.
5. **Harm goes through one place**: kind, amount, source, then immunities, resistances, the gauge, its end. Fall, breath, fluid, block, status, command and script all use it.
6. **Scripts** get events after the fact and commands judged by the server. None is asked for leave before harm: what must be refused is data (a status that shields, a protected area), as the owner decided for areas on 2026-12-26.
7. **The display** of each pack is added to the others' (`assets/ui/hud/<name>.ron`), which closes the open point of ADR 0071. A client reads a gauge by name, with no script.
8. **Looks are the clients'**: `assets/statuses/<name>.ron` and `assets/harms/<name>.ron`, found by name, neither hashed nor sent. A player's statuses come with it (4); the harm that last struck it comes as a name and a count (`PlayerHurt`, protocol v47), replicated to those who see the player and never predicted: how much it took is told to nobody else.
9. **An item is consumed by holding its use** (`consumed` of `items/<name>.ron`, protocol v48). The client says when it starts and stops, never that it is done: the time is the server's. What goes, what it leaves and what it does are one commit. Nothing of it is predicted but the gesture.
10. **A block's rule may act on players** (`harm`, `give`, `end` of `responds`, ADR 0058), at a distance written in it. **A place may be harmless**: data the server keeps (an area, `safe_spawn_blocks`), so no script is asked before a harm (6).
11. **What a gauge shows is a status it gives** (`gives`), as long as a test holds, decided by that gauge alone and not saved. No value of a gauge goes to the others for it (2). How a status is borne is an entry of the character's animations (ADR 0074).
12. **A status alone moves a gauge's highest value** (`max`, protocol v62), and what is worn or held will by the status it gives. The gauge says what becomes of what its player has: it stays, cut at the bound, or it stays as full as it was. The client is told the bound with the value. No bound kills, and a status that a gauge gives moves none.

13. **What is in hand gives statuses** (`held.gives` of `items/<name>.ron`, protocol v63), as a gauge does: it alone decides of them, they are not saved, and a status given so is given by nothing else. So a potion and a ring have each their own. A status may change **the hands** (`hands`: how fast they mine, how far they reach); it travels with the status, and one shared function bounds it for both sides. The time of a block counts it tick by tick, and the tool named only while it is in hand: judged at an end alone, what is taken out for an instant would serve for the whole block. There is no second system of bonuses. **What is worn gives them the same way** (`worn.gives`, ADR 0100), once for each item, and one of these may move a gauge's highest value (12): it is not put away by scrolling the bar. As its player enters, they are given before its gauges are brought within their bounds.
14. **A status may let a body do what it could not** (`allows` of `statuses/<name>.ron`, protocol v65): `fly`, and `glide`, a movement only a status gives. It amends "a flight is a right": the right (`mossholm.fly`, ADR 0026) and a mode's flight (ADR 0099) stay what they were, and a flight may also be lent, by the server, to a body for as long as a status lasts. What is lent is less than the right: the base speed at most, which a status only lowers, and never through blocks; and it is no cheat, since the packs of the world say it. `cannot` wins over `allows`, a dead player does neither. The client follows both to the very tick the status ends, as it does the rest of a status (4): its fly key asks for the right or the loan. **A glide** has no key of its own: JUMP held in the air, on the way down. Its speeds are the body's (`glide` of `bodies/<name>.ron`), in percent of which a status changes them. A fast fall is slowed over a few blocks, and a fall is forgotten once the body is held up, not when the wings open: opened at the last instant, they save nobody. When a loan ends in the air its player falls, and is harmed as by any fall: only a right taken away spares it.

15. **A pack changes a gauge of a pack it depends on** (`rules/gauge_changes/<name>.ron`, 2026-12-31): a field, a status given, or one of its changes, which have a `name` for it. Its own file stays as it is. The rules are those of creatures (ADR 0097) and bodies (ADR 0055): two packs that say one thing of a gauge otherwise are refused at the load, both files named, unless one depends on the other, which then has the last word; the order they are loaded in never decides. It is done before `GaugeTable` is made, so that the clients are told a gauge as it comes out, in the same layout.
16. **A pack changes a status of a pack it depends on** (`rules/status_changes/<name>.ron`, 2027-01-01), by the same rules as a gauge: any field, what it does to a gauge by the gauge's name, and `without` for what goes.

### Consequences

- Positive: a gauge at rest costs nothing; rules hold with no script; a script adds what the files cannot say.
- Negative: a new `CONTENT_HASH_VERSION`, a new `PROTOCOL_VERSION`, a migration and more commands and events in the script API, all numbered after the scripts' own work lands.
- Negative: a status given by the server costs its player one correction when it changes a movement.
- `ignites` and `extinguishes` of a fluid's contact are replaced by the statuses it `gives` and `ends`: the engine names none.

### Confirmation

- A gauge read once after an hour equals the same gauge read at every tick (proptest).
- Client and server replay the same spending of a gauge under delay and loss without a lasting difference.
- With no change under way, the tick of 1,000 players with ten gauges each does no work for them (counted, not timed).
- Called into question if a pack needs harm refused by a computation that no data can say.

## Open points and references

- Attacks, armour, creatures and spreading fire: their own ADRs.
- Plan, fields and cases: `docs/specs/gauges.md`.
- Read on 2026-12-26: Hytale's stats, effects and damage as its community documents them (https://hytale-docs.pages.dev/modding/ecs/entity-stats, https://hytale-docs.pages.dev/modding/systems/entity-effects/, https://hytale-docs.pages.dev/modding/systems/damage/); how Unreal adds up modifiers (https://gas-reference.pages.dev/reference/modifier-formula/); a gauge replayed by prediction (https://fish-networking.gitbook.io/docs/manual/guides/prediction/creating-code/advanced-controls). No code taken.
