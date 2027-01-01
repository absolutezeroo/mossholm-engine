---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2027-01-01
decision-makers: the owner
consulted: none
---

# ADR-0109: A server holds several realms: each is an entity with its own state, and whoever is in one says which

## Context and problem statement

The owner wants several worlds in one server: another land behind a portal, a dungeon made when a group enters it. Today everything assumes one: `VoxelWorld` and about forty other resources of `game_server` are single,
a chunk's row is named by its position alone, and a script's `Pos` has no more than `x, y, z`. How does one server hold several, without a cost for those where nobody is, and without touching the worlds people already play?

**Words.** "World" already names what is saved and opened (`world.ron`, `world.lock`, `WorldClock`, `WorldDatabase`), so the places inside it need another: this ADR says **realm**. Every world has its **main realm**, which is all it has today.

Set by the owner beforehand: `BlockPos` does not change, the player, the creature or the event carries the realm; a client sees one realm at a time; each realm has its own files, from a pack.

## Decision drivers

- A realm where nobody is costs nothing in a tick (INV-30), and one is made while people play, off the tick (INV-09).
- Forgetting the realm is an error of the compiler, not a block that changes in the wrong place.
- Existing worlds open as they are, their chunks untouched; what a player carries never splits in two when they travel (INV-08).
- Mods already written go on doing what they did.
- The game stays playable after each step.

## Considered options

1. **A realm is an entity of the server's app**, its state the components of that entity.
2. Every resource becomes a map by realm.
3. One Bevy `World` (a `SubApp`) a realm.
4. The same resources, exchanged before the systems run once for each realm.
5. One process a realm, behind a proxy.
6. Realms far apart in one space of coordinates.

## Decision

Chosen: **1**.

> Summary: in the context of one server holding several lands, facing state that is single everywhere, we choose an entity for each open realm, which carries its state, and a number beside each position that leaves the process, to add lands and dungeons at no cost while empty and without migrating a chunk, accepting that about forty resources and the systems that read them change.

### 1. In the server

- An open realm is an entity: `Realm(RealmId)`, then its blocks, messages, sky, creatures, containers, queues of mechanisms... Players have `InRealm(RealmId)`. Creatures, flights and lying stacks are not entities: they live in their realm's components, so they need no mark.
- What moves there derives `Component` **instead of** `Resource`. In Bevy 0.20 a resource is a component that only one entity may have (`IsResource` removes the second; read in `bevy_ecs` 0.20.1), so a type cannot be both, and each `Res<..>` left behind stops compiling. That is the guard this option is chosen for.
- `VoxelWorld` stays as it is, a resource, for the client, which has one. The server's realms hold it in a component of their own, and the movement systems of `game_sim` ask a parameter for the blocks around a player, which each side provides.
- Shared by all realms: the registry and the rules of the packs (ADR 0009 asked to think again if a process held several worlds: they have one table of blocks), players, rights, item ids, the database and its writer, `Tick` and `WorldClock`. One tick is still one transaction, whatever the realms it touched.
- Budgets (blocks updated, chunks generated, commands) stay those of the server, shared in turn between realms, never multiplied by them.

### 2. What a client sees

- `EnterRealm { epoch, realm, sky }` on the `World` channel, before the new realm's chunks. The client forgets blocks, meshes, light, far tiles, creatures, stacks, flights and open screens, shows the loading screen, and answers `RealmEntered { epoch }`.
- **Until that answer, the server drops every intent of that link that names a place, a creature or a screen.** An edit sent a moment before the change would otherwise be applied at the same coordinates of the new realm. Intents are ordered, so what follows the answer is of the new realm.
- The player is held still meanwhile, for a bounded time: a client that never answers is soon in the realm like anyone, and only its intents stay refused. Far tiles have a channel of their own, and the position is replicated apart: both carry the epoch.
- Players of two realms never see each other: the realm is part of a cell of the interest grid (ADR 0032). The client is told a name and an epoch, never a seed (INV-21).

### 3. Saves

`ChunkKey` uses 21 bits an axis, where the world needs 11, 5 and 11. Every key there is lies between 2^62 - 2^52 and 2^62 + 2^52; all below is free.

- **The main realm keeps its keys, to the bit.** A chunk of realm `r` (from 1) is `r << 27 | x:11 | z:11 | y:5`, each counted from the world's edge. The rows of a realm are one range, deleted as one, and their keys take 4 to 7 bytes in place of 9.
- `ColumnKey` in the same way, with bit 62 set: those of today end below 2^42.
- Containers (`owner_id`) are already written so: realm `r` adds `r << 42`. They set the limit: **2,097,150 realms** in the life of a world (over five years at a thousand a day), since a number is never used again. Past it, making one is refused.
- One migration adds a table `realm` (number, name of its file, seed, generator version, which land it has, state), a table for those lands (the text of the settings, kept once for all realms that share it), and to `player_state` the realm, 0 by default, and the way back. It rewrites no row. An older build refuses such a world, as for any newer schema.
- A realm whose pack is gone is kept and not opened; a player who was in it comes back in the main realm.

Checked by computation on the bounds of today's world: no two layouts meet. If the world's bounds ever grow, realms need a new layout, as containers do already.

### 4. Files of packs

- `world/realms/<name>.ron`: its generation, its sky, how far it goes, where one arrives, `kept: true` (one for the world) or `false` (one for each time it is asked for, gone afterwards).
- Generation: a `worldgen.ron` of its own beside it; a fragment of `world/worldgen/` says which realm it changes. Sky: the name of a file of `world/skies/`; `PackSkies` already holds several. Creatures: `world/spawns/` gets `realms`.
- **A file that names no realm is for the main one**, so the packs of today change nothing elsewhere.
- What generates a realm is copied into the world when it is made, as `world.ron` does for the main one. Its seed comes from the world's, its name and its number.

### 5. Scripts

- `Pos` gets `realm: string?`. **It is absent in the main realm**: everything a script receives there is what it receives today. In a command, absent means the main realm, always; it is never guessed from the event being heard.
- **A pack hears of other realms only if its `pack.ron` says `realms: true`.** For one that does not, they do not exist: no event whose place is there, `players.position` gives nothing for who is there (its type allows that already), and nobody can place there a block that names one of its scripts, which would be a lock that does not lock. What has no place (a player joins, a purchase, a screen) is heard as before.
- Why not simply send them everything: `lock.luau` keeps each lock under `lock/x,y,z`. In two realms, two chests would be one lock. And a script that writes `{ x = at.x + 1, ... }` would lose the realm and change the main one.
- Consequence to tell server owners, at start and in `/realms`: a pack that protects land by script protects none elsewhere until its author says `realms: true`. Areas kept by the server get the realm in their saved form.
- New: `realms.open(name, key)`, `realms.close`, `on_ready`, `on_empty`; `players.teleport` takes the `Pos` of another realm.

### 6. Cost, and realms made while playing

- A realm with no player unloads its chunks as today, then **its entity goes**: what is left is a row and its number. It keeps no spawn area loaded. No system runs for it, since no entity is there to be found.
- Time still passes there: what grows or cooks is caught up when it is seen again, from the one `WorldClock`; the hour is a function of it.
- To make one: take a number, prepare the generator off the tick, load what is around the arrival, then move the player, through the placement there is (`Placing`). Until then they stay where they are.
- A realm of `kept: false` may have no courses: finding them takes about 0.6 s of one core for each seed (ADR 0016). Its size is bounded by its file.
- It is saved as any other while it lasts, so a crash loses nothing. Empty for long enough, it is marked as ending, then deleted by ranges, some rows a tick, its stacks told to the item audit. A player saved in it returns by their way back.
- `server.ron` bounds how many are open, how many are made an hour, and for how long an empty one stays.

### Systems to change

| Where | What |
|---|---|
| `game_persistence` | `ChunkKey`, `ColumnKey`, `cell_id`; every record that names a chunk; the migration; deletion by range; `world-check` |
| `game_server`, land | `world/` (acquire, generation, messages, stale, sky, residency, unloading, saves, spawn, block data, work, fluids), `far/`, `streaming/` |
| `game_server`, blocks | `edit/` and every queue of `mechanisms/` (updates, flow, falls, pushes, signals, networks, senses, timed, movers, reservoirs, matches, spreads) |
| `game_server`, things | `creatures/`, `lying/`, `inventory/` (containers, works, owed, stacks on the ground), `flights/` |
| `game_server`, players | `session/` (placement, sessions), `joining/` (saves, return), `player_interest`, `striking/`, `gauges/` (harm, death), `protected`, `skies/`, `effects`, `commands/` (`/tp`, selectors, `/realms`) |
| `game_server`, all | `scripts/`, metrics by realm, `opening/` (missing content, repairs, prefill) |
| `game_sim` | the movement systems' way to the blocks; nothing in the pure functions |
| `game_protocol`, `game_net` | the two messages, the epoch on far tiles and on the player; `PROTOCOL_VERSION` |
| `game_client` | what `SessionReset` empties, split into what ends with a session and what ends with a realm; loading screen; sky by realm |
| `game_content`, `game_script` | the realm files, `realms` in spawns and fragments, `realms: true`, `Pos`, the module `realms` |
| `game_bots`, tools | bots that travel; `worldmap`, `mod-test` and `creature-lab` by realm |

### Steps

Each leaves a game that plays as before or better, and is merged alone. R2 is most of the work.

| Step | What | What a player sees |
|---|---|---|
| R1 | `RealmId`, the keys, the migration; the server always says "main" | nothing |
| R2 | State moves to the main realm's entity, one domain a commit, from the lowest of `domain_order.txt` up; `Single<..>` stands for `Res<..>` until the domain handles several | nothing |
| R3 | Players carry their realm: interest, sends, commands, saves. Two realms in the tests alone | nothing |
| R4 | Realm files: generation, sky, spawns; an example pack | nothing yet |
| R5 | The client changes realm; `/realm` takes a player there and back | a second land, by command |
| R6 | Scripts: `Pos.realm`, `realms: true`, areas | mods follow |
| R7 | Realms made and ended while playing, their limits | dungeons, by script |
| R8 | A block that leads to a realm, as data; load test | portals |

### Consequences

- Positive: empty realms are free, and many small ones cost a loop each, not a schedule each.
- Positive: nothing to convert, nothing to undo, for the worlds people have.
- Negative: R2 touches about a hundred files of `game_server` and shows nothing for it. Other branches will conflict: short steps, merged at once.
- Negative: one process still: realms share its tick. A crowd in one slows the others.
- Negative: a pack that protects by script leaves other realms open until it is brought up to date.
- For agents, once accepted: INV-30 says "nor with realms where nobody is"; a new rule says that a position which leaves its realm's components goes with its `RealmId`; `GLOSSARY.md` gets the word.

### What packs and scripts can do with it

- `.ron`: everything in 4. Another pack adds a realm, and changes the land of one by a fragment; taking a whole realm away: no, people may be in it.
- Luau: everything in 5. Asked before a player changes realm, with a refusal: yes, in R7 (a key, a quest).
- Looks and words: the realm's name by a key of the language files, its sky's looks as today.
- Example: a pack of `content/examples*` with a kept realm and one made on demand, played by `mod-test`.

### Confirmation

- R1: property tests that no two (realm, chunk), (realm, column) or (realm, cell) share a key, and that main keys equal today's; a world of every schema opens with its chunk rows unchanged.
- R3: a test with the same coordinates in two realms, for each domain: an edit, a fall, a flow, a signal, a container, a creature, a blow, an area. Nothing passes.
- R5: an edit sent just before the change is not applied; a client that never answers is neither safe nor able to act.
- R7: a world with 1,000 empty realms has the tick of one with none; a process killed at each stage of an ending leaves no orphan row.
- R8: load test, 100 players in one realm, then in 20. **This decision is to be seen again** if twenty realms of five cost over 20 % more than one of a hundred with the same things to do: then option 3.

## Pros and cons of the options

1. **Entity**: pro: the compiler finds what was forgotten; systems run once; an absent realm is not iterated. Con: each system's body gets a loop.
2. **Maps in resources**: pro: the least new ideas. Con: a lookup in each of forty maps, and closing a realm is forty removals, where one forgotten is a leak.
3. **A `World` each**: pro: systems unchanged, realms in parallel. Con: players, inventories, scripts, the writer and lightyear's links live in one of them; whoever travels is copied from one to another, and the single transaction of a tick has to be put together from several.
4. **Exchanged resources**: pro: the fewest lines. Con: a query on players that forgets to filter still compiles; the whole schedule runs again for each realm; change detection no longer means anything.
5. **Processes**: pro: each has its own tick and machine. Con: no transaction across them (INV-08), nothing for single player, a process for each dungeon. It stays possible later, above this.
6. **One space**: pro: nearly nothing to change. Con: positions, bounds and border walls no longer say where one is, generators get shifted coordinates, and `i32` positions (±524,288 blocks) hold 256 realms at most. Against the owner's first condition.

## Open points and references

For the owner:
1. The word **realm**: "world" is taken by the save. "Dimension" and "land" were the others; "land" already means the terrain.
2. Packs without `realms: true` deaf to other realms, as proposed, or hearing them at their own risk?
3. On leaving for good an ending dungeon, is what was left inside lost (proposed), or sent to where its owner entered?
4. Do creatures and thrown stacks go through a portal? Proposed: not before someone needs it.
5. Dying in another realm: back to its arrival, or to the main spawn? Proposed: its file says, the main spawn by default.

Not measured: the time to open a realm, and the cost of a loop over realms in each system. Both are measured in R3 before R4 begins.

Related: ADR 0006 and 0024 (saves), 0009 (block table), 0014 (streaming), 0016 (courses), 0020 (`world.ron`), 0029 (cost), 0032 (interest), 0050 and 0104 (scripts), 0052 (clock), 0072 (add-on packs), 0080 (sky), 0088 (containers), 0096 (creatures).
