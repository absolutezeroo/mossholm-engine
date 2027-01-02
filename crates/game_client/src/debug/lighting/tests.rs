//! The numbers on the ground and the panel's text, in a chunk with a floor and a red lamp.

use bevy::ecs::system::RunSystemOnce;
use game_voxel::chunk::ColumnMask;
use game_voxel::light::LightWorld;
use game_voxel::{ChunkStorage, Face};

use super::numbers::{Number, around, level, lines};
use super::*;
use crate::debug::overlay::OverlayState;
use crate::debug_options::LightColors;
use crate::debug_options::shown::{Shown, When};

const CHUNK: ChunkPos = ChunkPos::new(0, 0, 0);
const LAMP: BlockPos = BlockPos::new(4, 1, 4);
/// Two blocks east of the lamp.
const BESIDE: BlockPos = BlockPos::new(6, 1, 4);
/// Of a block half as tall as a cell.
const HALF: BlockPos = BlockPos::new(7, 1, 5);
/// Of a block that lets a part of the sky's light through.
const SHADE: BlockPos = BlockPos::new(20, 5, 20);

/// The shipped blocks and a red lamp.
fn registry() -> BlockRegistry {
    let mut files: Vec<(&str, &str)> = game_content::test_support::GAME_BLOCK_FILES.to_vec();
    files.push((
        "test_lamp.ron",
        "(color: (1, 1, 1), components: [light(level: 15, color: (255, 0, 0))])",
    ));
    files.sort();
    let loaded = game_content::test_support::shipped_with(&files).unwrap();
    loaded.registry
}

/// The chunk with its floor, the lamp, the half block and the shade, lit under `sky`.
fn app(sky: ColumnMask) -> App {
    let registry = registry();
    let id = |name: &str| registry.id_of(name).unwrap();
    let highest = |id| {
        let boxes = registry.collision(id).boxes().iter();
        boxes.map(|one| one.max[1]).max()
    };
    let half = (registry.ids())
        .find(|&id| {
            let name = registry.name(id).unwrap_or_default();
            name.contains("_slab") && highest(id) == Some(8)
        })
        .unwrap();
    let shade = (registry.ids())
        .find(|&id| registry.sky_cap(id) == 11)
        .unwrap();
    let mut world = VoxelWorld::default();
    world.insert_chunk(CHUNK, ChunkStorage::default());
    for (x, z) in (0..32).flat_map(|x| (0..32).map(move |z| (x, z))) {
        world.set_block(BlockPos::new(x, 0, z), id("mossholm_survival:stone"));
    }
    world.set_block(LAMP, id("mossholm_survival:test_lamp"));
    world.set_block(HALF, half);
    world.set_block(SHADE, shade);
    let mut lit = LightWorld::default();
    lit.arrive(CHUNK, sky, &WorldChunks(&world), &registry);
    let mut light = TerrainLight::default();
    light.publish(vec![(CHUNK, lit.shared_chunk(CHUNK).cloned())]);
    let mut app = App::new();
    app.insert_resource(world)
        .insert_resource(light)
        .insert_resource(Blocks(registry));
    app
}

fn asked<T: 'static>(app: &mut App, ask: impl Fn(&Lit<'_>) -> T + Send + Sync + 'static) -> T {
    let told = app
        .world_mut()
        .run_system_once(move |lit: Lit<'_>| ask(&lit));
    told.unwrap()
}

#[test]
fn a_number_is_written_where_one_can_stand() {
    let mut app = app(ColumnMask::EMPTY);
    let found = asked(&mut app, |lit| {
        let registry: &BlockRegistry = lit.blocks.as_ref().unwrap();
        let land = (&*lit.world, registry);
        around((BESIDE, 2), LightRead::Brightest, land, &lit.light)
    });
    // Five by five: on the lamp and the half block in place of the ground under them.
    assert_eq!(found.len(), 25);
    let at = |x: f32, z: f32| {
        let mut all = found.iter();
        let one = all.find(|one| (one.at.x, one.at.z) == (x + 0.5, z + 0.5));
        *one.unwrap()
    };
    let close = |one: Number, high: f32| (one.at.y - high).abs() < 0.05;
    let ground = at(0.0, 0.0);
    assert!(ground.level == 13 && close(ground, 0.0), "{ground:?}");
    let on_the_lamp = at(-2.0, 0.0);
    assert!(
        on_the_lamp.level == 14 && close(on_the_lamp, 1.0),
        "{on_the_lamp:?}"
    );
    let on_the_half = at(1.0, 1.0);
    assert!(
        on_the_half.level == 11 && close(on_the_half, 0.5),
        "{on_the_half:?}"
    );
}

#[test]
fn what_is_read_is_chosen() {
    let light = [3, 9, 0, 12];
    assert_eq!(level(LightRead::Blocks, light), 9);
    assert_eq!(level(LightRead::Sky, light), 12);
    assert_eq!(level(LightRead::Brightest, light), 12);
    assert_eq!(level(LightRead::Brightest, [14, 9, 0, 12]), 14);
}

#[test]
fn a_number_lies_on_the_ground_and_darkness_has_its_own_colour() {
    let colors = LightColors::default();
    let number = Number {
        at: Vec3::new(1.5, 2.0, 3.5),
        level: 0,
    };
    let drawn = lines(&[number], 1, 0.5, &colors);
    let drawn = drawn.buffer();
    let points: Vec<Vec3> = (drawn.strip_positions.iter().copied())
        .filter(|point| point.is_finite())
        .collect();
    assert!(!points.is_empty());
    for point in points {
        assert!((point.y - 2.0).abs() < 0.001, "{point}");
        assert!(point.distance(number.at) < 0.5, "{point}");
    }
    assert_eq!(colors.of(0), colors.none);
    assert_ne!(colors.of(1), colors.of(15));
    assert_eq!(colors.of(200), colors.of(15));
}

#[test]
fn the_panel_follows_the_light_to_the_lamp() {
    let mut app = app(ColumnMask::EMPTY);
    let (cell, check) = asked(&mut app, |lit| (lit.of(BESIDE), lit.check(BESIDE, 3, 1)));
    let cell = cell.unwrap();
    assert_eq!((cell.light.red, cell.light.sky), (13, 0));
    let [way] = &cell.ways[..] else {
        panic!("{:?}", cell.ways);
    };
    assert_eq!((way.of, way.level, way.first_level), ("red", 13, 15));
    assert_eq!((way.from, way.steps), ([4, 1, 4], 2));
    assert!(way.taken.is_empty());
    let mut sides = cell.sides.iter();
    let down = sides.find(|side| side.toward.starts_with("down")).unwrap();
    assert_eq!(down.hidden_by.as_deref(), Some("mossholm_survival:stone"));
    let told = Told {
        cell: Some(cell),
        creatures: Some(Some((BESIDE, 7))),
        check,
        awaited: 2,
    };
    let text = report_lines(BESIDE, &told).join("\n");
    for expected in [
        "Light at 6 1 4, mossholm:air",
        "red 13, given by the block",
        "from mossholm_survival:test_lamp at 4 1 4, 15 there, 2 steps",
        "hidden by mossholm_survival:stone",
        "For creatures: 7 at 6 1 4, now",
        "around: right",
        "2 changes still to be lit",
    ] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    let none = report_lines(BESIDE, &Told::default());
    assert_eq!(none, ["Light at 6 1 4: not loaded"]);
}

/// What a block takes of the sky's light is told with the field of its file.
#[test]
fn what_takes_some_of_the_light_is_named() {
    let mut app = app(ColumnMask::FULL);
    let cell = asked(&mut app, |lit| lit.of(SHADE)).unwrap();
    assert_eq!(cell.light.sky, 11);
    let way = cell.ways.iter().find(|way| way.of == "sky").unwrap();
    assert_eq!(way.begins, "the open sky");
    let [taken] = &way.taken[..] else {
        panic!("{:?}", way.taken);
    };
    assert_eq!((taken.levels, taken.by), (4, "sky_cap"));
    assert_eq!(taken.at, [20, 5, 20]);
    assert_eq!(taken.block, cell.block);
}

/// Lost light is told as such.
#[test]
fn a_light_that_is_wrong_is_told() {
    let mut app = app(ColumnMask::EMPTY);
    let dark = LightWorld::default();
    let mut none = TerrainLight::default();
    none.publish(vec![(CHUNK, dark.shared_chunk(CHUNK).cloned())]);
    app.insert_resource(none);
    assert_eq!(asked(&mut app, |lit| lit.of(BESIDE)), None, "no light kept");
    // The light of the chunk without its lamp.
    let blocks = app.world().resource::<Blocks>().0.clone();
    let mut world = app.world().resource::<VoxelWorld>().clone();
    world.set_block(LAMP, BlockId::AIR);
    let mut lit = LightWorld::default();
    lit.arrive(CHUNK, ColumnMask::EMPTY, &WorldChunks(&world), &blocks);
    let mut light = TerrainLight::default();
    light.publish(vec![(CHUNK, lit.shared_chunk(CHUNK).cloned())]);
    app.insert_resource(light);
    let (cell, check) = asked(&mut app, |lit| (lit.of(BESIDE), lit.check(BESIDE, 3, 1)));
    let told = Told {
        cell,
        check,
        ..Told::default()
    };
    let text = report_lines(BESIDE, &told).join("\n");
    assert!(text.contains("Dark: nothing reaches it"), "{text}");
    assert!(text.contains("WRONG, red is 0 at"), "{text}");
}

/// The face of a whole block is lit by the cell before it, the top of a half block by its own.
#[test]
fn the_cell_told_of_is_the_one_that_lights_the_face() {
    let mut app = app(ColumnMask::EMPTY);
    let hit = |block, face| RayHit {
        block,
        face,
        point: [0.0; 3],
        distance: 1.0,
    };
    let below = BlockPos::new(6, 0, 4);
    let cells = asked(&mut app, move |lit| {
        [
            hit(below, Some(Face::PosY)),
            hit(HALF, Some(Face::PosY)),
            hit(below, None),
        ]
        .map(|hit| lit.before(&hit))
    });
    assert_eq!(cells, [BESIDE, HALF, below]);
}

#[test]
fn the_chunks_around_are_those_of_the_blocks() {
    let all = chunks_around(BlockPos::new(2, 2, 2), 4);
    assert_eq!(all.len(), 8);
    assert!(all.contains(&ChunkPos::new(-1, -1, -1)) && all.contains(&CHUNK));
    assert_eq!(chunks_around(BlockPos::new(16, 16, 16), 4), [CHUNK]);
}

/// Written once, again when the camera has gone some blocks, and taken back once nobody looks.
#[test]
fn the_numbers_follow_the_camera_and_what_the_player_wants() {
    let mut app = app(ColumnMask::EMPTY);
    app.init_resource::<DebugSettings>()
        .init_resource::<Shown>()
        .init_resource::<OverlayState>()
        .init_resource::<ChunkEntities>()
        .init_resource::<Assets<GizmoAsset>>()
        .add_systems(Update, write_numbers);
    let at = |x: f32| GlobalTransform::from(Transform::from_xyz(x, 3.0, 9.0));
    let camera = app
        .world_mut()
        .spawn((Camera3d::default(), Camera::default(), at(9.0)))
        .id();
    let drawn = |app: &mut App| {
        app.update();
        let world = app.world_mut();
        let mut all = world.query_filtered::<Entity, With<Numbers>>();
        all.iter(world).collect::<Vec<_>>()
    };
    assert!(drawn(&mut app).is_empty());
    app.world_mut().resource_mut::<Shown>().light_levels = When::Always;
    let first = drawn(&mut app);
    assert_eq!(first.len(), 1);
    assert_eq!(drawn(&mut app), first, "not again");
    app.world_mut().entity_mut(camera).insert(at(10.0));
    assert_eq!(drawn(&mut app), first, "a step is not enough");
    app.world_mut().entity_mut(camera).insert(at(13.0));
    let second = drawn(&mut app);
    assert!(second.len() == 1 && second != first);
    app.world_mut().resource_mut::<Shown>().light_levels = When::Never;
    assert!(drawn(&mut app).is_empty());
}
