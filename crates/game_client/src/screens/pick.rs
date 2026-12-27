//! The clicks on the slots of the open screen (ADR 0025): one picks a stack up, the next puts it
//! down, each move asked of the server as one slot action. The client holds only which slot is
//! picked and how much of it: the server computes every result, and what it does not allow
//! changes nothing. What is picked is drawn under the pointer ([`hand`]) and taken from what its slot
//! shows.
//!
//! A primary click picks a whole stack up, a secondary one half of it; then a primary click puts
//! it on an empty slot or one of its type, or swaps it with another type, and a secondary click
//! puts one down. A click on the picked slot puts it back, a double click gathers its type there.
//! A click around the window throws what is picked, one at a time with the secondary button.
//! A primary click with Shift held sends a stack where the server picks; a middle click sorts. A
//! whole stack picked up and dragged over several slots with the primary button is spread over
//! them.

pub(super) mod hand;

use std::num::NonZeroU16;
use std::time::Duration;

use bevy::picking::events::PointerClick;
use bevy::picking::hover::Hovered;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::time::Real;
use game_protocol::{BoundedList, ItemId, MAX_SPLIT_SLOTS, Seen, SlotAction, SlotRef, WireStack};

use super::ScreenRoot;
use super::slots::inventory_slot;
use super::view::{SlotNode, SlotStyle};
use crate::net::connection::ConnectionSettings;
use crate::net::inventory::{InventoryMirror, ScreenRequest};
use crate::net::silence::waited;
use crate::ui::look::colour;
use crate::ui::theme::UiTheme;

/// The stack picked up on the open screen, if any, and what was asked to leave its slot.
#[derive(Resource, Default, Debug)]
pub(crate) struct Picked {
    pick: Option<Pick>,
    asked: Option<Asked>,
}

/// What was asked to leave its slot and the server has not answered: it is shown neither back in its slot nor
/// where it goes, which only the server says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Asked {
    screen: Entity,
    from: Seen,
    count: u16,
    /// [`InventoryMirror::times_whole`] when it was asked.
    times_whole: u32,
}

impl Asked {
    /// Whether the server said anything of the slot's holder since: it did as asked, or sent all again.
    fn answered(&self, mirror: &InventoryMirror) -> bool {
        mirror.revision_of(self.from.at.container) != Some(self.from.revision)
            || mirror.times_whole() != self.times_whole
    }
}

impl Picked {
    pub fn is_some(&self) -> bool {
        self.pick.is_some()
    }

    fn on(&self, screen: Entity) -> Option<Pick> {
        self.pick.filter(|pick| pick.screen == screen)
    }

    /// Remembers what `action`, asked now, takes out of a slot.
    fn ask(&mut self, mirror: &InventoryMirror, screen: Entity, action: &SlotAction) {
        let (from, count) = match action {
            SlotAction::Move { from, count, .. }
            | SlotAction::Drop { from, count }
            | SlotAction::Discard { from, count } => (*from, count.get()),
            SlotAction::Swap { from, .. } | SlotAction::Split { from, .. } => {
                (*from, from.count.get())
            }
            _ => return,
        };
        // Several, one at a time, before the first answer.
        let before = (self.asked)
            .filter(|asked| asked.from == from && !asked.answered(mirror))
            .map_or(0, |asked| asked.count);
        self.asked = Some(Asked {
            screen,
            from,
            count: count.saturating_add(before),
            times_whole: mirror.times_whole(),
        });
    }

    /// How much of the stack `item` of `slot` is in hand or on its way.
    fn taken(&self, slot: SlotRef, item: ItemId) -> u16 {
        let picked = (self.pick)
            .filter(|pick| (pick.slot, pick.item) == (slot, item))
            .map_or(0, |pick| pick.count.get());
        let asked = (self.asked)
            .filter(|asked| (asked.from.at, asked.from.item) == (slot, item))
            .map_or(0, |asked| asked.count);
        picked.saturating_add(asked)
    }

    /// What `slot` shows: its stack without what was taken from it.
    pub(super) fn leaves(&self, mirror: &InventoryMirror, slot: SlotRef) -> Option<WireStack> {
        let stack = *mirror.at(slot)?;
        let left = (stack.count.get()).saturating_sub(self.taken(slot, stack.item));
        let count = NonZeroU16::new(left)?;
        Some(WireStack { count, ..stack })
    }

    /// The stack under the pointer, with as much as was taken of it, and the slot it is of.
    fn in_hand(&self, mirror: &InventoryMirror) -> Option<(SlotRef, WireStack)> {
        let slot =
            (self.pick.map(|pick| pick.slot)).or_else(|| self.asked.map(|asked| asked.from.at))?;
        let stack = *mirror.at(slot)?;
        let taken = self.taken(slot, stack.item).min(stack.count.get());
        let count = NonZeroU16::new(taken)?;
        Some((slot, WireStack { count, ..stack }))
    }

    /// Asks for what is picked on `screen` to go for good, one of it with the `secondary` button; what is left stays
    /// picked.
    pub(super) fn discarded(
        &mut self,
        mirror: &InventoryMirror,
        screen: Entity,
        secondary: bool,
    ) -> Option<SlotAction> {
        let pick = self.on(screen)?;
        let (gone, left) = given_up(mirror, pick, secondary);
        self.pick = left;
        let (from, count) = gone?;
        let action = SlotAction::Discard { from, count };
        self.ask(mirror, screen, &action);
        Some(action)
    }
}

/// The slots a picked stack has been dragged over, in order, while the primary button is held.
#[derive(Resource, Default, Debug)]
pub(super) struct Dragged(Vec<SlotRef>);

/// A stack picked up: where it is, which it is and how much of it was taken.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Pick {
    screen: Entity,
    slot: SlotRef,
    item: ItemId,
    count: NonZeroU16,
}

/// A click on a slot: what it asks of the server, and what is picked after it.
fn clicked(
    mirror: &InventoryMirror,
    picked: Option<Pick>,
    screen: Entity,
    slot: SlotRef,
    secondary: bool,
    clicks: u8,
) -> (Option<SlotAction>, Option<Pick>) {
    if mirror.revision_of(slot.container).is_none() {
        return (None, None);
    }
    let double = !secondary && clicks > 1;
    let there = mirror.at(slot);
    // What was picked may have moved or shrunk since.
    let held = picked.and_then(|pick| {
        let stack = mirror
            .at(pick.slot)
            .filter(|stack| stack.item == pick.item)?;
        Some((pick, stack, pick.count.min(stack.count)))
    });
    let Some((pick, stack, count)) = held else {
        let Some(there) = there else {
            return (None, None);
        };
        if double {
            let into = mirror.seen(slot);
            return (into.map(|into| SlotAction::Merge { into }), None);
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
        let gather = mirror
            .seen(slot)
            .filter(|_| double)
            .map(|into| SlotAction::Merge { into });
        return (gather, None);
    }
    let Some(from) = mirror.seen(pick.slot) else {
        return (None, None);
    };
    if there.is_some_and(|there| (there.kind, there.mark) != (stack.kind, stack.mark)) {
        // Only a whole stack changes places with another type.
        return if !secondary && count == stack.count {
            (Some(SlotAction::Swap { from, to: slot }), None)
        } else {
            (None, Some(pick))
        };
    }
    let moved = if secondary { NonZeroU16::MIN } else { count };
    let left = NonZeroU16::new(count.get().saturating_sub(moved.get()));
    let action = SlotAction::Move {
        from,
        to: slot,
        count: moved,
    };
    (Some(action), left.map(|count| Pick { count, ..pick }))
}

/// What the player lets go of what is picked, all of it or one with the `secondary` button, and what stays picked.
fn given_up(
    mirror: &InventoryMirror,
    pick: Pick,
    secondary: bool,
) -> (Option<(Seen, NonZeroU16)>, Option<Pick>) {
    let Some(from) = (mirror.seen(pick.slot)).filter(|from| from.item == pick.item) else {
        return (None, None);
    };
    let held = pick.count.min(from.count);
    let count = if secondary { NonZeroU16::MIN } else { held };
    let left = NonZeroU16::new(held.get() - count.get());
    (
        Some((from, count)),
        left.map(|count| Pick { count, ..pick }),
    )
}

/// A click around the window: what it throws of what is picked, and what stays picked.
fn thrown(
    mirror: &InventoryMirror,
    pick: Pick,
    secondary: bool,
) -> (Option<SlotAction>, Option<Pick>) {
    let (gone, left) = given_up(mirror, pick, secondary);
    let action = gone.map(|(from, count)| SlotAction::Drop { from, count });
    (action, left)
}

/// Whether a drag of `pick` that went over `trail` takes `slot` too.
fn spreads(mirror: &InventoryMirror, pick: Pick, trail: &[SlotRef], slot: SlotRef) -> bool {
    let Some(stack) = mirror.at(pick.slot).filter(|stack| stack.item == pick.item) else {
        return false;
    };
    // Only a whole stack is spread (half of one goes down one at a time), over no more slots
    // than it counts.
    pick.count == stack.count
        && slot != pick.slot
        && !trail.contains(&slot)
        && trail.len() < MAX_SPLIT_SLOTS.min(usize::from(stack.count.get()))
        && (mirror.at(slot))
            .is_none_or(|there| (there.kind, there.mark) == (stack.kind, stack.mark))
}

/// What a drag of `pick` over `trail` asks: nothing for fewer than two slots.
fn split(mirror: &InventoryMirror, pick: Pick, trail: Vec<SlotRef>) -> Option<SlotAction> {
    if trail.len() < 2 {
        return None;
    }
    Some(SlotAction::Split {
        from: mirror
            .seen(pick.slot)
            .filter(|from| from.item == pick.item)?,
        over: BoundedList::new(trail)?,
    })
}

/// Follows a picked stack dragged over slots with the primary button held, and asks for its
/// spreading over them when the button is let go.
pub(super) fn drag(
    buttons: Option<Res<'_, ButtonInput<MouseButton>>>,
    screens: Query<'_, '_, (Entity, &ScreenRoot)>,
    slots: Query<'_, '_, (&SlotNode, &Hovered)>,
    mirror: Option<Res<'_, InventoryMirror>>,
    mut picked: ResMut<'_, Picked>,
    mut dragged: ResMut<'_, Dragged>,
    mut requests: MessageWriter<'_, ScreenRequest>,
) {
    let (Some(buttons), Some(mirror), Ok((screen, root))) = (buttons, mirror, screens.single())
    else {
        dragged.0.clear();
        return;
    };
    let current = picked.on(screen);
    if buttons.pressed(MouseButton::Left) {
        // A drag starts with the press: a button held since before the pick drags nothing.
        let started = buttons.just_pressed(MouseButton::Left) || !dragged.0.is_empty();
        let over = slots
            .iter()
            .find(|(_, hovered)| hovered.get())
            .and_then(|(node, _)| inventory_slot(root, node, &mirror));
        if let (true, Some(pick), Some(slot)) = (started, current, over)
            && spreads(&mirror, pick, &dragged.0, slot)
        {
            dragged.0.push(slot);
        }
        return;
    }
    // The click of this release, if any, was read before: it left a drag of two slots alone.
    let trail = std::mem::take(&mut dragged.0);
    if let Some(action) = current.and_then(|pick| split(&mirror, pick, trail)) {
        picked.pick = None;
        picked.ask(&mirror, screen, &action);
        requests.write(ScreenRequest::Slot(action));
    }
}

/// A click on a slot of the open screen.
pub(super) fn click_slot(
    mut click: On<'_, '_, PointerClick>,
    slots: Query<'_, '_, &SlotNode>,
    screens: Query<'_, '_, (Entity, &ScreenRoot)>,
    mirror: Option<Res<'_, InventoryMirror>>,
    keys: Option<Res<'_, ButtonInput<KeyCode>>>,
    dragged: Res<'_, Dragged>,
    mut picked: ResMut<'_, Picked>,
    mut requests: MessageWriter<'_, ScreenRequest>,
) {
    let Ok(node) = slots.get(click.entity) else {
        // The screen itself is what is hit around its window: a click in it only passes there.
        let around = click.entity == click.original_event_target();
        let (Some(mirror), Ok((screen, _)), true) = (mirror, screens.get(click.entity), around)
        else {
            return;
        };
        let secondary = match click.button {
            PointerButton::Primary => false,
            PointerButton::Secondary => true,
            PointerButton::Middle => return,
        };
        if let Some(pick) = picked.on(screen) {
            let (action, left) = thrown(&mirror, pick, secondary);
            picked.pick = left;
            if let Some(action) = &action {
                picked.ask(&mirror, screen, action);
            }
            requests.write_batch(action.map(ScreenRequest::Slot));
        }
        return;
    };
    let count = click.count;
    click.propagate(false);
    let (Some(mirror), Ok((screen, root))) = (mirror, screens.single()) else {
        return;
    };
    let Some(slot) = inventory_slot(root, node, &mirror) else {
        return;
    };
    // The end of a drag over several slots is no click.
    if dragged.0.len() >= 2 {
        return;
    }
    let secondary = match click.button {
        PointerButton::Primary => false,
        PointerButton::Secondary => true,
        PointerButton::Middle => {
            picked.pick = None;
            requests.write(ScreenRequest::Slot(SlotAction::Sort {
                container: slot.container,
            }));
            return;
        }
    };
    // The screen's own modifier, as the menus' own keys are.
    let quick = !secondary
        && keys.is_some_and(|keys| keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]));
    if quick {
        picked.pick = None;
        if let Some(from) = mirror.seen(slot) {
            requests.write(ScreenRequest::Slot(SlotAction::QuickMove { from }));
        }
        return;
    }
    let current = picked.on(screen);
    let (action, next) = clicked(&mirror, current, screen, slot, secondary, count);
    picked.pick = next;
    if let Some(action) = action {
        picked.ask(&mirror, screen, &action);
        requests.write(ScreenRequest::Slot(action));
    }
}

/// Lets the pick go with its screen or its stack, and what was asked with the server's answer. A refusal
/// may come without a word: past the setting `slot_answer_timeout_ms`, the stack is shown where the
/// server last said it is.
pub(super) fn keep(
    screens: Query<'_, '_, Entity, With<ScreenRoot>>,
    mirror: Option<Res<'_, InventoryMirror>>,
    settings: Option<Res<'_, ConnectionSettings>>,
    time: Option<Res<'_, Time<Real>>>,
    mut picked: ResMut<'_, Picked>,
    mut since: Local<'_, (Option<Asked>, Duration)>,
) {
    let screen = screens.single().ok();
    let mirror = mirror.as_deref();
    let pick = picked.pick.filter(|pick| {
        screen == Some(pick.screen)
            && mirror
                .and_then(|mirror| mirror.at(pick.slot))
                .is_some_and(|stack| stack.item == pick.item)
    });
    if picked.pick != pick {
        picked.pick = pick;
    }
    // Counted apart: written each frame, `Picked` would have every slot drawn again.
    if since.0 == picked.asked {
        since.1 += time.map_or(Duration::ZERO, |time| waited(&time));
    } else {
        *since = (picked.asked, Duration::ZERO);
    }
    let longest = settings.map_or_else(
        || ConnectionSettings::default().slot_answer_timeout_ms,
        |settings| settings.slot_answer_timeout_ms,
    );
    let asked = picked.asked.filter(|asked| {
        screen == Some(asked.screen)
            && mirror.is_some_and(|mirror| !asked.answered(mirror))
            && since.1 < Duration::from_millis(longest)
    });
    if picked.asked != asked {
        picked.asked = asked;
    }
}

/// Lights the border of the picked slot, and of those a drag goes over.
pub(super) fn mark_picked(
    screens: Query<'_, '_, &ScreenRoot>,
    mut slots: Query<'_, '_, (&SlotNode, &SlotStyle, &mut BorderColor)>,
    mirror: Option<Res<'_, InventoryMirror>>,
    picked: Res<'_, Picked>,
    dragged: Res<'_, Dragged>,
    theme: Res<'_, UiTheme>,
) {
    let Ok(root) = screens.single() else {
        return;
    };
    for (node, SlotStyle(style), mut border) in &mut slots {
        let lit = (picked.pick.zip(mirror.as_deref())).is_some_and(|(pick, mirror)| {
            inventory_slot(root, node, mirror)
                .is_some_and(|slot| slot == pick.slot || dragged.0.contains(&slot))
        });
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
