//! Decodes a snapshot's payload, the bytes of a possibly hostile server, into the block and item
//! registries: every length is checked before its list is allocated.

use game_voxel::{
    BlockFlags, BlockRegistry,
    fluid::FluidMotion,
    light::{Dampening, Emission},
    motion::{Carry, Drag, Field, Lift, Motion},
    registry::{
        BlockDef, BlockTagDef, BlockType, BlockTypeDef, Branching, MAX_BLOCK_NAME_LEN, MAX_JOINS,
        MAX_PROPERTIES, MAX_STATES_PER_BLOCK, PropertyDef, RegistryError, RowState, SignalShape,
    },
    shape::CONNECTION_VARIANTS,
    surface::{Climb, Surface},
};
use serde::de::DeserializeOwned;
use std::collections::BTreeMap;

use super::shapes::read_shape_tables;
use super::{ClimbTuple, Definitions, MAX_BLOCKS, MotionTuple, SnapshotError};
use crate::content_hash::{CONTENT_HASH_VERSION, encode_preimage};
use game_voxel::mining::Tool;

use crate::blocks::MAX_WORKED_RULES;
use crate::bodies::{Body, MAX_BODIES, PackBodies};
use crate::gauges::{GaugeBounds, GaugeTable, MAX_GAUGES};
use crate::items::{
    Consumed, Cooldown, Durability, ItemRegistry, ItemType, MAX_BLOWS, MAX_CONSUMED_ENTRIES,
    MAX_ITEM_TYPES, StrikeBlow, Strikes,
};
use crate::modes::{MAX_MODES, ModeRules, ModeTable};
use crate::recipes::{
    Ingredient, MAX_GIVEN, MAX_INGREDIENTS, MAX_POURED_FLUIDS, MAX_RECIPE_KINDS, MAX_RECIPES,
    MAX_WASHED_BLOCKS, MAX_WORKED_BLOCKS, MAX_WORKED_SET, Makes, PouredFluid, PoursTable, Recipe,
    RecipeKind, RecipeShape, RecipeTable, RecipeTableError, Vessel, Work, WorkedTable,
};
use crate::screens::{
    Accepts, ConfirmDef, InputDef, InputKind, ListDef, MAX_GRID_KINDS, MAX_INPUT_OPTIONS,
    MAX_INPUT_REASONS, MAX_LIST_COLUMNS, MAX_SCREEN_INPUTS, MAX_SCREEN_LISTS, MAX_SCREEN_NAMES,
    MAX_SCREENS, MAX_WORN_SLOTS, ScreenDef, ScreenDefs, SlotGroup, SlotHolder, ValueDef, ValueKind,
    WornPlace, check_definition,
};
use crate::skies::{
    BiomeSky, MAX_SKIES, MAX_SKY_BIOMES, MAX_SKY_PARTS, MAX_WEATHERS, NamedPart, PackSkies,
    Precipitation, SkyRules, WeatherRules,
};

fn motion_from((drag, carry, lift, field): MotionTuple) -> Motion {
    Motion {
        drag: drag.map(|(speed, fall, rise, jump, sprint, sneaking)| Drag {
            speed,
            fall,
            rise,
            jump,
            sprint,
            sneaking,
        }),
        carry: carry.map(|(toward, speed, walking, sneaking)| Carry {
            toward,
            speed,
            walking,
            sneaking,
        }),
        lift: lift.map(
            |(toward, speed, time_ms, reach, fades, floats, sneaking)| Lift {
                toward,
                speed,
                time_ms,
                reach,
                fades,
                floats,
                sneaking,
            },
        ),
        field: field.map(|(repels, reach, strength, fades, max_speed)| Field {
            repels,
            reach,
            strength,
            fades,
            max_speed,
        }),
    }
}

/// The registries a preimage describes: the version byte, a bounded decode with nothing left,
/// the registries' rules, then the canonical re-encoding.
pub(super) fn decode_preimage(preimage: &[u8]) -> Result<Definitions, SnapshotError> {
    let (&version, body) = preimage.split_first().ok_or(SnapshotError::Empty)?;
    if version != CONTENT_HASH_VERSION {
        return Err(SnapshotError::UnsupportedContentVersion(version));
    }
    let mut reader = Reader(body);
    let count = reader.len("blocks", MAX_BLOCKS)?;
    let mut defs = Vec::with_capacity(count);
    for _ in 0..count {
        defs.push(BlockDef {
            name: reader.take()?,
            flags: BlockFlags(reader.take()?),
            color: reader.take()?,
        });
    }
    // A type has a state at least, a state an id: at most one type per id. The values of a
    // type never outnumber its states (two values or more per property), its states are ids
    // of their own: the values of all types together are at most the ids.
    let type_count = reader.len("block types", count)?;
    let mut types = Vec::with_capacity(type_count);
    let mut type_sets: Vec<Vec<u16>> = Vec::with_capacity(type_count);
    let mut type_corners: Vec<Vec<[[u16; 2]; 4]>> = Vec::with_capacity(type_count);
    let mut corners_left = count;
    let mut type_connections: Vec<Vec<[[u16; 2]; CONNECTION_VARIANTS]>> =
        Vec::with_capacity(type_count);
    let mut connections_left = count;
    // The shapes the tables may hold (review of the connected blocks: a fixed multiple of the
    // ids would refuse a pack of many connected geometries): every set's two, every variant's
    // two, plus the empty and full ones, counted from what the types declared.
    let mut shape_refs: usize = 2;
    let mut values_left = count;
    // Declared shape sets are one per state, a state an id: all of them together are at most
    // the ids (review of B3-1a: a bound per type alone let 64 sets per type through, about
    // 1.3 GB from a 4 MiB preimage).
    let mut sets_left = count;
    let mut on_left = count;
    for _ in 0..type_count {
        let name = reader.text()?;
        let property_count = reader.len("properties of a block type", MAX_PROPERTIES)?;
        let mut states: usize = 1;
        let mut properties = Vec::with_capacity(property_count);
        for _ in 0..property_count {
            let name = reader.text()?;
            let value_count = reader.len("values of a property", MAX_STATES_PER_BLOCK)?;
            // The bound below holds only with two values or more (the registry's rule).
            if value_count < 2 {
                return Err(SnapshotError::TooFewValues(value_count));
            }
            values_left = values_left
                .checked_sub(value_count)
                .ok_or(SnapshotError::TooMany {
                    what: "property values",
                    max: count,
                })?;
            states = states
                .checked_mul(value_count)
                .filter(|states| *states <= MAX_STATES_PER_BLOCK)
                .ok_or(SnapshotError::TooMany {
                    what: "states of a block type",
                    max: MAX_STATES_PER_BLOCK,
                })?;
            let mut values = Vec::with_capacity(value_count);
            for _ in 0..value_count {
                values.push(reader.text()?);
            }
            properties.push(PropertyDef { name, values });
        }
        let default_count = reader.len("default values of a block type", MAX_PROPERTIES)?;
        let mut default = Vec::with_capacity(default_count);
        for _ in 0..default_count {
            default.push(reader.take()?);
        }
        let connects = match reader.take::<u8>()? {
            0 => None,
            1 => Some(reader.text()?),
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        // The types it may stand on, at most one per type and, all types
        // together, one per id (each names a type: at most the types, which are at most the
        // ids); the registry checks the names.
        let on_count = reader.len("blocks a type stands on", type_count)?;
        on_left = on_left
            .checked_sub(on_count)
            .ok_or(SnapshotError::TooMany {
                what: "blocks types stand on",
                max: count,
            })?;
        let mut support_on = Vec::with_capacity(on_count);
        for _ in 0..on_count {
            support_on.push(reader.text()?);
        }
        let set_count = reader.len("shape sets of a block type", states)?;
        if set_count != 0 && set_count != states {
            return Err(SnapshotError::ShapeSetCount {
                sets: set_count,
                states,
            });
        }
        sets_left = sets_left
            .checked_sub(set_count)
            .ok_or(SnapshotError::TooMany {
                what: "shape sets of block types",
                max: count,
            })?;
        let mut sets = Vec::with_capacity(set_count);
        for _ in 0..set_count {
            sets.push(reader.take::<u16>()?);
        }
        type_sets.push(sets);
        // Its corner variants, none or one per state, all types together at most
        // one per id.
        let corner_count = reader.len("corner variants of a block type", states)?;
        if corner_count != 0 && corner_count != states {
            return Err(SnapshotError::CornerCount {
                corners: corner_count,
                states,
            });
        }
        corners_left = corners_left
            .checked_sub(corner_count)
            .ok_or(SnapshotError::TooMany {
                what: "corner variants of block types",
                max: count,
            })?;
        let mut corners = Vec::with_capacity(corner_count);
        for _ in 0..corner_count {
            corners.push(reader.take::<[[u16; 2]; 4]>()?);
        }
        type_corners.push(corners);
        // ADR 0034 amendment of 2026-12-19: its connected variants, none or one set per
        // state, all types together at most one per id, then its full-faces flag.
        let connection_count = reader.len("connected variants of a block type", states)?;
        if connection_count != 0 && connection_count != states {
            return Err(SnapshotError::ConnectionCount {
                connections: connection_count,
                states,
            });
        }
        // A connected type has a group and no corners (`TypeError::BadConnections`), refused
        // here before its variants are allocated (review of C1-C4).
        if connection_count != 0 && (connects.is_none() || corner_count != 0) {
            return Err(
                RegistryError::Type(game_voxel::registry::TypeError::BadConnections(name)).into(),
            );
        }
        connections_left =
            connections_left
                .checked_sub(connection_count)
                .ok_or(SnapshotError::TooMany {
                    what: "connected variants of block types",
                    max: count,
                })?;
        let mut connections = Vec::with_capacity(connection_count);
        for _ in 0..connection_count {
            connections.push(reader.take::<[[u16; 2]; CONNECTION_VARIANTS]>()?);
        }
        type_connections.push(connections);
        // Bit 0 full faces, bit 1 vertical; nothing else.
        let flags = reader.take::<u8>()?;
        if flags > 0b11 {
            return Err(SnapshotError::BadOption(flags));
        }
        let (connects_full_faces, connects_vertically) = (flags & 1 != 0, flags & 2 != 0);
        // ADR 0041: the property an interact swings (the registry checks it).
        let swing = match reader.take::<u8>()? {
            0 => None,
            1 => Some(reader.take::<u8>()?),
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        // ADR 0041: the groups its sides join, at most `MAX_JOINS` (the registry checks them).
        let join_count = reader.len("groups a block type joins", MAX_JOINS)?;
        let mut joins = Vec::with_capacity(join_count);
        for _ in 0..join_count {
            joins.push(reader.text()?);
        }
        // ADR 0042: each state's light, none or one per state, each level at most 15.
        let light_count = reader.len("light of a block type's states", states)?;
        if light_count != 0 && light_count != states {
            return Err(SnapshotError::LightCount {
                lights: light_count,
                states,
            });
        }
        let mut light = Vec::with_capacity(light_count);
        for _ in 0..light_count {
            let [red, green, blue] = reader.take::<[u8; 3]>()?;
            light.push(
                Emission::new(red, green, blue)
                    .ok_or(SnapshotError::BadLight([red, green, blue]))?,
            );
        }
        // ADR 0042 amendment of 2026-12-20: its sky cap (the registry checks its level).
        let sky_cap = match reader.take::<u8>()? {
            0 => None,
            1 => Some(reader.take::<u8>()?),
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        // Its branching, one radius per state (the registry checks their
        // values, `solid_from` and the count).
        let branching = match reader.take::<u8>()? {
            0 => None,
            1 => {
                let solid_from = reader.take::<u8>()?;
                let radius_count = reader.len("radii of a branching type's states", states)?;
                let mut radii = Vec::with_capacity(radius_count);
                for _ in 0..radius_count {
                    radii.push(reader.take::<u8>()?);
                }
                Some(Branching { radii, solid_from })
            }
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        // ADR 0047: its fluid motion (the registry checks its ranges and properties).
        let fluid = match reader.take::<u8>()? {
            0 => None,
            1 => Some(FluidMotion {
                half_life_ms: reader.take::<u16>()?,
                sprint_half_life_ms: reader.take::<u16>()?,
                swim: reader.take::<u16>()?,
                sprint: reader.take::<u16>()?,
                rise: reader.take::<u16>()?,
                sink: reader.take::<u16>()?,
                current: reader.take::<u16>()?,
            }),
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        // ADR 0047's pair rule (the registry refuses it on a fluid).
        let holds_fluid = match reader.take::<u8>()? {
            0 => false,
            1 => true,
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        // ADR 0051: each state's movement surface, none or one per state (the registry
        // checks the count and the ranges).
        let surface_count = reader.len("surfaces of a block type's states", states)?;
        let mut surface = Vec::with_capacity(surface_count);
        for _ in 0..surface_count {
            surface.push(Surface {
                slip: reader.take::<u16>()?,
                speed: reader.take::<u16>()?,
                jump: reader.take::<u16>()?,
                bounce: reader.take::<u8>()?,
                sneak_bounce: reader.take::<u8>()?,
                bounce_max: reader.take::<u16>()?,
                sprint: reader.take::<bool>()?,
            });
        }
        // ADR 0051: how each state is climbed, none or one entry per state (the registry checks
        // the count and the ranges).
        let climb_count = reader.len("climbs of a block type's states", states)?;
        let mut climb = Vec::with_capacity(climb_count);
        for _ in 0..climb_count {
            let written: Option<ClimbTuple> = reader.take()?;
            climb.push(
                written.map(|(up, down, sideways, sneak_down, push, jump)| Climb {
                    up,
                    down,
                    sideways,
                    sneak_down,
                    push,
                    jump,
                }),
            );
        }
        // ADR 0051: what each state does to a body's motion, none or one entry per state (the
        // registry checks the count and the ranges).
        let motion_count = reader.len("motions of a block type's states", states)?;
        let mut motion = Vec::with_capacity(motion_count);
        for _ in 0..motion_count {
            motion.push(motion_from(reader.take()?));
        }
        // ADR 0041: what a press does (the registry checks its property, values and faces).
        let interact = match reader.take::<u8>()? {
            0 => None,
            1 => {
                let property = reader.take::<u8>()?;
                let next_count = reader.len(
                    "values a press goes from",
                    game_voxel::registry::MAX_STATES_PER_BLOCK,
                )?;
                let mut next = Vec::with_capacity(next_count);
                for _ in 0..next_count {
                    next.push(reader.take::<Option<u8>>()?);
                }
                let face_count = reader.len("pressed faces of a block type's states", states)?;
                let mut faces = Vec::with_capacity(face_count);
                for _ in 0..face_count {
                    faces.push(reader.take::<u8>()?);
                }
                let sneaking = reader.take::<u8>()?;
                Some(game_voxel::interact::Interact {
                    property,
                    next,
                    faces,
                    sneaking: game_voxel::interact::SneakPress::from_byte(sneaking)
                        .ok_or(SnapshotError::BadOption(sneaking))?,
                })
            }
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        // ADR 0042: what each state takes from block light, none or one entry per state (the
        // registry checks the count), each level at most 15.
        let dampens_count = reader.len("dampening of a block type's states", states)?;
        let mut dampens = Vec::with_capacity(dampens_count);
        for _ in 0..dampens_count {
            let [red, green, blue] = reader.take::<[u8; 3]>()?;
            dampens.push(
                Dampening::new(red, green, blue)
                    .ok_or(SnapshotError::BadLight([red, green, blue]))?,
            );
        }
        // ADR 0033: what it leaves in its place (the registry checks the names, once every type
        // is known).
        let remains = match reader.take::<u8>()? {
            0 => None,
            1 => {
                let mut left = [None, None, None];
                for name in &mut left {
                    *name = match reader.take::<u8>()? {
                        0 => None,
                        1 => Some(reader.text()?),
                        tag => return Err(SnapshotError::BadOption(tag)),
                    };
                }
                Some(game_voxel::registry::Remains {
                    left,
                    keeps: reader.take()?,
                })
            }
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        // ADR 0056: where the cells of its blocks lie, one per state (the registry checks the
        // count, and that they make one block).
        let multi_cell = match reader.take::<u8>()? {
            0 => None,
            1 => {
                let cell_count = reader.len("cells of a block type's states", states)?;
                let mut cells = Vec::with_capacity(cell_count);
                for _ in 0..cell_count {
                    cells.push(reader.take::<[i8; 3]>()?);
                }
                let anchor_count = reader.len(
                    "parts a block type is placed by",
                    game_voxel::registry::MAX_PARTS,
                )?;
                let mut anchors = Vec::with_capacity(anchor_count);
                for _ in 0..anchor_count {
                    anchors.push(reader.take::<u8>()?);
                }
                Some(game_voxel::registry::MultiCell {
                    cells,
                    anchors,
                    replaces: reader.take()?,
                })
            }
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        // ADR 0021: what mining it takes (the registry checks its bounds).
        let mining = match reader.take::<u8>()? {
            0 => None,
            1 => Some(game_voxel::mining::Mining {
                ticks: reader.take()?,
                tool: match reader.take::<u8>()? {
                    0 => None,
                    1 => Some(reader.text()?),
                    tag => return Err(SnapshotError::BadOption(tag)),
                },
                tier: reader.take()?,
                requires_tool: reader.take()?,
                wrong_tool: reader.take()?,
            }),
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        // ADR 0075: what it shows of signals (the registry checks the sides, one set per state).
        let signal = match reader.take::<u8>()? {
            0 => None,
            1 => {
                let count = reader.len("states of a signal", MAX_STATES_PER_BLOCK)?;
                let mut joins = Vec::with_capacity(count);
                for _ in 0..count {
                    joins.push(reader.take()?);
                }
                let [conducts, points, climbs] = reader.take()?;
                let count = reader.len("sides a signal lies on", MAX_STATES_PER_BLOCK)?;
                let mut lies = Vec::with_capacity(count);
                for _ in 0..count {
                    let side: u8 = reader.take()?;
                    let face = game_voxel::Face::ALL.get(usize::from(side)).copied();
                    lies.push(face.ok_or(SnapshotError::BadSide(side))?);
                }
                Some(SignalShape {
                    joins,
                    conducts,
                    points,
                    climbs,
                    lies,
                })
            }
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        shape_refs = shape_refs
            .saturating_add(set_count.saturating_mul(2))
            .saturating_add(corner_count.saturating_mul(8))
            .saturating_add(connection_count.saturating_mul(2 * CONNECTION_VARIANTS));
        types.push(BlockTypeDef {
            name,
            properties,
            default,
            connects,
            support_on,
            connects_full_faces,
            connects_vertically,
            swing,
            joins,
            light,
            sky_cap,
            branching,
            fluid,
            holds_fluid,
            surface,
            climb,
            motion,
            interact,
            dampens,
            remains,
            multi_cell,
            mining,
            signal,
            ..BlockTypeDef::default()
        });
    }
    let row_count = reader.len("rows", count)?;
    let mut rows = Vec::with_capacity(row_count);
    for _ in 0..row_count {
        let row: Option<(u16, u16)> = reader.take()?;
        rows.push(row.map(|(block, index)| RowState {
            block: BlockType(block),
            index,
        }));
    }
    // The flags' sets of ids without a type add two shapes each at most.
    let shape_refs = shape_refs.saturating_add(count.saturating_mul(2));
    let tables = read_shape_tables(&mut reader, count, shape_refs)?;
    for (((def, sets), corners), connections) in types
        .iter_mut()
        .zip(type_sets)
        .zip(type_corners)
        .zip(type_connections)
    {
        def.shapes = sets
            .into_iter()
            .map(|set| tables.state_shapes(set))
            .collect::<Result<_, _>>()?;
        def.corners = corners
            .into_iter()
            .map(|state| tables.corner_shapes(state))
            .collect::<Result<_, _>>()?;
        def.connections = connections
            .into_iter()
            .map(|state| tables.variant_shapes(state))
            .collect::<Result<_, _>>()?;
    }
    // ADR 0040: the block tags shared code reads, at most one per id, their members all
    // together at most one per id (the loader keeps the same bound), each a type of the
    // snapshot; the registry checks names and order.
    let tag_count = reader.len("block tags", count)?;
    let mut members_left = count;
    let mut tags = Vec::with_capacity(tag_count);
    for _ in 0..tag_count {
        let name = reader.text()?;
        let member_count = reader.len("members of a block tag", types.len())?;
        members_left = members_left
            .checked_sub(member_count)
            .ok_or(SnapshotError::TooMany {
                what: "block tag members",
                max: count,
            })?;
        let mut members = Vec::with_capacity(member_count);
        for _ in 0..member_count {
            let number: u16 = reader.take()?;
            let member = types
                .get(usize::from(number))
                .ok_or(SnapshotError::BadTagMember(number))?;
            members.push(member.name.clone());
        }
        tags.push(BlockTagDef { name, members });
    }
    let item_count = reader.len("item types", MAX_ITEM_TYPES)?;
    // Not reserved ahead: each entry takes bytes of the preimage, so the list only grows with
    // what was really sent.
    let mut items = Vec::new();
    for _ in 0..item_count {
        items.push(ItemType {
            name: reader.text()?,
            max_stack: reader.take()?,
            durability: reader.take::<Option<u16>>()?.map(Durability::of),
            places: match reader.take::<u8>()? {
                0 => None,
                1 => Some(reader.text()?),
                tag => return Err(SnapshotError::BadOption(tag)),
            },
            tool: match reader.take::<u8>()? {
                0 => None,
                1 => Some(Tool {
                    class: reader.text()?,
                    tier: reader.take()?,
                    speed: reader.take()?,
                }),
                tag => return Err(SnapshotError::BadOption(tag)),
            },
            consumed: match reader.take::<u8>()? {
                0 => None,
                1 => Some(decode_consumed(&mut reader)?),
                tag => return Err(SnapshotError::BadOption(tag)),
            },
            cooldown: match reader.take::<u8>()? {
                0 => None,
                1 => Some(Cooldown {
                    lasts_ms: reader.take()?,
                    group: reader.text()?,
                }),
                tag => return Err(SnapshotError::BadOption(tag)),
            },
            holds: None,
            spares_blocks: match reader.take::<u8>()? {
                0 => false,
                1 => true,
                tag => return Err(SnapshotError::BadOption(tag)),
            },
            strikes: match reader.take::<u8>()? {
                0 => None,
                1 => Some(decode_strikes(&mut reader)?),
                tag => return Err(SnapshotError::BadOption(tag)),
            },
        });
    }
    let hand = match reader.take::<u8>()? {
        0 => None,
        1 => Some(decode_strikes(&mut reader)?),
        tag => return Err(SnapshotError::BadOption(tag)),
    };
    let body_count = reader.len("bodies", MAX_BODIES)?;
    // Not reserved ahead, as the items.
    let mut bodies = Vec::new();
    for _ in 0..body_count {
        bodies.push((reader.text()?, reader.take::<Body>()?));
    }
    let bodies = PackBodies::new(bodies, reader.take()?)?;
    let screens = decode_screens(&mut reader)?;
    let skies = decode_skies(&mut reader)?;
    let gauges = decode_gauges(&mut reader)?;
    let (kinds, recipes) = decode_recipes(&mut reader)?;
    let worked = decode_worked(&mut reader)?;
    let pours = decode_pours(&mut reader)?;
    let modes = decode_modes(&mut reader)?;
    if !reader.0.is_empty() {
        return Err(SnapshotError::TrailingBytes(reader.0.len()));
    }
    let registry = if types.is_empty() && rows.is_empty() && tags.is_empty() {
        BlockRegistry::new(defs)?
    } else {
        BlockRegistry::with_states_and_tags(defs, types, tags, rows)?
    };
    let items = ItemRegistry::new(items, &registry)?.with_hand(hand)?;
    let worked = WorkedTable::new(worked, &registry, &items).map_err(RecipeTableError::Worked)?;
    let pours = PoursTable::new(pours, &registry, &items).map_err(RecipeTableError::Pours)?;
    let recipes = RecipeTable::new(kinds, recipes, &items)?.with_worked(worked.with_pours(pours));
    let again = encode_preimage(
        &registry, &items, &bodies, &screens, &skies, &gauges, &recipes, &modes,
    );
    if again != preimage {
        return Err(SnapshotError::NonCanonical);
    }
    Ok((
        registry, items, bodies, screens, skies, gauges, recipes, modes,
    ))
}

/// How an item is consumed; [`ItemRegistry::new`] holds it to the loader's rules.
fn decode_consumed(reader: &mut Reader<'_>) -> Result<Consumed, SnapshotError> {
    let takes_ms = reader.take()?;
    let count = reader.len("gauges a consumed item asks for", MAX_CONSUMED_ENTRIES)?;
    let mut while_under = Vec::with_capacity(count);
    for _ in 0..count {
        while_under.push((reader.text()?, reader.take()?));
    }
    Ok(Consumed {
        takes_ms,
        while_under,
    })
}

/// How an item strikes, its count of blows checked before anything is allocated; the registry holds it to the
/// loader's rules.
fn decode_strikes(reader: &mut Reader<'_>) -> Result<Strikes, SnapshotError> {
    let (reach, chain_ms) = (reader.take()?, reader.take()?);
    let count = reader.len("blows of an item", MAX_BLOWS)?;
    let mut blows = Vec::with_capacity(count);
    for _ in 0..count {
        blows.push(StrikeBlow {
            arc: reader.take()?,
            every_ms: reader.take()?,
            lands_ms: reader.take()?,
        });
    }
    Ok(Strikes {
        reach,
        chain_ms,
        blows,
    })
}

/// The gauges, their count checked before anything is allocated, then held to the loader's rules.
fn decode_gauges(reader: &mut Reader<'_>) -> Result<GaugeTable, SnapshotError> {
    let count = reader.len("gauges", MAX_GAUGES)?;
    let mut gauges = Vec::with_capacity(count);
    for _ in 0..count {
        gauges.push((reader.text()?, reader.take::<GaugeBounds>()?));
    }
    Ok(GaugeTable::new(gauges)?)
}

/// The modes and the one a new world proposes, their count checked before anything is allocated, then held to the
/// loader's rules.
fn decode_modes(reader: &mut Reader<'_>) -> Result<ModeTable, SnapshotError> {
    let count = reader.len("modes", MAX_MODES)?;
    let mut modes = Vec::with_capacity(count);
    for _ in 0..count {
        modes.push((reader.text()?, reader.take::<ModeRules>()?));
    }
    Ok(ModeTable::new(modes, reader.take()?)?)
}

/// What things in hand make of blocks, each list's length checked before it is allocated; [`WorkedTable::new`] holds
/// the rules to the loader's.
fn decode_worked(reader: &mut Reader<'_>) -> Result<Vec<(String, Vec<Work>)>, SnapshotError> {
    // Not reserved ahead, as the items.
    let mut blocks = Vec::new();
    for _ in 0..reader.len("blocks that are worked", MAX_WORKED_BLOCKS)? {
        let name = reader.text()?;
        let mut rules = Vec::new();
        for _ in 0..reader.len("rules of a worked block", MAX_WORKED_RULES)? {
            let mut by = Vec::new();
            for _ in 0..reader.len("items that work a block", MAX_ITEM_TYPES)? {
                by.push(reader.take()?);
            }
            let takes = reader.take()?;
            let mut faces = Vec::new();
            for _ in 0..reader.len("states of a worked block", MAX_STATES_PER_BLOCK)? {
                faces.push(reader.take()?);
            }
            let clear = reader.take()?;
            let makes = match reader.take::<u8>()? {
                0 => Makes::Block(reader.text()?),
                1 => {
                    let mut values = Vec::new();
                    for _ in 0..reader.len("properties a rule sets", MAX_WORKED_SET)? {
                        values.push(reader.take()?);
                    }
                    Makes::Set(values)
                }
                tag => return Err(SnapshotError::BadOption(tag)),
            };
            rules.push(Work {
                by,
                takes,
                faces,
                clear,
                makes,
                leaves: None,
                gives: None,
            });
        }
        blocks.push((name, rules));
    }
    Ok(blocks)
}

/// What things in hand take and pour, each list's length checked before it is allocated; [`PoursTable::new`] holds
/// it to the loader's rules.
fn decode_pours(reader: &mut Reader<'_>) -> Result<Vec<PouredFluid>, SnapshotError> {
    let mut fluids = Vec::new();
    for _ in 0..reader.len("fluids that are poured", MAX_POURED_FLUIDS)? {
        let fluid = reader.text()?;
        let mut washes = Vec::new();
        for _ in 0..reader.len("blocks a poured fluid washes away", MAX_WASHED_BLOCKS)? {
            washes.push(reader.text()?);
        }
        let mut vessels = Vec::new();
        for _ in 0..reader.len("items that hold a fluid", MAX_ITEM_TYPES)? {
            vessels.push(Vessel {
                full: reader.take()?,
                empty: reader.take()?,
                taken_sound: None,
                poured_sound: None,
            });
        }
        fluids.push(PouredFluid {
            fluid,
            washes,
            vessels,
        });
    }
    Ok(fluids)
}

/// The kinds of places and the recipes, each list's length checked before it is allocated;
/// [`RecipeTable::new`] holds them to the loader's rules.
fn decode_recipes(
    reader: &mut Reader<'_>,
) -> Result<(Vec<RecipeKind>, Vec<Recipe>), SnapshotError> {
    // Not reserved ahead, as the items.
    let mut kinds = Vec::new();
    for _ in 0..reader.len("kinds of places", MAX_RECIPE_KINDS)? {
        kinds.push(RecipeKind {
            name: reader.text()?,
            icon: reader.take()?,
        });
    }
    let mut recipes = Vec::new();
    for _ in 0..reader.len("recipes", MAX_RECIPES)? {
        let name = reader.text()?;
        let mut at = Vec::new();
        for _ in 0..reader.len("places of a recipe", MAX_RECIPE_KINDS)? {
            at.push(reader.take()?);
        }
        let mut ingredients = Vec::new();
        for _ in 0..reader.len("ingredients of a recipe", MAX_INGREDIENTS)? {
            let mut items = Vec::new();
            for _ in 0..reader.len("items of an ingredient", MAX_ITEM_TYPES)? {
                items.push(reader.take()?);
            }
            ingredients.push(Ingredient {
                items,
                count: reader.take()?,
                wears: reader.take()?,
                leaves: reader.take()?,
                keeps_data: reader.take()?,
                mends: reader.take()?,
            });
        }
        let shape = match reader.take::<u8>()? {
            0 => None,
            1 => {
                let columns = reader.take()?;
                let mut places = Vec::new();
                for _ in 0..reader.len("places of a shape", MAX_INGREDIENTS)? {
                    places.push(reader.take()?);
                }
                let mirrored = reader.take()?;
                Some(RecipeShape {
                    columns,
                    places,
                    mirrored,
                })
            }
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        let mut gives = Vec::new();
        for _ in 0..reader.len("stacks a recipe gives", MAX_GIVEN)? {
            gives.push(reader.take()?);
        }
        let group = match reader.take::<u8>()? {
            0 => None,
            1 => Some(reader.text()?),
            tag => return Err(SnapshotError::BadOption(tag)),
        };
        recipes.push(Recipe {
            name,
            at,
            ingredients,
            shape,
            gives,
            group,
            takes_ms: None,
            chances: Vec::new(),
        });
    }
    Ok((kinds, recipes))
}

/// The rules of the skies, each list's length checked before it is allocated, then all held to the
/// loader's rules.
fn decode_skies(reader: &mut Reader<'_>) -> Result<PackSkies, SnapshotError> {
    let count = reader.len("skies", MAX_SKIES)?;
    // Not reserved ahead, as the items.
    let mut skies = Vec::new();
    for _ in 0..count {
        let name = reader.text()?;
        let part_count = reader.len("parts of a day", MAX_SKY_PARTS)?;
        let mut parts = Vec::with_capacity(part_count);
        for _ in 0..part_count {
            parts.push(NamedPart {
                name: reader.text()?,
                from: reader.take()?,
                lasts_s: reader.take()?,
            });
        }
        let starts_at = reader.take()?;
        let cycle_days = reader.take()?;
        let biome_count = reader.len("biomes of a sky", MAX_SKY_BIOMES)?;
        let mut biomes = Vec::new();
        for _ in 0..biome_count {
            let name = reader.text()?;
            let sky = BiomeSky {
                precipitation: reader.take::<Precipitation>()?,
                cold_above: reader.take()?,
            };
            biomes.push((name, sky));
        }
        let first_weather = reader.take()?;
        let weather_count = reader.len("weathers of a sky", MAX_WEATHERS)?;
        let mut weathers = Vec::new();
        for _ in 0..weather_count {
            let name = reader.text()?;
            let lasts_s = reader.take()?;
            let comes_s = reader.take()?;
            let precipitation = reader.take()?;
            let after_count = reader.len("weathers one comes after", MAX_WEATHERS)?;
            let mut after = Vec::with_capacity(after_count);
            for _ in 0..after_count {
                after.push(reader.take::<(u8, u16)>()?);
            }
            let weather = WeatherRules {
                lasts_s,
                comes_s,
                precipitation,
                after,
            };
            weathers.push((name, weather));
        }
        let rules = SkyRules {
            parts,
            starts_at,
            cycle_days,
            biomes,
            first_weather,
            weathers,
        };
        skies.push((name, rules));
    }
    Ok(PackSkies::new(skies, reader.take()?)?)
}

/// The screen definitions, each list's length checked before it is allocated, and each held to
/// the loader's rules. Names out of order or twice are caught by the canonical re-encoding.
fn decode_screens(reader: &mut Reader<'_>) -> Result<ScreenDefs, SnapshotError> {
    let count = reader.len("screens", MAX_SCREENS)?;
    let mut screens = BTreeMap::new();
    for _ in 0..count {
        let name = reader.text()?;
        let slot_count = reader.len("slot groups of a screen", MAX_SCREEN_NAMES)?;
        let mut slots = Vec::with_capacity(slot_count);
        for _ in 0..slot_count {
            let (name, count) = (reader.text()?, reader.take()?);
            let (from, columns) = (reader.take::<SlotHolder>()?, reader.take()?);
            let kinds = reader.len("kinds of a grid", MAX_GRID_KINDS)?;
            let mut makes = Vec::with_capacity(kinds);
            for _ in 0..kinds {
                makes.push(reader.text()?);
            }
            let shown = reader.len("slots where things are worn", usize::from(MAX_WORN_SLOTS))?;
            let mut worn = Vec::with_capacity(shown);
            for _ in 0..shown {
                worn.push(WornPlace {
                    number: reader.take()?,
                    slot: reader.text()?,
                });
            }
            slots.push(SlotGroup {
                name,
                count,
                from,
                columns,
                makes,
                accepts: Accepts::default(),
                slots: Vec::new(),
                worn,
            });
        }
        let values = decode_values(reader, "values of a screen", MAX_SCREEN_NAMES)?;
        let action_count = reader.len("actions of a screen", MAX_SCREEN_NAMES)?;
        let mut actions = Vec::with_capacity(action_count);
        for _ in 0..action_count {
            actions.push(reader.text()?);
        }
        let input_count = reader.len("inputs of a screen", MAX_SCREEN_INPUTS)?;
        let mut inputs = Vec::with_capacity(input_count);
        for _ in 0..input_count {
            inputs.push(decode_input(reader)?);
        }
        let confirm_count = reader.len("confirmations of a screen", MAX_SCREEN_NAMES)?;
        let mut confirms = Vec::with_capacity(confirm_count);
        for _ in 0..confirm_count {
            let action = reader.text()?;
            let most = MAX_SCREEN_NAMES + MAX_SCREEN_INPUTS;
            let of = decode_names(reader, "names of a confirmation", most)?;
            confirms.push(ConfirmDef { action, of });
        }
        let list_count = reader.len("lists of a screen", MAX_SCREEN_LISTS)?;
        let mut lists = Vec::with_capacity(list_count);
        for _ in 0..list_count {
            lists.push(ListDef {
                name: reader.text()?,
                columns: decode_values(reader, "columns of a list", MAX_LIST_COLUMNS)?,
                reasons: decode_names(reader, "reasons of a list", MAX_INPUT_REASONS)?,
            });
        }
        let screen = ScreenDef {
            slots,
            values,
            actions,
            inputs,
            confirms,
            lists,
        };
        let mut errors = Vec::new();
        check_definition(&name, &screen, &mut errors);
        if let Some(error) = errors.first() {
            return Err(SnapshotError::InvalidScreen(error.to_string()));
        }
        screens.insert(name, screen);
    }
    Ok(ScreenDefs::new(screens))
}

fn decode_input(reader: &mut Reader<'_>) -> Result<InputDef, SnapshotError> {
    let name = reader.text()?;
    let kind = match reader.take::<u32>()? {
        0 => InputKind::Choice {
            options: decode_names(reader, "options of an input", MAX_INPUT_OPTIONS)?,
            // An option is written as whether it is there, then what it is.
            start: if reader.take::<bool>()? {
                Some(reader.text()?)
            } else {
                None
            },
        },
        1 => InputKind::Row { of: reader.text()? },
        variant => {
            let message = format!("`{name}`: no input of kind {variant}");
            return Err(SnapshotError::InvalidScreen(message));
        }
    };
    Ok(InputDef {
        name,
        kind,
        reasons: decode_names(reader, "reasons of an input", MAX_INPUT_REASONS)?,
    })
}

fn decode_values(
    reader: &mut Reader<'_>,
    what: &'static str,
    most: usize,
) -> Result<Vec<ValueDef>, SnapshotError> {
    let count = reader.len(what, most)?;
    let mut values = Vec::with_capacity(count);
    for _ in 0..count {
        values.push(ValueDef {
            name: reader.text()?,
            kind: reader.take::<ValueKind>()?,
        });
    }
    Ok(values)
}

fn decode_names(
    reader: &mut Reader<'_>,
    what: &'static str,
    most: usize,
) -> Result<Vec<String>, SnapshotError> {
    let count = reader.len(what, most)?;
    let mut names = Vec::with_capacity(count);
    for _ in 0..count {
        names.push(reader.text()?);
    }
    Ok(names)
}

/// Reads postcard values one at a time from the bytes left.
pub(super) struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    /// The next value (a string allocates at most the bytes left).
    pub(super) fn take<T: DeserializeOwned>(&mut self) -> Result<T, SnapshotError> {
        let (value, rest) = postcard::take_from_bytes(self.0).map_err(SnapshotError::Decode)?;
        self.0 = rest;
        Ok(value)
    }

    /// A type's, property's or value's text: borrowed, refused past `MAX_BLOCK_NAME_LEN`
    /// before it is copied (each is a part of a state key, within that bound), so a long one
    /// never reaches an error message, a log or the registry.
    fn text(&mut self) -> Result<String, SnapshotError> {
        let text: &str = self.take_borrowed()?;
        if text.len() > MAX_BLOCK_NAME_LEN {
            return Err(SnapshotError::TooLarge {
                what: "block type text",
                len: text.len(),
                max: MAX_BLOCK_NAME_LEN,
            });
        }
        Ok(text.to_owned())
    }

    fn take_borrowed<T: serde::Deserialize<'a>>(&mut self) -> Result<T, SnapshotError> {
        let (value, rest) = postcard::take_from_bytes(self.0).map_err(SnapshotError::Decode)?;
        self.0 = rest;
        Ok(value)
    }

    /// A list's length (postcard's varint), refused past `max` before anything is allocated.
    pub(super) fn len(&mut self, what: &'static str, max: usize) -> Result<usize, SnapshotError> {
        let len: u64 = self.take()?;
        usize::try_from(len)
            .ok()
            .filter(|len| *len <= max)
            .ok_or(SnapshotError::TooMany { what, max })
    }
}

pub(super) fn check_len(what: &'static str, len: usize, max: usize) -> Result<(), SnapshotError> {
    if len > max {
        return Err(SnapshotError::TooLarge { what, len, max });
    }
    Ok(())
}
