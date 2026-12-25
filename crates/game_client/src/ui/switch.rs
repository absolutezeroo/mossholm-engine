//! The switch: `bevy_ui_widgets::Checkbox` wearing a button's look, labelled with its
//! state. A click, Enter or Space emits `ValueChange<bool>`; the app answers with [`show_switch`].

use bevy::input_focus::tab_navigation::TabIndex;
use bevy::prelude::*;
use bevy::ui::Checked;
use bevy::ui_widgets::{Activate, Checkbox, ToggleChecked};

use super::button::{relabel, row_face};
use super::theme::UiTheme;

#[derive(Component)]
pub struct UiSwitch;

/// A switch, off with the label `off` until [`show_switch`] says otherwise.
pub fn switch(name: String, off: String, theme: &UiTheme) -> impl Bundle {
    (
        row_face(name, off, theme, theme.row_widget_width),
        UiSwitch,
        Checkbox,
        TabIndex(0),
    )
}

/// Shows the switch `entity` on or off, as `word` says it.
pub fn show_switch(commands: &mut Commands<'_, '_>, entity: Entity, on: bool, word: String) {
    if on {
        commands.entity(entity).insert(Checked);
    } else {
        commands.entity(entity).remove::<Checked>();
    }
    relabel(commands, entity, word);
}

/// Tools activate any named button (`game/menu`): on a switch, that flips it.
fn flip_on_activate(
    activate: On<'_, '_, Activate>,
    switches: Query<'_, '_, (), With<UiSwitch>>,
    mut commands: Commands<'_, '_>,
) {
    if switches.contains(activate.entity) {
        commands.trigger(ToggleChecked {
            entity: activate.entity,
        });
    }
}

pub fn plugin(app: &mut App) {
    app.add_observer(flip_on_activate);
}

#[cfg(test)]
mod tests;
