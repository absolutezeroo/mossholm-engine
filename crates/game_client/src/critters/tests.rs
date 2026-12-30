use std::time::Duration;

use bevy::time::TimeUpdateStrategy;
use game_content::critters::CritterKinds;
use game_content::particles::{Appears, SkyOver};
use game_voxel::ChunkStorage;

use super::*;
use crate::particles::tests::{BLOCK, registry};
use crate::skies::biomes::BiomeMaps;

/// Under the block at the origin, 20 blocks around.
fn hangs() -> Critter {
    Critter {
        look: "t:it".to_owned(),
        appears: vec![Appears {
            per_s: 1.0,
            within: 20.0,
            biomes: Vec::new(),
            weathers: Vec::new(),
            hours: None,
            sky: SkyOver::Any,
            light: (0, 15),
            over: Vec::new(),
            under: Vec::new(),
            in_fluid: None,
        }],
        most: 8,
        flies: None,
        crawls: None,
        rests: None,
        hangs: true,
        shy: 0.0,
    }
}

/// Two of them under the block at the origin, no light known: no other appears.
fn app() -> App {
    let mut app = App::new();
    let mut world = VoxelWorld::default();
    let origin = BlockPos::new(0, 0, 0);
    for pos in [origin, BlockPos::new(0, -1, 0)] {
        world.insert_chunk(pos.chunk(), ChunkStorage::Uniform(BlockId::AIR));
    }
    world.set_block(origin, BLOCK);
    let kinds = CritterKinds::from([("t:one".to_owned(), Arc::new(hangs()))]);
    app.add_plugins(MinimalPlugins)
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            50,
        )))
        .insert_resource(Blocks(registry()))
        .insert_resource(world)
        .insert_resource(Kinds(kinds))
        .init_resource::<BiomeMaps>()
        .init_resource::<CreatureSettings>()
        .init_resource::<Critters>()
        .add_systems(Update, live);
    app.world_mut()
        .spawn((Camera3d::default(), GlobalTransform::default()));
    app.update();
    let mut critters = app.world_mut().resource_mut::<Critters>();
    assert_eq!(critters.kinds.len(), 1);
    for id in 0..2 {
        let blocks = Blocks(registry());
        let world = VoxelWorld::default();
        let meets = Meets {
            land: Land {
                world: &world,
                blocks: &blocks.0,
                light: None,
            },
            rests: None,
        };
        let at = Vec3::new(0.5, -0.5, 0.5);
        let life = Life::new(at, &hangs(), &meets, &mut Dice::new(1));
        critters.all.push(One {
            id,
            own: 0,
            kind: 0,
            life,
        });
    }
    app
}

fn there(app: &App) -> usize {
    app.world().resource::<Critters>().shown().count()
}

#[test]
fn they_stay_until_the_player_is_far() {
    let mut app = app();
    for _ in 0..100 {
        app.update();
    }
    assert_eq!(there(&app), 2);
    let one = app.world().resource::<Critters>().shown().next().unwrap();
    assert_eq!(one.at, Vec3::new(0.5, 0.0, 0.5));
    assert!(one.hangs && one.size > 0.99);
    let away = |app: &mut App, blocks: f32| {
        let mut cameras = app
            .world_mut()
            .query_filtered::<&mut GlobalTransform, With<Camera3d>>();
        for mut place in cameras.iter_mut(app.world_mut()) {
            *place = GlobalTransform::from_translation(Vec3::X * blocks);
        }
    };
    away(&mut app, 40.0);
    app.update();
    assert_eq!(there(&app), 2, "they shrink away");
    for _ in 0..40 {
        app.update();
    }
    assert_eq!(there(&app), 0);
}

#[test]
fn no_more_than_the_player_wants() {
    let mut app = app();
    app.update();
    assert_eq!(there(&app), 2);
    app.world_mut().resource_mut::<CreatureSettings>().critters = 1;
    app.update();
    assert_eq!(there(&app), 1);
}

/// Other files: those of the old ones go.
#[test]
fn new_files_begin_again() {
    let mut app = app();
    app.world_mut().resource_mut::<Kinds>().0.clear();
    app.update();
    assert_eq!(there(&app), 0);
}

#[test]
fn it_rests_on_top_of_what_its_file_names() {
    let mut world = VoxelWorld::default();
    let pos = BlockPos::new(3, 4, 5);
    world.insert_chunk(pos.chunk(), ChunkStorage::Uniform(BlockId::AIR));
    world.set_block(pos, BLOCK);
    let (blocks, rests) = (registry(), BTreeSet::from([BLOCK]));
    let meets = Meets {
        land: Land {
            world: &world,
            blocks: &blocks,
            light: None,
        },
        rests: Some(&rests),
    };
    assert_eq!(meets.rests_in(pos), Some(1.0));
    assert_eq!(meets.rests_in(BlockPos::new(3, 5, 5)), None);
    assert_eq!(meets.rests_in(BlockPos::new(300, 5, 5)), None, "not known");
}
