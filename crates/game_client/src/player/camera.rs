//! Hand-written player camera (no Bevy 0.20 crate offers one, see the "Local playable voxel
//! loop" report): first person at the eyes, or a third-person orbit (F5 switches, the
//! `orbit_camera.first_person` setting picks the start; the player sees its own body from its eyes,
//! `character::animation`): mouse yaw/pitch, scroll zoom in third
//! person (except while the local player flies: the wheel sets the fly speed then,
//! `control::scroll_fly_speed`), pivot at eye height above the [`CameraTarget`], voxel
//! collision "fast in, slow out".
//!
//! Presentation only: the simulation never reads the camera, except its yaw sampled into
//! `MoveInput` (see [`OrbitCamera::move_yaw`]).

use std::f32::consts::{FRAC_PI_2, TAU};

use bevy::{
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollPixelsPerLine},
    prelude::*,
    window::{CursorGrabMode, CursorOptions, PrimaryWindow},
};
use game_voxel::{
    BlockPos,
    raycast::{RayCell, raycast_cells},
};

use game_sim::{Blocks, Bodies, BodyState, MoveState, VoxelWorld};

mod eye;

use eye::EyeSmoothing;

use crate::debug_options::free_camera::camera_attached;
use crate::local_player::{CameraTarget, EasedCorrection, LocalPlayer, PlayerCamera};
use crate::player::PlayerControlSystems;
use crate::player::control::wheel_sets_fly_speed;
use crate::player::input_gate::player_controls_active;
use crate::terrain::chunks;
use crate::units::to_blocks_f32;

/// Pitch range; negative looks down. Also the range `game/look` accepts.
pub const PITCH_MIN: f32 = -80.0 * TAU / 360.0;
pub const PITCH_MAX: f32 = 60.0 * TAU / 360.0;
/// Pitch range in first person: almost straight down and up.
pub const FIRST_PERSON_PITCH: f32 = 89.0 * TAU / 360.0;
/// Orbit camera tunables (INV-22): `Default` is the code default, the `orbit_camera` section
/// of the client's `client.ron` (`crate::settings`) overrides it. The section's ranges of
/// `zoom_min` and `zoom_max` do not overlap, so the zoom range is never empty.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct OrbitCameraSettings {
    /// Radians per mouse count (same order as Bevy's `physics_in_fixed_timestep` example).
    pub mouse_sensitivity: f32,
    /// The mouse turns the camera the other way, sideways and up or down.
    pub invert_x: bool,
    pub invert_y: bool,
    /// Nearest scroll zoom, in blocks behind the pivot.
    pub zoom_min: f32,
    /// Farthest scroll zoom, in blocks behind the pivot.
    pub zoom_max: f32,
    /// Blocks of zoom per scroll line.
    pub zoom_per_line: f32,
    /// Distance smoothing rate (1/s): scroll zoom and easing back out after a collision.
    pub distance_lambda: f32,
    /// Kept between the camera and the first solid block, in blocks.
    pub collision_margin: f32,
    /// Half size of the square of extra collision rays around the camera (near-plane
    /// padding), in blocks.
    pub collision_spread: f32,
    /// Below this camera distance the target's mesh is hidden (we would see inside it).
    pub hide_target_distance: f32,
    /// Whether a session starts in first person (F5 switches during play).
    pub first_person: bool,
    /// Whether the player sees its own body in first person.
    pub first_person_body: bool,
    /// How much the view moves with one's steps in first person, from 0 (not at all) to 1.
    pub view_bob: f32,
    /// How fast the eye catches up after a step up or down a partial block, or a change of
    /// posture, in blocks per second (ADR 0008 amendment of 2026-12-19); 0 shows the step as it is.
    pub step_smoothing_rate: f32,
    /// The most the eye lags behind a step, in blocks; a bigger move is shown as it is.
    pub step_smoothing_max: f32,
    /// How fast the drawn player joins its position after a correction of the server's (ADR
    /// 0070), per second: a third of the way is left after `1 / rate` seconds; 0 shows the
    /// correction as it is.
    pub correction_smoothing_rate: f32,
    /// The longest correction eased in, in blocks; a longer one is a teleport.
    pub correction_smoothing_max: f32,
}

impl Default for OrbitCameraSettings {
    fn default() -> Self {
        Self {
            mouse_sensitivity: 0.003,
            invert_x: false,
            invert_y: false,
            zoom_min: 2.0,
            zoom_max: 15.0,
            zoom_per_line: 1.0,
            distance_lambda: 5.0,
            collision_margin: 0.2,
            collision_spread: 0.25,
            hide_target_distance: 0.7,
            first_person: true,
            first_person_body: true,
            view_bob: 0.0,
            step_smoothing_rate: 2.5,
            step_smoothing_max: 0.5625,
            correction_smoothing_rate: 15.0,
            correction_smoothing_max: 1.5,
        }
    }
}

impl OrbitCameraSettings {
    /// Radians right and down for a mouse movement.
    fn turn(&self, motion: Vec2) -> Vec2 {
        let sign = |invert: bool| if invert { -1.0 } else { 1.0 };
        motion * self.mouse_sensitivity * Vec2::new(sign(self.invert_x), sign(self.invert_y))
    }
}

/// How far the view goes with a step, in blocks: to each side once a cycle of the legs, and up and
/// down at each foot. Less than what is kept above any eyes and in front of them.
const BOB: Vec2 = Vec2::new(0.03, 0.035);

/// Where this client's player is in its steps, for the view to follow: the legs' own cycle, written
/// where its model is animated.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct Steps {
    /// How far in the cycle of its legs, from 0 to 1.
    pub phase: f32,
    /// How much it steps, from 0 to 1.
    pub amount: f32,
}

impl Steps {
    /// How far the view is moved, to the right and up, in blocks.
    fn bob(self) -> Vec2 {
        let (across, along) = (self.phase * TAU).sin_cos();
        // Down and up again at each foot, twice a cycle.
        let up = along * along - 1.0;
        Vec2::new(across, up) * BOB * self.amount
    }
}

/// How far the view leans to a side, in radians: about where it looks, so that the aim stays. Written by
/// what shakes it.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct Lean(pub f32);

#[derive(Component)]
#[require(PlayerCamera)]
pub struct OrbitCamera {
    /// Radians, same convention as `Quat::from_rotation_y`: 0 looks towards -Z.
    pub yaw: f32,
    /// Radians, negative looks down.
    pub pitch: f32,
    /// Wanted distance (scroll).
    zoom: f32,
    /// Current distance after smoothing and collision.
    distance: f32,
    /// At the eyes (first person) rather than orbiting behind them; `None` until the setting
    /// is read when the camera first follows a target.
    pub first_person: Option<bool>,
    /// The eye's lag over steps (presentation only).
    eye: EyeSmoothing,
    /// See [`Self::eyes`].
    eyes: Option<Vec3>,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: -0.35,
            zoom: 6.0,
            distance: 6.0,
            first_person: None,
            eye: EyeSmoothing::default(),
            eyes: None,
        }
    }
}

impl OrbitCamera {
    /// Where the camera is from its target's feet, while it is its eyes: `None` in third person, and
    /// while the free camera has it.
    pub fn eyes(&self) -> Option<Vec3> {
        self.eyes
    }

    #[cfg(test)]
    pub(crate) fn see_from(&mut self, eyes: Option<Vec3>) {
        self.eyes = eyes;
    }

    /// Camera yaw in the `game_protocol::MoveInput::yaw` convention.
    pub fn move_yaw(&self) -> u16 {
        yaw_to_u16(self.yaw)
    }

    /// Camera pitch in the `game_protocol::MoveInput::pitch` convention.
    pub fn move_pitch(&self) -> i8 {
        pitch_to_i8(self.pitch)
    }

    fn rotation(&self) -> Quat {
        Quat::from_euler(EulerRot::YXZ, self.yaw, self.pitch, 0.0)
    }

    /// The pitch range of the current view.
    #[must_use]
    pub fn pitch_range(&self) -> (f32, f32) {
        if self.first_person == Some(true) {
            (-FIRST_PERSON_PITCH, FIRST_PERSON_PITCH)
        } else {
            (PITCH_MIN, PITCH_MAX)
        }
    }

    /// Switches between first and third person (the pitch kept within the new view's range;
    /// back in third person the camera eases out from the eyes).
    pub fn switch_view(&mut self) {
        self.first_person = Some(self.first_person != Some(true));
        let (low, high) = self.pitch_range();
        self.pitch = self.pitch.max(low).min(high);
        self.distance = 0.0;
    }
}

pub fn plugin(app: &mut App) {
    crate::input::ensure(app);
    crate::session::reset_on_leave::<GameHasCursor>(app);
    app.init_resource::<OrbitCameraSettings>()
        .init_resource::<Lean>()
        .init_resource::<GameHasCursor>()
        .add_systems(
            OnExit(crate::app_state::AppState::Session),
            (
                release_cursor,
                forget_view.in_set(crate::session::SessionReset),
            ),
        )
        .add_systems(
            RunFixedMainLoop,
            // Before the fixed loop: the tick must see this frame's yaw (Bevy's
            // `physics_in_fixed_timestep` example).
            // Off while the F4 free camera drives the camera and the cursor, the pause menu
            // is open, or a text field has focus.
            (grab_cursor, switch_view, mouse_look)
                .chain()
                .run_if(player_controls_active)
                // The menus own the mouse outside a session.
                .run_if(in_state(crate::app_state::AppState::Session))
                .in_set(PlayerControlSystems)
                .in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
        )
        .add_systems(
            RunFixedMainLoop,
            // After the fixed loop: follows the (future) interpolated target position.
            (
                follow_target
                    .run_if(camera_attached)
                    // Not before the handshake installs the registry.
                    .run_if(resource_exists::<Blocks>),
                leave_eyes.run_if(not(camera_attached)),
            )
                .chain()
                .in_set(RunFixedMainLoopSystems::AfterFixedMainLoop),
        );
    crate::session::reset_on_leave::<Lean>(app);
}

/// Each session starts in the view the settings pick, not in the last session's.
fn forget_view(mut cameras: Query<'_, '_, &mut OrbitCamera>) {
    for mut orbit in &mut cameras {
        orbit.first_person = None;
        orbit.eye = EyeSmoothing::default();
        orbit.eyes = None;
    }
}

/// The free camera has the view: the player is seen from outside, whole.
fn leave_eyes(mut cameras: Query<'_, '_, &mut OrbitCamera>) {
    for mut orbit in &mut cameras {
        if orbit.eyes.is_some() {
            orbit.eyes = None;
        }
    }
}

/// The game had the cursor when the player's controls were last on. A screen that opens then frees it
/// ([`release_cursor`]), and [`grab_cursor`] takes it back once that is closed.
#[derive(Resource, Default, Debug)]
pub(crate) struct GameHasCursor(bool);

/// Leaving a session gives the cursor back to the menus; so does all that opens over the game.
pub fn release_cursor(mut cursors: Query<'_, '_, &mut CursorOptions, With<PrimaryWindow>>) {
    for mut cursor in &mut cursors {
        cursor.grab_mode = CursorGrabMode::None;
        cursor.visible = true;
    }
}

/// Left click, or a button of a controller, grabs and hides the cursor, Escape (or losing focus) releases it. Freed by what opened over
/// the game, it is grabbed again without a click: this runs only while the player's controls are on.
pub(crate) fn grab_cursor(
    mut windows: Query<'_, '_, (&Window, &mut CursorOptions), With<PrimaryWindow>>,
    mouse: Res<'_, ButtonInput<MouseButton>>,
    keys: Res<'_, ButtonInput<KeyCode>>,
    pads: Query<'_, '_, &Gamepad>,
    mut had: ResMut<'_, GameHasCursor>,
) {
    let Ok((window, mut cursor)) = windows.single_mut() else {
        return;
    };
    if cursor.grab_mode != CursorGrabMode::None {
        had.0 = window.focused && !keys.just_pressed(KeyCode::Escape);
        if !had.0 {
            cursor.grab_mode = CursorGrabMode::None;
            cursor.visible = true;
        }
    } else if window.focused
        && (had.0
            || mouse.just_pressed(MouseButton::Left)
            || pads
                .iter()
                .any(|pad| pad.get_just_pressed().next().is_some()))
    {
        // Whatever Escape does here: the one that closes the pause is still pressed.
        had.0 = true;
        cursor.grab_mode = CursorGrabMode::Locked;
        cursor.visible = false;
    }
}

/// The view action switches between first and third person.
pub(crate) fn switch_view(
    actions: crate::input::Actions<'_, '_>,
    mut cameras: Query<'_, '_, &mut OrbitCamera>,
) {
    if actions.just_pressed(crate::input::action::VIEW) {
        for mut orbit in &mut cameras {
            orbit.switch_view();
        }
    }
}

pub(crate) fn mouse_look(
    windows: Query<'_, '_, &CursorOptions, With<PrimaryWindow>>,
    motion: Res<'_, AccumulatedMouseMotion>,
    scroll: Res<'_, AccumulatedMouseScroll>,
    pixels_per_line: Res<'_, MouseScrollPixelsPerLine>,
    players: Query<'_, '_, &MoveState, With<LocalPlayer>>,
    settings: Res<'_, OrbitCameraSettings>,
    mut cameras: Query<'_, '_, &mut OrbitCamera>,
) {
    let Ok(mut orbit) = cameras.single_mut() else {
        return;
    };
    // While flying, the wheel is the fly speed's (ADR 0026 amendment); in first person it does
    // nothing.
    if !wheel_sets_fly_speed(&players) && orbit.first_person != Some(true) {
        let lines = scroll.to_lines(&pixels_per_line).delta.y;
        // `max` then `min`, not `clamp`, which panics if a value set in code has
        // `zoom_min > zoom_max`.
        orbit.zoom = (orbit.zoom - lines * settings.zoom_per_line)
            .max(settings.zoom_min)
            .min(settings.zoom_max);
    }
    if windows
        .single()
        .is_ok_and(|cursor| cursor.grab_mode != CursorGrabMode::None)
    {
        // Not scaled by dt: the motion is already the whole frame's movement.
        let turn = settings.turn(motion.delta);
        orbit.yaw = (orbit.yaw - turn.x).rem_euclid(TAU);
        let (low, high) = orbit.pitch_range();
        orbit.pitch = (orbit.pitch - turn.y).max(low).min(high);
    }
}

pub fn follow_target(
    time: Res<'_, Time>,
    world: Res<'_, VoxelWorld>,
    blocks: Res<'_, Blocks>,
    bodies: Res<'_, Bodies>,
    (settings, steps, lean): (
        Res<'_, OrbitCameraSettings>,
        Option<Res<'_, Steps>>,
        Option<Res<'_, Lean>>,
    ),
    mut cameras: Query<'_, '_, (&mut OrbitCamera, &mut Transform)>,
    mut targets: Query<
        '_,
        '_,
        (
            &Transform,
            &mut Visibility,
            Option<&MoveState>,
            Option<&EasedCorrection>,
            Option<&BodyState>,
        ),
        (With<CameraTarget>, Without<OrbitCamera>),
    >,
) {
    let (Ok((mut orbit, mut transform)), Ok((target, mut visibility, movement, correction, body))) =
        (cameras.single_mut(), targets.single_mut())
    else {
        return;
    };
    let first_person = *orbit.first_person.get_or_insert(settings.first_person);
    let rotation = orbit.rotation();
    let leaning = rotation * Quat::from_rotation_z(lean.map_or(0.0, |lean| lean.0));
    // The eye lags over a step; the aim's reach still reads the real eye. A correction
    // eased in is no step: its way back would be smoothed twice.
    let eased = correction.map_or(0.0, |correction| correction.offset().y);
    let lag = orbit.eye.update(
        target.translation.y - eased,
        movement.is_some_and(|movement| movement.on_ground),
        time.delta_secs(),
        settings.step_smoothing_rate,
        settings.step_smoothing_max,
    );
    let eyes = to_blocks_f32(bodies.of(body).eyes);
    let shown = orbit
        .eye
        .height(eyes, time.delta_secs(), settings.step_smoothing_rate);
    // Behind a step up, a low body's view would lag into the block it stands on.
    let mut raised = shown - eyes + lag.max(-shown / 2.0);
    if shown > eyes && raised > 0.0 {
        // Gone low under a ceiling, the view must not lag inside it: the aim would start there.
        raised = camera_distance(
            target.translation + Vec3::Y * eyes,
            Vec3::Y,
            Vec3::X,
            Vec3::Z,
            raised,
            &settings,
            |p| chunks::collision_cell(&world, &blocks, p),
        );
    }
    let pivot = target.translation + Vec3::Y * (eyes + raised);
    if first_person {
        // At the eyes. The player's own body is put under them, without its head
        // (`character::own_view`).
        let bob = steps.map_or(Vec2::ZERO, |steps| steps.bob()) * settings.view_bob;
        let eyes = pivot + Quat::from_rotation_y(orbit.yaw) * bob.extend(0.0);
        *transform = Transform::from_translation(eyes).with_rotation(leaning);
        orbit.eyes = Some(eyes - target.translation);
        visibility.set_if_neq(if settings.first_person_body {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
        return;
    }
    orbit.eyes = None;
    let back = rotation * Vec3::Z;
    let allowed = camera_distance(
        pivot,
        back,
        rotation * Vec3::X,
        rotation * Vec3::Y,
        orbit.zoom,
        &settings,
        |p| chunks::collision_cell(&world, &blocks, p),
    );
    // Smooth towards the zoom, but never stay behind a wall: pull in instantly.
    let t = 1.0 - (-settings.distance_lambda * time.delta_secs()).exp();
    orbit.distance = (orbit.distance + (orbit.zoom - orbit.distance) * t).min(allowed);

    *transform = Transform::from_translation(pivot + back * orbit.distance).with_rotation(leaning);
    visibility.set_if_neq(if orbit.distance < settings.hide_target_distance {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    });
}

/// How far behind `pivot` (along the unit vector `back`) the camera can sit, up to `wanted`,
/// without terrain between the pivot and the camera. Casts a centre ray plus four rays
/// towards the corners of a small square around the camera (`right`, `up`: unit vectors of
/// the camera; half size [`OrbitCameraSettings::collision_spread`]), like Veloren, and stops
/// [`OrbitCameraSettings::collision_margin`] in front of a hit. Each cell stops the rays with
/// its block's collision shape (`chunks::collision_cell`). Unknown blocks do not
/// block.
pub fn camera_distance<'a>(
    pivot: Vec3,
    back: Vec3,
    right: Vec3,
    up: Vec3,
    wanted: f32,
    settings: &OrbitCameraSettings,
    mut cell_of: impl FnMut(BlockPos) -> RayCell<'a>,
) -> f32 {
    let mut distance = wanted;
    for (dx, dy) in [
        (0.0, 0.0),
        (-1.0, -1.0),
        (1.0, -1.0),
        (-1.0, 1.0),
        (1.0, 1.0),
    ] {
        let ray = back * wanted + (right * dx + up * dy) * settings.collision_spread;
        let length = ray.length();
        if let Some(hit) = raycast_cells(pivot.into(), ray.into(), length, &mut cell_of) {
            // Projected on `back`: how far behind the pivot this ray gets.
            let along = hit.distance * ray.dot(back) / length;
            distance = distance.min(along - settings.collision_margin);
        }
    }
    distance.max(0.0)
}

/// `pitch` (radians, positive up) in the `game_protocol::MoveInput::pitch` convention: 127 for a
/// quarter turn up.
pub fn pitch_to_i8(pitch: f32) -> i8 {
    // An `as` cast saturates, and makes 0 of a NaN.
    ((pitch / FRAC_PI_2 * 127.0).round() as i8).max(-127)
}

/// Radians (`Quat::from_rotation_y` convention, 0 = -Z) to the `MoveInput` yaw: one unit is
/// 2π/65536, wrapping.
pub fn yaw_to_u16(yaw: f32) -> u16 {
    // `as` saturates on overflow and maps NaN to 0; 65536 wraps to 0 through `u32`.
    ((yaw.rem_euclid(TAU) / TAU * 65_536.0).round() as u32 & 0xFFFF) as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu::DeathScreen;

    /// In play, in a focused window whose cursor is free.
    fn in_play() -> App {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<GameHasCursor>()
            .add_systems(Update, grab_cursor.run_if(player_controls_active));
        let window = Window {
            focused: true,
            ..Window::default()
        };
        app.world_mut().spawn((window, PrimaryWindow));
        app
    }

    /// Whether the game has the cursor after a frame.
    fn grabbed(app: &mut App) -> bool {
        app.update();
        let world = app.world_mut();
        world.resource_mut::<ButtonInput<MouseButton>>().clear();
        world.resource_mut::<ButtonInput<KeyCode>>().clear();
        let cursor = world.query::<&CursorOptions>().single(world).unwrap();
        assert_eq!(cursor.visible, cursor.grab_mode == CursorGrabMode::None);
        !cursor.visible
    }

    fn click(app: &mut App) {
        let mut mouse = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
        mouse.release(MouseButton::Left);
        mouse.press(MouseButton::Left);
    }

    fn escape(app: &mut App) {
        let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        keys.release(KeyCode::Escape);
        keys.press(KeyCode::Escape);
    }

    fn focus(app: &mut App, focused: bool) {
        let world = app.world_mut();
        let mut windows = world.query::<&mut Window>();
        windows.single_mut(world).unwrap().focused = focused;
    }

    /// What opens over the game, as each of them does it.
    fn open(app: &mut App) -> Entity {
        app.world_mut().run_system_cached(release_cursor).unwrap();
        app.world_mut().spawn(DeathScreen).id()
    }

    /// Failed before: a click was asked for after each screen.
    #[test]
    fn the_game_takes_the_cursor_back_when_a_screen_closes() {
        let mut app = in_play();
        assert!(!grabbed(&mut app), "not before the first click");
        click(&mut app);
        assert!(grabbed(&mut app));
        let screen = open(&mut app);
        assert!(!grabbed(&mut app));
        assert!(!grabbed(&mut app), "free as long as it is open");
        app.world_mut().despawn(screen);
        // Closed with Escape, which is still pressed in that frame.
        escape(&mut app);
        assert!(grabbed(&mut app));
        assert!(grabbed(&mut app));
    }

    #[test]
    fn a_cursor_the_game_had_not_stays_free_when_a_screen_closes() {
        let mut app = in_play();
        let screen = open(&mut app);
        assert!(!grabbed(&mut app));
        app.world_mut().despawn(screen);
        assert!(!grabbed(&mut app));
    }

    /// Another window's cursor is never taken. A screen closed meanwhile gives it back with the focus; one lost in
    /// play asks for a click.
    #[test]
    fn nothing_is_grabbed_in_a_window_without_the_focus() {
        let mut app = in_play();
        click(&mut app);
        assert!(grabbed(&mut app));
        let screen = open(&mut app);
        assert!(!grabbed(&mut app));
        focus(&mut app, false);
        app.world_mut().despawn(screen);
        assert!(!grabbed(&mut app));
        focus(&mut app, true);
        assert!(grabbed(&mut app));

        focus(&mut app, false);
        assert!(!grabbed(&mut app));
        focus(&mut app, true);
        assert!(!grabbed(&mut app));
        click(&mut app);
        assert!(grabbed(&mut app));
    }

    #[test]
    fn a_pitch_is_sent_in_127ths_of_a_quarter_turn() {
        for (pitch, sent) in [
            (0.0, 0),
            (FRAC_PI_2, 127),
            (-FRAC_PI_2, -127),
            (-10.0, -127),
            (10.0, 127),
            (FRAC_PI_2 / 2.0, 64),
            (f32::NAN, 0),
        ] {
            assert_eq!(pitch_to_i8(pitch), sent, "{pitch}");
        }
    }

    #[test]
    fn inverting_an_axis_turns_it_the_other_way() {
        let motion = Vec2::new(10.0, 4.0);
        let normal = OrbitCameraSettings::default();
        let turn = normal.turn(motion);
        assert!(turn.x > 0.0 && turn.y > 0.0);
        let both = OrbitCameraSettings {
            invert_x: true,
            invert_y: true,
            ..normal.clone()
        };
        assert_eq!(both.turn(motion), -turn);
        let only_y = OrbitCameraSettings {
            invert_y: true,
            ..normal
        };
        assert_eq!(only_y.turn(motion), Vec2::new(turn.x, -turn.y));
    }

    /// F5 switches the view; each view keeps the pitch in its own range.
    #[test]
    fn switching_the_view_keeps_the_pitch_in_range() {
        let mut orbit = OrbitCamera {
            first_person: Some(true),
            pitch: FIRST_PERSON_PITCH,
            ..OrbitCamera::default()
        };
        assert_eq!(
            orbit.pitch_range(),
            (-FIRST_PERSON_PITCH, FIRST_PERSON_PITCH)
        );
        orbit.switch_view();
        assert_eq!(orbit.first_person, Some(false));
        assert_eq!(orbit.pitch, PITCH_MAX, "looking up past the orbit's range");
        assert_eq!(orbit.distance, 0.0, "eases out from the eyes");
        orbit.switch_view();
        assert_eq!(orbit.first_person, Some(true));
        // Before the setting is read, the view is the orbit's.
        assert_eq!(OrbitCamera::default().pitch_range(), (PITCH_MIN, PITCH_MAX));
    }

    /// In first person the camera sits at the eyes and the player sees its own body, unless its
    /// settings say no; the setting picks the view the first time the camera follows its target.
    #[test]
    fn first_person_puts_the_camera_at_the_eyes() {
        let registry = game_content::test_support::shipped_registry();
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(VoxelWorld::default())
            .insert_resource(Blocks(registry))
            .insert_resource(OrbitCameraSettings::default())
            .insert_resource(crate::units::tall_body())
            // 50 ms a frame: the orbit eases out within a few seconds of updates.
            .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
                std::time::Duration::from_millis(50),
            ))
            .add_systems(Update, follow_target);
        let camera = app
            .world_mut()
            .spawn((OrbitCamera::default(), Transform::default()))
            .id();
        let feet = Vec3::new(3.0, 10.0, -2.0);
        let target = app
            .world_mut()
            .spawn((
                CameraTarget,
                Transform::from_translation(feet),
                Visibility::Inherited,
            ))
            .id();
        app.update();
        let at = app.world().get::<Transform>(camera).unwrap().translation;
        assert_eq!(at, feet + Vec3::Y * 2.75);
        let seen = |app: &App| app.world().get::<Visibility>(target).copied();
        assert_eq!(seen(&app), Some(Visibility::Inherited));
        let eyes = |app: &App| app.world().get::<OrbitCamera>(camera).unwrap().eyes();
        assert_eq!(eyes(&app), Some(Vec3::Y * 2.75));
        let body = |app: &mut App, shown: bool| {
            let mut settings = app.world_mut().resource_mut::<OrbitCameraSettings>();
            settings.first_person_body = shown;
            app.update();
        };
        body(&mut app, false);
        assert_eq!(seen(&app), Some(Visibility::Hidden));
        body(&mut app, true);
        // The free camera takes the view: nobody is in those eyes.
        app.world_mut().run_system_cached(leave_eyes).unwrap();
        assert_eq!(eyes(&app), None);
        app.update();
        assert!(eyes(&app).is_some());
        assert_eq!(
            app.world().get::<OrbitCamera>(camera).unwrap().first_person,
            Some(true)
        );
        // Third person: behind the eyes, the model shown again once far enough.
        app.world_mut()
            .get_mut::<OrbitCamera>(camera)
            .unwrap()
            .switch_view();
        for _ in 0..200 {
            app.update();
        }
        let at = app.world().get::<Transform>(camera).unwrap().translation;
        assert!(at.distance(feet + Vec3::Y * 2.75) > 1.0, "{at}");
        assert_eq!(eyes(&app), None);
        assert_eq!(
            app.world().get::<Visibility>(target),
            Some(&Visibility::Inherited)
        );
    }

    /// The view follows the steps by what the player asked for, not at all by default, and never as
    /// far as the ceiling a body stands under.
    #[test]
    fn the_view_moves_with_the_steps_only_when_asked() {
        assert_eq!(OrbitCameraSettings::default().view_bob, 0.0);
        for phase in 0_u8..=100 {
            let phase = f32::from(phase) / 100.0;
            let bob = Steps { phase, amount: 1.0 }.bob();
            assert!(bob.y <= 0.0 && bob.length() < 0.05, "{phase}: {bob}");
            let still = Steps { phase, amount: 0.0 }.bob();
            assert_eq!(still, Vec2::ZERO);
        }
        let ends = [0.0, 1.0].map(|phase| Steps { phase, amount: 1.0 }.bob());
        assert!(ends[0].distance(ends[1]) < 1e-5, "{ends:?}");
    }

    fn full_if(solid: bool) -> RayCell<'static> {
        if solid { RayCell::Full } else { RayCell::Empty }
    }

    /// The camera sees past a slab's empty half and stops at its half.
    #[test]
    fn the_camera_stops_at_a_slabs_half_only() {
        const SLAB: [game_voxel::shape::Box16; 1] = [game_voxel::shape::Box16 {
            min: [0, 0, 0],
            max: [16, 8, 16],
        }];
        let slabs = |p: BlockPos| {
            // One row of slabs, y = 10 (their half: 10 to 10.5).
            if p.z == 3 && p.y == 10 {
                RayCell::Boxes(std::borrow::Cow::Borrowed(&SLAB[..]))
            } else {
                RayCell::Empty
            }
        };
        // Level with the empty half: nothing in the way.
        let over = distance(
            Vec3::new(0.5, 10.9, 0.5),
            Vec3::Z,
            Vec3::X,
            Vec3::Y,
            6.0,
            slabs,
        );
        assert_eq!(over, 6.0);
        // Level with the half: stopped in front of z = 3.
        let into = distance(
            Vec3::new(0.5, 10.25, 0.5),
            Vec3::Z,
            Vec3::X,
            Vec3::Y,
            6.0,
            slabs,
        );
        assert!(into < 2.5 - margin() + 0.01, "{into}");
    }

    /// Wall of solid blocks filling the plane z = `wall_z` (all x, y).
    fn wall(wall_z: i32) -> impl FnMut(BlockPos) -> RayCell<'static> {
        move |p| {
            if p.z == wall_z {
                RayCell::Full
            } else {
                RayCell::Empty
            }
        }
    }

    /// [`camera_distance`] with the default settings.
    fn distance(
        pivot: Vec3,
        back: Vec3,
        right: Vec3,
        up: Vec3,
        wanted: f32,
        cell_of: impl FnMut(BlockPos) -> RayCell<'static>,
    ) -> f32 {
        camera_distance(
            pivot,
            back,
            right,
            up,
            wanted,
            &OrbitCameraSettings::default(),
            cell_of,
        )
    }

    fn margin() -> f32 {
        OrbitCameraSettings::default().collision_margin
    }

    #[test]
    fn camera_stops_in_front_of_a_wall() {
        // Pivot at z = 0.5, camera wanted 6 blocks behind (+Z), wall at z in [3, 4).
        let d = distance(
            Vec3::new(0.5, 10.5, 0.5),
            Vec3::Z,
            Vec3::X,
            Vec3::Y,
            6.0,
            wall(3),
        );
        assert!((d - (2.5 - margin())).abs() < 1e-4, "{d}");
    }

    #[test]
    fn camera_keeps_its_distance_without_obstacle() {
        let d = distance(Vec3::splat(0.5), Vec3::Z, Vec3::X, Vec3::Y, 6.0, wall(50));
        assert_eq!(d, 6.0);
    }

    #[test]
    fn corner_ray_catches_a_thin_pillar_beside_the_centre_ray() {
        // A one-block pillar at x = 1, off the centre ray (x = 0.9) but within the spread.
        let d = distance(
            Vec3::new(0.9, 10.5, 0.5),
            Vec3::Z,
            Vec3::X,
            Vec3::Y,
            6.0,
            |p| full_if(p.x == 1 && p.z == 4),
        );
        assert!(d < 6.0 - margin(), "{d}");
    }

    #[test]
    fn camera_never_goes_behind_the_pivot() {
        // Pivot inside a solid block.
        let d = distance(Vec3::splat(0.5), Vec3::Z, Vec3::X, Vec3::Y, 6.0, |_| {
            RayCell::Full
        });
        assert_eq!(d, 0.0);
    }

    #[test]
    fn unknown_blocks_do_not_pull_the_camera_in() {
        let d = distance(Vec3::splat(0.5), Vec3::Z, Vec3::X, Vec3::Y, 6.0, |_| {
            RayCell::Unknown
        });
        assert_eq!(d, 6.0);
    }

    /// ADR 0026 amendment: the wheel sets the fly speed level only while the local player
    /// flies, and zooms the orbit camera otherwise; each line goes to exactly one of them.
    #[test]
    fn the_wheel_sets_the_fly_speed_while_flying_and_zooms_otherwise() {
        use bevy::input::mouse::MouseScrollUnit;
        use game_protocol::MoveInput;
        use game_sim::{FLY_SPEED_MAX, FLY_SPEED_MIN, MoveAbilities};

        use crate::player::control::{FlySpeed, scroll_fly_speed};

        let mut app = App::new();
        app.init_resource::<AccumulatedMouseMotion>()
            .init_resource::<AccumulatedMouseScroll>()
            .init_resource::<MouseScrollPixelsPerLine>()
            .init_resource::<FlySpeed>()
            .init_resource::<OrbitCameraSettings>()
            .add_systems(Update, (scroll_fly_speed, mouse_look));
        let camera = app.world_mut().spawn(OrbitCamera::default()).id();
        let player = app
            .world_mut()
            .spawn((
                LocalPlayer,
                MoveState::default(),
                MoveAbilities {
                    fly: true,
                    max_fly_speed: FLY_SPEED_MAX,
                    noclip: false,
                    inert: false,
                    aloft: false,
                },
            ))
            .id();
        // One frame scrolling `delta` (up is positive), then the zoom and the level.
        let scroll = |app: &mut App, unit: MouseScrollUnit, delta: f32| {
            app.insert_resource(AccumulatedMouseScroll {
                unit,
                delta: Vec2::new(0.0, delta),
            });
            app.update();
            (
                app.world().get::<OrbitCamera>(camera).unwrap().zoom,
                app.world().resource::<FlySpeed>().level(),
            )
        };
        let lines = |app: &mut App, lines: f32| scroll(app, MouseScrollUnit::Line, lines);

        // Walking (and allowed to fly): the wheel zooms, the level stays the base one.
        assert_eq!(lines(&mut app, 2.0), (4.0, 0));

        // Flying: the wheel changes the level, the zoom stays.
        let flying = MoveState {
            prev_buttons: MoveInput::FLY,
            ..MoveState::default()
        };
        app.world_mut().entity_mut(player).insert(flying);
        assert_eq!(lines(&mut app, 2.0), (4.0, 2));
        assert_eq!(lines(&mut app, -1.0), (4.0, 1));
        // Bounded by the table, both ways.
        assert_eq!(lines(&mut app, 50.0), (4.0, FLY_SPEED_MAX));
        assert_eq!(lines(&mut app, -50.0), (4.0, FLY_SPEED_MIN));
        // Pixel scrolling (touchpad): half a line twice is one level.
        let half_line = 0.5 * MouseScrollPixelsPerLine::default();
        assert_eq!(
            scroll(&mut app, MouseScrollUnit::Pixel, half_line),
            (4.0, -4)
        );
        assert_eq!(
            scroll(&mut app, MouseScrollUnit::Pixel, half_line),
            (4.0, -3)
        );

        // A lower grant caps what the wheel can request.
        app.world_mut().entity_mut(player).insert(MoveAbilities {
            fly: true,
            max_fly_speed: 1,
            noclip: false,
            inert: false,
            aloft: false,
        });
        assert_eq!(lines(&mut app, 10.0), (4.0, 1));

        // Landed out of flight: the wheel zooms again, the level is kept for the next flight.
        app.world_mut()
            .entity_mut(player)
            .insert(MoveState::default());
        assert_eq!(lines(&mut app, -1.0), (5.0, 1));
    }

    #[test]
    fn yaw_convention_matches_move_input() {
        use std::f32::consts::{FRAC_PI_2, PI};
        // The radians convention itself: yaw π/2 turns -Z into -X.
        let forward = Quat::from_rotation_y(FRAC_PI_2) * Vec3::NEG_Z;
        assert!(forward.abs_diff_eq(Vec3::NEG_X, 1e-6));
        assert_eq!(yaw_to_u16(0.0), 0); // -Z
        assert_eq!(yaw_to_u16(FRAC_PI_2), 16_384); // -X
        assert_eq!(yaw_to_u16(PI), 32_768); // +Z
        assert_eq!(yaw_to_u16(-FRAC_PI_2), 49_152); // +X
        assert_eq!(yaw_to_u16(TAU), 0);
        assert_eq!(yaw_to_u16(TAU - 1e-6), 0); // rounds up to 65536, wraps
    }
}
