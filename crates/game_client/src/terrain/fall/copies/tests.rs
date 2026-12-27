//! Copies that look the same share their meshes; what is kept is bounded, and forgotten when what
//! it was made from changes.

use std::time::Duration;

use bevy::ecs::system::RunSystemOnce;
use game_sim::Blocks;
use game_voxel::{BlockId, Face};

use super::super::columns::{Trip, Way};
use super::*;
use crate::terrain::chunks::{Appearances, ChunkMaterial, CutoutMaterial};

const DAY: Light = [0, 0, 0, 15];

fn app() -> App {
    let registry = game_content::test_support::shipped_registry();
    let looks =
        game_content::appearance::parse_appearances(&[game_content::test_support::game_looks()])
            .unwrap()
            .resolve(&registry)
            .blocks;
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<Assets<Mesh>>()
        .init_resource::<KeptCopies>()
        .insert_resource(Blocks(registry))
        .insert_resource(Appearances::new(looks))
        .insert_resource(ChunkMaterial(Handle::default()))
        .insert_resource(CutoutMaterial(Handle::default()));
    app
}

fn id(app: &App, key: &str) -> BlockId {
    app.world().resource::<Blocks>().0.id_of(key).unwrap()
}

/// A line of `length` blocks along x, from `at`.
fn line(at: BlockPos, length: i32, block: BlockId, light: Light) -> DropPiece {
    let cells = (0..length).map(|x| (BlockPos::new(at.x + x, at.y, at.z), Cell::single(block)));
    DropPiece {
        cells: cells.collect(),
        light,
        trip: Trip {
            way: Way::Side(Face::PosX),
            start: Duration::ZERO,
            duration: Duration::from_millis(100),
        },
        seen: Duration::ZERO,
    }
}

fn draw(app: &mut App, copies: Vec<DropPiece>, flat: bool) -> Vec<DrawnCopy> {
    let system = move |mut kept: ResMut<'_, KeptCopies>,
                       blocks: Res<'_, Blocks>,
                       mut pieces: PieceMeshes<'_>| {
        kept.draw(&copies, &blocks.0, flat, &mut pieces)
    };
    app.world_mut().run_system_once(system).unwrap()
}

fn meshes(app: &App) -> usize {
    app.world().resource::<Assets<Mesh>>().len()
}

fn kept(app: &App) -> usize {
    app.world().resource::<KeptCopies>().kept.len()
}

/// The same blocks elsewhere, in one frame or a later one: the same mesh, at its own place, with the
/// bounds the mesh itself no longer gives once it is on the card.
#[test]
fn copies_that_look_the_same_share_a_mesh() {
    let mut app = app();
    let stone = id(&app, "mossholm_survival:stone");
    let (here, there) = (BlockPos::new(3, 4, 5), BlockPos::new(-70, 12, 900));
    let of = |at| line(at, 2, stone, DAY);

    let first = draw(&mut app, vec![of(here), of(there)], false);
    assert_eq!(meshes(&app), 1);
    let [a, b] = &first[..] else {
        panic!("a mesh each: {}", first.len());
    };
    assert_eq!((a.number, b.number), (0, 1));
    assert_eq!(a.from, Vec3::new(3.0, 4.0, 5.0));
    assert_eq!(b.from, Vec3::new(-70.0, 12.0, 900.0));
    assert_eq!(a.drawn.mesh.0, b.drawn.mesh.0);

    let later = draw(&mut app, vec![of(there)], false);
    assert_eq!(meshes(&app), 1, "nothing meshed again");
    assert_eq!(later[0].drawn.mesh.0, a.drawn.mesh.0);
    let (bounds, _) = later[0].drawn.bounds.clone().unwrap();
    assert_eq!(bounds.center, Vec3A::new(1.0, 0.5, 0.5));
    assert_eq!(bounds.half_extents, Vec3A::new(1.0, 0.5, 0.5));
}

/// Whatever changes the picture makes another mesh: the blocks, how many, their light, a flat one.
/// A block whose place moves its look is meshed for each way it stands.
#[test]
fn copies_that_look_otherwise_do_not() {
    let mut app = app();
    let stone = id(&app, "mossholm_survival:stone");
    let planks = id(&app, "mossholm_survival:oak_planks");
    let at = BlockPos::new(3, 4, 5);
    draw(&mut app, vec![line(at, 2, stone, DAY)], false);
    for (copy, flat) in [
        (line(at, 2, planks, DAY), false),
        (line(at, 3, stone, DAY), false),
        (line(at, 2, stone, [0, 0, 0, 7]), false),
        (line(at, 2, stone, DAY), true),
    ] {
        let before = meshes(&app);
        draw(&mut app, vec![copy], flat);
        assert_eq!(meshes(&app), before + 1);
    }

    let looks = app.world().resource::<Appearances>().0.clone();
    let mut ids = (0..=u16::MAX).map(BlockId).take(looks.len());
    let of = |block, x| looks.moved(block, BlockPos::new(x, 0, 0));
    let astray = ids
        .find(|&block| (1..64).any(|x| of(block, x) != of(block, 0)))
        .expect("a shipped block stands by its position");
    let elsewhere = (1..64).find(|&x| of(astray, x) != of(astray, 0)).unwrap();
    let alike = |x| {
        let copy = line(BlockPos::new(x, 0, 0), 1, astray, DAY);
        CopyLook::of(&copy, BlockPos::new(x, 0, 0), false, &looks)
    };
    assert_ne!(alike(0), alike(elsewhere));
}

/// A server that moves ever other blocks: the last looks alone are kept, and none of a large copy.
#[test]
fn what_is_kept_is_bounded() {
    let mut app = app();
    let stone = id(&app, "mossholm_survival:stone");
    let at = BlockPos::new(0, 0, 0);
    // Told apart by their light.
    let copy = |number: usize| {
        let light = [number % 16, number / 16 % 16, number / 256, 15];
        line(at, 1, stone, light.map(|level| level as u8))
    };
    let last = MAX_KEPT + 40;
    for number in 0..=last {
        let drawn = draw(&mut app, vec![copy(number), copy(0)], false);
        assert_eq!(drawn.len(), 2);
        assert!(kept(&app) <= MAX_KEPT);
    }
    let known = |app: &App, number: usize| {
        let looks = &app.world().resource::<Appearances>().0;
        let look = CopyLook::of(&copy(number), at, false, looks);
        app.world()
            .resource::<KeptCopies>()
            .kept
            .contains_key(&look)
    };
    assert!(known(&app, 0), "drawn in every frame");
    assert!(known(&app, last) && !known(&app, 1));

    app.world_mut().resource_mut::<KeptCopies>().forget_all();
    let mut large = line(at, 32, stone, DAY);
    for y in 1..=MAX_KEPT_CELLS as i32 / 32 {
        large
            .cells
            .extend(line(BlockPos::new(0, y, 0), 32, stone, DAY).cells);
    }
    assert!(large.cells.len() > MAX_KEPT_CELLS);
    assert_eq!(draw(&mut app, vec![large], false).len(), 1, "drawn");
    assert_eq!(kept(&app), 0);
}
