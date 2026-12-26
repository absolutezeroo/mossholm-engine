//! The flat picture of each item of the inventory and of the block bar, for their slots: what its pack
//! draws it from (`assets/items/`), else a side of the block it places. An item drawn from a
//! model has none: its slot says its name.

use bevy::prelude::*;
use game_content::item_looks::ItemDrawn;
use game_sim::{Blocks, Items};
use game_voxel::ItemTypeId;

use super::{ItemLooks, shape};
use crate::net::inventory::InventoryMirror;
use crate::player::control::Hotbar;
use crate::screens::ItemIcons;
use crate::terrain::chunks::Appearances;
use crate::terrain::textures::BlockPixels;

/// Draws the pictures the inventory and the block bar now need, all again when what they are drawn from changed.
pub(super) fn draw_icons(
    looks: Res<'_, ItemLooks>,
    (items, blocks, appearances, pixels): (
        Option<Res<'_, Items>>,
        Option<Res<'_, Blocks>>,
        Option<Res<'_, Appearances>>,
        Option<Res<'_, BlockPixels>>,
    ),
    mirror: Option<Res<'_, InventoryMirror>>,
    // Where blocks are free, the bar holds what the inventory does not.
    hotbar: Option<Res<'_, Hotbar>>,
    mut icons: ResMut<'_, ItemIcons>,
    mut images: ResMut<'_, Assets<Image>>,
) {
    let changed = looks.is_changed()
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
    let draw = |kind: ItemTypeId| -> Option<Image> {
        let item = items.0.get(kind)?;
        match looks.0.looks.get(&item.name).map(|look| &look.drawn) {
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
                shape::face_image(blocks, appearances, pixels.as_ref()?, block)
            }
        }
    };
    let carried = mirror
        .iter()
        .flat_map(|mirror| mirror.iter().map(|(_, stack)| stack.kind));
    let barred = hotbar
        .iter()
        .flat_map(|hotbar| hotbar.slots.iter().filter_map(|slot| slot.item));
    for kind in carried.chain(barred) {
        if !icons.0.contains_key(&kind) {
            let icon = draw(kind).map(|image| images.add(image));
            icons.0.insert(kind, icon);
        }
    }
}
