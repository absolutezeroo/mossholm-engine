//! The clicks on the slots of the open screen (ADR 0025): one picks a stack up, the next puts it
//! down, each move asked of the server as one slot action. The client holds only which slot is
//! picked and how much of it: the server computes every result, and what it does not allow
//! changes nothing.
//!
//! A primary click picks a whole stack up, a secondary one half of it; then a primary click puts
//! it on an empty slot or one of its type, or swaps it with another type, and a secondary click
//! puts one down. A click on the picked slot puts it back, a double click gathers its type there.

use std::num::NonZeroU16;

use bevy::picking::events::PointerClick;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use game_protocol::{Container, ItemId, Seen, SlotAction, SlotRef, WireStack};

use super::ScreenRoot;
use super::slots::inventory_slot;
use super::view::{SlotNode, SlotStyle};
use crate::net::inventory::{InventoryMirror, ScreenRequest};
use crate::ui::look::colour;
use crate::ui::theme::UiTheme;

/// The stack picked up on the open screen, if any.
#[derive(Resource, Default, Debug)]
pub(super) struct Picked(Option<Pick>);

/// A stack picked up: where it is, which it is and how much of it was taken.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Pick {
    screen: Entity,
    slot: u16,
    item: ItemId,
    count: NonZeroU16,
}

/// A click on a slot: what it asks of the server, and what is picked after it.
fn clicked(
    mirror: &InventoryMirror,
    picked: Option<Pick>,
    screen: Entity,
    slot: u16,
    secondary: bool,
    clicks: u8,
) -> (Option<SlotAction>, Option<Pick>) {
    let Some(revision) = mirror.revision() else {
        return (None, None);
    };
    let seen = |slot, stack: &WireStack| Seen {
        at: place(slot),
        item: stack.item,
        count: stack.count,
        revision,
    };
    let double = !secondary && clicks > 1;
    let there = mirror.get(slot);
    // What was picked may have moved or shrunk since.
    let held = picked.and_then(|pick| {
        let stack = mirror
            .get(pick.slot)
            .filter(|stack| stack.item == pick.item)?;
        Some((pick, stack, pick.count.min(stack.count)))
    });
    let Some((pick, stack, count)) = held else {
        let Some(there) = there else {
            return (None, None);
        };
        if double {
            let into = seen(slot, there);
            return (Some(SlotAction::Merge { into }), None);
        }
        let count = if secondary {
            NonZeroU16::new(there.count.get().div_ceil(2)).unwrap_or(there.count)
        } else {
            there.count
        };
        let pick = Pick {
            screen,
            slot,
            item: there.item,
            count,
        };
        return (None, Some(pick));
    };
    if slot == pick.slot {
        let gather = double.then(|| SlotAction::Merge {
            into: seen(slot, stack),
        });
        return (gather, None);
    }
    let from = seen(pick.slot, stack);
    if there.is_some_and(|there| there.kind != stack.kind) {
        // Only a whole stack changes places with another type.
        return if !secondary && count == stack.count {
            let to = place(slot);
            (Some(SlotAction::Swap { from, to }), None)
        } else {
            (None, Some(pick))
        };
    }
    let moved = if secondary { NonZeroU16::MIN } else { count };
    let left = NonZeroU16::new(count.get().saturating_sub(moved.get()));
    let action = SlotAction::Move {
        from,
        to: place(slot),
        count: moved,
    };
    (Some(action), left.map(|count| Pick { count, ..pick }))
}

fn place(slot: u16) -> SlotRef {
    SlotRef {
        container: Container::Player,
        slot,
    }
}

/// A click on a slot of the open screen.
pub(super) fn click_slot(
    mut click: On<'_, '_, PointerClick>,
    slots: Query<'_, '_, &SlotNode>,
    screens: Query<'_, '_, (Entity, &ScreenRoot)>,
    mirror: Option<Res<'_, InventoryMirror>>,
    mut picked: ResMut<'_, Picked>,
    mut requests: MessageWriter<'_, ScreenRequest>,
) {
    let secondary = match click.button {
        PointerButton::Primary => false,
        PointerButton::Secondary => true,
        PointerButton::Middle => return,
    };
    let Ok(node) = slots.get(click.entity) else {
        return;
    };
    let count = click.count;
    click.propagate(false);
    let (Some(mirror), Ok((screen, root))) = (mirror, screens.single()) else {
        return;
    };
    let Some(slot) = inventory_slot(root, node) else {
        return;
    };
    let current = picked.0.filter(|pick| pick.screen == screen);
    let (action, next) = clicked(&mirror, current, screen, slot, secondary, count);
    picked.0 = next;
    if let Some(action) = action {
        requests.write(ScreenRequest::Slot(action));
    }
}

/// Lights the border of the picked slot, and lets the pick go with its screen or its stack.
pub(super) fn mark_picked(
    screens: Query<'_, '_, (Entity, &ScreenRoot)>,
    mut slots: Query<'_, '_, (&SlotNode, &SlotStyle, &mut BorderColor)>,
    mirror: Option<Res<'_, InventoryMirror>>,
    mut picked: ResMut<'_, Picked>,
    theme: Res<'_, UiTheme>,
) {
    let screen = screens.single().ok();
    let kept = picked.0.filter(|pick| {
        screen.is_some_and(|(entity, _)| entity == pick.screen)
            && mirror
                .as_ref()
                .and_then(|mirror| mirror.get(pick.slot))
                .is_some_and(|stack| stack.item == pick.item)
    });
    if picked.0 != kept {
        picked.0 = kept;
    }
    let Some((_, root)) = screen else {
        return;
    };
    for (node, SlotStyle(style), mut border) in &mut slots {
        let lit = kept.is_some_and(|pick| inventory_slot(root, node) == Some(pick.slot));
        let color = if lit {
            colour(style.picked.as_deref(), theme.text)
        } else {
            colour(style.border.as_deref(), theme.button_border_color)
        };
        border.set_if_neq(BorderColor::all(color));
    }
}

#[cfg(test)]
mod tests;
