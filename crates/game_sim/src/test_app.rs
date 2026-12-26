//! Headless test harness: one `app.update()` = exactly one fixed step, plus a small block
//! registry for tests.

use std::sync::LazyLock;

use bevy::ecs::schedule::ScheduleBuildSettings;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_voxel::{AIR_NAME, BlockFlags, BlockId, BlockRegistry, registry::BlockDef};

use crate::{Blocks, SimPlugin};

/// Solid, opaque, breakable and placeable.
pub(crate) const STONE: BlockId = BlockId(1);
/// Solid and opaque, neither breakable nor placeable.
pub(crate) const BEDROCK: BlockId = BlockId(2);
/// Breakable and placeable, not solid: no collision, no support.
pub(crate) const FLOWER: BlockId = BlockId(3);
/// Past the end of [`test_registry`].
pub(crate) const UNKNOWN: BlockId = BlockId(99);

pub(crate) fn test_registry() -> &'static BlockRegistry {
    static REGISTRY: LazyLock<BlockRegistry> = LazyLock::new(build_test_registry);
    &REGISTRY
}

fn build_test_registry() -> BlockRegistry {
    let def = |name: &str, flags: BlockFlags| BlockDef {
        name: name.to_owned(),
        flags,
        color: [0, 0, 0],
    };
    let solid = BlockFlags::SOLID.union(BlockFlags::OPAQUE);
    let editable = BlockFlags::BREAKABLE.union(BlockFlags::PLACEABLE);
    BlockRegistry::new(vec![
        def(AIR_NAME, BlockFlags::default()),
        def("test:stone", solid.union(editable)),
        def("test:bedrock", solid),
        def("test:flower", editable),
    ])
    .unwrap()
}

/// `MinimalPlugins` + `SimPlugin`, primed so that every following `app.update()` runs
/// `FixedMain` exactly once.
pub(crate) fn sim_app() -> App {
    sim_app_from(SimPlugin)
}

/// Same as [`sim_app`] with a custom simulation plugin group, e.g.
/// `SimPlugin.build().disable::<LocalTickPlugin>()`.
pub(crate) fn sim_app_from(sim: impl PluginGroup) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, sim))
        .insert_resource(Blocks(test_registry().clone()))
        // Advance virtual time by exactly one timestep per update (Bevy 0.20.1).
        .insert_resource(TimeUpdateStrategy::FixedTimesteps(1));
    // The first update only records the start instant (zero delta, no fixed step) and runs
    // `Startup`: absorb it here so tests can count steps from zero.
    app.update();
    app
}

/// Same as [`sim_app`], with the `FixedUpdate` systems shuffled by `seed` (within the
/// ordering constraints). A test that fails only here relies on an implicit order.
pub(crate) fn sim_app_shuffled(seed: u64) -> App {
    let mut app = sim_app();
    app.edit_schedule(FixedUpdate, |schedule| {
        schedule.set_build_settings(ScheduleBuildSettings {
            shuffle_seed: Some(seed),
            ..schedule.get_build_settings()
        });
    });
    app
}
