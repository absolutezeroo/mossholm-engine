# Sounds: what makes one, how it reaches the ear, how a pack makes them

Decision: ADR 0084 (Proposed). The owner's references are two mods for another game: Sound Physics Remastered (echo, walls, openings) and AmbientSounds (the ambience of a place). Their ideas are taken from what their public sources do; no code and no recording of theirs is.

In game, F3+R reads every file below again; a wrong one keeps the last good set and is told in the log. The panel "Sounds" of F3 (F3+F6) shows each
sound that is heard, its recording, how far it carries and what its file, the distance, the walls and the player's
settings make of it; those that were to start and are not heard, with why; and how many the server told of that the
client had started by itself, which is a rule to take away.

## The files of a pack

| File | What it says |
|---|---|
| `assets/audio/<name>.ogg` | A recording (Ogg Vorbis), mono for what has a place, stereo for what is all around |
| `assets/sounds/<name>.ron` | A sound: its recordings, volume, pitch, how far it is heard, its category |
| `assets/sound_sets/<name>.ron` | What a kind of block sounds like, how much it muffles and how much it gives back |
| `assets/ambiences/<name>.ron` | A sound of a place: where, when, how often |
| `assets/blocks/<name>.ron`, `sounds` | The set a block has, and what it says of its own over it |
| `assets/animations/`, `player/emotes/`, `player/characters/`, `sounds` | The sounds that go with a movement, an emote, a worn part |
| `assets/skies/<name>.ron`, `strikes.sound` | The sound of a strike, heard once its way is done |
| `assets/ui/theme.ron`, `sounds` | What the menus sound like |
| `blocks/<name>.ron`, `responds`, `sounds` | A sound a block's rule starts, told by the server |

`replaces` in a sound, a set or an ambience takes the place of one of a pack this one depends on.
`cargo xtask content-report` tells one that leaves out what the other did for who listens: its `warns`, its words.

### A sound

```ron
(
    files: ["step_grass_1", "step_grass_2", "step_grass_3"], // never the same twice in a row
    volume: (0.5, 0.7),
    pitch: (0.9, 1.1),
    heard_from: 16,
    category: players,
    says: "mymod.heard.steps", // the key of a text, for who reads the sounds
    // warns: true,          // who does not hear it comes to harm: room is kept for it
)
```

### A set

```ron
(
    broken: ["stone_breaks"], placed: ["stone_placed"], struck: ["stone_struck"],
    stepped: ["stone_step"], landed: ["stone_lands"],
    muffles: 1.0, echoes: 0.9,
)
```

### A block

```ron
sounds: (
    set: "wood",
    // Said of its own, in place of the set's.
    changed: [
        (when: {"open": true}, sound: "door_opens"),
        (when: {"open": false}, sound: "door_closes"),
    ],
    given_off: [(sound: "lava_pops", per_s: 0.02)],
    goes_on: [(sound: "torch_burns", when: {"lit": true})],
),
```

### An ambience

```ron
(
    sound: "birds_day",
    hours: (5.5, 19), biomes: ["core:forest"], weathers: ["mymod:clear"],
    open: (least: 0.3, fade: 0.2),
    under: (most: 4, fade: 4), // blocks up to the top of what covers the player: 0 in the open
    near: [(of: ["mymod:leaves"], least: 8, whole: 60)],
    every_s: (6, 25), around: (8, 24), // now and then, from somewhere; without them it goes on
    fade_s: 4,
)
```

## Everything that makes a sound

What a client sees happen, it sounds by itself; the server sends nothing for it.

**Blocks**
- broken, placed, struck again and again while being mined;
- walked on, louder when sprinting, faint when sneaking; jumped from; landed on, harder from higher;
- a state that changes: a door, a gate, a lever, a button, a plate, a lamp, a piston; never a fluid that flows;
- a structure that comes down: it cracks as it leaves and crashes as it lands; blocks that fall, as they land; blocks that are pushed;
- by themselves, now and then (`given_off`): a bubble of lava, a leaf, a crystal, with the same `needs` as particles (what seeps under a fluid);
- as long as they are there (`goes_on`): a fluid that runs, a flame, a belt, a fan. One voice for all the blocks of a kind around, from the nearest of them, louder the more there are: a lake is not a thousand voices.
- A block that says nothing has the engine pack's own set: a mod's block is never mute.

**Players**, one's own and the others'
- steps by what is under the feet, or by the thin thing on it; the steps of a fluid shallow enough to walk in;
- into a fluid and out of it, swimming, the head going under and coming out;
- climbing; landing; the sounds of movements, emotes and worn parts;
- one's own come from the feet, a little under the ear, never from inside the head.

**The place** (ambiences)
- day birds, night insects, owls, frogs, the wind that rises with the height, leaves near leaves, waves near the sea, running water near a river, gulls on a beach;
- caves: a drone, drips, a rumble in the deep, more in a large one; nothing of the outside there but what comes through the mouth;
- under a fluid: a low sound all around, bubbles;
- by biome, hour, weather, light, height, depth under the land or a roof (`under`), room left around, blocks and fluids around;
- no ambience starts or stops at once: each fades.

**The weather**
- rain: on the open ground, and on a roof overhead, muffled, when under one; snow makes everything a little quieter; no rain in a dry biome;
- wind stronger in a storm;
- a strike's thunder, after as many seconds as sound takes, lower and longer from far.

**The interface**
- a button, a switch, a slider, a tab, the bar's slot, opening and closing a screen, a refusal.
- One sound for all that happens in a frame, the one that says the most: a cycler's arrow is pressed and its choice changes, only the second is heard. A slider that moves, every 60 ms at most. Nothing for what the pointer passes over nor for the keyboard's focus.
- **A trade in a pack's screen** (UI-15): the press sounds as any, and says nothing of what comes of it. Once the exchange is made, the script that sells plays what it likes (`sounds.play`; `content/examples/scripts/market.luau`). A choice the server refuses, or a price that changed under the press, has the sound of a refusal, once an answer, and the screen says why.
- Every pack changes these for all the interface, or makes them silent with `""` (`theme.ron`, `sounds`). A sound of one style or one button is not written: no pack asks for one. It would be a property of the style, over the theme's, with `""` for silence as there.

**The server** (a rule of a block, `/sound`)
- a name and a place, bounded as particles are.

## How a sound reaches the ear

- **The room** (`acoustics/room.rs`): the air around the ear is filled on a background thread, from cell to cell, until it meets walls or the open sky. It gives how open the place is, how much room there is, what is around it, and the way from each cell back to the ear.
- **Walls** (`acoustics/walls.rs`): a line from the sound to the ear, and eight beside it when that one meets something. Each block takes away the high tones as its set says; the clearest line counts, so a pole does not mute.
- **Openings**: a sound behind a wall that the air reaches comes from the last corner in sight, from as far as the way is long: from the door, not through the wall.
- **Echo** (`acoustics/echo.rs`): lines leave the sound in every direction and bounce, each time losing what the block takes. How long they go and how many come near the ear say how much goes to a short, a middle and a long echo.
- **Air**: far sounds lose their high tones; past 16 blocks a sound comes late, at 340 m a second.
- **Under a fluid**: everything is muffled when the ear is in it, or the sound. A sound beside the air is not in it: what runs, falls or is waded through is heard clearly.

## Bounds

A hostile pack or server may ask for anything: the client keeps to these.

- 48 sounds at once at most (a setting), the faintest given up first; the same sound twice in 40 ms is one.
- A tenth of them (`kept_for_warnings`, a setting) is kept for the sounds that say `warns: true`: a hall of machines does not
  cover the crack of what is about to fall. Past it, one that warns takes the place of the faintest that does not; it
  gives way only to a louder one that warns. That panel counts the warnings lost for want of room: none is what to aim for,
  before `most` is raised. Few sounds should warn: when all do, none does.
- 256 of what the server asks for in a frame, each only as far as it is heard. The server itself tells a player the 16 nearest of a tick, at most 5 chunks away.
- A recording: 1 MiB, 120 seconds, 8 to 48 kHz, one or two channels. Its file is judged before the decoder sees it (`recordings/judge.rs`): one stream of whole pages, headers that ask for no more than a real recording does. Four are read at once at most. Up to 10 seconds it is decoded once and kept, 64 MiB of them; past that, as it is heard. One its decoder fails on is silent from there on.
- At most 2 echoes worked out in a frame; the next sounds take that of the nearest place already known.
- No sound card, one that goes away, or a file that does not decode: the game goes on without.
- A game that runs without a window for a tool is mute.

## Options

An Audio page: everything, blocks, players, places, weather, interface, music; the quality of the echo (off, reduced, full); mute when the window is not in front.

## Subtitles

For who does not hear them, or plays without the sound. Off unless asked for (Options, Audio).

- **What is written**: the text a sound `says`, as it starts, an arrow toward where it is heard from (the opening it
  comes through, not the wall), and how many times in a row. One that goes on is written as it begins. One that says
  nothing is not written: the menus' never are.
- **Shut off or not**: a sound that the player shut off is written all the same if it would have been heard, walls and
  distance counted. One too faint to be noticed is not.
- **Same words, one line**: a hundred steps are one line that stays. Give the same key to sounds that are the same
  event to a reader, whatever they are made of: steps on grass and on stone.
- **What the player chooses**: each category, its own steps and strikes (left out at first: it knows what it does), how
  long a line stays (3 seconds) and how many there are (8, the oldest goes).
- **The look** is a pack's, `assets/ui/menus/subtitles.ron`: a list whose items have `words`, `way` (the arrow) and
  `times`.

## Left for later

- Sounds by item held, by damage and by creature: with those mechanics.
- Music: a pack may already have some, as an ambience of the category `music`; none ships.
- The voice of players.
