---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2027-01-01
decision-makers: the owner
consulted: none
---

# ADR-0108: How dangerous a world is, is a file of the packs, changed any day

## Context and problem statement

The game gets creatures that hunt players (`docs/specs/monsters.md`). Some play to build and want none; others want more of them than the files say. Until now only
`creatures_strike_players` of `server.ron` spares the players of a whole server, and nothing keeps what is dangerous from coming. Who says how dangerous a world is, in which words, and what does it change?

## Decision drivers

- The engine does not know which creature is a monster, nor which levels a game has: packs say both (INV-16).
- It is changed while one plays, by who runs the world, and is found again the next day.
- Nothing is asked of a creature at each tick for it, and a world without dangers costs nothing (INV-30).
- A pack that is gone does not keep a world from opening.

## Considered options

1. **Dangers are files of the packs, `rules/dangers/<name>.ron`; a world keeps the name of one, and files of `world/spawns/` say that they are `dangerous`.**
2. A closed list in the engine (peaceful, easy, normal, hard), as most games of the kind have.
3. Settings of `server.ron`: two percentages.
4. A rule of the mode (ADR 0099): each player is spared or not.

## Decision

Chosen: **1**.

> Summary: in the context of worlds where some want to be hunted and some do not, facing an engine that knows no monster, we choose dangers written by packs and kept by name in
> the world, to change any day what comes and how hard it strikes, accepting that one setting holds for everybody in a world.

1. A danger says two numbers in percent, 0 to 400: `comes`, how often those come over time whose file in `world/spawns/` is `dangerous`, and `strikes`, what the blows of creatures take from
   players. `order` is its place in a list; `first` says which one a world is in that nobody chose for. At most one file is `first`.
2. At `comes: 0` the dangerous ones that only pass go at once, seen or not. Those kept with the world stay: an animal that is born with the land is not a monster, and a wolf still eats sheep.
3. At `strikes: 0` no creature strikes a player, whatever its kind, as with `creatures_strike_players: false`, which wins over every danger: a server may be made calmer by a world, not the other way round.
4. The world keeps the name alone (`world_meta`, `danger`), written in the transaction of the tick in which `/danger` changed it. A name no pack has any more is as none chosen, is told in the log,
   and counts again once its pack is back.
5. `/danger [name]` takes and says the part of a name after its pack, and the whole name where two packs have the same. It asks for `mossholm.danger`, the admins' by default. It is no cheat, as `/pvp`: it gives nobody anything.

### Consequences

- Positive: a pack adds a danger of its own, or has none at all: then every creature is as its file says.
- Positive: two comparisons per file of spawns, each second, for each player; one multiplication per blow.
- Negative: no player is calmer than another in one world: a mode that is not `harmed` or not `sensed` does that.
- Negative: two numbers only. What a creature knows to do, its life, what it leaves are the same whatever the danger; more fields are added when a game asks for them.
- Negative: more may come, but never more than `most_near` of its file: 400 fills a place faster, it does not overfill it.
- In the code: whatever has a creature come over time asks the danger for its rule; whatever lets a creature take from a player goes through `StruckPlayers`.

### What packs and scripts can do with it

- `.ron`: as many dangers as wanted, their numbers, order and the first; which spawns are `dangerous`.
- Other packs: add dangers, and make dangerous a spawn by replacing its file; none changes another pack's danger.
- Luau: nothing reads it, hears that it changed or sets it (`MS-31`).
- The rest: the command, and `creatures_strike_players`. Not chosen when a world is made yet (`MS-31`). Nothing is drawn.

### Confirmation

Tests: `game_content::dangers` (what is read, every refusal, the shipped ones from the calmest to the hardest), `game_server` `danger::tests` (a name that is gone, the part a blow takes), `commands::danger::tests`, `creatures::spawns::tests`
(how often, that those there go, and that the server's setting wins), `opening::database::tests` (kept). In question if the owner wants a life or wits that follow the danger.

## Rejected options

- **2**: a pack would map its game on our four words, and could not say what they do.
- **3**: changed by stopping the server, the same for all its worlds, and in files that most players never open.
- **4**: what comes is there for everybody around; one player's choice would empty the night of another.

## Open questions

- Is the game's new world `normal` (100 and 100) from the first night, or calm for some days?
- Are 170 and 150 right for `hard`?
