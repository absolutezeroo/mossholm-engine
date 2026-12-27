//! An element whose layout answers to the room its parent leaves it (`game_content`'s
//! `ResponsiveRule`): [`Responsive`] writes the rules that hold into its [`Node`], where it is. Nothing
//! is built again: what is typed, the cursor, the focus and the scroll stay.
//!
//! The room is read from the last layout, at the start of the next frame. So an element shows its base
//! layout for one frame when it is built, and one more for each element with rules it is inside. It
//! settles after that: what is measured never follows what the rules change (the look is refused
//! otherwise).

use bevy::input_focus::{InputFocus, InputFocusVisible};
use bevy::prelude::*;
use bevy::ui_widgets::ScrollIntoView;
use game_content::screens::Layout;

use super::look::node;
use super::scroll::ScrolledRows;

/// An element with rules, and the room they were last read for.
#[derive(Component, Debug)]
pub(crate) struct Responsive {
    layout: Layout,
    room: Option<Vec2>,
}

impl Responsive {
    /// The rules of `layout`; `None` where it has none.
    pub(crate) fn of(layout: &Layout) -> Option<Self> {
        (!layout.responsive.is_empty()).then(|| Self {
            layout: layout.clone(),
            room: None,
        })
    }
}

/// What a parent leaves inside its border, its padding and its scrollbar, in the interface's pixels;
/// `None` before it is laid out, or while it is not shown.
fn room_in(parent: &ComputedNode) -> Option<Vec2> {
    let whole = parent.unrounded_size();
    if whole.min_element() <= 0.0 {
        return None;
    }
    let inset = parent.content_inset();
    let room = (whole - inset.min_inset - inset.max_inset) * parent.inverse_scale_factor();
    // A width of 900 comes out of the scale as 899.9999: it is 900 all the same.
    Some((room.max(Vec2::ZERO) * 100.0).round() / 100.0)
}

/// Gives each element the layout of the room its parent now leaves. `moved`: whether the last run
/// changed one, since laid out.
fn answer(
    mut elements: Query<'_, '_, (&mut Responsive, &ChildOf, &mut Node)>,
    parents: Query<'_, '_, &ComputedNode>,
    focus: Option<Res<'_, InputFocus>>,
    visible: Option<Res<'_, InputFocusVisible>>,
    rows: ScrolledRows<'_, '_>,
    mut moved: Local<'_, bool>,
    mut commands: Commands<'_, '_>,
) {
    // The keyboard's widget stays in sight in the column that was laid out again.
    if std::mem::take(&mut *moved)
        && visible.is_some_and(|visible| visible.0)
        && let Some(entity) = focus
            .and_then(|focus| focus.get())
            .and_then(|focused| rows.to_show(focused))
    {
        commands.trigger(ScrollIntoView { entity });
    }
    for (mut responsive, parent, mut current) in &mut elements {
        let Some(room) = parents.get(parent.parent()).ok().and_then(room_in) else {
            continue;
        };
        if responsive.room == Some(room) {
            continue;
        }
        responsive.room = Some(room);
        let (layout, hidden) = responsive.layout.in_room(room.x, room.y);
        let wanted = Node {
            display: if hidden { Display::None } else { Display::Flex },
            // The frame's, which no rule changes.
            border: current.border,
            border_radius: current.border_radius,
            ..node(&layout, 1.0)
        };
        if *current != wanted {
            *current = wanted;
            *moved = true;
        }
    }
}

pub fn plugin(app: &mut App) {
    // Before the frame's own changes, on the layout the last one ended with.
    app.add_systems(First, answer);
}

#[cfg(test)]
mod tests;
