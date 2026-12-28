//! The keyboard in a screen of rows: Up and Down move between the rows ([`UiRow`]) under a
//! [`RowNavigation`], leaving Left and Right to sliders, cyclers and tabs; and the outline of
//! the focused widget, in every menu, once the keyboard moved the focus.

use bevy::input::ButtonState;
use bevy::input::keyboard::{KeyCode, KeyboardInput};
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{
    FocusCause, FocusGained, FocusLost, FocusedInput, InputFocus, InputFocusVisible,
};
use bevy::prelude::*;

use super::popup::Over;
use super::theme::UiTheme;

/// A screen whose rows Up and Down go through, in the order they were spawned, without
/// going round the ends.
#[derive(Component)]
pub struct RowNavigation;

/// A row: Up and Down stop on its first focusable widget.
#[derive(Component)]
pub struct UiRow;

fn move_between_rows(
    mut input: On<'_, '_, FocusedInput<KeyboardInput>>,
    screens: Query<'_, '_, Entity, With<RowNavigation>>,
    rows: Query<'_, '_, (), With<UiRow>>,
    popups: Query<'_, '_, (), With<Over>>,
    parents: Query<'_, '_, &ChildOf>,
    children: Query<'_, '_, &Children>,
    widgets: Query<'_, '_, &TabIndex>,
    mut focus: ResMut<'_, InputFocus>,
    mut visible: ResMut<'_, InputFocusVisible>,
) {
    let down = match input.input.key_code {
        KeyCode::ArrowDown => true,
        KeyCode::ArrowUp => false,
        _ => return,
    };
    // Once, at the focused entity: a text field keeps the event from its parents.
    if input.input.state != ButtonState::Pressed || input.event_target() != input.focused_entity {
        return;
    }
    // The window has the focus when no widget does (`InputDispatchPlugin` gives it at start-up).
    let focused = focus.get().filter(|focused| widgets.contains(*focused));
    let screen = match focused {
        Some(focused) => parents
            .iter_ancestors(focused)
            .find(|parent| screens.contains(*parent)),
        // Nothing is focused (a click beside the widgets): start from the screen shown.
        None => screens.single().ok(),
    };
    // What is open over the screen has its own keys.
    let in_popup = focused.is_some_and(|focused| {
        (parents.iter_ancestors(focused)).any(|parent| popups.contains(parent))
    });
    if in_popup {
        return;
    }
    let Some(screen) = screen else {
        return;
    };
    input.propagate(false);
    let stops: Vec<(Entity, Entity)> = children
        .iter_descendants_depth_first(screen)
        .filter(|entity| rows.contains(*entity))
        .filter_map(|row| {
            children
                .iter_descendants_depth_first(row)
                .find(|widget| widgets.get(*widget).is_ok_and(|index| index.0 >= 0))
                .map(|widget| (row, widget))
        })
        .collect();
    let current = focused.and_then(|focused| {
        let row = parents
            .iter_ancestors(focused)
            .find(|parent| rows.contains(*parent))?;
        stops.iter().position(|(stop, _)| *stop == row)
    });
    let wanted = match (current, down) {
        (Some(current), true) => Some(current + 1),
        (Some(current), false) => current.checked_sub(1),
        (None, true) => Some(0),
        (None, false) => stops.len().checked_sub(1),
    };
    if let Some((_, widget)) = wanted.and_then(|wanted| stops.get(wanted)) {
        focus.set(*widget, FocusCause::Navigated);
        visible.0 = true;
    }
}

fn outline_focused(
    gained: On<'_, '_, FocusGained>,
    visible: Res<'_, InputFocusVisible>,
    theme: Res<'_, UiTheme>,
    widgets: Query<'_, '_, (), (With<TabIndex>, With<Node>)>,
    mut commands: Commands<'_, '_>,
) {
    let entity = gained.event_target();
    if entity == gained.original_event_target() && visible.0 && widgets.contains(entity) {
        commands.entity(entity).try_insert(Outline {
            width: px(theme.focus_width),
            offset: px(theme.focus_offset),
            color: theme.focus,
        });
    }
}

fn remove_outline(
    lost: On<'_, '_, FocusLost>,
    outlined: Query<'_, '_, (), With<Outline>>,
    mut commands: Commands<'_, '_>,
) {
    let entity = lost.event_target();
    if entity == lost.original_event_target() && outlined.contains(entity) {
        commands.entity(entity).try_remove::<Outline>();
    }
}

pub fn plugin(app: &mut App) {
    app.add_observer(move_between_rows)
        .add_observer(outline_focused)
        .add_observer(remove_outline);
}

#[cfg(test)]
mod tests;
