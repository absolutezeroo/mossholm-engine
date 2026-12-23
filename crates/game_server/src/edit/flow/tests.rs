//! The rules of one cell, on the shipped fluids: the ticks its data give, and names a registry
//! lacks.

use std::collections::BTreeMap;

use super::*;

/// Delays become ticks, never none; the pack's names find their ids.
#[test]
fn the_packs_rules_are_resolved_on_the_worlds_ids() {
    let loaded = game_content::test_support::shipped();
    let rules = FlowRules::new(&loaded.fluids, &loaded.floodable, &loaded.registry);
    assert_eq!(rules.fluids.len(), 2);
    let id = |name: &str| {
        let key = loaded.registry.resolve_name(name).unwrap();
        loaded.registry.id_of(&key).unwrap()
    };
    let (_, lava) = rules.rule(id("mossholm_survival:lava")).unwrap();
    assert_eq!((lava.delay, lava.drain_delay), (45, 22));
    assert_eq!(lava.reactions.len(), 5);
    let falling = loaded.registry.fluid(lava.falling).unwrap();
    assert_eq!((falling.level, falling.falling), (1, true));
    for (level, &state) in lava.levels.iter().enumerate() {
        let state = loaded.registry.fluid(state).unwrap();
        assert_eq!((usize::from(state.level), state.falling), (level, false));
    }
    let web = usize::from(id("mossholm_survival:cobweb").0);
    assert_eq!(rules.floods[web], Floods::Every);
    assert!(rules.rule(id("mossholm_survival:stone")).is_none());
}

/// Content without fluid makes no rule, and rules on names a world lacks do nothing.
#[test]
fn a_world_without_the_fluids_never_flows() {
    let loaded = game_content::test_support::shipped();
    let empty = FlowRules::new(&BTreeMap::new(), &loaded.floodable, &loaded.registry);
    assert!(empty.is_empty());
    let bare = BlockRegistry::new(Vec::new());
    if let Ok(bare) = bare {
        assert!(FlowRules::new(&loaded.fluids, &loaded.floodable, &bare).is_empty());
    }
}

/// INV-33 on the shipped world: no fluid the generator writes has anything to do, across
/// chunks included, along a coast.
#[test]
fn a_generated_coast_never_flows() {
    let loaded = game_content::test_support::shipped();
    let rules = FlowRules::new(&loaded.fluids, &loaded.floodable, &loaded.registry);
    let settings = game_content::load_worldgen(
        include_str!("../../../../../content/mossholm_survival/worldgen.ron"),
        &loaded.registry,
    )
    .unwrap();
    let generator = game_worldgen::WorldGenerator::new(42, &settings, &loaded.registry).unwrap();
    let sea = generator.sea_surface().unwrap();
    // Chunk columns the shore crosses, spread over 19 km: wherever the settings put the coasts.
    let coasts: Vec<(i32, i32)> = (-300..300)
        .flat_map(|x| (-300..300).step_by(5).map(move |z| (x, z)))
        .filter(|&(x, z)| {
            let wet = |x: i32, z: i32| generator.estimate(x * 32, z * 32).surface < sea;
            wet(x, z) != wet(x + 1, z)
        })
        .step_by(37)
        .take(6)
        .collect();
    assert_eq!(coasts.len(), 6);
    let mut fluids = 0;
    for (cx, cz) in coasts {
        let mut world = VoxelWorld::default();
        let inner: Vec<ChunkPos> = (-1..=1)
            .flat_map(|dx| (-1..=1).map(move |dz| (dx, dz)))
            .flat_map(|(dx, dz)| (-2..=1).map(move |y| ChunkPos::new(cx + dx, y, cz + dz)))
            .collect();
        for &pos in &inner {
            let generated = generator.generate(pos);
            world.insert_chunk(pos, generated.blocks);
            if let Some(layer) = generated.fluids {
                world.insert_fluid_layer(pos, layer);
            }
        }
        // Every neighbour of the middle column is there.
        for pos in [-1, 0].map(|y| ChunkPos::new(cx, y, cz)) {
            for at in LocalPos::all().map(|local| pos.block(local)) {
                if world.fluid(at) != Some(BlockId::AIR) {
                    fluids += 1;
                    let writes =
                        rules.step(&world, &loaded.registry, at, |contact| contact.map(|_| 0));
                    assert!(writes.is_empty(), "{at:?}: {writes:?}");
                }
            }
        }
    }
    assert!(fluids > 1000, "{fluids}: too little sea to prove anything");
}
