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
| F4 | The air of the place, and flowers, of which the game has none | butterfly, ladybird, firefly, glow-worm |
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
- `with` in `spawns/`: who else comes with each group. One that grows gets one of the group for a parent.
- Models by `tools/creature_models/families.py`: bull, ram, rooster, roe; calf, lamb, piglet, chick, kit, two fawns, boarlet, wolf pup.

- The files of these thirteen (the owner saw their picture on 2026-12-28): each is based on the grown one it is of. The young follow their mother, drink from her
  but for chicks and pups, run for nothing, and grow in 12 to 33 minutes. A chick grows into a hen, a calf into a cow: males come with the land alone, until breeding (the rest of V7c).
- A young one leaves nothing where it dies (`without: ["gives"]`); males leave what the females do.
- The place shared by biome: `creature_groups_per_100_pieces` of `server.ron`, 50 to begin with. The files there are ask for 34 at most: nothing is thinned yet.
- The light life is no kind of its own but two fields any creature may have, and one its `spawns/` file has: `senses: (every_s: ..)`, how seldom it looks about it at most;
  `ways: (straight: true)`, it gives up before a wall in place of having a way looked for; `leaves`, it is not saved. No animal there is has them: the first are those of F2.

**The place, shared.** Each file of `spawns/` draws by itself, so that 56 kinds would make four times as many animals as 12. The setting says how many groups a hundred pieces of land have at most; where the
files that name a biome ask for more together, each is thinned in proportion. A file that names no biome counts apart. A piece that was visited gets nobody more by it: thinning only takes away.

## What F2 is

**Drawn 2026-12-29:** the models of the 18, by `tools/creature_models/wilds.py`, on the review sheets alone until the owner has seen them (`target/creature_models/wilds.png` and
`wilds_coats.png`).

**Left of F2:** their files (bodies, minds, looks, voices, places), then the females and the young that show: a moose without antlers, a cub, a foal, a kid.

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
| A fence between a young one and its mother | It tries, does something else a few seconds, and tries again |
| The setting of the place is raised later | Land that was visited keeps what it was given |
| A world of before | All are grown, and nobody's young |
