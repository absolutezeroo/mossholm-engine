//! The switch: `bevy_ui_widgets::Checkbox` wearing a button's look, labelled ON or OFF. A
//! click, Enter or Space emits `ValueChange<bool>`; the app answers with [`show_switch`].

use bevy::input_focus::tab_navigation::TabIndex;
use bevy::prelude::*;
use bevy::ui::Checked;
use bevy::ui_widgets::{Activate, Checkbox, ToggleChecked};

use super::button::{relabel, row_face};
use super::theme::UiTheme;

#[derive(Component)]
pub struct UiSwitch;

fn word(on: bool) -> &'static str {
    if on { "ON" } else { "OFF" }
}

/// A switch, shown off until [`show_switch`] says otherwise.
pub fn switch(name: String, theme: &UiTheme) -> impl Bundle {
    (
        row_face(name, word(false).to_owned(), theme, theme.row_widget_width),
        UiSwitch,
        Checkbox,
        TabIndex(0),
    )
}

/// Shows the switch `entity` on or off.
pub fn show_switch(commands: &mut Commands<'_, '_>, entity: Entity, on: bool) {
    if on {
        commands.entity(entity).insert(Checked);
    } else {
        commands.entity(entity).remove::<Checked>();
    }
    relabel(commands, entity, word(on).to_owned());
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
