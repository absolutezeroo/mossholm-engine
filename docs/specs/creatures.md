# Creatures: a living world, plan

Plan, written 2026-12-27; step V1 is written, neither compiled nor tested ("What V1 is", below). The owner asked for it that day: the minds of creatures, so that the
world lives. Two decisions, both Proposed: ADR 0096 (whose a creature is, how it moves, how clients know of it) and
ADR 0097 (how it decides). The sources are at the end.

Everything about a creature is in `.ron` files of packs. The engine knows none: neither "wolf" nor "sheep", but a
body that has needs, sees, fears, remembers, and picks what to do.

## What makes a world feel alive

What the plan must give a player, each with the part that gives it:

| The player sees | Given by |
|---|---|
| A herd that grazes, lies down at noon, drinks at dusk, and is not there to be looked at | needs that go by the clock, the hour, places it looks for |
| The one that lifts its head first, then all run | senses, an alarm that others hear, groups |
| A hunter that eats once and then sleeps, and does not attack all it sees for ever | hunger is a gauge; the hunt is a deed among others |
| Prey running from the hunter with no player in it | who fears whom is said between creatures, not about players |
| An animal that was fed comes closer; one that was struck keeps away, from that player alone | memory, by individual |
| Tracks of what happened: crops eaten, a nest, a lamb in spring | deeds that change blocks, life and growth |
| Fewer of them where they were all hunted, more the next season | populations (the last step) |

## The files

| File | Says | Who reads it |
|---|---|---|
| `creatures/<name>.ron` | its body, gauges, senses, what it feels for others, its deeds, its life, what it gives | the server alone: a client is told the kind's name and its body, which the content snapshot has |
| `creature_tags/<name>.ron` | groups of kinds, added to by any pack, as `item_tags/` | the server |
| `spawns/<name>.ron` | where, when and how many come | the server |
| `assets/creatures/<name>.ron` | its model, clips, sounds, particles, colours, size by age | the client alone, neither hashed nor sent |
| `bodies/`, `gauges/`, `harms/`, `statuses/`, `loot/` | what exists for players, used as it is | |

Nothing is written twice: a creature walks with a body of ADR 0055, gets hungry with a gauge of ADR 0086, is poisoned
by the same status, and gives with the tables of ADR 0092.

### A creature

```ron
// creatures/grazer.ron
(
    body: "ns:grazer",
    gauges: ["ns:life", "ns:hunger", "ns:fear"],
    tags: ["ns:prey"],
    senses: (
        sees: (range: 20, angle: 280),
        hears: 1.0,            // 1: a step at 8 blocks, a run at 16, a block broken at 24
        smells: 6,             // blocks, through walls
    ),
    feels: [
        (of: "#ns:hunters", as: fear, within: 16, adds: 60),
        (of: "player", as: fear, within: 6, adds: 25, unless: any([trusted, sneaking])),
    ],
    group: (size: (3, 7), within: 12, leads: oldest),
    does: [
        (name: "run", rank: 10, when: above("ns:fear", 50), do: flee(from: feared, to: 24, pace: run), calls: alarm),
        (name: "watch", rank: 5, when: above("ns:fear", 20), do: look_at(feared), for_s: (2, 5)),
        (name: "graze", weight: [need("ns:hunger")], when: hours(6, 20),
            do: [go_to(block("#ns:pasture", within: 12)), act("graze", s: 2.5), turns_block("ns:bare_soil"), adds("ns:hunger", 30)]),
        (name: "rest", weight: [0.4], when: hours(11, 14), do: lie(s: (20, 60))),
        (name: "keep_up", rank: 1, when: away_from(leader, 10), do: go_to(leader)),
        (name: "roam", weight: [0.2], do: wander(within: 10), again_s: (4, 12)),
    ],
    gives: [(table: "ns:grazer")],
)
```

`based_on` takes another creature's file and changes what is said, as for bodies: a young, a wild and a tame one are
one file and two short ones.

### Deciding (ADR 0097)

A **deed** is something the creature may do: a name, a **rank**, a **weight**, a test, and one or several **steps**.

1. Deeds whose test does not hold are left out, and those still resting (`again_s`).
2. The highest rank wins: fleeing goes before eating whatever the hunger. No number to balance across the two.
3. Within that rank, each weight is a product of values from 0 to 1 (`need(gauge)`, `near(..)`, `rested`, a number),
   through a curve said by its two ends. Those under half of the best are left out (`plausible`), and the draw is by
   weight among the rest: it does not do the same thing each time, and never something silly.
4. **It keeps to what it began**: the deed under way counts one and a half times (`keeps`, 1.5), and `for_s` gives the
   least time before it may be left for one of its own rank. A higher rank cuts it at once.

`legs`, `head` and `voice` are apart: a deed takes the legs unless it says otherwise, so one that walks also looks at
you and calls. A state such as "tame", "angry" or "carrying" is a **status**, so it has a length, a look, and may
be read by any test, a script or another mod.

**Tests** are those of the gauges (`when` of `gauges/`), and: `sees`, `hears`, `near(who, blocks)`, `away_from`,
`harmed_within(s)`, `trusted`, `hours`, `weather`, `under_sky`, `lit`, `in_biome`, `on(block)`, `holds`, `alone`,
`age`, `random`. `all`, `any`, `not` combine them.

**Who**: `feared`, `prey` (what it may eat), `striker` (who harmed it last), `leader`, `parent`, `young`, `mate`,
`owner`, `player`, a kind, a tag. **Where**: `block(tag, within)`, `item(tag, within)`, `home`, `shade`, `water`,
`shelter` (a roof), `sound` (the last heard), `last_seen(who)`.

**Steps**, a closed list. What it cannot say, a script does.

| Theme | Steps |
|---|---|
| Moving | `wander`, `go_to`, `follow`, `flee`, `keep_away(least, most)`, `circle`, `patrol`, `surface`, `dive`, `take_off`, `land`, `leap_at`, `burrow` |
| Being | `stand`, `lie`, `sleep`, `look_at`, `look_around`, `hide`, `act(clip)` |
| Speaking | `call(alarm, food, here)`: others of its group hear it as they hear any noise |
| Eating and carrying | `eat_item`, `turns_block`, `adds`, `take_item`, `drop_item`, `lay(item)` |
| Others | `strike`, `throw`, `breed`, `feed(young)`, `give(status)` |
| Anything | `script(name)`, `emit(particles)`, `sound` |

A step ends as done or failed; a failed one ends the deed, which then rests (`again_s`, at least 2 seconds): no
creature tries an impossible way at every thought.

### Senses and memory

- **Seen**: within its range and angle, with no opaque block between the eyes. Sneaking halves the range, dark halves
  it unless it `sees_in_dark`. A look at most every quarter of a second, at the 16 nearest.
- **Heard**: a noise is an event with a range, made by what is already known: a step, a run, a landing, a block broken
  or placed, a door, a call. Nobody listens to silence: no noise, no cost. Walls do not stop it, they halve it.
- **Remembered**: eight others at most, each with where and when it was last seen, and a feeling from −100 to 100 that
  fades. Feeding adds, striking takes away much. Trust is saved, the rest is not.
- **Tells its group**: `call` is the only way: the far one that heard nothing goes on grazing.

### Finding a way

1. **Straight ahead** when the ground allows it: most short walks need no search.
2. **A search (A\*) over the places where that body can stand**: its width and height, the step it climbs, its jump, the
   fall it accepts, water, doors it opens. Blocks that harm are closed, `avoids` and `likes` (tags) cost more or less.
   At most 48 blocks and 4,000 places looked at; beyond, it goes towards and searches again on the way.
3. **One search for many**: those of one body that go to the same place share it.

A search is made on the server's own threads from a snapshot of the chunks, which costs a count of references, never in
the tick. While it waits the creature turns and starts walking. The way is checked as it is walked: a block that
changed on it, a second without progress, and it is searched again, three times, then the deed fails.

Seen and set aside: `bevy_northstar` (0.8, for Bevy 0.20) keeps a whole grid to be built again after edits and says
nothing of steps, falls nor body sizes; `big-brain` makes entities of each scorer, and its own page names two older
versions of Bevy.

## Where they come from

```ron
// spawns/grazers.ron
(
    creature: "ns:grazer",
    with_land: (one_in: 6, group: (3, 7)),        // a group for so many squares of 64 blocks
    over_time: (every_s: 600, most_near: 12),     // around players, never in sight
    where: (biomes: ["ns:plains"], on: ["#ns:pasture"], under_sky: true, height: (0, 200)),
    when: hours(5, 19),
    leaves: never,                                // or (beyond: 96, after_s: 30)
)
```

- **With the land**: the first time a column of chunks is lived in, drawn from the seed and the place. So a world that
  exists already gets its creatures too, unlike ore: a mark says which columns had theirs.
- **Over time**: tries are made for each player, never for each chunk (INV-30): from 24 to 96 blocks away, out of
  sight, with all of `where` and `when`, and under `most_near`. `lit: (0, 0)` asks for the dark: the server knows the
  sky's light, not the lamps' (ADR 0042), so a small flood is worked out around the one place left once every
  other test held.
- **`leaves`**: those that come at night go with nobody near; those of the land stay.
- **By hand**: `/creature`, an item, a block (`responds`), a script.
- `creatures_most` for the server and `most_near` by player; a farm of a thousand in a hole stops at `most_close` by
  square of 8 blocks: nobody is born there any more.

## Whose they are, and what they cost (ADR 0096)

- **The chunk it stands in owns it.** One row in the database, by an identity that is never used again: what crosses a
  border changes its chunk's number, so it is never in two places after a crash. On the server it is an entry of one
  resource, as a stack that lies is, not an entity.
- **It moves as players do**: its mind writes a `MoveInput`, the same function moves it. Belts, currents, ladders,
  ice, slopes and statuses act on it with nothing more to write, and a mind can do nothing a body cannot.
- **Clients work out the way themselves.** The function is the same on both sides, so the server says what a creature
  does when that changes, with its exact place, not where it is ten times a second. As the stacks that lie do.
- **Nobody near, nothing done**: past `creatures_alive_radius` (5 columns, one more than clients are told of) it is still. When a player comes back, its
  gauges have gone on by themselves, as they are worked out from the clock; it grows, gives birth once at most, and
  stands a little farther, within its ground.
- **Standing still costs nothing**: a body at rest is not stepped until it decides something or a cell near it changes.
- **Thinking follows distance**: 4 times a second within 24 blocks of a player, once a second beyond 48, each at its
  own tick. What strikes or frightens it is thought about at once.

What that should cost, **to be measured, nothing here is**: 100 players with 15 creatures each are 1,500, of which
perhaps 600 move. The movement alone of a player takes 1 to 2 µs in the bench and 4 to 10 µs in a real tick
(`perf/budgets.json`), so 1 to 6 ms, for a tick that may take 16. That is why rest is free, why nothing
past the alive radius walks, and why the first gate of step V1 is this number, before any mind is written.

| Setting of `server.ron` | Starts at |
|---|---|
| `creatures_most` | 2,000 |
| `creatures_alive_radius`, `creatures_told_radius` (columns) | 5, 4 |
| `creatures_moved_per_tick`, which bounds the thoughts too until they cost more (V2) | 1,000 |
| `creature_ways_per_tick`, `creature_way_places` | 16, 4,000 |

`world.ron` gains `dangers: true`: false, nothing strikes a player (a world to build in).

## Seen and heard

`assets/creatures/<name>.ron` is what a part of a character is today (ADR 0082), with more: a `.glb` with its own bones, a
clip for each movement (`idle`, `walk`, `run`, `swim`, `fly`...), a clip for each `act`, the stride that holds the feet to
the ground, which bone is the head (it looks), colours drawn by individual, size by age, sounds and particles by deed
and by movement. A file left out or broken draws a box of the body's size, and the log says why.

Our own models, in the shape language of the player's character, painted and animated by a generator in `tools/` as
the character is: nothing is taken from another game. **The first picture is shown to the owner before the rest.**

## Scripts

| Module `creatures` | |
|---|---|
| Events | `on_came`, `on_harmed`, `on_died` (by whom, of what), `on_used` (a player used an item on it), `on_deed` (one that says `told: true`), `on_born` |
| Reads | `near(at, blocks, kind?)`, `kind`, `position`, `gauge`, `has_status`, `trust(creature, player)`, `data` |
| Commands | `spawn`, `remove`, `do(creature, deed)`, `set_gauge`, `give_status`, `harm`, `set_trust`, `set_data`, `name` |

A script never thinks for a creature at every tick: it adds deeds by file, and `do` asks for one, at a rank. A boss, a
shopkeeper, a golem that carries from chest to chest or a mount are made of those.

## Steps

Each is usable alone. Nothing dangerous comes before players can defend themselves.

| Step | What | The owner sees | Waits for |
|---|---|---|---|
| V1 | One creature: files, body, owner, told to clients, drawn; `/creature`; it wanders. Cost measured with 1,500 | An animal that walks about | |
| V2 | Deciding: needs, deeds, senses, memory; the reasons shown (below) | It eats, rests, watches you, runs | V1 |
| V3 | Ways: searches off the tick, shared, checked as walked | It goes round a wall, opens nothing it should not | V1 |
| V4 | They stay: saved with their chunk; come with the land and over time | A land that has its animals | V2, V3 |
| V5 | Groups, calls, day and night, sounds, colours and sizes | Herds | V2 |
| V6 | Harm: struck, dying, giving; then striking | Hunting, then being hunted | C6 of `item-components.md` |
| V7 | Raising: fed, trusting, breeding, growing, milked or shorn by an item | A farm | V4, V5 |
| V8 | Scripts | A mod's own creature | V2 |
| V9 | In water and in the air | Fish, birds | V3 |
| V10 | Populations by region: hunted out, coming back, moving on; its own decision record | Seasons that differ | V4, V7 |

After: riding (its driver predicts it: its own decision), leashes, projectiles (C7), parts that bend by themselves.

### What V1 is

- `creatures/<name>.ron` says the body and the deeds `stand`, `look_around` and `wander`, with a rank, a weight and a
  rest; the rest of "A creature" above comes with its step. `assets/creatures/<name>.ron` says the model and its clips.
- `/creature <kind> [count] [x y z]` (`mossholm.creature`, a cheat) is all that makes one. It goes with its chunk.
- On its way it looks two blocks ahead, and jumps, turns or stops: never off a drop deeper than two of its jumps, never
  into a fluid it is not already in, never beside a chunk that is not loaded.
- No block is placed where one stands, by the server's word and in the client's prediction. What a piston pushes, what
  falls and what flows does not ask: left out for its cost, to be settled with what harms them (V6).
- To measure 1,500: `/creature cow 500` three times in a flat place, then F3+P. A scene of `perf/scenes` can hold some
  once they are saved (V4).

**The reasons are shown from V2**: aimed at with F3, a creature says its deed, the ranks and weights of the others and why
each was left out, its gauges, what it senses and its way, drawn. Without it nobody can write a creature. And
`cargo xtask creature-lab <kind>` plays a thousand of its days without the game and says how long it did what:
an animal that starves in a field is found there, not in play.

## Cases, each a test before the code

| Case | What happens |
|---|---|
| Its chunk goes while it runs after someone | It stops at the edge; the hunt is forgotten |
| A block is put in it, or a piston pushes one | Taken out as a stack is; no room, it is harmed as the pack says, or stays |
| It falls out of the world, drowns, burns | As a player: gauges and harms, nothing of its own |
| It is stuck for a minute | The deed fails; a wander of last resort; never moved by magic in sight |
| The way needs a door, a slab, a ladder, a farm's fence | What its body can do and its file opens; a fence is higher than its jump |
| It dies as the server stops | Its row goes and what it gives is written in one commit: never both, never neither |
| It is struck twice in one tick, by two | Dies once; both are told |
| It is saved in a chunk, crosses, and the server crashes | One row: it is where it was last saved |
| Its pack was removed | Kept asleep, unseen, back with the pack |
| Its file changed body and no longer fits | Put at the nearest free place, else kept asleep |
| A player joins, comes back to life or is in a menu beside a hunter | Not a target for 5 seconds; a safe place is safe |
| A player builds freely, watches or is dead | Not feared, not hunted |
| Hundreds shut in a hole | They keep apart by steering; past `most_close` none is born; the budget holds, thoughts wait |
| Two hunters, one prey | One eats what lies; the other's step fails |
| The leader dies | The oldest left leads; alone, it looks for another group of its kind |
| `/time` jumps, or an unloaded year | One step of catching up, bounded; nobody starves while nobody looks |
| A noise in a loop to pull them (a door, a machine) | The same noise from the same place is heard less and less |
| Single player paused | Everything stands: the world's clock does |
| A client has not the model, or is missing a chunk | A box; the server's next word puts it right |
| A client claims anything of a creature | It cannot: it only says it strikes or uses, judged as the rest (INV-01) |
| Eaten crops in a protected area | A change by a creature asks the same rules as one by a block |

## The game's first ones

Named by the owner on 2026-12-27: pig, cow, sheep, roe deer, doe, bird, crab, wolf, boar, and more to come. Added
beside them: a stag, a hen and a rabbit, which cost nothing more to draw. The owner also said yes that day to three
choices: danger comes mostly from natural hunters, with one thing of the dark, and a world's option turns danger off;
animals are saved with the world, and worlds that exist already get theirs; the models are our own.

Their shapes, colours, joints and clips (`idle`, `walk`, `run`, `fly` for what has wings) are written by
`python tools/creature_models/creatures.py` from `tools/creature_models/beasts.py`; `--sheet-only` writes them, with a
sheet of all of them, in `target/creature_models/` only. It refuses a box that floats, and two faces in one place.

## Read on 2026-12-27

- Deciding: Kevin Dill, *Dual-Utility Reasoning* (Game AI Pro 2, ch. 3): rank, then weight, dropping what is far below the
  best; Mike Lewis, *Choosing Effective Utility-Based Considerations* (Game AI Pro 3, ch. 13): products of curves from 0 to
  1, runtime and cooldown, a bonus to what was last chosen, which moves the swinging between two choices rather than
  ending it: hence the least time here. Both free at https://www.gameaipro.com/.
- Creatures as data: Hytale's roles as its community documents them (https://hytalemodding.dev/en/docs/guides/npc-workings/npc-role):
  an ordered tree, with states to link by hand and actions nothing outside may cancel; Vintage Story's tasks
  (https://wiki.vintagestory.at/index.php/Modding:Entity_Behavior_taskai): slots, a priority and another to be cancelled;
  Bedrock's goals (https://learn.microsoft.com/en-us/minecraft/creator/reference/content/entityreference/examples/aigoallist),
  read to miss no ordinary case.
- Worlds that go on unseen: Rain World (https://www.gamedeveloper.com/design/crafting-the-complex-chaotic-ecosystem-of-i-rain-world-i-),
  S.T.A.L.K.E.R. (https://www.gamedeveloper.com/pc/interview-inside-the-ai-of-i-s-t-a-l-k-e-r-i-): what is far is worked
  out coarsely, and its needs system was cut before release: needs come here in V2, not last.
- Cost: Paper's activation ranges (https://docs.papermc.io/paper/reference/spigot-configuration), Pufferfish's thoughts by
  distance (https://docs.pufferfish.host/setup/pufferfish-fork-configuration/), Castle Story's ways in a voxel world
  (https://gdcvault.com/play/1025151/, the summary alone), one search for many (https://www.redblobgames.com/pathfinding/tower-defense/).
- Spawning: https://minecraft.wiki/w/Mob_spawning. No code taken from any.
