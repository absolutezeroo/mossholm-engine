//! Reads the block types of a snapshot. What one type may declare is bounded by its own states; what all of them
//! declare together, by the ids of the snapshot: a bound per type alone lets a few megabytes ask for gigabytes.

use game_voxel::Face;
use game_voxel::fluid::FluidMotion;
use game_voxel::interact::{Interact, SneakPress};
use game_voxel::light::{Dampening, Emission};
use game_voxel::mining::Mining;
use game_voxel::motion::{Carry, Drag, Field, Lift, Motion};
use game_voxel::registry::{
    BlockTypeDef, Branching, MAX_JOINS, MAX_PARTS, MAX_PROPERTIES, MAX_STATES_PER_BLOCK, MultiCell,
    PropertyDef, RegistryError, Remains, SignalShape, TypeError,
};
use game_voxel::shape::CONNECTION_VARIANTS;
use game_voxel::surface::{Climb, Surface};

use super::{Budget, Reader};
use crate::snapshot::shapes::ReadTables;
use crate::snapshot::{ClimbTuple, MotionTuple, SnapshotError};

/// The types as read. Their shapes are only numbers until the tables, further on in the bytes, are read too.
pub(super) struct ReadTypes {
    defs: Vec<BlockTypeDef>,
    /// Those of each type, in the same order.
    shapes: Vec<DeclaredShapes>,
}

impl ReadTypes {
    /// The types of a snapshot of `ids` block ids.
    pub(super) fn read(reader: &mut Reader<'_>, ids: usize) -> Result<Self, SnapshotError> {
        // A type has a state at least, a state an id: at most one type per id.
        let count = reader.len("block types", ids)?;
        let mut left = Left::of(ids, count);
        let mut read = Self {
            defs: Vec::with_capacity(count),
            shapes: Vec::with_capacity(count),
        };
        for _ in 0..count {
            let (def, shapes) = read_type(reader, &mut left)?;
            read.defs.push(def);
            read.shapes.push(shapes);
        }
        Ok(read)
    }

    /// The most shapes the tables of `ids` block ids may hold. Counted from what the types declared (a fixed
    /// multiple of the ids would refuse a pack of many connected geometries), plus the empty and the full ones, and
    /// two at most for the flags' set of each id without a type.
    pub(super) fn most_shapes(&self, ids: usize) -> usize {
        let without_type = ids.saturating_mul(2).saturating_add(2);
        self.shapes
            .iter()
            .map(DeclaredShapes::most)
            .fold(without_type, usize::saturating_add)
    }

    /// The types, their shapes taken from `tables`.
    pub(super) fn with_shapes(
        mut self,
        tables: &ReadTables,
    ) -> Result<Vec<BlockTypeDef>, SnapshotError> {
        for (def, declared) in self.defs.iter_mut().zip(self.shapes) {
            def.shapes = (declared.sets.into_iter())
                .map(|set| tables.state_shapes(set))
                .collect::<Result<_, _>>()?;
            def.corners = (declared.corners.into_iter())
                .map(|state| tables.corner_shapes(state))
                .collect::<Result<_, _>>()?;
            def.connections = (declared.connections.into_iter())
                .map(|state| tables.variant_shapes(state))
                .collect::<Result<_, _>>()?;
        }
        Ok(self.defs)
    }
}

/// What the types not read yet may still declare.
struct Left {
    /// The types of the snapshot, which is as many as one may name.
    types: usize,
    /// The values of a type never outnumber its states (two values or more per property), and its states are ids
    /// of their own.
    values: Budget,
    /// Each names a type, and there are at most as many types as ids.
    stands_on: Budget,
    /// One per state, as the two below.
    sets: Budget,
    corners: Budget,
    connections: Budget,
}

impl Left {
    fn of(ids: usize, types: usize) -> Self {
        Self {
            types,
            values: Budget::of("property values", ids),
            stands_on: Budget::of("blocks types stand on", ids),
            sets: Budget::of("shape sets of block types", ids),
            corners: Budget::of("corner variants of block types", ids),
            connections: Budget::of("connected variants of block types", ids),
        }
    }
}

/// The shapes a type declares, by their numbers in the tables.
struct DeclaredShapes {
    sets: Vec<u16>,
    corners: Vec<[[u16; 2]; 4]>,
    connections: Vec<[[u16; 2]; CONNECTION_VARIANTS]>,
}

impl DeclaredShapes {
    /// Those of the type `name`, of `states` states: of each kind none, or one per state. `connects` is whether it
    /// has a group.
    fn read(
        reader: &mut Reader<'_>,
        (name, states, connects): (&str, usize, bool),
        left: &mut Left,
    ) -> Result<Self, SnapshotError> {
        let sets = reader.len("shape sets of a block type", states)?;
        if sets != 0 && sets != states {
            return Err(SnapshotError::ShapeSetCount { sets, states });
        }
        left.sets.spend(sets)?;
        let sets = reader.many(sets, Reader::take)?;

        let corners = reader.len("corner variants of a block type", states)?;
        if corners != 0 && corners != states {
            return Err(SnapshotError::CornerCount { corners, states });
        }
        left.corners.spend(corners)?;
        let corners = reader.many(corners, Reader::take)?;

        // ADR 0034 amendment of 2026-12-19.
        let connections = reader.len("connected variants of a block type", states)?;
        if connections != 0 && connections != states {
            return Err(SnapshotError::ConnectionCount {
                connections,
                states,
            });
        }
        // A connected type has a group and no corners: refused here, before its variants are allocated.
        if connections != 0 && (!connects || !corners.is_empty()) {
            return Err(RegistryError::Type(TypeError::BadConnections(name.to_owned())).into());
        }
        left.connections.spend(connections)?;
        let connections = reader.many(connections, Reader::take)?;
        Ok(Self {
            sets,
            corners,
            connections,
        })
    }

    /// The most shapes of the tables these name: two a set, and two a variant.
    fn most(&self) -> usize {
        (self.sets.len().saturating_mul(2))
            .saturating_add(self.corners.len().saturating_mul(8))
            .saturating_add((self.connections.len()).saturating_mul(2 * CONNECTION_VARIANTS))
    }
}

/// The next type. What is checked here is what must be before a list is allocated, or what the registry's types
/// cannot hold; the registry checks the rest (names, counts per state, ranges) once every type is known.
fn read_type(
    reader: &mut Reader<'_>,
    left: &mut Left,
) -> Result<(BlockTypeDef, DeclaredShapes), SnapshotError> {
    let name = reader.text()?;
    let (properties, states) = read_properties(reader, &mut left.values)?;
    let default = reader.list(
        "default values of a block type",
        MAX_PROPERTIES,
        Reader::take,
    )?;
    let connects = reader.option(Reader::text)?;
    let stands_on = reader.len("blocks a type stands on", left.types)?;
    left.stands_on.spend(stands_on)?;
    let support_on = reader.many(stands_on, Reader::text)?;
    let shapes = DeclaredShapes::read(reader, (&name, states, connects.is_some()), left)?;
    // Bit 0 full faces, bit 1 vertical; nothing else.
    let flags = reader.take::<u8>()?;
    if flags > 0b11 {
        return Err(SnapshotError::BadOption(flags));
    }
    // Fields are read in the order they are written here, which is the order of the bytes.
    let def = BlockTypeDef {
        name,
        properties,
        default,
        connects,
        support_on,
        connects_full_faces: flags & 1 != 0,
        connects_vertically: flags & 2 != 0,
        // ADR 0041.
        swing: reader.option(Reader::take)?,
        joins: reader.list("groups a block type joins", MAX_JOINS, Reader::text)?,
        light: read_light(reader, states)?,
        sky_cap: reader.option(Reader::take)?,
        branching: reader.option(|reader| read_branching(reader, states))?,
        fluid: reader.option(read_fluid)?,
        // ADR 0047's pair rule.
        holds_fluid: reader.flag()?,
        surface: reader.list("surfaces of a block type's states", states, read_surface)?,
        climb: reader.list("climbs of a block type's states", states, read_climb)?,
        motion: reader.list("motions of a block type's states", states, |reader| {
            Ok(motion_from(reader.take()?))
        })?,
        interact: reader.option(|reader| read_interact(reader, states))?,
        dampens: reader.list("dampening of a block type's states", states, read_dampening)?,
        remains: reader.option(read_remains)?,
        multi_cell: reader.option(|reader| read_multi_cell(reader, states))?,
        mining: reader.option(read_mining)?,
        signal: reader.option(read_signal)?,
        ..BlockTypeDef::default()
    };
    Ok((def, shapes))
}

/// A type's properties, and how many states they make.
fn read_properties(
    reader: &mut Reader<'_>,
    left: &mut Budget,
) -> Result<(Vec<PropertyDef>, usize), SnapshotError> {
    let mut states: usize = 1;
    let properties = reader.list("properties of a block type", MAX_PROPERTIES, |reader| {
        let name = reader.text()?;
        let values = reader.len("values of a property", MAX_STATES_PER_BLOCK)?;
        // The bound on all of them together holds only with two values or more (the registry's rule).
        if values < 2 {
            return Err(SnapshotError::TooFewValues(values));
        }
        left.spend(values)?;
        states = states
            .checked_mul(values)
            .filter(|states| *states <= MAX_STATES_PER_BLOCK)
            .ok_or(SnapshotError::TooMany {
                what: "states of a block type",
                max: MAX_STATES_PER_BLOCK,
            })?;
        let values = reader.many(values, Reader::text)?;
        Ok(PropertyDef { name, values })
    })?;
    Ok((properties, states))
}

/// The light of each state, none or one per state, each level at most 15 (ADR 0042).
fn read_light(reader: &mut Reader<'_>, states: usize) -> Result<Vec<Emission>, SnapshotError> {
    let lights = reader.len("light of a block type's states", states)?;
    if lights != 0 && lights != states {
        return Err(SnapshotError::LightCount { lights, states });
    }
    reader.many(lights, |reader| {
        let [red, green, blue] = reader.take::<[u8; 3]>()?;
        Emission::new(red, green, blue).ok_or(SnapshotError::BadLight([red, green, blue]))
    })
}

/// What a state takes from block light, each level at most 15 (ADR 0042).
fn read_dampening(reader: &mut Reader<'_>) -> Result<Dampening, SnapshotError> {
    let [red, green, blue] = reader.take::<[u8; 3]>()?;
    Dampening::new(red, green, blue).ok_or(SnapshotError::BadLight([red, green, blue]))
}

fn read_branching(reader: &mut Reader<'_>, states: usize) -> Result<Branching, SnapshotError> {
    let solid_from = reader.take()?;
    let radii = reader.list("radii of a branching type's states", states, Reader::take)?;
    Ok(Branching { radii, solid_from })
}

/// ADR 0047.
fn read_fluid(reader: &mut Reader<'_>) -> Result<FluidMotion, SnapshotError> {
    Ok(FluidMotion {
        half_life_ms: reader.take()?,
        sprint_half_life_ms: reader.take()?,
        swim: reader.take()?,
        sprint: reader.take()?,
        rise: reader.take()?,
        sink: reader.take()?,
        current: reader.take()?,
    })
}

/// ADR 0051.
fn read_surface(reader: &mut Reader<'_>) -> Result<Surface, SnapshotError> {
    Ok(Surface {
        slip: reader.take()?,
        speed: reader.take()?,
        jump: reader.take()?,
        bounce: reader.take()?,
        sneak_bounce: reader.take()?,
        bounce_max: reader.take()?,
        sprint: reader.take()?,
    })
}

/// How a state is climbed, if it is (ADR 0051).
fn read_climb(reader: &mut Reader<'_>) -> Result<Option<Climb>, SnapshotError> {
    let written: Option<ClimbTuple> = reader.take()?;
    Ok(
        written.map(|(up, down, sideways, sneak_down, push, jump)| Climb {
            up,
            down,
            sideways,
            sneak_down,
            push,
            jump,
        }),
    )
}

/// What a state does to a body's motion (ADR 0051).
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

/// What a press does (ADR 0041).
fn read_interact(reader: &mut Reader<'_>, states: usize) -> Result<Interact, SnapshotError> {
    let property = reader.take()?;
    let next = reader.list(
        "values a press goes from",
        MAX_STATES_PER_BLOCK,
        Reader::take,
    )?;
    let faces = reader.list(
        "pressed faces of a block type's states",
        states,
        Reader::take,
    )?;
    let sneaking = reader.take()?;
    Ok(Interact {
        property,
        next,
        faces,
        sneaking: SneakPress::from_byte(sneaking).ok_or(SnapshotError::BadOption(sneaking))?,
    })
}

/// What a type leaves in its place (ADR 0033).
fn read_remains(reader: &mut Reader<'_>) -> Result<Remains, SnapshotError> {
    let mut left = [None, None, None];
    for name in &mut left {
        *name = reader.option(Reader::text)?;
    }
    Ok(Remains {
        left,
        keeps: reader.take()?,
    })
}

/// Where the cells of a type's blocks lie (ADR 0056).
fn read_multi_cell(reader: &mut Reader<'_>, states: usize) -> Result<MultiCell, SnapshotError> {
    Ok(MultiCell {
        cells: reader.list("cells of a block type's states", states, Reader::take)?,
        anchors: reader.list("parts a block type is placed by", MAX_PARTS, Reader::take)?,
        replaces: reader.take()?,
    })
}

/// What mining a type takes (ADR 0021).
fn read_mining(reader: &mut Reader<'_>) -> Result<Mining, SnapshotError> {
    Ok(Mining {
        ticks: reader.take()?,
        tool: reader.option(Reader::text)?,
        tier: reader.take()?,
        requires_tool: reader.take()?,
        wrong_tool: reader.take()?,
    })
}

/// What a type shows of signals (ADR 0075).
fn read_signal(reader: &mut Reader<'_>) -> Result<SignalShape, SnapshotError> {
    let joins = reader.list("states of a signal", MAX_STATES_PER_BLOCK, Reader::take)?;
    let [conducts, points, climbs] = reader.take()?;
    let lies = reader.list("sides a signal lies on", MAX_STATES_PER_BLOCK, |reader| {
        let side: u8 = reader.take()?;
        let face = Face::ALL.get(usize::from(side)).copied();
        face.ok_or(SnapshotError::BadSide(side))
    })?;
    Ok(SignalShape {
        joins,
        conducts,
        points,
        climbs,
        lies,
    })
}
