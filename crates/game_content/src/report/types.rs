//! One block type's part of the report: its states, its bytes in the preimage, and its shapes,
//! fluid and cells in words.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{
    BlockId, BlockPos, BlockRegistry, CHUNK_VOLUME,
    registry::{BlockType, BlockTypeDef},
    shape::{FaceSupport, Shape},
};

use super::size::type_def_len;
use super::{
    MESH_FACE_BYTES, PropertyAliasReport, PropertyReport, StateReport, TypeReport, TypeTally,
    ValueAliasReport,
};
use crate::describe::describe_state;

/// The report of one block type, from its definition and what its rows added up.
pub(super) fn type_report(
    registry: &BlockRegistry,
    block: BlockType,
    def: &BlockTypeDef,
    tally: TypeTally,
) -> TypeReport {
    let declared = registry.type_shape_sets(block);
    let properties = def
        .properties
        .iter()
        .enumerate()
        .map(|(slot, property)| PropertyReport {
            name: property.name.clone(),
            values: property.values.clone(),
            default: def
                .default
                .get(slot)
                .and_then(|value| property.values.get(usize::from(*value)))
                .cloned()
                .unwrap_or_default(),
        })
        .collect();
    let mut digest_input = Vec::new();
    let mut sets = BTreeSet::new();
    for &id in tally.states.values() {
        sets.extend(registry.shape_set_index(id));
        if let Some(shapes) = registry.state_shapes(id) {
            write_shape(&shapes.collision, &mut digest_input);
            write_shape(&shapes.selection, &mut digest_input);
            for support in shapes.support {
                write_support(support, &mut digest_input);
            }
            digest_input.push(shapes.occludes);
            if let Some(need) = shapes.needs {
                digest_input.push(need.face as u8 + 1);
                write_support(need.area, &mut digest_input);
            }
        }
    }
    // Its corner variants, after every state's shapes; its connected variants
    // and full-faces flag after them (ADR 0034 amendment of 2026-12-19).
    for state in &def.corners {
        for corner in state {
            write_shape(&corner.collision, &mut digest_input);
            write_shape(&corner.selection, &mut digest_input);
        }
    }
    for state in &def.connections {
        for variant in state {
            write_shape(&variant.collision, &mut digest_input);
            write_shape(&variant.selection, &mut digest_input);
        }
    }
    if !def.connections.is_empty() {
        digest_input
            .push(u8::from(def.connects_full_faces) | u8::from(def.connects_vertically) << 1);
    }
    // What its states need to stand, each distinct need once.
    let needs: BTreeSet<String> = tally
        .states
        .values()
        .filter_map(|&id| registry.required_support(id))
        .map(|need| {
            let area = match need.area {
                FaceSupport::None => "nothing",
                FaceSupport::Full => "full",
                FaceSupport::Footprint(_) => "footprint",
            };
            format!("{} {area}", crate::describe::FACE_NAMES[need.face as usize])
        })
        .collect();
    let digest = super::table_digest(&digest_input);
    let mut aliases = def.aliases.clone();
    aliases.sort();
    let mut property_aliases: Vec<PropertyAliasReport> = (def.property_aliases.iter())
        .map(|alias| PropertyAliasReport {
            from: alias.from.clone(),
            to: alias.to.clone(),
        })
        .collect();
    property_aliases.sort();
    let mut value_aliases: Vec<ValueAliasReport> = def
        .value_aliases
        .iter()
        .map(|alias| ValueAliasReport {
            property: alias.property.clone(),
            from: alias.from.clone(),
            to: alias.to.clone(),
        })
        .collect();
    value_aliases.sort();
    let box_faces = tally
        .states
        .values()
        .filter_map(|&id| game_voxel::mesher::most_box_faces(registry, id))
        .max();
    let state_details = tally
        .states
        .iter()
        .filter_map(|(&index, &id)| Some((index, describe_state(registry, id)?)))
        .map(|(index, state)| (state_digests(registry, def, index, state.id), state))
        .map(|([collision, shapes], state)| StateReport {
            id: state.id.0,
            collision,
            shapes,
            flags: state.flag_names().into_iter().map(str::to_owned).collect(),
            support: state
                .support_names()
                .into_iter()
                .map(str::to_owned)
                .collect(),
            emits: state.emission.channels(),
            dampens: state.dampens.channels(),
            surface: crate::describe::surface_values(state.surface),
            climb: state.climb.map(crate::describe::climb_values),
            motion: crate::describe::motion_words(&state.motion),
            key: state.key,
        })
        .collect();
    TypeReport {
        name: def.name.clone(),
        defined_in: None,
        states: def
            .properties
            .iter()
            .fold(1_usize, |states, p| states.saturating_mul(p.values.len())),
        properties,
        ids: tally.ids,
        longest_key: tally.longest_key,
        preimage_bytes: tally.row_bytes
            + type_def_len(
                def,
                declared,
                registry.type_corner_shapes(block),
                registry.type_connection_shapes(block),
            ),
        declared_shapes: !declared.is_empty(),
        shape_sets: sets.len(),
        box_faces,
        shapes_digest: digest,
        support: if needs.is_empty() {
            "none".to_owned()
        } else {
            needs.into_iter().collect::<Vec<_>>().join(", ")
        },
        support_on: def.support_on.clone(),
        connects: def.connects.clone(),
        sky_cap: def.sky_cap,
        branching: def.branching.as_ref().map(|branching| branching.solid_from),
        fluid: def.fluid.as_ref().map(crate::content_hash::fluid_values),
        holds_fluid: def.holds_fluid,
        leaves: def.remains.as_ref().map(describe_remains),
        mining: def.mining.as_ref().map(describe_mining),
        cells: registry
            .default_state(block)
            .into_iter()
            .flat_map(|first| registry.other_parts(first, BlockPos::new(0, 0, 0)))
            .map(|(at, _)| [at.x, at.y, at.z])
            .collect(),
        placed_by: def
            .multi_cell
            .as_ref()
            .map(describe_placing)
            .unwrap_or_default(),
        components: BTreeMap::new(),
        reservoir: None,
        slots: None,
        aliases,
        property_aliases,
        value_aliases,
        state_details,
    }
}

/// The digests of the state `index` of `def`, whose id is `id`: of what bodies meet, then of its other shapes.
fn state_digests(
    registry: &BlockRegistry,
    def: &BlockTypeDef,
    index: u16,
    id: BlockId,
) -> [String; 2] {
    let (mut collision, mut others) = (Vec::new(), Vec::new());
    if let Some(shapes) = registry.state_shapes(id) {
        write_shape(&shapes.collision, &mut collision);
        write_shape(&shapes.selection, &mut others);
        for support in shapes.support {
            write_support(support, &mut others);
        }
        others.push(shapes.occludes);
        if let Some(need) = shapes.needs {
            others.push(need.face as u8 + 1);
            write_support(need.area, &mut others);
        }
    }
    let index = usize::from(index);
    for corner in def.corners.get(index).into_iter().flatten() {
        write_shape(&corner.collision, &mut collision);
        write_shape(&corner.selection, &mut others);
    }
    for variant in def.connections.get(index).into_iter().flatten() {
        write_shape(&variant.collision, &mut collision);
        write_shape(&variant.selection, &mut others);
    }
    if !def.connections.is_empty() {
        others.push(u8::from(def.connects_full_faces) | u8::from(def.connects_vertically) << 1);
    }
    [collision, others].map(|encoded| super::table_digest(&encoded))
}

/// What `faces` a cell cost a chunk full of them, in words.
pub(super) fn describe_mesh(faces: usize) -> String {
    let bytes = CHUNK_VOLUME * faces * MESH_FACE_BYTES;
    format!(
        "{faces} faces a cell at most, {} MB for a chunk full of it",
        bytes.div_ceil(1_000_000)
    )
}

/// Keeps in `best` the longer of the two names, the first in byte order on a tie.
pub(super) fn keep_longest(best: &mut String, name: &str) {
    if name.len() > best.len() || (name.len() == best.len() && name < best.as_str()) {
        name.clone_into(best);
    }
}

/// A shape for the digest: its box count (a ramp's: its byte, over any count), then each box's
/// corners.
fn write_shape(shape: &Shape, out: &mut Vec<u8>) {
    // At most `MAX_BOXES_PER_SHAPE` (8) boxes: one byte, the same on every platform.
    let count = u8::try_from(shape.boxes().len()).unwrap_or(u8::MAX);
    out.push(match shape.ramp_code() {
        0 => count,
        // At most 64.
        ramp => 0x80 | ramp,
    });
    for one in shape.boxes() {
        out.extend_from_slice(&one.min);
        out.extend_from_slice(&one.max);
    }
}

/// A face's offered support for the digest: a tag, then a footprint's rows.
fn write_support(support: FaceSupport, out: &mut Vec<u8>) {
    match support {
        FaceSupport::None => out.push(0),
        FaceSupport::Full => out.push(1),
        FaceSupport::Footprint(footprint) => {
            out.push(2);
            for row in footprint.0 {
                out.extend_from_slice(&row.to_le_bytes());
            }
        }
    }
}

/// What a type leaves in its place as the report prints it (ADR 0033): by what takes it.
fn describe_remains(remains: &game_voxel::registry::Remains) -> String {
    let mut text = ["broken", "washed away", "unsupported"]
        .into_iter()
        .zip(&remains.left)
        .filter_map(|(loss, left)| Some(format!("{loss} {}", left.as_ref()?)))
        .collect::<Vec<_>>()
        .join(", ");
    if !remains.keeps {
        text.push_str(" (its default state)");
    }
    text
}

/// What mining a type takes as the report prints it (ADR 0021).
fn describe_mining(mining: &game_voxel::mining::Mining) -> String {
    let ticks = mining.ticks;
    let Some(tool) = &mining.tool else {
        return format!("{ticks} ticks");
    };
    let required = if mining.requires_tool {
        " required"
    } else {
        ""
    };
    format!(
        "{ticks} ticks with {tool} (tier {}{required}), {} % without",
        mining.tier, mining.wrong_tool
    )
}

/// Cells as the report prints them (ADR 0056).
pub(crate) fn describe_cells(cells: &[[i32; 3]]) -> String {
    if cells.is_empty() {
        return "none".to_owned();
    }
    let cells: Vec<String> = cells
        .iter()
        .map(|[x, y, z]| format!("({x}, {y}, {z})"))
        .collect();
    cells.join(", ")
}

/// How a block of several cells is placed (ADR 0056): the parts that may take the cell aimed at,
/// in the order they are tried, and what the others take the place of.
fn describe_placing(multi_cell: &game_voxel::registry::MultiCell) -> String {
    let anchors: Vec<String> = multi_cell.anchors.iter().map(u8::to_string).collect();
    let over = if multi_cell.replaces {
        "air and replaceable blocks"
    } else {
        "air alone"
    };
    format!("part {}, the others over {over}", anchors.join(" then "))
}

/// A fluid motion as the report prints it (ADR 0047).
pub(crate) fn describe_fluid(fluid: &[u16; 7]) -> String {
    let [
        half_life,
        sprint_half_life,
        swim,
        sprint,
        rise,
        sink,
        current,
    ] = *fluid;
    let speed = |thousandths: u16| format!("{}.{:03}", thousandths / 1000, thousandths % 1000);
    format!(
        "half-life {half_life} ms (sprinting {sprint_half_life} ms), blocks per second: swim {}, \
         sprint {}, rise {}, sink {}, current {}",
        speed(swim),
        speed(sprint),
        speed(rise),
        speed(sink),
        speed(current)
    )
}
