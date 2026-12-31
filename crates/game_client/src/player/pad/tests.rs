//! A controller headless: raw messages as `gilrs` writes them, and what the keyboard's readers see.

use bevy::ecs::system::RunSystemOnce;
use bevy::input::InputPlugin;
use bevy::input::gamepad::{
    GamepadAxis, RawGamepadAxisChangedEvent, RawGamepadButtonChangedEvent, RawGamepadEvent,
};
use bevy::input_focus::InputFocus;
use bevy::time::TimeUpdateStrategy;

use super::*;
use crate::app_state::AppState;
use crate::player::input_gate::{KeysTaken, Pause};

/// The keys that went down, frame after frame: with Shift, and whether they were told as repeated.
#[derive(Resource, Default)]
struct Seen(Vec<(KeyCode, bool, bool)>);

fn see(
    mut presses: MessageReader<'_, '_, KeyboardInput>,
    keys: Res<'_, ButtonInput<KeyCode>>,
    mut seen: ResMut<'_, Seen>,
) {
    for press in presses.read() {
        if press.state == ButtonState::Pressed && press.key_code != KeyCode::ShiftLeft {
            let shift = keys.pressed(KeyCode::ShiftLeft);
            seen.0.push((press.key_code, shift, press.repeat));
        }
    }
}

struct Bench {
    app: App,
    pad: Entity,
}

impl Bench {
    /// In game, a controller plugged in; a frame is 50 ms.
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, InputPlugin, crate::app_state::plugin))
            .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
                50,
            )))
            .add_sub_state::<ClientPhase>()
            .add_sub_state::<Pause>()
            .init_resource::<InputFocus>()
            .init_resource::<Seen>()
            .add_systems(Update, see);
        plugin(&mut app);
        app.world_mut().spawn((Window::default(), PrimaryWindow));
        let pad = app.world_mut().spawn(Gamepad::default()).id();
        app.update();
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::Session);
        app.update();
        app.world_mut()
            .resource_mut::<NextState<ClientPhase>>()
            .set(ClientPhase::InGame);
        app.update();
        Self { app, pad }
    }

    fn button(&mut self, button: Button, down: bool) {
        let value = if down { 1.0 } else { 0.0 };
        let raw = RawGamepadButtonChangedEvent::new(self.pad, button, value);
        self.app
            .world_mut()
            .write_message(RawGamepadEvent::Button(raw));
        self.app.update();
    }

    fn stick(&mut self, axis: GamepadAxis, value: f32) {
        let raw = RawGamepadAxisChangedEvent::new(self.pad, axis, value);
        self.app
            .world_mut()
            .write_message(RawGamepadEvent::Axis(raw));
        self.app.update();
    }

    fn frames(&mut self, frames: usize) {
        for _ in 0..frames {
            self.app.update();
        }
    }

    fn seen(&mut self) -> Vec<(KeyCode, bool, bool)> {
        std::mem::take(&mut self.app.world_mut().resource_mut::<Seen>().0)
    }

    fn screen(&mut self) -> Entity {
        let screen = self.app.world_mut().spawn(KeysTaken).id();
        self.frames(2);
        screen
    }

    fn holds(&self, button: Button) -> bool {
        let pad = self.app.world().get::<Gamepad>(self.pad).unwrap();
        pad.pressed(button) || pad.get(button).unwrap_or_default() != 0.0
    }
}

#[test]
fn in_a_menu_the_buttons_press_its_keys() {
    let mut bench = Bench::new();
    bench.screen();
    for (button, key, shift) in [
        (Button::South, KeyCode::Enter, false),
        (Button::North, KeyCode::Enter, true),
        (Button::West, KeyCode::Space, false),
        (Button::RightTrigger, KeyCode::Tab, false),
        (Button::LeftTrigger, KeyCode::Tab, true),
        (Button::East, KeyCode::Escape, false),
        (Button::Start, KeyCode::Escape, false),
    ] {
        bench.button(button, true);
        bench.frames(2);
        assert_eq!(bench.seen(), [(key, shift, false)], "{button:?}");
        bench.button(button, false);
        bench.frames(2);
        assert_eq!(bench.seen(), [], "{button:?} let go");
        let keys = bench.app.world().resource::<ButtonInput<KeyCode>>();
        assert_eq!(keys.get_pressed().next(), None, "{button:?}");
    }
}

/// In the game the buttons are its actions': only the pause's is a key.
#[test]
fn in_the_game_only_the_pause_is_a_key() {
    let mut bench = Bench::new();
    for button in [Button::South, Button::East, Button::DPadUp, Button::West] {
        bench.button(button, true);
        bench.frames(2);
        assert_eq!(bench.seen(), []);
        assert!(bench.holds(button), "the game's own");
        bench.button(button, false);
    }
    bench.button(Button::Start, true);
    bench.frames(1);
    assert_eq!(bench.seen(), [(KeyCode::Escape, false, false)]);
}

/// What went down before a screen was there does nothing in it; what closed it is not held for the game.
#[test]
fn a_button_counts_where_it_went_down() {
    let mut bench = Bench::new();
    bench.stick(GamepadAxis::LeftStickY, 1.0);
    bench.button(Button::North, true);
    let screen = bench.screen();
    bench.frames(20);
    assert_eq!(bench.seen(), [], "walking, and the key that opened it");
    bench.button(Button::North, false);

    bench.button(Button::South, true);
    bench.frames(1);
    assert_eq!(bench.seen(), [(KeyCode::Enter, false, false)]);
    bench.app.world_mut().despawn(screen);
    bench.frames(2);
    assert!(!bench.holds(Button::South), "it would jump");
    bench.button(Button::South, false);
    bench.button(Button::South, true);
    assert!(bench.holds(Button::South));
}

/// A way held goes on after a while, faster; let go, or the controller taken away, it stops.
#[test]
fn a_way_held_repeats() {
    let mut bench = Bench::new();
    bench.screen();
    bench.stick(GamepadAxis::LeftStickX, 0.2);
    bench.stick(GamepadAxis::LeftStickY, -0.9);
    bench.frames(1);
    assert_eq!(bench.seen(), [(KeyCode::ArrowDown, false, false)]);
    bench.frames(5);
    assert_eq!(bench.seen(), [], "not yet");
    bench.frames(20);
    let seen = bench.seen();
    assert!(seen.len() > 3, "{seen:?}");
    assert!(
        seen.iter()
            .all(|seen| *seen == (KeyCode::ArrowDown, false, true))
    );
    let pad = bench.pad;
    bench.app.world_mut().despawn(pad);
    bench.frames(20);
    assert_eq!(bench.seen(), []);
}

/// While an action asks for a button, no key is pressed by it, nor by the way it is still held after.
#[test]
fn a_button_asked_for_is_no_key() {
    let mut bench = Bench::new();
    bench.screen();
    bench.app.insert_resource(PadAsked(true));
    bench.button(Button::South, true);
    bench.button(Button::Start, true);
    bench.app.insert_resource(PadAsked(false));
    bench.frames(3);
    assert_eq!(bench.seen(), []);
}

#[test]
fn the_right_stick_looks_in_the_game_alone() {
    let mut bench = Bench::new();
    let look = |bench: &mut Bench| {
        bench.stick(GamepadAxis::RightStickX, 0.9);
        let world = bench.app.world_mut();
        let moved = |motion: Res<'_, AccumulatedMouseMotion>| motion.delta;
        let moved = world.run_system_once(moved).unwrap();
        bench.stick(GamepadAxis::RightStickX, 0.0);
        moved
    };
    let turned = look(&mut bench);
    assert!(turned.x > 0.0 && turned.y == 0.0, "{turned}");
    bench.screen();
    assert_eq!(look(&mut bench), Vec2::ZERO);
}
