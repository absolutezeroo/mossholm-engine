//! What the tests of the particles share.

use std::sync::Arc;

use game_content::pack::parse_manifest;
use game_content::particles::{Effect, ParticlePack, Particles, load_particles};
use game_voxel::fluid::{FLUID_FALLING, FLUID_LEVEL, FluidMotion, MAX_FLUID_LEVEL};
use game_voxel::registry::{BlockDef, BlockTypeDef, PropertyDef};
use game_voxel::{AIR_NAME, BlockFlags, BlockId, BlockRegistry};

pub const BLOCK: BlockId = BlockId(1);
pub const OTHER: BlockId = BlockId(2);
/// A fluid at its source.
pub const FLUID: BlockId = BlockId(3);

/// Air, two full blocks and a fluid.
pub fn registry() -> BlockRegistry {
    let block = |name: String, flags| BlockDef {
        name,
        flags,
        color: [0; 3],
    };
    let plain = |name: &str| BlockTypeDef {
        name: name.into(),
        ..BlockTypeDef::default()
    };
    let full = BlockFlags::SOLID.union(BlockFlags::OPAQUE);
    let mut defs = vec![
        block(AIR_NAME.into(), BlockFlags::default()),
        block("t:block".into(), full),
        block("t:other".into(), full),
    ];
    for falling in [false, true] {
        for level in 0..=MAX_FLUID_LEVEL {
            let state = format!("t:fluid[{FLUID_FALLING}={falling},{FLUID_LEVEL}={level}]");
            defs.push(block(state, BlockFlags::LIQUID));
        }
    }
    let property = |name: &str, values: Vec<String>| PropertyDef {
        name: name.into(),
        values,
    };
    let fluid = BlockTypeDef {
        properties: vec![
            property(FLUID_FALLING, vec!["false".into(), "true".into()]),
            property(
                FLUID_LEVEL,
                (0..=MAX_FLUID_LEVEL).map(|l| l.to_string()).collect(),
            ),
        ],
        default: vec![0, 0],
        fluid: Some(FluidMotion {
            half_life_ms: 100,
            sprint_half_life_ms: 100,
            ..FluidMotion::default()
        }),
        ..plain("t:fluid")
    };
    let types = vec![plain(AIR_NAME), plain("t:block"), plain("t:other"), fluid];
    BlockRegistry::with_types(defs, types).unwrap()
}

/// The effects of a pack `t`, by the name of their file.
pub fn effects(files: &[(&str, &str)]) -> Particles {
    let manifest = parse_manifest(r#"(id: "t", version: "0.1.0", api_version: 1)"#).unwrap();
    let files: Vec<(String, &str)> = (files.iter())
        .map(|&(name, text)| (format!("{name}.ron"), text))
        .collect();
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(name, text)| (name.as_str(), *text))
        .collect();
    load_particles(&[ParticlePack {
        dir: "t",
        manifest: &manifest,
        effects: &files,
        block_looks: &[],
    }])
    .unwrap()
}

/// An effect of one plain square.
pub fn plain() -> Arc<Effect> {
    effects(&[("plain", "(emitters: [()])")]).effects["t:plain"].clone()
}
