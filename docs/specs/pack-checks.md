# What is told to who writes a pack, and to who dies

Plan, written 2027-01-01 from five of the owner's guides (`docs/design/gameplay/`: crafting, loot, audio, particles,
survival) and approved the same day. It takes up their ten proposals but S2.

**Why.** A pack that is wrong without breaking any rule loads, plays, and is found out by players: a recipe that makes
ingots out of nothing, a plank nobody can make since an update, an alarm without its words. And a player who dies is told
of one cause where there were three.

**What it is not.** No check here refuses a pack: a gain may be meant, a warning may be made softer. None runs in the game
but the two that say so (V2, P2). No new command where one exists: the content report and `cargo xtask loot` say more.

## The two places

| Asked | Where | Reads |
|---|---|---|
| C1, C2, S1, P1, V1 | `cargo xtask content-report`, its warnings and its `--against` | the packs' files, in `game_content` |
| D1, D2 | `cargo xtask loot`: what it says of a block, `--yields FILE`, `--against FILE` | `LootRules` of `game_server` |

Considered, and not taken: to work out the odds of loot in `game_content`, beside the rest. The rule that reads a table
(`last`, `when`, `one_of`) would then be written twice, and the day one changes the tool lies. The odds are worked out over
the lists the server draws from, by the same `When::unmet`.

## The steps

- [x] **C1, loops that give more than they take** (`game_content/src/recipes/loops.rs`). Chains of at most 4 recipes, each
  taking what the one before gives, the first what the last gives. Each is balanced in whole numbers; what is left over is
  the gain. First with what is surely given, then, for the others, on average. What the gain costs (another item, a tool's
  uses, fuel) is said. One loop for each set of recipes, none that holds a smaller one. Past 2,000,000 steps the search
  stops and says so.
- [x] **C2, what can no longer be had** (`game_content/src/report/making.rs`). The report keeps every *way* to have
  something: a block of the land, a block broken, an item placed, a recipe at a place that makes it, a fluid taken, a
  table that creatures or rules give from. `--against` works out what can be had before and after, and names each first
  thing lost, why, and what goes with it. What scripts give is not known, and said.
- [x] **D1, exact odds** (`game_server/src/loot/odds.rs`). How often nothing comes, of each item how many on average and
  how often at least one, and each outcome with how often, up to 1,024 of them; past that the averages alone, which stay
  exact.
- [x] **D2, yields of two versions** (`game_server/src/loot/yields.rs`). For each block and each table, by way, tool,
  biome and state as far as its entries ask of them: how many of each item for 1,000. What changed is told under the table
  it comes from.
- [x] **S1, sounds without their words** (`game_content/src/sounds/notes.rs`). A sound that `says` a text no language has;
  one that `warns` and says nothing; one that takes the place of a sound that warned or said something, and does not.
- [x] **P1, effects that warn less** (`game_content/src/particles/notes.rs`). One that takes the place of a `warning` and is
  none, is seen later, shorter or from less far. Read in the files, not on captured pictures: whether it is legible stays
  for the eyes of its author.
- [x] **V1, statuses that end themselves** (`game_content/src/statuses/swings.rs`). A gauge that gives a status under a
  value, when that status pushes the gauge out of it: played for a minute with nothing else, and told if it goes on and
  off more than three times. What the guide advises, an end apart from the start, could not be written: a status that a
  gauge gives now has `until`. The rules are counted here again, since `game_content` may not use `game_sim`: a test of
  `game_server` (`gauges/tests/lasting/swings.rs`) plays the same files by both.
- [x] **V2, what one died of** (`game_server/src/gauges/past.rs`). The server keeps the last harms of each player, and the screen `death` lists them: at most
  5 lines, the last first, harms of one kind added up, how long ago, and the protections that had just ended. A gauge the
  player may not see is not sent. Buttons: **Respawn** and the way out (**Main menu** in the engine's look, **Save and quit to
  title** or **Disconnect** in the game pack's). In the look the pack has today; a new protocol
  version, since `Died` carries them.
- [x] **P2, a first sign for each danger** (`game_client/src/particles/pool.rs`). 20 warnings of 100 particles in a pool that
  is nearly full: the first four took the 410 places kept for warnings, the sixteen others showed nothing. So a third of
  those places is now for the first 6 particles of each warning alone. Nothing is tracked nor taken from who is there.

S2 (one loop of sound for many machines) is there already: what goes on is heard as one, from the nearest, louder when
they are many (`game_client/src/sounds/given.rs`). Kept aside until a hall of machines tires somebody.

## For mods

Everything above reads the files of every pack loaded, by what they say and never by a name of the game's. Packs change the
death screen as any menu (`assets/ui/menus/death.ron`): its list `harms` may be left out. What a kind of harm is called
there is a text of its pack. A script hears what it heard before (`harms.on_dealt`, `harms.on_died`); it is asked nothing
here.
