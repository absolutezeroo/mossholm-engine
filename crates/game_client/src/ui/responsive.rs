//! An element whose layout answers to the room its parent leaves it (`game_content`'s
//! `ResponsiveRule`): [`Responsive`] writes the rules that hold into its [`Node`], where it is. Nothing
//! is built again: what is typed, the cursor, the focus and the scroll stay.
//!
//! The room is read from the last layout, at the start of the next frame. So an element shows its base
//! layout for one frame when it is built, and one more for each element with rules it is inside. It
//! settles after that: what is measured never follows what the rules change (the look is refused
//! otherwise).
//!
//! It is counted as if the words were of their usual size: with words half as large again, 900 pixels hold what 600 did.

use bevy::ecs::message::MessageUpdateSystems;
use bevy::input_focus::{InputFocus, InputFocusVisible};
use bevy::prelude::*;
use bevy::sprite::BorderRect;
use bevy::text::RemSize;
use bevy::ui_widgets::ScrollIntoView;
use game_content::screens::Layout;

use super::look::{node, of_words};
use super::scale;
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

    /// For the inspector: the room its rules were last read for, which of them hold, counted from 1, and how many there are.
    pub(crate) fn applied(&self) -> Option<(Vec2, Vec<usize>, usize)> {
        let room = self.room?;
        let held = self.layout.rules_in_room(room.x, room.y).collect();
        Some((room, held, self.layout.responsive.len()))
    }
}

/// What a parent leaves inside its border, its padding and its scrollbar, in the interface's pixels;
/// `None` before it is laid out, or while it is not shown.
///
/// Bevy keeps the size of a node as it was laid out, but its padding and its border rounded to the
/// window's pixels, up or down with where the node stands: at a scale of 0.8, a padding of 22 counts as
/// 22.5. So theirs are read from the [`Node`], or one room would give two layouts.
fn room_in(parent: &Node, laid: &ComputedNode) -> Option<Vec2> {
    let whole = laid.unrounded_size();
    if whole.min_element() <= 0.0 {
        return None;
    }
    let scale = laid.inverse_scale_factor();
    let inset = |said: UiRect, laid: BorderRect| {
        let side = |said: Val, laid: f32| match said {
            Val::Px(pixels) => pixels,
            _ => laid * scale,
        };
        Vec2::new(
            side(said.left, laid.min_inset.x) + side(said.right, laid.max_inset.x),
            side(said.top, laid.min_inset.y) + side(said.bottom, laid.max_inset.y),
        )
    };
    let (border, padding) = (laid.border(), laid.padding());
    let scrollbar = laid.content_inset().max_inset - border.max_inset - padding.max_inset;
    let room =
        (whole - scrollbar) * scale - inset(parent.border, border) - inset(parent.padding, padding);
    // A width of 900 comes out of the scale as 899.9999: it is 900 all the same.
    Some((room.max(Vec2::ZERO) * 100.0).round() / 100.0)
}

/// Gives each element the layout of the room its parent now leaves. `moved`: whether the last run
/// changed one, since laid out.
pub(super) fn answer(
    mut elements: Query<'_, '_, (Entity, &mut Responsive, &ChildOf, Has<Text>)>,
    mut nodes: Query<'_, '_, &mut Node>,
    laid: Query<'_, '_, &ComputedNode>,
    words: Option<Res<'_, RemSize>>,
    focus: Option<Res<'_, InputFocus>>,
    visible: Option<Res<'_, InputFocusVisible>>,
    rows: ScrolledRows<'_, '_>,
    mut moved: Local<'_, bool>,
    mut changed: Local<'_, Vec<(Entity, Node)>>,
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
    let larger = scale::of_words(words.as_deref());
    for (entity, mut responsive, parent, is_words) in &mut elements {
        let parent = parent.parent();
        let (Ok(around), Ok(laid)) = (nodes.get(parent), laid.get(parent)) else {
            continue;
        };
        let Some(room) = room_in(around, laid) else {
            continue;
        };
        // To the hundredth, as it is measured.
        let room = (room / larger * 100.0).round() / 100.0;
        if responsive.room == Some(room) {
            continue;
        }
        responsive.room = Some(room);
        let Ok(current) = nodes.get(entity) else {
            continue;
        };
        let (layout, hidden) = responsive.layout.in_room(room.x, room.y);
        let mut wanted = Node {
            display: if hidden { Display::None } else { Display::Flex },
            // The frame's, which no rule changes.
            border: current.border,
            border_radius: current.border_radius,
            ..node(&layout, 1.0)
        };
        if is_words {
            of_words(&mut wanted);
        }
        if *current != wanted {
            changed.push((entity, wanted));
        }
    }
    // Once every room is read: one is measured in the padding it was laid out with.
    for (entity, wanted) in changed.drain(..) {
        if let Ok(mut node) = nodes.get_mut(entity) {
            *node = wanted;
            *moved = true;
        }
    }
}

pub fn plugin(app: &mut App) {
    // Before the frame's own changes, on the layout the last one ended with. Bevy turns the messages
    // over with the whole `World` in hand: after it, as nothing here reads one.
    app.add_systems(First, answer.after(MessageUpdateSystems));
}

#[cfg(test)]
mod tests;
