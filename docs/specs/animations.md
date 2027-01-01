# Animations: plan

Players move in layers that packs can fill. Decision: ADR 0074. Reasons, sources and figures: `reports/Layered data driven player animation.md`. This file is the plan; update it when a step finishes.

## Decided

The owner's, on 2026-12-25 (the report's advice followed): our own evaluator, hips that turn without slowing the player, the joints judged on a picture first (then limbs that bend in one piece rather than cubes), emotes from the server's packs only, conflicts refused, one's own character first. Taken with the report's advice: a look sent ten times a second, first-person hands as a step of their own.

## Steps

Each step is one change with its own gate. "Own" is the local player seen in third person.

| Step | Content | What the owner sees | Gate | Status |
|---|---|---|---|---|
| 1 | ADR 0074, this plan, the time Bevy's evaluation takes | A table of times | Recorded below | Done 2026-12-25 |
| 2 | Our evaluator plays today's eight clips | Nothing changes | Each clip's pose equals Bevy's; timed on the same scene | Written and tested 2026-12-25; to be seen in the game |
| 3 | Layers, fades, masks, in code; the `break` swing on the own player. `idle` already breathes | It mines while walking | The last contact falls on the break's tick; a layer cut in the middle leaves no trace | Written and tested 2026-12-25; to be seen in the game |
| 4 | Head, chest and hips on the own player; legs backward and sideways | It looks around, and walks back without turning round | Straight up and down, at 180°, with a fast camera; no flicker near 90° | Written and tested 2026-12-25; to be seen in the game |
| 5 | Walk and sprint rebuilt, a sneak, the phase by distance | Feet hold the ground | The foot test on every gait and shipped body | Written and tested 2026-12-25; to be seen in the game |
| 6 | Limbs that bend in one piece (ADR 0043, amendment of 2026-12-25) | No notch at the elbows and knees | The owner's look at a review sheet | Chosen on a drawing, written and tested 2026-12-25; its cost on a graphics card not measured |
| 7 | Lean, landing by the fall's speed; lying, climbing, flying | Weight; a swimmer lies down | Stairs stay calm; a teleport leaves no lean | Written and tested 2026-12-25; to be seen in the game |
| 8 | Other players drawn between the states received | They move smoothly | | Done by the second audit (`net/players/smoothing.rs`) |
| 9 | One protocol version: pitch, the look, the action, "stopped mining" | Others look, turn and mine | Goldens for the owner's review; `server-authority-review`; a client that never says stop | Written and tested 2026-12-25 (protocol 23); to be seen in the game with two players |
| 10 | The pack format: slots, item classes, limits, conflicts, report, template, reload | A clip changed without starting the game again | One refusal test per rule; a second pack that changes one tool | Written and tested 2026-12-25; to be seen in the game. |
| 11 | Held items and holds; place and use | A tool in the hand, for oneself and the others | `reviewer`; item pictures we may share | Written and tested 2026-12-25 (protocol 25); to be seen in the game with two players. Eating waits for food; the server does not check what a hand claims to hold until step I4 of the inventory |
| 12 | Springs: hair, cape, hanging items | They swing and settle | The same at 20 and 240 frames per second | Put aside: nothing hangs on a player yet |
| 13 | Emotes: rule and look, an intent, a wheel | A wave others see | Unknown, forbidden and too frequent ones refused; a late arrival joins in step | Written 2026-12-25 (protocol 27); to be seen in the game with two players. No capability is asked yet |
| 14 | One's own body in first person (the owner, 2026-12-25: legs and feet, not a floating hand), comfort settings | Looking down: chest, legs, feet, hands. The arm that carries, mines or places comes into view | Every slider at 0 stops the view and what is carried | Written 2026-12-25, neither built nor tested; to be seen in the game |
| 14b | A humanoid's skeleton and motions of real people (the owner, 2026-12-26: "a rig for real animations, Mixamo style", chosen on a drawing) | It walks, runs, jumps, swims, mines and dances like a person; the back, the wrists and the ankles bend | The foot test on every gait; a converter for any pack | Written 2026-12-26, neither built nor tested; to be seen in the game |
| 15 | Attacks, after a combat ADR | Combos | The contact on the server's tick | |
| 16 | If still wanted: feet on uneven ground | Polish | The owner's choice | |

Steps 2 to 7 change neither the protocol nor the saves.

## Animations of your own

A pack gives clips to a player character, its own or that of a pack it depends on. It writes no code, and changes neither the server nor what a player can do: only what is seen.

It is seen in the worlds that play with your pack (`packs` in their `world.ron`, or the New world form), by the players who have it installed.

1. **Draw.** Open the character's `.bbmodel` in Blockbench (the shipped one is `content/mossholm_survival/assets/models/player/slim.bbmodel`), save it in your pack, and key the bones. Never rename a bone. A clip moves only the bones it keys: for mining, key the arm (`arm_r`, `forearm_r`) and a little of the trunk, and the legs go on walking. Export as `.glb`.
2. **Say where it plays**, in a file of any name in `assets/animations/`:

```ron
// content/mymod/assets/animations/player.ron
(
    character: "mossholm_survival:player",
    body: {
        // How far one cycle goes, in blocks: the feet hold the ground at any speed.
        walk: (clip: "stroll", model: "assets/models/animations/walks.glb", stride: 2.0),
        fall: (clip: "drop", model: "assets/models/animations/walks.glb", fade_ms: 120),
    },
    mine: [
        // When it touches, in seconds: this falls on the moment the block breaks.
        (clip: "dig", model: "assets/models/animations/tools.glb", contact: 0.3, with: class("mymod:digger")),
    ],
    // A blow at others: `contact` falls when it lands, `blow` is its place in the chain.
    strike: [(clip: "slash", model: "assets/models/animations/tools.glb", contact: 0.2, blow: 2, with: item("mymod:blade"))],
    // A block placed, or used.
    use: [(clip: "put", model: "assets/models/animations/tools.glb", contact: 0.12)],
    // While something is held, over what the arm does: two equal keys make a pose.
    hold: [(clip: "carry", model: "assets/models/animations/tools.glb", with: item("mymod:lantern"))],
    // What the emotes of this pack look like ("An emote of your own" below).
    emote: {"mymod:bow": (clip: "bow", model: "assets/models/animations/emotes.glb", once: true)},
    // How a status is borne, over what the body does: two gulps of air every second, say.
    status: {"mymod:winded": (clip: "pant", model: "assets/models/animations/emotes.glb",
        sounds: [(sound: "mymod:gulp", from: "head", every_s: 0.5)])},
)
```

3. **Look.** F3+R in the game, in a world that plays with your pack, reads the files again: every player is drawn anew with them. A file that does not hold changes nothing; the log names it and says why, and lists what fills each slot. `cargo xtask content-report` says the same without the game.

| Field | What it takes |
|---|---|
| `body` | `idle`, `walk`, `run`, `jump_start` and `land` (played once), `fall`, `swim`, `tread`, `sneak`, `sneak_idle`, `fly`, `climb`, `glide` |
| `clip` | Its name in the model |
| `model` | A `.glb` of your pack; without it, the character's own |
| `stride` | For `walk`, `run`, `sneak` and `climb` alone: blocks a cycle goes |
| `fade_ms` | How long it takes to come in; without it, the player's setting |
| `mine`, `use` | Clips played once a blow, each with its `contact` |
| `strike` | As `mine`, for a blow at others. `blow`: its place in the chain, 1 to 8; without it, any. What is in hand counts before the place. Without an entry, the arm strikes as it mines |
| `hold` | Clips that go round, **added** to the other layers: key how far the arm goes from its rest, not where it is |
| `consume` | While an item is consumed (`with`: which, as for `hold`): a loop over the bones it keys, `first_person` its own view's. `particles` and `sounds` while it lasts, `end_particles` and `end_sounds` as one is gone |
| `draw` | While an item that is `drawn` gathers its power (`with`: which): played once, fitted to that time, and held at its end. No `end_particles` nor `end_sounds`: what is thrown says its own (`flies` of its look) |
| `emote` | By the emote's name, a clip that takes the bones it keys: key the legs too if it sits. `once` holds its end, else it goes round |
| `status` | By the status's name (`docs/specs/gauges.md`), a clip that goes round as long as the player has it, **added** to what the body does as `hold` is; several add up. Not drawn while it swims. `particles` and `sounds` on its beat |
| `first_person` | For `mine`, `strike`, `use`, `hold`, `consume` and `draw`: the clip the player itself sees ("What the player sees of itself" below) |
| `poise` | How the character holds itself whatever plays, a number each ("How it holds itself" below) |
| `with` | `item("ns:name")` wins over `class("ns:name")`, which wins over `anything` (the default) |

### How it holds itself

Over the clips, the game turns a player to where it looks, leans it into a start and folds it when it lands from high. How much is in `poise`, each number on its own; one left out keeps the usual:

```ron
    poise: {
        // A stiff neck, and a body that never leans.
        head_most: 30,
        lean: 0,
    },
```

| Number | What it is | Usual | From, to |
|---|---|---|---|
| `hips_most`, `torso_most`, `head_most` | The most each turns: the hips from the look, the torso from the hips, the head from the torso (degrees) | 50, 35, 60 | 0, 90 |
| `torso_share` | The torso's part of the way to the look | 0.4 | 0, 1 |
| `head_up_most` | The most the head looks up or down (degrees) | 75 | 0, 90 |
| `head_rate` | Times faster than the hips | 2.5 | 0.1, 20 |
| `feet_planted` | Standing, how far it looks aside before its feet step round (degrees) | 55 | 0, 180 |
| `lean`, `lean_most` | Degrees for each block per second of change, and the most | 2.5, 9 | 0, 20 and 45 |
| `lean_in_rate`, `lean_out_rate` | How fast a lean comes and goes | 18, 7 | 0.5, 60 |
| `land_calm`, `land_hard` | Speeds of a fall: a landing shows from the first, wholly from the second (blocks per second) | 9.5, 25 | 0, 200 |
| `land_fold` | How far it folds then (degrees) | 24 | 0, 90 |
| `land_fold_rate`, `land_rise_rate` | How fast it folds and stands up | 30, 7 | 0.5, 60 |
| `head_keeps` | How much the head stays up meanwhile | 0.6 | 0, 1 |
| `hurry_most` | How much faster a blow may be played to touch in time | 2.5 | 1, 10 |
| `eyes_ahead` | In first person, how far the eyes are ahead of the neck (blocks) | 0.45 | 0, 1 |

`land_calm` stays below `land_hard`. What a player sets for itself (`animation` in its `client.ron`: the time clips take to come in, how fast the body turns) stays its own.

### Motions made for another humanoid

A motion from Mixamo, or from any library whose skeleton has the bone names of Mixamo, Unreal or Rigify, is fitted to the player's body by the repository's `tools/character_models/mocap.py` (Python with NumPy and Pillow):

1. Get it as a `.glb`, resting in a T. Mixamo gives FBX files: open one in Blender, export it as glTF binary.
2. `python tools/character_models/mocap.py walk.glb "mixamo.com" stroll --gait --glb content/mymod/assets/models/animations/stroll.glb`. `--gait` is for steps: it makes the feet hold the ground. `--loop` joins the ends of any other clip that plays in a loop. A wrong clip name lists those of the file.
3. It prints the line for your file in `assets/animations/`, its `stride` included.

Fingers, toes and the neck are left out. Read the motion's licence before you give your pack to anyone: Mixamo's lets a game use its motions, not hand out the files.

### What the player sees of itself

In first person a player sees its own body, posed as the others see it, from its eyes: nothing to add. An arm raised to carry or to strike would be out of its sight, so an entry of `mine`, `use` and `hold` may name a second clip for the player itself:

```ron
    mine: [(clip: "dig", first_person: "dig_seen", contact: 0.3, with: class("mymod:digger"))],
    hold: [(clip: "carry", first_person: "carry_seen", with: item("mymod:lantern"))],
```

- It is in the same model, lasts as long as `clip`, and touches at the same `contact`.
- Draw it on the character that stands, looking from its eyes (1.62 blocks up, straight ahead): key `arm_r` and `forearm_r`, turned and moved so that the hand is at the lower right and the shoulder out of view. Both arms if both work. Other bones it keys are not read.
- For `hold`, key where the arm **is**, not how far it goes from its rest; two equal keys. The player's steps move it by its own setting (`hand_motion`).
- Without one, the player sees `clip`, which may be out of its view.

An empty slot plays its neighbour's clip (`run` and `sneak` that of `walk`, `jump_start` and `fly` that of `fall`, `glide` that of `fly`, `swim` that of `tread`, the others that of `idle`). Two packs that fill the same slot are refused, both files named, unless one depends on the other: then it replaces the whole entry. A clip lasts 10 seconds at most and holds no bone more than a block from its place; a `.glb` has 4 MiB at most. The scale of a bone is not read.

### An emote of your own

Two files. The rule, `player/emotes/<name>.ron`, is read by the server and makes the emote `mymod:<name>`:

```ron
// content/mymod/player/emotes/bow.ron
(
    // How long, in milliseconds; without it, until its player ends it.
    lasts_ms: 1200,
    // Goes on while its player moves; without it, moving ends it.
    while_moving: false,
)
```

The look is an `emote` entry of `assets/animations/`, as above. Its words in the wheel are the text `mymod.emote.bow` of your language files; without it, the file's name.

A player holds the emotes key (B unless changed), points with the mouse and lets go. The server plays it for everyone near, or refuses it: unknown, too soon after the last, while its player mines, or while it moves for one without `while_moving`. Mining, placing or using a block ends any emote. A player who comes near in the middle sees it where it is.

### What an item looks like in the hand

A file per item, `assets/items/<item>.ron`, for an item of your pack. Without one, an item that places a block is drawn as that block, and any other is not drawn.

```ron
// content/mymod/assets/items/lantern.ron
(
    // One of the two. A picture is a square PNG of 64 pixels a side at most, given thickness: the
    // handle at its lower left, the head at its upper right, the edge at its upper left.
    picture: "assets/textures/items/lantern.png",
    // model: "assets/models/items/lantern.glb",   // upright: head up (+Y), edge forward (-Z), grip at the origin
    // How the hand holds it, each optional: degrees, blocks, times as large.
    hand: (turn: (-90.0, 0.0, 0.0), offset: (0.0, 0.0, 0.0), size: 1.0),
)
```

F3+R reads these again too. The other players see the item once the server knows of it: it never leaves the choice of a file to a player.

## What posing costs

Microseconds a frame, the middle one of 300, every character between two clips; three runs on 2026-12-25 (8 cores, other work running: load 6 to 15), each within a tenth of the others but for one at 60 clips. Bevy and `game_client` both at `opt-level = 3`; "nothing" is the same app without animation. Ours includes the swing, the look and the weight, not the bones between two halves of a limb nor the choice of a clip.

| Characters | Nothing | Bevy, 8 clips | Bevy, 60 clips | Ours |
|---|---|---|---|---|
| 100 | 85 | 279 | 549 | 166 |
| 300 | 88 | 593 | 1,370 | 291 |
| 1,000 | 101 | 1,690 | 3,720 | 740 |

Ours costs less: ADR 0074's first choice stands. Ours runs on one thread, Bevy's on several. Again (in the ordinary dev profile our crate is not optimised and Bevy is, which says nothing):

```sh
cargo nextest run --config 'profile.dev.package.game_client.opt-level=3' --workspace --run-ignored only --no-capture -E 'test(posing_costs)'
```
