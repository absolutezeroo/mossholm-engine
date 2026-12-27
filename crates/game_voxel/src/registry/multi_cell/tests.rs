use super::super::{AIR_NAME, BlockDef, BlockFlags, BlockTypeDef, RegistryError, TypeError};
use super::*;
use crate::shape::{FaceSupport, Need, StateShapes};

const NAME: &str = "mossholm:bed";

fn values(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

/// A block of a head and a foot, its foot on the side its front looks to, and a third part above
/// the foot: `facing` north or east, then `part`.
fn bed() -> BlockTypeDef {
    BlockTypeDef {
        name: NAME.to_owned(),
        properties: vec![
            PropertyDef {
                name: "facing".to_owned(),
                values: values(&["north", "east"]),
            },
            PropertyDef {
                name: PART.to_owned(),
                values: values(&["0", "1", "2"]),
            },
        ],
        default: vec![0, 0],
        multi_cell: Some(MultiCell {
            cells: vec![
                [0, 0, 0],
                [0, 0, -1],
                [0, 1, -1],
                [0, 0, 0],
                [1, 0, 0],
                [1, 1, 0],
            ],
            anchors: vec![0, 2],
            replaces: true,
        }),
        ..BlockTypeDef::default()
    }
}

fn with(bed: BlockTypeDef) -> Result<BlockRegistry, RegistryError> {
    let air = BlockTypeDef {
        name: AIR_NAME.to_owned(),
        ..BlockTypeDef::default()
    };
    let def = |name: String, flags: BlockFlags| BlockDef {
        name,
        flags,
        color: [0; 3],
    };
    let keys = bed.state_keys();
    let defs = std::iter::once(def(AIR_NAME.to_owned(), BlockFlags::default()))
        .chain(keys.into_iter().map(|key| def(key, BlockFlags::SOLID)))
        .collect();
    BlockRegistry::with_types(defs, vec![air, bed])
}

fn id(registry: &BlockRegistry, facing: &str, part: u8) -> BlockId {
    registry
        .id_of(&format!("{NAME}[facing={facing},part={part}]"))
        .unwrap()
}

#[test]
fn a_part_finds_the_others_wherever_it_is() {
    let registry = with(bed()).unwrap();
    let at = BlockPos::new(-1, 0, 32);
    let others = |facing: &str, part: u8| -> Vec<_> {
        registry
            .other_parts(id(&registry, facing, part), at)
            .collect()
    };
    let north = |part| id(&registry, "north", part);
    let east = |part| id(&registry, "east", part);
    assert_eq!(
        others("north", 0),
        [
            (BlockPos::new(-1, 0, 31), north(1)),
            (BlockPos::new(-1, 1, 31), north(2)),
        ]
    );
    assert_eq!(
        others("north", 2),
        [
            (BlockPos::new(-1, -1, 33), north(0)),
            (BlockPos::new(-1, -1, 32), north(1)),
        ]
    );
    assert_eq!(
        others("east", 1),
        [
            (BlockPos::new(-2, 0, 32), east(0)),
            (BlockPos::new(-1, 1, 32), east(2)),
        ]
    );
    assert_eq!(registry.other_parts(BlockId::AIR, at).count(), 0);
    assert_eq!(registry.as_part(north(2), 1), Some(north(1)));
    assert_eq!(registry.as_part(north(2), 3), None);
    assert_eq!(registry.as_part(BlockId::AIR, 0), None);
    assert_eq!(
        [0, 1, 2].map(|part| registry.part_of(north(part))),
        [0, 1, 2].map(Some)
    );
    assert_eq!(registry.part_of(BlockId::AIR), None);
    assert!(registry.is_part(east(0)));
    assert!(!registry.is_part(BlockId::AIR));
    // Declared back as given.
    let block = registry.type_of(NAME).unwrap();
    assert_eq!(registry.type_multi_cell(block), bed().multi_cell.as_ref());
    assert_eq!(registry.type_defs()[1], bed());
}

/// A part is held by the ones it touches and no other cell, in either way it is turned.
#[test]
fn a_part_is_held_by_the_parts_it_touches() {
    let registry = with(bed()).unwrap();
    for (facing, toward) in [("north", Face::NegZ), ("east", Face::PosX)] {
        let part = |part| id(&registry, facing, part);
        for (own, face, other) in [
            (0, toward, 1),
            (1, toward.opposite(), 0),
            (1, Face::PosY, 2),
            (2, Face::NegY, 1),
        ] {
            assert_eq!(registry.part_across(part(own), face), Some(part(other)));
            let held = |id| registry.held_by(part(own), face, Cell::single(id));
            assert!(held(part(other)));
            // Another part, the same one turned, or nothing.
            assert!(!held(part(own)));
            let turned = if facing == "north" { "east" } else { "north" };
            assert!(!held(id(&registry, turned, other)));
            assert!(!held(BlockId::AIR));
        }
        assert_eq!(registry.held_faces(part(0)), 1 << toward as u8);
        assert_eq!(
            registry.held_faces(part(1)),
            1 << toward.opposite() as u8 | 1 << Face::PosY as u8
        );
        // Nothing holds it by its other faces.
        assert!(registry.held_by(part(0), Face::PosY, Cell::single(BlockId::AIR)));
    }
    assert_eq!(registry.held_faces(BlockId::AIR), 0);
}

/// A support another part of the block would give is given; the others are still needed.
#[test]
fn a_part_stands_on_the_parts_of_its_block() {
    let mut stands = bed();
    let floor = StateShapes {
        needs: Some(Need {
            face: Face::NegY,
            area: FaceSupport::Full,
        }),
        ..StateShapes::of_flags(true, true, false)
    };
    stands.shapes = vec![floor; 6];
    let registry = with(stands).unwrap();
    let part = |part| id(&registry, "north", part);
    let floor = 1 << Face::NegY as u8;
    for own in [0, 1] {
        assert!(registry.required_support(part(own)).is_some());
        assert_ne!(registry.held_faces(part(own)) & floor, 0);
        assert!(!registry.held_by(part(own), Face::NegY, Cell::single(BlockId::AIR)));
    }
    assert_eq!(registry.required_support(part(2)), None);
    assert!(registry.held_by(part(2), Face::NegY, Cell::single(part(1))));
}

/// What a hostile snapshot could declare is refused, never looked up.
#[test]
fn cells_that_make_no_block_are_refused() {
    let refused = |change: &dyn Fn(&mut BlockTypeDef)| {
        let mut bad = bed();
        change(&mut bad);
        matches!(
            with(bad),
            Err(RegistryError::Type(TypeError::BadMultiCell(_)))
        )
    };
    let cells = |change: &dyn Fn(&mut MultiCell)| {
        refused(&|bed: &mut BlockTypeDef| change(bed.multi_cell.as_mut().unwrap()))
    };
    // Not one a state, too far, two parts in one cell, the first elsewhere, one touching none.
    assert!(cells(&|parts| {
        parts.cells.pop();
    }));
    assert!(cells(&|parts| parts.cells[1] = [0, 0, -9]));
    assert!(cells(&|parts| parts.cells[1] = [0, 0, i8::MIN]));
    assert!(cells(&|parts| parts.cells[2] = [0, 0, -1]));
    assert!(cells(&|parts| parts.cells[2] = [0, 0, 0]));
    assert!(cells(&|parts| parts.cells[3] = [0, 1, 0]));
    assert!(cells(&|parts| parts.cells[2] = [0, 2, -1]));
    assert!(cells(&|parts| parts.cells[5] = [2, 1, 0]));
    // Anchors: none, no part, twice the same.
    assert!(cells(&|parts| parts.anchors.clear()));
    assert!(cells(&|parts| parts.anchors.push(3)));
    assert!(cells(&|parts| parts.anchors.push(0)));
    // No such property, its values something else, or a default that is no first part.
    assert!(refused(&|bed| bed.properties[1].name = "piece".to_owned()));
    assert!(refused(&|bed| bed.properties[1].values[2] = "3".to_owned()));
    assert!(refused(&|bed| bed.default = vec![0, 1]));
    // A block that shares its cells, or a fluid.
    assert!(refused(&|bed| bed.corners =
        vec![
            std::array::from_fn(|_| crate::shape::CornerShapes {
                collision: crate::shape::Shape::EMPTY,
                selection: crate::shape::Shape::EMPTY,
            });
            6
        ]));
}

/// Nothing a player does to a block makes one of its parts another.
#[test]
fn a_press_never_names_the_part() {
    let mut pressed = bed();
    pressed.interact = Some(crate::interact::Interact {
        property: 1,
        next: vec![Some(1), Some(2), None],
        faces: Vec::new(),
        sneaking: crate::interact::SneakPress::Refused,
    });
    assert!(matches!(
        with(pressed),
        Err(RegistryError::Type(TypeError::BadInteract(_)))
    ));
}

/// A block of the most parts there may be, in a line, then one more.
#[test]
fn a_block_has_sixteen_cells_at_most() {
    let long = |parts: i8| {
        let numbers: Vec<String> = (0..parts).map(|part| part.to_string()).collect();
        BlockTypeDef {
            name: NAME.to_owned(),
            properties: vec![PropertyDef {
                name: PART.to_owned(),
                values: numbers,
            }],
            default: vec![0],
            multi_cell: Some(MultiCell {
                // Two columns side by side, up then down again.
                cells: (0..parts)
                    .map(|part| {
                        if part < 8 {
                            [0, part, 0]
                        } else {
                            [1, 15 - part, 0]
                        }
                    })
                    .collect(),
                anchors: vec![0],
                replaces: false,
            }),
            ..BlockTypeDef::default()
        }
    };
    let registry = with(long(16)).unwrap();
    let first = registry.id_of(&format!("{NAME}[part=0]")).unwrap();
    assert_eq!(
        registry
            .other_parts(first, BlockPos::new(0, 0, 0))
            .last()
            .unwrap()
            .0,
        BlockPos::new(1, 0, 0)
    );
    assert!(with(long(17)).is_err());
}
