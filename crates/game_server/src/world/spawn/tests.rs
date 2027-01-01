//! The spawn point and the spawn area: generated, cached, pinned, round and in the world.

use game_protocol::{ChunkPayload, WorldToClient};
use game_voxel::{BlockId, ChunkRevision, ChunkStorage};

use super::*;
use crate::test_support::shipped_generator;

fn decode(message: &WorldToClient) -> ChunkStorage {
    let WorldToClient::ChunkData { payload, .. } = message else {
        panic!("only ChunkData is cached: {message:?}");
    };
    match payload {
        ChunkPayload::Uniform(block) => ChunkStorage::Uniform(*block),
        ChunkPayload::Encoded(bytes) => ChunkStorage::decode_compressed(bytes.as_bytes()).unwrap(),
    }
}

/// The shipped world: the spawn stands on the generated ground of a column no feature covers,
/// the origin's or, in a wood, one within a feature's reach of it.
#[test]
fn spawn_stands_on_the_generated_surface() {
    let generator = shipped_generator();
    let world = ServerWorld::new(shipped_generator(), 1).unwrap();
    let feet = world.spawn.0.block();
    let (chunk, local) = BlockPos::new(feet.x, 0, feet.z).split();
    assert_eq!(
        generator.feature_tops(chunk.x, chunk.z)[local.index()],
        generator.column(feet.x, feet.z).height,
        "the spawn column is clear"
    );
    let reach = game_content::worldgen::MAX_FEATURE_REACH;
    assert!((feet.x - SPAWN_COLUMN.0).abs() <= reach && (feet.z - SPAWN_COLUMN.1).abs() <= reach);
    assert_eq!(world.voxels.block(feet), Some(BlockId::AIR));
    let below = BlockPos::new(feet.x, feet.y - 1, feet.z);
    let ground = world.voxels.block(below);
    assert!(
        ground.is_some_and(|b| b != BlockId::AIR),
        "spawn on {ground:?}"
    );
}

/// In a wood, the spawn moves to the nearest column no tree covers, standing on its
/// ground in air, every nearer column being covered.
#[test]
fn spawn_avoids_the_trees_and_takes_the_nearest_clear_column() {
    let generator = crate::test_support::grove_generator();
    let world = ServerWorld::new(crate::test_support::grove_generator(), 1).unwrap();
    let feet = world.spawn.0.block();
    let covered = |x: i32, z: i32| {
        let (chunk, local) = BlockPos::new(x, 0, z).split();
        generator.feature_tops(chunk.x, chunk.z)[local.index()] != generator.column(x, z).height
    };
    assert!(covered(0, 0), "the wood covers the origin");
    assert!(!covered(feet.x, feet.z));
    assert_eq!(feet.y, generator.column(feet.x, feet.z).height + 1);
    let distance = feet.x * feet.x + feet.z * feet.z;
    for z in -6..=6 {
        for x in -6..=6 {
            if (x * x + z * z, x, z) < (distance, feet.x, feet.z) {
                assert!(covered(x, z), "({x}, {z}) is nearer and clear");
            }
        }
    }
    for dy in 0..2 {
        assert_eq!(
            world
                .voxels
                .block(BlockPos::new(feet.x, feet.y + dy, feet.z)),
            Some(BlockId::AIR)
        );
    }
}

/// The search order (squared distance, then x, then z) and its fallback on the origin's
/// highest block when every column is covered.
#[test]
fn the_nearest_clear_column_is_chosen_in_a_fixed_order() {
    // Covered everywhere but (2, -1) and (-1, 2), both at distance² 5: x decides.
    let clear = |x: i32, z: i32| (x, z) == (2, -1) || (x, z) == (-1, 2);
    let (terrain, top) = (|_, _| 10, |x, z| if clear(x, z) { 10 } else { 17 });
    assert_eq!(nearest_clear((0, 0), 4, terrain, top), (-1, 11, 2));
    // From another origin, (2, -1) is nearer.
    assert_eq!(nearest_clear((3, -1), 4, terrain, top), (2, 11, -1));
    // Nothing clear within the radius: the origin, on its canopy.
    assert_eq!(nearest_clear((40, 40), 4, terrain, top), (40, 18, 40));
}

/// The land nearest the origin, ring by ring; the origin when dry or when all is sea.
#[test]
fn the_nearest_land_is_found_ring_by_ring() {
    let land = |x: i32, z: i32| (x, z) == (-32, 96) || (x, z) == (64, 64);
    assert_eq!(nearest_land((0, 0), (128, 32), land), (64, 64), "ring 2");
    assert_eq!(nearest_land((-32, 96), (128, 32), land), (-32, 96));
    assert_eq!(nearest_land((0, 0), (32, 32), land), (0, 0), "none within");
    // Every grid column of the square is asked once.
    let asked = std::cell::RefCell::new(Vec::new());
    nearest_land((5, 7), (96, 32), |x, z| {
        asked.borrow_mut().push((x, z));
        false
    });
    let mut asked = asked.into_inner();
    let count = asked.len();
    asked.sort_unstable();
    asked.dedup();
    assert_eq!((count, asked.len()), (49, 49));
}

/// With a sea over the origin, the spawn is on land, out of the sea, in air.
#[test]
fn spawn_is_never_in_the_sea() {
    let registry = game_content::test_support::shipped_registry();
    let mut settings = game_content::worldgen::load_worldgen(
        include_str!("../../../../../content/mossholm_survival/world/worldgen.ron"),
        &registry,
    )
    .unwrap();
    settings.sea = Some(game_content::worldgen::SeaSettings {
        fluid: "mossholm_survival:water[fluid_falling=false,fluid_level=0]".to_owned(),
    });
    let fluids = game_content::test_support::shipped_fluids();
    let generator = WorldGenerator::with_fluids(42, &settings, &registry, &fluids).unwrap();
    let sea = settings.sea_level;
    // Origins the sea covers, and the ordinary one (always dry: noises are 0 there).
    // Seas are kilometres wide: only those with land in the search's reach.
    let land = |x, z| generator.estimate(x, z).surface > sea + 1;
    let mut origins: Vec<(i32, i32)> = (-40..40)
        .flat_map(|x| (-40..40).map(move |z| (x * 512, z * 512)))
        .filter(|&(x, z)| generator.estimate(x, z).surface < sea - 4)
        .step_by(97)
        .filter(|&origin| nearest_land(origin, LAND_SEARCH, land) != origin)
        .take(4)
        .collect();
    assert_eq!(
        origins.len(),
        4,
        "too little sea around: the test proves nothing"
    );
    origins.push(SPAWN_COLUMN);
    // The middle of a wide course, over the sea level.
    let courses = generator.courses().unwrap();
    let wide = courses
        .reaches()
        .iter()
        .find(|reach| reach.to.width > 10.0 && reach.to.level > 4 * game_worldgen::LEVEL_PARTS)
        .unwrap();
    let middle = ((wide.from.x + wide.to.x) / 2, (wide.from.z + wide.to.z) / 2);
    assert!(generator.column(middle.0, middle.1).course);
    origins.push(middle);
    for origin in origins {
        let feet = spawn_feet_near(&generator, origin).block();
        assert!(feet.y > sea, "{feet:?}");
        assert_eq!(feet.y, generator.column(feet.x, feet.z).height + 1);
        let (chunk, local) = feet.split();
        let generated = generator.generate(chunk);
        assert_eq!(generated.blocks.get(local), BlockId::AIR);
        let fluid = generated
            .fluids
            .map_or(BlockId::AIR, |layer| layer.get(local));
        assert_eq!(fluid, BlockId::AIR);
    }
}

#[test]
fn spawn_area_is_generated_cached_and_pinned() {
    let generator = shipped_generator();
    let reference = generator.generate_chunk(ChunkPos::new(0, 0, 0));
    let world = ServerWorld::new(generator, 2).unwrap();
    let centre = world.spawn.0.block().chunk();
    let area = spawn_area(centre, 2);
    // 13 columns (dx² + dz² <= 4) of 5 layers.
    assert_eq!(area.len(), 13 * 5);
    assert_eq!(world.voxels.chunk_positions().collect::<Vec<_>>(), area);
    assert_eq!(world.messages.0.keys().copied().collect::<Vec<_>>(), area);
    assert_eq!(world.spawn_area.iter().copied().collect::<Vec<_>>(), area);
    let (mut uniform, mut encoded) = (0, 0);
    for (&pos, message) in &world.messages.0 {
        let WorldToClient::ChunkData {
            pos: key,
            revision,
            payload,
            parts: None,
            fluids,
            ..
        } = message
        else {
            panic!("{message:?}");
        };
        assert_eq!((*key, *revision), (pos, ChunkRevision(0)));
        match payload {
            ChunkPayload::Uniform(_) => uniform += 1,
            ChunkPayload::Encoded(_) => encoded += 1,
        }
        assert_eq!(Some(&decode(message)), world.voxels.chunk(pos), "{pos:?}");
        // The sea around, in its own layer.
        assert_eq!(
            fluids.is_some(),
            world.voxels.fluid_layer(pos).is_some(),
            "{pos:?}"
        );
    }
    assert!(
        uniform > 0 && encoded > 0,
        "{uniform} uniform, {encoded} encoded"
    );
    if let Some(chunk) = world.voxels.chunk(ChunkPos::new(0, 0, 0)) {
        assert_eq!(chunk, &reference, "the generator's chunk");
    }
}

#[test]
fn spawn_area_shape_and_bounds() {
    assert_eq!(
        spawn_area(ChunkPos::new(5, 0, 5), 0),
        [ChunkPos::new(5, 0, 5)]
    );
    assert!(spawn_area(ChunkPos::new(0, 0, 0), -1).is_empty());
    // Clipped to the world: no layer above 15, no column past 1023.
    let corner = spawn_area(ChunkPos::new(1023, 15, 1023), 2);
    assert!(corner.iter().all(|p| p.is_in_world()));
    assert_eq!(
        corner.len(),
        6 * 3,
        "the 6 columns of the quarter disc, 3 layers"
    );
    // A radius over the ceiling is the ceiling.
    assert_eq!(
        spawn_area(ChunkPos::new(0, 0, 0), 1000),
        spawn_area(ChunkPos::new(0, 0, 0), MAX_SPAWN_PREGEN_RADIUS)
    );
}

/// The spawn never stands in a cave entrance. Entrances stay inside their chunk
/// column, so the origin (a chunk column's corner) is never breached; the search is started on
/// a breached column instead, and must leave it for a column standing on its terrain.
#[test]
fn spawn_never_stands_in_a_cave_entrance() {
    let generator = crate::test_support::entrance_generator();
    let breached: Vec<(i32, i32)> = (-3..=3)
        .flat_map(|cz| (-3..=3).map(move |cx| (cx, cz)))
        .flat_map(|(cx, cz)| (0..1024).map(move |i| (cx * 32 + i % 32, cz * 32 + i / 32)))
        .filter(|&(x, z)| generator.breached(x, z))
        .take(8)
        .collect();
    assert!(breached.len() >= 8, "{} breached columns", breached.len());
    for origin in breached {
        let feet = spawn_feet_near(&generator, origin).block();
        assert!(
            !generator.breached(feet.x, feet.z),
            "{feet:?} in an entrance"
        );
        assert_ne!((feet.x, feet.z), origin);
        assert_eq!(feet.y, generator.column(feet.x, feet.z).height + 1);
    }
}

/// Whatever the seed, a new world begins where one can walk away from, with a tree in sight.
#[test]
#[ignore = "long: ten worlds"]
fn ten_worlds_begin_on_land_one_can_walk() {
    /// How far one walks from the start, and looks for a tree, in blocks.
    const WALK: i32 = 32;
    const SIGHT: i32 = 64;
    let registry = game_content::test_support::shipped_registry();
    let settings = game_content::worldgen::load_worldgen(
        include_str!("../../../../../content/mossholm_survival/world/worldgen.ron"),
        &registry,
    )
    .unwrap();
    let fluids = game_content::test_support::shipped_fluids();
    for seed in 1..=10 {
        let generator = WorldGenerator::with_fluids(seed, &settings, &registry, &fluids).unwrap();
        let feet = spawn_feet(&generator).block();
        assert!(feet.y > settings.sea_level, "seed {seed}: {feet:?}");
        // The ground of a column, `None` under a fluid.
        let dry = |x: i32, z: i32| {
            let ground = generator.column(x, z).height;
            let wet = generator
                .fluid_level(x, z)
                .is_some_and(|level| level > ground);
            (!wet).then_some(ground)
        };
        assert_eq!(
            dry(feet.x, feet.z),
            Some(feet.y - 1),
            "seed {seed}: {feet:?}"
        );
        let mut reached = BTreeSet::from([(feet.x, feet.z)]);
        let mut waiting = vec![(feet.x, feet.z, feet.y - 1)];
        while let Some((x, z, ground)) = waiting.pop() {
            for (x, z) in [(x + 1, z), (x - 1, z), (x, z + 1), (x, z - 1)] {
                let near = (x - feet.x).abs() <= WALK && (z - feet.z).abs() <= WALK;
                if let Some(next) = dry(x, z).filter(|next| near && (next - ground).abs() <= 1)
                    && reached.insert((x, z))
                {
                    waiting.push((x, z, next));
                }
            }
        }
        assert!(
            reached.len() >= 400,
            "seed {seed}: {} columns to walk on from {feet:?}",
            reached.len()
        );
        let home = BlockPos::new(feet.x, 0, feet.z).chunk();
        let chunks = SIGHT / game_voxel::CHUNK_SIZE;
        let tree = (-chunks..=chunks)
            .flat_map(|dz| (-chunks..=chunks).map(move |dx| (home.x + dx, home.z + dz)))
            .any(|(cx, cz)| {
                let tops = generator.feature_tops(cx, cz);
                let origin = ChunkPos::new(cx, 0, cz).block(game_voxel::LocalPos::default());
                (0..).zip(tops.iter()).any(|(at, &top)| {
                    let (x, z) = (origin.x + at % 32, origin.z + at / 32);
                    top >= generator.column(x, z).height + 4
                })
            });
        assert!(tree, "seed {seed}: no tree around {feet:?}");
    }
}
