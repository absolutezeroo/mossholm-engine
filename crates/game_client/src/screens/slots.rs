//! What the slots of the open screen hold: the player's inventory, or the container the screen
//! shows, as the server told them (`net::inventory`). A group says whose slots it shows; those of
//! each holder follow one another from its first, in the definition's order. A grid's are the player's
//! too, past those of its inventory.

use std::collections::BTreeMap;

use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use game_content::items::{Cooldown, ItemType};
use game_content::screens::{Direction, SlotHolder, SlotLook};
use game_protocol::{Container, FIRST_GRID_SLOT, FIRST_WORN_SLOT, SlotRef};
use game_sim::{Items, Tick};
use game_voxel::ItemTypeId;

use super::ScreenRoot;
use super::pick::Picked;
use super::view::{SlotNode, SlotStyle};
use crate::cooldowns::Cooldowns;
use crate::net::inventory::InventoryMirror;
use crate::ui::look::{colour, image};
use crate::ui::scale::text_size;
use crate::ui::theme::UiTheme;

/// A stack's text height in look pixels, where the look says none (`SlotLook::count_size`).
const LABEL_SIZE: u16 = 4;
/// The most characters of an item's name a slot shows, where the look says none.
const LABEL_CHARS: u16 = 7;

/// The pictures of the items, by type: `None` for one that has none; then those of the improved ones, for the items that
/// have another picture then. Drawn by who knows the items' looks (`crate::character`).
#[derive(Resource, Default, Debug)]
pub(crate) struct ItemIcons(
    pub HashMap<ItemTypeId, Option<Handle<Image>>>,
    pub HashMap<ItemTypeId, Handle<Image>>,
);

impl ItemIcons {
    /// The picture of an item of type `kind`, `improved` (ADR 0107) or not.
    pub(crate) fn of(&self, kind: ItemTypeId, improved: bool) -> Option<&Handle<Image>> {
        let own = self.1.get(&kind).filter(|_| improved);
        own.or_else(|| self.0.get(&kind)?.as_ref())
    }
}

/// What the packs write of the items, by type, for those that say something. Filled as [`ItemIcons`] are.
#[derive(Resource, Default, Debug)]
pub(crate) struct ItemWords(pub HashMap<ItemTypeId, WordsOf>);

/// The texture that each slot where things are worn shows while nothing is in it, by the slot's name, for those that
/// have one. Filled as [`ItemIcons`] are.
#[derive(Resource, Default, Debug)]
pub(crate) struct EmptySlots(pub BTreeMap<String, String>);

/// What a pack writes of an item.
#[derive(Clone, Default, Debug)]
pub(crate) struct WordsOf {
    /// The key of the text under its name.
    pub words: Option<String>,
    /// The colour of its name, as a code.
    pub name_color: Option<String>,
}

/// The items that what is on the screen shows and nobody holds: their pictures are drawn too.
#[derive(Resource, Default, Debug)]
pub(crate) struct WantedIcons(Vec<ItemTypeId>);

impl WantedIcons {
    pub(crate) fn iter(&self) -> impl Iterator<Item = ItemTypeId> {
        self.0.iter().copied()
    }

    /// One more, kept until the session ends: its picture is.
    pub(super) fn add(&mut self, item: ItemTypeId) {
        if !self.0.contains(&item) {
            self.0.push(item);
        }
    }
}

/// What a slot shows of its stack, a child of the slot.
#[derive(Component)]
pub(crate) struct SlotContent;

/// What one slot shows.
pub(crate) struct Shown<'a> {
    /// The item's or the block's name, written when it has no picture.
    pub name: &'a str,
    pub count: u16,
    pub icon: Option<&'a Handle<Image>>,
    /// What is left of a worn tool, from 0 to 1; `None` for what is not worn.
    pub left: Option<f32>,
    /// What its player may have to wait for before they use it again.
    pub cooldown: Option<&'a Cooldown>,
}

/// The veil over an item that waits for the cooldown of `group`, going down to the side `edge`.
#[derive(Component)]
pub(crate) struct Veil {
    group: String,
    edge: Direction,
}

/// Draws `shown` in a slot as `style` says, one look pixel `scale` of the window's.
pub(crate) fn draw_stack(
    slot: &mut ChildSpawnerCommands<'_>,
    shown: &Shown<'_>,
    style: &SlotLook,
    scale: f32,
    theme: &UiTheme,
) {
    let px = |pixels: u16| Val::Px(f32::from(pixels) * scale);
    if let Some(icon) = shown.icon {
        draw_picture(slot, icon.clone(), px(style.item_inset.unwrap_or(0)));
    }
    if let Some(cooldown) = shown.cooldown {
        let edge = style.cooldown_edge.unwrap_or(Direction::Down);
        // Under the count: that is read meanwhile.
        slot.spawn((
            SlotContent,
            Pickable::IGNORE,
            BackgroundColor(colour(style.cooldown_color.as_deref(), theme.backdrop)),
            along(edge, Val::Percent(100.0), Val::ZERO),
            Veil {
                group: cooldown.group.clone(),
                edge,
            },
        ));
    }
    let chars = usize::from(style.name_chars.unwrap_or(LABEL_CHARS));
    let words = label(shown.name, shown.count, shown.icon.is_some(), chars);
    if !words.is_empty() {
        let at = style.count_at;
        let size = f32::from(style.count_size.unwrap_or(LABEL_SIZE)) * scale;
        slot.spawn((
            SlotContent,
            Pickable::IGNORE,
            Text::new(words),
            TextFont {
                // A name in the place of a picture is cut to what the slot holds: it does not grow.
                font_size: if shown.icon.is_some() {
                    text_size(size)
                } else {
                    FontSize::Px(size)
                },
                ..default()
            },
            TextColor(colour(style.count_color.as_deref(), theme.text)),
            at.map_or_else(Node::default, |at| Node {
                position_type: PositionType::Absolute,
                left: Val::Px(f32::from(at.x) * scale),
                top: Val::Px(f32::from(at.y) * scale),
                ..default()
            }),
        ));
    }
    if let Some(left) = shown.left {
        let edge = style.wear_edge.unwrap_or(Direction::Down);
        let height = px(style.wear_height.unwrap_or(1));
        slot.spawn((
            SlotContent,
            Pickable::IGNORE,
            BackgroundColor(colour(style.wear_color.as_deref(), theme.text)),
            along(edge, Val::Percent(100.0 * left), height),
        ));
    }
}

/// Where the picture of a stack is: under the colour of the slot under the pointer (`hover::HOVER`), as it is drawn again
/// meanwhile, and under all the rest.
const PICTURE: ZIndex = ZIndex(-2);

/// Draws `picture` over a slot, `inset` from its sides.
fn draw_picture(slot: &mut ChildSpawnerCommands<'_>, picture: Handle<Image>, inset: Val) {
    slot.spawn((
        SlotContent,
        // A click on what is drawn is a click on the slot.
        Pickable::IGNORE,
        Node {
            position_type: PositionType::Absolute,
            left: inset,
            right: inset,
            top: inset,
            bottom: inset,
            ..default()
        },
        PICTURE,
        children![(
            Pickable::IGNORE,
            ImageNode::new(picture),
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
        )],
    ));
}

/// What is left, from 0 to 1, of a tool of `uses` uses worn by `wear`; `None` for what is not
/// worn or cannot be.
pub(crate) fn left(uses: Option<u16>, wear: u16) -> Option<f32> {
    let uses = uses.filter(|_| wear > 0)?;
    Some(f32::from(uses.saturating_sub(wear)) / f32::from(uses.max(1)))
}

/// Takes away what was drawn in a slot.
pub(super) fn wipe(
    children: Option<&Children>,
    drawn: &Query<'_, '_, (), With<SlotContent>>,
    commands: &mut Commands<'_, '_>,
) {
    for &child in children.into_iter().flatten() {
        if drawn.contains(child) {
            commands.entity(child).try_despawn();
        }
    }
}

/// Draws each slot's stack in it, when the inventory or its pictures change or the slots are
/// built: the item's picture (else its name), how many when more than one, and what is left of
/// a worn tool, each as the slot's look says ([`SlotStyle`]). What is in hand is not in its slot. An empty one where
/// something is worn shows what its pack says ([`EmptySlots`]).
pub(super) fn fill_slots(
    screens: Query<'_, '_, &ScreenRoot>,
    slots: Query<'_, '_, (Entity, Ref<'_, SlotNode>, &SlotStyle, Option<&Children>)>,
    drawn: Query<'_, '_, (), With<SlotContent>>,
    (mirror, picked): (Option<Res<'_, InventoryMirror>>, Res<'_, Picked>),
    items: Option<Res<'_, Items>>,
    (icons, empty, server): (
        Res<'_, ItemIcons>,
        Res<'_, EmptySlots>,
        Option<Res<'_, AssetServer>>,
    ),
    theme: Res<'_, UiTheme>,
    mut commands: Commands<'_, '_>,
) {
    let (Some(mirror), Ok(screen)) = (mirror, screens.single()) else {
        return;
    };
    let changed =
        mirror.is_changed() || picked.is_changed() || icons.is_changed() || empty.is_changed();
    if !changed && !slots.iter().any(|(_, slot, ..)| slot.is_added()) {
        return;
    }
    for (entity, slot, SlotStyle(style), children) in &slots {
        wipe(children, &drawn, &mut commands);
        let at = inventory_slot(screen, &slot, &mirror);
        let Some(stack) = at.and_then(|at| picked.leaves(&mirror, at)) else {
            // Its name has its pack.
            if let Some(texture) = worn_in(screen, &slot).and_then(|place| empty.0.get(place)) {
                let picture = image(server.as_deref(), &screen.source, "", texture);
                let inset = Val::Px(f32::from(style.item_inset.unwrap_or(0)) * screen.scale);
                (commands.entity(entity)).with_children(|slot| draw_picture(slot, picture, inset));
            }
            continue;
        };
        let item = items.as_ref().and_then(|items| items.get(stack.kind));
        let shown = Shown {
            name: item.map_or("?", |item| item.name.as_str()),
            count: stack.count.get(),
            icon: icons.of(stack.kind, mirror.is_improved(stack.mark)),
            left: left(item.and_then(ItemType::uses), stack.wear),
            cooldown: item.and_then(|item| item.cooldown.as_ref()),
        };
        commands.entity(entity).with_children(|slot| {
            draw_stack(slot, &shown, style, screen.scale, &theme);
        });
    }
}

/// Gives every veil the size of what is left to wait, before the frame is laid out.
pub(crate) fn size_veils(
    cooldowns: Option<Res<'_, Cooldowns>>,
    tick: Option<Res<'_, Tick>>,
    mut veils: Query<'_, '_, (&Veil, &mut Node)>,
) {
    let (Some(cooldowns), Some(tick)) = (cooldowns, tick) else {
        return;
    };
    for (Veil { group, edge }, mut node) in &mut veils {
        let thick = Val::Percent(100.0 * cooldowns.left(group, *tick));
        // Only what changes is laid out again.
        node.set_if_neq(along(*edge, Val::Percent(100.0), thick));
    }
}

/// A bar along the `edge` of a slot, `length` of it, `thick`: from the left along the top and the
/// bottom, from the bottom up the sides.
fn along(edge: Direction, length: Val, thick: Val) -> Node {
    let mut node = Node {
        position_type: PositionType::Absolute,
        width: length,
        height: thick,
        ..default()
    };
    match edge {
        Direction::Up => {
            node.left = Val::ZERO;
            node.top = Val::ZERO;
        }
        Direction::Down => {
            node.left = Val::ZERO;
            node.bottom = Val::ZERO;
        }
        Direction::Left | Direction::Right => {
            (node.width, node.height) = (thick, length);
            node.bottom = Val::ZERO;
            if edge == Direction::Left {
                node.left = Val::ZERO;
            } else {
                node.right = Val::ZERO;
            }
        }
    }
    node
}

/// The name of the slot where things are worn that `slot` shows, if it is one.
pub(super) fn worn_in<'a>(screen: &'a ScreenRoot, slot: &SlotNode) -> Option<&'a str> {
    let groups = &screen.screen.definition.slots;
    let group = groups.iter().find(|group| group.name == slot.group)?;
    let place = group.worn.get(usize::from(slot.index))?;
    Some(&place.slot)
}

/// The slot `slot` shows: after those of the groups of the same holder listed before its own.
/// `None` for a container's before the server told what it holds.
pub(super) fn inventory_slot(
    screen: &ScreenRoot,
    slot: &SlotNode,
    mirror: &InventoryMirror,
) -> Option<SlotRef> {
    let groups = &screen.screen.definition.slots;
    let group = groups.iter().find(|group| group.name == slot.group)?;
    let holder = group.from;
    if holder == SlotHolder::Worn {
        let number = group.worn.get(usize::from(slot.index))?.number;
        return Some(SlotRef {
            container: Container::Player,
            slot: FIRST_WORN_SLOT.checked_add(number)?,
        });
    }
    let first = groups
        .iter()
        .take_while(|group| group.name != slot.group)
        .filter(|group| group.from == holder)
        .fold(0_u16, |sum, group| sum.saturating_add(group.count));
    let (container, start) = match holder {
        SlotHolder::Player => (Container::Player, 0),
        SlotHolder::Grid => (Container::Player, FIRST_GRID_SLOT),
        SlotHolder::Block | SlotHolder::Held => {
            let session = mirror.session()?;
            (Container::Screen { session }, 0)
        }
        // Numbered one by one, above.
        SlotHolder::Worn => return None,
    };
    Some(SlotRef {
        container,
        slot: first.checked_add(slot.index)?.checked_add(start)?,
    })
}

/// What a slot writes of `count` of the item `name`: how many when more than one, after the
/// start of its name when no picture says which it is.
fn label(name: &str, count: u16, pictured: bool, chars: usize) -> String {
    let name = name.split_once(':').map_or(name, |(_, path)| path);
    let short: String = name.chars().take(chars).collect();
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
        assert_eq!(label("ns:wooden_thing", 1, true, 7), "");
        assert_eq!(label("ns:wooden_thing", 3, true, 7), "3");
        assert_eq!(label("ns:wooden_thing", 1, false, 7), "wooden_");
        assert_eq!(label("ns:wooden_thing", 3, false, 3), "woo\n3");
    }
}
