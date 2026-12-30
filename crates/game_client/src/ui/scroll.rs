//! The scrolled column: `bevy_ui_widgets::ScrollArea` (the wheel) with a `Scrollbar`, shown when
//! there is something to scroll. It fills the height its parent leaves ([`spawn_scroll`]), or is
//! as tall as its rows while the parent has room for them ([`spawn_list`]). When the keyboard
//! moves the focus to a widget out of sight, the column scrolls its whole row into view; a click
//! never moves it, or the widget would slide away under the pointer.

use bevy::camera::visibility::VisibilitySystems;
use bevy::ecs::system::SystemParam;
use bevy::input_focus::{FocusGained, InputFocus, InputFocusVisible};
use bevy::prelude::*;
use bevy::ui::UiSystems;
use bevy::ui_widgets::{ControlOrientation, ScrollArea, ScrollIntoView, Scrollbar, ScrollbarThumb};

use super::focus::UiRow;
use super::long;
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
        .spawn(framing(frame, theme))
        .with_children(|frame| area = spawn_inside(frame, rows, marker, theme));
    area
}

/// The node `frame`, made to hold a scrolled column and its bar side by side ([`spawn_inside`]).
pub(crate) fn framing(frame: Node, theme: &UiTheme) -> Node {
    Node {
        // A flex item is otherwise at least as tall as its content: nothing would scroll.
        min_height: px(0),
        column_gap: px(theme.scroll_padding),
        ..frame
    }
}

/// Spawns in a node of [`framing`] the scrolled column carrying `marker`, returned, its rows laid out as `rows` says, and its
/// bar.
pub(crate) fn spawn_inside(
    frame: &mut ChildSpawnerCommands<'_>,
    rows: Node,
    marker: impl Bundle,
    theme: &UiTheme,
) -> Entity {
    // Both as tall as the frame, which stretches them.
    let area = frame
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
        commands.queue(move |world: &mut World| {
            // A long list does it itself.
            if !long::reveals(world, focused) {
                world.trigger(ScrollIntoView { entity });
            }
        });
    }
}

/// On a row of a list: the item it is of, by the id its list gives it.
#[derive(Component, Debug)]
pub(crate) struct RowOf(pub String);

/// Where a row is in its scrolled column: how far under the column's top its own is, in the pixels a layout is
/// written in. On the column, its row is put back there once the column is filled again, wherever it is now among
/// the others; nothing moves when there is no such row any more.
#[derive(Component, Clone, PartialEq, Debug)]
pub(crate) struct Anchor {
    pub(super) of: String,
    pub(super) at: f32,
    /// How far the column was scrolled then: right at once where its rows are the same as then.
    pub scrolled: f32,
}

/// How far the top of `row` is under that of `column`, in the pixels a layout is written in.
pub(super) fn under(
    row: (&ComputedNode, &UiGlobalTransform),
    column: (&ComputedNode, &UiGlobalTransform),
) -> f32 {
    let top =
        |(node, at): (&ComputedNode, &UiGlobalTransform)| at.translation.y - node.size().y / 2.0;
    (top(row) - top(column)) * row.0.inverse_scale_factor()
}

/// The rows of `column` that were laid out, from the first.
fn rows_of(world: &World, column: Entity) -> Vec<(Entity, &RowOf, f32, f32)> {
    let laid = |entity: Entity| {
        let node = world.get::<ComputedNode>(entity)?;
        Some((node, world.get::<UiGlobalTransform>(entity)?))
    };
    let Some(place) = laid(column) else {
        return Vec::new();
    };
    let mut rows = Vec::new();
    let mut left = vec![column];
    while let Some(entity) = left.pop() {
        // Those that wait for their height are not where they are to be.
        if world.get::<long::Apart>(entity).is_some() {
            continue;
        }
        if let Some(row) = world.get::<RowOf>(entity)
            && let Some(own) = laid(entity)
        {
            let at = under(own, place);
            let bottom = at + own.0.size().y * own.0.inverse_scale_factor();
            rows.push((entity, row, at, bottom));
        } else if let Some(children) = world.get::<Children>(entity) {
            let children: &[Entity] = children;
            left.extend(children.iter().rev().copied());
        }
    }
    rows
}

/// The place of the row of `column` that has the focus.
pub(crate) fn focused_row(world: &World, column: Entity) -> Option<Anchor> {
    let focused = world.get_resource::<InputFocus>()?.get()?;
    let scrolled = world.get::<ScrollPosition>(column)?.0.y;
    let mut within = vec![focused];
    while let Some(parent) = within.last().and_then(|at| world.get::<ChildOf>(*at)) {
        within.push(parent.parent());
    }
    (rows_of(world, column).into_iter())
        .find(|(entity, ..)| within.contains(entity))
        .map(|(_, row, at, _)| Anchor {
            of: row.0.clone(),
            at,
            scrolled,
        })
}

/// The place to keep in `column`: that of the row with the focus, else of the first in sight; `None` where the
/// player is at the top of the list, which stays its top.
pub(crate) fn place_of(world: &World, column: Entity) -> Option<Anchor> {
    if let Some(focused) = focused_row(world, column) {
        return Some(focused);
    }
    let scrolled = world.get::<ScrollPosition>(column)?.0.y;
    if scrolled <= 0.0 {
        return None;
    }
    (rows_of(world, column).into_iter())
        .find(|(.., bottom)| *bottom > 0.0)
        .map(|(_, row, at, _)| Anchor {
            of: row.0.clone(),
            at,
            scrolled,
        })
}

/// Puts the rows back where [`Anchor`] says, once they are laid out: it is seen in the next frame.
fn put_back(
    mut columns: Query<
        '_,
        '_,
        (
            Entity,
            &Anchor,
            &ComputedNode,
            &UiGlobalTransform,
            &mut ScrollPosition,
        ),
        With<ScrollArea>,
    >,
    rows: Query<'_, '_, (Entity, &RowOf, &ComputedNode, &UiGlobalTransform)>,
    parents: Query<'_, '_, &ChildOf>,
    mut commands: Commands<'_, '_>,
) {
    for (column, anchor, node, at, mut scroll) in &mut columns {
        commands.entity(column).remove::<Anchor>();
        let row = rows.iter().find(|(row, of, ..)| {
            of.0 == anchor.of && parents.iter_ancestors(*row).any(|parent| parent == column)
        });
        if let Some((_, _, row, row_at)) = row {
            // What the layout showed: a place past the end of the list is not where it was.
            let shown = node.scroll_position.y * node.inverse_scale_factor();
            let to = (shown + under((row, row_at), (node, at)) - anchor.at).max(0.0);
            if (scroll.0.y - to).abs() > 0.5 {
                scroll.0.y = to;
            }
        }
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
        (
            show_needed_bars
                .after(UiSystems::Layout)
                .before(VisibilitySystems::VisibilityPropagate),
            put_back
                .run_if(any_with_component::<Anchor>)
                .after(UiSystems::Layout),
        ),
    );
}

#[cfg(test)]
mod tests;
