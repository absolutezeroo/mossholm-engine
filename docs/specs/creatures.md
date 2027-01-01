# Creatures: a living world, plan

Plan, written 2026-12-27; steps V1 to V5 are written ("What V1 is" and the next ones, below), V3 to V5 neither compiled nor tested. The owner asked for it that day: the minds of creatures, so that the
world lives. Three decisions, all Proposed: ADR 0102 (what a player does to one), ADR 0096 (whose a creature is, how it moves, how clients know of it) and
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
| `creature_changes/<name>.ron` | what a pack changes of the kinds of others: a deed, a gauge, a field, for one, several or a group | the server |
| `tags/creatures/<name>.ron` | groups of kinds, which each joins from its own file, or by a change | the server |
| `world/spawns/<name>.ron` | where, when and how many come | the server |
| `assets/creatures/<name>.ron` | its model, clips, sounds, particles, colours, size by age | the client alone, neither hashed nor sent |
| `assets/creature_changes/<name>.ron` | what a pack changes of the looks of others: the clip of an act, the sound of a call, a coat, a field | the client alone, the same way |
| `bodies/`, `rules/gauges/`, `rules/harms/`, `rules/statuses/`, `crafting/loot/` | what exists for players, used as it is | |

Nothing is written twice: a creature walks with a body of ADR 0055, gets hungry by the rules of a gauge of ADR 0086, is
poisoned by the same status, and gives with the tables of ADR 0092. Its gauges are written in its own file: what a deer
fears is nobody else's, and no player has it.

### A creature

```ron
// creatures/grazer.ron
(
    body: "ns:grazer",
    tags: ["prey"],
    gauges: {
        "fear": (max: 100, start: 0, changes: [(each_s: -6)]),
        "hunger": (max: 100, start: 60, changes: [(each_s: -0.25)]),
    },
    // At 1, unless a body says otherwise: a step is heard at 8 blocks, a run at 16, a block broken at 24. Smell goes through walls.
    senses: (sees: (range: 20, angle: 280), hears: 1, smells: 6),
    feels: [
        (of: one_of(["#hunters"]), gauge: "fear", within: 16, each_s: 70, at_once: 10),
        (of: player, gauge: "fear", within: 6, each_s: 25),
    ],
    does: [
        (name: "flee", rank: 20, when: gauge(name: "fear", at_least: 50), while: gauge(name: "fear", at_least: 15),
            do: flee(from: cause("fear"), to: 24)),
        (name: "alert", rank: 10, when: gauge(name: "fear", at_least: 12), do: look_at(who: cause("fear"), s: (1, 3))),
        (name: "graze", weight: 8, by: [low("hunger")], when: hours(from: 6, to: 20),
            do: go_to(blocks: ["#pasture"], within: 12), then: [
                act(name: "graze", s: (5, 14)),
                adds(gauge: "hunger", amount: 10),
            ]),
        (name: "rest", weight: 3, when: hours(from: 11, to: 14), do: act(name: "lie", s: (20, 60))),
        (name: "roam", do: wander(within: 10), again_s: (4, 12)),
    ],
)
```

Every field that is read today, with its bounds: `docs/pack-reference/creatures.md`. To come, each with its step: `based_on`
(another creature's file, with what changes: a young, a wild and a tame one are one file and two short ones), its life (V7).

### Deciding (ADR 0097)

A **deed** is something the creature may do: a name, a **rank**, a **weight**, a test, and one or several **steps**.

1. Deeds whose `when` does not hold are left out, those whose `while` would end them at once, and those still resting
   (`again_s`).
2. The highest rank wins: fleeing goes before eating whatever the hunger. No number to balance across the two.
3. Within that rank, one is drawn by weight: `weight`, times each value of `by`, from 0 to 1 (`low(gauge)`, `high(gauge)`,
   `between(gauge, zero, one)`, `near(who, blocks)`). Under a tenth in all, it is not begun: it does not do the same thing
   each time, and never something silly.
4. **It goes to its end**, unless one of a higher rank may begin or its own `while` no longer holds. Two needs whose
   worths cross never make it waver, with no number to say so.

`voice` is apart from the deeds: one that walks may call. A state such as "tame", "angry" or "carrying" is a **status**, so it
has a length, a look, and may be read by any test, a script or another mod.

**Tests** read today: `gauge`, `hours`, `knows(who, within)`, `on(blocks)`, `in_fluid`,
`group_of`, `lit`, `under_sky`, `weather`, `harmed_within(s)`, `all`, `any`, `not`.
To come: `sees`, `hears`, `near(who, blocks)`, `away_from`, `trusted`, `in_biome`, `holds`, `age`, `random`.

**Who**, today: `player`, `one_of` (kinds and `#groups`), `cause(gauge)`, the one that moves that gauge the most: who it
fears; `leader` and `group`, those it keeps to; `striker`, who harmed it last. To come: `prey` (what it may eat), `parent`,
`young`, `mate`, `owner`. **Where**: `block(tag, within)`, `item(tag, within)`, `home`, `shade`, `water`,
`shelter` (a roof), `sound` (the last heard), `last_seen(who)`.

**Steps**, a closed list. What it cannot say, a script does. Read today: `wander`, `go_to` (blocks), `flee`, `approach`,
`follow`, `to_cover`, `call`, `stand`, `sleep`, `look_at`, `look_around`, `act` (lying down and eating are acts, played by the
look), `adds`, `circle`, `go_home`, `hide`, `attack`, and `go_to_place`, where a script says.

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

- **Seen**: within its range and angle, with no opaque block between the eyes. Sneaking leaves of the range what `sneaking` says, half
  without it, and the dark what `dark` says, by the light `lit` says. A look every quarter of a second beside a player, every second far from all, at the 16 nearest.
- **Heard**: how loud one is comes from what its body does: nothing when it stands or sneaks, a step, a run. A block
  broken or placed is heard at once. How far is for the file of the body to say (`noise`, 2026-12-31): 8, 16 and 24 blocks without
  it, 48 at most. A wall leaves of it what the hearer's `through_walls` says, half without it.
- **Only those its file speaks of** are looked at: a herd costs nothing to its own.
- **Remembered**: eight others at most, each with where and when it was last sensed, for ten seconds unless its
  file says otherwise (`remembers_s`): one that ran behind
  a wall is still fled. A feeling by individual, that feeding and striking move, comes with V6 and V7, and is saved.
- **Tells its group**: `call` is the only way: the far one that heard nothing goes on grazing.

### Finding a way

1. **Straight ahead** when the ground allows it: most short walks need no search.
2. **A search (A\*) over the places where that body can stand**: its width and height, the step it climbs, its jump, the
   fall it accepts, fluids. Blocks that harm are closed, and those of `never` (a fence, however low); `avoids` and
   `likes` (names or tags) cost more or less. At most 48 blocks and 4,000 places looked at; beyond, it goes towards
   and searches again on the way.

A search is made on the server's own threads from a snapshot of the chunks, which costs a count of references, never in
the tick. While it waits the creature stands. The way is checked as it is walked: a block that
changed on it, a second without progress, and it is searched again, three times, then the deed fails.

One search shared by those of one body that go to the same place was planned, and set aside: out of the tick and
sixteen a tick at most, there is nothing to spare yet. To be looked at again if a measure says so.

Seen and set aside: `bevy_northstar` (0.8, for Bevy 0.20) keeps a whole grid to be built again after edits and says
nothing of steps, falls nor body sizes; `big-brain` makes entities of each scorer, and its own page names two older
versions of Bevy.

## Where they come from

```ron
// world/spawns/grazers.ron
(
    creature: "ns:grazer",
    with_land: (one_in: 6, group: (3, 7)),        // a group for so many squares of 64 blocks
    over_time: (every_s: 600, most_near: 12),     // around players, never in sight
    population: (most: 12, back_s: 1800, from_beside_s: 7200),   // by region of 256 blocks: one for each that died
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
| `creature_groups_per_100_pieces` | 60 |
| `creatures_alive_radius`, `creatures_told_radius` (columns) | 5, 4 |
| `creatures_moved_per_tick`, which bounds the thoughts too | 1,000 |
| `creature_ways_per_tick`, `creature_way_places`, `creature_way_threads` | 16, 4,000, 1 |

`creatures_strike_players` (`server.ron`), true to begin with: false, nothing strikes a player (a world to build in). Written with F3 of `fauna.md`; a setting of the server, not of the world.

## Seen and heard

`assets/creatures/<name>.ron` is what a part of a character is today (ADR 0082), with more: a `.glb` with its own bones, a
clip for each movement (`idle`, `walk`, `run`, `swim`, `fly`...), a clip for each `act`, the stride that holds the feet to
the ground, which bone is the head (it looks), colours drawn by individual, size by age, sounds and particles by deed
and by movement. A file left out or broken draws a box of the body's size, and the log says why.

Our own models, in the shape language of the player's character, painted and animated by a generator in `tools/` as
the character is: nothing is taken from another game. **The first picture is shown to the owner before the rest.**

## Scripts

### What is there (written 2026-12-30; API 0.23.0)

`creatures.on_using`, `on_harming` (asked before, and `refuse` there refuses), `on_used`, `on_harmed`, `on_deed`, `on_died`,
`on_made`, `on_came`; `get`, `around`, `gauge`, `trust`, `data`, `kind_is`, `deed`, `has_status`, `status_left`, `add_use`; `spawn`, `remove`, `harm`, `add`, `set_data`, `set_trust`,
`request_deed`, `give_status`, `take_status`, `refuse`. An `id` is that of the run: it is another once the creature's land left the memory and came back. Cases, each settled:

| Case | What happens |
|---|---|
| Asking about one that is gone | A read gives nothing; a command is refused (`server.on_refused`) |
| `spawn` where its body is not free, or in land that is not loaded | Refused |
| `spawn` past `creatures_most`, of a kind no pack has, past the world's edge | Refused |
| A handler of `made` that asks for another | Heard at the next tick each time, and `creatures_most` ends it |
| `harm` of a kind without the gauge the harm names | Refused |
| `harm` in an area where nothing harms, or in the safe place around the spawn | Refused, as for players |
| Two harms that kill in one tick | It dies once; the first is its death |
| `harm` with `by` naming a player who left or is dead | Refused |
| Killed by a script without `by` | Gives what one that dies of itself gives (`changed`) |
| `add` that empties a gauge that kills | A death |
| `remove` | No `died`, nothing given |
| `get` in `on_died` | Nothing: it is gone |
| `data` in `on_died` | What the mod kept on it, however many ticks later the death is heard |
| `set_data` while an action is decided | Nothing that handler asked is made, its refusal apart |
| `set_data` of one that is dying or gone, or that only passes | Refused |
| `set_data` past 4096 bytes on the creature, all mods' together, or past what a mod writes in a tick | Refused; what it had stays |
| One that grows into another kind | Its data goes to what it grows into, whose id is another |
| `set_data` in a transaction | Made after it, and only if it is made; a creature gone by then refuses it alone |
| A mod that is no longer there | What it kept stays in the row |
| While the world does not save | Every command is refused |
| While an action on blocks or slots is being decided | Reads of creatures give nothing |
| In `on_using` or `on_harming` | They answer, the creature's data included: what a protected animal is told from |
| A use refused (reach, hidden, area, not holding it) | No `used` |
| A use of what the kind takes, that no rule answers now | `used` with `taken` false; the item is not spent |
| A use a client sends of what neither the kind nor a script asked for | No `used` |
| A use on one that is dying | Refused: nothing is spent |
| `add_use` of a kind or an item no pack has | A line in the log, left out |
| More than 256 items on one kind | The rest are left out |
| A use added by a reload | Told again to whoever knew the kind |
| A use taken away by a reload | A client keeps it until it joins again: a press does nothing |
| `add_use` for every kind | An item used on any creature is for it, so it is no use elsewhere near one |
| A use refused by a script | Nothing is spent, nothing done, no `used`, the hand is not seen to move; the player is told why |
| A use that nothing would tell of (no rule answers, no script asked) | `on_using` is not asked |
| A blow refused by a script | That one is not harmed nor pushed; it was still in the way, and counts in what the blow reaches. A blow that struck nobody else wears nothing |
| A blow on a creature in an area or a safe place that spares it | `on_harming` is not asked |
| A harm by another creature, or by a script | Not asked: `refuse` is for what players do |
| A script that decides and is stopped | Every use and blow of a player on a creature is refused, until a reload |
| `set_data` in `on_using` or `on_harming` | As for any decision: nothing that handler asked is made; keep it from `on_used` |
| A mod that only protects | The first that refuses is the one heard; the others are not asked |
| `request_deed` of a deed its kind's file has not, of one gone or dying | Refused (`server.on_refused`) |
| `request_deed` of one no player is near | Refused: it does not move |
| `request_deed` about a player who is not in the world | Refused, or it would be about whoever is nearest |
| `request_deed` about a player a step's `who` does not name | That step takes whom it would without the request |
| `request_deed` while it is at a deed of a higher rank, or one that cannot be begun | Not begun: `refused`, if the deed is told |
| `request_deed` of the deed it is at, about the same one | It goes on; at another place, it is begun again |
| `request_deed` at a place, of a deed with `go_to_place` | It stands in that cell, or beside it when it is a block, turned to it. Past 48 blocks: refused; no floor there: `refused`; no way to it: `failed` |
| `go_to_place` in a deed that is not `asked` and `told` | Refused as the pack loads: only a script gives a place |
| `request_deed` about another creature | A step whose `who` names its kind is about that one, and not the nearest. About itself, one that is gone or hides: refused |
| Two requests before it thinks | The last one, a use's deed included |
| `request_deed` of a deed with a `when` or a rest | Neither holds it back; its `while` still ends it |
| What is asked and not yet begun, and the creature leaves the memory | Forgotten |
| `on_deed` | Only of deeds marked `told: true`, whoever began them; every script hears it |
| `failed` | A step that could not be done, or no way to where it was going |
| A told deed over as it begins (`adds`, `call`) | `began` then `done`, at once; what it was at goes on |
| It grows while at a told deed | `cut`, under the id it had |
| It dies, is taken away or leaves the memory while at a told deed | No end is told (`died` for a death): a script that keeps something for each asks `creatures.get` |
| `set_trust` | 0 to 100; 0 makes a stranger of them again. It remembers 8 players: past them the least trusted is forgotten. Kept with it if it is kept |
| `set_trust` in `on_using` or `on_harming` | As `set_data`: nothing that handler asked is made, or it would write over what the use or the blow changed |
| `on_harmed` of the blow it dies of | Not told: `died` says who and with what |
| A script harming in `on_harmed` | Heard again at the next tick, and the creature's life ends it |
| `on_deed` and `on_harmed` of one tick | Heard in the order they happened |
| `on_came` | Every creature that appears, every script hears it, with `how`: `wild` (the spawn rules brought it), `spawned` (a script or a command made it), `back` (it came back with its land), `grown` (it took the place of one, `was` says which) |
| One a script asked for | Its script hears `made` first, with its tag, then `came` |
| One that comes back | Another `id`; what a mod kept on it is there to read, which is how a script knows it again |
| One that grows | `came` with `was`, the id that is no more; no `died` for that one |
| One whose row stays asleep (no pack has its kind, no room) | No `came` until it comes back |
| One that is gone again when the event is heard | Reads give nothing |
| More of them than a script keeps up with | They fill half of its queue at most; the rest are dropped and counted |
| What a script reads of the players while it decides | As they were before the frame's requests: an item spent or moved a moment before may still be seen |
| What deciding about creatures costs | Counted apart from that of the edits (`script_tick_steps` each): a blow into a herd never leaves blocks without a judge |
| One blow refused for several creatures | The player is told why once |
| `request_deed(id, deed, about)` | `about`: a player's number, or a table with one of `player`, `creature`, `at` (API 0.23.0). Two of them, or none in the table: the script's error |
| `on_died`, `on_harmed` of what another creature did | `by_creature` says which; `by` is a player alone. It may be gone when the event is heard |
| `on_deed` of a deed about another creature | `other` says which |
| `kind_is(kind, tag)` | Whether the kind is in the group of creatures `tag` (`#` before it or not); `false` for a kind or a group no pack has |
| `deed(id)` | The name of the deed it is at, told or not; nothing between two, or for one that is gone |

Left for later: a creature's name, and `on_born`: no creature breeds yet (V7c).

### Statuses

A script gives a creature the players' statuses (`rules/statuses/`): `creatures.give_status(id, status, seconds?)`,
`take_status`, `has_status`, `status_left` (API 0.22.0). Of a status a creature takes what has a meaning for it:
the gauges of the same names (`each_s`, `once`, `max`), the body (walk, sprint, jump, gravity, climb, swim,
`cannot`), `resists`, how hard it strikes and is pushed (`hands.strike`, `resists_push`), `again`, the length and
`then`. What concerns a player's hands on blocks does nothing.

| Case | What happens |
|---|---|
| A status no pack has, or a creature that is gone or dying | Refused |
| Given again | As its file says: `ignore` is refused, `replace`, `extend`, `stack` |
| 32 statuses held already | Refused |
| A gauge the creature's kind has not | That part does nothing |
| `once` that takes and names a harm | A harm: resisted, told (`on_harmed`), and it may kill |
| Where nothing harms (an area, the spawn) | A status is not stopped: the script that gives it chooses |
| Its time is over | It ends, and `then` follows; nothing is told |
| No player is near | Its time goes on; what its gauges came to is seen when it thinks again |
| It grows into another kind | It keeps them, counted again for that kind at the next tick |
| It leaves the memory, or the server stops | Saved with its row: name, how often it counts, ticks left |
| It comes back after a time away | That time is taken from what is left, 20 minutes at most, as for its gauges; what a status does to them is not caught up |
| Its time ran out while it was away | It ends at the first tick, and `then` follows then, whole |
| Its pack was taken away | It does nothing and keeps its name; its time runs, and nothing follows it |
| A gauge it had over the plain highest, by a status | It comes back with what it had |
| One that passes (never saved) | Its statuses go with it |
| A slowed one on its way somewhere | The way is planned as for its own body: it may give up (`failed`) |
| What the clients see | Its movement and its gauges' effects; no icon, tint or particle of the status |

### The whole of it

| Module `creatures` | |
|---|---|
| Events | `on_came`, `on_harmed`, `on_died` (by whom, of what), `on_used` (a player used an item on it), `on_deed` (one that says `told: true`), `on_born` |
| Reads | `near(at, blocks, kind?)`, `kind`, `position`, `gauge`, `has_status`, `trust(creature, player)`, `data` |
| Commands | `spawn`, `remove`, `request_deed(creature, deed)`, `set_gauge`, `give_status`, `harm`, `set_trust`, `set_data`, `name` |

A script never thinks for a creature at every tick: it adds deeds by file, and `request_deed` asks for one, at a rank (`do` is a word of
Luau's own). That it was asked for, that it began and that it ended are told apart: a flight may cut it. A boss, a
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
| V6 | Harm: struck, dying, giving (written with C6b of `item-components.md`, ADR 0101: by blows and by its own gauges); then striking, homes and young (written with F3 of `fauna.md`); falls, fluids and blocks ("What the world does to one") | Hunting, then being hunted | C6 of `item-components.md` |
| V7 | Raising: fed, trusting, breeding, growing, milked or shorn by an item: planned in "V7: raising", ADR 0102 | A farm | V4, V5 |
| V8 | Scripts | A mod's own creature | V2 |
| V9 | In water and in the air | Fish, birds | V3 |
| V10 | Populations by region: hunted out, coming back, moving on (ADR 0105; "What V10 is") | Seasons that differ | V4, V7 |

After: riding (its driver predicts it: its own decision), leashes, projectiles (C7), parts that bend by themselves.

### What V1 is

- `creatures/<name>.ron` says the body and the deeds `stand`, `look_around` and `wander`, with a rank, a weight and a
  rest; the rest of "A creature" above comes with its step. `assets/creatures/<name>.ron` says the model and its clips.
- `/creature <kind> [count] [x y z]` (`mossholm.creature`, a cheat) is all that makes one. It goes with its chunk.
- On its way it looks two blocks ahead, and jumps, turns or stops: never off a drop deeper than two of its jumps, never
  into a fluid it is not already in, never beside a chunk that is not loaded.
- No block is placed where one stands, by the server's word and in the client's prediction. What a piston pushes, what
  falls and what flows does not ask: left out for its cost (`MS-25`).
- To measure 1,500: `/creature cow 500` three times in a flat place, then F3+P. A scene of `perf/scenes` could hold some
  now that they are saved: not written.

### What V2 is

- The file above: gauges of its own, senses, what others do to the gauges, tests, steps one after the other. The twelve
  animals graze or peck, lie down at noon, sleep at night, look up at who comes and run; hunters follow prey, and
  catch nothing before V6.
- What is seen of it goes to clients as `Acts` (protocol 57): the act it plays, a clip of its look's `acts`, laid over its
  body at rest, and whom it looks at, to whom the look's `head` turns. A player is said by the place, never by name, and
  only to a client that receives that player.
- **The reasons**: `/why` aimed at a creature says its deed and since when, its gauges, whom it knows of, and of each other
  deed why it is not that one. Without it nobody can write a creature. Not live in F3 yet, nor drawn: `/why` is enough
  to write one, and the inspector of F3 speaks of blocks.
- `cargo xtask creature-lab <kind>[=count] ... [--days N]` lives its days without the game, on a flat field, and says how
  long and how often it did what, how its gauges went and which deeds none ever did: an animal that starves in a field
  is found there, not in play. A test lives a day of each of the game's.
- A deed that cannot be done rests two seconds at least, and another is tried at once, three in a thought at most.

### What V3 is

- `ways` in a creature's file: `never`, `avoids`, `likes` (blocks and tags), `fluids: never | wades | swims`, `drops` in
  blocks. All of it is optional: without it, it goes into no fluid and goes down two of its jumps.
- `go_to`, `approach` and `flee` go round what stops them; `wander` turns away, as before: a walk without an aim is not worth
  a search. One that flees runs straight, and looks for a way out when it is shut in or gains no ground.
- What harms is closed to all, whatever the file says: hot blocks, harmful fluids.
- The game's: a tag `fences` (wooden fences and low walls), which holds cow, pig, sheep, hen, rabbit, crab, boar and wolf; deer leap
  them, birds come down from anywhere; those of the woods swim where they must.
- No way at all: the deed rests ten seconds, for all that can be reached was looked at. `/why` says when one waits for a way or
  goes round.
- Settings of the server: `creature_ways_per_tick`, `creature_way_places`, `creature_way_threads`.
- Left out: opening doors, climbing ladders. No animal of the game does either; a door is an edit, which comes with those
  that change blocks (V6 on).

### What V4 is

- Each has one row in the world's database, in the chunk it stands in, under a number never used again: its kind, place,
  heading, gauges, when it was born and when that was so. Written when it comes, when it goes into another chunk, when the
  players leave it, when it goes with its chunk, and every `creature_save_interval_ticks` (five minutes) while it lives: a
  crash takes back that much of one that stays in its chunk, and never makes two of it.
- It comes back with its chunk, its gauges as time left them, a day of absence at most: hungry, never starved. What it was
  doing, whom it knew and what it asked for are forgotten. Its place taken, it stands within two blocks, else it stays
  asleep in the database, as does one whose pack is gone.
- `world/spawns/<name>.ron` says where a kind comes from: `with_land` (a piece of 64 blocks by 64 in so many has a group, once
  and for all, drawn from the seed: worlds made before get theirs as their land is next seen) and `over_time` (around who plays, out
  of the sight of all, fewer than `most_near`). `where` asks biomes, blocks, the open sky or not, a height, a light; `hours`
  holds for `over_time`. `leaves` makes one that is not kept and goes when nobody is near: for the things of the dark.
- Light is worked out by the server at the places tried alone: lamps and sky, a level less a block, the night at 4 of 15 unless the
  file of the sky says otherwise (`daylight`).
- The game's: each animal has its file. How they come back where they were hunted is V10's.
- `/creature_remove <within> [kind]` takes some away for good, now that those put there to try stay.
- Left for later: a world's option against danger.

### What V5 is

- **Groups.** `group: (within, most, of)`: the oldest of those around leads, so all of them find the same one and nothing of
  it is kept nor sent. Past `most`, the next oldest leads another group. `leader` and `group` are read wherever a file says
  who; `follow(who, least, most, s)` keeps between two distances. Two that stand in one place part: the younger steps aside.
- **Calls.** `calls` are what it may say, each heard so far and maybe `about` somebody; `voice` says when it says one by
  itself, whatever it is doing, and the step `call` says one in a deed. `heeds` is what a call of others does to its
  gauges. A call is a noise as well: who hunts the caller hears it. One that was told of somebody does not tell it again:
  an alarm goes as far as the call of the one that saw.
- **Day, night and weather.** The tests `lit`, `under_sky`, `weather` and the step `to_cover`; in the dark one is seen from
  less far (`sees.dark`), and through a wall one is heard less far (`through_walls`). The same work in one place is heard less and less.
- **What one hears and sees of it.** In its look: `calls`, sounds and particles with each movement (`gives`) and each act,
  its `steps` on the sounds of the ground, `coats` (a tint, or another picture on the same model) and `sizes`. The coat and the size
  go by a number the server tells once, drawn from the number it is saved under: the same after a year.
- `Here` holds that number and `Calls` is new (protocol 59).
- **The game's**: cows, sheep, pigs, boars, hens, does and roebucks in herds, wolves in packs, small birds in flocks;
  deer of the three kinds heed one another's bark; rabbits stamp; one wolf howls in the night and the others answer it once; stags
  bellow from evening to morning; small birds sing by day when it does not rain; rain sends sheep, pigs, hens, rabbits and birds under
  something, a storm cows too. Colours of eight kinds are pictures by the same generator, those of deer and boars are tints.
  Their voices are recordings of the pack (`wild_*`, `mhx_*`).
- Left for later: a call moves nothing of the body; a size by age (V7); `in_biome` (V10).

## V7: raising (plan accepted by the owner on 2026-12-28)

ADR 0102. No word of farming in the engine: rules of a press (`takes`), gauges, trust, kinds that grow into others, traits. The numbers below are
where the game's pack starts, all of them in its files.

### What V7a is (written 2026-12-28, neither compiled nor tested)

A press on a creature, `takes`, trust that is saved, `trusted`, `stranger` and `holding`, `/why`. Where it differs from the plan below, this is what is there:

- `of` left out is an empty hand. What a rule does to gauges is `gauges: [(gauge: "hunger", by: 30)]`, 8 at most. `trusted(30)` and `stranger(30)` are plain numbers.
- What it does then is a deed of its own: `does: "eat_from_hand"`, which says `asked: true` in the list, so that it is never drawn. It cuts what it is at, unless that is of a
  higher rank: it goes on fleeing.
- No `every_s`: a rest by player would be forgotten with a restart. A gauge does it (`company` in the game's files), saved as the others.
- One that is not hungry looks away by a last rule for the same items, without a `when`, that takes nothing and asks for `turn_away`: a pack's choice, not the engine's.
- Once a press is answered, 6 ticks go by before the next; the last one asked in between waits. No cooldown is started; scripts hear it (`creatures.on_used`).
- A creature may be 1.5 blocks farther than the player reaches, for it is drawn late and may run. A block hides it when neither its eyes nor its middle are in sight.
- The client is told what a kind takes (`Takes`) before the first of that kind, once for each link. An older world's creatures trust nobody yet.
- The game's: `hay` and `seeds` from grass cut with a hoe; the tags of items `fodder`, `grains`, `fruits`. Cow, sheep, pig, hen and rabbit are fed, and stroked once they
  trust; doe, stag, roebuck, boar and songbird are only fed. Wolf and crab take nothing.
- A class of tool in `of` is not there: a tag of items does it.

### What V7b is (written 2026-12-31, neither compiled nor tested)

What a creature gives while it lives, what it turns into, and what is seen of it. Protocol 80. Where it differs from the plan below, this is what is there:

- A rule of `takes` has `gives` (a table of `crafting/loot/`, drawn with the item in hand as its `tool`), `leaves` (one item in hand in place of what goes), `becomes` (another kind, at once)
  and `ages_s` (so much older, for one that `grows`).
- The step is `gives("table")`, not `lay(item)`: a table may give several things, or none. How often is a gauge's to say, in the same deed.
- What is given lies where the creature stands, and so does what `leaves` when there is no room for it in the bag: what is in hand comes from the hand, the rest from the animal.
- `becomes` keeps what `grows` keeps: trusts, gauges of the same names, statuses, data, coat, row. One that only passed stays from then on. Not with `does`: what it does ends there.
- `shows` is a list, `[(name: "bare", when: gauge(name: "wool", under: 60))]`: the first whose test holds. In the look, `shown: {"bare": "sheep_shorn"}` names another look, which is
  `based_on` this one and says what differs: a model, a coat, sizes, sounds. No part of a model is hidden by name.
- What is seen of one is worked out as it thinks, so a second late at most; a client is not told of it before that is known, or a bare one would come in with its wool.
- The game's: shears (iron), wool (a block), a bucket of milk (drunk, it ends poison), eggs. Sheep and rams are shorn, by anyone; cows and goats milked by one who fed them once; hens
  lay. A young one that is fed from the hand grows two minutes sooner. The mod of the pack donkey saddles it by a rule instead of thirty lines of script.
- Left: a script is not asked about what a living creature gives, nor hears of it (`MS-21`); grey wool for a grey sheep, since a table does not know the coat (`MS-22`).

### What V7c is (written 2026-12-31, neither compiled nor tested)

Two that were fed have young, which take after both. No message changes. Where it differs from the plan below, this is what is there:

- `breeds: (with, when, gauges, young, count, most, within)`: `gauges` is a list as in a rule of `takes`, and each parent pays what its own file says. `with` is its own kind without a word, and one
  of those it names must name it back. The young is for the file of the one that does the step `breed` to say, and that one is its mother.
- `mate` is the nearest that is ready too, within 24 blocks: none where `most` of them and of their young are together within `within`, so that nobody courts for nothing. The step `breed` asks for
  the birth, which is judged once all have thought: both alive, ready by their files as they are then, within 4 blocks, not too many, fewer than `creatures_most` in the world, and room for
  the young where its mother stands (never beside her, or it would go through a fence). Two that ask for the same one have one. With none born, nothing is paid.
- `traits` are drawn from the number of a creature that was not born of two, the same for ever, so that nothing is saved of it; one that was born has the middle of the two, give or take a tenth of
  the range (`strays` says another part), saved (`creature_trait`, with `coat` of one of the two). What a young one has no use for it keeps and hands on: `moves: nothing` for the bull, whose calves are as milky as he and she say.
- `feels(gauge)` multiplies what it feels and heeds, not blows; `needs(gauge)` the gauge's own `changes` that are no harm (`game_sim::Sway::paces`); `gives` how many of each thing its rules and
  deeds give, one at least.
- How much sooner a fed one grows is a column of its own (`sooner`): taken from when it was born, it was lost in a world younger than that.
- The game's: sheep and ram, cow and bull, hen and rooster; goats, horses, donkeys, pigs and rabbits among themselves. **Fed twice within some three minutes**, both of them; then a birth costs the
  ease and some of what it ate. One a time, up to two chicks, three piglets or kits. What differs: `timid`, `woolly`, `milky`, `laying`.
- Left: scripts hear of a birth (`creatures.on_came`, `how` is `"born"`), and neither of whom, nor read or set a trait, nor have two breed (`MS-23`). The wild ones have none by themselves: the
  populations make up for the dead (V10).

### What the world does to one is (the rest of V6, written 2026-12-31, neither compiled nor tested)

What harms a player harms a creature, by the same rules: `harms/*.ron` for a fall that ends, `hurts` of a block, `contact` of a fluid with the statuses it gives and ends, `cushions`, places where
nothing harms. No message changes, nothing more is saved.

- `creatures/suffers.rs` looks at one that moved every 5 ticks, at one that came to rest or beside which a block changed once, and at one that is harmed where it is as often as that harms. One that rests
  on the grass costs nothing. Far from every player nothing happens to it.
- `resists: {"fall": 100}` in its file: how much of a kind of harm, and of those that are a `kind_of` it, does nothing to it. What hurts by such harms alone is no peril on its way: a pack's own walks through lava. A status adds to it.
- A harm that `gives` a status gives it to creatures too, whoever or whatever struck.
- A fluid that goes on giving a status has it last its whole time again once a second (`renew_status`), as a player's: `extend` and `stack` do not count there.
- It drowns by its own gauges, as it starves: `breath` goes down when `breathless`, and `life` when there is none left. All that live on land have fifteen seconds; those that dive, their own.
- What nobody did has no striker: `harmed_within` holds, `knows(who: striker)` does not, and a deed may ask for that. The game's run a few steps.
- The game's: birds, cats, climbers and what weighs nothing do not suffer from falls; a cow pushed off a cliff does.
- Left: what a piston pushes or what falls onto one does nothing to it yet (`MS-25`). A creature does not know that one is on fire but by its status, which no client shows on it.

### What V7d is (written 2026-12-31, neither compiled nor tested)

What lies on the ground is eaten. No message changes, nothing more is saved.

- The step `eat_item(items, within, pace)`: to the nearest stack of these (`"#tag"` or names) within `within` blocks (3 up and down), then one of it. It is made of two steps (`Step::ToItem`,
  `Step::EatItem`): one that was carried on by a belt is followed, one that is gone makes the deed fail. What it does to its gauges is for the steps after it, `adds`.
- One is taken by the item system, in the batch of the frame, journaled as destroyed: of two that ask for the last one, one has it, and the deed of the other fails before its `adds`. Nothing is
  eaten once the saves are halted.
- One it could not reach, or did not have, is tried last the next time: a stack behind a fence does not keep a flock from the other.
- No trust: nobody gave it. So a farm fed by belts and droppers has milk, wool, eggs and young, and the player who comes there is a stranger.
- The game's: all that eat from a hand eat the same of the ground (`find_food`), and those of a farm are as much at ease with it, so that they breed; wolves, lynxes, bears, foxes, raccoons and crows
  eat meat that lies (the new tag `raw_meat`), which draws them to a kill. Under 85 of `hunger` alone: a heap of hay lasts.
- `cargo xtask creature-lab cow=1000 --scene farm`: a crowd with what it eats at its feet, and how much was eaten.
- Left: no script is asked before (`MS-24`). Food for the players only that a mod wants kept has its own cell, or lies out of reach.

### What V10 is (written 2026-12-31, neither compiled nor tested)

Each region of land counts its dead, and time makes up for them (ADR 0105). No message changes; one table more is saved.

- `population: (most, back_s, from_beside_s, region)` in a file of `world/spawns/`. A death of any cause but at a farm (one born of two that were fed) has the region lack one more; `back_s` later there is one
  again. Once `most` died, the first comes `from_beside_s` later, if half of them live in a region beside.
- Those that stay come `over_time` in the place of the dead alone, of the kind or of those `with` it as often as the file has of each, without young. Of those that leave (fish), fewer come: a shoal fished out is found empty for a while.
- `creatures/stocks.rs`: a row for each region where some are missing, worked out when somebody asks and never gone through. Read at the start, written with the death.
- The game's: all that stay have one, those that never came back before too (wolves, bears, horses, owls, seals...), and the four fish. From one more each ten minutes (rabbits, songbirds, frogs, crabs) to
  each two hours (bears, lynxes). Bats, bees, mice, rats, spiders, salamanders and jellyfish come without end, as before.
- `/creature_region <kind> [missing]` says how many live where one stands, or sets how many are missing.
- Left: no script reads nor sets it (`MS-26`); the distant world's scene of the lab; seasons.

### What one shows of what was done to it (written 2027-01-01, neither compiled nor tested)

Seen by the owner: a cow that ate had its head folded under its chest, and nothing said that it was fed, glad, or ready to have young.

- The poses (`tools/creature_models/creatures.py`, `reach_down`): a neck goes `STOOPS` below level and a face `DIPS` at most; what is left is taken by the base of the neck, which goes down the chest and never
  out of it. Asleep too. A bird tips its body more and its head less.
- Three clips more for each that eats from a hand: `nibble` (its muzzle held out, in place of `graze`, which is for the ground), `fond` and `refuse`.
- All of it is acts of deeds and particles of looks: files alone, which a pack changes as any other (`creature_changes/`, `assets/creature_changes/`). Crumbs while it eats; one or two hearts as it was fed, stroked or
  milked, and when it greets who it trusts; many, again and again, from one that is ready to have young (the deed `yearn`) and round two that have; a huff and a shake of the head from one that wants none of it; tufts
  under the shears.

### What the player lives

1. **Wild.** A sheep runs from who comes too near. One who holds what it eats and walks slowly is let nearer.
2. **Fed by hand.** It takes it, chews, and trusts that player a little more, that one alone. It does so only when hungry: trust takes days, not
   a stack of hay in a row.
3. **Trusting.** It no longer runs from that player, follows who holds its food, lets itself be milked and shorn. Others are still strangers to it.
4. **Breeding.** Two that are fed, at ease and not too crowded find each other; a young one is born, follows its mother and grows in one day of the game.
5. **Choosing.** The young take after both parents: the calmest, or those that give the most wool, are worth keeping. After a few
   generations the flock is the player's own.
6. **Left alone.** Nothing is lost: hungry animals give nothing and have no young, and none dies of it.

### The files

```ron
// creatures/grazer.ron, beside what it says today
    gauges: {
        // All that fills with time is a gauge: it is saved, bounded, and goes on while nobody is there.
        "wool": (max: 100, start: 100, changes: [(each_s: 0.08, when: gauge(name: "hunger", at_least: 30))]),
        "ease": (max: 100, start: 0),
    },
    traits: {
        "timid": (from: 0.7, to: 1.4, moves: feels("fear")),    // what frightens it does so more, or less
        "woolly": (from: 0.8, to: 1.3, moves: gives),           // what its `takes` give
    },
    feels: [
        (of: stranger(under: 30), gauge: "fear", within: 4, each_s: 30, at_once: 5),
    ],
    takes: [
        (name: "fed", of: ["#fodder"], takes: 1, when: gauge(name: "hunger", under: 80),
            adds: {"hunger": 30, "ease": 25}, trust: 6, act: "graze"),
        (name: "shorn", of: ["#shears"], when: gauge(name: "wool", at_least: 100), trusts: 20,
            adds: {"wool": -100}, gives: "ns:fleece"),
        (name: "stroked", of: hand, trusts: 10, trust: 1, every_s: 300, act: "look"),
    ],
    does: [
        (name: "tempted", rank: 4, when: knows(who: holding(["#fodder"]), within: 8),
            do: follow(who: holding(["#fodder"]), least: 1.5, most: 2, s: (4, 10))),
        (name: "breed", rank: 2, when: all([gauge(name: "ease", at_least: 60), knows(who: mate, within: 10)]),
            do: approach(who: mate, stops: 1), then: [act(name: "nuzzle", s: 3), breed]),
    ],
    breeds: (with: ["grazer"], when: gauge(name: "ease", at_least: 60), adds: {"ease": -100},
        young: "grazer_young", count: (1, 1), most: 12, within: 12),
    shows: { "bare": gauge(name: "wool", under: 60) },

// creatures/grazer_young.ron
(
    based_on: "grazer",
    body: "grazer_young",
    grows: (into: "grazer", after_s: (1100, 1300)),
    without: ["breeds", "takes.shorn"],
    does: [(name: "keep_up", rank: 3, when: not(knows(who: parent, within: 5)), do: approach(who: parent, stops: 2))],
)
```

| Field | Says |
|---|---|
| `takes` | what a press on it does, 16 rules at most, the first that fits: `of` (items, `#tags`, a class of tool, `hand`), `takes` (how many go), `leaves` (what the player gets for it: a bucket, filled), `gives` (a table of `crafting/loot/`), `adds` to its gauges, `trusts` (the least it must trust that player), `trust` (what it gains, or loses), `every_s` for each player, `when`, `act`, `becomes` (another kind: tamed, cured), `ages_s` (a young one fed grows sooner) |
| `who` gains | `trusted(least)`, `stranger(under)`, `holding(items)`, `mate`, `parent`, `young` |
| `traits` | 8 at most: the least and the most, and what it multiplies: `feels(gauge)`, `needs(gauge)` (what time does to it) or `gives` |
| `breeds` | with which kinds, when, what it costs both, which young and how many, and past how many of them around none is born |
| `grows` | into which kind, and after how long |
| `based_on`, `without` | another creature's file with what changes: an entry of a list of the same `name` replaces it, a new one is added |
| `shows` | names that hold while a test does, 8 at most: its look says what they change (`shown: {"bare": (skin: ...)}`, or `hides` a part of the model) |
| Steps `breed`, `gives(table)`, `eat_item(items, within)` | |

A cow has no sexes; a doe and a stag are two kinds, and `with` says so. A tame wolf is `becomes: "tame_wolf"`: nothing more in the engine.

### A press

- Where a creature is nearer under the crosshair than the block, the press is for it, before the lines 1 to 6 of `item-components.md`. The client is told, with the
  first creature of a kind it meets, which items that kind takes: **only those** go to it. With anything else in hand the press is what it was, so one eats or
  places beside a herd.
- A press that it refuses (not hungry, not trusted) does not fall to the next line. The animal shows it: it looks away. The player reads no number: how one stands,
  comes or keeps away says how much it trusts.
- A tool pays its `costs: (use: ..)`, as any use.

### Saved

One migration: `creature_trust (creature, player, value, fed)`, `creature_trait (creature, trait, value)`, and in `creature` its mother, since when it is of its kind, and
the number its coat is drawn from, which the young take from one of the parents. Animals that exist already get their traits from their own number,
always the same, and trust nobody yet. A press that moves a stack writes the creature in the same tick's batch.

### Steps

Each is usable alone.

| Step | What | The owner sees |
|---|---|---|
| V7a | `UseOn`, `takes`, trust saved, `trusted`, `stranger`, `holding`; `/why` says it | An animal that eats from the hand, follows, and knows you after a restart |
| V7b | `gives`, `leaves`, `becomes`, `shows` | Milk in the bucket, wool and a bare sheep, eggs on the ground |
| V7c | `based_on`, `grows`, `parent` (written with F1 of [`fauna.md`](fauna.md)), `breeds`, `traits`, `mate` | Lambs, calves, chicks that take after their parents |
| V7d | `eat_item`: what lies on the ground is eaten, without a gain of trust; the lab's scene `farm` | A farm fed by belts and droppers |

**What the game's pack has not**: nothing to feed an animal with, for there are no crops yet. V7a adds the least of it: grass cut with a hoe leaves soil and gives **hay**, sometimes
**seeds** (the existing `worked`); apples do for pigs, boars and deer. V7b: shears, a bucket of milk (drunk, it takes a poison away), wool, eggs. Cooking and fields
stay for crops. First raised: cow, sheep, pig, hen, rabbit. The wild ones may be fed and trust, and have no young by hand.

**Models**: calf, lamb, piglet, chick, kit and the shorn sheep, by the generator, with heads and legs of a young one, not an adult made small. **The picture is shown to the owner
before V7c is written.**

### Cases, each a test before the code

| Case | What happens |
|---|---|
| Two feed the same one in one tick | One after the other: the second finds it as the first left it, and keeps the food if it is no longer hungry |
| A press repeated, or a client that asks at every tick | 5 a second at most, as for uses; the gauge refuses the rest |
| A creature named that is gone, far, behind a wall or never told to that client | Refused, counted; the client learns nothing by it |
| Dead, a mode that may not interact, an area that keeps out | Refused, nothing taken |
| The item left the hand since | Refused |
| Bag full when the bucket fills | The full one lies where the creature stands; what a table gives always lies there |
| A stack of buckets | One is filled, the others stay |
| Free builders | Nothing taken, nor left in its place; what is given is given |
| No id is left for the full bucket | As with a full bag: it lies there, and is made when there is one |
| It would become a larger one, under a roof | Refused before anything is spent |
| It becomes another in the tick it dies | It dies: nothing is done to one that is dying |
| The saves take nothing for a moment | A press is refused; what a deed gives waits, 1024 at most |
| The server crashes just after | Both, or neither: no milk with a cow still full |
| A table that gives nothing | The press is done; the pack is warned as it loads |
| Shears worn out | They do nothing, as any tool |
| A ninth player it would trust | The one it trusts least, and has not seen for longest, is forgotten |
| A player removed from the world | Their rows go with them |
| It trusts one player and fears the other beside them | It fears the stranger: fear outranks food |
| Two hold its food | It follows the nearest, and keeps to that one until it is forgotten |
| Tempted over a fence, into a drop, water | Its ways hold: it stops there |
| A crowd follows one player | They keep apart as a herd does; the budget of thoughts holds |
| Struck by one it trusts (V6) | It trusts that one much less; the others as before |
| Its chunk goes in the middle of breeding | Nothing was born, nothing was paid |
| One mate leaves, dies or is chosen by a third | The step fails, and it rests; never two births for one pair |
| Too many around, or `creatures_most` reached | None is born, nothing is paid; `/why` says it |
| No room for the young | Beside the mother, within two blocks; else none is born |
| Parent and child, brother and sister | They may: herds are small. Traits stay within the file's bounds |
| Born of two kinds | The young named by the one that `breeds`; the traits both have are shared, the others are its own |
| Traits of a young one | Between its parents', `strays` of the range more or less (a tenth); always within the bounds |
| It grows and has no room | It waits, and tries each time it thinks: never in a wall |
| It grows while nobody is there, or for a year | Grown as it comes back; through several ages if there are |
| Its mother dies or is far | It follows the group; it grows all the same |
| `grows` in a circle, `based_on` of itself, a kind that is not there | Refused as the pack loads, both files named; circles of `based_on` too |
| Two packs change one creature | Both hold; the one thing that both say, and not alike, is refused as the packs load, both files named. A pack that depends on the other has the last word |
| What is `based_on` a creature that a pack changes | Has the change too, but for what its own file says otherwise |
| A change names a creature, a group or a part that is not there | Refused as the pack loads, its file named |
| A changed creature is not sound (a deed that asks for a gauge taken away) | Refused as the packs load: its file and those that change it are named |
| Two packs change one look | As for creatures: both hold, one thing said otherwise is refused with both files named, a pack that depends on the other has the last word |
| A change gives a clip of its own pack's model | It turns and moves the bones of the same names from their rest as it does there, seen from the whole model, however each tool points their axes. One that moves a bone that hangs from another is refused and shows nothing; so is one that would have the clips of the look move more than 32 nodes. A bone that is not there is told in the log |
| The model of such a clip is not there, or too large | The entry is left out, told in the log, and the one it would take the place of stays |
| A third pack `replaces` the whole look that another changes | The change is made of the look in its place too, without its `model`, whose clips that look does not name, nor its new coats with a picture, painted for another model. Not if the third pack depends on the one that changes: its look then says all there is |
| A change gives the look another model | The coats there were go with the old one; a pack that adds a coat clashes with it. What is `based_on` that look and has no model of its own has the new one, without the coats whose pictures its file painted for the old one |
| Two changes of a look clash, one names a creature that is no more, or passes a limit | The content report refuses them. In the game, the files at fault are left out, both of a clash, and the log says why, once; every creature has its look, with the changes that hold |
| The pack that changed one is gone | The creature is as its own file says again; what was saved of a gauge it has no more is not read |
| Two packs put another in the place of one file of `world/spawns/` | Refused, both named; one that depends on the other replaces the other's file |
| A trait or `takes` that a pack takes away | Its saved values are kept and unread; back with the pack |
| A kind that grew is of a pack now removed | Asleep, as any (V4) |
| Unloaded for a week | Milk, wool: full, once. One egg at most: they are never heaped up by absence |
| Eggs nobody picks up | They go as any lying stack; one is laid only with a player near |
| Two want the same lying hay | One eats it; the other's step fails |
| A client joins beside a shorn sheep | Told with it: bare from the first frame |
| A look that has no `shown` for a name | Drawn as it is |
| Its other look is not read yet | Drawn as it was until it is |
| A hunter in the pen | As in the wild: a fence holds it too, unless its file says otherwise |

### Tests under load

The scene `farm`: 500 at rest in pens, all fed in one tick, then all with wool to take: wake-ups, longest tick, what is consumed (exactly 500), time to come
back to rest. As the owner's guide asks.

### Later

Eggs that hatch, a nest; quality of what is given by how well it lives; names and leads (`name` of a stack is not there yet); a pregnancy that shows; a limit on
kin; milking by a machine (a block that `takes`).

Read on 2026-12-28, through a search's summaries: Vintage Story's husbandry (https://wiki.vintagestory.at/Animal_husbandry): tamer with each generation, fed at a trough, breeding
costs food; Minecraft's (https://minecraft.wiki/w/breed): fed, then five minutes of rest, grown in twenty, a tenth sooner for each meal; Stardew Valley's (https://stardewvalleywiki.com/Animals): friendship and
mood, which decide what is given, with numbers players dispute: hence no hidden score here, `/why` says it all.

## Cases, each a test before the code

| Case | What happens |
|---|---|
| Its chunk goes while it runs after someone | It stops at the edge; the hunt is forgotten |
| A block is put in it, or a piston pushes one | Taken out as a stack is; no room, it is harmed as the pack says, or stays |
| It falls out of the world, drowns, burns | As a player: gauges and harms, nothing of its own |
| It is stuck for a minute | The deed fails; a wander of last resort; never moved by magic in sight |
| The way needs a door, a slab, a ladder, a farm's fence | What its body can do; a shut door is a wall; a fence holds those whose file says `never` |
| No way, a way changed as it is walked, no answer from the server | It rests ten seconds; looked for again, three times in all; it gives up after five seconds |
| The only way is hot, wet, or off a height | Never, by `fluids`, by `drops`; into a fluid only to get somewhere |
| A corner, a hedge, a hunter at the only way out | It runs past them; with no way out at all, it runs on as it can |
| A hundred ask at once | So many a tick, the oldest first; the others stand |
| It dies as the server stops | Its row goes and what it gives is written in one commit: never both, never neither |
| It is struck twice in one tick, by two | Dies once; both are told |
| It is saved in a chunk, crosses, and the server crashes | One row: it is where it was last saved (the kill tests of `game_persistence`, whose creatures cross chunks; restarts of the real server: `tests/connection/creatures.rs`) |
| Its old chunk is loaded before its new row is written | Not before that is confirmed; a number that is here is never read twice |
| Its rows cannot be read | Tried again each second; one that is damaged stays as it is, and the chunk without it |
| A piece of land comes while its ground is not loaded, or the server is full | Given later; hunted out or without a fit place, never again |
| The top of a wood is leaves, a roof or a bridge | With `on`, the ground asked for under them; else what is on top |
| Its pack was removed | Kept asleep, unseen, back with the pack |
| Its file changed body and no longer fits | Put at the nearest free place, else kept asleep |
| A player joins, comes back to life or is in a menu beside a hunter | Not a target for 5 seconds (not done yet); a safe place is safe |
| A player whose mode is not `sensed`, or who is dead | Not feared, not hunted |
| Hundreds shut in a hole | They keep apart by steering; past `most_close` none is born; the budget holds, thoughts wait |
| Two hunters, one prey | Both were after it: both have eaten |
| The leader dies | The oldest left leads; alone, it looks for another group of its kind |
| The leader is farther than `within` | It leads no more: the oldest of those near does, until they meet again |
| Two groups meet | One, led by the oldest of all, up to `most`; the others make the next one |
| An alarm goes from one to the next for ever | Only one that sensed by itself says it |
| A call at every tick | Never two in half a second, whatever the file says; 64 hear one at most, and eight wait to be heeded |
| More than 64 would hear a call | The nearest do; those as near as each other in turn, whichever came first |
| Another prey crosses between two steps of a hunt | The hunt goes on after the first, as long as it is known; once forgotten, the nearest |
| One that sleeps | Says nothing; hears half as well, or as its file says (`asleep`) |
| It rains and there is nothing to stand under | The deed fails and rests; it goes on in the rain |
| Two bodies in one place | The one that came last steps aside, unless its deed takes it elsewhere |
| A client was not told of the caller, or has not drawn it | Not told of the call; or heard from where it is |
| The picture of a coat is missing | Its model's own, and the log says so |
| The days in the lab, which has no sky | No weather, in the open, the light of the hour |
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
`python tools/creature_models/gallery.py install` from `tools/creature_models/beasts.py`, once its sheet was looked at;
`creatures.py` draws them, with a sheet of all of them, in `target/creature_models/` only. It refuses a box that floats, and two faces in one place.
Boxes are measured in sixteenths of a block and painted with 32 texels a block, as the blocks are (`FINE`).

Their coats (2027-01-01): what covers an animal is laid on its body, not on the faces of its boxes (`covering.py`, and `fur`,
`wool`, `feathers`, `scales`, `markings` of `tools/pixel_art/`). Before, each face had strokes of its own: bears looked like
bark, wool like cracked stone, and every border fell as a comb. The insects, painted letter by letter, are as they were.

### How they move (2027-01-01)

The clips of every animal but the insects are made by a library of their own, `tools/animation/`, and looked at with `tools/creature_models/stage.py` before
they enter a pack (skill `creature-animation`). Before, a leg swung as a pendulum from its hip: its foot went through the ground by up to 0.07 blocks, and slid, for the
foot went back by a cosine while the body went on at one speed; knees bent the wrong way.

- **Feet hold** (`foot_lock`, `foot_ik`): a foot that is down goes back exactly as fast as the body goes on, flat, then rolls over its toe. The leg is solved for it,
  two bones and a foot, exactly. That holds in the game at every speed, since a gait goes on with the distance (`Fades`, ADR 0074), and at every size, since the
  distance is counted in steps of the animal's own size (`OneOfAKind`).
- **The body is carried by its legs** (`clips.going`): at each moment as high as the legs that are down reach, each end by its own pair. Sunk by one number for the whole stride,
  as it first was, every measure was right and every animal crouched: what is measured is not what is seen.
- **Each kind has its manner** (`behaviors.MANNERS`): which gaits (`gaits`: lateral walk, trot by diagonals, canter, gallops of horses and of dogs, bounds, hops), how it bears itself
  (`body_motion.Style`), what it does by itself. How often its feet fall follows its size; its speeds are those of its file in `bodies/`.
- **What follows** (`secondary_motion`): ears and tails are weights on springs, late and worked out as a loop.
- **Small lives** (`behaviors.fidgets`, and `fidgets` of its look): a blink, an ear, a swish of the tail, its weight off a leg, each at times drawn for this one animal. Only the client knows of them: a
  deed of the server is what has a meaning, and costs (ADR 0029).
- **Measured on the `.glb`** (`validation`), not on what the solver believes: depth, slide, jumps of a joint, loops, strides a second, feet in the air in a walk.
  Fish, the jellyfish, the bat and the bee have no ground under them; the crab, the spider, the turtle and the seal keep the clips they had, kept out of the ground.

## Read on 2026-12-27

- The owner's guide, `docs/design/gameplay/MOSSHOLM_ANIMAL_AI.md`: what to measure, in the game and without it. Its two
  proposals are in: who hears a call in a crowd (A1), one prey for a whole hunt (A2). Its scenes under load are
  `cargo xtask creature-lab --scene scattered | packed | panic | maze`, to be measured before the fights of V6; the farm came with V7d; the distant
  world is left: V10 costs a look at one row. Two players at a boundary is for the load test's bots. From its first edition, for later: places
  remembered with a date (refuge, pasture, danger) and three traits that are born with one (V7), the count of a region that
  always adds up (V10), a way asked of the body's own neighbours in water and in the air (V9).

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
