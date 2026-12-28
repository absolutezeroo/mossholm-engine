//! The picture of each item of the inventory and of the block bar, for their slots: what its pack
//! draws it from (`assets/items/`), else the block it places, as it is in the world
//! ([`shape::block_icon`]). An item drawn from a model has none: its slot says its name.

use bevy::prelude::*;
use game_content::item_looks::ItemDrawn;
use game_content::screens::BLOCK_BAR_PLACES;
use game_sim::{Blocks, Items};
use game_voxel::ItemTypeId;

use super::{ItemLooks, shape};
use crate::net::inventory::InventoryMirror;
use crate::player::control::{Hotbar, SelectedBlock};
use crate::screens::{EmptySlots, ItemIcons, ItemWords, WantedIcons, WordsOf};
use crate::shading::{ShadingLook, ShadingSettings};
use crate::terrain::chunks::Appearances;
use crate::terrain::textures::BlockPixels;

/// How many are drawn in a frame: where blocks are free the bar holds every one of them.
const IN_A_FRAME: usize = 2;

/// Draws the pictures the inventory and the block bar now need, those seen
/// first, a few in a frame; all again when what they are drawn from changed.
pub(super) fn draw_icons(
    looks: Res<'_, ItemLooks>,
    (items, blocks, appearances, pixels, shading): (
        Option<Res<'_, Items>>,
        Option<Res<'_, Blocks>>,
        Option<Res<'_, Appearances>>,
        Option<Res<'_, BlockPixels>>,
        Res<'_, ShadingSettings>,
    ),
    mirror: Option<Res<'_, InventoryMirror>>,
    // Where blocks are free, the bar holds what the inventory does not.
    (hotbar, selected): (Option<Res<'_, Hotbar>>, Option<Res<'_, SelectedBlock>>),
    wanted: Res<'_, WantedIcons>,
    mut icons: ResMut<'_, ItemIcons>,
    mut images: ResMut<'_, Assets<Image>>,
) {
    let changed = looks.is_changed()
        || shading.is_changed()
        || items.as_ref().is_some_and(|items| items.is_changed())
        || blocks.as_ref().is_some_and(|blocks| blocks.is_changed())
        || appearances.as_ref().is_some_and(|looks| looks.is_changed())
        || pixels.as_ref().is_some_and(|pixels| pixels.is_changed());
    if changed && !icons.0.is_empty() {
        icons.0.clear();
    }
    let Some(items) = items else {
        return;
    };
    let shading = ShadingLook::new(&shading);
    let draw = |kind: ItemTypeId| -> Option<Image> {
        let item = items.0.get(kind)?;
        let look = looks.0.looks.get(&item.name);
        match look.map(|look| &look.drawn) {
            Some(ItemDrawn::Picture(path)) => {
                let picture = looks.0.pictures.get(path)?;
                let side = picture.side;
                Some(shape::image(side, side, picture.rgba.clone()))
            }
            Some(ItemDrawn::Model(_)) => None,
            Some(ItemDrawn::Block) | None => {
                let blocks = &blocks.as_ref()?.0;
                let block = blocks.default_state(blocks.type_of(item.places.as_ref()?)?)?;
                let appearances = &appearances.as_ref()?.0;
                let place = look.map(|look| look.icon).unwrap_or_default();
                let pixels = pixels.as_ref()?;
                shape::block_icon(blocks, appearances, pixels, block, place, &shading)
            }
        }
    };
    let carried = mirror.iter().flat_map(|mirror| mirror.kinds());
    // From the first place that may be seen with the one picked.
    let slots = hotbar.as_ref().map_or(&[][..], |hotbar| &hotbar.slots[..]);
    let picked = selected.map_or(0, |selected| selected.0);
    let page = usize::from(BLOCK_BAR_PLACES);
    let (before, seen) = slots.split_at((picked / page * page).min(slots.len()));
    let barred = seen.iter().chain(before).filter_map(|slot| slot.item);
    let mut left = IN_A_FRAME;
    for kind in carried.chain(wanted.iter()).chain(barred) {
        if icons.0.contains_key(&kind) {
            continue;
        }
        if left == 0 {
            break;
        }
        left -= 1;
        let icon = draw(kind).map(|image| images.add(image));
        icons.0.insert(kind, icon);
    }
}

/// Says what the packs write of each item, when the items or their looks change.
pub(super) fn say_words(
    looks: Res<'_, ItemLooks>,
    items: Option<Res<'_, Items>>,
    mut words: ResMut<'_, ItemWords>,
) {
    let Some(items) = items else {
        return;
    };
    if !looks.is_changed() && !items.is_changed() {
        return;
    }
    words.0 = (items.iter())
        .filter_map(|(id, item)| {
            let look = looks.0.looks.get(&item.name)?;
            let said = look.words.is_some() || look.name_color.is_some();
            said.then(|| {
                let of = WordsOf {
                    words: look.words.clone(),
                    name_color: look.name_color.clone(),
                };
                (id, of)
            })
        })
        .collect();
}

/// Says what the slots where things are worn show while empty, when the packs' looks change.
pub(super) fn show_empty_slots(looks: Res<'_, ItemLooks>, mut empty: ResMut<'_, EmptySlots>) {
    if !looks.is_changed() {
        return;
    }
    empty.0 = (looks.0.slots.slots.iter())
        .map(|(slot, look)| (slot.clone(), look.picture.clone()))
        .collect();
}
