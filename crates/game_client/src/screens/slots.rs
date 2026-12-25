//! What the slots of the open screen hold: the player's inventory as the server told it
//! (`net::inventory`). A definition does not say yet which slots its groups show: they follow
//! one another from the first, in the definition's order.

use bevy::prelude::*;
use game_protocol::WireStack;
use game_sim::Items;

use super::ScreenRoot;
use super::view::SlotNode;
use crate::net::inventory::InventoryMirror;
use crate::ui::theme::UiTheme;

/// A stack's text height, in look pixels.
const LABEL_SIZE: f32 = 4.0;
/// The most characters of an item's name a slot shows.
const LABEL_CHARS: usize = 7;

/// The text of a slot's stack, a child of the slot.
#[derive(Component)]
pub(super) struct SlotLabel;

/// Writes each slot's stack into it, when the inventory changes or the slots are built.
pub(super) fn fill_slots(
    screens: Query<'_, '_, &ScreenRoot>,
    slots: Query<'_, '_, (Entity, Ref<'_, SlotNode>, Option<&Children>)>,
    mut labels: Query<'_, '_, &mut Text, With<SlotLabel>>,
    mirror: Option<Res<'_, InventoryMirror>>,
    items: Option<Res<'_, Items>>,
    theme: Res<'_, UiTheme>,
    mut commands: Commands<'_, '_>,
) {
    let (Some(mirror), Ok(screen)) = (mirror, screens.single()) else {
        return;
    };
    if !mirror.is_changed() && !slots.iter().any(|(_, slot, _)| slot.is_added()) {
        return;
    }
    for (entity, slot, children) in &slots {
        let held = inventory_slot(screen, &slot).and_then(|index| mirror.get(index));
        let words = held.map_or_else(String::new, |stack| label(stack, items.as_deref()));
        let written = children
            .into_iter()
            .flatten()
            .find(|&&child| labels.contains(child));
        match written {
            Some(&child) => {
                if let Ok(mut text) = labels.get_mut(child) {
                    text.set_if_neq(Text::new(words));
                }
            }
            None if words.is_empty() => {}
            None => {
                commands.entity(entity).with_child((
                    SlotLabel,
                    // A click on the words is a click on the slot.
                    Pickable::IGNORE,
                    Text::new(words),
                    TextFont {
                        font_size: FontSize::Px(LABEL_SIZE * screen.scale),
                        ..default()
                    },
                    TextColor(theme.text),
                ));
            }
        }
    }
}

/// The inventory slot `slot` shows: after those of the groups listed before its own.
pub(super) fn inventory_slot(screen: &ScreenRoot, slot: &SlotNode) -> Option<u16> {
    let mut first = 0_u16;
    for group in &screen.screen.definition.slots {
        if group.name == slot.group {
            return first.checked_add(slot.index);
        }
        first = first.saturating_add(group.count);
    }
    None
}

/// The stack in a few words: the start of its type's name, then how many when more than one.
fn label(stack: &WireStack, items: Option<&Items>) -> String {
    let name = items
        .and_then(|items| items.get(stack.kind))
        .map_or("?", |item| item.name.as_str());
    let name = name.split_once(':').map_or(name, |(_, path)| path);
    let short: String = name.chars().take(LABEL_CHARS).collect();
    match stack.count.get() {
        1 => short,
        count => format!("{short}\n{count}"),
    }
}
