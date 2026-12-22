//! A registry with fluids, for this crate's tests: air, a full cube, a passable block and a
//! full solid block that both declare `holds_fluid`, a capped fluid, a glowing one and an opaque
//! bottom half that declares `holds_fluid`.

use crate::chunk::storage::BlockId;
use crate::fluid::{FLUID_FALLING, FLUID_LEVEL, FluidMotion};
use crate::light::Emission;
use crate::registry::{AIR_NAME, BlockDef, BlockFlags, BlockRegistry, BlockTypeDef, PropertyDef};
use crate::shape::{Box16, Shape, StateShapes};
use crate::spatial::raycast::Face;

/// A full opaque cube.
pub(crate) const CUBE: BlockId = BlockId(1);
/// A passable block (no collision) that holds fluid.
pub(crate) const PASSABLE: BlockId = BlockId(2);
/// A full solid block that declares `holds_fluid`: its full collision still keeps fluid out.
pub(crate) const FULL_HOLDER: BlockId = BlockId(3);
/// The source state of the capped fluid (sky cap 12); its 16 states follow.
pub(crate) const CAPPED: BlockId = BlockId(4);
/// The source state of the glowing fluid (level 15 light); its 16 states follow.
pub(crate) const GLOWING: BlockId = BlockId(20);
/// An opaque block filling the bottom half of its cell, that holds fluid.
pub(crate) const HALF: BlockId = BlockId(36);
/// The capped fluid's sky cap.
pub(crate) const CAP: u8 = 12;

/// The registry: ids as the constants above.
pub(crate) fn registry() -> BlockRegistry {
    let def = |name: String, flags: BlockFlags| BlockDef {
        name,
        flags,
        color: [0; 3],
    };
    let plain = |name: &str, holds_fluid: bool| BlockTypeDef {
        name: name.to_owned(),
        holds_fluid,
        ..BlockTypeDef::default()
    };
    let fluid = |name: &str| BlockTypeDef {
        name: name.to_owned(),
        properties: vec![
            PropertyDef {
                name: FLUID_FALLING.to_owned(),
                values: vec!["false".to_owned(), "true".to_owned()],
            },
            PropertyDef {
                name: FLUID_LEVEL.to_owned(),
                values: (0..8).map(|level| level.to_string()).collect(),
            },
        ],
        default: vec![0, 0],
        fluid: Some(FluidMotion {
            half_life_ms: 100,
            sprint_half_life_ms: 100,
            ..FluidMotion::default()
        }),
        ..BlockTypeDef::default()
    };
    let mut defs = vec![
        def(AIR_NAME.to_owned(), BlockFlags::default()),
        def(
            "t:cube".to_owned(),
            BlockFlags(BlockFlags::SOLID.0 | BlockFlags::OPAQUE.0),
        ),
        def("t:passable".to_owned(), BlockFlags::default()),
        def("t:full_holder".to_owned(), BlockFlags::SOLID),
    ];
    for name in ["t:capped", "t:glowing"] {
        for falling in [false, true] {
            for level in 0..8 {
                defs.push(def(
                    format!("{name}[{FLUID_FALLING}={falling},{FLUID_LEVEL}={level}]"),
                    BlockFlags::LIQUID,
                ));
            }
        }
    }
    defs.push(def(
        "t:half".to_owned(),
        BlockFlags(BlockFlags::SOLID.0 | BlockFlags::OPAQUE.0),
    ));
    let boxes = vec![Box16 {
        min: [0; 3],
        max: [16, 8, 16],
    }];
    let (Ok(selection), Ok(collision)) = (Shape::selection(boxes.clone()), Shape::collision(boxes))
    else {
        unreachable!("half a cell is a shape");
    };
    let half = StateShapes {
        support: Face::ALL.map(|face| selection.face_support(face)),
        occludes: 1 << Face::NegY as u8,
        collision,
        selection,
        needs: None,
    };
    let glow = Emission::new(15, 15, 15).unwrap_or(Emission::NONE);
    let types = vec![
        plain(AIR_NAME, false),
        plain("t:cube", false),
        plain("t:passable", true),
        plain("t:full_holder", true),
        BlockTypeDef {
            sky_cap: Some(CAP),
            ..fluid("t:capped")
        },
        BlockTypeDef {
            light: vec![glow; 16],
            ..fluid("t:glowing")
        },
        BlockTypeDef {
            shapes: vec![half],
            ..plain("t:half", true)
        },
    ];
    let Ok(registry) = BlockRegistry::with_types(defs, types) else {
        unreachable!("the test registry is valid");
    };
    registry
}
