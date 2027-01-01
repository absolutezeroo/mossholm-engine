# Fauna: many animals, plan

Asked by the owner on 2026-12-28, plan accepted the same day: 44 kinds more, for each kind of land, each with its own ways, clips, voices, food, sleep, fears and dealings
with the others; both sexes where it shows, and young. All of it by files of packs, and open to scripts. The engine is that of
[`creatures.md`](creatures.md) (ADR 0096, 0097, 0102): this plan says what it lacks, and in which order.

## The kinds

| Land | Kinds |
|---|---|
| Forests, taigas | brown bear, raccoon, squirrel, fox, badger, hedgehog, owl, woodpecker, lynx, moose |
| Plains | butterfly, bee, ladybird, horse, donkey, goat, mouse, crow, firefly |
| Rivers, lakes | duck, frog, beaver, otter, heron, salmon, trout |
| Beaches, seas | gull, sea turtle, sardine, jellyfish, seal |
| Mountains, cold | ibex, marmot, golden eagle, polar bear, arctic fox, reindeer, snowy owl |
| Caves | bat, rat, spider, salamander, glow-worm, cave fish |

## Four ways to live, by what a kind needs

| | Decides | Kept | For |
|---|---|---|---|
| Whole | as today | yes | bear, horse, lynx |
| Light | seldom (`senses.every_s`), straight on (`ways.straight`) | no: it `leaves` | mouse, frog, rat |
| Shoal | one mind for 5 to 30 bodies, which each client places around it | no | sardine, bee, bat |
| Air of the place | the client alone, nothing on the server: it lands and flies off as one comes near; not to be caught nor fed (the owner's word) | no | butterfly, ladybird, firefly, glow-worm |

## Steps

| Step | What | Kinds |
|---|---|---|
| F1 | A file based on another, both sexes, young that grow, families that come together; the place shared between kinds, by biome; the light life | those of the animals there are |
| F2 | On land | bear, raccoon, fox, badger, hedgehog, lynx, moose, horse, donkey, goat, mouse, ibex, marmot, polar bear, arctic fox, reindeer, rat, salamander |
| F3 | Hunting for good: to catch, kill and eat; burrows and dens (`home`); a mother defends her young | the hunters |
| F4 | The air of the place, over the flowers of the land | butterfly, ladybird, firefly, glow-worm |
| F5 | In the air: to fly, perch, glide; shoals | owl, woodpecker, crow, heron, gull, eagle, snowy owl, bat, bee |
| F6 | In water: to swim up and down, to live on both sides of a bank; to come in water or near it | salmon, trout, sardine, jellyfish, cave fish, duck, frog, beaver, otter, sea turtle, seal |
| F7 | Up trunks, walls and ceilings | squirrel, spider |
| F8 | Scripts: V8 of `creatures.md`, with the session of the scripts | |

F1 does a part of V7c, F3 ends V6, F5 and F6 are V9. Milk, wool, eggs and breeding by players (V7b, the rest of V7c, V7d) come after, then populations (V10). Later still, each its
own subject: riding, a beaver's dams.

At each step: the picture of the models is shown to the owner before they are in the game; what it costs is measured by `creature-lab`, the owner asked first; voices are free recordings with
their credit when there are some, computed otherwise.

## What F1 is

**Written 2026-12-28, neither compiled nor tested:**

- `based_on` and `without` in `creatures/`: entries of `gauges`, `calls`, `does` and `takes` go by name, other fields as a whole. Names are of the pack of the file that says them. The same
  `based_on` in `assets/creatures/`, within a pack.
- `grows: (into, after_s)`: an age is a kind. By the world's clock, somebody there or not; several ages one after the other for one that was away. It keeps its row, its number (so its colours),
  whom it trusts and the gauges both have. Clients are told that one is gone and another there.
- `parent`: who it came with, within 48 blocks. Saved (`creature.mother`), as is when it became what it is (`creature.became`).
- `with` in `world/spawns/`: who else comes with each group. One that grows gets one of the group for a parent.
- Models by `tools/creature_models/families.py`: bull, ram, rooster, roe; calf, lamb, piglet, chick, kit, two fawns, boarlet, wolf pup.

- The files of these thirteen (the owner saw their picture on 2026-12-28): each is based on the grown one it is of. The young follow their mother, drink from her
  but for chicks and pups, run for nothing, and grow in 12 to 33 minutes. A chick grows into a hen, a calf into a cow: males come with the land alone, until breeding (the rest of V7c).
- A young one leaves nothing where it dies (`without: ["gives"]`); males leave what the females do.
- The place shared by biome: `creature_groups_per_100_pieces` of `server.ron`, 50 to begin with (60 since F7). The files there are ask for 34 at most: nothing is thinned yet.
- The light life is no kind of its own but two fields any creature may have, and one its `world/spawns/` file has: `senses: (every_s: ..)`, how seldom it looks about it at most;
  `ways: (straight: true)`, it gives up before a wall in place of having a way looked for; `leaves`, it is not saved. No animal there is has them: the first are those of F2.

**The place, shared.** Each file of `world/spawns/` draws by itself, so that 56 kinds would make four times as many animals as 12. The setting says how many groups a hundred pieces of land have at most; where the
files that name a biome ask for more together, each is thinned in proportion. A file that names no biome counts apart. A piece that was visited gets nobody more by it: thinning only takes away.

## What F2 is

**Written 2026-12-29, neither compiled nor tested:** the eighteen, models seen by the owner that day (`tools/creature_models/wilds.py`). By files alone: no line of the engine.

- Two more groups: `small_hunters` (fox, arctic fox, raccoon, badger) go after `small_prey` (mouse, rat, hen, rabbit, songbird, marmot), which fear them; a herd does not. Bears and lynxes are
  `hunters` with the wolf, and a wolf goes round a bear. They go after what they hunt and catch nothing before F3.
- Ways of their own: the arctic fox trails the polar bear; the marmot that stands guard whistles for all; the hedgehog rolls itself up where others flee; the donkey stares before it moves; who leads the
  reindeer goes far; the raccoon turns over what it found; the bear stands up to see. Two clips for it: `rear` and `curl`.
- The light life: mouse and salamander look about them seldom, go straight and are not kept with the world; the rat too, but it finds its way; the hedgehog is kept.
- Where: the most asked of a biome is 47 groups for 100 pieces of land (plains), under the 50 that share it. Rats and salamanders come under something, in the dark.
- Voices computed for eight (`yap`, `yowl`, `neigh`, `snort`, `bray`, `whistle`, `squeak`, `chitter`), those of others played lower or higher for the rest.

- Two females that show (moose, ibex) and fourteen young, by `tools/creature_models/litters.py`, seen by the owner the same day. Each is based on its elder, comes with its group, follows its mother and
  grows in 17 to 40 minutes. The young of hunters are in no group of hunters: nothing runs from them. Mouse, rat, hedgehog and salamander have none.

**Left of F2:** what it all costs, by `creature-lab`, the owner asked first.

## What F3 is

**Written 2026-12-29, neither compiled nor tested:**

- `strikes`: how a kind strikes, 8 ways at most, each with a kind of harm, an amount, a reach, a push, when the blow lands and how long until the next. The step
  `attack(who, by, s, blows)` runs after one, strikes each time it is near enough, and has done once that one is dead, or after so many `blows`. Where both are as the blow lands says whether it
  strikes, and a block between them stops it. All blows of a tick land once all have thought: two may kill each other.
- One dead at last is known to all that were after it: a pack eats together. A kill counts as `by: hunted` in the tables of loot: skins and bones of it may lie there, no meat, which was eaten.
- `struck: (trust, gauges)`: what a blow does to whom it trusts and to what it feels. `cause(gauge)` is also, for 30 seconds, who a heeded call was about and who struck it.
- `home: (on)`: the first place it stood, kept with it (`creature.home_x`, `_y`, `_z`) and handed to the next age; `home_within` asks for it, `go_home` goes there, `hide` puts it out of all senses,
  blows and uses. With no way back, or three failures in a row, it makes another where it is.
- `young`: the nearest that came with it or was born of it, within 24 blocks.
- Players are struck too, by a harm like any other, whose source is `creature`; never in a safe place, nor in a mode that is not sensed, nor with `creatures_strike_players: false` of `server.ron`,
  which stands for the option of a world that turns danger off. They are pushed as by another player's blow.
- An act of a look may be `moving`: a blow is seen over the steps. Clips `bite`, `ram`, `maul`, `stomp` and `hide`, by `tools/creature_models/blows.py`.

In the files: hunters `stalk` at a walk, then `chase` once what they hunt is near enough to be run down; both only when hungry, once in 20 to 30 minutes. The times and the paces were worked out
so that a wolf has nearly every sheep it runs at, a doe about once in two, and no ibex that saw it from afar. Rabbits, marmots, mice, rats, foxes and badgers have a burrow and go to ground there;
wolves, lynxes and bears a den they come back to. Mothers (wolf, lynx, badger, bears, boar, moose, and cow, horse and donkey against hunters) face who comes near their young, then strike;
the young call when they are struck, and she goes after whoever did it. Bull, ram, goat, donkey and boar strike back. Nobody else trusts who struck it as before.

**Left of F3:** the owner's word on whether some hunt players without a cause (none does: they defend themselves and their young); the 5 seconds during which nobody strikes one who just came in or came
back to life (`creatures.md`, not done). What a hunt costs, by `creature-lab`.

## What F5's flight is

**Written 2026-12-30, before F4, neither compiled nor tested** (the owner: birds did not fly):

- Two paces beside `walk` and `run`: `fly` and `fly_fast`, for every step that goes somewhere (`wander`, `go_to`, `to_cover`, `go_home`, `flee`, `approach`, `follow`, `attack`). The body's file says how fast
  (`fly`) and that it can (`can.fly`); a deed that flies with a body that cannot is refused. `ways: (flies: (2, 6))`: how high.
- It takes off, goes up to its height, over what stands in its way, or beside it for a second when something is over it too, and comes down on the place it chose: dry, with room above it. No way is
  searched for. The flight is that of players (`step_player`), so that clients foresee it.
- One that is in the air when what it does is over comes down first, on dry ground; over water it looks about for some, 40 blocks around, and turns to it. What it plays at rest is not seen before.
- The songbird: it flees by air, goes from tree to tree, comes down to peck, joins its leader by air and spends the night in a tree. Nothing holds it in a pen.

| Case | What happens |
|---|---|
| Shut in a room | It flies about, gives up, and does something else |
| A cliff or a wall before it | Up along it, 32 blocks above its height at most |
| The land is not loaded before it | It turns, or gives up |
| No tree, no dry place found | The deed is not begun, another is |
| Its perch is broken under it | It falls, and beats its wings; the next deed flies again |
| Struck in the air | Pushed like any other, it flees |
| Dead in the air | It falls |

## What F5's nine animals are

**Written 2026-12-30, neither compiled nor tested.** The owner saw their drawings before they went in.

What the engine gained, for any pack:

| Where | What |
|---|---|
| `creatures/`, a step | `circle(radius: 14, high: (16, 28), s: (40, 120))`: round and round in the air |
| `creatures/`, `go_to` | `beside: true`: to the dry ground beside a block or a fluid, turned to it once there: a bank, the foot of a trunk |
| `assets/creatures/` | `glides: (for_s: .., beats_s: ..)`: its wings held between two flights of beats, and as it comes down; the movement `glide` |
| `assets/creatures/` | `swarm: (count: (3, 6), within: 1.4)`: one creature drawn as several. The server has one; each client places the others |

| Animal | Where | What it does |
|---|---|---|
| Owl | Forests, taiga | Sleeps by day in a tree; by night it hoots, turns its head right round, and takes mice, rabbits and birds from the air |
| Snowy owl | Snowy taiga | The same by day too, on the ground (`based_on: "owl"`) |
| Woodpecker | Forests, taiga | From trunk to trunk, under the branches; drums at the foot of them |
| Crow | Fields, woods, savanna | In flocks; calls; three of them chase an owl or an eagle; eats seeds from the hand |
| Heron | Low land by the water | Still on one leg on the bank, then a blow of the beak; so does it strike back, once |
| Gull | Sand by the sea | In numbers; glides in rounds; follows who holds bread or chicken, and tells the others |
| Eagle | Mountains | In rounds high up for most of its day; comes down on marmots and rabbits; strikes back, once |
| Bat | Caves; outside at night | Asleep by day, wakes with its neighbours; rounds and short flights after midges. Not kept with the world |
| Bee | Over the grass, by day | One creature drawn as four to seven; stings who strikes it; in the leaves at night and in the rain. Not kept with the world |

- Owls and the eagle are of `small_hunters`: what is small flees them. Woodpeckers and bats are of `small_prey`.
- Three harms: `claw`, `stab`, `sting`. Voices computed by `tools/sounds/creatures.py`; the gull's are the recordings of the shore.
- The most asked of a biome is now 49.8 groups for 100 pieces (forests), under the 50 that share it: the next kind of the forests or the plains needs a higher
  `creature_groups_per_100_pieces`, or rarer neighbours.

| Case | What happens |
|---|---|
| No room to go round, a cave for one | It goes beside what stands there, or gives up: the bat then flutters |
| No water, no trunk near | The deed is not begun, another is |
| It is at the edge of the water already | It turns to it and goes on with what follows |
| The prey flies too, or hides | After 6 to 14 seconds it gives up |
| Bees far from the eye | Beyond 48 blocks one alone is drawn |
| One bee of a swarm is struck where another is drawn | Nothing: the one that the server has is struck, all go with it |

## What F4's small life is

**Written 2026-12-30, neither compiled nor tested.** The owner saw the drawings before they went in. The flowers came the same day, from another branch (`tools/plants/to_pack.py`).

- `assets/critters/<name>.ron`, a new kind of file (ADR 0103, proposed), read by the client alone: where it appears around the player, said as particles say it (`appears`: hour, weather, light, sky, blocks
  over and under), how it `flies`, `crawls`, `rests` or `hangs`, how `shy` it is, how many there are at `most`. A mod adds one with a file and a model, or takes the place of ours (`replaces`; `most: 0` for none).
- Its look is one of `assets/creatures/`: coats, sizes, clips, sounds, particles, as for creatures.
- The server has none of them. An option of the player says how many there are at once (`creatures.critters`, 64; 0 for none).
- A tag of blocks, `flowers`: 33 plants join it. Butterflies appear over them and rest on them; bees gather from them (`gather`).

| Critter | Where and when | What it does |
|---|---|---|
| Butterfly, five coats | Over flowers, by day, no rain | From one to the next, thrown about as it flies; opens and shuts its wings on them |
| Ladybird, four coats | Grass and flowers, by day, no rain | Walks a little, opens its covers, flies on |
| Firefly | Over the grass, on nights without rain | Its light comes and goes; farther off, the specks of the particles `firefly` stay |
| Glow-worm, two coats | Under bare stone, in the dark | Hangs, its threads swaying |

| Case | What happens |
|---|---|
| Its hour is over, it rains, the player goes far | It shrinks away in a second |
| What it rests on is dug away | It flies on; one that only crawls comes down |
| What it hangs from is dug away | It goes |
| Shut in a room, over land that is not loaded | It finds nowhere to go, and goes |
| Something stands in its way | It turns to another place; after 15 seconds too |
| Its look is missing, or its model does not load | It is not drawn, and the log says so |
| Two players side by side | Each sees their own |

## What F6's water animals are

**Written 2026-12-30, neither compiled nor tested.** The owner saw their drawings before they went in.

What the engine gained, for any pack; the simulation and the network did not change:

| Where | What |
|---|---|
| `creatures/`, a step | Two paces more, `swim` and `swim_fast`: straight through the fluid, up and down too, over or beside what stands in the way, never out of it |
| `creatures/`, `ways` | `fluids: lives`: at home in a fluid, where it rests, eats and sleeps; `deep: (0.6, 5)`: how far its feet are under the surface |
| `creatures/`, `go_to` | A block under the fluid with the pace `swim`: down to it. The fluid itself with that pace: up to its surface. Without it, from the ground: into it |
| `creatures/`, gauges | `breathless`, as for players: a creature may have a breath |
| `world/spawns/`, `where` | `in: ["water"]`: it comes in that fluid. Those with the land come beside the others of the biome, and take none of their share |
| `assets/creatures/` | `leans: 45`: its body follows the way it goes up and down. A `swarm` in a fluid is a shoal: all turn with the one that the server has |

| Animal | Where | What it does |
|---|---|---|
| Salmon | Cold and mild seas, taiga | By twos to fives behind the oldest; dashes. Now and then a red one |
| Trout | Fresh water | Alone, still over the bottom, then gone |
| Sardine | Seas that do not freeze | One creature drawn as thirteen to twenty-one |
| Jellyfish | Warm and mild seas | Goes up and down, and stings who is among its threads |
| Cave fish | Water under the ground, in the dark | Blind: it hears and feels who comes |
| Duck | Ponds | Floats, dabbles, walks, flies off and comes down on water; follows and eats bread and seeds |
| Frog | Ponds | Sits, snaps, sings in the evening and in the rain; into the water when one comes |
| Beaver | Water with trees around | Gnaws at the foot of trunks; slaps its tail before it dives, and the others flee |
| Otter | Woods, cold coasts | Hunts fish, plays, floats on its back; eats raw fish from the hand |
| Sea turtle | Warm seas | Grazes seagrass; up on the sand at night; draws its head in when it is struck there |
| Seal | The coldest seas | Basks on ice and sand, barks; hunts fish in the water |

- Two groups: `fish`, that are eaten, and `fishers`, that fish flee. The otter and the seal are of the second, any mod's creature may be of both.
- Fish and jellyfish come and go and are not kept with the world; the others come with the land and are.
- Fish out of the water throw themselves about, back into it if it is within 6 blocks, and die within 4 to 16 seconds.
- Beaver, otter, turtle and seal come up to breathe. None drowns: nothing harms one without a breath, its file may say so.
- Three fish to eat, raw and cooked, their pictures ours. Voices computed by `tools/sounds/creatures.py`; the frogs' are the recordings there were.

| Case | What happens |
|---|---|
| The water is too shallow for it | It does not come there; one that is there stays as low as it can |
| It is shut in a hole of one block | It gives up, and does something else |
| Something stands in its way | Over or under it up to 3 blocks, else along it for half a second; after 3 seconds without coming nearer, it gives up |
| Its water is taken away | It is on the ground: fish as above, the others walk to the next water |
| Ice over it | It has no way up to breathe there; it tries another place at each time |
| The land is not loaded before it | It stops there, as before a wall |
| It is chased up to the bank | Along it: a fish never leaps out |
| The otter's fish is lost | After 6 to 12 seconds it gives up |

**Left of F6:** young ones, for none is drawn; what they cost, by `creature-lab`, the owner asked first.

**Left of F4:** they rest at the height of the box one aims at, in the middle of the cell, not on the very petals: a plant is drawn a little aside.

**Left of F5:** what they cost, by `creature-lab`, the owner asked first. The bat under a roof and the woodpecker on the trunk itself came with F7.

## What F7's climbing is

**Written 2026-12-30, neither compiled nor tested.** The owner saw the drawings of the squirrel and the spider before they went in; not yet the bat's and the woodpecker's
new clips (`target/creature_models/holding_on.png`).

What the engine gained, for any pack:

| Where | What |
|---|---|
| `bodies/` | `can: (cling: true)`: the body holds on to solid blocks, their sides and what is over it. No body does unless its file says so, the player's neither. `cling: (speed: 1.3, sprint: 2)`: blocks per second there, and how many times faster in haste |
| `creatures/`, `go_to` | `clings: side` or `clings: under`, with `up: (1.5, 5)`: to the side of one of its blocks, or under one, so many blocks above the ground. On foot it goes up from the foot; with a pace that flies, straight there |
| `creatures/`, `wander` | The pace `climb`: over what it holds on to, from a wall to the roof and down the next wall |
| `creatures/`, a test | `holds_on` |
| The wire (protocol 78) | One bit of `MoveInput` for holding on; two of `MoveState` say that a body does, and whether it is under what it holds |
| The client | It lies along the side with its nose the way it goes, or upside down under a roof; the look's `climb` plays in any direction |

| Animal | Where | What it does |
|---|---|---|
| Squirrel | Woods and taigas | Eats on the ground; up the nearest trunk when it is afraid, scolds from there and does not come down to who waits; sleeps high; eats seeds and fruit from the hand |
| Spider | In the dark under something | Goes over walls and roofs, waits, comes down on its thread; lifts its front legs and hisses before it bites; hunts what is small |
| Bat | Caves | By day it sleeps head down under a roof; on the ground when there is none within 14 blocks |
| Woodpecker | Woods | Drums on the trunk itself, hops up it, drums again |

| Case | What happens |
|---|---|
| What it holds on to is taken away | It falls; taking hold again ends the fall without harm |
| It wants something on the ground | It comes down the side first; under a roof it lets go, or flies |
| It comes to the end of a side | It stops there and does something else |
| The top of a wall | It goes over the edge, and stands on it |
| A block that lets bodies through | Nothing to hold on to: a plant or a fluid holds nobody |
| Its place is reached by another way, or shut | After 4 seconds no nearer, it gives up |
| The land is not loaded beside it | It stays where it is |
| It is chased up a trunk | Who chases it does not climb after it: no way is looked for over walls |
| The world is saved while it holds on | It still does as it comes back, by what is before it or over it |
| It is struck | It lets go and falls |
| Its wall stands in deep water | It lets go and swims |

**Left of F7:** young ones, for none is drawn; what the spider leaves; a leg of the golden trajectory for holding on, whose value only a run gives; what they cost, by `creature-lab`, the owner asked first.

## What F8's scripts are

**Written 2026-12-30, neither compiled nor tested.** Most of V8 was there already: the module `creatures` of the script API (`creatures.md`, "Scripts"). What was missing to give a
creature work: a deed asked for may be about another creature, or a place, by the step `go_to_place`. Both are in Luau since the script API 0.23.0, with who struck a creature when another creature did (`by_creature`).

`content/examples_creatures` shows a mod's own creature, by files and one script: a **donkey under a load**, `based_on` the game's, so that it grazes, sleeps and strikes back as they do.

- `creature_changes/curious.ron` has the game's own donkeys come and see one that bears a load, call to it and look back at their own backs; `assets/creature_changes/curious.ron` gives that call its sound and that look its clip, taken from the model of the pack's own donkey. And `world/spawns/more_donkeys.ron` takes the place of the game's file: twice as many.
- `body_changes/sure_footed.ron` changes the game's own body of the donkey, and so the foal's: neither slips on ice.
- `pack_saddle` used on a donkey: it bears two baskets from then on. `porter_bell` rung at it, then at two chests of the game: it carries from the first to the second, a stack at a time.
- The files say how it goes and what it plays, the script which chests and when. Nothing of it runs while a deed is under way.

| Case | What happens |
|---|---|
| It dies, or the server stops, half way | Nothing is lost nor there twice: items leave the first chest as they come into the second, at once or not at all |
| Somebody emptied the first chest, or filled the second, meanwhile | It takes what is there and has room, or nothing, and looks for work again |
| A chest is taken away | It waits until one stands there again |
| No player within 48 blocks | It lives as any donkey |
| It is hungry | It grazes before it goes on |
| It is afraid, or struck | It runs, or strikes back; the deed is cut, and asked for again later |
| No way to a chest | The deed fails; it tries again after 5 seconds at most |
| A stack that another mod keeps something on | Left where it is; it goes on with the next thing |
| Another player rings at it | It listens to who saddled it alone |
| A chest where the player may not use blocks | It is not shown: the server asks the script only of what would be allowed |
| The saddle cannot be paid for, or there is no room for the donkey under its load | Nothing changed: a rule of the donkey's file does both (`creature_changes/saddled.ron`) |
| It dies | Its saddle lies there, with what a donkey leaves |

## Cases

| Case | What happens |
|---|---|
| `based_on` goes round, or names nobody | Refused as the pack loads |
| `without` names what is not there | Refused, but in the file that says it alone |
| It grows where its new body has no room | It waits, and tries at each thought |
| It grows in the tick it dies | It dies young |
| The one it follows is no more, or far | It has no parent: its other deeds go on |
| Its grown kind is of a pack that is gone | Refused as the pack loads; one that is saved sleeps, as any |
| One that only passes | Does not grow |
| Two hunters kill one prey in one tick | It dies once; both eat |
| What it runs after hides, leaves the loaded land or is killed by a player | It lost it: the attack failed, it does not eat |
| It strikes as it dies in the same tick | Its blow lands |
| It is struck by one of its own kind or a kind its file does not name | It knows that one all the same, for 30 seconds |
| Its home is walled in, or under water | No way: it makes another where it is |
| One attack ends and another begins at once | Its blows keep their pace |
| It hides as somebody aims at it | The blow, or the use, meets nothing |
| Its young grew up, or went farther than 24 blocks | It is no young of hers now |
| A pack strikes with a harm that no pack has | Refused as the content loads |
| A fence between a young one and its mother | It tries, does something else a few seconds, and tries again |
| The setting of the place is raised later | Land that was visited keeps what it was given |
| A world of before | All are grown, and nobody's young |
