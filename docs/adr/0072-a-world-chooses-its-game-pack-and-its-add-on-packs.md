---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-25)
date: 2026-12-25
decision-makers: project owner
consulted: second audit of 2026-12 (findings MODULARITE-01, COMPOSANTS-01 and 01b)
---

# ADR-0072: A world chooses its game pack and its add-on packs, in its `world.ron`

## Context and problem statement

A world loads its game pack and what that game depends on (ADR 0039). A pack made by somebody
else depends on the game, not the other way round: it was therefore never loaded, unless its
author edited the game's own `pack.ron`. And two game packs in the content folder kept the game
from starting, though ADR 0039 left "a choice when several game packs are present" for later.
Which packs does a world play with, who says so, and where is it kept?

## Decision drivers

- A pack dropped in the folder can be played without editing another pack.
- An existing world never changes because a file was added to a folder.
- What a world plays with is readable and can be changed by a person, on a server without a menu.
- No new mechanism where one exists: load order (ADR 0011), missing content (ADR 0037), layered
  configuration (ADR 0020).
- Packs are chosen and run on the server's side: a client receives data, never code.

## Considered options

1. Every pack of the content folder whose game is the world's is loaded, in every world.
2. **An explicit list per world, in `world.ron`.**
3. An explicit list per world, in its database (the `world_packs` table ADR 0009 and 0011 planned).

## Decision

Chosen option: **an explicit list per world, in `world.ron`**.

**What a world says.** `game_pack`, as before, and `packs`: the ids of its **add-on packs**, those
added by choice. The packs they depend on are loaded with them and are not listed. A `world.ron`
without the line has no add-on: worlds made before play exactly as they did, and the format's
version does not change.

**What can be an add-on.** A pack that is not a game, and that needs no game but the world's (its
own dependencies). Anything else is refused by name. The engine and what the game depends on are
already loaded: naming them changes nothing.

**Order and conflicts.** ADR 0011's: dependencies first, ties by id. The order of the list means
nothing. Two packs cannot define the same block (namespaces are enforced); two worldgen fragments
that touch the same thing are refused naming both, as before. The content hash is that of the
registry loaded, so it covers the add-ons without a new rule.

**Choosing, for a new world.**
- Dedicated server: `packs: ["some_pack"]` in `server.ron`, beside `game_pack`. Like the seed, it
  is a request: unset, the world's own list is followed; set and different from an existing
  world's, the start is refused with both lists. `[]` asks for none.
- Single player: the New world form asks which game when several are installed, and shows one switch
  per pack that can be added to it. With nothing to choose it shows nothing more than before.

**Changing it later.** `packs` is the one line of `world.ron` a person may edit, the world closed.
- A pack added brings its blocks. It brings no land: a world keeps the generator settings and the
  fragments it was made with.
- A pack removed from the line, or whose folder is gone, leaves blocks without a definition: ADR
  0037's missing content, with its list, its consent and its backup. A **new** world asked with a
  pack that is not installed is refused instead, before anything is written, and so is one whose
  packs' land does not merge or cannot be generated: no folder is made for it.
- A pack **renamed** is the same pack: an id that is not installed is looked for in the installed
  packs' `former_ids`, for the game pack as for the add-ons. An installed id always wins. When
  several packs had the id, the worlds that name it are refused, naming those packs. `world.ron` is
  not rewritten; a new world records today's ids.
- A pack that changed is what an update of content already is: names kept by aliases, the rest is
  missing content.

There is no screen to change the packs of an existing world.

**Several games installed.** The `game` program lists each world with the packs it was made with
and loads them when the world needs them, once per run. Two exceptions, so that a pack put back is
found: packs of which one is not installed are read each time, and the removal of missing blocks
is judged by the packs read when the player agrees to it. A world whose packs do not load is listed
as unreadable, with the reason; the others play. The client reads the looks of every pack of its
folder, as before, and draws players as the world's game says: the installed game a block of the
server's registry belongs to (ADR 0039 amendment, point 4).

> Summary: in the context of packs made by others, facing worlds that load only their game's own
> dependencies, we choose an explicit list in each world's `world.ron` to let a person add a pack
> without touching another one and without surprising an existing world, accepting that a pack
> dropped in the folder does nothing until a world names it.

### Consequences

- Positive: a third party's pack is playable by ticking it, or by one line; two games can sit side
  by side; a server's operator sees and edits what a world plays with in a text file.
- Negative: a pack dropped in the folder does nothing until chosen. The start names the packs it
  leaves out, and the packs no world could choose.
- Negative: a world whose generation fragments name blocks of a pack that is gone cannot open until
  that pack is back (`Mismatch::WorldFragments`, an existing rule): its land cannot be made without
  them.
- Limit: a wrong look file, even in a pack no world chose, still stops the client, naming the file:
  it reads the looks of the whole folder at its start. The cap of 256 texture layers covers the
  whole folder too.
- Limit: the server sends no looks yet: a client joining a server needs the look files of its packs
  in its own folder, else their blocks are drawn with the missing texture.
- Limit: a pack put back while the game runs gives its blocks at once, but its looks, read at the
  start of the client, only at the next one.
- Limit: a dependency (`depends`) names a pack by its id of today: `former_ids` is not looked at.
- Limit: a game that defines no block of its own cannot be recognised by a client, which then
  draws players as the last game it knew.
- What changes for the code: `packs` is the exception to "`world.ron` never changes" (a person may
  edit it, the program never does). The `world_packs` table of ADR 0009 and ADR 0011 is dropped.

### Confirmation

Tests: the choice (`game_content`, `blocks::packs`), the start-up and the reopening
(`game_server`, `startup`, `world::folder`, `world::store`), the setting (`config`), the form
(`game_client`, `menu::create`), players drawn as the world's game says (`character`), and a world
of each game listed and opened from one folder (`game`, `integrated::tests::solo`). To be called
into question if people edit `world.ron` often: that would call for a screen.

## Pros and cons of the options

### 1. Every fitting pack of the folder
- Pro: nothing to choose; dropping a folder is enough.
- Con: dropping a folder changes every world, those already played included; removing it asks for
  consent in all of them. Two worlds cannot differ.

### 2. A list in `world.ron`
- Pro: read before the content is loaded, without opening the database; shown and edited as text;
  each world its own.
- Con: one more thing to choose; a file written once gains a line a person may change.

### 3. A list in the database
- Pro: changes with a transaction; could hold the versions last played with.
- Con: the content has to be loaded before the database is opened (its block table is resolved
  against it), so the list would be needed before it can be read; no text to edit.

## Open points and references

- Sending the looks of a server's packs to its clients, and a screen to change a world's packs.
- Optional dependencies (`?id`) and overrides of ADR 0011 are not built.
- `docs/adr/0009-data-driven-content.md`, `0011-packs-and-manifest.md`,
  `0037-missing-content-removed-after-a-verified-backup.md`,
  `0039-engine-pack-mossholm-and-game-pack-mossholm-survival.md`.

## Amendment (2026-12-26, pending the owner's approval): the server names its packs, and players are drawn with those alone

**Why.** What packs bring to the look of players (`assets/animations/`, ADR 0074) was read from every
pack installed. A pack changed the players of worlds that do not play with it, and two add-ons that
fill the same slot, each fine in its own world, kept the client from starting.

**Options.** (1) *The server names its packs when it announces its content (chosen)*: a list of ids,
protocol v31. (2) *The client guesses them from the namespaces of the blocks and items it receives*:
no change on the wire, but a pack that brings looks alone has neither. (3) *A setting of the player*:
two lists to keep the same by hand.

**Decision.** `Announce` carries the ids of the packs loaded. At its start the client reads the
character of each game installed, with the packs that game is built on. When it enters a world, it takes
that game's character, and reads it again on a task with the world's packs that are installed here.
Packs that cannot go together leave the character as its game draws it, and the log names the files.
The ids are a claim of the server: they only pick among folders this client already has.

**Consequences.** Two limits above are lifted: a game without a block of its own is recognised, and an
add-on's animations that do not hold stop the client no more. Those of block looks and of missing looks
stay. A player sees the game's own animations for the few frames the reading takes. An installed pack
shows nothing until a world plays with it. What items look like in the hand is still read from every
pack: a file there is about an item of its own pack, so two never meet.

**Confirmation.** `only_the_worlds_packs_change_its_players` (`character`), and the bounds of the list
(`game_protocol`, `pre_game`; `game_server`, `session::pre_game`).
