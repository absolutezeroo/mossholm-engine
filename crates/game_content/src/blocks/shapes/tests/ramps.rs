//! Ramps from a block's file: the way each state rises, what it offers, the snapshot, and the refusals.

use game_voxel::{
    Face,
    shape::{CellTurn, FaceSupport},
};

use super::*;

const RAMP: &str = "(color: (1, 2, 3), components: [orientable(family: horizontal), \
    shape(collision: ramp(from: 0, to: 16))])";

/// It rises from its front to its back, in every state, for what stops and what is aimed at.
#[test]
fn a_ramp_rises_to_the_back_of_its_block() {
    let registry = load("ramp", RAMP).unwrap();
    for (facing, back) in [
        ("north", Face::PosZ),
        ("east", Face::NegX),
        ("south", Face::NegZ),
        ("west", Face::PosX),
    ] {
        let state = id(&registry, &format!("mossholm:ramp[facing={facing}]"));
        let ramp = registry.collision(state).ramp().unwrap();
        assert_eq!((ramp.toward(), ramp.heights()), (back, (0, 16)), "{facing}");
        assert_eq!(registry.selection(state).ramp(), Some(ramp), "{facing}");
        assert!(registry.is(state, BlockFlags::SOLID), "{facing}");
        // Its high side and its bottom are whole; nothing stands on it.
        let offered = |face| registry.support_offered(state, face);
        assert_eq!(offered(back), FaceSupport::Full, "{facing}");
        assert_eq!(offered(Face::NegY), FaceSupport::Full, "{facing}");
        assert_eq!(offered(Face::PosY), FaceSupport::None, "{facing}");
        assert!(!registry.occludes(state, Face::PosY), "{facing}");
    }
}

/// What a client rebuilds from the snapshot is the server's.
#[test]
fn a_ramp_goes_through_the_snapshot() {
    let registry = load("ramp", RAMP).unwrap();
    let state = id(&registry, "mossholm:ramp[facing=west]");
    let shape = registry.collision(state);
    let boxes = Shape::collision(shape.boxes().to_vec()).unwrap();
    assert_eq!(&boxes.cut(shape.ramp_code()).unwrap(), shape);
}

#[test]
fn a_ramp_that_cannot_be_is_refused() {
    let ramp = |more: &str, heights: &str| {
        format!("(color: (1, 2, 3), components: [{more}shape(collision: ramp({heights}))])")
    };
    for heights in ["from: 8, to: 8", "from: 9, to: 4", "from: 0, to: 17"] {
        assert_has(
            &errors("bad", &ramp("", heights)),
            "a ramp rises to a side of its cell",
        );
    }
    // Hung upside down, or laid.
    assert_has(
        &errors(
            "hung",
            &ramp("orientable(family: horizontal), half, ", "from: 0, to: 16"),
        ),
        "a ramp or a collision box rising past the cell cannot turn with this state",
    );
    // No half of a cell, no corner.
    for more in ["half_cell, ", "orientable(family: horizontal), corners, "] {
        assert!(
            !errors("joined", &ramp(more, "from: 0, to: 8")).is_empty(),
            "{more}"
        );
    }
    assert!(
        Shape::rising(Face::PosZ, 0, 16)
            .unwrap()
            .turned(CellTurn::FLIP_Y)
            .is_none()
    );
}
