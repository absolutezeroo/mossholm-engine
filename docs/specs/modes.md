# Game modes: survival, creative, and those of packs

Written 2026-12-27 (ADR 0099, research in `reports/Game modes creative and survival.md`). The rules, the change of
mode, the catalogue, the menus and the scripts' module are written, merged and tested; the owner has not said yet how
they look in play.

A mode is a file of a pack, `rules/modes/<name>.ron`; every field and its range is in `docs/pack-reference/`. A file that is
empty is survival. The two shipped modes are `mossholm_survival`'s, and the engine knows neither.

## Cases, each settled

### Which mode

- **A new player** is in the world's mode, chosen in the creation form, and follows it until a mode is chosen for them:
  a command or a script chooses, and what is chosen is saved with the player.
- **A mode whose pack was taken away**: the player is in the world's, with the stacks of that one; the name stays saved,
  and mode and stacks are back with the pack. A pack that renames itself is not followed (its former ids are, for
  blocks and items): its modes and sets of slots count as gone.
- **A world made before modes**: the first mode whose blocks are free if it allows cheats, else the one the game
  proposes.
- **Cheats** only allow commands. A mode may propose them in the creation form (`proposes_cheats`), which the person
  can turn off.

### Building

- **Placing asks for the item in hand** in every mode; a free mode does not take it. An item that holds data or other
  stacks is taken all the same: what it holds would be made twice.
- **Breaking at once** keeps the pause between two edits, on the server too. An item may spare blocks (a sword).
- **What a block gives** follows the mode of who broke it. What a container held always falls.
- **A block broken by water, by a machine or by a creature** has no player: it gives what it gives.

### Living

- `harmed`, `drained` and `sensed` are apart: a mode may let players hunger and spare them harm. `/harm` and nothing
  else goes through a mode that spares.
- **Flight lost in the air** spares that fall, until the ground. Flight comes from the mode or from the capability,
  whichever gives more.
- **Picking up**: what has no room stays on the ground, in every mode.

### The change

- In order: what lies in a grid is given back by the rules of the mode left, the stacks are exchanged, the open screen
  closes, mining and consuming end. All of it is one transaction with the rest of the tick: a server cut in the middle
  has either both sides or neither.
- **Asked twice in a tick**, or for the mode one is in: the last word is saved, no stack moves twice.
- **What a client asked before it saw the change** is refused, not done to the stacks that came: the revision of the
  inventory says which stacks were seen. `Take` in the place of a stack and `DiscardAll` name it too.
- **Life, hunger, statuses and cooldowns** follow the player: changing twice heals nothing.
- **While the world does not save**, no mode changes.
- **Leaks accepted**: what one who builds freely throws, puts in a chest or places is there for all. A pack that minds
  gives a mode `throws: false` and `interacts: false`. `interacts` says nothing of blows: a mode that only watches says
  `strikes: false` too.

### The catalogue

- The client names an item, a count and a slot; the server makes the stack, new, without data, no larger than the item
  allows. Asked in a mode without a catalogue, for an unknown item or a slot out of range: refused and counted.
- Tabs are the client's alone (`assets/catalogue/<name>.ron`): an item in none is under the last tab, so that nothing a
  mod adds is lost. Several packs may fill one tab.
- Discarding a stack that holds others is refused: empty it first.
- **Picking the block aimed at** (middle click) looks in the inventory first, and in the catalogue where there is one.

### Scripts

- `modes.of`, `modes.rule`, `modes.all`, `modes.set`, `modes.on_changed` (API 0.13.0). A mod asks a rule, not a name:
  another pack's mode answers as well.
- `modes.set` is done in its place among the commands of the handler: what is given after it goes to the new inventory.
  It is no cheat, and needs no right: a mod is trusted with its game, as for harm.
- A change a script made is not told to scripts; one by `/mode` is, after what the player did before it.

### Load tests

- **Bots hold what they place**: they take a stack of each block from the catalogue as they come in, so a scenario
  that places names a mode with one (`mode` in `bots.ron`). `play.ron` and `mechanics.ron` are played in creative
  since: what their bots dig gives nothing, and their runs do not compare with those before.
- **Flights and scenes made to be measured** stay in the packs' first mode, with cheats: the right to fly is the
  host's, and neither harm nor hunger reaches one who goes through blocks.

## Left out

- A spectator nobody sees: other clients have to be kept from knowing the player (ADR 0032).
- What a block keeps, copied by the middle click; bars saved apart.
- Breaking or placing only some blocks: a script refuses it (`blocks.on_breaking`).
