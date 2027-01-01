# Creatures that hunt players

Asked by the owner on 2027-01-01. They are creatures as the others (`docs/specs/creatures.md`, ADR 0096 to 0106): a body, gauges, deeds, a look, in files of a pack. Nothing here is a second system; what the engine
lacks is added for every creature, and named by what it does.

## What they are

Real animals, larger and wilder than those one raises, painted as they are: a coat in a few plain areas, muted colours. No undead, no walking dolls, nothing that glows, no moss nor leaves on them (the owner's choice, 2027-01-01:
the first drawings had them). Each one is heard or seen before it harms, and each has its answer.

| Beast | Where, when | What it does | The answer |
|---|---|---|---|
| **Bramblehound**, a striped hound with a crest of thorns | Woods and plains, at night, by two or three | Keeps round its prey, calls the others, one runs in, bites and goes back among them | A fence, a wall behind one's back, raw meat on the ground, light where it would come, the morning |
| **Thornback**, a porcupine as large as a boar | Edge of the woods, at night, alone | Keeps its distance and throws its quills; turns its back when one comes near, and who touches it is pricked | A shield, a wall between, come from the front |
| **Stonehide**, a blind mole in scales | Caves, in the dark, at any hour | Blind: goes to what it hears, strikes with its paws; slower than a walk | Sneak or stand still, a tunnel one block wide, walk away, do not mine beside it |
| **Elder**, the oldest stag | One old wood, far from another | The boss: rams, stamps, calls hounds, rages as it weakens | Learn its three moves; prepare |

## Steps

| Step | Content | State |
|---|---|---|
| **M1** | How dangerous a world is (ADR 0108, `/danger`); the bramblehound | Written 2027-01-01, neither compiled nor tested; its cost not measured yet |
| **M2** | Creatures that throw what flies (ADR 0106), the thornback; what hunts by what it hears, the stonehide | Stonehide written 2027-01-01, neither compiled nor tested; thornback drawn, seen by the owner |
| **M3** | Light that is feared, or harms; doors opened or broken, blocks dug, by rules of packs and where areas let them; statuses by blows | — |
| **M4** | The boss: moves that change with its life, its place, how its life is shown to those who fight it, what it leaves | Drawn, seen by the owner |

**The bramblehound** is files alone (`creatures/`, `bodies/`, `crafting/loot/`, `world/spawns/`, `assets/creatures/`, `assets/sounds/`). One gauge, `eager`, goes up for a player it senses, twice as fast among its own; from 15 it follows at 8 to 12
blocks and tells the others where, from 60 it runs in for one bite and flees to 8 blocks. So the pack takes turns without a word of the engine about turns. From 5 to 19 it runs from whom it hunted, and is gone 56 blocks away. A
player whom creatures do not sense (a mode) moves nothing. It hunts no animal: a herd is not lost to a night spent elsewhere. Its voice is a hyena's, computed (`tools/sounds/creatures.py`).

**The stonehide** is files alone too. It has no `sees`: it knows a player by a step at 14 blocks, a run at 27, a pickaxe at 41, less through walls, and forgets them 4 seconds after the last noise; at a block and a half it
smells them. `stirred` goes up with what it hears: it listens, comes, then strikes with a paw (5, pushed far). Arrows do little to its scales. With less than 8 of its 30 of life it goes some way off and digs itself in for half a
minute. It leaves raw iron, copper and coal, which it gnawed. Under -12, in the dark, one at a time.

Rules held all along: nothing dangerous comes with the land nor by day in the open in the first worlds; a calm world has none; what comes, comes out of sight and never beside a player; those that come over time leave, so that
none is kept; one blow never kills a player with all their life; each has its cost measured by `cargo xtask creature-lab` before it is in the game.

## What mods can do (`docs/MODDING_SURFACE.md`)

- **`.ron`**: yes. Every number of a beast is in its file, as an animal's; a danger is a file (`rules/dangers/`); what a light, a door or a phase does will be fields, not code.
- **Other packs**: yes. Another beast `based_on` one of these, a change of one (`creature_changes/`), a spawn that replaces another, more dangers.
- **Luau**: yes for what every creature has (`creatures`, asked before a blow on one, told of deeds). Later: reading the danger (`MS-31`).
- **The rest**: looks, sounds and words from the pack; `creatures_strike_players`; one without its pack is nowhere, since those that pass are not kept. An example in `content/examples_creatures` comes with M2.

## What may go wrong, each a test

- The danger changes while they hunt: those there go at once, a blow already begun takes nothing.
- The pack of the danger is taken out: the world opens, as one where nobody chose.
- The world cannot be saved: the danger does not change.
- A hunter cannot reach its prey (a tower, a pit): it rests ten seconds before it looks for a way again, and hunts on from below.
- A player leaves, dies or changes of mode in the middle of a blow.
- A door is opened in an area that is another player's: no.
