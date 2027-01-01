# Creatures that hunt players

Asked by the owner on 2027-01-01. They are creatures as the others (`docs/specs/creatures.md`, ADR 0096 to 0106): a body, gauges, deeds, a look, in files of a pack. Nothing here is a second system; what the engine
lacks is added for every creature, and named by what it does.

## What they are

Real animals, larger and wilder than those one raises, painted as they are: a coat in a few plain areas, muted colours. No undead, no walking dolls, nothing that glows, no moss nor leaves on them (the owner's choice, 2027-01-01:
the first drawings had them). Each one is heard or seen before it harms, and each has its answer.

| Beast | Where, when | What it does | The answer |
|---|---|---|---|
| **Bramblehound**, a striped hound with a crest of thorns | Woods and plains, at night, by two or three | Keeps round its prey, calls the others, one runs in, bites and goes back among them | A fence, a wall behind one's back, raw meat on the ground, light where it would come, the morning |
| **Thornback**, a porcupine as large as a boar | Edge of the woods, at night, alone | Keeps its distance, rattles, throws its quills by threes; backs off when one comes near, bites when it cannot; who strikes it from near is pricked | A wall or a tree between, a step aside as it jerks, come to it fast |
| **Stonehide**, a blind mole in scales | Caves, in the dark, at any hour | Blind: goes to what it hears, strikes with its paws; slower than a walk | Sneak or stand still, a tunnel one block wide, walk away, do not mine beside it |
| **Elder**, the oldest stag | One old wood, far from another | The boss: rams, tramples, has young stags come, rages and breaks wood as it weakens | Walls of stone, trees it does not pass between, a bow from high up, a step aside as its head goes down |

## Steps

| Step | Content | State |
|---|---|---|
| **M1** | How dangerous a world is (ADR 0108, `/danger`); the bramblehound | Written 2027-01-01, neither compiled nor tested; its cost not measured yet |
| **M2** | Creatures that throw what flies (ADR 0106), the thornback; what hunts by what it hears, the stonehide | Written 2027-01-01, neither compiled nor tested; the costs not measured yet |
| **M3** | Light that is feared, or harms; who strikes a thornback from near is pricked; statuses by blows, and by what is so | Written 2027-01-01, neither compiled nor tested |
| **M3b** | Doors opened or broken, blocks dug (`breaks`, `opens`), where areas let them | Written 2027-01-01, neither compiled nor tested |
| **M4** | The elder, the boss: moves that change with its life, others that it has come (`brings`), its place, how its life is shown to those who fight it, what it leaves | Written 2027-01-01, neither compiled nor tested; its cost not measured yet |

**The bramblehound** is files alone (`creatures/`, `bodies/`, `crafting/loot/`, `world/spawns/`, `assets/creatures/`, `assets/sounds/`). One gauge, `eager`, goes up for a player it senses, twice as fast among its own; from 15 it follows at 8 to 12
blocks and tells the others where, from 60 it runs in for one bite and flees to 8 blocks. So the pack takes turns without a word of the engine about turns. It does not run to who stands in a light of 10 or more, five blocks from a torch: it goes round, and waits. From 5 to 19 it runs from whom it hunted, and is gone 56 blocks away. A
player whom creatures do not sense (a mode) moves nothing. It hunts no animal: a herd is not lost to a night spent elsewhere. Its voice is a hyena's, computed (`tools/sounds/creatures.py`).

**The stonehide** is files alone too. It has no `sees`: it knows a player by a step at 14 blocks, a run at 27, a pickaxe at 41, less through walls, and forgets them 4 seconds after the last noise; at a block and a half it
smells them. `stirred` goes up with what it hears: it listens, comes, then strikes with a paw (5, pushed far). Arrows do little to its scales. With less than 8 of its 30 of life it goes some way off and digs itself in for half a
minute. It leaves raw iron, copper and coal, which it gnawed. Under -12, in the dark, one at a time.

**The thornback** is files, and one thing of the engine: a strike of any creature may `throws` a projectile of `projectiles/` in place of a blow. It goes on until it is near enough and has who it is after in sight, then throws from its eyes
at the body of that one, high enough for the weight and the drag of what flies; who runs across is missed. What it throws harms players as blows of creatures do (the danger of the world, `creatures_strike_players`, safe
places), strikes another creature that stands between, never who threw it, and leaves no stack. All creatures together have half of `projectiles_moved_per_tick`. `cross` goes up for a player within 26 blocks: from 30 it
rattles, from 50 it throws, three quills at 7 degrees, each 2.5 of 20. Nearer than 5 blocks it backs off to 11. A blow from less than 1.6 blocks costs its striker 1. It leaves quills, which make arrows with a feather.

**Light and statuses** are words of any creature's file: `knows(who: .., lit: (0, 9))` asks for the light where that one is, `lit` for its own; `statuses` are what it has for as long as a test holds (burning in the light of the day,
stronger by night, raging with little left). A blow gives a status by its kind of harm (`gives` of `rules/harms/`), as it always did.

**Blocks** are two steps of a deed: `breaks(blocks: .., most: ..)` takes away what stands against it, a door whole, and `opens(blocks: ..)` uses what is in its way as a hand would. It goes there first (`go_to` with `beside`), and plays
what it does by an `act` before. The edits do it a frame later and answer (`edit/frame/creatures.rs`): never in a protected area nor around the spawn point that is safe, never what holds stacks, and nothing at all with `creatures_change_blocks`
off. No beast of the night breaks a house: in the game, only the elder does, once it rages.

**The elder** is the oldest stag of the deep woods, 120 of life, one alone in a region of a kilometre a side, and not in every one. It is of the land as the bears are, and no beast of the night: it grazes, and strikes who comes within about ten blocks
or strikes it. `wrath` is its one gauge for it, and what it has left says how it fights: it charges from afar (7) and tramples near (5); under two thirds it bellows and two or three young stags come, twice in a fight, then once a quarter of an hour at most (`young_stag`, a stag that stands by it, from
nowhere else); under a third it has the status `old_rage` (faster, a third harder) and breaks fences and planks, four at a time. Left alone half a minute it heals in two. It leaves two antlers, which make the best bow, and much leather and venison.
Killed, another comes to its region from one beside after six hours of the world's clock.

**Others come** by a step of any deed: `brings(creature: .., count: .., most: .., away: ..)`. They come on a place where their body has room, out of sight of the players where there is one (`creatures/brings.rs`), only pass (`leaves`), and live by their own
file: nothing binds them to who called them but what that file says. Eight callers a tick, and no more than `most` around one.

**What it has left is shown** by the first script of the game pack, `scripts/elder.luau`, with a display (`screens/elder.ron`, `assets/ui/hud/elder.ron`): from the first blow, to those within 48 blocks, until thirty seconds without one. No message of the protocol
is for it, and a mod gives its own boss a bar with a copy of these three files. Where scripts do not run, the beast is the same without it.

Rules held all along: nothing that hunts players comes with the land nor by day in the open in the first worlds (the elder stays in its wood, and strikes who comes to it); a calm world has none; what comes, comes out of sight and never beside a player; those that come over time leave, so that
none is kept; one blow never kills a player with all their life; each has its cost measured by `cargo xtask creature-lab` before it is in the game.

## What mods can do (`docs/MODDING_SURFACE.md`)

- **`.ron`**: yes. Every number of a beast is in its file, as an animal's; a danger is a file (`rules/dangers/`); what a light, a door or a phase does will be fields, not code.
- **Other packs**: yes. Another beast `based_on` one of these, a change of one (`creature_changes/`), a spawn that replaces another, more dangers.
- **Luau**: yes for what every creature has (`creatures`, asked before a blow on one, told of deeds). Later: reading the danger (`MS-31`).
- **The rest**: looks, sounds and words from the pack; `creatures_strike_players`; one without its pack is nowhere, since those that pass are not kept. `content/examples_creatures/creature_changes/clods.ron` is a strike that throws, given to a creature of another pack.

## What may go wrong, each a test

- The danger changes while they hunt: those there go at once, a blow already begun takes nothing, nor what they threw before.
- The pack of the danger is taken out: the world opens, as one where nobody chose.
- The world cannot be saved: the danger does not change.
- A hunter cannot reach its prey (a tower, a pit): it rests ten seconds before it looks for a way again, and hunts on from below.
- A player leaves, dies or changes of mode in the middle of a blow.
- What is thrown meets who threw it, another of its kind, a wall, or a player whom this world spares.
- Hundreds throw at once: players can still shoot.
- Who threw is dead, or gone with its chunk, before it lands.
- A door is opened, or half of one broken, in an area that is another player's: no.
- One calls others again and again, or a thousand call at once: no more than `most` around it, eight a tick, never past `creatures_most`.
- Who called them dies before they come, or its world is full, or its land is not there: nobody comes.
- The elder is fought by two players, one leaves, or nobody is near any more: the bar is hidden from who is far, and its looks stop.
- What is broken holds stacks, or is gone when the answer comes: nothing, and the deed fails.
