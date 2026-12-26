//! What the slots of the open screen hold: the player's inventory as the server told it
//! (`net::inventory`). A definition does not say yet which slots its groups show: they follow
//! one another from the first, in the definition's order.

use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use game_sim::Items;
use game_voxel::ItemTypeId;

use super::ScreenRoot;
use super::view::SlotNode;
use crate::net::inventory::InventoryMirror;
use crate::ui::theme::UiTheme;

/// A stack's text height, in look pixels.
const LABEL_SIZE: f32 = 4.0;
/// The most characters of an item's name a slot shows.
const LABEL_CHARS: usize = 7;

/// The pictures of the items, by type: `None` for one that has none. Drawn by who knows the
/// items' looks (`crate::character`).
#[derive(Resource, Default, Debug)]
pub(crate) struct ItemIcons(pub HashMap<ItemTypeId, Option<Handle<Image>>>);

/// What a slot shows of its stack, a child of the slot.
#[derive(Component)]
pub(super) struct SlotContent;

/// Draws each slot's stack in it, when the inventory or its pictures change or the slots are
/// built: the item's picture (else its name), how many when more than one, and what is left of
/// a worn tool.
pub(super) fn fill_slots(
    screens: Query<'_, '_, &ScreenRoot>,
    slots: Query<'_, '_, (Entity, Ref<'_, SlotNode>, Option<&Children>)>,
    drawn: Query<'_, '_, (), With<SlotContent>>,
    mirror: Option<Res<'_, InventoryMirror>>,
    items: Option<Res<'_, Items>>,
    icons: Res<'_, ItemIcons>,
    theme: Res<'_, UiTheme>,
    mut commands: Commands<'_, '_>,
) {
    let (Some(mirror), Ok(screen)) = (mirror, screens.single()) else {
        return;
    };
    let changed = mirror.is_changed() || icons.is_changed();
    if !changed && !slots.iter().any(|(_, slot, _)| slot.is_added()) {
        return;
    }
    for (entity, slot, children) in &slots {
        for &child in children.into_iter().flatten() {
            if drawn.contains(child) {
                commands.entity(child).try_despawn();
            }
        }
        let Some(stack) = inventory_slot(screen, &slot).and_then(|index| mirror.get(index)) else {
            continue;
        };
        let item = items.as_ref().and_then(|items| items.get(stack.kind));
        let icon = icons.0.get(&stack.kind).and_then(Option::as_ref);
        commands.entity(entity).with_children(|slot| {
            if let Some(icon) = icon {
                slot.spawn((
                    SlotContent,
                    // A click on what is drawn is a click on the slot.
                    Pickable::IGNORE,
                    ImageNode::new(icon.clone()),
                    Node {
                        position_type: PositionType::Absolute,
                        width: Val::Percent(100.0),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    ZIndex(-1),
                ));
            }
            let name = item.map_or("?", |item| item.name.as_str());
            let words = label(name, stack.count.get(), icon.is_some());
            if !words.is_empty() {
                slot.spawn((
                    SlotContent,
                    Pickable::IGNORE,
                    Text::new(words),
                    TextFont {
                        font_size: FontSize::Px(LABEL_SIZE * screen.scale),
                        ..default()
                    },
                    TextColor(theme.text),
                ));
            }
            let uses = item.and_then(|item| item.durability);
            if let Some(uses) = uses.filter(|_| stack.wear > 0) {
                let left = f32::from(uses.saturating_sub(stack.wear)) / f32::from(uses.max(1));
                slot.spawn((
                    SlotContent,
                    Pickable::IGNORE,
                    BackgroundColor(theme.text),
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::ZERO,
                        bottom: Val::ZERO,
                        width: Val::Percent(100.0 * left),
                        height: Val::Px(screen.scale),
                        ..default()
                    },
                ));
            }
        });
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

/// What a slot writes of `count` of the item `name`: how many when more than one, after the
/// start of its name when no picture says which it is.
fn label(name: &str, count: u16, pictured: bool) -> String {
    let name = name.split_once(':').map_or(name, |(_, path)| path);
    let short: String = name.chars().take(LABEL_CHARS).collect();
    match (pictured, count) {
        (true, 1) => String::new(),
        (true, count) => count.to_string(),
        (false, 1) => short,
        (false, count) => format!("{short}\n{count}"),
    }
}

#[cfg(test)]
mod label_tests {
    use super::label;

    #[test]
    fn a_picture_leaves_only_the_count() {
        assert_eq!(label("ns:wooden_thing", 1, true), "");
        assert_eq!(label("ns:wooden_thing", 3, true), "3");
        assert_eq!(label("ns:wooden_thing", 1, false), "wooden_");
        assert_eq!(label("ns:wooden_thing", 3, false), "wooden_\n3");
    }
}
