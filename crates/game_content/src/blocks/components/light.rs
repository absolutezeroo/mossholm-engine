//! `light`, `dampens` and `sky_cap` (ADR 0042), for each state of a block.

use super::{Component, of_state};
use crate::blocks::BlockEntry;

/// Its `sky_cap` level (ADR 0042 amendment of 2026-12-20), the last one written; a level
/// outside 1 to 14 is reported by [`check`](super::check()) and caps nothing here.
pub(in crate::blocks) fn type_sky_cap(block: &BlockEntry) -> Option<u8> {
    block
        .components
        .iter()
        .rev()
        .find_map(|placed| match placed.component {
            Component::SkyCap { level } => Some(level),
            _ => None,
        })
        .filter(|level| (1..game_voxel::light::MAX_LIGHT_LEVEL).contains(level))
}

/// Each state's light of `block`'s type `def` (ADR 0042), in state index order: its `light`
/// component's emission, none without one. A level past 15 is reported by [`check`](super::check()) and
/// emits nothing here.
pub(in crate::blocks) fn type_light(
    block: &BlockEntry,
    def: &game_voxel::registry::BlockTypeDef,
) -> Vec<game_voxel::light::Emission> {
    (0..def.state_keys().len())
        .map(|index| {
            of_state(block, def, index)
                .into_iter()
                .find_map(|component| match component {
                    Component::Light { level, color } => {
                        game_voxel::light::Emission::of_level(*level, color.unwrap_or([u8::MAX; 3]))
                    }
                    _ => None,
                })
                .unwrap_or(game_voxel::light::Emission::NONE)
        })
        .collect()
}

/// What each state of `block`'s type `def` takes from block light (ADR 0042 amendment of
/// 2026-12-23), in state index order: its `dampens`, nothing without one. A level past 15 is
/// reported by [`check`](super::check()) and takes nothing here.
pub(in crate::blocks) fn type_dampens(
    block: &BlockEntry,
    def: &game_voxel::registry::BlockTypeDef,
) -> Vec<game_voxel::light::Dampening> {
    (0..def.state_keys().len())
        .map(|index| {
            of_state(block, def, index)
                .into_iter()
                .find_map(|component| match component {
                    Component::Dampens {
                        level,
                        red,
                        green,
                        blue,
                    } => {
                        let of = |channel: &Option<u8>| channel.or(*level).unwrap_or(0);
                        game_voxel::light::Dampening::new(of(red), of(green), of(blue))
                    }
                    _ => None,
                })
                .unwrap_or(game_voxel::light::Dampening::NONE)
        })
        .collect()
}
