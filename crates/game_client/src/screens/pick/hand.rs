//! The picked stack drawn under the pointer, as its slot draws it (ADR 0025): what is in hand has left its
//! slot for the player's eyes alone, the server still holds it there. What is laid down stays where it
//! was let go until the server answers.

use bevy::prelude::*;
use bevy::ui::UiScale;
use bevy::ui_widgets::Activate;
use bevy::window::PrimaryWindow;
use game_content::items::ItemType;
use game_protocol::{SlotRef, WireStack};
use game_sim::Items;

use super::super::ScreenRoot;
use super::super::keys::KeyPointer;
use super::super::slots::{ItemIcons, Shown, draw_stack, inventory_slot, left};
use super::super::view::{SlotNode, SlotStyle, slot_node};
use super::Picked;
use crate::net::inventory::InventoryMirror;
use crate::ui::escape::EscapePresses;
use crate::ui::theme::UiTheme;

/// The node of the stack in hand.
#[derive(Component, Debug)]
pub(in crate::screens) struct InHand {
    shows: Shows,
    /// From its corner to its middle, which the pointer holds.
    middle: Vec2,
}

/// What the node was drawn for: drawn again when it differs.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Shows {
    /// Where the stack is, whose look it keeps.
    slot: SlotRef,
    stack: WireStack,
    scale: f32,
}

/// Keeps one node for what is in hand, none when nothing is.
pub(in crate::screens) fn draw(
    screens: Query<'_, '_, &ScreenRoot>,
    slots: Query<'_, '_, (&SlotNode, &SlotStyle, &Node), Without<InHand>>,
    hands: Query<'_, '_, (Entity, &InHand, &Node, &Visibility)>,
    (picked, mirror): (Res<'_, Picked>, Option<Res<'_, InventoryMirror>>),
    items: Option<Res<'_, Items>>,
    icons: Res<'_, ItemIcons>,
    theme: Res<'_, UiTheme>,
    mut commands: Commands<'_, '_>,
) {
    let screen = screens.single().ok();
    let wanted = screen.zip(mirror.as_deref()).and_then(|(screen, mirror)| {
        let (slot, stack) = picked.in_hand(mirror)?;
        let shows = Shows {
            slot,
            stack,
            scale: screen.scale,
        };
        Some((screen, mirror, shows))
    });
    let mut up = false;
    // Where the node was, so that the one drawn in its place does not jump.
    let mut was = None;
    for (entity, hand, node, visibility) in &hands {
        let same = (wanted.as_ref()).is_some_and(|(.., shows)| *shows == hand.shows);
        if same && !icons.is_changed() {
            up = true;
        } else {
            was = Some((node.left, node.top, *visibility));
            commands.entity(entity).try_despawn();
        }
    }
    let Some((screen, mirror, shows)) = wanted.filter(|_| !up) else {
        return;
    };
    let from =
        (slots.iter()).find(|(node, ..)| inventory_slot(screen, node, mirror) == Some(shows.slot));
    let Some((_, SlotStyle(style), laid_out)) = from else {
        return;
    };
    let (left_at, top, visibility) = was.unwrap_or((Val::Auto, Val::Auto, Visibility::Hidden));
    // A size in parts of its parent would be one in parts of the window here: the look's side then.
    let in_pixels = |length| match length {
        Val::Px(_) => length,
        _ => Val::Auto,
    };
    let node = Node {
        position_type: PositionType::Absolute,
        left: left_at,
        top,
        width: in_pixels(laid_out.width),
        height: in_pixels(laid_out.height),
        margin: UiRect::ZERO,
        ..laid_out.clone()
    };
    // The slot's room and border, without their colours: the picture is as large as in the slot.
    let (node, ..) = slot_node(&theme, shows.scale, node, style);
    let half = |length| match length {
        Val::Px(pixels) => pixels / 2.0,
        _ => 0.0,
    };
    let middle = Vec2::new(half(node.width), half(node.height));
    let item = (items.as_ref()).and_then(|items| items.get(shows.stack.kind));
    let shown = Shown {
        name: item.map_or("?", |item| item.name.as_str()),
        count: shows.stack.count.get(),
        icon: icons.of(shows.stack.kind, mirror.is_improved(shows.stack.mark)),
        left: left(item.and_then(ItemType::uses), shows.stack.wear),
        cooldown: item.and_then(|item| item.cooldown.as_ref()),
    };
    let root = (
        InHand { shows, middle },
        // What is under the pointer is the slot below, never the stack it holds.
        Pickable::IGNORE,
        node,
        // Over every screen, as the tooltip, which is not there meanwhile.
        GlobalZIndex(2),
        visibility,
    );
    commands.spawn(root).with_children(|hand| {
        draw_stack(hand, &shown, style, shows.scale, &theme);
    });
}

/// Escape puts back what is in hand, while the keys have the pointer: by the mouse, a click does.
pub(in crate::screens) fn put_back(
    pressed: On<'_, '_, Activate>,
    hands: Query<'_, '_, (), With<InHand>>,
    mut picked: ResMut<'_, Picked>,
) {
    if hands.contains(pressed.entity) {
        picked.pick = None;
    }
}

/// Holds the stack by its middle under the pointer, while there is one in hand; at the corner of the slot that has the
/// keyboard, whose own stack is seen.
pub(in crate::screens) fn follow(
    windows: Query<'_, '_, &Window, With<PrimaryWindow>>,
    interface: Option<Res<'_, UiScale>>,
    picked: Res<'_, Picked>,
    keys: KeyPointer<'_, '_>,
    mut hands: Query<
        '_,
        '_,
        (
            Entity,
            &InHand,
            &mut Node,
            &mut Visibility,
            Has<EscapePresses>,
        ),
    >,
    mut commands: Commands<'_, '_>,
) {
    let ui = interface
        .map_or(1.0, |interface| interface.0)
        .max(f32::EPSILON);
    let slot = keys.slot();
    let by_keys = slot.is_some() && picked.is_some();
    for (hand, .., goes_back) in &hands {
        if by_keys && !goes_back {
            commands.entity(hand).try_insert(EscapePresses::Hand);
        } else if goes_back && !by_keys {
            commands.entity(hand).try_remove::<EscapePresses>();
        }
    }
    let mouse = windows.single().ok().and_then(Window::cursor_position);
    let pointer = slot.map_or_else(|| mouse.map(|mouse| mouse / ui), |slot| Some(slot.max));
    let Some(pointer) = pointer else {
        // Out of the window: it stays where it was.
        return;
    };
    for (_, hand, mut node, mut visibility, _) in &mut hands {
        // Let go, it waits there for the server's answer.
        if !picked.is_some() && *visibility != Visibility::Hidden {
            continue;
        }
        let to = pointer - hand.middle;
        let (left, top) = (Val::Px(to.x), Val::Px(to.y));
        if node.left != left || node.top != top {
            node.left = left;
            node.top = top;
        }
        visibility.set_if_neq(Visibility::Inherited);
    }
}

#[cfg(test)]
mod tests;
