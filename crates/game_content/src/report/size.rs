//! The bytes each part of a type takes in the registry snapshot's preimage: a layout change there
//! changes these too.

use game_voxel::{
    BlockRegistry,
    registry::{BlockTypeDef, ShapeTables},
};

/// The preimage bytes of one type's definition (`content_hash::encode`, in its order).
pub(super) fn type_def_len(
    def: &BlockTypeDef,
    declared_sets: &[u16],
    corners: &[[[u16; 2]; 4]],
    connections: &[[[u16; 2]; game_voxel::shape::CONNECTION_VARIANTS]],
) -> usize {
    let properties: usize = def
        .properties
        .iter()
        .map(|p| {
            string_len(&p.name)
                + varint_len(p.values.len())
                + p.values.iter().map(|v| string_len(v)).sum::<usize>()
        })
        .sum();
    let default: usize = def
        .default
        .iter()
        .map(|v| varint_len(usize::from(*v)))
        .sum();
    // The connection group as an option (tag byte, then the string); what a state needs to stand is
    // in its shape set.
    let connects = 1 + def.connects.as_deref().map_or(0, string_len);
    // The blocks it stands on: a count, then each name.
    let support_on = varint_len(def.support_on.len())
        + def.support_on.iter().map(|n| string_len(n)).sum::<usize>();
    let sets: usize = declared_sets
        .iter()
        .map(|s| varint_len(usize::from(*s)))
        .sum();
    string_len(&def.name)
        + varint_len(def.properties.len())
        + properties
        + varint_len(def.default.len())
        + default
        + connects
        + support_on
        + varint_len(declared_sets.len())
        + sets
        // The corner variants, a count then eight shape indexes per state.
        + varint_len(corners.len())
        + corners
            .iter()
            .flatten()
            .flatten()
            .map(|index| varint_len(usize::from(*index)))
            .sum::<usize>()
        // The connected variants, a count then 32 shape indexes per state, then the
        // full-faces byte (ADR 0034 amendment of 2026-12-19).
        + varint_len(connections.len())
        + connections
            .iter()
            .flatten()
            .flatten()
            .map(|index| varint_len(usize::from(*index)))
            .sum::<usize>()
        + 1
        // The swung property (ADR 0041): an option of one byte.
        + if def.swing.is_some() { 2 } else { 1 }
        // The groups its sides join (ADR 0041).
        + varint_len(def.joins.len())
        + def.joins.iter().map(|group| string_len(group)).sum::<usize>()
        // Each state's light (ADR 0042): three bytes a state, or none.
        + varint_len(def.light.len())
        + 3 * def.light.len()
        // Its sky cap (ADR 0042 amendment of 2026-12-20): an option of one byte.
        + if def.sky_cap.is_some() { 2 } else { 1 }
        // Its branching: an option of `solid_from` and a radius per state.
        + def
            .branching
            .as_ref()
            .map_or(1, |branching| 2 + varint_len(branching.radii.len()) + branching.radii.len())
        // Its fluid motion (ADR 0047): an option of seven `u16` varints.
        + def.fluid.as_ref().map_or(1, |motion| {
            1 + crate::content_hash::fluid_values(motion)
                .iter()
                .map(|value| varint_len(usize::from(*value)))
                .sum::<usize>()
        })
        // Whether it holds fluid (ADR 0047): one byte.
        + 1
        // Each state's movement surface (ADR 0051): four `u16` varints and three bytes a state,
        // or none.
        + varint_len(def.surface.len())
        + def
            .surface
            .iter()
            .map(|surface| {
                varint_len(usize::from(surface.slip))
                    + varint_len(usize::from(surface.speed))
                    + varint_len(usize::from(surface.jump))
                    + varint_len(usize::from(surface.bounce_max))
                    + 3
            })
            .sum::<usize>()
        // How each state is climbed (ADR 0051): an option of four `u16` varints and two bytes a
        // state, or none.
        + varint_len(def.climb.len())
        + def
            .climb
            .iter()
            .map(|climb| {
                climb.map_or(1, |c| {
                    3 + [c.up, c.down, c.sideways, c.sneak_down]
                        .iter()
                        .map(|speed| varint_len(usize::from(*speed)))
                        .sum::<usize>()
                })
            })
            .sum::<usize>()
        // What each state does to a body's motion (ADR 0051), or none.
        + varint_len(def.motion.len())
        + {
            let mut bytes = Vec::new();
            for motion in &def.motion {
                crate::content_hash::write_motion(motion, &mut bytes);
            }
            // What a press does (ADR 0041).
            crate::content_hash::write_interact(def.interact.as_ref(), &mut bytes);
            // What it leaves in its place (ADR 0033).
            crate::content_hash::write_remains(def.remains.as_ref(), &mut bytes);
            // Where the cells of its blocks lie (ADR 0056).
            crate::content_hash::write_multi_cell(def.multi_cell.as_ref(), &mut bytes);
            // What mining it takes (ADR 0021).
            crate::content_hash::write_mining(def.mining.as_ref(), &mut bytes);
            // What it shows of signals (ADR 0075).
            crate::content_hash::write_signal(def.signal.as_ref(), &mut bytes);
            bytes.len()
        }
        // What each state takes from block light (ADR 0042): three bytes a state, or none.
        + varint_len(def.dampens.len())
        + 3 * def.dampens.len()
}

/// The preimage bytes of the shape tables (`content_hash::encode_shape_tables`).
/// The bytes of the block tag table (`content_hash::encode`'s last part, ADR 0040).
pub(super) fn tag_table_len(registry: &BlockRegistry) -> usize {
    let tags = registry.tag_defs();
    varint_len(tags.len())
        + tags
            .iter()
            .map(|tag| {
                string_len(&tag.name)
                    + varint_len(tag.members.len())
                    + tag
                        .members
                        .iter()
                        .map(|member| {
                            varint_len(usize::from(registry.type_of(member).map_or(0, |b| b.0)))
                        })
                        .sum::<usize>()
            })
            .sum::<usize>()
}

pub(super) fn shape_table_len(tables: &ShapeTables) -> usize {
    let shapes: usize = tables
        .shapes()
        .iter()
        // Its boxes, then its ramp's byte.
        .map(|shape| varint_len(shape.boxes().len()) + 6 * shape.boxes().len() + 1)
        .sum();
    let footprints: usize = tables
        .footprints()
        .iter()
        .map(|footprint| {
            footprint
                .0
                .iter()
                .map(|r| varint_len(usize::from(*r)))
                .sum::<usize>()
        })
        .sum();
    let sets: usize = tables
        .sets()
        .iter()
        .map(|set| {
            varint_len(usize::from(set.collision))
                + varint_len(usize::from(set.selection))
                + set
                    .support
                    .iter()
                    .map(|s| varint_len(usize::from(*s)))
                    .sum::<usize>()
                // The occlusion byte, the needed face byte, the needed area.
                + 2
                + varint_len(usize::from(set.needs_area))
        })
        .sum();
    varint_len(tables.shapes().len())
        + shapes
        + varint_len(tables.footprints().len())
        + footprints
        + varint_len(tables.sets().len())
        + sets
}

/// A postcard string's length: its varint length, then its bytes.
pub(super) fn string_len(text: &str) -> usize {
    varint_len(text.len()) + text.len()
}

/// The length of `value` as an unsigned LEB128 varint (postcard's).
pub(super) fn varint_len(value: usize) -> usize {
    let mut len = 1;
    let mut rest = value >> 7;
    while rest != 0 {
        len += 1;
        rest >>= 7;
    }
    len
}
