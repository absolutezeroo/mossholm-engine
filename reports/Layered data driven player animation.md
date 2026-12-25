# Stack the layers, let packs fill them

The engine should own one fixed stack of animation layers, and packs should fill it with clips and simple typed rules. Legs come from locomotion, arms from the hold and the current action, and code adds the look, the lean and the springs on top. **We should write our own small pose evaluator** instead of growing Bevy's animation graph: per-character layer weights, partial masks and any number of pack clips are what this design needs, and they are what Bevy 0.20's graph lacks. The biggest visible gains need no network change: legs that keep walking while the arm mines, a head and chest that follow the look, and feet that hold the ground. Seeing the same on *other* players needs three things that do not exist yet: smooth remote positions, a replicated look, and a small replicated "current action". The server stays the only judge of a hit or a broken block, and the picture is stretched to land on its tick. Clips and looks stay outside the content hash, as block appearances do; only what the server must know (which emotes exist, how long an attack lasts, when it hits) joins the hashed content. Nothing here has been compiled, run or measured, so the plan starts with a measurement and with today's clips played unchanged by the new code.

**How to read the figures.** *Sourced* figures carry a link. *[summary only]* means the page was seen through a search summary, never opened. *Checked* means read in this worktree's source on 2026-12-25. *Computed* means arithmetic on those values. *Estimate* means arithmetic on someone else's benchmark. ***Proposed*** means a starting value to tune in play, with no source. 16 texels are one block; angles are in degrees.

## Where the notes disagreed, and what settles it

| Question | What the notes say | Settled here |
|---|---|---|
| Bevy's graph or our own evaluator? | The craft note assumes weights that vary by character and by impact. The Bevy note finds both workable at 100 characters and prefers our own if packs add clips freely. | **Our own**, for features first and speed second. A baseline measurement can still overturn it (step 1). |
| Where does the loop mode live? | In the pack's RON, or read from `.bbmodel` on import. The `.glb` cannot carry it. | **In the pack's RON.** Our generator already knows each clip's loop mode and can write it. An importer may copy it from `.bbmodel` later. |
| Where do marks ("contact") live? | As clip markers, as a Bevy event, or as an attack field. | **Two different facts, two files.** The clip's mark says where the picture touches, in seconds, in the unhashed look. The rule says when the hit happens, in the hashed definition. The clip is stretched so that they meet. |
| Who decides an attack's hit? | All three agree on the server. Better Combat's [changelog](https://github.com/ZsoltMolnarrr/BetterCombat/blob/1.21.1/CHANGELOG.md) suggests that its client finds the targets. | **The server, from its own data and its own tick.** No client list of targets is accepted. |
| Do emotes sit above or below actions? | The pack note's sketch puts them above. [Player Animation Library](https://docs.zigythebird.com/pal/gettingstarted/how_to_play_animations), which it cites, ranks emotes below important gameplay. | **Below.** An action always shows over an emote, and normally ends it. |
| Is the look applied before the action, or after all clips? | Layer 2 in the craft note; after all clips in the Bevy note. | **After all clips**, in the same buffer, then the aim correction of the acting arm. |
| What is a mask? | Fractional weights, or simply "the bones the clip keys". | **Both.** The keyed bones are the mask. One weight per entry scales it, and an optional list can only narrow it. |
| Does reloading clips need a new decision? | The pack note says so, because of ADR 0012. | **No.** [ADR 0009](../docs/adr/0009-data-driven-content.md) already reserves hot reload for client visuals, in development. |

Three claims needed correcting. The notes say a fitted mining swing stays within about 20 % of its natural speed; computed again, it reaches **25 % for break times near 0.86 s** and stays under 17 % from 1.1 s up. An earlier report of ours put the body's bounce on the `body` bone; on this skeleton the legs hang from `root` (checked), so the bounce belongs on `root` or the hips detach. That report also proposed a walk cycle of 1 s, which at 4.31 blocks/s would need a stride of 4.31 blocks on legs 0.69 block long.

## Smoothness comes from feet, look and timing

The three reference projects promise nearly the same things: feet that match the speed, a head and chest that follow the look, leaning on starts, stops and turns, and items held and swung in their own way ([Smooth Player Animations](https://modrinth.com/mod/smoothplayeranimations), [FA: Player Extension](https://modrinth.com/resourcepack/fa-player-extension)). The complaints point the same way. Better Combat's users object to legs that freeze during an attack ([issue 282](https://github.com/ZsoltMolnarrr/BetterCombat/issues/282)), and a separate add-on exists mostly to give the legs back to locomotion ([EMF Compat](https://modrinth.com/mod/emf-compat-better-combat)). No study ranks these features by visible gain, so the order in this report is a judgment.

### Playing the walk faster cannot stop the sliding

Today one clip drives the whole body, chosen among eight ([animation.rs](../crates/game_client/src/character/animation.rs)). The walk's foot moves as a sine: computed from the clip, it averages 3.76 blocks/s on the ground where 4.31 is needed, passes 6.2 in the middle and stops at both ends. Matching the average cannot fix that. **The foot must travel at constant speed while it carries the body**, so the curve itself has to change. Sneaking is worse: there is no sneak clip, and the walk's playback cannot go below half speed.

For a leg of length `L` and a hip swing of `A`, the foot covers `2 · L · sin A` while it is on the ground. Divided by the share of the cycle it spends there, that gives the stride, and the stride gives the period at any speed. The angles and shares below are *proposed*; the rest is *computed* from them for our 11-texel leg.

| Gait | Speed (blocks/s) | Hip swing | Share on the ground | Stride (blocks) | Period (s) |
|---|---|---|---|---|---|
| Sneak | 1.3 | 25° | 0.62 | 0.94 | 0.72 |
| Walk | 4.31 | 40° | 0.42 | 2.10 | 0.49 |
| Sprint | 5.59 | 48 to 52° | 0.38 to 0.36 | 2.7 to 3.0 | 0.48 to 0.54 |
| Backward | 4.31 | 32° | 0.45 | 1.62 | 0.38 |

Three rules follow. The phase advances with **distance travelled**, never with time; Bedrock's own walk does this ([Microsoft](https://learn.microsoft.com/en-us/minecraft/creator/documents/animations/animationsoverview)). All gaits share one phase, so walk and sprint blend with the same foot down; today, returning to a clip that is still fading restarts it at zero. The height of `root` is computed so that the supporting foot touches the ground, not drawn by hand. Our bodies may have other speeds (ADR 0055), and the same formula serves them.

An automated test can hold this: while a foot carries, its speed stays within 10 % of the ground's and its lowest corner within 0.3 texel of the floor (*proposed*).

### Hips follow the movement, chest and head follow the look

Every system studied turns the head first, the chest second and the hips last, but the exact angles differ and Minecraft's own could not be confirmed (sources give 75° and 50°, not verified). The present skeleton already allows it, because the head and arms hang from `body` while the legs hang from `root`. **No new bone is needed.**

*Proposed* starting rules:

- **Moving.** The hips turn up to 50° from the look towards the movement. Past 90° the legs walk backward, with some hysteresis so that sideways walking does not flicker.
- **Standing.** The feet stay planted until the look is 55° away, then the body steps round in 0.3 to 0.4 s.
- **Sharing.** The chest takes 40 % of the difference, up to 35°, and the head takes the rest.
- **Aiming.** The acting arm follows the full look; the legs never tilt. Better Combat shipped the opposite, a whole body tilting when the player looks up or down ([issue 138](https://github.com/ZsoltMolnarrr/BetterCombat/issues/138)).

This changes something the owner will notice at once: walking backward no longer turns the character around.

### The tool lands on the server's tick

The `break` clip exists and is never played. A block's break time is known when mining starts, because both sides use one shared formula (checked in `game_sim::mining`). So the swing can be fitted to it. With a natural period `P` of 0.45 s, a contact at 53 % of the clip and a break time `T`, choose the number of swings `N` that brings `T / (N − 1 + 0.53)` closest to `P`: **the last contact then falls exactly on the break.** Below 0.55 s, play one swing and stretch only its wind-up. Below 0.15 s, start at the contact. If the server refuses the break, finish the recovery and fade; never rewind.

At ten blocks a viewer reads a swing from the chest and the pause at the top, not from the hand. Chest turns of 8 to 12° each way and a hold of 15 to 20 % of the period are *proposed*.

### Joints, lean and hanging parts are cheap, but come later

Elbows and knees show a notch: the present overlap hides bends of up to about 28° (*computed*), while the sprint bends elbows to 80° and knees to 90°. The cheapest full cure is **a small cube at each joint that turns by half the angle**. Smooth Player Animations deforms its geometry instead ([changelog](https://modrinth.com/mod/smoothplayeranimations/versions)); for us that would reach into clothing layers and parts. Bending the torso is a lesser gain at a higher price, since the torso, its clothes and every clip would be split.

Lean comes from the smoothed change of speed: at most 8° forward or back and 10° sideways (*proposed*). Landing is an added layer whose strength follows the speed of the fall, so that going down stairs stays calm; FA: Player Extension had to fix exactly that case ([changelog](https://modrinth.com/resourcepack/fa-player-extension/versions)). Hair, cape and lantern are damped springs integrated at a fixed step, because a naive damper changes with the frame rate ([Spring-It-On](https://theorangeduck.com/page/spring-roll-call)).

## One stack owned by the engine

The community rebuilt "legs from locomotion, arms from the action" several times, because each mod wrote whole poses. If the engine owns the composition, a pack can add clips but can never break the stacking.

| Order | Layer | Who fills it | Bones |
|---|---|---|---|
| 0 | Rest pose | the model | all, **every frame** |
| 1 | Locomotion | pack clips in named slots | all |
| 2 | Hold, one per hand | pack, by item | arms, with a weight |
| 3 | Emote | pack | whole body or upper body |
| 4 | Action: mine, use, place, eat, attack | pack, by item | arms, plus a chest addition |
| 5 | Additions: breath, landing, hurt | pack clips, stored as differences | any |
| 6 | Look, lean, aim of the acting arm | engine code, pack parameters | chest, head, arm |
| 7 | Springs | engine code, pack parameters | hair, cape, hanging items |

A higher layer wins on the bones it keys, in proportion to its weight. Starting from the rest pose each frame removes a whole family of bugs. Bevy leaves a bone that no clip touches at its last value, which is why our generator pads every clip today (`complete()` in `clips.py`). Smooth Player Animations shows the same symptom, a head left turned after an item animation ([issue 40](https://github.com/jayku5249-dot/SmoothPlayerAnimations/issues/40)).

### Why not Bevy's graph

In 0.20.1 a blend node takes its weight **from the shared graph asset only**, masks are on or off per bone, and `AnimationTransitions` handles one main animation per character ([lib.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/lib.rs), [graph.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/graph.rs), [transition.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/transition.rs)). Workarounds exist: put locomotion in the graph twice and keep the two copies in step by hand. Each bone also visits every clip *present* in the graph, playing or not ([issue 26841](https://github.com/bevyengine/bevy/issues/26841)). A fix is open but has no release date ([PR 26894](https://github.com/bevyengine/bevy/pull/26894)), and the next Bevy renames these types and moves the schedule ([migration note](https://github.com/bevyengine/bevy/blob/main/_release-content/migration-guides/animation_graph_rename.md)).

*Estimate* for our 11 bones with Bevy's graph, from one reviewer's timings on another machine. It may be 3 to 5 times too high, and it leaves out transform propagation and drawing:

| Characters animated | 1 clip | 8 clips (today) | 60 clips (packs) |
|---|---|---|---|
| 100 | 0.2 ms | 0.3 ms | 1.0 ms |
| 300 | 0.7 ms | 0.9 ms | 2.9 ms |
| 1000 | 2.3 ms | 3.1 ms | 9.5 ms |

**Read this honestly: at 100 characters, speed is not the argument.** A server of 1,000 players does not mean 1,000 animated bodies either. [ADR 0032](../docs/adr/0032-player-interest-management-by-cell-grid.md) shows a player only those within about 128 blocks, and plans a visible cap starting near 64. Even 60 clips in Bevy's graph would then cost about 0.6 ms (*estimate*). The case for our own evaluator is features, tests without an `App`, and independence from Bevy's coming changes. Its price is that blending, fades and marks are ours to write and maintain.

The evaluator itself is small. At load it samples each `.glb` clip into a table of rotations and positions; Bevy offers a public function for that (`AnimationClip::sample_clamped`, checked in the 0.20.1 source). Each frame it fills one pose per character and writes the bones once, before Bevy propagates transforms. The art pipeline does not change. No ready-made crate fits: the one full animation-graph crate has no 0.20 release ([bevy_animation_graph](https://crates.io/crates/bevy_animation_graph)).

Distance tiers (*proposed*): every frame near the camera; no springs beyond 24 blocks; one update every 2 to 4 frames further out, staggered; no idle details beyond 48; clocks only when off screen. Veloren uses the same idea, with staggered updates beyond about 100 units ([source](https://docs.veloren.net/src/veloren_voxygen/scene/figure/mod.rs.html)). Sounds and rules must never depend on a pose that may be skipped.

## Packs write clips and closed rules, never formulas

### Two files, as for blocks and screens

The project already separates what the server must know from what is only seen: [ADR 0022](../docs/adr/0022-block-appearance.md) for blocks, [ADR 0071](../docs/adr/0071-mod-screens-are-free-layouts-in-packs-split-from-a-server-si.md) for screens. Animations follow it. This corrects the notes' sketch, which mixed both in one folder.

| | Rule file | Look file |
|---|---|---|
| Where | `emotes/<name>.ron`, `attacks/<name>.ron` | `assets/animations/`, `assets/emotes/` |
| Content | how long, when it hits, reach, what cancels it | clips, loops, marks, fades, layers, icon |
| Hashed and sent in the snapshot | yes | no |
| Who reads it | server and client | client only |

Locomotion, holds and mining need **no rule file at all**. Changing a walk therefore never moves the content hash or the protocol.

```ron
// PROPOSAL, nothing here exists: assets/animations/player.ron
(
    character: "ns:player",
    clips: {
        "walk":  (file: "walk.glb",  loops: true),
        "swing": (file: "swing.glb", loops: true, marks: {"contact": 0.24}),
        "dig":   (file: "dig.glb",   loops: true, marks: {"contact": 0.30}),
    },
    move: {
        walk:   (clip: "walk", blocks_per_cycle: 2.10, fade_in: 0.15),
        sprint: (clip: "run",  blocks_per_cycle: 2.80, fade_in: 0.15),
    },
    mine: [
        (clip: "swing"),                              // any item
        (clip: "dig", items: class("ns:digger")),     // more precise, so it wins
    ],
    look: (chest_share: 0.4, chest_max: 35, head_max: 60),
)

// PROPOSAL: emotes/wave.ron (rule), then assets/emotes/wave.ron (look)
(lasts: 2.4, body: upper)
(clip: "wave", icon: "wave.png")
```

### Named slots first, conditions second

Smooth Player Animations has the best model for people who write no code: pick a named slot, get its settings filled in, key only the bones you want, export, reload ([guide](https://smooth.n7k2mrelay.xyz/)). We should copy that approach. The engine computes the state (standing, walking, sprinting, sneaking, backward, jumping, falling, swimming, treading, climbing, flying, lying) with the edge cases already tested in `next_anim`. The pack says which clip fills each slot. An empty slot falls back to a neighbour, for example sprint to walk. Item entries are chosen by precision: this item, then its class, then any. [ADR 0023](../docs/adr/0023-item-definition-model.md) already gives tools a `class` and foresees hold classes; choosing by item tag waits for tags on items (roadmap I5).

**There is no expression language.** Bedrock's formulas silently give 0 for a misspelled name ([Emotecraft documentation](https://docs.zigythebird.com/emotecraft/creatingemotes/molang)), and its wiki reports no reasonable limits on loops or sizes ([Bedrock Wiki](https://wiki.bedrock.dev/documentation/advanced-molang)). Where a slot needs to choose, it gets a closed list of conditions joined by `all`, `any` and `not`, plus simple input-to-output curves. ADR 0071 made the same choice for screens. The cost is real: a pack cannot invent a new *kind* of movement state without an engine change. It can add any number of clips, item actions and emotes.

### Several packs, loud errors, bounded files

| Case | Rule |
|---|---|
| A new clip, emote or item entry of its own | always accepted |
| An entry about another pack's item | accepted if the pack depends on it |
| Two entries equally precise for one slot | refused, both files named, unless one pack depends on the other |
| Replacing another pack's entry | needs a dependency; the whole entry is replaced (ADR 0011) |
| Changing a single field | a change file, as planned for bodies |

No comparable engine was found that refuses such conflicts, so creators' reaction to it is untested. Packs added to a world wait for the add-on list of ADR 0072, which is Proposed on other branches and absent from this worktree. Players of a *remote* modded server also need asset transfer (roadmap C5); until then they need the files by hand.

Unknown bone, clip, slot or item: a load error naming the file. A loop whose ends differ, an arm clip that also keys the legs, or an attack clip with no contact mark: a warning. Limits (*proposed*): 32 KiB and 10 s per clip, finite values, increasing times, a bounded offset of `root`, no scaling. Without them a clip could show a player somewhere they are not, or hide them. For scale, Roblox caps emotes at under 10 s and limits how far the body moves ([specifications](https://create.roblox.com/docs/avatar/emotes/specifications)), and Second Life caps clips at 60 s and 250,000 bytes ([limits](https://wiki.secondlife.com/wiki/Limit)).

Creators get a `.bbmodel` template with our skeleton, an item in each hand and one empty clip per slot. The loop mode must be written in RON because Blockbench's glTF export keeps only a clip's name, length and tracks ([gltf.js 5.2.4](https://cdn.jsdelivr.net/gh/JannisX11/blockbench@5.2.4/js/formats/standards/gltf.js)). A report command should print which file fills each slot and which ones lost, to answer "why does my animation not play?".

**Licences.** The three references are All Rights Reserved, Better Combat's public repository included ([LICENSE](https://github.com/ZsoltMolnarrr/BetterCombat/blob/1.21.1/LICENSE)). Ideas may inspire; no clip, file or field layout may be copied. [Player Animation Library](https://github.com/PlayerAnimationLibrary/PlayerAnimationLibrary) (MIT) and [Emotecraft](https://github.com/KosmX/emotes) (GPL-3.0) can be studied. This is a reading of published terms, not legal advice.

## Little crosses the network, and the server keeps the last word

Most of the picture can be derived from what clients already receive: speed, ground contact, held movement keys, body and posture (checked in `protocol.rs`). Three gaps remain for **other** players.

| Gap (checked) | Consequence | Cure |
|---|---|---|
| Remote players jump from one replicated position to the next, 30 times a second at best (`net/players.rs`) | However good the clips, others look jerky, and a lean computed from their speed shakes | Interpolate remote players **before** polishing their animation |
| Heading reaches only the server, and pitch is never sent | Nobody sees where another player looks | Pitch in the input; a replicated `Look { yaw, pitch }` in two bytes |
| Mining is a message to the server, which tells no one. **There is also no message for "I stopped"** | Others see no mining, and the server could not end the swing | A replicated action, a stop message, and a time limit in case it never comes |

None of the three notes placed the first gap in the build order, and none saw the missing stop message.

**The action is a state, not an event.** One component says which action, when it started, and a counter that changes at each play, so the same action twice is still seen twice. Unreal's ability system does this ([Epic](https://dev.epicgames.com/documentation/unreal-engine/API/Plugins/GameplayAbilities/FGameplayAbilityRepAnimMontage)). A player who arrives late computes the elapsed time and joins the dance in step; a lost packet repairs itself. Mining also carries its length in ticks, an addition of this report, so that a viewer can fit the swing. Clips, sounds and particles start from a per-frame comparison with that component, never from the fixed tick, which a rollback replays.

The server treats all of this as intent. Any look angle is valid. An emote must exist, be allowed, respect a rate limit and suit the player's state; moving, acting or being hit ends it. No client ever sends a clip time, a speed or a pose. An emote moves the drawing only, never the box, the eyes or the reach.

*Estimates* of the extra bytes per receiving client, with component headers assumed at 1 byte and never measured:

| | 99 players in view | 999 in view |
|---|---|---|
| Movement today (earlier estimate) | about 75 KB/s | about 750 KB/s |
| Look at 10 updates/s | about 3 KB/s | about 30 KB/s |
| Look at 30 updates/s | about 9 KB/s | about 90 KB/s |
| Actions, one per second each | about 4 KB/s | about 40 KB/s |

Animation adds some 10 % to movement at 10 looks per second. The lever for crowds remains ADR 0032's distance bands and visible cap. The server animates nothing, so its cost follows active players, as INV-30 requires.

### Attacks: draw at once, prove later

Better Combat needs its clip's tipping point and a separate number to match "exactly", aligned by hand ([guide](https://github.com/ZsoltMolnarrr/BetterCombat/blob/1.21.1/animations/README.md)), and a mismatch became a bug report ([issue 588](https://github.com/ZsoltMolnarrr/BetterCombat/issues/588)). With the two-file rule nobody aligns anything: the attack file says `hit_at`, the clip says where its contact is, and the engine stretches one onto the other.

On a click, the client plays the wind-up and the strike immediately. **Everything that proves a hit waits for the server**: the freeze, the impact sound, the victim's reaction. Halo: Reach settled its grenade throw in this way, playing the throw at once and showing the grenade only when the host agreed ([session summary](http://blog.wolfire.com/2011/03/GDC-Session-Summary-Halo-networking), a second-hand account). A wind-up of 0.12 to 0.15 s for a light attack (*proposed*) hides much of a normal round trip. Any hit freeze is visual, at most 0.12 s (*proposed*), and never stops movement; Smash's director warns that long freezes in a free-for-all expose the frozen pair to a third player ([translation](https://sourcegaming.info/2015/11/11/thoughts-on-hitstop-sakurais-famitsu-column-vol-490-1/)). How the server rewinds moving targets, and how far, was not researched and belongs to the combat ADR.

### First person needs its own poses

The player's own model is hidden in first person today (checked), so nothing described so far is visible there. Reusing third-person clips directly caused reports of the player's own head in view ([issue 559](https://github.com/ZsoltMolnarrr/BetterCombat/issues/559)). First-person hands should share the timing and marks but have their own poses. The camera never follows a bone, and bob and shake get sliders down to zero, as Xbox's guideline asks ([XAG 117](https://learn.microsoft.com/en-us/gaming/accessibility/xbox-accessibility-guidelines/117)).

## What this touches in accepted decisions

Nothing proposed contradicts an accepted decision. Several are extended, and the animation ADR must say so.

| Decision | Effect |
|---|---|
| ADR 0043 (characters) | Bone and anchor names stay. Joint cubes add secondary bones and change the generated model and perhaps the skin layout: **an amendment**. |
| ADR 0012 (snapshot) | Emotes, then attacks, join the hashed content: a new `CONTENT_HASH_VERSION`, a protocol bump and a golden for the owner's review. Server-only fields such as damage are never sent, as for items. |
| ADR 0055 (bodies, still Proposed) | Its refusal of conflicting fields is reused. Postures drive the lying, sneaking and flying slots. |
| ADR 0011, ADR 0039 | Used as written. Slots and layers name mechanisms, never game things, so `engine-names` keeps passing. |
| ADR 0013 | Superseded by ADR 0050: a mod's Luau script runs on the server and may later start an emote or an action through a checked command. No animation code reaches a client (INV-17). |
| INV-01, INV-02, INV-05, INV-22 | The server decides hits. Animation stays out of `game_sim`. Artistic values live in packs; comfort and performance settings live in `client.ron`. |

## What remains unverified

**In the project.** Nothing was compiled or timed. The evaluator's speed is unknown, and no public benchmark covers rigid characters with a dozen bones. How lightyear 0.31 orders interpolated positions against a component that is not interpolated was read, not run. Whether the drawn model follows a body's size was not checked. The skin layout's room for joint cubes was not examined.

**In the evidence.** All blend times, angles, spring values and distance tiers are proposed. The one controlled study of blend length used recorded motion without player input; its best lengths ran from 0.17 to 1.17 s, an upper bound for a game ([Wang and Bodenheimer](https://eecs.vuse.vanderbilt.edu/People/bobbyb/pubs/sca2004wb.pdf)). A threshold of 21 mm for noticing foot sliding exists for realistic characters *[summary only]* ([study](https://diglib.eg.org/items/74844741-a900-4f91-886f-b89bf331cf98/full)); on blocky ones it is surely larger, by an unknown amount. That Better Combat's client finds the targets is inferred from its changelog, not read in its source. Issue trackers over-represent bugs, so whether players find such animation "too bouncy" is neither confirmed nor excluded.

## Recommendation

**Build the layer stack in the engine, on our own evaluator, and open the pack format only once each of its fields does something.** Bodies followed the same rule: no field is parsed before it acts. Start on the local player, where every gain shows without touching the network. Then make other players smooth, and only then let them look and mine. Emotes follow the pack format. Attacks wait for a combat ADR.

The design's main bet is that people who write no code are better served by a short list of named slots than by a flexible language. If creators keep asking for a state the engine does not compute, the answer is a new slot, not a formula. The second bet is that the evaluator stays small; step 2 tests that cheaply, because it must reproduce today's picture before anything is added. The pack format never mentions Bevy, so the evaluator could be swapped later without breaking a pack.

## Decisions left to the owner

| # | Question | Recommended answer |
|---|---|---|
| 1 | Write our own pose evaluator? | **Yes**, unless step 1 shows a problem. Bevy keeps loading the `.glb` files. |
| 2 | Backward and sideways at full speed: turn the hips, or slow the player? | **Turn the hips.** No gameplay change. Bodies already have `backward` and `sideways` if you want slower movement later. |
| 3 | Close elbows and knees with a joint cube? | **Yes**, judged on a review sheet before it ships. |
| 4 | A torso that bends? | **Not now.** Reserve the bone name `chest`, so that no pack takes it. |
| 5 | Smooth remote players before animating them further? | **Yes.** They will be shown slightly in the past; the delay is chosen in play. |
| 6 | How often is a look sent? | **10 times a second**, smoothed on arrival, less with distance. |
| 7 | Which tool do others see before the inventory exists? | **The one the client claims while mining**, as the server already accepts it. The inventory (I3) then becomes the source. |
| 8 | Emotes: a server's packs only, or players' own clips too? | **Packs only.** Players' clips come later, off by default, with a size limit, a permission, muting and reporting. Emotecraft sends each custom emote in full, up to 1 MB ([documentation](https://docs.zigythebird.com/emotecraft/creatingemotes/)). |
| 9 | Two files per emote and attack? | **Yes**, as for blocks and screens. |
| 10 | Refuse two packs that fill the same slot equally? | **Yes**, the rule you chose for bodies. |
| 11 | First-person hands in this work? | **Yes, as its own step** after held items, camera bob at 0 by default. |
| 12 | Bring asset transfer (C5) forward? | **Not for this work**, but before inviting players to a modded server. |

## Steps, in order

Each step is one change with its own gate. "Own" means the local player in third person. Every check includes a screenshot or a short capture for the owner's eye.

| # | Step | What the owner sees | How it is checked |
|---|---|---|---|
| 1 | ADR, `docs/specs/animations.md`, glossary ("pose" already names moving block parts), and a baseline: 100, 300 and 1,000 characters with 8 and 60 clips | A document to accept and a table of times | Recorded on the reference machine. If our evaluator later costs more than this baseline, decision 1 is reopened |
| 2 | Our evaluator plays today's eight clips | **Nothing changes** | Each clip's pose equals Bevy's within a tolerance; same timing scene; same pose at 20 and 240 frames per second |
| 3 | Layers, fades and masks, still in code; breath; the `break` swing on the own player | The character mines while walking, with a visible chest | The last contact falls on the break tick for many break times; switching a layer off mid-play leaves no trace |
| 4 | Head, chest and hips on the own player; backward and sideways legs | Looks around without moving the feet; no longer turns around to walk back | Tests straight up and down, at 180°, and with a fast camera; no flicker near 90° |
| 5 | Rebuilt walk and sprint, a sneak, phase by distance | Feet hold the ground; sneaking looks like sneaking | The foot test, on every gait and on the two trial bodies `nimble` and `small` |
| 6 | Joint cubes at elbows and knees | No notch when sprinting | Review sheet at 0, 45 and 90°; the generator's layout checks |
| 7 | Lean, landing by fall speed, stop; lying, climbing and flying slots | Weight on starts and stops; the swimmer lies down | Stairs taken quickly stay calm; a teleport and a respawn leave no lean |
| 8 | Remote players interpolated | Others move smoothly | Two clients under latency and loss; a teleport does not slide |
| 9 | One protocol bump: pitch, `Look`, the action component, "stopped mining" | Others look, turn and mine | Goldens reviewed; late arrival, lost packet, same action twice, a client that never says stop; `server-authority-review` |
| 10 | The pack format opens: slots, item classes, `look` and lean parameters, limits, conflicts, report, template, reload | Editing a clip and seeing it in the game without a restart | One refusal test per rule; the survival pack written in the format; a second small pack changing one tool |
| 11 | Held items and holds; place, use, eat | A tool and a light in hand, each held its own way | `reviewer` for the held item; needs item models we may redistribute, since the purchased pack may not enter the repository |
| 12 | Springs: hair, cape, hanging items | Hair and lantern swing and settle | Same motion at 20 and 240 frames per second; a clamp test for each part |
| 13 | Emotes: rule and look files, an intent, a wheel | A wave chosen on a wheel, seen by others | Unknown, forbidden, too frequent and wrong-state emotes refused; a late arrival joins in step |
| 14 | First-person hands, comfort sliders, simpler animations for other players | One's own arms and tool in first person | Every slider at 0 stops the motion; nothing changes for others |
| 15 | After a combat ADR: attack sequences | A light combo drawn at once, its impact when the server agrees | The contact is drawn on the server's tick; a miss shows no impact; latency tests; an extra strike or a forged target refused |
| 16 | Only if still wanted: bending torso, feet on uneven ground, a hand reaching the door | Polish | The owner's choice, step by step |

Steps 2 to 7 change neither the protocol nor the saves. Steps 9 and 13 carry the only planned wire changes before combat, unless step 8 shows that interpolation needs one. If the owner wants to stop early, **step 5 already delivers most of what was asked for on one's own character, and step 9 delivers it for everyone else**.
