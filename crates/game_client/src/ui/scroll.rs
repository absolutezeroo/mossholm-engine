//! The scrolled column: `bevy_ui_widgets::ScrollArea` (the wheel) with a `Scrollbar`, filling
//! the height its parent leaves. When the keyboard moves the focus to a widget out of sight,
//! the column scrolls its whole row into view; a click never moves it, or the widget would
//! slide away under the pointer.

use bevy::input_focus::{FocusGained, InputFocusVisible};
use bevy::prelude::*;
use bevy::ui_widgets::{ControlOrientation, ScrollArea, ScrollIntoView, Scrollbar, ScrollbarThumb};

use super::focus::UiRow;
use super::theme::UiTheme;

/// The shortest the bar's thumb gets, in logical pixels.
const MIN_THUMB: f32 = 24.0;

/// Spawns an empty scrolled column carrying `marker`; its rows are the children of the entity
/// returned.
pub fn spawn_scroll(
    parent: &mut ChildSpawnerCommands<'_>,
    marker: impl Bundle,
    theme: &UiTheme,
) -> Entity {
    let mut area = Entity::PLACEHOLDER;
    parent
        .spawn(Node {
            width: percent(100),
            flex_grow: 1.0,
            flex_basis: px(0),
            // A flex item is otherwise at least as tall as its content: nothing would scroll.
            min_height: px(0),
            column_gap: px(theme.gap * 0.5),
            ..default()
        })
        .with_children(|frame| {
            area = frame
                .spawn((
                    Node {
                        flex_grow: 1.0,
                        flex_basis: px(0),
                        height: percent(100),
                        flex_direction: FlexDirection::Column,
                        row_gap: px(theme.gap * 0.7),
                        // Room for the outline of a focused widget at the edge.
                        padding: UiRect::all(px(theme.focus_width * 2.0)),
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                    ScrollArea,
                    marker,
                ))
                .id();
            frame.spawn((
                Node {
                    width: px(theme.scrollbar_width),
                    height: percent(100),
                    border_radius: BorderRadius::all(px(theme.scrollbar_width / 2.0)),
                    ..default()
                },
                Scrollbar::new(area, ControlOrientation::Vertical, MIN_THUMB),
                BackgroundColor(theme.field),
                children![(
                    ScrollbarThumb {
                        border_radius: BorderRadius::all(px(theme.scrollbar_width / 2.0)),
                        ..default()
                    },
                    BackgroundColor(theme.button_hovered),
                )],
            ));
        });
    area
}

fn follow_focus(
    gained: On<'_, '_, FocusGained>,
    visible: Res<'_, InputFocusVisible>,
    parents: Query<'_, '_, &ChildOf>,
    rows: Query<'_, '_, (), With<UiRow>>,
    areas: Query<'_, '_, (), With<ScrollArea>>,
    mut commands: Commands<'_, '_>,
) {
    let focused = gained.event_target();
    // Once, at the widget itself (the event then bubbles up its parents).
    if focused != gained.original_event_target()
        || !visible.0
        || !parents
            .iter_ancestors(focused)
            .any(|parent| areas.contains(parent))
    {
        return;
    }
    let row = parents
        .iter_ancestors(focused)
        .find(|parent| rows.contains(*parent));
    commands.trigger(ScrollIntoView {
        entity: row.unwrap_or(focused),
    });
}

pub fn plugin(app: &mut App) {
    app.add_observer(follow_focus);
}

#[cfg(test)]
mod tests;
