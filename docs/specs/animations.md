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
| 10 | The pack format: slots, item classes, limits, conflicts, report, template, reload | A clip changed without starting the game again | One refusal test per rule; a second pack that changes one tool | |
| 11 | Held items and holds; place, use, eat | A tool in the hand | `reviewer`; item models we may share | |
| 12 | Springs: hair, cape, hanging items | They swing and settle | The same at 20 and 240 frames per second | |
| 13 | Emotes: rule and look, an intent, a wheel | A wave others see | Unknown, forbidden and too frequent ones refused; a late arrival joins in step | |
| 14 | First-person hands, comfort settings | One's own arms | Every slider at 0 stops the motion | |
| 15 | Attacks, after a combat ADR | Combos | The contact on the server's tick | |
| 16 | If still wanted: a bending torso, feet on uneven ground | Polish | The owner's choice | |

Steps 2 to 7 change neither the protocol nor the saves.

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
