# Animation studio: plan

How the animals move, made into a workshop: asked by the owner on 2027-01-02 in twelve phases, with a wolf, a stag and a bear first. How to work with it: skill
`creature-animation`. The players' clips have their own plan, `animations.md`. This file says what was found, what was done and what is left; update it when a phase moves.

## What was wrong, and where it came from

Measured with `tools/animation/runtime.py`, which plays the clips as the game does, and seen on the sheets of `stage.py` and `studio.py`.

| What is seen | Where it comes from | Proof | State |
|---|---|---|---|
| An animal goes up a step of the land **as it stands**, its legs straight under it | No clip: `jump_start`, `fall` and `land` fall back on `idle` (`BodySlot::nearest`) for all that walk | `studio.py sheet NAME`, "goes up a step" | Clips made (`leaps.py`), on trial |
| A blow, a look aside, a flick of an ear start and stop at once, as a machine | The clips: 3 to 6 poses joined by straight lines, so the speed changes at once on each | `blows.py`, `keyed` | `curves.flowing`, on trial |
| A gallop that never stretches: the legs stay under the body | The clips: a foot in the air came back at once to where it lands (`throws` was 1.5) | `stretched`, `gathered` of `studio.py numbers` | On trial |
| The trunk jolts as it runs, the stag above all (240 blocks/s²) | The clips: a leap that began at full speed, and a height that followed each leg | `body_jolt` | `waves`, `thrown`: 59, on trial |
| The head nods with the body, 14 degrees for a wolf, 23 for a stag | The clips: a head that followed its neck | `face_nods` | `steady`, `gaze`: about 1, on trial |
| A bear goes as fast on its feet as a wolf | The clips: one rhythm for a length of leg, whatever the weight | `strides_s` | `hurried`, `SIDES`, on trial |
| Feet slide as a gait gives way to another | The runtime: the cycle went on by the stride of the new gait alone. And the clips: the two put down different feet at one moment | `slides` of each journey | `Fades::stride`; `gaits.in_step`, on trial |
| A turn is stiff: the body turns in one piece | The runtime: nothing led it | "turns as it walks" | The head goes first (`leads`, `character/creatures.rs`) |
| A trout beats as a metronome | The clip: one beat, over and over | `swim` | Four strokes, then it glides, on trial |

Not at fault: the export (read back from the `.glb`, a clip is the one that was made), the sampling of the game (240 a second), the skinning, and the network: a creature is
stepped by the same code as on the server, and a correction fades within a fifth of a second.

The bodies go from rest to their full speed in about 0.15 s (`GROUND_MOMENTUM`), the bear as the wolf. No clip can make a weight of that: `walk.half_life_ms` of `bodies/bear.ron`
can, and it is a rule of the game, for the owner to choose.

## What was measured, before and after

`python tools/creature_models/studio.py numbers wolf stag bear`; the second number is the motion on trial.

| | Wolf | Stag | Bear |
|---|---|---|---|
| Strides a second, walk; run | 1.69 → 1.62; 2.53 → 2.53 | 1.32 → 1.32; 2.29 → 2.06 | 1.48 → 1.16; 2.53 → 1.97 |
| Strongest push on the body, run (blocks/s²) | 84 → 42 | 240 → 59 | 53 → 16 |
| Strongest push on the head, run | 114 → 36 | 251 → 61 | 112 → 35 |
| Nod of the face, run (degrees) | 14 → 1 | 23 → 0.5 | 13 → 8 |
| From fore feet to hind feet, stretched; gathered (blocks) | 1.40, 0.15 → 1.55, −0.04 | 1.47, 0.25 → 1.62, 0.07 | 1.35, 0.52 → 1.68, 0.16 |
| Bytes of its clips | 150 k → 90 k | 184 k → 95 k | 206 k → 89 k |

**What got worse**: the feet of the bear slide more as it changes gait (0.9 → 1.7 blocks in all from a walk to a run) and those of the stag as it stops from a run (1.1 → 1.4):
longer steps leave the feet farther from where the next clip has them, and the game goes from one to the other in a straight line. Only the legs solved again in the client would
mend it ("Feet held by the client" below).

## The phases

| Phase | State |
|---|---|
| 1 Audit | Done, above |
| 2 Curves | Done: `curves.py`. Curves are drawn through poses, never past one, and written by the fewest straight keys within 0.2 degrees and 0.008 unit. No Bézier handles: nothing asks for them |
| 3 Locomotion | On trial for the three, and for a hen. An animal has two gaits, those the game plays; a stalk needs the server to say `SNEAK` of a creature, which it does in the air and in water alone |
| 4 Contacts and IK | Feet hold within 0.005 block in their gaits. A thrown foot stops where its leg ends (`foot_ik.within`) |
| 5 Weight and back | On trial: `gives`, `waves`, `twist`, `arch`. A back of two boxes opens as it bends: its rear goes into its front by as much |
| 6 What follows | As it was (`secondary_motion.py`): springs, already worked out for the loop. Not in the client: a tail does not know of a turn |
| 7 Life and acts | Fidgets and blows through curves; a bite of its own for the wolf. Not made: to yawn, sit, dig, drink, be hit, die (`MS-15`: a hit and a death have no act to play) |
| 8 Transitions | Measured, two of them mended in the client. No inertialization: see below |
| 9 Uneven ground | Studied, below; not written |
| 10 Studio | Done: `studio.py` |
| 11 Validation | Done: the runtime at 30, 60, 120, 144 and varying frames a second; its constants are compared to the game's by `test_runtime.py` |
| 12 The others | On trial, all of them, since 2027-01-02: see "The eighty others" |

## On trial, and how it enters the pack

**The owner said yes on 2027-01-02** to the motions of the wolf, the stag, the bear, the hen and the trout, to go in with their new bodies. **They are in the pack since that day**, on the
carved bodies (`model-studio.md`), with the young that go as their elders (`wolf_pup`, `bear_cub`, `chick`), and the three leap clips in the looks of the wolf, the stag and the bear. Where the
table above says "on trial", read "for those five".

`TRIED` (`behaviors.py`) holds the next ones; `studio.py` alone asks for it (`beast.tried`). Once the owner has said yes to one:

1. Move its entry from `TRIED` into `MANNERS`, and when it begins from `TRIED_BEGINS` into `BEGINS`; what asks for `tried` in `waters.py`, `flight.py`, `climbers.py`,
   `creatures.py`, `blows.py` and `clips.py` (the last also touches the hen) no longer does. Its young go as their elders: look at them too.
2. Add to `plays` of its look: `jump_start: (clip: "jump_start")`, `fall: (clip: "fall")`, `land: (clip: "land")`. A look `based_on` it takes them too, and its model must then have
   the clips (`wolf_pup`, `bear_cub`) or its look say `without`.
3. `stage.py sheet`, `seen`, `gallery.py sheet`, `install`.

## The eighty others

Asked by the owner on 2027-01-02 ("toutes les autres bêtes"). All of them are on trial, **none is in the pack**. By families, each with what is its own:

| Who | What changes |
|---|---|
| Foxes, bramblehound, lynx; cattle; deer, moose, reindeer, elder; horse and asses; sheep, goats, ibex; pig, boar; polar bear, stonehide | What was done for the wolf, the stag and the bear, each at its own weight; and the three clips of a leap |
| Badger, hedgehog, thornback, beaver; raccoon, marmot, rat, mouse, otter; squirrel, rabbit; frog, salamander | The same, low on the ground; the squirrel, the rabbit and the otter bend and stretch their whole back; the leap of a frog |
| Rooster, duck, crow, gull, heron, eagle, owls; songbird, woodpecker | Feet picked up and set down without a sound, as the hen. In the air they are lifted as their wings go **down** (it was the other way round), a stroke lasts longer than the way up, the hand folds as it rises, and their eyes stay level |
| Salmon, sardine, cave fish; seal | Strokes, then a glide, each its own number of them |
| Jellyfish, sea turtle, seal on land, frog in water | Quick to push, slow to come back, in place of an even to and fro |
| Spider, crab | A foot on the ground goes back evenly, as the ground does |
| Bat, bee | Their flight, as the birds |
| The young | As their elders, more lightly |

**Measured** over six journeys at 30 and 144 frames a second (neither used to set them): the strongest push on a running body is less for most of them (a doe 240 to 68 blocks/s², an elder 272 to 40, a cow
70 to 23), and the nod of the face too; it is more for eight, all light to begin with, but for the calf of the reindeer (150 to 172). The feet slide hardly less in all (276 to 263 blocks for 68
animals): 11 slide **more** than in the pack, by 7 to 32 %: lynx, lamb, piglet, boarlet, stonehide, thornback, badger cub, beaver, duck, eagle, songbird. When each walk begins was chosen over the same changes of gait (`TRIED_BEGINS`), which is worth more than any style. Only feet held by the client would mend the rest.

**Found on the way**: the foot of a hen, a rooster, a rabbit and a mouse was folded by a half turn as it ran, and came back by either side as it stopped. Under 150 degrees now (`clips.MOST_FOOT`), and
`stage.py` asks it of the gaits on trial.

**To look at**: `target/creature_models/family_*.mp4`, the pack above and these below (`studio.py family`).

## What the clips ask of a model

For the model studio (`model-studio.md`), whose bodies wear these clips:

- **Bones**: `body` (the chest, which carries the fore legs and the neck), `pelvis` (the rear, which carries the hind legs and the tail), `neck`, `head`, `tail`, `tail_end`,
  `flap_r/l`, `lid_r/l`; for each leg `X_s`, `X_bend_s`, `X_low_s`, `X_foot_s`. At most 32 moved in one creature; the wolf has 26.
- **The back**: `pelvis` turns by up to 21 degrees from `body`, about its front edge at half its height. The front of the rear box goes up to 1.5 units into the chest: narrower
  than it, or with something over the joint, else it shows.
- **The legs**: hips right over the feet, both parts about as long, nothing of the trunk lower than 0.4 of a leg beside them. The foot is a part of its own, its joint at 0.28 of the leg at most.
- **What another bone would bring**: `jaw`, a bite, a yawn, a call that is seen; `chest_up` or a second back bone (a horse, a lynx), a back that curves and does not fold.
  None is needed by what there is.

## Feet held by the client: a study

Asked as phase 9, and the answer to what slides in a transition. `Skeleton::place` already gives a bone in the model; a leg is two parts and a foot, solved exactly by the twenty
lines of `foot_ik.reach`. What it would take:

- **Where the ground is**: the top of the collision box under a foot, in the `VoxelWorld` the client already has. Two to four reads a creature, only when a foot lands: never each frame.
- **What moves**: the body comes down by what the lowest foot lacks (as far as 0.35 of a leg), then each leg is solved, its foot turned with the step. Eased over a tenth of a
  second; a foot with no ground within reach stays as its clip has it.
- **In a transition**: a foot that is down stays where it is in the world until its leg cannot reach it or the new clip lifts it: then it goes there in an arc.
- **For whom**: on the ground, drawn within about 24 blocks, the nearest 32. Never the local player's own in first person.
- **Data**: which bones are the legs: a `legs` list in the look, as `head` is, written by `looks.py` from the rig. So that a pack's own animal has it too.
- **Cost**: to be measured by `timing_tests.rs` before it is kept. 32 creatures of four legs are 128 legs of a few square roots each.

It is step 16 of `animations.md` for players, "the owner's choice". It changes neither the server nor what a body may do.

Inertialization (one pose kept and its speed fading) would take away the jolt of a fade that starts in the middle of another. Here both are already laid one over the other
without a jump (`fades.rs`); what is left is the slide, which it does not mend.
