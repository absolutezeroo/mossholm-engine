//! The traced resolver (owner's audit V3, D12 O02-a): the trace tells which rule decided,
//! and never changes the decision.

use proptest::prelude::*;

use super::*;
use crate::{Obstruction, PlaceBranch, PlaceStep, PlaceTrace, resolve_place_traced};

impl Scene {
    /// [`Scene::place`] traced: the result and every step.
    fn place_traced(
        &self,
        against: BlockPos,
        face: Face,
        block: &str,
        hit: [u8; 3],
        players: &[Aabb],
    ) -> (Result<Resolution, EditError>, Vec<PlaceStep>) {
        let aim = PlaceAim {
            hit,
            yaw: 0,
            pitch: 0,
            sneak: false,
        };
        let mut trace = PlaceTrace::default();
        let result = resolve_place_traced(
            &self.world,
            &self.registry,
            against,
            face,
            self.id(block),
            &aim,
            players,
            &mut trace,
        );
        (result, trace.steps)
    }

    fn cell(&self, key: &str) -> Cell {
        Cell::single(self.id(key))
    }
}

const FLOOR: BlockPos = BlockPos::new(1, 0, 1);
const ON_TOP: [u8; 3] = [128, 255, 128];

/// Full support: every step, in order, from the aimed stone to the free cell above it.
#[test]
fn a_flower_on_stone_is_traced_step_by_step() {
    let scene = Scene::new();
    let (result, steps) = scene.place_traced(FLOOR, Face::PosY, "mossholm:flower", ON_TOP, &[]);
    let above = BlockPos::new(1, 1, 1);
    assert_eq!(result, scene.placed(above, "mossholm:flower"));
    assert_eq!(
        steps,
        [
            PlaceStep::Aimed {
                pos: FLOOR,
                cell: scene.cell("mossholm:stone"),
            },
            PlaceStep::Hit { on_selection: true },
            PlaceStep::Incoming {
                state: scene.id("mossholm:flower"),
            },
            PlaceStep::Against { solid: true },
            PlaceStep::Beside {
                pos: above,
                cell: Cell::single(BlockId::AIR),
            },
            PlaceStep::Destination {
                branch: PlaceBranch::Beside,
                pos: above,
                before: Cell::single(BlockId::AIR),
            },
            PlaceStep::Support {
                needs: Face::NegY,
                across: FLOOR,
                neighbour: scene.cell("mossholm:stone"),
                stands: true,
            },
            PlaceStep::Players(Obstruction::Free),
        ]
    );
}

/// Insufficient support: a flower on a bottom slab's top (the slab is `SOLID`, but its top
/// at half height offers nothing) is refused by the support step, which names the slab.
#[test]
fn a_flower_on_a_bottom_slab_is_refused_by_its_support() {
    let mut scene = Scene::new();
    scene.set(SLAB_AT, "mossholm:stone_slab[half_cell=bottom]");
    let (result, steps) =
        scene.place_traced(SLAB_AT, Face::PosY, "mossholm:flower", ON_HALF_TOP, &[]);
    assert_eq!(result, Err(EditError::NoSupport));
    assert_eq!(
        steps.last(),
        Some(&PlaceStep::Support {
            needs: Face::NegY,
            across: SLAB_AT,
            neighbour: scene.cell("mossholm:stone_slab[half_cell=bottom]"),
            stands: false,
        })
    );
}

/// The two `NoSupport` rules are told apart: beside a block that is not solid, the refusal is
/// the `Against` step, before any destination.
#[test]
fn nothing_to_place_against_is_its_own_step() {
    let mut scene = Scene::new();
    scene.set(SLAB_AT, "mossholm:post");
    let (result, steps) =
        scene.place_traced(SLAB_AT, Face::PosX, "mossholm:stone", [255, 128, 128], &[]);
    assert_eq!(result, Err(EditError::NoSupport));
    assert_eq!(steps.last(), Some(&PlaceStep::Against { solid: false }));
    assert!(
        !steps
            .iter()
            .any(|step| matches!(step, PlaceStep::Destination { .. }))
    );
}

/// An occupied cell beside: the `Beside` step names the cell read, and decides.
#[test]
fn an_occupied_cell_beside_is_named() {
    let mut scene = Scene::new();
    let beside = BlockPos::new(1, 0, 2);
    let (result, steps) =
        scene.place_traced(FLOOR, Face::PosZ, "mossholm:stone", [128, 128, 255], &[]);
    assert_eq!(result, Err(EditError::Occupied));
    let expected = PlaceStep::Beside {
        pos: beside,
        cell: scene.cell("mossholm:stone"),
    };
    assert_eq!(PlaceTrace::deciding(&steps), Some(&expected));
    // A passing last step decides nothing: a placement into an unloaded cell beside.
    scene
        .world
        .remove_chunk(game_voxel::ChunkPos::new(0, 0, -1));
    let (result, steps) = scene.place_traced(
        BlockPos::new(1, 0, 0),
        Face::NegZ,
        "mossholm:stone",
        [128, 128, 0],
        &[],
    );
    assert!(matches!(result, Err(EditError::NotLoaded(_))), "{result:?}");
    assert_eq!(steps.last(), Some(&PlaceStep::Against { solid: true }));
    assert_eq!(PlaceTrace::deciding(&steps), None);
}

/// A cell changed between the click and the decision: the hit step says the aim is no longer
/// on the aimed block, and nothing is looked at past it.
#[test]
fn a_slab_completed_meanwhile_is_refused_at_the_hit() {
    let mut scene = Scene::new();
    scene.set(SLAB_AT, "mossholm:stone_slab[half_cell=double]");
    let (result, steps) =
        scene.place_traced(SLAB_AT, Face::PosY, "mossholm:stone_slab", ON_HALF_TOP, &[]);
    assert_eq!(result, Err(EditError::TargetChanged));
    assert_eq!(
        steps,
        [
            PlaceStep::Aimed {
                pos: SLAB_AT,
                cell: scene.cell("mossholm:stone_slab[half_cell=double]"),
            },
            PlaceStep::Hit {
                on_selection: false
            },
        ]
    );
}

/// The completion branch, and a player in the state written.
#[test]
fn branches_and_players_are_named() {
    let mut scene = Scene::new();
    scene.set(SLAB_AT, "mossholm:stone_slab[half_cell=bottom]");
    let (result, steps) =
        scene.place_traced(SLAB_AT, Face::PosY, "mossholm:stone_slab", ON_HALF_TOP, &[]);
    assert_eq!(
        result,
        scene.placed(SLAB_AT, "mossholm:stone_slab[half_cell=double]")
    );
    assert!(steps.contains(&PlaceStep::Destination {
        branch: PlaceBranch::CompleteAimed,
        pos: SLAB_AT,
        before: scene.cell("mossholm:stone_slab[half_cell=bottom]"),
    }));
    // A player standing in the free half: the double slab's collision holds it.
    let inside = player([1.5, 1.6, 1.5]);
    let (result, steps) = scene.place_traced(
        SLAB_AT,
        Face::PosY,
        "mossholm:stone_slab",
        ON_HALF_TOP,
        &[inside],
    );
    assert_eq!(result, Err(EditError::ObstructedByPlayer));
    assert_eq!(
        steps.last(),
        Some(&PlaceStep::Players(Obstruction::WrittenState))
    );
}

/// The blocks a random scene is made of.
const KEYS: [&str; 8] = [
    "mossholm:air",
    "mossholm:stone",
    "mossholm:stone_slab[half_cell=bottom]",
    "mossholm:stone_slab[half_cell=top]",
    "mossholm:oak_slab[half_cell=bottom]",
    "mossholm:plant",
    "mossholm:flower",
    "mossholm:post",
];

/// The blocks a random placement names (default states).
const PLACED: [&str; 5] = [
    "mossholm:stone",
    "mossholm:stone_slab",
    "mossholm:oak_slab",
    "mossholm:flower",
    "mossholm:plant",
];

proptest! {
    /// Whatever the scene, the traced resolver decides exactly as the untraced one, and its
    /// trace is consistent with the verdict: an accepted placement went through a destination
    /// equal to the cell written and ended free of players; a refusal by the support or the
    /// players is the trace's last step; never more than `MAX_PLACE_STEPS` steps.
    #[test]
    fn the_trace_never_changes_the_decision_and_matches_it(
        cells in proptest::collection::vec(0..KEYS.len(), 27),
        against in (0..3_i32, 1..4_i32, 0..3_i32),
        face in 0..6_usize,
        placed in 0..PLACED.len(),
        hit in proptest::array::uniform3(any::<u8>()),
        with_player in any::<bool>(),
    ) {
        let mut scene = Scene::new();
        for (i, &key) in cells.iter().enumerate() {
            let i = i32::try_from(i).unwrap();
            scene.set(BlockPos::new(i % 3, 1 + (i / 3) % 3, i / 9), KEYS[key]);
        }
        let against = BlockPos::new(against.0, against.1, against.2);
        let face = Face::ALL[face];
        let players = if with_player { vec![player([1.5, 1.0, 1.5])] } else { Vec::new() };
        let plain = scene.place(against, face, PLACED[placed], hit, &players);
        let (traced, steps) = scene.place_traced(against, face, PLACED[placed], hit, &players);
        prop_assert_eq!(&plain, &traced);
        prop_assert!(steps.len() <= crate::MAX_PLACE_STEPS);
        let trace = PlaceTrace { steps: steps.clone() };
        // Every refusal of a placement, and the step that names it (none for the rules without
        // a step of their own).
        let deciding = PlaceTrace::deciding(&steps).copied();
        match traced {
            Ok(resolution) => {
                prop_assert_eq!(trace.destination().map(|(_, pos, _)| pos), Some(resolution.pos));
                prop_assert_eq!(steps.last(), Some(&PlaceStep::Players(Obstruction::Free)));
                prop_assert_eq!(deciding, None);
            }
            Err(EditError::ObstructedByPlayer) => {
                let named = matches!(
                    deciding,
                    Some(PlaceStep::Players(Obstruction::WrittenState | Obstruction::Neighbour))
                );
                prop_assert!(named, "deciding step {:?}", deciding);
            }
            Err(EditError::NoSupport) => {
                let named = matches!(
                    deciding,
                    Some(
                        PlaceStep::Against { solid: false }
                            | PlaceStep::Support { stands: false, .. }
                    )
                );
                prop_assert!(named, "deciding step {:?}", deciding);
            }
            Err(EditError::TargetChanged) => {
                prop_assert_eq!(deciding, Some(PlaceStep::Hit { on_selection: false }));
            }
            Err(EditError::Occupied) => {
                let named = matches!(deciding, Some(PlaceStep::Beside { .. }));
                prop_assert!(named, "deciding step {:?}", deciding);
            }
            Err(
                EditError::NotLoaded(_)
                | EditError::OutOfWorld(_)
                | EditError::UnknownBlock(_)
                | EditError::NotPlaceable(_),
            ) => {
                prop_assert_eq!(deciding, None);
            }
            Err(other) => prop_assert!(false, "a placement never refuses with {:?}", other),
        }
    }
}
