//! The scrolled column: `bevy_ui_widgets::ScrollArea` (the wheel) with a `Scrollbar`, shown when
//! there is something to scroll. It fills the height its parent leaves ([`spawn_scroll`]), or is
//! as tall as its rows while the parent has room for them ([`spawn_list`]). When the keyboard
//! moves the focus to a widget out of sight, the column scrolls its whole row into view; a click
//! never moves it, or the widget would slide away under the pointer.

use bevy::camera::visibility::VisibilitySystems;
use bevy::ecs::system::SystemParam;
use bevy::input_focus::{FocusGained, InputFocusVisible};
use bevy::prelude::*;
use bevy::ui::UiSystems;
use bevy::ui_widgets::{ControlOrientation, ScrollArea, ScrollIntoView, Scrollbar, ScrollbarThumb};

use super::focus::UiRow;
use super::theme::UiTheme;

/// Spawns an empty scrolled column carrying `marker`, filling what its parent leaves; its rows
/// are the children of the entity returned.
pub fn spawn_scroll(
    parent: &mut ChildSpawnerCommands<'_>,
    marker: impl Bundle,
    theme: &UiTheme,
) -> Entity {
    let frame = Node {
        width: percent(100),
        flex_grow: 1.0,
        flex_basis: px(0),
        ..default()
    };
    let rows = Node {
        row_gap: px(theme.list_gap),
        // As wide as its parent leaves, whatever its rows hold: their layout may answer to it.
        min_width: px(0),
        ..default()
    };
    spawn_in(parent, frame, rows, marker, theme)
}

/// [`spawn_scroll`] for a list among the other widgets of a centred column: no taller than its
/// rows, it scrolls only once its parent has no more room for them. `rows` is how they are laid
/// out: their gap, alignment and the list's least width.
pub fn spawn_list(
    parent: &mut ChildSpawnerCommands<'_>,
    marker: impl Bundle,
    rows: Node,
    theme: &UiTheme,
) -> Entity {
    let frame = Node {
        max_width: percent(100),
        // As much as the bar takes on the other side: the rows stay centred.
        padding: UiRect::left(px(theme.scroll_padding + theme.scrollbar_width)),
        ..default()
    };
    spawn_in(parent, frame, rows, marker, theme)
}

fn spawn_in(
    parent: &mut ChildSpawnerCommands<'_>,
    frame: Node,
    rows: Node,
    marker: impl Bundle,
    theme: &UiTheme,
) -> Entity {
    let mut area = Entity::PLACEHOLDER;
    parent
        .spawn(Node {
            // A flex item is otherwise at least as tall as its content: nothing would scroll.
            min_height: px(0),
            column_gap: px(theme.scroll_padding),
            ..frame
        })
        .with_children(|frame| {
            // Both as tall as the frame, which stretches them.
            area = frame
                .spawn((
                    Node {
                        flex_grow: 1.0,
                        flex_direction: FlexDirection::Column,
                        // Room for the outline of a focused widget at the edge.
                        padding: UiRect::all(px(theme.focus_width * 2.0)),
                        overflow: Overflow::scroll_y(),
                        ..rows
                    },
                    ScrollArea,
                    marker,
                ))
                .id();
            frame.spawn((
                Node {
                    width: px(theme.scrollbar_width),
                    flex_shrink: 0.0,
                    border_radius: BorderRadius::all(px(theme.scrollbar_width / 2.0)),
                    ..default()
                },
                Scrollbar::new(
                    area,
                    ControlOrientation::Vertical,
                    theme.scrollbar_min_thumb,
                ),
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

/// Where a widget is in a scrolled column.
#[derive(SystemParam)]
pub(super) struct ScrolledRows<'w, 's> {
    parents: Query<'w, 's, &'static ChildOf>,
    rows: Query<'w, 's, (), With<UiRow>>,
    areas: Query<'w, 's, (), With<ScrollArea>>,
}

impl ScrolledRows<'_, '_> {
    /// What to bring into view for `widget` to be seen: its whole row, or itself where it is in none;
    /// `None` outside of a scrolled column.
    pub(super) fn to_show(&self, widget: Entity) -> Option<Entity> {
        self.parents
            .iter_ancestors(widget)
            .find(|parent| self.areas.contains(*parent))?;
        let row = self
            .parents
            .iter_ancestors(widget)
            .find(|parent| self.rows.contains(*parent));
        Some(row.unwrap_or(widget))
    }
}

fn follow_focus(
    gained: On<'_, '_, FocusGained>,
    visible: Res<'_, InputFocusVisible>,
    rows: ScrolledRows<'_, '_>,
    mut commands: Commands<'_, '_>,
) {
    let focused = gained.event_target();
    // Once, at the widget itself (the event then bubbles up its parents).
    if focused != gained.original_event_target() || !visible.0 {
        return;
    }
    if let Some(entity) = rows.to_show(focused) {
        commands.trigger(ScrollIntoView { entity });
    }
}

/// A bar shows only while its column holds more than it can show.
fn show_needed_bars(
    mut bars: Query<'_, '_, (&Scrollbar, &mut Visibility), With<Node>>,
    areas: Query<'_, '_, &ComputedNode, With<ScrollArea>>,
) {
    for (bar, mut visibility) in &mut bars {
        let Ok(area) = areas.get(bar.target) else {
            continue;
        };
        // The layout rounds the column to whole pixels, not its content.
        let needed = area.content_size().y > area.size().y + 1.0;
        visibility.set_if_neq(if needed {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

pub fn plugin(app: &mut App) {
    app.add_observer(follow_focus).add_systems(
        PostUpdate,
        show_needed_bars
            .after(UiSystems::Layout)
            .before(VisibilitySystems::VisibilityPropagate),
    );
}

#[cfg(test)]
mod tests;
