//! Escape goes back: on every screen that has something to go back to, it presses the screen's own
//! Back or Cancel button, the one carrying [`EscapePresses`], so the key and the button never do
//! two things. It goes back at once from a form, even from its text field, as in Minecraft: a
//! form's text is no edit to give up.
//!
//! Without one: the title's main screen and the saving screen, which have nothing behind them. The
//! options, whose fields do give an edit up first, the key asked for there, the pause and the
//! console read Escape themselves, after this.

use bevy::input::InputSystems;
use bevy::input_focus::InputFocusSystems;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use bevy_enhanced_input::EnhancedInputSystems;

/// The button Escape presses; the last kind shown wins.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum EscapePresses {
    /// The screen's Back or Cancel.
    Screen,
    /// The search of its list, while something is typed there (`super::search`): emptied first.
    Search,
    /// The Cancel of what the screen asks.
    Question,
    /// The safe answer of a question asked over every screen.
    Overlay,
}

pub(super) fn plugin(app: &mut App) {
    app.add_systems(
        PreUpdate,
        press_back
            .run_if(any_with_component::<EscapePresses>)
            .after(InputSystems)
            // They hide the keys that are theirs.
            .after(crate::debug::chord::read_chords)
            .after(crate::console::swallow_keys)
            // It hides Escape from every other reader.
            .before(EnhancedInputSystems::Prepare)
            .before(InputFocusSystems::Dispatch),
    );
}

pub(super) fn press_back(
    mut keys: ResMut<'_, ButtonInput<KeyCode>>,
    buttons: Query<'_, '_, (Entity, &EscapePresses)>,
    mut commands: Commands<'_, '_>,
) {
    if !keys.just_pressed(KeyCode::Escape) {
        return;
    }
    let Some((button, _)) = buttons.iter().max_by_key(|(_, presses)| **presses) else {
        return;
    };
    // One press does one thing: neither the pause nor the options behind a question see it.
    keys.clear_just_pressed(KeyCode::Escape);
    commands.trigger(Activate { entity: button });
}

#[cfg(test)]
mod tests;
