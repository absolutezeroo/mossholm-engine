---
name: creature-animation
description: Use when adding or changing how an animal or a monster moves (gait, pose, blow, blink, ears, tail), a new creature's clips, or when feet slide, legs go into the ground or a herd moves as one. Covers tools/animation, stage.py (motion sheets, films, measures), strides and fidgets of looks, the loop draw, look, mend.
---

# Making an animal move

A clip that passes every measure may still be bad. The first wolf made by this library had no fault measured, and ran
crouched like a lizard: only the sheet showed it. So the loop is that of `pixel-art`, and is never skipped.

## The loop

1. Say how the kind goes, in `tools/animation/behaviors.py` (`MANNERS`; a young one in `YOUNG`): its gaits, how it bears
   itself, what it does by itself. An act of its own (a blow, a way to eat) is written in `tools/creature_models/`
   (`creatures.acts`, `blows.py`, `waters.py`...).
2. `python tools/creature_models/stage.py sheet NAME`, then **open `target/creature_models/motion_NAME.png` with Read**.
   Several names: two lines each, for a change that touches many.
3. Write down what is wrong. Mend, and go back to 2.
   Then `studio.py sheet NAME`, and **open `journeys_NAME.png`**: a clip without a fault slides or jolts as it gives way to the next
   one, and only there is it seen over ground that does not move. `studio.py numbers` sets the pack's beside yours.
   A motion the owner has not seen yet goes into `TRIED` (`behaviors.py`), which the studio shows and nothing installs
   (`docs/specs/animation-studio.md`, "On trial"); seen and approved, into `MANNERS`.
4. `film NAME [CLIP...]` makes films at its speed and at a quarter of it: for the owner, who sees them move. Many at once: `studio.py family NAME...`,
   a column each, the pack above and yours below.
5. `stage.py seen NAME... --seen CODE --notes "..."`: the code is on the sheet alone, and changes with any key of any clip.
6. `gallery.py sheet` and `install` (skill `pixel-art`): they write the model, and refuse one whose motion was not seen. They
   write the strides, the clips of its leap and the `fidgets` of its look too; the rest of that file is by hand.
7. `stage.py check`, `gallery.py check`, `python -m unittest discover tools/animation`.

## What to ask of the sheet

- **From the side**: are its legs all but straight while they carry it? Crouched is the first fault. Do its front knees point
  forward, its hocks back?
- **Gallop, bound**: is there a moment when it is gathered, one when it is stretched, one with no foot down?
- **Facing, behind**: does its weight go over the feet that hold it? A heavy one sways, a light one hardly.
- **The ways of its joints**: round and smooth. A corner is a jump.
- **Footfalls**: a walk is hind, front of the same side, hind, front; a trot by diagonals.
- **The back**: not a seesaw (`SEESAW`): the young, whose backs are short, show it first.
- **Lying, asleep**: the head level, the legs under it, the eyes shut.
- **The journeys**: red under a foot is a slide. Does it go up a step with its legs folded (`leaps.py`), or as it stands?
- **Is it its kind?** A cow is not a brown horse: cover the head and name it.

## How it works

`skeleton` (joints, and those added: ankles, hips, ears, eyelids) → `gaits` (when each foot lands, how long it holds) →
`foot_lock` (where the foot is: on the ground it goes back as fast as the body goes on) → `body_motion` (`Style`) → `clips.going` (the
body as high as its legs reach) → `foot_ik` (the leg, exactly) → `secondary_motion` (ears, tail, late) → `clearance` (tails, heads and
bellies out of the ground) → `validation` (read back from the `.glb`) → `preview` (the sheet).

- The game moves a gait with the distance, so a foot that holds in the clip holds at any speed. **Never make a gait go with time.**
- At most 32 bones moved in one creature, clips of 10 seconds, a bone a block from its place (two in an act).
- Anything solved must be continuous: a step in the solver (a loop that adds 0.02 until it fits) is a tremor on the screen. Look for the
  least by halves (`foot_ik._least`).
- Close keys where a foot lands and leaves: between two keys the game goes straight, and a knee does not. A few poses joined by straight
  lines look like a machine: `curves.flowing` goes through them, each at its moment, so a blow still lands when it did (`LANDS`).
- What is heavy has no corner in its way: `waves` of a `Style`, few. Look at `body_jolt` and `head_jolt` of `studio.py numbers`.
- A back of two boxes opens as it bends: `arch` slides the rear into the chest. Past 20 degrees between them, it shows.
- The game goes from how it stands to an act by the shortest way, each frame anew, over an `idle` that breathes. A joint a half turn away
  goes by one side, then by the other, and the leg is seen to jump: no act turns one by more than 166 degrees from any moment of `idle`
  (`half_turn`), and what lies folds by 158 at most (`clips.FOLDS`).
- One that rests touches the ground (`hangs_in_the_air`): mammals on their belly (`clips.settled`), birds that perch on their feet
  (`clearance.perched`, then `clips.planted`).
- Legs as thick as they are long (a mouse, a pig) do not bend: their hips glide under the body (`foot_ik.glides`).
- A fidget begins and ends at rest, and is played over the rest (`fade_ms`). `moving: true` is for what holds only ears, lids or a tail.
- No fault is excused by a word that would hide others: `EXCUSED` in `stage.py` names what, of which animal, and why.

Limits are in `validation.py` with their reasons. Raise one only after looking at what it measured, and say so in the commit message.
