//! What opens over a menu beside a button, such as the list of a choice: where it goes, and what closes it. What is in
//! it is its owner's affair.
//!
//! - **One at a time**, in the menu it is of: it goes with that menu. It closes when its button goes, when the focus
//!   goes elsewhere, by Escape ([`crate::menu`] reads it), and by a click beside it, which presses nothing else: a
//!   shield is between it and the menu.
//! - **Closing chooses nothing**, and gives the focus back to the button.
//! - It is under its button, or over it where there is more room, and follows it when the window changes. It is
//!   placed from the button and the window alone, so that it is right from its first frame.

use bevy::input_focus::{FocusCause, InputFocus};
use bevy::picking::events::PointerPress;
use bevy::prelude::*;

/// Between a popup and its button, and around it in the window.
const FROM_BUTTON: f32 = 4.0;
const FROM_WINDOW: f32 = 8.0;

/// The shield over a menu, with the popup in it.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct Over {
    /// What has the focus back.
    pub button: Entity,
    /// What it is beside, and at least as wide as.
    pub beside: Entity,
    /// The popup itself.
    pub shown: Entity,
    /// The most it takes in height, and about what it needs.
    pub most: f32,
    pub needs: f32,
}

/// Where a popup goes: from which sides of the window, and how large it may be.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Place {
    left: Option<f32>,
    right: Option<f32>,
    top: Option<f32>,
    bottom: Option<f32>,
    least_width: f32,
    most_width: f32,
    most_height: f32,
}

/// The place of a popup of `most` pixels high, that needs about `needs`, beside `button` in a window of `window`.
fn place(button: Rect, window: Vec2, (most, needs): (f32, f32)) -> Place {
    let under = window.y - button.max.y - FROM_BUTTON - FROM_WINDOW;
    let above = button.min.y - FROM_BUTTON - FROM_WINDOW;
    let down = under >= needs.min(most) || under >= above;
    let room = if down { under } else { above };
    // From the side of the window it is on: it grows toward the other.
    let from_left = button.center().x <= window.x / 2.0;
    let side = if from_left {
        button.min.x
    } else {
        window.x - button.max.x
    };
    let side = side.max(0.0);
    let most_width = (window.x - side - FROM_WINDOW).max(0.0);
    Place {
        left: from_left.then_some(side),
        right: (!from_left).then_some(side),
        top: down.then_some(button.max.y + FROM_BUTTON),
        bottom: (!down).then_some(window.y - button.min.y + FROM_BUTTON),
        least_width: button.width().min(most_width),
        most_width,
        most_height: most.min(room).max(0.0),
    }
}

/// The rectangle of the node `entity`, in the interface's pixels.
pub(crate) fn rect(world: &World, entity: Entity) -> Option<Rect> {
    let node = world.get::<ComputedNode>(entity)?;
    let at = world.get::<UiGlobalTransform>(entity)?;
    let rect = Rect::from_center_size(at.translation, node.size());
    let scale = node.inverse_scale_factor();
    Some(Rect {
        min: rect.min * scale,
        max: rect.max * scale,
    })
}

/// The root of the menu `entity` is in.
pub(crate) fn root_of(world: &World, entity: Entity) -> Entity {
    let mut root = entity;
    while let Some(parent) = world.get::<ChildOf>(root) {
        root = parent.parent();
    }
    root
}

/// The shield of a popup, over the whole of its menu.
pub(crate) fn shield() -> impl Bundle {
    (
        Node {
            position_type: PositionType::Absolute,
            left: px(0),
            top: px(0),
            width: percent(100),
            height: percent(100),
            ..default()
        },
        // Over all the menu, under the veil it opens with.
        ZIndex(i32::MAX - 1),
    )
}

/// Puts the popup of `shield` beside its button, as it was last laid out.
pub(crate) fn put(world: &mut World, shield: Entity) {
    let Some(over) = world.get::<Over>(shield).copied() else {
        return;
    };
    let size = Size {
        most: over.most,
        needs: over.needs,
        widest: f32::INFINITY,
        as_wide: true,
    };
    put_beside(world, over.shown, over.beside, size);
}

/// How large what is put beside an element may be.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Size {
    /// The most it takes in height, and about what it needs.
    pub most: f32,
    pub needs: f32,
    /// The most it takes in width.
    pub widest: f32,
    /// At least as wide as the element.
    pub as_wide: bool,
}

/// Puts `shown` beside the element `beside` of the same menu, as that was last laid out.
pub(crate) fn put_beside(world: &mut World, shown: Entity, beside: Entity, size: Size) {
    let root = root_of(world, shown);
    let (Some(button), Some(window)) = (rect(world, beside), rect(world, root)) else {
        return;
    };
    let button = Rect {
        min: button.min - window.min,
        max: button.max - window.min,
    };
    let place = place(button, window.size(), (size.most, size.needs));
    let Some(node) = world.get::<Node>(shown) else {
        return;
    };
    let side = |at: Option<f32>| at.map_or(Val::Auto, Val::Px);
    let wanted = Node {
        position_type: PositionType::Absolute,
        left: side(place.left),
        right: side(place.right),
        top: side(place.top),
        bottom: side(place.bottom),
        min_width: if size.as_wide && node.width == Val::Auto {
            px(place.least_width)
        } else {
            Val::Auto
        },
        max_width: px(place.most_width.min(size.widest)),
        max_height: px(place.most_height),
        ..node.clone()
    };
    if *node != wanted {
        world.entity_mut(shown).insert(wanted);
    }
}

/// Closes every popup; the focus is back on the button of the one that had it.
pub(crate) fn close_all(world: &mut World) {
    let mut shields = world.query::<(Entity, &Over)>();
    let open: Vec<(Entity, Over)> = (shields.iter(world))
        .map(|(shield, over)| (shield, *over))
        .collect();
    for (shield, over) in open {
        let had_focus = focus_of(world).is_none_or(|focused| is_in(world, focused, shield));
        world.despawn(shield);
        if had_focus
            && world.get_entity(over.button).is_ok()
            && let Some(mut focus) = world.get_resource_mut::<InputFocus>()
        {
            focus.set(over.button, FocusCause::Navigated);
        }
    }
}

fn focus_of(world: &World) -> Option<Entity> {
    world.get_resource::<InputFocus>()?.get()
}

pub(crate) fn is_in(world: &World, entity: Entity, shield: Entity) -> bool {
    let mut at = entity;
    while at != shield {
        let Some(parent) = world.get::<ChildOf>(at) else {
            return false;
        };
        at = parent.parent();
    }
    true
}

/// Follows the button, and closes what has none any more, or lost the focus to something else.
fn follow(shields: Query<'_, '_, Entity, With<Over>>, mut commands: Commands<'_, '_>) {
    for shield in &shields {
        commands.queue(move |world: &mut World| {
            let Some(over) = world.get::<Over>(shield).copied() else {
                return;
            };
            let left = focus_of(world).is_some_and(|focused| !is_in(world, focused, shield));
            if left || world.get_entity(over.button).is_err() {
                close_all(world);
            } else {
                put(world, shield);
            }
        });
    }
}

/// A press beside the popup closes it, and is no press for what is under the shield.
fn press_beside(
    press: On<'_, '_, PointerPress>,
    shields: Query<'_, '_, (), With<Over>>,
    mut commands: Commands<'_, '_>,
) {
    if shields.contains(press.original_event_target()) {
        commands.queue(close_all);
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.add_observer(press_beside).add_systems(
        Update,
        follow
            // Once the menus are filled: a button may have gone.
            .after(super::long::LongLists::Place)
            .in_set(crate::schedule::ClientSet::Ui),
    );
}

#[cfg(test)]
mod tests;
