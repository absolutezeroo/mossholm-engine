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
    ])
    .unwrap()
}

/// How the wire goes north, east, south and west, among `around`.
fn links(around: &[([i32; 3], &str)]) -> [Link; 4] {
    let registry = registry();
    let id = |name: &str| registry.id_of(name).unwrap();
    let cells: BTreeMap<[i32; 3], BlockId> =
        around.iter().map(|&(at, name)| (at, id(name))).collect();
    let at = |by| Ok::<_, Infallible>(cells.get(&by).copied().map(Cell::single));
    let Ok(links) = registry.wire_links(id(WIRE), at);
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
    assert!(registry.cell_conducts_signal(halves));
    assert!(!registry.conducts_signal(BlockId(999)));
}

#[test]
fn the_links_are_numbered_each_once() {
    let numbers: Vec<u8> = Links::all().map(Links::number).collect();
    assert_eq!(numbers, (0..Links::COUNT).collect::<Vec<_>>());
    assert_eq!(LinkSet::of(|_| true), LinkSet::EVERY);
    let north = LinkSet::of(|links| links.goes(Face::NegZ));
    for links in Links::all() {
        assert_eq!(north.holds(links), links.0[0] != N);
        assert!(LinkSet::EVERY.holds(links));
        assert!(!links.goes(Face::PosY));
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
}
