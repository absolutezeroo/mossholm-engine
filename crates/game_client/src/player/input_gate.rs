//! Whether the player's controls read the keyboard and the mouse (ADR 0028):
//! [`player_controls_active`], the run condition of every system that reads them for the
//! player (movement, jump and fly toggle, fly speed wheel, mouse look and zoom, cursor grab,
//! aiming, editing, block bar). They are off while:
//!
//! - the F4 free camera is on (it owns the keys and the mouse, `debug::free_camera`);
//! - the game is paused ([`Pause::Paused`], the pause menu, or its options);
//! - the command console is open ([`Console::Open`]): even when a click on the world took the
//!   focus from its field for a frame, the keys are its text;
//! - a mod screen is open (`crate::screens`): the mouse is its own;
//! - something on the screen reads the mouse while the player walks on ([`MouseTaken`]: the emotes);
//! - the loading screen is up (`crate::menu`): the player may be there already, unseen;
//! - the player is dead and told so (`crate::menu`): it does nothing until it is back;
//! - a text field has input focus: a `TextInput` consumes its keys for the text, but Bevy's
//!   `ButtonInput<KeyCode>` still sees them pressed, so typing "w" would also walk.
//!
//! Off, the movement input is still written and sent every tick with no button
//! (`control::write_move_input` reads [`PlayerControls::walks`]): the player stands still,
//! the server and prediction keep ticking. The fly toggle and fly speed are modes, not keys:
//! still sent. F3 chords and F4 stay usable, except while the console is open (it hides
//! every key from `ButtonInput<KeyCode>`; F3 chords still fire there, from the keyboard's
//! messages).

use bevy::camera_controller::free_camera::FreeCameraState;
use bevy::ecs::system::SystemParam;
use bevy::input_focus::InputFocus;
use bevy::prelude::*;
use bevy::text::EditableText;

use crate::console::Console;
use crate::menu::{DeathScreen, LoadingScreen, Pause};
use crate::screens::ScreenRoot;

/// On what reads the mouse in the player's place, who walks on meanwhile: the camera, the blocks and
/// every other key wait until it is gone.
#[derive(Component, Default, Debug)]
pub struct MouseTaken;

/// What decides whether the player's controls are on. Read-only, so it also makes a run
/// condition. Every part is optional: a headless app without a free camera, a pause or console
/// state or input focus has its controls on.
#[derive(SystemParam)]
pub struct PlayerControls<'w, 's> {
    free_cameras: Query<'w, 's, &'static FreeCameraState>,
    pause: Option<Res<'w, State<Pause>>>,
    console: Option<Res<'w, State<Console>>>,
    focus: Option<Res<'w, InputFocus>>,
    text_fields: Query<'w, 's, (), With<EditableText>>,
    screens: Query<'w, 's, (), With<ScreenRoot>>,
    loading: Query<'w, 's, (), With<LoadingScreen>>,
    death: Query<'w, 's, (), With<DeathScreen>>,
    mouse_taken: Query<'w, 's, (), With<MouseTaken>>,
}

impl PlayerControls<'_, '_> {
    /// The camera follows the player: the F4 free camera is off (as
    /// `debug::free_camera::camera_attached`).
    pub fn camera_attached(&self) -> bool {
        !self.free_cameras.iter().any(|state| state.enabled)
    }

    /// The pause menu or its options are open.
    pub fn paused(&self) -> bool {
        self.pause
            .as_ref()
            .is_some_and(|pause| *pause.get() != Pause::Running)
    }

    /// The command console is open.
    pub fn console_open(&self) -> bool {
        self.console
            .as_ref()
            .is_some_and(|console| *console.get() == Console::Open)
    }

    /// A text field has input focus: the keys are its text.
    pub fn typing(&self) -> bool {
        self.focus
            .as_ref()
            .and_then(|focus| focus.get())
            .is_some_and(|focused| self.text_fields.contains(focused))
    }

    /// A mod screen is open.
    pub fn screen_open(&self) -> bool {
        !self.screens.is_empty()
    }

    /// The loading screen hides the world.
    pub fn loading(&self) -> bool {
        !self.loading.is_empty()
    }

    /// The player is told that it is dead.
    pub fn dead(&self) -> bool {
        !self.death.is_empty()
    }

    /// The player's controls read the keys and the mouse.
    pub fn active(&self) -> bool {
        self.walks() && self.mouse_taken.is_empty()
    }

    /// The keys that move the player do: as [`Self::active`], and while
    /// something has the mouse ([`MouseTaken`]).
    pub fn walks(&self) -> bool {
        self.camera_attached()
            && !self.paused()
            && !self.console_open()
            && !self.typing()
            && !self.screen_open()
            && !self.loading()
            && !self.dead()
    }
}

/// Run condition: the player's controls read the keys and the mouse ([`PlayerControls`]).
/// Every system that reads them for the player runs under it: a new one must too.
pub fn player_controls_active(controls: PlayerControls<'_, '_>) -> bool {
    controls.active()
}

/// Run condition: no text field has the keys ([`PlayerControls::typing`]). For a key that works on an open
/// screen.
pub fn nothing_typed(controls: PlayerControls<'_, '_>) -> bool {
    !controls.typing()
}

/// Run condition: the keys that move the player do ([`PlayerControls::walks`]). For what follows the
/// moving player and reads neither the mouse nor another key.
pub fn player_walks(controls: PlayerControls<'_, '_>) -> bool {
    controls.walks()
}

#[cfg(test)]
mod tests;
