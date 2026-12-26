//! Where it falls: outside, never inside, and what each land and height makes of it.

use game_content::skies::BiomeSky;
use game_protocol::ChunkBiomes;
use game_voxel::ChunkPos;

use super::*;
use crate::skies::cover::tests::{BLOCKS as REGISTRY, id, room};

const EYE: BlockPos = BlockPos::new(16, 12, 16);

fn kind(number: u8) -> Kind {
    Kind {
        number,
        slant: Vec2::ZERO,
        splash: true,
    }
}

fn warm(slant: Vec2) -> Fall {
    Fall {
        warm: Some(Kind { slant, ..kind(0) }),
        cold: Some(kind(1)),
    }
}

fn covers(world: &VoxelWorld) -> Covers {
    let mut covers = Covers::default();
    covers.follow(EYE, 10 + MARGIN, world, &SkyAbove::default(), &REGISTRY);
    covers
}

fn falling_on(world: &VoxelWorld, fall: Fall) -> (Vec<Strip>, Vec<Landing>) {
    strips(EYE, 10, &[fall], &covers(world), |_, _, _| {
        Precipitation::Warm
    })
}

/// The strip on the column `(x, z)`.
fn on(strips: &[Strip], x: i32, z: i32) -> Option<Strip> {
    let middle = Vec2::new((x - EYE.x) as f32 + 0.5, (z - EYE.z) as f32 + 0.5);
    let mut found = strips.iter().filter(|strip| strip.foot.xz() == middle);
    found.next().copied()
}

/// A room of glass around the camera, open on one side: dry in it, wet outside its walls, and a strip
/// that leans never comes in.
#[test]
fn it_is_dry_under_a_roof_whatever_the_wind() {
    let mut world = room();
    for (x, z) in (14..=18).flat_map(|x| (14..=18).map(move |z| (x, z))) {
        world.set_block(BlockPos::new(x, 15, z), id("glass"));
    }
    for slant in [Vec2::ZERO, Vec2::new(0.27, 0.0), Vec2::new(-0.19, 0.19)] {
        let (strips, landings) = falling_on(&world, warm(slant));
        // On the roof, not under it.
        let above = on(&strips, 15, 16).unwrap();
        assert_eq!(above.foot.y, 4.0);
        let outside = on(&strips, 13, 16).unwrap();
        assert_eq!((outside.foot.y, outside.height), (-1.0, 11.0));
        assert_eq!(landings.len(), strips.len());
        for strip in &strips {
            // Along it, half a block from its middle at most.
            for step in 0..=20 {
                let up = strip.height * step as f32 / 20.0;
                let at = strip.foot + Vec3::Y * up;
                let lean = strip.lean * (step as f32 / 20.0);
                let (x, z) = (at.x + 16.0 + lean.x, at.z + 16.0 + lean.y);
                let inside = (14.0..19.0).contains(&x) && (14.0..19.0).contains(&z);
                assert!(!inside || at.y >= 4.0 - 1e-4, "{slant}: {strip:?} at {up}");
            }
        }
    }
    let (strips, _) = falling_on(&room(), warm(Vec2::new(0.2, 0.0)));
    let free = on(&strips, 10, 16).unwrap();
    assert!((free.lean.x + 0.2 * free.height).abs() < 1e-5, "{free:?}");
}

#[test]
fn strips_are_in_reach_and_the_farthest_first() {
    let (strips, _) = falling_on(&room(), warm(Vec2::ZERO));
    let far: Vec<f32> = (strips.iter())
        .map(|strip| (strip.foot.xz() - Vec2::splat(0.5)).length())
        .collect();
    assert!(far.windows(2).all(|two| two[0] >= two[1]));
    assert!(far.iter().all(|far| (1.0..=10.0).contains(far)));
    // Not where the chunks are not held.
    let edge = BlockPos::new(1, 12, 16);
    let mut covers = Covers::default();
    covers.follow(edge, 8, &room(), &SkyAbove::default(), &REGISTRY);
    let (strips, _) = super::strips(edge, 5, &[warm(Vec2::ZERO)], &covers, |_, _, _| {
        Precipitation::Warm
    });
    assert!(strips.iter().all(|strip| strip.foot.x >= -1.0));
}

#[test]
fn a_land_and_a_height_say_how_it_falls() {
    let sky = |precipitation, cold_above| BiomeSky {
        precipitation,
        cold_above,
    };
    let rules = SkyRules {
        biomes: vec![
            ("b:hills".to_owned(), sky(Precipitation::Warm, Some(100))),
            ("b:dry".to_owned(), sky(Precipitation::Nothing, Some(0))),
            ("b:cold".to_owned(), sky(Precipitation::Cold, None)),
        ],
        ..SkyRules::default()
    };
    let at = |biome, high| {
        let mut maps = BiomeMaps::default();
        maps.hold(ChunkPos::new(0, 0, 0), &ChunkBiomes::Uniform(biome));
        precipitation(&rules, &maps, 3, 3, high)
    };
    assert_eq!(at(0, 500.0), Precipitation::Warm, "not listed");
    assert_eq!(at(9, 500.0), Precipitation::Warm, "past the list");
    assert_eq!(at(1, 99.5), Precipitation::Warm);
    assert_eq!(at(1, 100.0), Precipitation::Cold);
    assert_eq!(at(2, 500.0), Precipitation::Nothing);
    assert_eq!(at(3, 0.0), Precipitation::Cold);

    let of = |how: Precipitation| {
        let covers = covers(&room());
        let fall = Fall {
            cold: None,
            ..warm(Vec2::ZERO)
        };
        strips(EYE, 5, &[fall], &covers, |_, _, _| how).0.len()
    };
    assert!(of(Precipitation::Warm) > 0);
    // Nothing said of the cold, and nothing there.
    assert_eq!(
        (of(Precipitation::Cold), of(Precipitation::Nothing)),
        (0, 0)
    );
}

/// The mesh seen, if one is.
fn shown(app: &mut App) -> Option<AssetId<Mesh>> {
    app.update();
    app.update();
    let world = app.world_mut();
    let mut strips = world.query_filtered::<(&Visibility, &Mesh3d), With<Strips>>();
    let all: Vec<_> = strips.iter(world).collect();
    assert!(all.len() <= 1);
    let seen = (all.first()).filter(|(seen, _)| **seen != Visibility::Hidden);
    seen.map(|(_, mesh)| mesh.0.id())
}

/// One thing drawn whatever falls; built again for a block built, not for the time that goes; hidden
/// when nothing falls, from under a fluid and when the player says so.
#[test]
fn the_strips_follow_what_falls() {
    let mut app = App::new();
    app.add_plugins(plugin)
        .init_resource::<Assets<Mesh>>()
        .init_resource::<DrawnSky>()
        .init_resource::<SkySettings>()
        .insert_resource(Blocks(REGISTRY.clone()))
        .insert_resource(Skies(game_content::test_support::shipped().skies))
        .insert_resource(room())
        .insert_resource(FallsMaterial(Handle::default()));
    app.world_mut().spawn((
        DistanceFog::default(),
        Transform::from_xyz(16.5, 12.5, 16.5),
    ));
    assert_eq!(shown(&mut app), None);
    app.insert_resource(FallingNow(vec![warm(Vec2::ZERO)]));
    let first = shown(&mut app).unwrap();
    assert_eq!(shown(&mut app), Some(first));
    let roof = BlockPos::new(18, 15, 16);
    app.world_mut()
        .resource_mut::<VoxelWorld>()
        .set_block(roof, id("glass"));
    let second = shown(&mut app).unwrap();
    assert_ne!(second, first);

    let off = SkySettings {
        precipitation: crate::shading::sky::options::Precipitation::Off,
        ..SkySettings::default()
    };
    app.insert_resource(off);
    assert_eq!(shown(&mut app), None);
    app.insert_resource(SkySettings::default());
    assert!(shown(&mut app).is_some());
    app.insert_resource(FallingNow::default());
    assert_eq!(shown(&mut app), None);
    // Out of a session.
    app.insert_resource(FallingNow(vec![warm(Vec2::ZERO)]));
    app.world_mut().remove_resource::<Skies>();
    assert_eq!(shown(&mut app), None);
}
