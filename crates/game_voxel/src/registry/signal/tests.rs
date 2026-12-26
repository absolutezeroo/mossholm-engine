use std::collections::BTreeMap;
use std::convert::Infallible;

use super::super::{AIR_NAME, BlockDef, BlockTypeDef, RegistryError, TypeError};
use super::*;
use crate::shape::ALL_FACES;

const WIRE: &str = "mossholm:wire";
const ROCK: &str = "mossholm:rock";
const GLASS: &str = "mossholm:glass";
/// Joined by its north and south sides alone.
const GATE: &str = "mossholm:gate";
/// Whole and opaque, with a part in signals: it conducts only when it says so.
const DEAF: &str = "mossholm:deaf";
const LAMP: &str = "mossholm:lamp";
/// Carries by its sides, without climbing nor pointing.
const LINE: &str = "mossholm:line";

/// Wires that lie on another side than the one under them.
const ON_EAST: &str = "mossholm:wire_east";
const ON_WEST: &str = "mossholm:wire_west";
const ON_NORTH: &str = "mossholm:wire_north";
const ON_SOUTH: &str = "mossholm:wire_south";
const ON_TOP: &str = "mossholm:wire_top";

fn wire_on(lies: Face) -> SignalShape {
    SignalShape {
        points: true,
        climbs: true,
        lies: vec![lies],
        ..shape(ALL_FACES)
    }
}

fn shape(joins: u8) -> SignalShape {
    SignalShape {
        joins: vec![joins],
        ..SignalShape::default()
    }
}

fn with(
    signals: &[(&str, BlockFlags, Option<SignalShape>)],
) -> Result<BlockRegistry, RegistryError> {
    let air = [(AIR_NAME, BlockFlags::default(), None)];
    let all = || air.iter().chain(signals);
    let defs = all().map(|(name, flags, _)| BlockDef {
        name: (*name).to_owned(),
        flags: *flags,
        color: [0; 3],
    });
    let types = all().map(|(name, _, signal)| BlockTypeDef {
        name: (*name).to_owned(),
        signal: signal.clone(),
        ..BlockTypeDef::default()
    });
    BlockRegistry::with_types(defs.collect(), types.collect())
}

fn registry() -> BlockRegistry {
    let whole = BlockFlags::SOLID.union(BlockFlags::OPAQUE);
    let along_z = 1 << Face::NegZ as u8 | 1 << Face::PosZ as u8;
    with(&[
        (
            WIRE,
            BlockFlags::default(),
            Some(SignalShape {
                points: true,
                climbs: true,
                ..shape(ALL_FACES)
            }),
        ),
        (ROCK, whole, None),
        (GLASS, BlockFlags::SOLID, None),
        (GATE, BlockFlags::default(), Some(shape(along_z))),
        (DEAF, whole, Some(shape(0))),
        (
            LAMP,
            whole,
            Some(SignalShape {
                conducts: true,
                ..shape(0)
            }),
        ),
        (LINE, BlockFlags::default(), Some(shape(ALL_FACES))),
        (ON_EAST, BlockFlags::default(), Some(wire_on(Face::PosX))),
        (ON_WEST, BlockFlags::default(), Some(wire_on(Face::NegX))),
        (ON_NORTH, BlockFlags::default(), Some(wire_on(Face::NegZ))),
        (ON_SOUTH, BlockFlags::default(), Some(wire_on(Face::PosZ))),
        (ON_TOP, BlockFlags::default(), Some(wire_on(Face::PosY))),
    ])
    .unwrap()
}

/// How the wire goes north, east, south and west, among `around`.
fn links(around: &[([i32; 3], &str)]) -> [Link; 4] {
    links_of(WIRE, around)
}

/// How `wire` goes its four ways, among `around`.
fn links_of(wire: &str, around: &[([i32; 3], &str)]) -> [Link; 4] {
    let registry = registry();
    let id = |name: &str| registry.id_of(name).unwrap();
    let cells: BTreeMap<[i32; 3], BlockId> =
        around.iter().map(|&(at, name)| (at, id(name))).collect();
    let at = |by| Ok::<_, Infallible>(cells.get(&by).copied().map(Cell::single));
    let Ok(links) = registry.wire_links(id(wire), at);
    links.0
}

const NORTH: [i32; 3] = [0, 0, -1];
const EAST: [i32; 3] = [1, 0, 0];
const SOUTH: [i32; 3] = [0, 0, 1];
use Link::{Level as L, None as N, Up as U};

#[test]
fn a_wire_goes_where_something_joins_it() {
    // Alone it goes everywhere, and past what does not join it, too.
    assert_eq!(links(&[]), [L; 4]);
    assert_eq!(links(&[(NORTH, ROCK), (EAST, LAMP)]), [L; 4]);
    // From one side it goes straight on.
    assert_eq!(links(&[(NORTH, WIRE)]), [L, N, L, N]);
    assert_eq!(links(&[(EAST, LINE)]), [N, L, N, L]);
    assert_eq!(links(&[(NORTH, WIRE), (EAST, WIRE)]), [L, L, N, N]);
    assert_eq!(
        links(&[(NORTH, WIRE), (EAST, WIRE), (SOUTH, WIRE)]),
        [L, L, L, N]
    );
    // The gate joins by its north and south alone: beside it to the east, by neither.
    assert_eq!(links(&[(NORTH, GATE), (EAST, WIRE)]), [L, L, N, N]);
    assert_eq!(links(&[(NORTH, WIRE), (EAST, GATE)]), [L, N, L, N]);
}

#[test]
fn a_wire_climbs_a_wall_unless_it_is_cut() {
    let up = [1, 1, 0];
    let down = [1, -1, 0];
    let over = [0, 1, 0];
    assert_eq!(links(&[(EAST, ROCK), (up, WIRE)]), [N, U, N, L]);
    // Glass is a wall too, and what hangs in the air is none.
    assert_eq!(links(&[(EAST, GLASS), (up, WIRE)]), [N, U, N, L]);
    assert_eq!(links(&[(up, WIRE)]), [N, L, N, L]);
    // What conducts over it cuts it; glass does not.
    for (cut, name) in [(true, ROCK), (true, LAMP), (false, GLASS), (false, DEAF)] {
        let links = links(&[(EAST, ROCK), (up, WIRE), (over, name)]);
        assert_eq!(links == [L; 4], cut, "{name}");
    }
    // Down over the edge, unless the block there is whole.
    assert_eq!(links(&[(down, WIRE)]), [N, L, N, L]);
    assert_eq!(links(&[(down, WIRE), (EAST, GLASS)]), [N, L, N, L]);
    assert_eq!(links(&[(down, WIRE), (EAST, ROCK)]), [L; 4]);
    // Only what climbs is met so.
    assert_eq!(links(&[(up, LINE), (down, GATE)]), [L; 4]);
}

/// Its ways on the wall to the east: up, south, down, north.
#[test]
fn a_wire_on_a_wall_goes_as_on_the_ground() {
    let up = [0, 1, 0];
    let of = |around: &[_]| links_of(ON_EAST, around);
    assert_eq!(of(&[]), [L; 4]);
    assert_eq!(of(&[(up, ON_EAST)]), [L, N, L, N]);
    assert_eq!(of(&[(up, ON_EAST), (NORTH, ON_EAST)]), [L, N, N, L]);
    // One that lies on another side goes past it.
    assert_eq!(of(&[(up, WIRE), (NORTH, ON_WEST)]), [L; 4]);
    // Over a block that stands out of the wall, unless what is before this one cuts it.
    let out = [-1, 1, 0];
    assert_eq!(of(&[(up, ROCK), (out, ON_EAST)]), [U, N, L, N]);
    let cut = [(up, ROCK), (out, ON_EAST), ([-1, 0, 0], ROCK)];
    assert_eq!(of(&cut), [L; 4]);
    // What joins by its sides meets it whichever way it lies.
    assert_eq!(of(&[(NORTH, GATE)]), [N, L, N, L]);
}

#[test]
fn a_wire_goes_round_a_corner() {
    let over = [0, 1, 0];
    // From the ground up the wall beside, and back.
    assert_eq!(links(&[(EAST, ROCK), (over, ON_EAST)]), [N, U, N, L]);
    assert_eq!(links(&[(EAST, ROCK), (over, ON_WEST)]), [L; 4]);
    let ground = [([0, -1, 0], WIRE), ([1, -1, 0], ROCK)];
    assert_eq!(links_of(ON_EAST, &ground), [L, N, L, N]);
    assert_eq!(links_of(ON_EAST, &ground[..1]), [L; 4], "no wall there");
    // From a wall to the ceiling and to the next wall.
    let ceiling = [(over, ROCK), ([-1, 0, 0], ON_TOP)];
    assert_eq!(links_of(ON_EAST, &ceiling), [U, N, L, N]);
    let wall = [(NORTH, ROCK), ([-1, 0, 0], ON_NORTH)];
    assert_eq!(links_of(ON_EAST, &wall), [N, L, N, U]);
    // From the top of a block down its side, unless something whole is there.
    let side = [1, -1, 0];
    assert_eq!(links(&[(side, ON_WEST)]), [N, L, N, L]);
    assert_eq!(links(&[(side, ON_WEST), (EAST, ROCK)]), [L; 4]);
    assert_eq!(links_of(ON_WEST, &[([-1, 1, 0], WIRE)]), [L, N, L, N]);
}

/// A signal would else go one way where it does not come back, and depend on where it is worked out
/// from; and two that join are drawn towards each other.
#[test]
fn two_blocks_join_each_other_or_neither_does() {
    let registry = registry();
    let table = registry.signal_table();
    let ids: Vec<BlockId> = registry.ids().collect();
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 32) as usize % below
    };
    let side = 0..4;
    let mut joins = 0;
    for _ in 0..400 {
        let mut cells = BTreeMap::new();
        for x in side.clone() {
            for y in side.clone() {
                for z in side.clone() {
                    // Mostly wires and what they lie on.
                    let id = match next(3) {
                        0 => ids[next(ids.len())],
                        1 => ids[ids.len() - 1 - next(5)],
                        _ => registry.id_of(ROCK).unwrap(),
                    };
                    cells.insert([x, y, z], id);
                }
            }
        }
        let read = |at: [i32; 3]| cells.get(&at).copied().map(Cell::single);
        let add = |[x, y, z]: [i32; 3], [dx, dy, dz]: [i32; 3]| [x + dx, y + dy, z + dz];
        let mut found = std::collections::BTreeSet::new();
        for (&at, &id) in &cells {
            let from = |by| Ok::<_, Infallible>(read(add(at, by)));
            let above = read(add(at, table.surface(id).opposite().offset()));
            let Ok(links) = table.links(id, from);
            for by in Face::ALL {
                let beside = read(add(at, by.offset()));
                let mut met = Vec::new();
                let Ok(()) = table.joined(id, by, [above, beside], from, |one| met.push(one));
                for one in met {
                    let to = add(at, one.at);
                    assert_eq!(read(to), Some(Cell::single(one.block)));
                    found.insert((at, to));
                    let ways = ways_along(table.surface(id));
                    if registry
                        .type_signal(registry.block_type(id).unwrap())
                        .unwrap()
                        .points
                        && ways.contains(&by)
                    {
                        assert!(links.goes(table.surface(id), by), "{at:?} to {to:?}");
                    }
                }
            }
        }
        for &(from, to) in &found {
            assert!(found.contains(&(to, from)), "{from:?} to {to:?}");
        }
        joins += found.len();
    }
    assert!(joins > 1000, "{joins}");
}

#[test]
fn only_a_wire_goes_anywhere_and_the_error_comes_back() {
    let registry = registry();
    let of = |name: &str| registry.id_of(name).unwrap();
    let wire = Some(Cell::single(of(WIRE)));
    for name in [AIR_NAME, ROCK, LINE] {
        let Ok(links) = registry.wire_links(of(name), |_| Ok::<_, Infallible>(wire));
        assert_eq!(links, Links::default(), "{name}");
    }
    let far = |by| if by == [1, 1, 0] { Err(by) } else { Ok(None) };
    assert_eq!(registry.wire_links(of(WIRE), far), Err([1, 1, 0]));
}

#[test]
fn a_whole_opaque_block_conducts_unless_it_has_its_own_part() {
    let registry = registry();
    let conducting: Vec<&str> = [AIR_NAME, WIRE, ROCK, GLASS, GATE, DEAF, LAMP, LINE]
        .into_iter()
        .filter(|name| registry.conducts_signal(registry.id_of(name).unwrap()))
        .collect();
    assert_eq!(conducting, [ROCK, LAMP]);
    let glass = registry.id_of(GLASS).unwrap();
    let halves = Cell {
        first: glass,
        second: glass,
    };
    assert!(registry.signal_table().conducts(Some(halves)));
    assert!(!registry.signal_table().conducts(None));
    assert!(!registry.conducts_signal(BlockId(999)));
}

#[test]
fn the_links_are_numbered_each_once() {
    let numbers: Vec<u8> = Links::all().map(Links::number).collect();
    assert_eq!(numbers, (0..Links::COUNT).collect::<Vec<_>>());
    assert_eq!(LinkSet::of(|_| true), LinkSet::EVERY);
    let north = LinkSet::of(|links| links.goes(Face::NegY, Face::NegZ));
    for links in Links::all() {
        assert_eq!(north.holds(links), links.0[0] != N);
        assert!(LinkSet::EVERY.holds(links));
        assert!(!links.goes(Face::NegY, Face::PosY));
    }
}

#[test]
fn a_type_says_its_sides_for_each_state() {
    for joins in [vec![], vec![0, 0], vec![1 << 6]] {
        let signal = SignalShape {
            joins,
            ..SignalShape::default()
        };
        let refused = with(&[(WIRE, BlockFlags::default(), Some(signal.clone()))]);
        assert!(
            matches!(refused, Err(RegistryError::Type(TypeError::BadSignal(_)))),
            "{signal:?}"
        );
    }
    let two = SignalShape {
        lies: vec![Face::NegY; 2],
        ..shape(ALL_FACES)
    };
    let refused = with(&[(WIRE, BlockFlags::default(), Some(two))]);
    assert!(matches!(
        refused,
        Err(RegistryError::Type(TypeError::BadSignal(_)))
    ));
}
