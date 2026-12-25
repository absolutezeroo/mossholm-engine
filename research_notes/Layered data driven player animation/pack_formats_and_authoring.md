# Pack formats and authoring for player animations

All pages were read on 2026-12-25. Download counts and "updated" dates come from the Modrinth API that day. "Search snippet" marks a page seen only through a search summary, not opened. For the All Rights Reserved projects only public pages, READMEs, guides and changelogs were read: no source, clip or data file of theirs was opened.

## 1. What do the three references do, and what do people like in them?

### Takeaway
The three share one look: every state has its own clip, everything blends, and legs keep walking while arms act. They differ in how they are authored: a Blender add-on with named slots (Smooth Player Animations), formulas per bone (Fresh Animations), and data files per weapon with presets (Better Combat). Only Better Combat touches gameplay; its client finds the targets and the server only checks them, which is not a model for an authoritative server.

### Cited Findings

**Smooth Player Animations (SPA)**
- Client only (server "unsupported"), All Rights Reserved, no source link, updated 2026-11-10, 149,549 downloads, Minecraft 1.20.1 to 26.3 — [Modrinth API](https://api.modrinth.com/v2/project/smoothplayeranimations)
- Animates walking, sprinting, sneaking, jumping, landing, swimming, crawling, climbing, riding, flying, "and they flow into each other". Feet move at the real speed so they do not slide; head and upper body follow the look; the body leans when starting, stopping, turning — [Modrinth page](https://modrinth.com/mod/smoothplayeranimations)
- Elbows, knees and spine bend; skin, armour and cape bend along. Two-strike sword combo, weapons drawn from the shoulder and items from the waist, separate swings for pickaxe, axe, shovel; cape and lantern physics — [Modrinth page](https://modrinth.com/mod/smoothplayeranimations)
- Player control: every animation can be turned off alone, and the player picks which animation any item uses, items of other mods included — [Modrinth page](https://modrinth.com/mod/smoothplayeranimations)
- Two engines: its own bending model, or "CEM engine on", where Fresh Animations plays the movement and SPA adds only hand actions, item holds and physics on top — [Modrinth page](https://modrinth.com/mod/smoothplayeranimations)
- **How a player makes their own** — [SPA Animation Guide](https://smooth.n7k2mrelay.xyz/):
  - Blender 5.0+ and an add-on (4.4.0); one click imports the standard rig with model and skin.
  - The creator picks *which game animation to make* from a list; "its frames, looping, keyed parts and export name are set for you".
  - Entries marked "Slot" (drawing a bow, for one) are animations the mod does not ship: "make one and the game plays it".
  - An existing clip can be imported, then "Copy and edit". Leg IK keeps the feet planted while the body lowers.
  - Export goes straight into a resource pack folder; `F3 + T` reloads in game. The exported clip replaces the one of the same name.
  - "Only keyed bones are exported; everything else keeps playing as before."
  - The guide ends with a "Nothing changed in game?" section: wrong engine setting, pack not enabled, no reload.
- Versions before 2.0 used KelvinsBetterPlayerAnimations (MIT); all since are stated original — [Modrinth page](https://modrinth.com/mod/smoothplayeranimations)

**Fresh Animations: Player Extension (FA:PE)**
- Resource pack, All Rights Reserved, updated 2026-06-14, 5,917,072 downloads, needs Entity Model Features (EMF) and Entity Texture Features — [Modrinth API](https://api.modrinth.com/v2/project/fa-player-extension)
- Lists as improved: idle, head, run, sprint, swim, sneak, prone, ride, glide, attack, "smooth transitions between animations when items are equipped or used". Added: slow walk, crawl, climb, wade, jump/fall/land, tread water, sleep, first-person hands, cape, backwards and strafing variants, tilting/leaning. Experimental: shield, item switch, eating, torch and lantern holding, hurt — [Modrinth page](https://modrinth.com/resourcepack/fa-player-extension)
- **Format behind it (OptiFine CEM, which EMF reads)**: each bone variable (`tx..sz`, `visible`) is assigned one expression, "evaluated every time the model is rendered" — [OptiFine cem_animation.txt](https://github.com/sp614x/optifine/blob/master/OptiFineDoc/doc/cem_animation.txt)
  - Inputs: `limb_swing`, `limb_speed`, `head_yaw`, `head_pitch`, `swing_progress`, `hurt_time`, `is_in_water`, `is_on_ground`, `is_riding`… Functions: sin, clamp, lerp, `if`, `random`.
  - Per-entity variables `var.x` persist between frames, so smoothing and state machines are written by hand. The documentation's own example is a counter that rises in water and falls out of it, using `frame_time`.
  - `print(id, n, x)` is the documented debugging tool.
  - No keyframe, layer, priority or state concept appears in this document.

**Better Combat**
- Client and server both required, updated 2026-09-17, 18,213,421 downloads — [Modrinth API](https://api.modrinth.com/v2/project/better-combat)
- Goal "easy, spectacular and fun": combos whose attacks each differ, upswing before the hit "for natural look and feel", "no more pixel hunting", several enemies per strike, alternating dual wielding, two-handed weapons that ignore the off hand, slower movement while attacking, feint (cancel during upswing), hold to attack — [README](https://github.com/ZsoltMolnarrr/BetterCombat)
- **Data**: `data/<mod>/weapon_attributes/<item>.json`, one file per item, "just by creating data files". Describes how the weapon is held (two-handed, idle pose), attack range, and the list of attacks (the combo). Each attack has damage, hitbox, conditions, animation, sounds — [README](https://github.com/ZsoltMolnarrr/BetterCombat)
- **Presets**: `{"parent": "bettercombat:claymore"}` is a complete file. Parent chains have any length; the child overrides fields. The `attacks` list merges by position: the README overrides `angle` of the 1st and `damageMultiplier` of the 2nd — [README](https://github.com/ZsoltMolnarrr/BetterCombat)
- **Fallback**: a regular expression on item ids assigns presets to weapons without a file; it can never override a data file — [README](https://github.com/ZsoltMolnarrr/BetterCombat)
- Named closed conditions: `NO_OFFHAND_ITEM`, `OFF_HAND_SHIELD` (1.4.0), `MOUNTED` (1.7.1). 2.3.0 adds `range_multiplier` and `movement_speed_multiplier` per attack — [CHANGELOG](https://github.com/ZsoltMolnarrr/BetterCombat/blob/1.21.1/CHANGELOG.md)
- A weapon whose conditions left it with zero attacks crashed the game (#472, fixed) — [CHANGELOG](https://github.com/ZsoltMolnarrr/BetterCombat/blob/1.21.1/CHANGELOG.md)
- **Clip against timing**: the clip is stretched to the weapon's cooldown. Recommended anatomy (20 ticks): upswing 0–50%, tipping point at 60%, end of hit 70%, downwind to 100%. It looks right only when the tipping point and the `upswing` number "are exactly matching", which the author aligns by hand — [Animation guide](https://github.com/ZsoltMolnarrr/BetterCombat/blob/1.21.1/animations/README.md)
- Upswing went from 50% to 25% of the cooldown in 1.5.1, "attacks are faster to initiate" (server setting) — [CHANGELOG](https://github.com/ZsoltMolnarrr/BetterCombat/blob/1.21.1/CHANGELOG.md)
- **Who decides the hit**: swing collision is an oriented box plus separating-axis test ([README](https://github.com/ZsoltMolnarrr/BetterCombat)). The changelog has "Improve server side distance check, against cheats (configurable)" (1.8.7), "serverside checking of entity relations", and raycasting in the "target finder logic" — [CHANGELOG](https://github.com/ZsoltMolnarrr/BetterCombat/blob/1.21.1/CHANGELOG.md)
- Weapon attributes and server config are sent to clients while connecting (since 1.9.0) — [CHANGELOG](https://github.com/ZsoltMolnarrr/BetterCombat/blob/1.21.1/CHANGELOG.md)

### Inferences
- The common pleasure is continuity (transitions, start/stop lean, feet matching speed) and hands that visibly do the right thing for the held item, more than any single clip.
- SPA's guide is the best authoring model found for people who write no code: choose a named slot, get its settings filled in, key only what you want to change, one-button export, reload.
- Better Combat's reach comes from presets: most compatibility files are one line.
- The changelog wording implies the client finds targets and the server validates distance and relations. This was not checked in the source (All Rights Reserved). For this engine: the server computes the hit from the attack's data; the client only draws.
- Two numbers that must match by hand (`upswing` and the clip's tipping point) are a design flaw to avoid.

### Gaps
- No review text or poll was collected: "what people like" is inferred from feature lists, download counts and compatibility requests.
- Better Combat's full field list lives in its source and preset files, not read on purpose. Exact field names beyond those quoted are unknown here.
- One datapack author reports that the directory and part of the JSON changed on 1.21.1 (search snippet, not opened).

## 2. The libraries behind them: formats, layers, priorities, conflicts

### Takeaway
The ecosystem converged on the Bedrock/Blockbench `.animation.json` and on per-bone override by priority number. Conflicts remain between *systems* (expression packs against keyframe layers) and wherever two authors write the same bone without a shared convention.

### Cited Findings

**playerAnimator, then Player Animation Library (PAL)**
- playerAnimator (MIT) is marked "NO-LONGER-UPDATED"; its author sends users to PAL — [README](https://github.com/KosmX/minecraftPlayerAnimator)
- PAL (MIT) reads Blender and Blockbench JSON (GeckoLib and Bedrock format), supports Molang, effect keyframes, custom pivots and bones; 1.3.1 released 2026-12-15 — [repository](https://github.com/PlayerAnimationLibrary/PlayerAnimationLibrary)
- **Priority is a number with a documented convention**: 0–10 idle poses, walking, running; 1000 cosmetic (emotes); 1500+ important gameplay — [PAL: play animations](https://docs.zigythebird.com/pal/gettingstarted/how_to_play_animations)
- Loop types: file default, once, loop, hold last frame, play N times, wait; clips chain (draw, wait, hold) — [PAL: play animations](https://docs.zigythebird.com/pal/gettingstarted/how_to_play_animations)
- Per-axis switches let a clip "leave an axis untouched instead of forcing it to zero" — [PAL: bones](https://docs.zigythebird.com/pal/features/bones)
- Fixed bone set: head, body (whole player), torso, arms, legs, right/left item, cape, elytra. `body` against `torso` needs an explicit warning, and older files need renaming — [PAL: bones](https://docs.zigythebird.com/pal/features/bones)
- Modifiers on a layer: fade, speed, adjustment, mirror, *mirror if left-handed*, first-person offset — [PAL: modifiers](https://docs.zigythebird.com/pal/features/modifiers)
- Effect keyframes (sound, particle, custom instruction) fire once per playthrough; only sounds are played automatically — [PAL: keyframe events](https://docs.zigythebird.com/pal/features/keyframe_events)
- First person draws parts of the third-person model, with switches per arm, item and armour — [PAL: first person](https://docs.zigythebird.com/pal/features/first_person)
- Porting required changing units and flipping several axes per bone "for consistency with how they work in Blockbench" — [PAL: porting](https://docs.zigythebird.com/pal/gettingstarted/how_to_port_from_player_animator)

**GeckoLib** (MIT, 5.6)
- One controller plays one clip; add a controller for each thing that can happen at once — [Controllers](https://wiki.geckolib.com/docs/geckolib5_6/concepts/animation/controller/overview)
- Default conflict rule: a later controller *overwrites* the same bone and transform; a controller may be marked additive (45° + 90° = 135°) — [Multiple controllers](https://wiki.geckolib.com/docs/geckolib5_6/concepts/animation/controller/ordering)

**Emotecraft** (repository GPL-3.0; Modrinth says GPL-3.0-or-later; 8,408,046 downloads)
- Two generations of JSON: an old one with an `emote` object (numbers only) and the Blockbench one with a `player_animation_library` block for name, description, author — [Blockbench page](https://docs.zigythebird.com/emotecraft/creatingemotes/blockbench), [Molang page](https://docs.zigythebird.com/emotecraft/creatingemotes/molang)
- `beginTick`/`endTick` fade from and to the default pose. Trap: "Blockbench automatically generates a keyframe at second 0 which will cause `beginTick` not to work! You must remove it manually." — [Fades](https://docs.zigythebird.com/emotecraft/creatingemotes/fades)
- `loopTick` loops back to a point after an intro; despite its name it is in seconds — [Looping](https://docs.zigythebird.com/emotecraft/creatingemotes/looping)

**Punchy!** (All Rights Reserved, 8,301,346 downloads, first person; Punchy! Moves for third person)
- Item id → list of entries, each with a closed `type`: `attack` (up to 3 variants plus critical), `mining_v2`, `eating`, `drinking` (each `start`/`looping`/`end`), `useItem`, `hand_in`, `hand_out`, `inspect`, `idle`… — [Tuning wiki](https://github.com/punchy-guys/punchy-wiki/wiki/Specific-Animation-&-More-Tuning-System-EN-US)
- `_left`/`_right` name suffixes choose the hand; an unknown clip falls back to the default logic — [Tuning wiki](https://github.com/punchy-guys/punchy-wiki/wiki/Specific-Animation-&-More-Tuning-System-EN-US)
- **Between packs, clips merge by name and the later file wins** — [Tuning wiki](https://github.com/punchy-guys/punchy-wiki/wiki/Specific-Animation-&-More-Tuning-System-EN-US)
- Punchy! Moves "ships without animations: they come from resource packs" — [Modrinth](https://modrinth.com/mod/punchymoves)

**Documented conflicts**
- Better Combat with FA:PE: issue opened 2026-01-16, closed 2026-01-26. The maintainer: "As Better Combat is merely a user of the PlayerAnimator library, there is zero action I can take." Users then hand-edited FA:PE to remove its attack and bow clips, with mixed results (stiff arms, offset limbs) — [Issue #565](https://github.com/ZsoltMolnarrr/BetterCombat/issues/565)
- A dedicated bridge mod (GPL-3.0-only, 53,667 downloads) fixes it by splitting the body: "Body and legs keep their EMF animations during attacks; only arms switch to Better Combat", with a smooth hand-off "no single-frame snap" — [EMF Compat: Better Combat](https://modrinth.com/mod/emf-compat-better-combat)
- Another (MIT, updated 2026-10-29) covers Better Combat, spells, paragliders and Carry On; first person stays unresolved there — [Entity Player Compat](https://www.curseforge.com/minecraft/mc-mods/entity-player-compat)
- SPA works with PAL/playerAnimator mods by the same rule: "the parts they move show their animation, the rest keeps this mod's" — [Modrinth page](https://modrinth.com/mod/smoothplayeranimations)
- Better Combat needed special cases for ladders, elytra, swimming, item use and spell casting with two-handed idle poses — [CHANGELOG](https://github.com/ZsoltMolnarrr/BetterCombat/blob/1.21.1/CHANGELOG.md)

### Inferences
- Per-bone ownership ("legs from locomotion, arms from the action") is what the community rebuilt by hand several times. It should be the engine's built-in rule.
- Free priority numbers work only through a convention nobody enforces. A closed list of named layers carries the same information and can be validated.
- A held pose needs a declared list of states that suppress it (climbing, swimming, using an item): each was found as a bug in Better Combat.
- Mirroring for left-handed players belongs in the engine, not in duplicate clips.

### Gaps
- GeckoLib's transition and trigger details were not needed and not read in depth.
- PAL's exact mixing arithmetic between two layers at partial weight was not found in its documentation.

## 3. Bedrock animation controllers and Molang: value, complaints, cost, alternatives

### Takeaway
The state machine with timed cross-fades is easy to teach and works. The expression language is where creators fail silently, where dialects diverge, and where the untrusted-input risk sits. Speed-to-blend mapping, the main honest use of expressions, can be a typed remap curve.

### Cited Findings
- A controller holds states; each state lists clips, each with an optional blend expression, and ordered transitions. One transition per frame; `blend_transition` is a plain lerp over a time — [Microsoft: controllers](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/animationsreference/examples/animationcontroller) (updated 2026-06-22)
- A state can remap an input through a piecewise curve (`input`, `remap_curve` of any number of points) and use it as the blend weight — [Microsoft: controllers](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/animationsreference/examples/animationcontroller)
- Clips are added channel by channel, in list order, from the default pose each frame; `override_previous_animation` exists as an escape — [Microsoft: overview](https://learn.microsoft.com/en-us/minecraft/creator/documents/animations/animationsoverview), [controllers](https://learn.microsoft.com/en-us/minecraft/creator/reference/content/animationsreference/examples/animationcontroller)
- The walk clip advances with *distance moved*, not time (`anim_time_update: query.modified_distance_moved`) — [Microsoft: overview](https://learn.microsoft.com/en-us/minecraft/creator/documents/animations/animationsoverview)
- "Bones that don't exist in the targeted geometry can be animated (missing bones are ignored)" — [Microsoft: overview](https://learn.microsoft.com/en-us/minecraft/creator/documents/animations/animationsoverview)
- Three places must agree before anything plays: the clip file, the controller file, and the entity file that names and runs it — [Bedrock Wiki](https://wiki.bedrock.dev/animation-controllers/animation-controllers-intro)

**Complaints and traps**
- Maths animations "can be quite complicated and difficult to understand… a specialized alternative to using key-frames, not a total replacement" — [Bedrock Wiki](https://wiki.bedrock.dev/visuals/math-based-animations)
- "A misspelled query is silently `0`. Nothing warns you — the bone just sits there." — [Emotecraft Molang page](https://docs.zigythebird.com/emotecraft/creatingemotes/molang)
- Blockbench cannot preview many queries, "due to missing game-context"; authors type fake values — [Bedrock Wiki](https://wiki.bedrock.dev/visuals/math-based-animations)
- **Dialects diverge**: GeckoLib accepts `%` ([GeckoLib](https://wiki.geckolib.com/docs/geckolib5_6/concepts/animation/molang)); PAL has no `%` ([PAL](https://docs.zigythebird.com/pal/molang)). A multi-statement expression without `return` gives its last value in PAL and `0` in Bedrock ([PAL](https://docs.zigythebird.com/pal/molang)).
- Even a dedicated library computed `-math.sin(90) * 30` as `0` instead of `-30` until a fork fixed it — [Why mochafloats](https://docs.zigythebird.com/mochafloats/why_mochafloats)
- Replacing the player's entity file breaks other features: bug report titles say skins revert to Steve and capes vanish (search snippet, page not readable) — [MCPE-74493](https://bugs.mojang.com/browse/MCPE-74493)

**Cost and risk**
- "Molang showed no reasonable limits to any language functionality": loop counts, string lengths and collection sizes "were observed to hold in very unreasonable situations" — [Bedrock Wiki: advanced Molang](https://wiki.bedrock.dev/documentation/advanced-molang)
- The language has assignment, `loop`, `for_each`, arrays and persistent variables; NaN and infinity propagate, and PAL must turn them into 0 at the end — [PAL Molang](https://docs.zigythebird.com/pal/molang)
- One small expression costs 157 ns interpreted (248 ns in the original library), author's own benchmark — [Why mochafloats](https://docs.zigythebird.com/mochafloats/why_mochafloats)

**Closed alternatives in use**
- Vintage Story: `triggeredBy { onControls: ["dead"], matchExact, defaultAnim }`, a closed list of entity activities — [AnimationTrigger](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.API.Common.AnimationTrigger.html)
- Epic Fight: a `variations` list of condition + predicate, with a default block when none matches — [Epic Fight docs](https://epicfight-docs.readthedocs.io/Guides/Weapons/page4/)
- Hytale describes non-player behaviour with typed JSON sensors (`{"Type": "Player", "Range": 8}`) and first-match order — [Hytale Modding](https://hytalemodding.dev/llms-full.txt)

### Inferences
- Estimate, not a measurement: 1,000 characters × 20 bones × 3 channels × 157 ns ≈ 9 ms per frame of expressions, on one core. Baked keyframes sampled in batches avoid it.
- **Recommendation: no expression language.** Offer (a) typed inputs read from replicated state, (b) closed conditions joined by `all`/`any`/`not` with a depth limit, (c) one-input remap curves for weight and speed, (d) engine-made procedural parts with parameters (look, lean, breathing, foot planting). This also matches the repository's ADR 0071, which refuses an expression language for screens.
- Every unknown name (bone, clip, input, state) must be a load error naming the file. Bedrock's silent ignore is the behaviour to avoid.
- Playback by distance for walking is worth a dedicated field (`advance: distance`, with blocks per cycle).

### Gaps
- No figure was found for how often creators abandon Molang; the complaints come from documentation warnings, not a survey.

## 4. Lessons from Hytale, Luanti, Roblox, Vintage Story, VRChat and Resonite

### Takeaway
Every mature system ends with a small fixed list of layers and a per-bone rule. Roblox's is the clearest to specify; Hytale's delivery model is the closest to this engine; VRChat shows that every limit needs a fallback.

### Cited Findings

**Roblox**
- Seven priorities, highest first: Action4, Action3, Action2, Action, Movement, Idle, Core. Default animations play at Core so any game overrides them — [AnimationPriority](https://create.roblox.com/docs/reference/engine/enums/AnimationPriority)
- Exact rule: per joint, tracks are taken from high to low priority until their weights sum to 1.0, then evaluation stops; equal priorities blend in proportion to weight — [AnimationPriority](https://create.roblox.com/docs/reference/engine/enums/AnimationPriority)
- The Animate script exposes named states (run, walk, jump, idle ×2, fall, swim, swim idle, climb) whose clip is replaced by id; several clips for one state are drawn at random by weight — [Using animations](https://create.roblox.com/docs/animation/using)
- Named markers in a clip can be listened to ("KickEnd") — [Using animations](https://create.roblox.com/docs/animation/using)
- A replacement for a default clip works only if its last keyframe is renamed "End", an "IMPORTANT" manual step — [Animation Editor](https://create.roblox.com/docs/animation/editor)
- Animation packs: a complete set of 8–9 clips for seven states, each 10 s or shorter, all looping except Jump — [Animation packs](https://create.roblox.com/docs/avatar/animation-packs)

**Hytale** (early access in 2026)
- Official Blockbench plugin for `.blockymodel`/`.blockyanim`: visibility and UV-offset keyframes, quaternion interpolation, loop wrapping, first-person view with a built-in player, preview scene, reload of attachments; at most 255 nodes per model — [plugin page](https://cdn.jsdelivr.net/gh/JannisX11/blockbench-plugins@master/plugins/hytale_plugin/about.md)
- Animations play on closed **slots** `Status`, `Action`, `Face` — [Hytale Modding, NPC reference](https://hytalemodding.dev/llms-full.txt)
- An interaction may name an `ItemPlayerAnimations` set used while it runs — [Hytale Modding](https://hytalemodding.dev/en/docs/server/interaction-reference). An item names its set with `PlayerAnimationsId` (search snippet; the page returned 404) — [community docs](https://nevesb.github.io/hytale-modding-docs/reference/item-system/item-definitions)
- **Emote file**: four fields, `Animation`, `Name`, `Icon`, `IsLooping`, plus a clip and a PNG at fixed paths; it then appears on the wheel. Third-party guide of 2026-02-26, for the pre-release — [Nerdschalk](https://nerdschalk.com/hytales-emote-wheel-hits-pre-release-how-to-access-and-use-emotes-and-mod-your-own-emotes/)
- Delivery: "When a player joins a server, they will automatically receive any missing assets" (the question listed animations); client mods probably not supported (2025-11-26) — [CurseForge interview](https://blog.curseforge.com/hytale-faq-answered-by-simon-and-slikey-from-hypixel-studios/)

**Vintage Story**
- Each animation has weight, blend mode (`Add`, `Average`, `AddAverage`), **weight and blend mode per bone**, ease-in/out speed, `MulWithWalkSpeed`, `SuppressDefaultAnimation`, sounds, and `ClientSide` (not synced) — [AnimationMetaData](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.API.Common.AnimationMetaData.html)
- `WeightCapFactor` exists because mixing a very high weight with a low bone weight makes the ease-in "unnaturally fast" — [AnimationMetaData](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.API.Common.AnimationMetaData.html)
- Attributes include `damageAtFrame`, `soundAtFrame` and `authorative` — [AnimationMetaData](https://apidocs.vintagestory.at/json-docs/jsondocs/Vintagestory.API.Common.AnimationMetaData.html)
- Items name clips by role: held idle right/left, ready, hit, and hit *combos* as a list, with high and low aim variants — [CollectibleObject](https://apidocs.vintagestory.at/api/Vintagestory.API.Common.CollectibleObject.html)

**Luanti `player_api`**
- One clip at a time from a frame range (`stand`, `walk`, `mine`, `walk_mine`, `lay`, `sit`): walking while mining needs its own combined clip — [game_api](https://github.com/luanti-org/minetest_game/blob/master/game_api.txt)
- A mod that takes over sets a global per-player flag that stops *all* default animation — [game_api](https://github.com/luanti-org/minetest_game/blob/master/game_api.txt)

**VRChat**
- Fixed order Base (locomotion), Additive (breathing), Gesture (masked body parts), Action (full override, weight 0 by default), FX (everything not a bone). Later wins on the same bone — [Playable layers](https://creators.vrchat.com/avatars/playable-layers)
- Limits with ranks: bones 75 to 400 on PC; mobile hides Poor and Very Poor by default. An avatar over the limit is replaced by its *fallback*; excess animators are removed; "Show Avatar" overrides per person — [Performance ranks](https://creators.vrchat.com/avatars/avatar-performance-ranking-system)
- Hard size caps: Android 10 MB download / 40 MB uncompressed, PC 200 / 500 MB — [Size limits](https://creators.vrchat.com/avatars/avatar-size-limits)

**Resonite**
- No animation-specific limit found; the wiki answers "N/A" for avatar performance blocking and leaves culling to worlds (search snippet) — [Guide for VRChat users](https://wiki.resonite.com/Guide_for_VRChat_users)

### Inferences
- Luanti shows the cost of having no layers (a clip per combination, all-or-nothing takeover). The project's present single-clip enum has the same limit.
- Roblox's "fill to 1.0 per joint, from the top" is deterministic, order-free within a layer and easy to test. Vintage Story's free weights needed a corrective parameter.
- A closed layer list for this engine could be: `base`, `posture additions` (additive), `hold`, `action`, `emote`, `face`.
- Copy Hytale's emote file size: four fields is about what a non-programmer completes.

### Gaps
- Hytale's official documentation for `ItemPlayerAnimations` and `.blockyanim` was not found; the community page on client animations returned 404.
- VRChat's synced-parameter budget (often quoted as 256 bits) was not confirmed on an official page here.

## 5. How should two packs that change the same animation compose?

### Takeaway
"Last loaded wins" is universal and is what users complain about. The project's own rule (refuse unless one depends on the other) fits replacement; layers and per-item entries remove most of the need to replace.

### Cited Findings
- Same name replaces: SPA ([guide](https://smooth.n7k2mrelay.xyz/)), Punchy, later file wins ([wiki](https://github.com/punchy-guys/punchy-wiki/wiki/Specific-Animation-&-More-Tuning-System-EN-US)).
- Order-dependent results reach players: a Better Combat add-on warns "Sometimes the load order is wrong, causing the animation to not play properly" — [Malfu Combat Animation](https://modrinth.com/datapack/malfu-combat-animation)
- Two expression packs do not mix: Better Animations (CEM) lists other CEM player packs as "Doesn't work with" — [Better Animations](https://modrinth.com/resourcepack/better-animations)
- Explicit data beats guesses: Better Combat's regex fallback "cannot override data file based assignments" — [README](https://github.com/ZsoltMolnarrr/BetterCombat)
- The project: a pack overrides another's definition only with a hard dependency, whole definition, last in dependency order (ADR 0011). For bodies, two packs setting the same field differently are refused with both files named, unless one depends on the other (ADR 0055). Tags merge as a union (ADR 0040). Local files under `docs/adr/`.

### Inferences
Proposed rules, from most to least common:

| Case | Rule |
|---|---|
| New clip, emote or item entry in the pack's own namespace | Always allowed (union) |
| Another clip for an existing slot under a *narrower* condition (this item, this tag) | Allowed; the more specific wins: item, then tag, then default |
| Two entries of equal specificity for one slot | Refused, both files named, unless one pack depends on the other |
| Variants of one slot meant to be drawn at random | Only through an explicit `variants` list with weights |
| Replacing a clip or rule of another pack | Needs a dependency; whole entry replaced |
| Changing one field (a fade, a speed) | A change file like `body_changes/`, same refusal rule |
| Two layers on the same bone at run time | Not a conflict: higher layer wins per bone |

- Never use pack id order to break a tie, for the reason ADR 0011's amendment gives about tags.
- Merging attack lists by position, as Better Combat does, breaks when the parent inserts an attack. Prefer named attacks.
- A report command that prints, per slot, the winning file and the losers would answer "why does my animation not play?".

### Gaps
- No comparable engine was found that *refuses* such conflicts, so creator reaction to it is untested.

## 6. Emotes: players' own clips or the server's packs?

### Takeaway
Emotecraft proves the demand and shows the price: each emote sent in full, up to 1 MiB, to strangers, with no documented moderation. Platforms that allow uploads (Roblox, Second Life) impose length, size or motion limits, and Roblox adds moderation before publication. Start with emotes from the server's packs.

### Cited Findings
- "Every emote — including custom ones — is sent over the network in full"; proxies that cap messages at 32,767 bytes kick players — [Emotecraft: proxies](https://docs.zigythebird.com/emotecraft/gettingstarted/proxies)
- Maximum emote packet 1 MB, 32 KB in older versions — [Creating emotes](https://docs.zigythebird.com/emotecraft/creatingemotes/)
- Emotes are "plain data", may carry a PNG icon and an `.nbs` song, and are installed by dropping a file in a folder — [Custom emotes](https://docs.zigythebird.com/emotecraft/gettingstarted/customemotes)
- **Roblox emotes**: under 10 seconds; the root "cannot move too far from its starting position"; speed capped frame by frame "to prevent teleportation abuse"; standard rig only; Community Standards apply — [Emote specifications](https://create.roblox.com/docs/avatar/emotes/specifications)
- A Roblox emote is submitted for moderation and costs 80 Robux to upload (search snippet) — [Import emotes](https://create.roblox.com/docs/avatar/emotes/import)
- Roblox animation packs: original work only, one upload per day, 80 Robux — [Animation packs](https://create.roblox.com/docs/avatar/animation-packs)
- A Roblox game can disable users' own emotes and equips up to 8 on the menu — [Emotes](https://create.roblox.com/docs/characters/emotes)
- **Second Life**: 60 s and 250,000 bytes per clip, whichever comes first; at most 30 clips at once; priority 0–6, per joint — [Limits](https://wiki.secondlife.com/wiki/Limit)
- Second Life's binary format shows how small it can be: 16-bit time and three 16-bit rotation values per key (W is recomputed), unused bones omitted — [Internal format](https://wiki.secondlife.com/wiki/Internal_Animation_Format)
- The same page documents a constraint value that crashes the viewer (`chain_length` 4), an example of a field accepted without validation — [Internal format](https://wiki.secondlife.com/wiki/Internal_Animation_Format)

### Inferences
- Size estimate: 14 bones × 10 s × 20 keys/s × 8 bytes (time plus three rotation values) = 22,400 bytes before compression. A cap near 32 KiB per clip looks generous.
- Emotes from packs need only an id on the wire, are reviewed by the server's operator, and are licensed with the pack. ADR 0043 already rejected free player images as the base for the same reasons.
- If players' own clips come later: off by default per server; a permission and a rate limit; content-addressed upload to the *server*, which validates and re-encodes; per-viewer mute and hide; a report that names the clip hash and its author; a declaration of rights at upload.
- Checks for any clip, whoever wrote it: known bones only, finite values, bounded duration and key count, increasing times, no scale or scale in a narrow range, root offset bounded. Otherwise a clip can make a player seem to stand elsewhere, or be invisible, which matters in combat.
- An emote moves only what is drawn: never the collision box, reach or eye. Moving, attacking or being hit ends it unless it is upper-body only.

### Gaps
- No documentation of an Emotecraft server option to filter or approve players' emotes was found; its emote library site did not load, so its terms and the licences of shared emotes are unknown.

## 7. Authoring: Blockbench, exports, and why creators succeed or give up

### Takeaway
Blockbench can author everything needed, but `.glb` loses what the author set about looping and intent. Read clips from `.glb`, and put loop mode, fades, slot and markers in the pack's RON, or read them from `.bbmodel` at import. Success depends on templates, instant preview and loud errors.

### Cited Findings

**What Blockbench 5.2.4 keeps** (2026-11-30, GPL-3.0; source read)
- A project animation stores `loop` (`once`/`loop`/`hold`), `override`, `snapping` (10–500), `blend_weight`, `start_delay`, `loop_delay` — [animation.js](https://cdn.jsdelivr.net/gh/JannisX11/blockbench@5.2.4/js/animations/animation.js)
- **The glTF export builds each clip from name, length and tracks only**: loop mode, blend weight and delays are not written — [gltf.js](https://cdn.jsdelivr.net/gh/JannisX11/blockbench@5.2.4/js/formats/standards/gltf.js)
- Bezier, Catmull-Rom and Molang values are *sampled* into keyframes at the "animation sample rate" setting; rotations over 180° between keys are split — [gltf.js](https://cdn.jsdelivr.net/gh/JannisX11/blockbench@5.2.4/js/formats/standards/gltf.js)
- Interpolation is chosen per track, not per key: one `step` keyframe makes its whole channel stepped — [gltf.js](https://cdn.jsdelivr.net/gh/JannisX11/blockbench@5.2.4/js/formats/standards/gltf.js)
- A clip without tracks, or a track whose bone is missing, is skipped with only a console message — [gltf.js](https://cdn.jsdelivr.net/gh/JannisX11/blockbench@5.2.4/js/formats/standards/gltf.js)
- Users report Blockbench glTF clips playing wrongly in Godot, cause unresolved (search snippet) — [Godot forum](https://forum.godotengine.org/t/godot-animation-error-when-exported-as-gltf-from-blockbech-the-animation-is-wrong/110755)

**What makes creators succeed**
- A ready rig and existing clips to copy: SPA ([guide](https://smooth.n7k2mrelay.xyz/)); Emotecraft's `.bbmodel` template ([docs](https://docs.zigythebird.com/emotecraft/creatingemotes/blockbench)); Better Combat's Blender template ([guide](https://github.com/ZsoltMolnarrr/BetterCombat/blob/1.21.1/animations/README.md)).
- Punchy! Studio, an editor *inside the game* (`F6`): timeline, live preview with the game's camera and speed, "Build from Pack", clips assigned to items, groups or tags and tried "against Punchy!'s real behavior before you export", keys of Blender, Maya or Blockbench — [Punchy! Studio](https://modrinth.com/mod/punchystudio) (31,560 downloads, 2026-11-07)
- Hot reload with `F3 + T` in SPA and Punchy — [SPA](https://smooth.n7k2mrelay.xyz/), [Punchy wiki](https://github.com/punchy-guys/punchy-wiki/wiki/Specific-Animation-&-More-Tuning-System-EN-US)

**What makes them give up**
- Names that must match exactly between tool and game, and confusion between the clip name and the file name (forum threads, search snippets) — [MCreator forum](https://mcreator.net/node/107107), [MCreator tutorial](https://mcreator.net/comment/162643)
- Three separate export commands per GeckoLib model, plus the texture — [GeckoLib export](https://wiki.geckolib.com/docs/geckolib5_6/making-models/exporting-the-files)
- Hidden first keyframe that disables fades — [Emotecraft fades](https://docs.zigythebird.com/emotecraft/creatingemotes/fades)
- Roblox loops do not blend the last pose into the first; the author must copy the first keyframes to the end — [Animation Editor](https://create.roblox.com/docs/animation/editor)
- Held items missing from the Blockbench template: "The blockbench model **doesn't** support items" — [playerAnimator README](https://github.com/KosmX/minecraftPlayerAnimator)

### Inferences
- Ship a player `.bbmodel` template with the real skeleton, an item in each hand, and one empty clip per slot with the right length and loop mode.
- Derive the bone mask from what the clip keys (SPA's rule), with an optional explicit list that can only narrow it. Warn when a clip meant for the arms also keys the legs: Blockbench's automatic key at 0 makes this easy to do by accident.
- Pack checks worth a message with file, clip and bone: unknown bone or slot, looping clip whose first and last poses differ, clip skipped or empty, hit marker missing.
- ADR 0012 freezes the registry for the server's lifetime. A development mode that reloads only clips and rules, which are not simulated, would give the `F3 + T` loop. This needs its own decision.

**Sketch of a pack format (a proposal, nothing here exists)**

```ron
// animations/player.ron
(
    skeleton: "ns:humanoid",
    clips: {
        "walk":  (file: "walk.glb", loops: true, advance: Distance(blocks_per_cycle: 2.4)),
        "swing": (file: "swing.glb", marks: { "hit": 0.35 }),
    },
    rules: [
        (layer: base,   play: "walk",  when: all([moving, on_ground]), fade_in: 0.15),
        (layer: action, play: "swing", when: action("attack"), items: tag("ns:blades"), fade_out: 0.2),
    ],
)
// emotes/wave.ron
(name: "ns.emote.wave", clip: "wave", icon: "wave.png", loops: false, body: upper)
// attacks/blade.ron: read by the server; the client only draws it
(
    based_on: "ns:light_blade",
    hands: one,
    sequence: [
        (id: "first", clip: "swing", duration: 0.6, hit_at: 0.35, reach: 3.0, arc: 120, damage: 1.0),
    ],
    reset_after: 1.0,
)
```

- For attacks, `hit_at` is the authority; the client warps the clip so its `hit` mark lands there. That removes Better Combat's manual alignment.
- Item roles as a closed list (hold, use start/loop/end, swing, mine, equip, inspect) follow Punchy and Vintage Story.

### Gaps
- The default sample rate, and how `.glb` clips from Blockbench load in the project's Bevy version, were not tested.
- Whether to read `.bbmodel` directly was not studied; its format is Blockbench's internal one and its stability was not checked.

## 8. Licences: what may a public GPL-3.0 repository reuse?

### Takeaway
Confirmed: the three references are All Rights Reserved, Better Combat's repository included, although its source is public. Ideas and behaviour may inspire; no file may be copied. MIT and GPL alternatives exist for study.

### Cited Findings

| Project | Licence | Reuse here |
|---|---|---|
| [Smooth Player Animations](https://modrinth.com/mod/smoothplayeranimations) | All Rights Reserved | None |
| [FA: Player Extension](https://modrinth.com/resourcepack/fa-player-extension) | All Rights Reserved, own terms (below) | None |
| [Better Combat](https://github.com/ZsoltMolnarrr/BetterCombat/blob/1.21.1/LICENSE) | "All Rights Reserved, Copyright (c) 2022" in the `LICENSE` file | None |
| [Punchy!](https://modrinth.com/mod/punchy-fpa), [Studio](https://modrinth.com/mod/punchystudio), [Fluid & Foolish](https://modrinth.com/resourcepack/fluid-foolish) | All Rights Reserved | None |
| [Malfu Combat Animation](https://modrinth.com/datapack/malfu-combat-animation) | All Rights Reserved | None |
| [Not Enough Animations](https://modrinth.com/mod/not-enough-animations) | "tr7zw Protective License" | None assumed |
| [Better Animations](https://modrinth.com/resourcepack/better-animations) | CC BY-NC-ND 4.0 | None (non-commercial, no derivatives) |
| [Player Animation Library](https://github.com/PlayerAnimationLibrary/PlayerAnimationLibrary), [playerAnimator](https://github.com/KosmX/minecraftPlayerAnimator), [GeckoLib](https://github.com/bernie-g/geckolib) | MIT | Yes, with notice |
| [KelvinsBetterPlayerAnimations](https://github.com/Kelvin285/KelvinsBetterPlayerAnimations) | MIT, 2023 | Yes, with notice; made for another skeleton |
| [Emotecraft](https://github.com/KosmX/emotes) | GPL-3.0 | Compatible; check each emote's origin |
| [Entity Model Features](https://github.com/Traben-0/Entity_Model_Features) | LGPL-3.0 | Compatible |
| [Blockbench](https://github.com/JannisX11/blockbench) | GPL-3.0 | Tool; its code compatible |

- FA:PE's terms allow remixing assets in one's own pack "within reason, if credit is given", and forbid redistributing the pack. They may change at any time and the creator has the last word — [Modrinth page](https://modrinth.com/resourcepack/fa-player-extension)
- Better Combat 1.4.2 notes "Updated project licence" — [CHANGELOG](https://github.com/ZsoltMolnarrr/BetterCombat/blob/1.21.1/CHANGELOG.md)

### Inferences
- FA:PE's conditional permission is not compatible with GPL redistribution (discretionary, revocable, "within reason"): treat it as none.
- Better Combat's field names and structure should not be mirrored. The concepts (combo list, wind-up, preset inheritance) are common and also appear in Vintage Story and Epic Fight.
- A pack's manifest or `CREDITS.md` should carry author and licence per clip, since packs are redistributed to every client.

### Gaps
- Which licence applied to Better Combat before 1.4.2 was not checked.
- This is a reading of the published terms, not legal advice.
