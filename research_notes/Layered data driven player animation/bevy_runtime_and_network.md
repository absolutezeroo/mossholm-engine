# Bevy 0.20 animation runtime and animation networking

State on 2026-12-25. Method: crate sources read in the local cargo registry (`bevy_animation`, `bevy_transform`, `bevy_gltf` 0.20.1; `lightyear*` 0.31.0; `bevy_replicon` 0.45.11), linked below through docs.rs, which serves the same files. **Nothing was compiled, run or measured for these notes.** Every figure marked *estimate* is arithmetic from someone else's benchmark. Issue and PR pages were read on 2026-12-25 through a summarising fetch tool, so their figures are transcribed, not quoted; their state can change. Repository files are named by path.

Latest releases seen: `bevy` 0.20.1 (2026-10-28), `lightyear` 0.31.0 (2026-10-21), `bevy_replicon` 0.45.11 (2026-12-06) — [crates.io bevy](https://crates.io/crates/bevy), [lightyear](https://crates.io/crates/lightyear), [bevy_replicon](https://crates.io/crates/bevy_replicon).

Already answered by `reports/Optimized modular voxel characters.md`, not repeated here: strip `AnimationTargetId`/`AnimatedBy` from nodes that are not bones; paused clips are still sampled; Bevy has no animation LOD; rigid entities versus rigid-weight skinned mesh; draw batching; Veloren's appearance model.

## 1. What does Bevy 0.20's AnimationGraph give, and where does it stop?

### Takeaway
The graph gives weighted blends, additive nodes, 64 binary mask groups, events, and clips and graphs built at run time. It has no state machine, no blend spaces, no per-character layer weight on a shared graph, and one crossfade track per character. The cost also grows with every clip *present* in the graph, which hurts a design where packs add clips.

### Cited Findings

**Graph semantics**
- Three node types: `Clip`, `Blend` (children's weights normalised to 1) and `Add` (each child multiplied by its weight and added in sequence, not normalised) — [graph.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/graph.rs)
- **A blend or add node's own weight comes only from the graph asset.** `animate_targets` pushes `animation_graph_node.weight` for these nodes and reads `ActiveAnimation::weight` for clip nodes only — [lib.rs, `animate_targets`](https://docs.rs/crate/bevy_animation/0.20.1/source/src/lib.rs)
- Editing a graph asset (weight or mask) raises `AssetEvent::Modified`, and `thread_animation_graphs` then rebuilds that graph's traversal and every per-bone subgraph — [graph.rs, `thread_animation_graphs`](https://docs.rs/crate/bevy_animation/0.20.1/source/src/graph.rs)
- The official mask example toggles groups by writing `animation_node.mask` in the asset, so it changes every entity that shares the graph — [animation_masks.rs v0.20.1](https://github.com/bevyengine/bevy/blob/v0.20.1/examples/animation/animation_masks.rs)
- Masks are a `u64`: 64 groups per graph. A set bit *disables* the group for the node and all its descendants. A mask is on or off per bone, never a fraction — [graph.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/graph.rs)
- Children blend in ascending node index, pairwise (`interpolate(current, next, w / accumulated_w)`), with `slerp` for rotations — [animation_curves.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/animation_curves.rs), [animatable.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/animatable.rs)
- Additive rotation is `slerp(IDENTITY, value, weight) * current`: the delta is applied on the left, in the parent's space. Additive translation and scale are plain sums — [animatable.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/animatable.rs)
- The first child of an `Add` node is itself scaled by its weight — [animation_curves.rs, `initialize_blend_register`](https://docs.rs/crate/bevy_animation/0.20.1/source/src/animation_curves.rs)
- An open issue asks for blends whose total weight exceeds 1, noting that additive clips store transforms relative to a base pose — [#13661](https://github.com/bevyengine/bevy/issues/13661). It dates from June 2024; `Add` nodes in 0.20.1 are not normalised (above).

**Transitions**
- `AnimationTransitions` is one component with one `main_animation` and a list of fading ones. Its doc says to play *all* animations through it, or it gets confused about the main one — [transition.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/transition.rs)
- `advance_transitions` overwrites the main clip's weight every frame with what the fading clips leave, so a `set_weight` on that clip does not survive — [transition.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/transition.rs)
- `play()` calls `player.start()`, which calls `replay()`: seek time returns to 0. Going back to a clip that is still fading out restarts it — [transition.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/transition.rs), [lib.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/lib.rs)
- A clip interrupted at weight w fades in `w × duration`, since the decline rate is fixed at `1 / duration` — [transition.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/transition.rs)
- PR #26370 ("Multiple active animation transitions") adds several independent flows and crossfades that continue from the clip's current position, and renames `play` to `transition`. **Open, no milestone** — [#26370](https://github.com/bevyengine/bevy/pull/26370)
- Open request for masked aiming while walking with transitions, one-shot nodes and 1D/2D blend spaces, labelled "Needs Design" — [#24899](https://github.com/bevyengine/bevy/issues/24899)

**The "last value" limit**
- `commit_all` writes only properties that some evaluated curve touched this frame. Anything else keeps its previous component value — [lib.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/lib.rs)
- The clip generator already works around it: `complete()` keys every full-body clip on every channel any other one uses; only `break` is exempt, as a masked clip — `tools/character_models/clips.py`

**Building from data at run time**
- Clips: `AnimationClip::default()`, `add_curve_to_target(target_id, curve)`, `curves_mut()`, `set_duration()`; curves such as `AnimatableCurve::new(animated_field!(Transform::rotation), AnimatableKeyframeCurve::new([(t, v), ...])?)` — [lib.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/lib.rs)
- `AnimationClip::sample_clamped(property, target, time)` is public and returns one property's value at a time. The glTF loader builds its transform curves with the same `animated_field!(Transform::...)` properties — [lib.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/lib.rs), [bevy_gltf loader](https://docs.rs/crate/bevy_gltf/0.20.1/source/src/loader/mod.rs)
- `AnimationTargetId` is a hash of the *name path* from the animation root, so a clip plays on any skeleton with the same paths; re-parenting a bone changes its id — [lib.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/lib.rs)
- A graph loads from `.animgraph.ron`, a raw petgraph dump whose clips are asset paths; saving fails for clips without a path — [graph.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/graph.rs)

**Events**
- `add_event(time, event)` fires on the player entity; `add_event_to_target` fires on the bone — [lib.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/lib.rs)
- Bone events fire inside `animate_targets`, so they are skipped at weight 0, when masked, or when the bone has no `AnimatedBy`. Player events ignore the weight — [lib.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/lib.rs)
- `seek_to` keeps the old time as "last", so it fires the events in between; `set_seek_time` sets both and fires none — [lib.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/lib.rs)
- **Bug, open in 0.20.1**: in `trigger_untargeted_animation_events`, one player whose graph is not loaded hits a `return` instead of a `continue`, and other players lose their events that frame — [#26637](https://github.com/bevyengine/bevy/issues/26637), confirmed in [lib.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/lib.rs)

**Cost follows the clips in the graph**
- Each bone walks its whole subgraph, with a hash lookup per clip node, playing or not. Reported: about 0.9 ms of CPU per character for 342 bones and about 150 clips with 2 to 5 active (i7-8700K, 0.20.1) — [#26841](https://github.com/bevyengine/bevy/issues/26841)
- Fix PR #26894, **open, one approval on 2026-12-24, no milestone**: 200 players × 4 bones × 150 clips goes from 332 µs to 73 µs; with 1 clip, 58.9 µs to 57.7 µs (i7-12700H) — [#26894](https://github.com/bevyengine/bevy/pull/26894)
- A reviewer on 0.20.1, 250 characters × 56 bones: 5.4 ms per frame with 17 clips (one playing), 2.9 ms with 1 clip — [#26894](https://github.com/bevyengine/bevy/pull/26894)

**What the next Bevy changes (main branch, unreleased)**
- The graph types are renamed: `AnimationGraph` → `BlendGraph`, `Animatable` → `Blendable`, `.animgraph.ron` → `.blendgraph.ron` — [migration note](https://github.com/bevyengine/bevy/blob/main/_release-content/migration-guides/animation_graph_rename.md)
- Animations advance in `PreUpdate` and are applied in a new `AnimationApply` schedule between `Update` and `PostUpdate`. The note explains that today a clip started in `Update` advances the same frame, so its first frame is skipped — [migration note](https://github.com/bevyengine/bevy/blob/main/_release-content/migration-guides/new_animation_system_ordering.md)

### Inferences
- **Layers are possible on one shared graph if every per-character weight sits on a clip node.** Because `Blend` normalises, full override needs masks: put locomotion clips in the graph twice, once under a "lower body" blend that masks the upper group and once under an "upper body" blend that masks the lower group, where action clips compete with the locomotion copy. The two copies are separate `ActiveAnimation`s, so their seek times must be kept equal by hand.
- `AnimationTransitions` can serve one layer at most. Further layers need hand-written fades on `AnimationPlayer`. Once those exist, writing the locomotion fade too is simpler than mixing both.
- Today's code has the restart defect: walk → run → walk inside the 200 ms fade restarts `walk` at 0, and walk and run are not phase-matched (`animation.rs` calls `transitions.play` on each change). Copying the seek time between looping gaits of equal length hides it (both clips last 0.45 s).
- An additive clip must be authored or converted as a *difference* from a reference pose: identity rotation and **zero** scale when neutral. Bevy has no conversion, so the loader must do it. The base must have the lowest node index under the `Add` node.
- Do not rely on artists for the "last value" limit once packs add clips. At load, add the rest-pose key for each missing (bone, property) of full-body clips.

### Gaps
- No published timing of a masked or additive graph was found.
- Whether #26894 or #26370 will be in the next Bevy release is unknown (no milestone).

## 2. Where do procedural changes run, and how do they combine with clips?

### Takeaway
In 0.20.1 they run in `PostUpdate`, after `AnimationSystems` and before `TransformSystems::Propagate`. They read the clip pose just written and multiply an offset onto it. There is no drift only if something rewrites the clip pose every frame; otherwise the offset accumulates.

### Cited Findings
- `AnimationPlugin` chains `thread_animation_graphs`, `advance_transitions`, `advance_animations`, `animate_targets`, player events and `expire_completed_transitions` in `PostUpdate`, in the set `AnimationSystems`, before `TransformSystems::Propagate` — [lib.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/lib.rs)
- `animate_targets` borrows nearly every component mutably (`EntityMutExcept`) and is `ambiguous_with_all()`: Bevy will not warn about a missing order against it — [lib.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/lib.rs)
- `TransformHelper::compute_global_transform` computes a current global transform before propagation, by walking the ancestors — [helper.rs](https://docs.rs/crate/bevy_transform/0.20.1/source/src/helper.rs)
- lightyear's frame interpolation also writes in `PostUpdate` before `Propagate`, with no order declared against `AnimationSystems` — [lightyear_frame_interpolation lib.rs](https://docs.rs/crate/lightyear_frame_interpolation/0.31.0/source/src/lib.rs)
- `character/light.rs` and `shading/held_light.rs` already run after `Propagate`, so they see the final pose — `crates/game_client/src/`
- Veloren takes the look direction from a replicated `CharacterActivity.look_dir`, else the controller, else the interpolated orientation — [figure/mod.rs](https://docs.veloren.net/src/veloren_voxygen/scene/figure/mod.rs.html)
- Inertialization replaces the crossfade by a post-process: only the new state is evaluated and the difference decays. The talk states that blended transitions evaluate both states and roughly double the cost — [GDC 2018, D. Bollo](https://www.gdcvault.com/play/1025331/Inertialization-High-Performance-Animation-Transitions)

### Inferences
- Suggested order (0.20.1): `Update`/`ClientSet::Scene` picks states and smooths parameters → `AnimationSystems` → a new `ProceduralPose` set (lean, spine twist, chest, head, then feet) → `TransformSystems::Propagate`. The next Bevy moves only the first boundary, so keep it behind one set of our own.
- Combine by *pre*-multiplying: `bone.rotation = offset * bone.rotation` turns the bone in its parent's space. Head yaw is best shared with the chest and clamped relative to the body.
- **Drift appears in three cases**: a bone property no active clip writes; a character frozen by removing `AnimatedBy` while the procedural system still runs; a graph not loaded yet. Remedies: complete clips at load, and gate the procedural pass on the same condition as the evaluation, or keep the clip pose in our own buffer and always write `offset * stored`.
- Smooth the *parameters* (lean angle, look yaw), never the bone's transform. Exponential smoothing by `1 - exp(-rate × dt)`, already used for facing, is frame-rate independent.
- Lean must come from the change of `SimVel` over ticks, smoothed. Remote players update at 30 Hz at best and are not interpolated (`net/players.rs`), so an unfiltered difference will jitter.
- Foot placement on blocks needs no ray casts: read the ground height from the client's voxel world, then a two-bone solve on `leg`/`shin`. The hip position must be computed on our side (few bones), since `GlobalTransform` is a frame old at that point.

### Gaps
- No official Bevy example of post-animation bone changes was found among the 0.20.1 examples.

## 3. Is a custom pose evaluator better for a dozen rigid bones and 100 to 1000 characters?

### Takeaway
At 100 characters either works. The case for our own evaluator is mostly features (per-character and fractional layer weights, phase-matched gaits, reduced update rate, cost independent of the pack's clip count) and only at several hundred characters clearly performance. No published benchmark covers this exact case, so it must be measured.

### Cited Findings
- Measured `animate_targets`-related costs: see #26841 and #26894 in section 1 — [#26894](https://github.com/bevyengine/bevy/pull/26894)
- `animate_targets` has no visibility, distance or rate condition — [lib.rs](https://docs.rs/crate/bevy_animation/0.20.1/source/src/lib.rs)
- An external order of magnitude for a compact CPU pipeline: `afterpose` 0.2.0 claims about 342 ns for 64-bone forward kinematics, 574 ns for a two-bone IK, 213 ns for a look-at, and 2.31 ms on one core for 100 characters through its full pipeline (Apple Silicon, author's own figures) — [README](https://docs.rs/crate/afterpose/0.2.0/source/README.md)
- **Unreal, Animation Budget Allocator**: fixed budget, 1.0 ms by default on the game thread; ranks components by significance and lowers their tick rate (`MaxTickRate` 10), interpolates between updates (`InterpolationMaxRate` 6, at most 16 interpolated components before throttling), ticks at most 4 off-screen components — [Epic](https://dev.epicgames.com/documentation/en-us/unreal-engine/animation-budget-allocator-in-unreal-engine)
- **Unreal, Update Rate Optimization**: `UpdateRate` 1 = every frame, 2 = every two; a separate `BaseNonRenderedUpdateRate` off screen; a cap on the rate at which interpolation is allowed — [FAnimUpdateRateParameters](https://dev.epicgames.com/documentation/unreal-engine/API/Runtime/Engine/FAnimUpdateRateParameters)
- **Veloren**: every tick within about 100 units; beyond, one update every `1 + (sqrt(distance) - 10) / 3` ticks, staggered by entity index; figures outside the frustum are skipped unless within 32 units; dropped past 1.2 × view distance — [figure/mod.rs](https://docs.veloren.net/src/veloren_voxygen/scene/figure/mod.rs.html)
- `StaticTransformOptimizations` can cost more than it saves in a very dynamic scene — [systems.rs](https://docs.rs/crate/bevy_transform/0.20.1/source/src/systems.rs). The next Bevy folds propagation into a single `propagate_transforms` system — [migration note](https://github.com/bevyengine/bevy/blob/main/_release-content/migration-guides/transform_propagation_rework.md)
- GPU route: `bevy_open_vat` 0.20.1 (Bevy 0.20) plays vertex animation textures, with optional crossfading; its README gives no benchmark and builds on `StandardMaterial` — [repository](https://github.com/hk416/bevy_open_vat). Bevy's own GPU animation issue is still open — [#17964](https://github.com/bevyengine/bevy/issues/17964)

### Inferences
- *Estimate* from the reviewer's figures (14,000 bones: 207 ns per bone with 1 clip, plus about 11 ns per bone for each extra clip in the graph), for our 11 bones:

| Characters | 1 clip | 8 clips (today) | 60 clips (packs, duplicated layers) |
|---|---|---|---|
| 100 | 0.2 ms | 0.3 ms | 1.0 ms |
| 300 | 0.7 ms | 0.9 ms | 2.9 ms |
| 1000 | 2.3 ms | 3.1 ms | 9.5 ms |

  The PR's own benchmark gives about 74 ns per bone and 2.3 ns per extra clip on another machine, so this table may be 3 to 5 times too high. It excludes transform propagation, extraction and the procedural pass, which both designs pay.
- **What an own evaluator looks like here**: bake each glb clip at load with `AnimationClip::sample_clamped` into a fixed-rate array of (rotation, translation) per bone, so the art pipeline does not change; evaluate a `[BoneLocal; 12]` pose per character (layer = clip, time, weight, per-bone weight table); apply procedural offsets in the same buffer; write `Transform`. A 1 s clip at 30 samples × 12 bones × 28 bytes is about 10 KB.
- What it buys: fractional bone masks, additive conversion at load, layers and state machine in our own data format, update-rate reduction as an `if`, no "last value" problem, pure functions testable without an `App`, and little exposure to the next Bevy's renames and schedule change. What it costs: blending, events and fades are ours to write and test, and Bevy's tools no longer see the poses.
- **Poses on the GPU** are not the first step: hands, head slot, held items and lights need bone positions on the CPU, look direction and foot placement are per character, and the shared skin material has its own shader. A cheaper GPU idea for later: one mesh per character with a bone index per vertex, reading 12 matrices from a storage buffer by the `MeshTag` row. 1000 characters × 12 × 48 bytes is about 576 KB per frame, and it removes the ten mesh entities per body from propagation.
- Rate tiers to try (not sourced): every frame when near; every 2 to 4 frames, staggered, further away; off screen, only advance clocks. Never derive gameplay or sounds from poses that may be skipped.
- **Recommendation**: choose the own evaluator if packs may add clips and layers without limit, which is the stated goal. Keep `AnimationGraph` if the clip list stays around ten and one masked action layer is enough. Before deciding, time both on 100, 300 and 1000 characters.

### Gaps
- No absolute `many_foxes` timing for 0.20 was found; [#11707](https://github.com/bevyengine/bevy/pull/11707) and [#20111](https://github.com/bevyengine/bevy/pull/20111) give only relative statements (the second: about 10% faster `animate_targets`).
- The reviewer's thread count and exactly which systems "per frame" covers are not stated.

## 4. Which ecosystem crates fit Bevy 0.20?

### Takeaway
Tweening and state-machine crates are ready for 0.20. The one full animation-graph crate and every maintained IK crate have no 0.20 *release*. For two-bone limbs and a look-at, writing the maths is less risk than a dependency.

### Cited Findings
Version, licence, date and `bevy` requirement from the crates.io API on 2026-12-25.

| Crate | Release | Bevy | Licence | Note |
|---|---|---|---|---|
| [bevy_animation_graph](https://crates.io/crates/bevy_animation_graph) | 0.11.0, 2026-07-11 | ^0.19 | MIT/Apache-2.0 | `master` targets 0.20 but is unreleased. State machines, two-bone IK, editor. The author warns of API breaks, manual graph migration and bugs ([README](https://github.com/mbrea-c/bevy_animation_graph)) |
| [bevy_mod_inverse_kinematics](https://crates.io/crates/bevy_mod_inverse_kinematics) | 0.12.0, 2026-09-01 | ^0.19 | MIT/Apache-2.0 | |
| [bevy_skeleton_modifiers](https://crates.io/crates/bevy_skeleton_modifiers) | 0.1.1, 2026-10-09 | =0.19.1 | MIT | Spring bones and IK, very new |
| [bevy_fabrik](https://crates.io/crates/bevy_fabrik) | 0.2.1, 2026-04-09 | ^0.15 | MIT/Apache-2.0 | Far behind |
| [bevy_fabrik_solver](https://crates.io/crates/bevy_fabrik_solver) | 0.1.1, 2026-02-11 | ^0.18 | MIT/Apache-2.0 | 76 downloads |
| [afterpose](https://crates.io/crates/afterpose) | 0.2.0, 2026-12-25 | none (glam ^0.34) | MIT/Apache-2.0 | IK, look-at, inertialization, foot planting. 18 downloads; our lock file has glam 0.33.12, so types would not match |
| [ozz-animation-rs](https://crates.io/crates/ozz-animation-rs) | 0.11.0, 2025-10-14 | none (glam ^0.30) | **MPL-2.0** | Own asset format |
| [bevy_tweening](https://crates.io/crates/bevy_tweening) | 0.17.0, 2026-11-01 | ^0.20 | MIT/Apache-2.0 | Maintained |
| [bevy_tween](https://crates.io/crates/bevy_tween) | 0.14.1, 2026-10-25 | ^0.20 | MIT/Apache-2.0 | Maintained |
| [bevy_easings](https://crates.io/crates/bevy_easings) | 0.20.0, 2026-10-27 | ^0.20 | MIT/Apache-2.0 | Maintained |
| [bevy_gearbox](https://crates.io/crates/bevy_gearbox) | 0.10.0, 2026-11-10 | ^0.20.1 | MIT/Apache-2.0 | State machine |
| [bevy_fsm](https://crates.io/crates/bevy_fsm) | 0.6.0, 2026-10-23 | ^0.20 | MIT/Apache-2.0 | State machine from Rust enums |
| [moonshine-behavior](https://crates.io/crates/moonshine-behavior) | 0.6.0, 2026-10-11 | ^0.20 | MIT | State machine |
| [seldom_state](https://crates.io/crates/seldom_state) | 0.16.0, 2026-04-02 | ^0.18.1 | MIT/Apache-2.0 | Behind |
| [bevy_grimoire_anim](https://crates.io/crates/bevy_grimoire_anim) | 0.3.0, 2026-11-15 | ^0.20 | MIT/Apache-2.0 | Clip-weight blending with a shared gait phase; 153 downloads. Useful to read |
| [bevy_open_vat](https://crates.io/crates/bevy_open_vat) | 0.20.1, 2026-12-14 | ^0.20 | MIT/Apache-2.0 | Vertex animation textures |
| [animsmith](https://crates.io/crates/animsmith) | 0.14.2, 2026-12-24 | none | MIT/Apache-2.0 | Offline linter for glTF clips; possible check on pack clips |

### Inferences
- The state-machine crates model states as Rust types or entities. A pack-defined state set is data, so a small table of states and rules read from RON fits better than any of them.
- No crate here is needed. If the graph crate releases for 0.20 it is worth reading for its transition design, not adopting: its format would become the packs' format.

### Gaps
- Crate quality was judged from metadata and README pages; none was read in depth or tested.

## 5. What must cross the network?

### Takeaway
Derive locomotion on each client from what is already replicated. Add two things: a small **look** (yaw and pitch, sent nowhere today) and a small **action state** `{action, start tick, counter}` for emotes, attacks, mining and item use, as a replicated *component*, not an event. State in a component is what makes late joiners, packet loss and rollback work.

### Cited Findings

**What clients have today** (`crates/game_net/src/protocol.rs`)
- Replicated and predicted: `SimPos`, `SimVel`, `MoveState`, `MoveAbilities`, `BodyState` (body and posture). Replicated only: `PlayerAppearance`.
- `MoveState.prev_buttons` carries the held buttons of the last tick (forward, back, left, right, jump, sprint, sneak, fly), so strafing, walking backward and sneaking are known for remote players (`game_sim/src/physics/player.rs`, `game_protocol/src/input.rs`).
- **Not known remotely**: heading (`MoveInput.yaw` reaches the server only), camera pitch (never sent), held item, and mining (`ClientIntent::Mine { tick, block, item }` is server-only).
- All eight bits of `MoveInput.buttons` are used; `modes` has seven spare bits. A new meaning is a protocol bump (`input.rs`).
- Remote players are drawn at their last replicated position, without interpolation (`game_client/src/net/players.rs`). The tick is 30 Hz (`TICK_HZ`).

**lightyear 0.31 and replicon**
- `InputConfig::rebroadcast_inputs` is `false` by default; if on, the server sends each client's inputs to all others — [lightyear_inputs config.rs](https://docs.rs/crate/lightyear_inputs/0.31.0/source/src/config.rs)
- A rollback re-runs the whole `FixedMain` schedule once per replayed tick, so any system in it runs again unless gated by `is_in_rollback` — [rollback.rs](https://docs.rs/crate/lightyear_prediction/0.31.0/source/src/rollback.rs), [timeline.rs](https://docs.rs/crate/lightyear_core/0.31.0/source/src/timeline.rs)
- Component *mutations* use an unreliable channel carrying the latest value since the last acknowledgement; spawns, insertions and removals use an ordered reliable one — [channels.rs](https://docs.rs/crate/bevy_replicon/0.45.11/source/src/shared/backend/channels.rs)
- By default all unacknowledged mutations are sent again every tick; one server mutation may trigger change detection several times on the client — [replicon lib.rs](https://docs.rs/crate/bevy_replicon/0.45.11/source/src/lib.rs)
- Messages and events can be held until a chosen timeline reaches the sender's tick (`ChannelSettings::on_timeline::<T>()`), with at most 4096 pending payloads and 100 ticks of lag — [builder.rs](https://docs.rs/crate/lightyear_transport/0.31.0/source/src/channel/builder.rs), [plugin.rs](https://docs.rs/crate/lightyear_messages/0.31.0/source/src/plugin.rs)

**How other engines do it**
- Unreal's Gameplay Ability System replicates a *struct*, not a call: animation, play rate, blend time, position **or** section id, a stopped flag, a prediction key, and `PlayInstanceId`, a `uint8` raised on each play so that the same montage played twice still replicates — [FGameplayAbilityRepAnimMontage](https://dev.epicgames.com/documentation/unreal-engine/API/Plugins/GameplayAbilities/FGameplayAbilityRepAnimMontage)
- Unity's `NetworkAnimator` sends only changed parameters, and gives late joiners the current parameters, states and running transition, **except triggers**, which behave as events — [Unity](https://docs.unity3d.com/Packages/com.unity.netcode.gameobjects@2.7/manual/components/helper/networkanimator.html)
- Same page: server authority delays the owner's view by about a round trip, which is why local prediction matters for actions.
- Veloren syncs `CharacterState` (dance and sit are variants, attacks carry their data) and each client computes the skeleton; attack progress is the state's timer divided by the stage's duration — [CharacterState](https://docs.veloren.net/veloren_common_net/synced_components/enum.CharacterState.html), [figure/mod.rs](https://docs.veloren.net/src/veloren_voxygen/scene/figure/mod.rs.html)

### Inferences

**Split**

| Animation input | Source | Network |
|---|---|---|
| Idle, walk, run, jump, fall, land, lean | `SimVel`, `MoveState` | nothing new |
| Backward, strafe, sneak, posture | `prev_buttons`, `BodyState`, velocity against heading | needs heading |
| Swim, climb | the client's own blocks and fluids | nothing new |
| Head and chest look | yaw and pitch | **new component** |
| Held item in hand | item id | **new component** (part of the item work) |
| Mining, attack, use, emote | action state | **new component** |
| Footsteps, blinking, idle variation | local | nothing, ever |

**Look**
- Add pitch to `MoveInput` (`i8` is enough, and has no invalid value). The server writes a `Look { yaw, pitch }`, replicated, not predicted: the owner uses their own camera. Quantise to `u8`/`i8` (about 1.4° for yaw), so small movements send nothing, and smooth on the receiving side.
- Rebroadcasting inputs instead would send far more, as each message repeats 5 ticks, and still lack pitch.

**Action state** (sketch): `Action { id: u16, start: Tick, seq: u8 }` in its own component, so it is sent only when it changes.
- *Same action twice*: `seq` differs. *Packet lost*: the latest value is sent again.
- *Late joiner or entering interest*: the spawn carries the component; the client computes `elapsed = now - start`, seeks there without firing events, and ignores a one-shot that is already over. Loops (dances) come out in phase for everyone.
- *Cancellation*: the server writes `None`; clients fade out.
- *Two actions within one lost packet*: only the last is seen. That is right for visuals. A combo's step must therefore be in the state, not deduced from counting.
- The clip's length must come from hashed content if the server ends the action or times a hit; a purely visual clip can stay out of the hash.

**Prediction and rollback**
- Attack or use that affects the simulation: start it in `game_sim` from an *input* (a spare `modes` bit or a new field), so client and server start it on the same tick and `.predict()` corrects it.
- Emote: no simulation effect, so use an intent. The client may show it at once and let the server's component confirm or cancel it.
- **Never start a clip, sound or particle from `FixedUpdate`**: a rollback would repeat it. A frame system compares the component's `(seq, id)` with what it is playing, after all rollbacks, and acts only on a difference. If only `start` moved by a tick, shift the clock, do not restart. If the action vanished, fade out in about 100 ms (value not sourced).
- Hit timing belongs to the server's ticks (INV-01). `BREAK` already places its contact at 0.24 s to match the server's break tick (`clips.py`): make that marker data, checked against the simulation, not a Bevy animation event.
- If remote interpolation is added, evaluate `elapsed` on the *interpolated* tick, or the blow lands before the arm's owner has moved there.

**Server checks**
- The emote id must be a known content id and allowed for that player; bounded at decode; a rate limit per connection in `server.ron`, as `SetAppearance` has; refused while the state forbids it (swimming, attacking, dead).
- The start tick is the server's, or the client's clamped to a short window, as edits do. Never accept a clip time, speed, weight or bone pose from a client.
- Moving, being hit or jumping cancels an emote on the server, so nobody slides while sitting.
- Packs can add emotes as data; the server sends ids only.

**Bandwidth** (*estimates*, component headers assumed about 1 byte, entity header already paid by a moving player)

| Per receiving client | 99 visible players | 999 visible |
|---|---|---|
| Movement today (earlier report's estimate) | ~75 KB/s | ~750 KB/s |
| Look, 3 bytes at 30 Hz, all turning | ~9 KB/s | ~90 KB/s |
| Look, 3 bytes at 10 Hz | ~3 KB/s | ~30 KB/s |
| Actions, 10 bytes, 1 per second each, ×4 for resends until acknowledged | ~4 KB/s | ~40 KB/s |

- Animation adds roughly 10% (look at 10 Hz) to 17% (look at 30 Hz) to movement, so the lever remains interest management and per-distance rates (`reports/Player interest management.md`), not the encoding of actions. Look is the first thing to lower with distance.

### Gaps
- The movement figure is an estimate with headers unmeasured (`reports/Server load testing with bots.md`); real bytes need a load test.
- Not run: how lightyear 0.31 orders a non-interpolated component against interpolated ones on the same entity. It needs a test before remote interpolation and actions are combined.
- The Overwatch GDC 2017 talk on prediction ([GDC Vault](https://gdcvault.com/play/1024001)) could not be read; only secondary summaries were found, so nothing here relies on it.
- Unreal's handling of a client that becomes relevant in the middle of a montage was not confirmed from Epic's documentation.
- Minecraft's arm-swing packet was not confirmed: the protocol page was only partly readable.
