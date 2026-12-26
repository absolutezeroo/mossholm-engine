//! The fall's meshes and turn.

use super::*;

fn looks(registry: &BlockRegistry) -> BlockAppearances {
    game_content::appearance::parse_appearances(&[game_content::test_support::game_looks()])
        .unwrap()
        .resolve(registry)
        .blocks
}

/// A trunk and its leaves: the bark in the opaque mesh, the leaves in the cutout one, nothing
/// turned at random, every vertex inside its 32³ box; a structure taller than a box is cut
/// into two pieces, the second one box higher.
#[test]
fn a_fall_is_meshed_in_boxes_without_random_turns() {
    let registry = game_content::test_support::shipped_registry();
    let appearances = looks(&registry);
    let id = |key: &str| registry.id_of(key).unwrap();
    let (trunk, leaf) = (
        id("mossholm_survival:oak_branch[radius=8]"),
        id("mossholm_survival:oak_leaves[placed=false]"),
    );
    let mut cells: Vec<(BlockPos, Cell)> = (1..=40)
        .map(|y| (BlockPos::new(-5, y, 7), Cell::single(trunk)))
        .collect();
    cells.push((BlockPos::new(-4, 40, 7), Cell::single(leaf)));
    let pieces = fall_meshes(&cells, &registry, &appearances, [0, 0, 0, 15], false);
    assert_eq!(pieces.len(), 2);
    assert_eq!(pieces[0].origin, BlockPos::new(-5, 1, 7));
    assert_eq!(pieces[1].origin, BlockPos::new(-5, 33, 7));
    assert!(!pieces[0].opaque.is_empty() && pieces[0].cutout.is_empty());
    assert!(!pieces[1].cutout.is_empty(), "the leaf is in the upper box");
    for piece in &pieces {
        for mesh in [&piece.opaque, &piece.cutout] {
            assert!(
                mesh.textures
                    .iter()
                    .all(|t| !t.flags.contains(FaceFlags::RANDOM_ROTATION))
            );
            assert!(
                mesh.positions
                    .iter()
                    .flatten()
                    .all(|&c| (0.0..=32.0).contains(&c))
            );
        }
    }
    assert!(fall_meshes(&[], &registry, &appearances, [0; 4], false).is_empty());
}

/// A block drawn blended is in the copy, blended: a step of blocks pushed would else hide it
/// while it moves.
#[test]
fn a_translucent_block_is_copied() {
    let registry = game_content::test_support::shipped_registry();
    let appearances = looks(&registry);
    let slime = registry.id_of("mossholm_survival:slime_block").unwrap();
    let cells = [(BlockPos::new(3, 4, 5), Cell::single(slime))];
    let pieces = fall_meshes(&cells, &registry, &appearances, [0, 0, 0, 15], false);
    assert_eq!(pieces.len(), 1);
    let piece = &pieces[0];
    assert!(piece.opaque.is_empty() && piece.cutout.is_empty());
    assert_eq!(piece.translucent.indices.len(), 6 * 6, "its fronts alone");
    // Its core goes on moving in it (ADR 0059).
    assert_eq!(piece.moving.len(), 1);
    assert_eq!(piece.moving[0].block, slime);
}

/// Two half blocks of one cell go together: both are in the copy.
#[test]
fn a_mixed_cell_is_meshed_with_both_its_blocks() {
    let registry = game_content::test_support::shipped_registry();
    let appearances = looks(&registry);
    let id = |key: &str| registry.id_of(key).unwrap();
    let cell = Cell {
        first: id("mossholm_survival:cobblestone_slab[half_cell=bottom]"),
        second: id("mossholm_survival:oak_planks_slab[half_cell=top]"),
    };
    let faces = |cell: Cell| {
        let cells = [(BlockPos::new(0, 0, 0), cell)];
        let pieces = fall_meshes(&cells, &registry, &appearances, [0, 0, 0, 15], false);
        let layers: std::collections::BTreeSet<_> = pieces[0]
            .opaque
            .textures
            .iter()
            .map(|texture| texture.layer)
            .collect();
        layers.len()
    };
    assert!(faces(cell) > faces(Cell::single(cell.first)));
}

/// The shipped leaves turn their textures at random where they stand: the copy strips it.
#[test]
fn the_random_turns_a_standing_block_has_are_stripped() {
    let registry = game_content::test_support::shipped_registry();
    let appearances = looks(&registry);
    let leaf = registry
        .id_of("mossholm_survival:oak_leaves[placed=false]")
        .unwrap();
    let standing = appearances.get(leaf);
    assert!(
        standing
            .faces
            .iter()
            .any(|face| face.flags.contains(FaceFlags::RANDOM_ROTATION))
            || !standing.random_rotation.is_empty(),
        "the shipped leaves are turned at random"
    );
    let pieces = fall_meshes(
        &[(BlockPos::new(0, 0, 0), Cell::single(leaf))],
        &registry,
        &appearances,
        [0, 0, 0, 15],
        false,
    );
    assert!(
        pieces[0]
            .cutout
            .textures
            .iter()
            .all(|t| !t.flags.contains(FaceFlags::RANDOM_ROTATION))
    );
}

/// A quarter turn toward the side, faster at the end: the top of a column ends lying on that
/// side; halfway through the time, a quarter of the way down; a vertical side turns nothing.
#[test]
fn a_fall_turns_toward_its_side_with_a_falls_pull() {
    for (toward, side) in [
        (Face::PosX, Vec3::X),
        (Face::NegX, Vec3::NEG_X),
        (Face::PosZ, Vec3::Z),
        (Face::NegZ, Vec3::NEG_Z),
    ] {
        assert!(fall_rotation(toward, 0.0).abs_diff_eq(Quat::IDENTITY, 1e-6));
        let down = fall_rotation(toward, 1.0) * Vec3::Y;
        assert!(down.abs_diff_eq(side, 1e-5), "{toward:?}: {down}");
        let half = fall_rotation(toward, 0.5) * Vec3::Y;
        let angle = half.angle_between(Vec3::Y);
        assert!(
            (angle - FRAC_PI_2 / 4.0).abs() < 1e-4,
            "{toward:?}: {angle}"
        );
        assert!(fall_rotation(toward, 3.0).abs_diff_eq(fall_rotation(toward, 1.0), 1e-6));
    }
    assert_eq!(fall_rotation(Face::PosY, 0.7), Quat::IDENTITY);
}

/// The work a fall makes is bounded whatever the server sends: cells scattered over many
/// boxes mesh at most `MAX_FALL_BOXES` of them.
#[test]
fn a_scattered_fall_meshes_a_bounded_number_of_boxes() {
    let registry = game_content::test_support::shipped_registry();
    let appearances = looks(&registry);
    let stone = registry.id_of("mossholm_survival:stone").unwrap();
    let cells: Vec<(BlockPos, Cell)> = (0..40)
        .map(|i| (BlockPos::new(i * 40, 0, 0), Cell::single(stone)))
        .collect();
    let pieces = fall_meshes(&cells, &registry, &appearances, [0, 0, 0, 15], false);
    assert_eq!(pieces.len(), MAX_FALL_BOXES);
}

/// Failed before: the frame that took the fall meshed it, up to 16 meshes on the main
/// thread. It now starts a task, and the fall shows, and begins to turn, once meshed.
#[test]
fn a_fall_is_meshed_off_the_frame_and_starts_when_it_shows() {
    let registry = game_content::test_support::shipped_registry();
    let trunk = registry
        .id_of("mossholm_survival:oak_branch[radius=8]")
        .unwrap();
    let appearances = looks(&registry);
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::state::app::StatesPlugin))
        .init_state::<crate::app_state::AppState>()
        .init_resource::<Assets<Mesh>>()
        .init_resource::<TerrainLight>()
        .init_resource::<MeshingSettings>()
        .init_resource::<columns::Drops>()
        .init_resource::<crate::terrain::light::LightWorker>()
        .insert_resource(Blocks(registry))
        .insert_resource(Appearances::new(appearances))
        .insert_resource(ChunkMaterial(Handle::default()))
        .add_plugins(plugin)
        .add_systems(
            Update,
            (
                (start_falls, count_shown, show_falls).chain(),
                animate_falls,
            )
                .chain(),
        )
        .init_resource::<ShownInTheFrame>();
    let cut = BlockPos::new(3, 10, -7);
    app.world_mut().write_message(StructureFell {
        cut,
        toward: Face::PosX,
        seed: 0,
        cells: (10..50)
            .map(|y| (BlockPos::new(3, y, -7), Cell::single(trunk)))
            .collect(),
    });
    app.update();
    assert_eq!(
        app.world().resource::<ShownInTheFrame>().0,
        0,
        "meshed by the system that takes the fall"
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    let mut falling = app.world_mut().query::<(&Falling, &Transform, &Children)>();
    while falling.iter(app.world()).next().is_none() {
        assert!(std::time::Instant::now() < deadline, "never meshed");
        std::thread::sleep(Duration::from_millis(1));
        app.update();
    }
    let started = app.world().resource::<Time>().elapsed();
    let (fall, at, pieces) = falling.single(app.world()).unwrap();
    assert_eq!(fall.started, started, "it starts when it shows");
    assert_eq!(at.translation, Vec3::new(3.5, 10.0, -6.5));
    assert_eq!(pieces.len(), 2, "two boxes of an opaque block");
    assert_eq!(app.world().resource::<Assets<Mesh>>().len(), 2);
    let mut meshing = app.world_mut().query::<&FallMeshing>();
    assert_eq!(meshing.iter(app.world()).count(), 0);
}

/// The meshes in the scene once [`start_falls`] ran, before [`show_falls`].
#[derive(Resource, Default)]
struct ShownInTheFrame(usize);

fn count_shown(meshes: Res<'_, Assets<Mesh>>, mut shown: ResMut<'_, ShownInTheFrame>) {
    shown.0 = meshes.len();
}

/// A block that is its model alone falls with the others, and is a piece of its own when alone.
#[test]
fn a_model_falls_with_its_block() {
    let registry = game_content::test_support::shipped_registry();
    let appearances = looks(&registry);
    let web = registry.id_of("mossholm_survival:cobweb").unwrap();
    let cells = [(BlockPos::new(3, 4, 5), Cell::single(web))];
    let pieces = fall_meshes(&cells, &registry, &appearances, [0, 0, 0, 15], false);
    let [piece] = &pieces[..] else {
        panic!("one piece: {}", pieces.len());
    };
    assert!(piece.opaque.is_empty() && piece.cutout.is_empty());
    assert_eq!(piece.models.quads, 2);
    let meshed = pieces.into_iter().next().unwrap().meshed(&appearances);
    assert!(meshed.models.is_some() && meshed.cutout.is_none());
}
