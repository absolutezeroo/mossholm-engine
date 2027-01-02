//! The outlines and the panel's text, from a chunk merged by hand.

use game_voxel::mesher::{MergedFace, Side, Stop};
use game_voxel::{BlockId, BlockPos, Face};

use super::*;
use crate::debug::overlay::OverlayState;
use crate::debug_options::shown::{Shown, When};

const BLOCK: BlockId = BlockId(7);
const CHUNK: ChunkPos = ChunkPos::new(0, -1, 2);

/// The top of three blocks by two, which another picture stops to the east over one block, and light over the other.
fn merged() -> MergedFaces {
    let side = |toward, stop, ends, is_again| Side {
        toward,
        stop,
        ends,
        beyond: (!matches!(stop, Stop::Nothing | Stop::Chunk)).then_some(BlockId(9)),
        is_again,
    };
    MergedFaces {
        cubes: vec![MergedFace {
            face: Face::PosY,
            cell: [0, 4, 0],
            block: BLOCK,
            span: [3, 1, 2],
            sides: vec![
                side(Face::NegX, Stop::Chunk, [[0, 5, 0], [0, 5, 2]], false),
                side(Face::PosX, Stop::Look, [[3, 5, 0], [3, 5, 1]], false),
                side(Face::PosX, Stop::Light, [[3, 5, 1], [3, 5, 2]], false),
                side(Face::NegZ, Stop::Chunk, [[0, 5, 0], [3, 5, 0]], false),
                side(Face::PosZ, Stop::Cut, [[0, 5, 2], [3, 5, 2]], true),
            ],
        }],
        others: vec![[[0.0; 3], [1.0, 0.0, 0.0], [1.0, 0.5, 0.0], [0.0, 0.5, 0.0]]],
    }
}

#[test]
fn the_nearest_chunks_come_first() {
    let all = around(CHUNK, 1);
    assert_eq!(all.len(), 27);
    assert_eq!(all[0], CHUNK);
    assert!(all.contains(&ChunkPos::new(1, 0, 3)));
    assert_eq!(around(CHUNK, 0), [CHUNK]);
}

/// A line a side, but for the one that the face past it draws; the shapes have theirs all around.
#[test]
fn every_side_is_drawn_once_in_the_colour_of_what_stops_it() {
    let colors = DebugSettings::default().merge_colors;
    let lines = outlines(&merged(), &colors);
    let drawn = lines.buffer();
    let look = [Vec3::new(3.0, 5.0, 0.0), Vec3::new(3.0, 5.0, 1.0)];
    let at = (drawn.list_positions.as_chunks::<2>().0.iter())
        .position(|ends| *ends == look)
        .expect("the side toward the other picture");
    assert_eq!(drawn.list_positions.len(), 2 * 4);
    assert_eq!(
        drawn.list_colors[2 * at],
        LinearRgba::from(colors.of(Stop::Look))
    );
    assert!(!drawn.strip_positions.is_empty(), "the shape");
}

#[test]
fn every_reason_has_a_colour_of_its_own() {
    let colors = DebugSettings::default().merge_colors;
    for (i, stop) in Stop::ALL.into_iter().enumerate() {
        for other in Stop::ALL.into_iter().skip(i + 1) {
            assert_ne!(colors.of(stop), colors.of(other), "{stop:?} {other:?}");
            assert_ne!(colors.name(stop), colors.name(other), "{stop:?} {other:?}");
        }
        assert_ne!(colors.of(stop), colors.unexplained);
    }
}

#[test]
fn the_panel_says_what_stops_the_chunk_and_the_face() {
    let faces = merged();
    let colors = DebugSettings::default().merge_colors;
    let whole = ChunkMerging::of(CHUNK, &faces);
    assert_eq!((whole.faces, whole.quads, whole.others), (6, 1, 1));
    // The world place of the cell [2, 4, 1] of the chunk.
    let block = BlockPos::new(2, -28, 65);
    let found = FaceMerging::at(block, &faces, None);
    let [aimed] = &found[..] else {
        panic!("one face");
    };
    assert_eq!((aimed.from, aimed.span), ([0, -28, 64], [3, 1, 2]));
    assert!(FaceMerging::at(BlockPos::new(3, -28, 65), &faces, None).is_empty());

    let text = report_lines(Some(&whole), Some(aimed), &colors).join("\n");
    assert!(text.contains("Merged faces of chunk 0 -1 2"), "{text}");
    assert!(text.contains("6 faces in 1 quads, 6.0 each"), "{text}");
    let east = "  east (+X)   1 another picture (?), 1 light (?)";
    assert!(text.contains(east), "{text}");
    let none = report_lines(None, None, &colors);
    assert_eq!(none.len(), 1);
}

/// What an agent reads is what the panel says.
#[test]
fn a_report_is_told_in_the_same_words() {
    let whole = ChunkMerging::of(CHUNK, &merged());
    let told = ron::to_string(&whole).unwrap();
    assert!(told.contains("another picture"), "{told}");
}

fn app() -> App {
    let mut app = App::new();
    app.init_resource::<DebugSettings>()
        .init_resource::<Shown>()
        .init_resource::<OverlayState>()
        .init_resource::<MergingView>()
        .init_resource::<Assets<GizmoAsset>>()
        .add_systems(Update, outline);
    app
}

fn drawn(app: &mut App) -> Vec<(ChunkPos, Version)> {
    app.update();
    let world = app.world_mut();
    let mut all = world.query::<&Outlines>();
    all.iter(world).map(|one| (one.0, one.1)).collect()
}

/// A chunk has its lines once, others when it is meshed again, and none once nobody looks.
#[test]
fn the_lines_follow_the_chunk_and_what_the_player_wants() {
    let mut app = app();
    let know = |app: &mut App, version: Version| {
        let mut view = app.world_mut().resource_mut::<MergingView>();
        view.known.insert(CHUNK, (version, merged()));
    };
    let want = |app: &mut App, when: When| {
        app.world_mut().resource_mut::<Shown>().merged_faces = when;
    };
    know(&mut app, [1, 0, 0, 0]);
    assert_eq!(drawn(&mut app), []);
    want(&mut app, When::Always);
    assert_eq!(drawn(&mut app), [(CHUNK, [1, 0, 0, 0])]);
    assert_eq!(drawn(&mut app), [(CHUNK, [1, 0, 0, 0])], "not twice");
    know(&mut app, [2, 0, 0, 0]);
    assert_eq!(drawn(&mut app), [(CHUNK, [2, 0, 0, 0])]);
    // A session is left.
    *app.world_mut().resource_mut::<MergingView>() = MergingView::default();
    assert_eq!(drawn(&mut app), []);
    know(&mut app, [3, 0, 0, 0]);
    assert_eq!(drawn(&mut app).len(), 1);
    want(&mut app, When::Never);
    assert_eq!(drawn(&mut app), []);
}
