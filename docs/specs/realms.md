# Realms: what exists, what is missing, and the steps

The plan of ADR 0109. The decisions are there; here is what the code of 2027-01-02 already does for each subject, what the chosen architecture must leave room for, and how each step is tested.
**R1 to R7 are written**, each told in its section below, and the blocks of R8; its load tests are not run. "Reserved" means: the format or the type allows it, no code is written for it before its step.

## Before the first step (gate G0)

R1 does not begin before both hold:

1. **`VoxelWorld` is no slower.** The change of 2027-01-01 (one entry a chunk, a hash table) is judged by `cargo xtask perf gate`, machine idle, against the runs of the same machine before it (`perf/history/4fe4c3b50f7a82a6.jsonl`, `f31fec5a1`): `sim-players-flat` 1.12 ms, `sim-players-shapes` 1.19 ms, `sim-players-fluid` 2.21 ms for 1,000 players in 32,768 chunks. No more than 5 % over on any of the three (the two runs before it differ by 1 %). Otherwise it is corrected or taken back first.
   **Met on 2027-01-02**, three runs at `71a65c04c`: 737, 736 and 734 µs (34 % less), 901, 908 and 897 (24 % less), 1562, 1565 and 1554 (29 % less).
2. **The CI is green on that commit, and on three pushes in a row.** The red runs of 2027-01-01 that were read (ten, from 13:52 to 15:40 UTC) failed by the same tests on Linux and Windows each time: real faults, since mended, none that comes and goes.

During R2, a red run stops the next domain until it is explained.

## Systems to change

| Where | What |
|---|---|
| `game_persistence` | `ChunkKey`, `ColumnKey`, `cell_id`; every record that names a chunk; the migration; deletion by range; `world-check` |
| `game_server`, land | `world/` (acquire, generation, messages, stale, sky, residency, unloading, saves, spawn, block data, work, fluids), `far/`, `streaming/` |
| `game_server`, blocks | `edit/` and every queue of `mechanisms/` (updates, flow, falls, pushes, signals, networks, senses, timed, movers, reservoirs, matches, spreads) |
| `game_server`, things | `creatures/`, `lying/`, `inventory/` (containers, works, owed, stacks on the ground), `flights/` |
| `game_server`, players | `session/` (placement, sessions), `joining/` (saves, return), `mode_switch`, `player_interest`, `striking/`, `between_players`, `danger`, `gauges/` (harm, death), `protected`, `skies/`, `effects`, `commands/` |
| `game_server`, all | `scripts/`, metrics by realm, `opening/` (missing content, repairs, prefill) |
| `game_sim` | the movement systems' way to the blocks; nothing in the pure functions |
| `game_protocol`, `game_net` | two messages, the epoch on far tiles and on the player; `PROTOCOL_VERSION` |
| `game_client` | `SessionReset` split into what ends with a session and what ends with a realm; loading screen; sky by realm |
| `game_content`, `game_script` | the realm files, `realms` in spawns and fragments, `realms: true`, `Pos`, the module `realms` |
| `game_bots`, tools | bots that travel; `worldmap`, `mod-test` and `creature-lab` by realm |

## The subjects

### Rules of a realm

| Rule | Today | In a realm |
|---|---|---|
| Hour, sky, weather | One sky a world; `PackSkies` holds several; hour and weather are functions of the clock | `sky`, step R4 |
| Gravity, speed, flight, thin air | `body`, `gauges`, `cannot` and `allows` of a status (ADR 0086), which the client predicts | `statuses`: given on arrival, taken on leaving. No new mechanism |
| What players may do | A mode (ADR 0099), chosen or the world's | `mode`: in force while there; the player's own choice stays saved beneath and comes back (below) |
| Danger | One for the world (`danger.rs`, `world_meta`) | `danger` |
| Players against players | One for the world (`between_players.rs`) | `players_harm` |
| What death takes | `on_death` of `world.ron`, never changed | `on_death` |
| Which creatures come | `world/spawns/` by biome | `realms` in those files |
| How blocks act (a fluid that boils away, a fire that does not catch) | Nothing says it by place | Not reserved: it waits for a use somebody can name |

One rule makes this cheap: **whoever reads such a value asks its realm, never the world.** The realm answers what its file says, else the world's. R2 moves `WorldDanger`, `PlayersHarmPlayers` and `on_death` to the main realm's entity with the rest, so the later steps only fill in values.

**What a realm lends** (the owner, 2027-01-02): it may give what a player lacks elsewhere, such as flight.

- It lends rules of a mode and statuses, never a right: `Rights` (commands, capabilities, roles) does not know realms. That line exists already: a mode gives no command (ADR 0099).
- `server.ron` has the last word: `realm_modes_never` names the rules no realm may lend (`fly`, `noclip`, `free_blocks`, `catalogue`...), and `max_fly_speed` holds there as elsewhere. It is applied after the realm, so nothing goes around it.
- **Nothing lent is saved as the player's.** The mode in force is worked out from the realm and the player's own; a status given by a realm says so, and goes on leaving, on joining elsewhere, and when the realm ends. A crash or a realm taken by force cannot leave it behind.
- What was made with it does not come out either: a realm whose mode gives things for nothing (`catalogue`, `free_items`, `free_blocks`) must have an `inventory` of its own, or it is refused as the packs load.

### Instances: one player's, a group's, a script's

- The engine has no notion of a group of players, and this does not add one. **A realm made on demand has a key**, a text of at most 64 bytes given by whoever opens it: `player/12`, `party/7`, `arena/red`. Opening the same file with the same key gives the same realm, so two members who walk in together find one dungeon, not two.
- The server itself makes the key of a personal one (`for: player` in the file, or at a portal); all others come from a script, which knows what a group is.
- Who may enter: anyone, or the players listed, 64 at most, kept with the realm (`realm_member`): a script that stops opens nothing.
- Reserved in R1: `name`, `key` and `state` in the table `realm`, unique together while it lives. The list is a table of its own, added in R7.

### Inventories of their own

- **Exists**: sets of slots by name. A mode with another `inventory` puts the stacks aside whole (`ItemOwner::Aside`), in the tick's transaction, and brings them back (`inventory/aside.rs`, `ModeSwitch::change`); 32 sets a player at most.
- A realm's `inventory: "pack:set"` uses the same: the set in force is the realm's, else the mode's, answered by one function (`set_of` today). Realms that write the same name share it: that is the group of inventories.
- No set for one instance alone: nobody asked for it, and what a player holds in one is theirs, whatever becomes of the realm. Gauges and statuses do not go aside today; a realm that wants them apart waits for a use.

### Passing from one realm to another

Three stages; only the second changes anything.

As it was thought of first; "R5 in detail" says what was built, without a reservation: a realm is open while somebody asks for it.

| Stage | What happens | If it stops here |
|---|---|---|
| **Asked** | Right to enter, room, guards. The destination opens and loads what is around the arrival; a reservation keeps it from ending. The player stays where they are, plays, can be harmed | Nothing happened. The reservation goes with the link, or after a delay |
| **Passed** | In one tick and its one transaction: scripts asked a last time; mining, consuming, drawing end; the screen closes and its grid is given back; sets exchanged; the way back pushed; realm and position of the player saved | Before the commit, the player is found in the first realm with everything; after it, in the second with everything |
| **Shown** | `EnterRealm`, then the client's answer | The player is in the second realm, and comes back there |

What exists for it: `ModeSwitch::change` does most of the second stage already, in that order and refused whole when nothing can be saved; `Placing` and `Teleported` hold a player until the land is there, and save where it is put. What is missing: the player's own row in that very tick (`joining/saves.rs` writes it on an interval and on leaving), and one function for both. **R5 makes a `Passage`, from which `ModeSwitch` takes its common part**, never a second copy.

- **Stack under the pointer**: it never left its slot. It is a drawing of the client (`SlotAction` names slots, never a hand), so nothing can be lost; the client forgets it with the screen.
- **Crafting grid**: its slots are the player's. What has no room goes to the ground of the realm they leave, as when a screen closes. What a script forbids to throw stays in the grid's slots and travels.
- **Container being read or open**: the session ends, what was under way is not applied; requests name a session, so a late one does nothing.
- **Saves halted**: no passage, said to the player.
- **The destination ends meanwhile**: a realm that is ending takes no reservation, and one that is reserved does not end. If a fault or an operator closes it all the same before the second stage, the passage is given up; after it, the player is sent back by their way.
- **Two passages asked at once**: the last replaces the first, its reservation freed. Once passed, none for a second: two portals face to face do not throw a player back and forth.
- **What a player left behind** (a flight, a creature that trusts them) stays there.

### Ways back, and portals inside portals

- `player_way`: for each player, up to 8 places, from the oldest to the last (realm, feet, yaw). Entering a realm made on demand pushes where one stood. Entering one already in the list cuts the list there: going round in circles does not grow it. Past 8, the oldest goes.
- Leaving takes the last whose realm still opens, then the one before, then the main spawn, which always exists: it is the safe end of every path.
- A portal with a destination of its own (`leads_to`) does not read the list.
- A player who joins is found where they were saved; if that realm is gone, closed or refused by its guards, by the same descent.
- Death: `comes_back` of the realm's file is `main` (the default), `arrival`, or `way_back`. A destination that cannot be used falls to the main spawn.

### What is left in an instance that ends

`on_end` is **required** in the file of a realm with `kept: false`: no author loses players' things by omission.

| Value | Stacks in chests and on the ground |
|---|---|
| `destroy` | Gone, each told to `item_events` |
| `hold(days: n)` | Kept by the engine for each player, their share (below), until they take it or `n` days of the world's clock have passed |
| `way_back(days: n)` | The same, but given without being asked once the player is out, as far as they have room; the rest is held |

Nothing is ever laid on the ground at somebody's feet: **the last one out gets their own share and no more.**

**Whose is what.** A chest does not know who filled it, and the ledger cannot tell either: two stacks that merge become one. So a realm that holds or gives back keeps a count, by player and type of item: what left the player's slots for a chest or the ground there, less what they took, never under zero. It is written in
the transaction of the move. At the end:
- each type found is shared by these counts, in proportion when less is left than was brought, the odd ones in the order of the players' numbers;
- a stack with data of its own (a named tool, a bag) never merges with another: it goes to the last player who held that very one;
- what nobody brought (the treasure nobody took) is no player's, and is destroyed.

The count is bounded by what there is, so it can neither make an item nor give one twice.

**Who does what.** Packs show what waits and ask for it (`held.list`, `held.give`, heard as `held.on_added` and `held.on_expired`). The engine owns the stacks (`ItemOwner::Waiting`), and alone moves them: each that is taken is an `ItemOp::Move`, `Merge` or `Split` in the tick's transaction, which checks the stack as it was (INV-08), so asking twice
gives once. What nobody took in time goes by the same system.

**Without any pack**: `/held` lists one's own and `/held take` takes them, for everybody; with a player's name, who is online, the same for operators (`mossholm.held`). They are the engine's, so a pack that is broken or gone keeps nobody from their things.

`server.ron` may forbid `destroy`. R1 has nothing to reserve for it: a new `owner_kind` comes with its own migration.

Creatures and thrown stacks stay in their realm in the first delivery. Reserved: a passage is of a `Traveller`, whose only kind is the player; a creature (its row, its gauges) and a stack (its one item row) each have one row that names its place, so their passage is one update in the tick's transaction.

### Guards: protections that must be there

- A realm's file names packs in `guards`, and `server.ron` may add some for all realms or for one (`realm_guards`).
- A realm opens only if each of them is loaded, says `realms: true`, and has its scripts running. Otherwise it stays closed, and the log and `/realms` say why.
- One that stops later: it refuses all it is asked to decide until it is loaded again (ADR 0104), so nothing opens; players inside may leave, nobody enters.
- The main realm has no guards: a world always opens.

### Light generators

- **Exists**: `ChunkGenerator` holds a function from a position to cells, and its tops, biomes and columns are each optional. Another generator plugs in without a change to what calls it. The land generator needs the whole of `worldgen.ron`: fields, climate, shape, biomes.
- `generation` of a realm's file: `land` (a `worldgen.ron`), `flat(layers)`, `empty`, later `plan` (a drawing of rooms laid block by block). The first three in R4, `plan` in R7. `world/structures/` is no such plan: its letters are patterns to recognise, not blocks to lay.
- `flat`, `empty` and `plan` compute nothing by column: no cache, no courses, no far generator.
- `extent` bounds a realm (up to the world's). Outside, a wall, as at the world's edge.

### Memory and generation, for all realms together

Measured or read in the code, not guessed:

| What | How much | With 100 instances |
|---|---|---|
| A loaded chunk on the server | 13.3 to 14.6 KiB (`perf/budgets.json`) | 8 × 8 columns of 4 chunks: 3.7 MiB each, 365 MiB in all. A full view each: 35.7 MiB, 3.5 GiB in all, as 100 players far apart today |
| Column caches of a land generator | 1,024 columns of 80 KiB, for the chunks and as many for the far view: 160 MiB a realm | **15.6 GiB**: what would break first |
| Chunks generated | about 2,550 a second (200 explorers, 2026-12-25) | 25,600 chunks: 10 s if all open at once |

So:
- **The column cache is one for the server**, keyed by realm and column, at the size `worldgen_column_cache` gives today. It is watched: for each realm the columns it holds, its hits, its misses, and how many columns of others it drove out, in `ServerMetrics`, `/realms` and the metrics file (the eight that hold most, the others together). Each active realm is sure of half an equal part, the rest goes to who used it last, so a crowd exploring one land does not empty
  the others; one that holds over half while others miss is told in the log. Settings and compiled land are shared by realms of the same file (`Arc`); only the seed differs. A far generator is made when a tile is asked for.
- **One budget**: `realm_memory_mib` bounds what realms other than the main one may hold, counted from loaded chunks. Past it, no new realm opens; who is inside one is never refused their land.
- **One pool, one queue**: `generation_max_tasks` stays the server's. Keys become (realm, chunk). The queue already merges players by distance; since every arrival is near, a storm of openings would pass before those who explore, so openings take at most a quarter of the places.
- `realms_open_most`, `realms_opening_at_once` and `realms_made_per_hour`, for the server and for each pack.

## What must change before a row of another realm is written

Found by the review of R1. Each is harmless while every row is the main realm's, and loses or mixes things the day one is not.

| Where | What would happen | Before |
|---|---|---|
| The first change that writes such a row | An older build would read it as damage: it ships a migration, even an empty one, so that the older build refuses the world | R5, the first in which the game writes one |
| What a realm reads as it opens (lying stacks, what is owed, creatures and their land), the far surface | **Done**: each asks for one realm, a range of keys; nothing lists those of all | R3 |
| `ItemOwner::Block` and `Lying`, the load of a container | **Done**: they say their realm | R3 |
| `PlayerSnapshot`, its save, its insert and its load | **Done**: the realm goes with the place. A player of a realm that is not open comes back at the main spawn, where they were refused as damaged | R3 |
| `opening/missing_content/removal.rs`, `world/save/batch.rs` (`checkpoint_from`) | **Done**: a checkpoint is made for a realm, and a cleaned chunk goes back where it was | R3 |
| `opening/check.rs` | **Done**: `world-check` names the realm of a place | R3 |
| `probe/stacks.rs` | **Done**: it lists the stacks of every realm, and `world-check` says which | R3 |
| `database/rename.rs` | **Done**: `realm.name` holds a name of a pack, and has its line; where both names have a living realm, neither goes | R4 |
| `ServerSurface` (`far/surface.rs`) | **Done**: its pool and its cache went to the server (`FarWorks`), and its bounds are shared | R3 |
| `creature_land`, `creature_lack` | **Done**: an index of each begins with its place | R7 |

## Steps

R2 and R3 in detail; the others are in the ADR.

**R2 rules.** A domain at a time, from the lowest of `domain_order.txt` up. For each:
1. Before: the domain's tests pass, and a test of its visible results exists; if not, it is written first, on the code as it is.
2. The type changes from `Resource` to `Component`, on the main realm's entity, and a parameter of ours takes the place of `Res<..>`. Not Bevy's `Single<..>`: a system whose `Single` finds nothing, or finds two, is skipped without a word (`SystemParamValidationError::skipped`, bevy_ecs 0.20.1), where a missing `Res` stops the program. A system that no longer runs would pass for a step without a visible change. No other change in the same commit, no value, no order of systems.
3. After: the same tests, unchanged. No golden, no snapshot, no protocol byte moves: one that does is a fault of the step.
4. The commit is pushed alone; the next waits for its green run.
5. Every fourth domain: `perf gate`, and the load test of 100 bots against `crowd-100` (tick p99 9.7 ms on 2026-12-25).

Order, each line one commit or more: (1) **written 2027-01-02** (`game_server::realm`: the parameters `Main` and `MainMut`; `RealmBlocks`, and `game_sim::OneWorldPlugin` for the apps with one world); (2) **written 2027-01-02**: messages, stale, residency, sky, spawn point; (3) **written 2027-01-02**: the generator; (4) **written 2027-01-02**: block data, work, fluids; (5) **written 2027-01-02**: `BlockUpdates`, which holds every queue of `mechanisms/`, the networks scripts read, and the trace of `/why`; (6) **written 2027-01-02**: the edits of a frame, what they know of containers, what creatures ask of blocks; (7) **written 2027-01-02**: containers, the work of blocks, lying stacks, what is owed; (8) **written 2027-01-02**: creatures, and what the dead kept for mods; (9) **written 2027-01-02**: flights, and the effects asked for in a tick; (10) **written 2027-01-02**: the far view, who holds each chunk, which players each sees; (11) **written 2027-01-02**: the hour, the weather, the danger, whether players harm one another, the protected areas; (12) scripts: nothing to move. What they read and change is lent to them from the main realm already; their host, their lists and what they wait to hear are one for the server.

**What stays the server's.** `ChunkSaves`: a tick is one batch and one transaction, whatever realms it touched (INV-08, ADR 0024), with the rows of the players, the clock and the halt; cut by realm, an object passed from one to another would be in two transactions. `ChunkGeneration`: one pool and one queue ("Memory and generation" above). Both are kept by chunk: their keys take the realm's number in R3, as do those of `WorldLoads`. `Ways`, the creatures' searches, for the same reason: one pool of threads. The rules of the packs and the settings, the same for every realm. And the lists of one tick that name a player's entity rather than a place (`Releases`, `StruckPlayers`, `BodiesStruck`, `ItemsBroken`, `ItemsBettered`): the player says the realm.

**What a link keeps of a realm**, to be let go of when its player goes to another (R4, in one function): its `ChunkStream` and
`TileStream` (replaced), what it was told of lying stacks (`KnownLying`), of creatures (`KnownCreatures`), of flights
(`Flies::told`), and the container it has open.

**What the compiler does not say.** `Option<Main<..>>` is `None` without a word when a test puts the state nowhere, as `Option<Res<..>>` was. A resource given to `insert_main` compiles, since it is a component: it stops the builds that check assertions. And the tests of `game_client`, `game` and `game_bots` run a real server: whoever moves a state looks for it there too.

## R3 in detail

After R2, 128 functions and parameters of `game_server` ask for the state of the main realm. R3 makes each of them
right for any realm. The game still opens one: a second is opened by the tests alone.

**What is added first**, in `game_server::realm`:

| What | For |
|---|---|
| `Realm(RealmId)`, on the entity of each realm | which one it is |
| `OpenRealms`, a resource: the entity of each number, and the numbers in order, shared (`Arc<[RealmId]>`) so that a loop over them borrows nothing | going through them in the same order on every run: an order of entities would change that of the ids of items and of the rows of a tick |
| `InRealm(RealmId)`, on each player; required by the player's component, the main one by default | whose state is theirs |
| `Realms<D>`, a parameter: `get(number)`, `get_mut(number)`, `numbers()` | takes the place of several `Main` and `MainMut`: one query for all that a system reads of a realm, `D` being a tuple or a `#[derive(QueryData)]` |
| `RealmChunk { realm, pos }`, ordered by realm, then as `ChunkPos` | the keys of what stays the server's. In the main realm the order is today's, which that of `ChunkKey` is not |
| `open_realm`, and `init_main`, which notes how a state begins | a realm that opens begins with every default the plugins gave; what begins otherwise (the generator, the rules the queues follow) is added with its line below |

**A state that is missing.** `Main` fails before the system starts. A query leaves the realm out without a word, so the
guard moves to the opening: one test opens a second realm and compares the components of the two entities
(`EntityRef::archetype`). They are the same, less those listed there with their reason. `Realms` also asserts, in the builds
that check, that each open realm has what it was asked.

**Three shapes**, and what each becomes:

| Shape | Today | After |
|---|---|---|
| Something of the land goes on: creatures, flights, works, movers, block updates, the far surface, spawns | one body | the body for each open realm, in order |
| A player does or is told something | the body for each player | the same, with the state of `InRealm`. Players are never grouped by realm first: what a player waits for does not depend on the others |
| One thing for the server: saves, generation, loads, searches of ways, scripts | keyed by position | keyed by `RealmChunk` |

**Budgets are not multiplied.** Each bound of a tick (block updates, generated chunks taken, checkpoints, spawns tried) is the
server's: a loop hands on what is left, and begins one realm further each tick (`round_robin` has the rule already). With
one realm it is today's order to the bit.

**Order**, each line one commit or more, each pushed alone, as in R2:

1. **Written**: the rows, what the table above says "R3" of, but for the migration. It ships with the first change in which the
   game itself writes a row of another realm (R5): the tests of R3 write theirs in folders of their own, and a migration
   that changes nothing would close worlds to older builds for no reason.
2. **Written**: the parameters above and `InRealm`. The test of the two entities comes with the last state that a realm
   begins otherwise than with its default (line 9).
3. `ChunkSaves` (**written**: a position is given to `saves.of(realm)` or `of_mut(realm)`, never to the saves
   themselves, and the encodings of a tick are bounded for all realms together), `ChunkGeneration` and the loads (**written**: keyed
   by `RealmChunk`, each chunk from its realm's generator and its rows; the caps are one for all), `Ways` (**written**: one
   search of each realm in turn): their keys.
4. Blocks (**written**): movement, edits, `BlockUpdates`, block data, work, fluids, sky. An edit is made in the realm
   of its player, whom no message names. A realm that opens has its queues follow the rules of the content
   (`begins_as`).
5. Streaming: who holds a chunk, residency, unloading, messages, the masks of the sky (**written**: a stream shows one
   realm, and goes to another as a new one; one sweep and one bound of encodings a tick for all); the far view (**written**: a surface for each
   realm, one pool and one cache of tiles for all, `FarWorks`).
6. Things (**written**): containers, works, movers, lying stacks, what is owed. What a player throws, opens or picks up
   is in its realm; the moves, the events of works, the stacks made, moved and ended in a tick are counted for all realms
   together. The scripts are asked of no cell and no lying stack of another realm than the main one.
7. Creatures, spawns, flights, effects (**written**), with what flights strike: blows, where nothing harms, the harms of
   the gauges. What a tick does for the creatures is one share for all realms (`TickShare`), as are how many there may be
   and how many fly. The number of a creature's row is counted for the server: the database finds it by that alone.
8. Players (**written**): who sees whom (one grid for the server, whose cells name their realm; who goes to another realm
   is placed there in the same frame), death, placing, joining, commands, `/why`, the hour and the weather told. A player
   saved in a realm that is open comes back in it. Still of the main realm alone: what `/time`, `/weather`, `/danger` and
   `/pvp` change, for it is saved in `world_meta`, which has one line for the world (R4 gives each realm its own); and
   the block the host looks at, until the client names its realm (R5).
9. Scripts (**written**): what has no realm is the main one's (ADR 0109, 5); they hear of no other until R6. What a player
   does somewhere in another realm is not told to them; what has no place (it joins, wears, presses a button) is. A
   player there has no position, and a command about its place (`players.teleport`, a blow or a launch in its name,
   `ground.give`) is refused with the reason. The creatures and the flights they ask for count with those of every
   realm. The test of the two entities is there (`a_realm_that_opens_lacks_nothing_the_main_one_has`): `open_land` opens
   a realm on a generator, and a realm begins with the hour, the weather, the danger and `players_harm` the world was
   opened with, until R4 gives it its own.
10. The metrics count all realms together (**written**). `Main` and `MainMut` stay for what knows the main realm alone on
   purpose, which is the scripts and the four commands of line 8: they go in R6 with the last of it, and nothing else
   takes one (**gone with R6**). What opens the main realm alone keeps `MainState`.

**Its tests.** Beside each domain, a test with two realms and the same coordinates in both: it happened where it was
asked, and **nothing moved in the other**. Over real links and with a file closed and opened again:
`tests/connection/realms.rs`.

**To settle in R4**: what counts since the start (`BlockCounters`) goes back when a realm closes; each realm has bounds of
its own on what it keeps (`max_modified_chunks`, `max_waiting_fluid_borders`), which are the server's.

**Measured at the end**, before R4: the tick of a server with 1, 10 and 100 open realms without players, and the time
to open one.

## R4 in detail

A pack describes a realm, and a server opens and closes one. Nobody enters one yet: the passage is R5, and until then the
tests alone open any.

**One rule for the file**: it accepts an entry from the step that applies it, never before. An author who writes `on_end`
today is told that there is no such entry, not left to believe that it works.

| Entry of `world/realms/<name>.ron` | Step | Without it |
|---|---|---|
| `generation: land("x")` (`world/realm_lands/x.ron`, written as `world/worldgen.ron`), `flat([...])`, `empty` | R4 | required |
| `extent` (blocks from the origin, horizontally) | R5: the client holds a player at the same edge | the world's |
| `arrival` (a cell) | R4 | the surface near the origin; required by `empty` |
| `sky` (a file of `world/skies/`), `hour` (fixed) | R4 | the world's sky and hour |
| `danger`, `players_harm`, `on_death` | R4 | the world's, as it is now |
| `comes_back`, `mode`, `inventory`, `statuses` | R5: they apply to who passes | `main`; the player's own |
| `guards` | R6 | none |
| `kept: false`, `on_end`, `unclaimed` | R7 | kept: one for the world |

**Order**, each line one commit or more:

1. **Written**: the column caches of the generators become one for the server (`game_worldgen::ColumnCaches`), shared as written above.
2. **Written**: the files: `game_content::realms`, read and validated with the packs, in the report and the reference of packs. They are
   the server's: not in the registry, its snapshot nor its hash.
3. **Written**: what makes the cells of a realm: `land`, `flat`, `empty` (`game_worldgen::FlatLand`, `ChunkGenerator`).
4. **Written**: the rows: a realm made or found by its name and its key, its land kept once by its hash (`game_persistence`,
   `Request::OpenRealm`). What is read as it opens (lying stacks, what is owed, creatures) goes through the reader lane, never in
   the tick (`ChunkLoads::load_realm`), and the main realm is read so too. A renamed file is followed (`former_names`).
5. **Written**: opening and closing (`game_server::realms`): asked, its rows read, its entity made whole, ready; then empty long
   enough, its chunks unloaded and all it did confirmed, its entity gone. A realm never closes while a player, a chunk, something
   that flies or an unconfirmed row is there, nor while somebody asks for it: there is no reservation to give back, which a
   link that is cut would forget. The counters since the start are kept as it goes.
6. **Written**: its sky, hour and weather, its danger, `players_harm` and `on_death`: each answered by the realm, else by the world as
   it is now (`realm::begins_as_main`, `realms/rules.rs`). Under a sky of its own it has a weather of its own, drawn from the
   world's secret and the realm's seed. An hour a file says stands still; else it is the world's, counted by the day of the world's sky
   whatever the realm's own sky says of its own.
   Moved to R5, where somebody can first do it: what a command changes of one realm alone, kept with it.
7. **Written**: `realms` in `world/spawns/`, and in the fragments of `world/worldgen/`; without it, the main realm alone, which files name
   `main`. What packs name of biomes goes by one number in every land (`game_content::worldgen::WorldBiomes`): each land numbers
   its own by their place in its file. A realm keeps the changes of its land with it.
8. **Written**: `server.ron`: `realms_open_most`, `realms_opening_at_once`, `realm_memory_mib` (counted from the loaded chunks),
   `realm_idle_secs`. The command `/realms`, the counts by realm in the metrics file (`RealmsInUse`), the columns each keeps among them.
   The openings take a quarter of the generation threads at most; the first chunks of who arrives wait for R5, where somebody does.
9. **Written**: an example pack with two realms (`content/examples_realms`), its test; `docs/MODDING_SURFACE.md`, the crates' `DESIGN.md`.

**What R5 owed line 6** (**written 2027-01-02**, `EnterRealm`). The client takes everything from the sky of the world: as somebody enters a realm it is told that realm's sky
(the biome numbers of its chunks are that sky's), the parts of the day its hour is counted in (`DayAnchor::still` has its own), and
that there is no weather where the sky has none, or that of the realm left would go on.

**Failure modes to test**: a land that no longer validates against the packs of today; two opens of one realm at once; a close
asked while a chunk is on its way or a row unconfirmed; the writer behind; a realm whose pack is gone; a file that changes after
its realm was made (it keeps its land, as the world does); the server stopped while one opens.

## R5 in detail

A player goes from one realm to another and comes back: by `/realm`, by a death, by joining. Nothing a pack does sends one
yet (R6 for scripts, R8 for blocks), but all of them will ask through the same door.

**The door** is one component on the player, `Going { to, since }`, which a system answers at the beginning of each tick, in the
stage `Join`, before the players are placed. What asks only puts it there: it holds no realm open, moves nothing, and is replaced
by the next.

| Stage | In the server | Where a fault leaves the player |
|---|---|---|
| Asked | `WorldRealms::ask` at each tick until the realm is open. The player plays, and may be harmed or die, which ends it | where they are |
| Passed | In one tick, all in its batch or nothing (`ChunkSaves::accepts_edits` first): what they were at ends, the grid is given back in the realm they leave, the sets of slots are exchanged, what a realm lends goes and the other's comes, the way is written, the player's own row is written with its realm and its place | wholly in one or the other |
| Shown | The link gets new streams, and `EnterRealm` goes before their first chunk | in the second |

The land around the arrival loads once the player is there, as for someone who joins: `Placing` holds them, nothing harms them, and the
client shows its loading screen. ADR 0109 had it load before, for a player to go on playing meanwhile. That would need a second way
for the generation to be asked for a land where nobody is, and a place to give back; it is left for the day the wait is measured too long.

**No hold for the answer.** The first plan held the player until its client had answered, for a time at most. `Placing` holds them already until
their land is loaded, and what a client that does not answer may do is nothing (below): a second hold would protect from nothing and
be one more delay to set.

**A player whose passage does not happen is told so** (`WorldToClient::StaysInRealm`), in its language: why is in the server's log, and in
`/realms` when it is the realm that does not open, since it may be an error of the world's database. R6 tells scripts too.

**What tells the two lands apart on the wire.** Every channel to the client is ordered, so a mark in each is enough, and no tile nor
creature carries an epoch:
- `World`: `EnterRealm`, then the new realm's chunks at once. What comes before it is of the land left.
- `Creature` and `Far`: the server sends nothing of the new realm there before the client's answer, then a mark (`EnterRealm`) first.
  The client, from `EnterRealm` on the `World` channel until that mark, throws away what comes on both.
- The player's place is replicated apart and may come a moment before or after. `EnterRealm` says the chunk of the arrival, and the loading
  screen waits for the land there and around the player.
- Ids of creatures, of stacks that lie and of what flies are never given twice in a run, whatever the realm.

**From the client**, `RealmEntered { epoch }` on the intents' channel, sent as soon as it has forgotten the old land: the intents before it
are of the land left, those after it of the new one.

| Question (`add-network-message`, `server-authority-review`) | Answer |
|---|---|
| Intent or state | "I have forgotten the land I was shown": no place, no realm named. Another epoch than the one awaited is ignored |
| How often | Once for each `EnterRealm`. A flood is bounded by `max_intents_per_frame`, each message constant work |
| Until it comes | Dropped: edits, mining, uses, blows, what is consumed, drawn or let go, acks of chunks and of tiles. A command is answered as refused. Read as ever: looks, hands, emotes, view distances, and screens, whose session ended with the passage |
| If it never comes | The player is in the realm like anyone once its land is loaded: seen, harmed, saved. All the client can do there is walk, look, handle what it carries, throw it included, and is shown neither creatures nor the far land. Its chunks are bounded by what its packets confirm |
| Who may cause a passage | Whoever has `mossholm.realm`, for themselves or for who ranks below; a death; the join. Never a message that names a realm |
| What it costs | One transaction's rows, one `EnterRealm`, new streams. No delay between two of one player: a command asks for a right, and a death has its own. What a player triggers alone (a portal, a script's area) needs one, and brings its setting, `realm_passage_cooldown_ms` (R6, R8) |

**Order**, each line one commit or more, all **written 2027-01-02**:

1. The rows: `player_way` written and read with the player; `realm_meta`, what a command changes of one realm; the migration that makes
   it, by which older builds refuse the world.
2. The messages, `PROTOCOL_VERSION` 86: `WorldToClient::EnterRealm`, its marks on `Creature` and `Far`, `ClientIntent::RealmEntered`; the client's
   and the bots' answer.
3. The client forgets a land without leaving its session: `LeaveLand`, then `EnterLand` (`session/land.rs`), beside `SessionReset`; the sky of
   the realm; the loading screen.
4. What is common to a change of mode and to a passage, in one place (`ModeSwitch::leaves_off`, `Interrupts`); what links keep of a realm let
   go of at one event (`LandLeft`).
5. `Going`, the three stages, `/realm`.
6. The way back, `comes_back`, and joining: a saved realm is asked for, and the way is gone down when it does not open. Who joins straight into a
   realm is shown it as who passes there is: its client would take it for the main one.
7. What a realm lends: `mode`, `inventory`, `statuses`. None is saved as the player's. `realm_modes_never` of `server.ron` names rules:
   a realm whose mode or statuses differ by one of them from what a player without a mode may do does not open. Of a status: what it
   allows, hands that reach further, a harm taken away whole; what it does by degrees has no rule of a mode to compare with.
   A player with 31 sets of slots aside, of the 32 there may be, goes to no realm that lends something: what they will hold there needs a
   place as they leave, and nobody is kept in a realm by what they carry.
8. What a command changes in a realm (`/time`, `/weather`, `/danger`, `/pvp`) is that realm's, and kept with it. Nothing makes it follow the
   world again yet (R7, with the other commands on realms).
9. `extent`, a wall for who moves, edits and flows, which client and server have at the same place. The chunks past it are ordinary chunks, empty:
   nothing else has a case for it. It is kept with the land, which was generated up to it.
10. The chunks of who arrives take a quarter of the generation's places at most while others wait, and all that is left otherwise; the bots'
   `traveller`; documents.

**Accepted**, and to be seen again with realms made on demand (R7):
- `Going` is not saved. Who dies in a realm and leaves before the one they come back to is open is found where they came back to life, at the
  arrival of the realm they died in, and the next death or `/realm back` leads out.
- After a restart, a player whose realm is still waiting for its turn to open after half of `load_timeout_ms` comes one place back on their way, as if
  it did not open, and is saved there; what they held in it waits. Two open at once, so this takes some tens of realms with somebody in each.

**Failure modes to test**: the realm refuses, or closes while asked for; asked twice; dead, or gone, while it opens; saves halted
between the two; a grid that holds stacks with no room for them; 32 sets aside already; the same realm again; an edit sent before the
answer; an old epoch, an epoch never given, an answer with none awaited; a client that never answers; the way longer than 8 and going
round; a way all of whose realms are gone; a status a realm lends that the player had already, and the server killed there; the mode a
realm lends when its pack goes; two passages in two ticks; a link cut between the passage and the answer.

## R6 in detail

Scripts hear of every realm, if their pack says it can. The rule that decides everything else: **nothing changes for a pack that does
not say `realms: true`**, neither what it hears, nor what it is given, nor what it costs the tick.

**A place.** `Pos` gets `realm: number?`, the number of a realm, absent in the main one. ADR 0109 had its name there. But a dungeon made again under
the same name and key (R7) is another land, and a lock kept under `name/x,y,z` would hold there: a number is never given again. It is
also as cheap to pass as `x`. `realms.name(realm)` gives the name (`pack:name`), to tell which land it is; `players.send` names one by that, since
one that never opened has no number.

| Question | Answer |
|---|---|
| A command without `realm` | In the main realm, always. Never guessed from the event heard: a handler that forgets it would act at the same numbers elsewhere, so the examples copy `at` rather than build a place |
| A realm that is closed, or that no pack has | A read gives what it gives of a chunk that is not loaded. A command is refused with "that realm is not open" |
| What has no place (`players.on_joined`, a purchase, a screen, a gauge) | Heard by all, as today |
| A creature, a stack on the ground, by its number | A number is never given twice in a run whatever the realm, so it is enough. What is read of it says `at` with its realm |
| `time`, `weather` | An optional last argument `realm`, the main one without; what changes there is kept there (R5, line 8) |

**A pack without `realms: true`.** One place decides (`game_script::ScriptHost`, which knows whose script runs), by what an event holds and not by who sent it, so
no new event can forget it: an event with a place elsewhere is not queued for it, a read that gives a place elsewhere gives nothing, and a command or a
read that names a realm is refused. It is not asked before an action elsewhere either. A block whose `script` is of such a pack
would be a lock that does not lock: nobody places one outside of the main realm, no script and no flat layer puts one there, and the player is told why.

**Who is asked and lent what.** Today the host is lent the main world for the length of its calls. It is lent the lands of all open realms when a pack with
`realms: true` runs, the main one alone else. What is lent is moved, never copied; the cost is that of some moves for each open realm,
each time commands are made, to be measured with 100 realms in R8. If it is too much, only the realms named are moved.

**Areas** become one thing for the server, as their names are a pack's whatever the realm: `release` names no place, and `script_areas` bounds the pack.
An area has the number of its realm; its saved form gets a second format that holds it, the first being that of the main realm, which is still
written for it. An area of a realm that closed stays; those of a realm that ended go with it (R7).

**Going.** `players.send(player, name)` asks for a passage (`Going`, R5) to where one comes in the realm of that name, or in the main one; `players.teleport` to a
place of another realm, to that very place. It is asked, not done: the script hears `players.on_realm_changed`
(player, from, to) once it is, or `players.on_realm_refused` (player, to, why) if it is not, a word and not an error of the database.
Both events are for every passage, whoever asked for it. `realm_passage_cooldown_ms` bounds the passages of one player that scripts ask for, and blocks since.
R7 adds `players.on_going`, which asks before, with a refusal.

**Guards.** `guards: ["pack", ...]` in a realm's file, and `realm_guards` in `server.ron`, for all realms. A realm does not open unless each is loaded, says `realms: true`
and has all its scripts running (`RealmRefused::Unguarded`). One that stops later refuses what it decides, as anywhere, and lets nobody else in; who is there stays.
The main realm has none. A guard that the packs do not have, or that does not say `realms: true`, is an error as they load.

**New module `realms`**: `realms.all()` (the names of the packs' files), `realms.name(realm)`, `realms.is_open(realm)`, `realms.players(realm)`. Opening and closing them is R7's.

**Order**, each line one commit or more:

**How it is built**, so that no signature of a read or of a judge changes:
- `ScriptWorld::turn_to(realm)` chooses the land the questions that follow are answered of; the runtime calls it before each question about a place,
  from the place itself (`State::read_in`).
- A `VoxelWorld` knows its number (`set_number`, as its edge): who is given a world and tells of a place in it takes the realm from there
  (`scripts::run::place_of`).
- `Event::place` and `About::of(command).at` say where an event happened and where a command is about, each in one `match`.
- The numbers of networks, creatures and lying stacks are each one count for the server (`realm::Numbers`): one is named without a place. They were each
  realm's own until then, but for the rows of creatures.
- The run is in three files: who is there (`scripts/run/present.rs`), what each command does and where (`scripts/run/make.rs`, `Makes`), and the loop (`scripts/run.rs`).
- The events of `time` and `weather` are the main realm's alone. What is made together in one call is in one realm. While an action is decided only its own realm is read.

1. **Written**: the contract: `Kind::Pos` with its realm and `Kind::Realm` in `game_content::script_api`, the files written from it, the guest (`mossholm.cpp`), `VERSION`.
   It needs `cargo xtask script-api` and `cargo xtask script-guest`.
2. **Written**: `realms: true` in `pack.ron`, and the host's one rule for the packs that do not say it.
3. **Written**: places with their realm in all that scripts are told (`Telling`, `hear`, `Deed`), and the end of `number_there`.
4. **Written**: what is lent and read, realm by realm; the judges.
5. **Written**: commands, each in the realm of its place; `Main` and `MainMut` are taken by nothing any more and go, with the line of `AGENTS.md`.
6. **Written**: areas; the blocks whose script hears of one realm alone.
7. **Written**: passages asked for and told; the cooldown.
8. **Written**: guards.
9. **Written**: the module `realms`; `mod-test` that plays two realms; an example with a lock that locks in both; documents.

**Failure modes to test**: the same numbers in two realms, for a lock kept under its place, an area, a container, a stack, a creature; a pack without `realms: true` that
is told nothing by any event of the API (a test that goes through them all); a script that keeps a place and uses it once its realm closed; a
realm that closes between the event and its handler; a guard that fails while somebody is in, and while somebody is on the way; an area saved in
the first format; a teleport asked twice, for one who leaves, who dies; two scripts that send one player to and fro.

## R7 in detail

Realms made on demand, and ended. Everything that a world loses or gives back as one ends is done **by the writer, in the database, once the
realm is closed**: nothing of it is in memory then, its stacks are rows, and no system of a tick has a case for a land that is going away.

**Entries of the file.** `kept: false` alone takes the others: `on_end: destroy | hold(days: n) | way_back(days: n)`, which it must say, and `ends_after_s`,
how long it stays once nobody is in it, 300 by default. Where players hold other slots than their own (`inventory`, or that of its `mode`), `destroy` alone: what is given
for nothing in those slots would come out as theirs, and a realm made to give back whose file lends slots since does not open again. A file with `kept: true`, the default, is the realm of R4. What nobody brought is always
destroyed: a common share (`unclaimed: members`) would need a rule of who may take from it, and waits for a pack that wants one.

**A key.** `realms.open(name, key, players?)` of a script gives it. A file with `kept: false` and no key given is refused, and one with `kept: true` and a key too.
The players listed, 64 at most, are rows of `realm_member`, asked where a player passes; who is in it already stays, and is found there again. Left out,
the list is as it was, or anybody for a new realm. The server keeps the list until the database confirmed it, and a list of which the world knows nobody is refused: either way the realm would be anybody's.

**Whose it is.** The scripts of the pack that wrote the file alone open and close a realm made on demand. Another pack sends somebody to one that is open, or that was asked for of late;
a realm that is kept may be opened by any pack that says `realms: true`. Who goes back to one that ended, or was saved in it, has none made in its place: they go further back.

**How it ends is kept with it** as it is made (`realm.lasts`, `brought`, `held_for`), as its land is: a file that changes since, or goes, takes nothing from who is owed.
`lasts` counts the ticks of the world's clock, and is `NULL` for a realm that is kept. `realm.ends_at` is written as it closes and taken away as it opens.
At a start, each realm that lasts and has no end is given one: the server stopped while it was open. The server tells the writer of those that were left before it asks for any to be opened, in
order, so that none ends under somebody's feet. Once a minute the writer is asked for one that is due, by an index: the cost follows those that end, never those there are (INV-30).

| Stage, each step one transaction of a bounded size | If the server stops after it |
|---|---|
| The realm is ending (`state` 1), at once when a script closed it: its name and its key are free for another; what each player is owed of each type is written beside their count | The next start goes on with it, and nothing is worked out again |
| Its stacks go, 128 at once: to who is owed them, to who brought that very one last, or away, each told to `item_events` | The rest is still there, and what is owed is what is left of `due` |
| Its chunks, its creatures, its sky and the rest of its rows, by ranges, some at once | Goes on |
| Its areas, its own row, and its land if no other realm has it | Done |

**Who brought what** is counted where every change of an item is written, by the writer as it applies an `ItemOp`: from the hands of a player to a block or the ground of a realm that
gives back, added; the other way, taken off, never under zero. No system can forget to count. A stack like no other (data, wear, stacks inside) is noted by itself, and so is what is split off it there; what becomes like no other once it is there, by a script, is still one
of the items brought. What is put in a holder that lies there goes with it, to who brought that one.

**What a pack gives up a name of** (`former_names`) is followed in what was brought and in what waits.

**What waits** is `ItemOwner::Waiting(player)`, `owner_kind` 5, with a row that says which realm, until when, and whether it comes back by itself. It is read once as the player comes in the game,
and told by the writer when a realm that ended left them more, through one queue, so none is there twice. `ItemSystem` alone moves it to their slots, as any stack.
It is given into the player's own slots alone: in those that a realm lends, or the mode it lends, it would stay behind. As many stacks a player as their slots can be numbered (65,536): what is past it is destroyed, and said in the log.

**Ended by a script**: `realms.close(name, key)` sends back who is there, lets nobody in, and has it end as soon as it is empty: who died there leaves as they come back. Its key is another's from then on.
**One that does not open any more** (its land cannot be made) ends in its time all the same, with what is owed.

**Asked before a player goes**: `players.on_going`, with `players.refuse`, for who goes to another realm than the main one; never for the dead who come back, nor for
who leaves: nobody is kept in one. It is asked before the realm opens, so a refusal makes nothing.

**Limits**: `realms_made_per_hour` and `pack_realms_made_per_hour`, for those that are made and not for those that open again, and `realm_may_destroy_items`.

**A land cannot be built by scripts as it opens**: no chunk is loaded before somebody comes. `generation: plan("name")` is for that: `world/realm_plans/<name>.ron` draws rooms, layer by layer and a letter a
block, as `world/structures/` does, and lays each where it says, one over the others. A space is air, a dot leaves what was laid before. 64 rooms of 64 blocks a side at most, laid 256 times in all. The world keeps the file
as it was with the realm. Chunks, the sky's tops and the far view are made from the rooms that reach them (`game_worldgen::LaidLand`): nothing is remembered. No fluid, which would flow, and each cell of a block of several is drawn.

**Order**, each line one commit:
1. **Written**: the migration, the endings in the writer, the counts, what waits: pure persistence, with its kill test.
2. **Written**: the files, the server that asks for endings and sends players back, `/held`, `way_back`.
3. **Written**: the scripts: `realms.open`, `close`, `key`, `find` and its events, `players.on_going`, the module `held` (`on_added`, `on_taken`, `on_expired`); `mod-test`; the example `trial`.
4. **Written**: `plan`, a land laid out room by room in a file.
5. **Written**: a realm follows the world again: the word `follow` of `/time`, `/weather`, `/danger` and `/pvp`, typed in it, takes out what was kept of its own, and it is as its file says, or as the main one. Scripts have no such word.

**Failure modes with a test**: killed in any step; the same key opened while the one before ends; a holder with stacks inside; an answer that comes after its player left and came back;
slots full; slots that are lent; a stack cut in two, named there or put in a holder; a name that changed; a realm closed and asked for again at once; a list that waits; two who brought the same type and a third who took it; nothing taken of the realms whose numbers are beside; a whole end over real links, by each of the three policies.
Without one: a player saved in a realm that ended while they were away (found by their way, as of any realm that does not open, which has its tests); a type of item whose pack is gone; a realm that lends slots
since it was made.
Left to the load tests: a thousand realms that are empty.

## R8 in detail: blocks that lead to a realm

A component of a block, `leads_to(realm: "pack:name")`, sends who is in it the way `/realm` and `players.send` do: `passage::goes`, with the scripts asked first, the guards, the bounds and what is
told when it does not open. It is the block's state that leads, so that a block is put out of use, lit by a signal or by a hand, with the components there are.

| Question | Answer |
|---|---|
| Who is in it | A player whose body touches it, as for `hurts`: in its cell if nothing of it stops a body, else against it or on it. Not the dead, nor who goes through blocks, nor who waits for its land. Creatures and things stay (`MS-42`) |
| Where | `"pack:name"`, `"main"`, or `"back"` (the way back). In the realm it names, it leads back: one block laid on both sides does for both ways. Where one is already, it does nothing |
| A realm made on demand | `for: player` (key `player/<number>`) or `for: everyone` (key `everyone`): the server makes the key, and a script of the pack finds the same realm by it. The first is made for that player alone, in the transaction that makes it; a script of the pack may let others in (`realms.open`), and no block puts them out. The block must be of the realm's own pack, which alone may have one made. For a group, whose key only a script knows, a script sends them |
| When | `after_ms` in it at one go, 0 to 60 s |
| To and fro | It acts on who walked into it, once. Who was put in one (out of a realm, by joining, by `players.teleport`), who stood there as it was laid or put in use (or anybody could send others away), was sent or was refused has to leave it first; into another that leads elsewhere one steps at once. `realm_passage_cooldown_ms` is between two passages of a player that scripts or blocks ask for, all together (`passage::LastSent`): who comes back sooner waits in it |
| What one player can use up | `player_realms_made_per_hour` (30) realms made by going into blocks, whichever they are, out of the 300 of the pack and the 600 of the server. A realm that is there opens all the same. What scripts make counts for the pack alone |
| Checked as the packs load | The realm is there; `for` is said of one made on demand, and of no other; its pack |
| What it costs | Nothing without such a block; else the cells around each player, once a tick (INV-30) |

From the client nothing is new: where a player is, the server says (INV-01).

**Failure modes with a test** (`game_server` `src/passage/leads/tests.rs`, `tests/connection/passage.rs`): two blocks face to face; a player that joins in one, or is placed there in the very tick; one that stays after it
was refused; one that comes back too soon; one that leaves before the time; one that goes through blocks; one that did not move as the block came; two blocks side by side; a player who has too many made, and another who has not; a personal realm let to others.

## Load tests

With the bots (ADR 0030): `traveller` goes to a land of its own by a command, walks, digs, has it end, and begins again. The shipped game stays at 16 players: these need the `load_test` build.

**Written, not run**: `config/load-test/realms.ron`, and `realms-control.ron`, the same bots and the same acts in the main land. The first does for `instances-steady` (180 s), for `instances-churn` (`--seconds 1800`) and for
`instances-storm` (`joins_per_second: 100` in a copy of the file); `server.realms_made` and `server.realms_ended` count what was. To be written once those are read: a generator for each (`instances-land`), and chests that
players fill, whose shares are checked. `instances-killed` is the kill test of `game_persistence`, which has the endings.

| Scenario | What | Passes when |
|---|---|---|
| `instances-steady` | 100 bots, each in its own small realm, 3 min | tick p99 under 16 ms, and at most 20 % over `crowd-100` with the same acts; memory at most 600 MiB over an empty server |
| `instances-land` | the same, each with a land generator and a full view | nothing refused to who is inside; the memory budget refuses the next one |
| `instances-storm` | 100 openings in 10 s, while 20 explore the main realm | no tick over 33 ms; entering takes under 15 s for 95 of 100; the explorers' view delivered as without the storm |
| `instances-churn` | 30 min: enter, build, leave, end, some by four who share a chest | each gets their share and no item is made or lost; memory at the end within 10 % of that at 5 min; no row left of an ended realm; the database queue never full |
| `instances-killed` | the server killed at a random moment of the storm and of the churn | `world-check` clean; each item once; each player somewhere they can stand |

The bounds for memory and for entering are goals set before any measure: R3 measures the cost of a loop over realms and of an opening, and they are set again then, with the reason.

## Left open

Nothing that changes the format. Decided on 2027-01-02: what a realm may lend, and who shows what is held.
