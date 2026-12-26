---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-25
decision-makers: owner (the choices of "Decision" agreed on 2026-12-25, on the report's advice)
consulted: Claude (report `reports/Layered data driven player animation.md`, notes in `research_notes/Layered data driven player animation/`)
---

# ADR-0074: Player animation is a stack of layers the engine owns and packs fill

## Context and problem statement

One clip drives a player's whole body, chosen among eight by an enum of the client (`character/animation.rs`). So nobody can walk and mine at once, the head never looks anywhere, the feet slide, sneaking plays a slowed walk, and a pack can change nothing of it. The owner asked on 2026-12-25 for smooth players, in the spirit of three Minecraft packs (Smooth Player Animations, Fresh Animations: Player Extension, Better Combat), and for packs to add their own animations. What composes a player's pose, who writes what in it, and what does the server know of it?

## Decision drivers

- A pack's author writes no code and cannot break the composition: elsewhere each mod wrote whole poses, and the community rebuilt "legs from the walk, arms from the action" several times.
- The server decides, a client is sent data and never code (INV-01, INV-17).
- What is only seen must not change the content hash or the protocol (ADR 0022).
- Tested without a window or an `App`; one developer maintains it.
- Up to a hundred players drawn, more with distance tiers (ADR 0032).

## Considered options

1. **Our own layers and evaluator**, Bevy still loading the `.glb` clips.
2. **Bevy's `AnimationGraph`**, with masks and one graph shared by every player.
3. **An expression per bone**, as OptiFine's models or Molang.
4. **Change nothing** but the clips.

## Decision

Chosen option: **our own layers and evaluator**, because a weight per player and layer, partial masks and any number of clips are what the stack needs, and Bevy 0.20.1 has none of the three (a blend's weight is the shared asset's, a mask is on or off, and each bone visits every clip of the graph, playing or not).

> Summary: in the context of players animated by packs, facing clips that own the whole body, we choose a fixed stack of layers evaluated by our own code to let packs add clips without breaking the composition, accepting that blending, fades and marks are ours to maintain.

1. **The stack**, lowest first: rest pose, locomotion, hold (per hand), emote, action (mine, use, place, eat, attack), additions (breath, landing), then look, lean and aim by engine code, then springs. Every frame starts from the rest pose. A layer wins on the bones its clip keys, in proportion to its weight.
2. **Locomotion's phase advances with the distance travelled**, one phase for every gait. The hips follow the movement, the chest and the head the look; walking backward or sideways turns the hips and does not slow the player.
3. **Clips fill named slots** the engine computes (walking, sneaking, falling...), and items choose their action by precision: this item, its class, any. Where a slot must choose, closed conditions; no expression language, as for screens (ADR 0071).
4. **Two files where the server must know something** (ADR 0022, ADR 0071): the rule of an emote or an attack (how long, when it hits) is hashed and sent; its look (clips, loops, marks, fades) is the client's alone. Locomotion, holds and mining have no rule file.
5. **The server's tick is the truth.** A clip marks where it touches; the engine stretches it so that the mark falls on the tick of the break or the hit. Whatever proves a hit waits for the server.
6. **An action is replicated as a state** (which, since when, a counter), never as an event: a late or lost packet repairs itself. A client never sends a clip's time or a pose. A pose never moves the box, the eyes or the reach.
7. **Two packs that fill one slot equally are refused**, both files named, unless one depends on the other (as bodies, ADR 0055).
8. **Emotes come from the server's packs.** Players' own clips would need limits, a permission, muting and reporting: later, off by default.
9. **Limbs bend in one piece**: at the elbow and the knee the two halves share an edge that turns by half the angle. A small cube in the joint was drawn first; the owner found that it stuck out, and chose this one (2026-12-25). A torso that bends waits, the bone name `chest` reserved for it.

No field is parsed before it acts: the format opens once the layers work in code.

### Consequences

- Positive: a pack adds clips, never a broken stack; evaluation is a pure function of clips, times and weights; Bevy's coming changes to animation do not reach us, nor packs.
- Negative: a pack cannot invent a new kind of movement state without an engine change; fades and marks are code of ours.
- What changes: `game_client::character` (its own section in `DESIGN.md`); an amendment of ADR 0043 for the limbs; a protocol version for the look and the action; another, with a content hash version, for emotes. Plan: `docs/specs/animations.md`.

### Confirmation

- Each of today's clips gives the same pose as Bevy's own evaluation, within a tolerance (test); the pose is the same at 20 and at 240 frames per second.
- The time to pose 100, 300 and 1,000 players with 8 and 60 clips is measured for both. **If ours costs more than Bevy's, the first choice is reopened.** Measured on 2026-12-25: 740 µs a frame for 1,000 players, against 1,690 (8 clips) and 3,720 (60 clips) for Bevy's; the table is in the plan.
- A foot that carries the body stays within 10 % of the ground's speed (test, on every gait and body shipped).

## Pros and cons of the options

### 1. Our own layers and evaluator
- Pro: exactly the stack; cost follows what plays; testable without an `App`.
- Con: some hundreds of lines to write and keep.

### 2. Bevy's `AnimationGraph`
- Pro: exists, maintained by others, events included.
- Con: the three limits above; its types and schedule change in the next version; one main clip per player in `AnimationTransitions`.

### 3. An expression per bone
- Pro: anything can be written.
- Con: a misspelt name silently gives 0, authors need mathematics, cost has no bound, and no layers.

### 4. Change nothing but the clips
- Pro: no code.
- Con: cannot mine and walk, look, nor be extended.

## Open points and references

- Speeds, angles and fades are starting values of the report, set in play.
- How the server rewinds moving targets belongs to a combat ADR.
- The three packs named are All Rights Reserved: nothing of theirs is copied.

## Amendment (2026-12-25, step 11, pending the owner's approval)

- **What a hand holds is the client's claim**, sent as `ClientIntent::Hold` and shown to the others as `PlayerHand` (protocol v25). It is only drawn. The server takes it over when the inventory is its own (step I4).
- **A hold is added** to what the layers under it do, rather than winning on its bones: an arm that carries still swings with the walk.
- **`use` fills the arm for a block placed as for a block used**, from one counter (`PlayerAction::used`).
- **An item is drawn from its pack's `assets/items/` file**, a model or a picture given thickness, else as the block it places; an item with neither is not drawn.

## Amendment (2026-12-25, step 13, pending the owner's approval)

- **An emote's rule stays on the server.** Point 4 wanted it hashed and sent; no client needs it. `emotes/<name>.ron` is in neither the content hash nor the snapshot, so a server adds an emote without its clients' content changing, and one a client has no look for is not seen there.
- **An emote travels by its name**, `pack:name` (64 bytes at most, protocol v27): a number would need a table both sides agree on. It is sent when it starts and when it ends, not each tick.
- **`PlayerEmote` says when it started and whether moving ends it**, so that a late arrival joins in step and its own player sees it end at once.
- **A wheel picks it**: held key, mouse movement, let go. The player walks on meanwhile.
- **No capability is asked yet**: every player may play every emote of the server's packs, half a second apart (`emote_cooldown_ticks`).

## Amendment (2026-12-25, step 14, pending the owner's approval)

- **First person shows the player's own body**, the one the others see, without its head (the owner's choice: legs and feet, not a hand alone). There is no second model and no second camera.
- **The body is put under the eyes, never the eyes on a bone**: the neck stands a little under half a block behind them, so that the chest does not hide the feet. Seen from its own eyes only, a player's feet are thus nearly half a block behind where they really are.
- **A raised arm is held from the eyes** by a clip of its own (`first_person` of `mine`, `use` and `hold`), as long as the one the others see and with the same contact.
- **That arm is drawn smaller and nearer by as much**: the same picture, but no wall hides it. The camera's near plane comes from 0.1 to 0.04 blocks for it.
- **Comfort**: the view does not move with the steps unless asked (`orbit_camera.view_bob`, 0 by default); what is carried does a little (`animation.hand_motion`, 0.3). `orbit_camera.first_person_body` hides the body.

## Amendment (2026-12-26, pending the owner's approval): how a character holds itself is in the packs

- **`poise` in `assets/animations/`**: how far the hips, the torso and the head turn to the look, the
  lean, the landing, how much a blow is hurried, and where the eyes are ahead of the neck. They were
  constants of the client, so every character of every pack held itself as the shipped one. Conflicts are
  settled number by number, as slots are entry by entry; each has a range and a usual value, and an
  error names its file.
- **Left in code**: the few that keep a mechanism steady rather than say what is seen (when the legs
  change between forward and backward, when a step round ends), and how near a raised arm is drawn, which
  goes with the camera's near plane.
- **Left to the player**: `client.ron`'s `animation` and its first-person settings, which are comfort.
- **The emote wheel** is an interface: it goes with the screens (ADR 0071), not here.

## Amendment (2026-12-26, pending the owner's approval): how a status is borne

- **`status` in `assets/animations/`**, by the status's name: a loop added over the clip of the whole body,
  before the arm that carries and the emote; several add up, each in its own fade (ADR 0086).
