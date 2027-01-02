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

**Approved by the owner on 2027-01-02**: the architecture, the word *realm*, the eight steps, `realms: true` with guards, and the answers written in 4, 5 and 7. The ADR stays Proposed until the owner has read what was studied since
(7, 8 and `docs/specs/realms.md`, which holds what exists today for each subject, the systems to change, and the tests).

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
- One migration adds a table `realm` (number, name of its file, key, seed, generator version, which land it has, state), a table for those lands (the text of the settings, kept once for all realms that share it), a table `player_way` (the places a player came from, 8 at most), and to `player_state` the realm, 0 by default. It rewrites no row. An older build refuses such a world, as for any newer schema.
- A realm whose pack is gone is kept and not opened; a player who was in it comes back in the main realm.

Checked by computation on the bounds of today's world: no two layouts meet. If the world's bounds ever grow, realms need a new layout, as containers do already.

### 4. Files of packs

- `world/realms/<name>.ron`: its generation, its sky, how far it goes, where one arrives, `kept: true` (one for the world) or `false` (made on demand, ended afterwards).
- **Made on demand, it has a key**: the same file and key give the same realm. `player/12` is one player's, `party/7` a group's; the engine knows no groups, a script does.
- **`on_end` is required when `kept` is false**: `destroy`, `hold(days)` or `way_back(days)`, for the stacks left inside. No default, so no loss by omission; `server.ron` may forbid `destroy`. The last two give each player **their own share**, counted as they leave and take things there; the last one out gets nothing of the others'.
- What is held belongs to the engine, which alone gives, expires and accounts for it, each item once (INV-08). Packs show it; `/held` works without them.
- **`comes_back`** after a death: `main` by default, `arrival` or `way_back`; what cannot be used falls to the main spawn.
- Its rules, each optional, the world's without it: `mode`, `inventory`, `statuses`, `danger`, `players_harm`, `on_death`. All exist today for a player or for the world; whoever reads one asks the realm.
- **A realm lends, it does not give**: rules of play such as flight, never a right nor a command, never past what `server.ron` forbids, and never saved as the player's, so it goes with the realm whatever way one leaves. One that gives things for nothing must have an inventory of its own.
- Generation: `land` (a `worldgen.ron` of its own beside it), `flat`, `empty`, later `plan`; the last three cost no cache. A fragment of `world/worldgen/` says which realm it changes. Sky: the name of a file of `world/skies/`; `PackSkies` already holds several. Creatures: `world/spawns/` gets `realms`.
- **A file that names no realm is for the main one**, so the packs of today change nothing elsewhere.
- What generates a realm is copied into the world when it is made, as `world.ron` does for the main one. Its seed comes from the world's, its name and its number.

### 5. Scripts

- `Pos` gets `realm: number?`, the number of a realm, which is never given again (its name was first meant; a land made again under one name is another, see the spec). **It is absent in the main realm**: everything a script receives there is what it receives today. In a command, absent means the main realm, always; it is never guessed from the event being heard.
- **A pack hears of other realms only if its `pack.ron` says `realms: true`.** For one that does not, they do not exist: no event whose place is there, `players.position` gives nothing for who is there (its type allows that already), and nobody can place there a block that names one of its scripts, which would be a lock that does not lock. What has no place (a player joins, a purchase, a screen) is heard as before.
- Why not simply send them everything: `lock.luau` keeps each lock under `lock/x,y,z`. In two realms, two chests would be one lock. And a script that writes `{ x = at.x + 1, ... }` would lose the realm and change the main one.
- So a pack that protects land by script protects none elsewhere until its author says `realms: true`. **Guards** make that safe: a realm's file, or `server.ron`, names packs without which it does not open. Each must be loaded, say `realms: true` and have its scripts running; one that stops later
  refuses what it decides (ADR 0104) and lets nobody else in. The main realm has none: a world always opens. `/realms` and the log say what is missing.
- Areas kept by the server get the realm in their saved form.
- New: `realms.open(name, key)`, `realms.close`, `on_ready`, `on_empty`; `players.teleport` takes the `Pos` of another realm.

### 6. Cost, and realms made while playing

- A realm with no player unloads its chunks as today, then **its entity goes**: what is left is a row and its number. It keeps no spawn area loaded. No system runs for it, since no entity is there to be found.
- Time still passes there: what grows or cooks is caught up when it is seen again, from the one `WorldClock`; the hour is a function of it.
- To make one: take a number, prepare the generator off the tick, load what is around the arrival, then move the player, through the placement there is (`Placing`). Until then they stay where they are.
- A realm of `kept: false` may have no courses: finding them takes about 0.6 s of one core for each seed (ADR 0016). Its size is bounded by its file.
- It is saved as any other while it lasts, so a crash loses nothing. Empty for long enough, it is marked as ending: its stacks go where `on_end` says, each told to the item audit, then its rows are deleted by ranges, some a tick. A player saved in it returns by their way back.
- `server.ron` bounds how many are open, opening at once and made an hour, for how long an empty one stays, and the memory of all but the main one. Past it no new realm opens; who is in one is never refused their land.
- **The generator's column caches become one for the server**, with a part sure for each active realm, and its sharing out shown realm by realm. Left one a realm, a hundred lands would hold 15.6 GiB of them (160 MiB each, by the sizes in the code).

### 7. Passing from one to another

- **Asked**: the destination opens and loads while the player stays where they are. A reservation keeps it from ending. Nothing has changed if it stops here.
- **Passed**: one tick, one transaction. What the player was at ends, the screen closes, the grid is given back, the set of slots is exchanged, the way back is noted, the player's row says the new realm. Before the commit they are wholly in the first, after it wholly in the second, whatever stops: link, server or realm.
- **Shown**: `EnterRealm` and its answer (2).
- `ModeSwitch::change` (ADR 0099) does most of the second stage today; the two share it. The stack under the pointer never left its slot: the client only draws it there.
- Ways back are a list, cut where a realm comes again, 8 long at most; its end is the main spawn.
- In the first delivery only players pass.

### 8. What is left room for, and not built

| Later | Why nothing has to be undone for it |
|---|---|
| Creatures and stacks that pass | Each has one row that names its place: one update in the tick's transaction. A passage is of a traveller, whose first kind is the player |
| A set of slots for one instance | Sets go by name already (`ItemOwner::Aside`) |
| `plan`: rooms laid block by block | `ChunkGenerator` is a function from a position to cells |
| Groups, lists of who may enter | The key is a text; the list is one more table |
| One Bevy `World` or one process a realm | Keys and files do not depend on how a realm runs |

### Steps

Each leaves a game that plays as before or better, and is merged alone. R2 is most of the work; the systems to change and its order are in `docs/specs/realms.md`.

**Before R1**: `perf gate` shows that the hash table of `VoxelWorld` costs the players' movement no more than before it, and the CI is green three pushes in a row.

| Step | What | What a player sees |
|---|---|---|
| R1 (written) | `RealmId`, the keys, the migration (`realm`, its lands, `player_way`); the server always says "main" | nothing |
| R2 | State moves to the main realm's entity, one domain a commit, from the lowest of `domain_order.txt` up; a parameter of ours, that fails aloud, stands for `Res<..>` until the domain handles several. Same tests before and after, no reference moves, the next waits for a green run | nothing |
| R3 | Players carry their realm: interest, sends, commands, saves. Two realms in the tests alone | nothing |
| R4 | Realm files: generation (`land`, `flat`, `empty`), sky, spawns, rules; the shared column cache; an example pack | nothing yet |
| R5 | The passage and the ways back; the client changes realm; `/realm` takes a player there and back | a second land, by command |
| R6 | Scripts: `Pos.realm`, `realms: true`, areas, guards | mods follow |
| R7 | Realms made on demand and ended: keys, `on_end`, limits, `plan` | dungeons, by script |
| R8 | A block that leads to a realm, as data; load test | portals |

### Consequences

- Positive: empty realms are free, and many small ones cost a loop each, not a schedule each.
- Positive: nothing to convert, nothing to undo, for the worlds people have.
- Negative: R2 touches about a hundred files of `game_server` and shows nothing for it. Other branches will conflict: short steps, merged at once.
- Negative: one process still: realms share its tick. A crowd in one slows the others.
- Negative: a pack that protects by script leaves other realms open until it is brought up to date, where nobody asked for it as a guard.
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
- R5: the server killed at each stage of a passage, with a stack in the grid: the player is in one realm, each item once. A destination that ends, a link that drops, two portals at once.
- R8: load tests with a hundred realms of one player: steady, all opened in ten seconds, made and ended for half an hour, killed (`docs/specs/realms.md`). **This decision is to be seen again** if they cost over 20 % more than a hundred players in one realm with the same things to do: then option 3.

## Pros and cons of the options

1. **Entity**: pro: the compiler finds what was forgotten; systems run once; an absent realm is not iterated. Con: each system's body gets a loop.
2. **Maps in resources**: pro: the least new ideas. Con: a lookup in each of forty maps, and closing a realm is forty removals, where one forgotten is a leak.
3. **A `World` each**: pro: systems unchanged, realms in parallel. Con: players, inventories, scripts, the writer and lightyear's links live in one of them; whoever travels is copied from one to another, and the single transaction of a tick has to be put together from several.
4. **Exchanged resources**: pro: the fewest lines. Con: a query on players that forgets to filter still compiles; the whole schedule runs again for each realm; change detection no longer means anything.
5. **Processes**: pro: each has its own tick and machine. Con: no transaction across them (INV-08), nothing for single player, a process for each dungeon. It stays possible later, above this.
6. **One space**: pro: nearly nothing to change. Con: positions, bounds and border walls no longer say where one is, generators get shifted coordinates, and `i32` positions (±524,288 blocks) hold 256 realms at most. Against the owner's first condition.

## Open points and references

None for the owner. Not measured: the time to open a realm, and the cost of a loop over realms in each system. Both are measured in R3 before R4 begins.

Related: ADR 0006 and 0024 (saves), 0009 (block table), 0014 (streaming), 0016 (courses), 0020 (`world.ron`), 0029 (cost), 0032 (interest), 0050 and 0104 (scripts), 0052 (clock), 0072 (add-on packs), 0080 (sky), 0088 (containers), 0096 (creatures).
