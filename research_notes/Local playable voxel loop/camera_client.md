# Third-person camera and client glue around a FixedUpdate simulation (Bevy 0.20)

Context checked in repo: workspace pins `bevy = { version = "0.20", default-features = false }` (D:/Developpment/voxel-mmo/Cargo.toml). Bevy 0.20 was released 2026-10-08 ([gamedev.net](https://gamedev.net/news/6348-bevy-020-rust-powered-game-engine-released/), [bevy.org](https://bevy.org/news/bevy-0-20/)). The 0.19->0.20 migration guide was still a TODO placeholder when searched ([migration guide](https://bevy.org/learn/migration-guides/0-19-to-0-20/)), so API names below were verified directly against docs.rs 0.20 / tag v0.20.0 sources where possible.

## 1. Third-person orbit camera design (mouse look, zoom, shoulder offset, smoothing, terrain collision; Veloren/WoW references)

### Takeaway
Use a "target vs current" camera state (yaw, pitch, distance) updated from mouse/scroll each frame, smoothed with frame-rate-independent exponential damping, positioned at `pivot - forward * dist` where pivot = interpolated player position + head-height offset (+ optional shoulder offset). Collision: cast rays from the pivot toward the desired camera position (several rays around the near-plane corners, or a sphere sweep), snap in instantly on hit, ease back out slowly ("fast in, slow out"). Veloren does exactly this against voxel terrain.

### Cited Findings
**Veloren (voxygen/src/scene/camera.rs, master)** — [source](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/camera.rs)
- State is paired target/current: `tgt_focus`/`focus`, `tgt_ori`/`ori` (Vec3 yaw/pitch/roll), `tgt_dist`/`dist`, `tgt_fov`/`fov`, plus `mode: CameraMode` (`FirstPerson`, `ThirdPerson` (default), `Freefly`).
- Pitch clamp: `self.tgt_ori.y = (self.tgt_ori.y + delta.y).clamp(-PI / 2.0 + 0.001, PI / 2.0 - 0.001);`; yaw/roll wrapped with `rem_euclid(2.0 * PI)`.
- Zoom: `zoom_by` does `self.tgt_dist = (self.tgt_dist + delta).max(2.0);` (third person only); `zoom_switch` drops into first person below `MIN_THIRD_PERSON = 2.35` (scaled) and caps `tgt_dist`.
- Smoothing: distance/FOV lerp with factor `0.65 * delta / interp_time()` where `THIRD_PERSON_INTERP_TIME = 0.1`; orientation uses angle-aware `lerp_angle(self.ori.x, self.tgt_ori.x, LERP_ORI_RATE * dt)` with `LERP_ORI_RATE = 15.0`; smoothing can be turned off (then `ori = tgt_ori` directly).
- Constants: `NEAR_PLANE = 0.0625`, `MIN_ZOOM = 0.1`, `CLIPPING_MODE_RANGE = 2.0..20.0`.
- Terrain collision, near mode (`compute_dependents_near`, used when `tgt_dist < 20`): rays from the focus toward the 4 frustum (near-plane) corners, each padded outward (`transformed + 0.6 * (fwd.cross(*padding) + fwd.cross(*padding).cross(fwd))`), plus one ray "behind" the camera; each hit clamps distance, minimum taken via `.reduce(f32::min)`. If `self.dist >= dist { self.dist = dist; }` — i.e. snaps in instantly, pull-out is left to the lerp. If result < 2.0 it falls back to far mode.
- Far mode (`compute_dependents_far`): single ray camera->focus, on hit `f32::min(self.dist - d - 0.03, self.dist)`.
- The ray cast takes an `is_transparent` predicate so non-solid blocks (e.g. foliage/water) don't pull the camera in.

**General camera design**
- Frame-rate-independent damping: lerp factor `t = 1 - exp(-λ·Δt)`; λ ≈ 2–4 floaty/cinematic, ≈5 comfortable follow, 8–12 fast action; a fixed `lerp(…, 0.1)` per frame feels sluggish at 30 FPS and twitchy at 144 FPS — [Moonjump](https://moonjump.com/game-dev-mechanics-third-person-camera-systems-how-it-works/)
- Pivot ≈ +1.5 above the character origin, look-at ≈ +1.2 (head/chest); pitch clamp example `clamp(elevation, 0.05, 1.3)` (~3°–75°), "most games between ~5° and 80°" — [Moonjump](https://moonjump.com/game-dev-mechanics-third-person-camera-systems-how-it-works/)
- Collision: ray from head height toward desired position, place camera at hit pushed 0.3 along the normal; multiple rays catch thin pillars/railings; sphere cast (radius 0.3) more robust but costlier; "fast in, slow out" asymmetric damping, ease-out with `exp(-3.0*dt)` — [Moonjump](https://moonjump.com/game-dev-mechanics-third-person-camera-systems-how-it-works/)
- Anti-jitter: hold the pulled-in distance briefly after the path clears so rows of posts don't make the camera pump in/out; prediction rays to start easing in before reaching a wall — [Skyrim "Modern Camera Collision" mod](https://www.nexusmods.com/skyrimspecialedition/mods/192582)
- Ease-out over ~0.2 s, and ease the *pull amount* rather than the whole distance so mouse turns don't lag — [inkbound PR #253](https://github.com/McAtaajiAndongndou/inkbound/pull/253); half-life `easeOutSeconds` parameter — [awake PR #1376](https://github.com/awakekt/awake/pull/1376)
- Look-ahead (offset look-at 2–3 m along velocity, smoothed) and context blending (combat vs exploration framing) are optional refinements — [Moonjump](https://moonjump.com/game-dev-mechanics-third-person-camera-systems-how-it-works/)
- John Nesky's GDC 2014 talk "50 Camera Mistakes" (Journey camera designer) exists on GDC Vault but content is behind the vault; no reliable public summary found — [GDC Vault](https://gdcvault.com/play/1020460/50-Camera)

**WoW conventions**
- Hold right mouse: camera rotates and the character turns to face the camera direction; hold left mouse: orbit camera without turning the character — [Engadget "WoW Rookie"](https://www.engadget.com/2010/02/25/wow-rookie-effective-movement-and-camera-use/) (old article, 2010)
- Popular setup: strafe on A/D, W forward, hold right-click to keep character faced with the camera; left-click only to look around while moving — [PC Gamer](https://www.pcgamer.com/au/how-do-you-move-your-mmo-character-and-are-you-doing-it-wrong/)
- "Combat Mode" addon adds permanent free-look (turn character with mouse without holding right-click), i.e. action-camera style is popular enough to be modded in — [CurseForge](https://www.curseforge.com/wow/addons/combat-mode)

### Inferences
- For a voxel world, a DDA voxel raycast (already the natural primitive for block picking) from pivot to each of 4 near-plane corners + center is cheaper and simpler than a true sphere sweep and is exactly what Veloren ships; minimum hit distance minus a small margin (~0.1–0.3) gives the camera distance.
- Recommended starting values (synthesized from Veloren + Moonjump): pitch clamp roughly −80°..+80° (or tighter, −60°..+80°, looking up from below the feet is rarely useful); zoom range ~2..15 blocks with scroll; orientation smoothing either off (raw mouse feels most responsive with a locked cursor) or very high λ (~15, Veloren's value); distance damping "snap in / ease out" with λ≈3–5.
- Shoulder offset: add `right * shoulder` to the pivot *before* the collision rays, so the ray goes from character head to the offset point; when zoomed in close, lerp the shoulder offset toward 0. Optional for a cartoon MMO (WoW centers the character).
- Collision should use the *interpolated* player position as origin and run after it is computed, every render frame, so it never jitters at tick rate.

### Gaps
- Hytale and Cube World camera implementations: no primary sources found (closed source); not covered.
- No primary source for WoW's current (11.x) default bindings; Blizzard docs not found.

## 2. Bevy 0.20 specifics: cursor grab, mouse motion/scroll, built-in camera controllers, third-party crates

### Takeaway
In 0.20, `CursorOptions` is a **component on the window entity** (fields `visible`, `grab_mode: CursorGrabMode`, `hit_test`); mouse input is read from `Res<AccumulatedMouseMotion>` / `Res<AccumulatedMouseScroll>` (scroll convertible with `.to_lines(&MouseScrollPixelsPerLine)`). The built-in `bevy_camera_controller` 0.20.1 has `free_camera`, `pan_camera` (2D) and a new CAD-style `pan_orbit_camera` — **no third-person/follow controller**. Of third-party crates only `bevy_panorbit_camera` 0.36 targets Bevy 0.20 (and it's also an orbit-a-point viewer, not a character camera). Write your own (~150 lines).

### Cited Findings
- `CursorOptions` implements `Component` in bevy 0.20.0: `pub struct CursorOptions { pub visible: bool, pub grab_mode: CursorGrabMode, pub hit_test: bool }`; `CursorGrabMode::{None, Confined, Locked}`; macOS doesn't support `Confined` (falls back to `None`); X11 doesn't support `Locked` (falls back to `Confined`) — [docs.rs bevy 0.20.0 CursorOptions](https://docs.rs/bevy/0.20.0/bevy/window/struct.CursorOptions.html)
- Official grab pattern in `bevy_camera_controller` 0.20.1 `free_camera.rs`: query `Query<(&Window, &mut CursorOptions)>`; skip unfocused windows; set `grab_mode = CursorGrabMode::Locked; visible = false;` to grab, `CursorGrabMode::None; visible = true` to release — [free_camera.rs source](https://docs.rs/bevy_camera_controller/0.20.1/src/bevy_camera_controller/free_camera.rs.html)
- Same file, imports: `use bevy_input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseButton, MouseScrollPixelsPerLine};` `use bevy_window::{CursorGrabMode, CursorOptions, Window};`. Mouse look: `state.pitch = (state.pitch - accumulated_mouse_motion.delta.y * RADIANS_PER_DOT * config.sensitivity).clamp(-PI / 2., PI / 2.); state.yaw -= accumulated_mouse_motion.delta.x * RADIANS_PER_DOT * config.sensitivity;`. Scroll: `accumulated_mouse_scroll.to_lines(&mouse_scroll_conversion).delta.y` — [free_camera.rs](https://docs.rs/bevy_camera_controller/0.20.1/src/bevy_camera_controller/free_camera.rs.html)
- `FreeCameraPlugin` registers its controller in `RunFixedMainLoop` / `RunFixedMainLoopSystems::BeforeFixedMainLoop`, with the comment "This ordering is required so that both fixed update and update systems can see the results correctly" — [free_camera.rs](https://docs.rs/bevy_camera_controller/0.20.1/src/bevy_camera_controller/free_camera.rs.html)
- Official example `examples/camera/camera_orbit.rs` (v0.20.0): `use bevy::{input::mouse::AccumulatedMouseMotion, prelude::*};`, `CameraSettings { orbit_distance, pitch_speed, pitch_range: Range<f32>, roll_speed, yaw_speed }`, yaw/pitch via `camera.rotation.to_euler(EulerRot::YXZ)` and `Quat::from_euler(EulerRot::YXZ, yaw, pitch, roll)`, pitch clamped to `pitch_range` — [camera_orbit.rs v0.20.0](https://raw.githubusercontent.com/bevyengine/bevy/v0.20.0/examples/camera/camera_orbit.rs)
- `bevy_camera_controller` 0.20.1 modules (each behind a same-named cargo feature): `free_camera`, `pan_camera` (2D), `pan_orbit_camera`; no third-person controller — [docs.rs](https://docs.rs/bevy_camera_controller/latest/bevy_camera_controller/)
- Bevy 0.20 headline "Pan Orbit Camera": CAD-style controller upstreamed from `bevy_editor_cam`; `DefaultPanOrbitCameraPlugins` + `PanOrbitCamera` component; requires `MeshPickingPlugin` / `bevy_picking` for hit tests; example `camera/pan_orbit_camera_cad` — [Bevy 0.20 notes](https://bevy.org/news/bevy-0-20/), [pan_orbit_camera docs](https://docs.rs/bevy_camera_controller/latest/bevy_camera_controller/pan_orbit_camera/index.html)
- Third-party crates (crates.io API, checked 2026-12-07):
  - `bevy_panorbit_camera` 0.36.0 (2026-10-20), depends on `bevy ^0.20` (+ optional `bevy_egui ^0.43`); actively released every Bevy version — [versions](https://crates.io/api/v1/crates/bevy_panorbit_camera/versions), [deps](https://crates.io/api/v1/crates/bevy_panorbit_camera/0.36.0/dependencies)
  - `bevy_third_person_camera` 0.4.0 (2026-03-05), depends on `bevy ^0.18` and pulls `avian3d ^0.6.0-rc.1` + `bevy_unified_input ^0.2` — **not compatible with 0.20**, and drags a physics engine — [versions](https://crates.io/api/v1/crates/bevy_third_person_camera/versions), [deps](https://crates.io/api/v1/crates/bevy_third_person_camera/0.4.0/dependencies)
  - `smooth-bevy-cameras` 0.14.0 (2025-05-03), `bevy ^0.16` — **unmaintained relative to 0.20** — [versions](https://crates.io/api/v1/crates/smooth-bevy-cameras/versions), [deps](https://crates.io/api/v1/crates/smooth-bevy-cameras/0.14.0/dependencies)

### Inferences
- No crate fits: the only 0.20-compatible ones are orbit-a-point viewers without voxel collision, and the project's AGENTS.md forbids crates targeting another Bevy version. A hand-written controller is the right call; copy the cursor-grab and mouse-reading idioms from `free_camera.rs`.
- Since the workspace uses `default-features = false`, the client must enable the Bevy features providing `bevy_window`/`bevy_input` (it surely already does for rendering); `bevy_camera_controller` is not needed at all.
- Grab cursor on left-click into the window / toggle with a key (Esc or Alt to release, for UI); release on focus loss. For MMO-style "hold right mouse to look", set `Locked` while held and `None` on release.

### Gaps
- Exact `RADIANS_PER_DOT` value and whether `AccumulatedMouseScroll::to_lines` is new in 0.20 vs earlier were not verified.
- Windows support for `CursorGrabMode::Locked` is implied but not stated explicitly in the docs page fetched.

## 3. Rendering a fixed-tick simulation smoothly: interpolation, where the camera reads, system ordering

### Takeaway
Keep the authoritative sim state (position) separate from the visual `Transform`, record previous/current sim positions per tick, and every frame set `Transform = lerp(prev, curr, Time<Fixed>::overstep_fraction())` in `RunFixedMainLoopSystems::AfterFixedMainLoop`; the camera then follows the *interpolated* Transform afterwards (same set, chained, or Update/PostUpdate before transform propagation). Camera *rotation* from mouse must run in `BeforeFixedMainLoop` so the tick sees the current yaw. `bevy_transform_interpolation` 0.6 (Bevy 0.20) automates the lerp if the sim mutates `Transform` directly.

### Cited Findings
**Official example `examples/movement/physics_in_fixed_timestep.rs` at v0.20.0** — [source](https://raw.githubusercontent.com/bevyengine/bevy/v0.20.0/examples/movement/physics_in_fixed_timestep.rs)
- Components: `AccumulatedInput { movement: Vec2 }`, `Velocity(Vec3)`, `PhysicalTranslation(Vec3)` (true sim position), `PreviousPhysicalTranslation(Vec3)`, visual `Transform`, `CameraSensitivity(Vec2)`.
- Schedules: `RunFixedMainLoopSystems::BeforeFixedMainLoop`: `(rotate_camera, accumulate_input).chain()`; `FixedUpdate`: `advance_physics`; `RunFixedMainLoopSystems::AfterFixedMainLoop`: `(clear_input.run_if(did_fixed_timestep_run_this_frame), interpolate_rendered_transform, translate_camera).chain()`; plus `PreUpdate: clear_fixed_timestep_flag`, `FixedPreUpdate: set_fixed_time_step_flag`.
- `advance_physics` copies current -> `PreviousPhysicalTranslation` then integrates with `fixed_time.delta_secs()`.
- Interpolation: `let alpha = fixed_time.overstep_fraction(); let rendered_translation = previous.lerp(current, alpha); transform.translation = rendered_translation;`
- Rationale in comments: cameras "should update as often as possible" or movement looks choppy at sim rate; camera rotation must happen before the fixed step because it "determines which direction the player moves when pressing 'W'"; running it in `Update` "would be too late", running it in `FixedUpdate` "would sometimes not register player input, as that schedule may run zero times per frame".
- Input is cleared *after* the fixed loop, and only on frames where a fixed step actually ran (`DidFixedTimestepRunThisFrame` flag set in `FixedPreUpdate`, cleared in `PreUpdate`), so input isn't lost on frames with zero ticks.
- `translate_camera` copies the player's interpolated `Transform.translation` in `AfterFixedMainLoop`.

**`bevy_transform_interpolation`** — [README](https://raw.githubusercontent.com/Jondolf/bevy_transform_interpolation/main/README.md)
- Compatibility: Bevy 0.20 -> 0.6, 0.19 -> 0.5, 0.18 -> 0.4, 0.17 -> 0.3. 0.6.0 published 2026-10-18 ([crates.io](https://crates.io/api/v1/crates/bevy_transform_interpolation/versions)).
- Opt-in `TransformInterpolation` component (or `TransformInterpolationPlugin::interpolate_all()`), per-property `TranslationInterpolation`/`RotationInterpolation`/`ScaleInterpolation`, opt-outs `NoTranslationEasing` etc., `TransformExtrapolationPlugin`, `TransformHermiteEasingPlugin`.
- Records start state in `FixedFirst`, end state in `FixedLast`; easing runs in `RunFixedMainLoop` right after `FixedMain`, before `Update`. Changing `Transform` outside the fixed schedules clears easing (acts as teleport/reset).

### Inferences
- For this project, the explicit pattern (sim position component in `game_sim`, visual `Transform` owned by `game_client`) is preferable to `bevy_transform_interpolation`: `game_sim` should not depend on `Transform` semantics shared with rendering, and lightyear's own prediction/correction smoothing will later want to own the visual layer. The example's ~20 lines are enough; the crate is the fallback if many entities need it. Note: lightyear 0.31 has its own frame interpolation / correction features (see netcode research) — avoid double interpolation.
- Recommended ordering for the client:
  1. `BeforeFixedMainLoop`: grab/cursor, mouse look -> `CameraRig.yaw/pitch`, sample keyboard -> input buffer (chained).
  2. `FixedUpdate` (`game_sim`): consume one input per tick, step sim, store prev/curr.
  3. `AfterFixedMainLoop`: interpolate player visual Transform, then camera follow + voxel collision + write camera Transform (chained). Alternatively camera in `PostUpdate` before `TransformSystems::Propagate`; either way, after interpolation.
- Teleports/respawns: set prev = curr on teleport, or the visual will streak across the map for one tick.

### Gaps
- Exact name of the transform-propagation system set in 0.20 (`TransformSystems::Propagate` in recent versions) was not re-verified for 0.20.

## 4. Input collection for a prediction-friendly sim (one input per tick, camera-relative, no lost jumps)

### Takeaway
Sample every frame, but *latch* edge-triggered actions: a jump pressed between ticks sets a sticky flag that is consumed (cleared) only by the tick that uses it; continuous axes (WASD) are read as "current state" at tick time. The movement direction should be stored as the camera yaw (quantized angle) + local WASD axes in the per-tick input, so the server/sim computes the world direction deterministically.

### Cited Findings
- Bevy's example clears accumulated input only after a frame where `FixedUpdate` actually ran, precisely because `FixedUpdate` "may run zero times per frame" — [physics_in_fixed_timestep.rs v0.20.0](https://raw.githubusercontent.com/bevyengine/bevy/v0.20.0/examples/movement/physics_in_fixed_timestep.rs)
- The example computes the world-space move direction from the camera-relative WASD in `BeforeFixedMainLoop` (`accumulate_input` writes `velocity` from the camera-relative direction × `SPEED` 4.0) — [same source](https://raw.githubusercontent.com/bevyengine/bevy/v0.20.0/examples/movement/physics_in_fixed_timestep.rs)

### Inferences
- The example's "clear after a frame where a tick ran" has a subtle flaw for prediction: if one frame runs **2+** ticks, both see the same jump. For a networked sim, consume the jump flag in the first tick that reads it (e.g. a `PendingJump(bool)` resource set in `BeforeFixedMainLoop` on `just_pressed`, taken via `std::mem::take` when building the tick's input). Conversely, with a high frame rate the "clear every frame" approach would lose a press if no tick runs that frame — latching fixes both.
- Per-tick input struct (intent, per invariant #1): `{ move_axes: i8 x/z in {-1,0,1} (or quantized), yaw: u16 quantized, jump: bool }`. Sending the yaw rather than a world vector keeps it bounded and lets the server validate. The sim does `dir = Quat::from_rotation_y(yaw) * Vec3::new(x, 0, -z)` normalized, ignoring pitch.
- With lightyear the per-tick input is typically written in a fixed-tick input-buffering schedule (FixedPreUpdate) — verify in the netcode notes; the latch pattern stays the same, only the place where it is consumed changes.
- Mouse look itself must never go through the tick: it applies to the camera every frame (only the resulting yaw is sampled into the tick input).

### Gaps
- No primary source found specifically documenting jump-latching for Bevy fixed timesteps; the recommendation is an inference from the example's comments and standard practice.
- lightyear 0.31 input system set names not checked here (out of scope; see netcode research).

## 5. Movement relative to camera: face-movement vs strafing, what suits a cartoon MMO

### Takeaway
Two conventions: (a) "action/adventure" — character turns to face its movement direction, camera orbits freely (Zelda/Cube World/Hytale-style third person); (b) "MMO strafe" — character faces camera yaw, A/D strafe (WoW right-mouse held). For a cartoon voxel MMO, default to (a) with smooth turning, and switch to (b) while the right mouse button is held (WoW hybrid) or when aiming/in combat.

### Cited Findings
- WoW: right mouse held = character turns with camera (strafe-style); left mouse held = free orbit without turning — [Engadget](https://www.engadget.com/2010/02/25/wow-rookie-effective-movement-and-camera-use/); popular player setup strafes on A/D while holding right-click — [PC Gamer](https://www.pcgamer.com/au/how-do-you-move-your-mmo-character-and-are-you-doing-it-wrong/)
- Context-sensitive framing/blending between exploration and combat camera parameter sets — [Moonjump](https://moonjump.com/game-dev-mechanics-third-person-camera-systems-how-it-works/)

### Inferences
- Facing is presentation as long as the sim only needs the move direction; but if facing affects gameplay (melee arcs, projectiles) it must be part of the sim/input (send yaw), not computed only client-side.
- Facing smoothing: rotate the visual toward `atan2(dir)` with exponential damping (λ≈10–15) in the client; snap if the angle delta is huge only for teleports.
- Keep "camera-relative" based on yaw at *input sampling time*, not at render time, otherwise the direction changes between sampling and the tick.

### Gaps
- No primary source for Hytale's or Cube World's exact control scheme.

## 6. Temporary player visual (capsule) and keeping the camera from clipping into the player

### Takeaway
Spawn a `Mesh3d(meshes.add(Capsule3d::new(radius, length)))` + `MeshMaterial3d` as a child of (or synced to) the interpolated player entity, offset so its feet are at the sim origin. Prevent the camera from entering the player by clamping minimum distance (Veloren: 2.0 in third person, with a switch to first person below ~2.35) and by fading/hiding the character mesh when the camera distance falls under ~1 body radius after terrain collision.

### Cited Findings
- Veloren: third-person `tgt_dist` floored at `2.0`; zooming below `2.35` switches to first person — [camera.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/camera.rs)
- Veloren uses a very small near plane (`NEAR_PLANE = 0.0625`) and pads the collision rays toward near-plane corners, so the near plane never intersects terrain — [camera.rs](https://gitlab.com/veloren/veloren/-/raw/master/voxygen/src/scene/camera.rs)
- WoW-like occluder handling exists in other engines as "occluder fading" — [awake PR #1376](https://github.com/awakekt/awake/pull/1376)

### Inferences
- Bevy 0.20 primitive names (`Capsule3d`, `Mesh3d`, `MeshMaterial3d<StandardMaterial>`) are stable since 0.15 but were not individually re-verified on docs.rs 0.20; `Capsule3d::new(radius, length)` has `length` = cylinder part only, centered on origin, so offset by `radius + length/2` to put feet at y=0.
- When terrain collision pushes the camera closer than ~0.6–0.8 m to the pivot, hide the capsule (`Visibility::Hidden`) or switch to a dithered/transparent material; simplest first version: hide below a threshold.
- Pivot should be at head height (not the capsule center), so even at minimum distance the camera looks over the character, not into it.
- With the toon outline (bevy_mod_outline) on the character, a too-close camera shows a thick outline shell; another reason for the hide threshold.

### Gaps
- No Bevy-specific source on hiding the player mesh when the camera is close; recommendation is an inference.
