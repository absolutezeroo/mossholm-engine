//! Fixtures shared by the meshing benches, included with `#[path]`: a file directly in
//! `benches/` would be built as a bench of its own. Every item is used by every bench that
//! includes it (an unused one is a `dead_code` warning there). The unit tests have their own
//! (`src/mesher/fixtures.rs`).

use game_voxel::{AIR_NAME, BlockFlags, BlockRegistry, registry::BlockDef};

/// `mossholm:air` as id 0, then one solid opaque block per name as ids 1, 2...: terrain blocks.
/// The meshers read only the flags, so names and map colours change nothing.
#[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
pub fn opaque_registry(names: &[&str]) -> BlockRegistry {
    let def = |name: &str, flags| BlockDef {
        name: name.to_owned(),
        flags,
        color: [128; 3],
    };
    let opaque = BlockFlags::SOLID.union(BlockFlags::OPAQUE);
    let defs = std::iter::once(def(AIR_NAME, BlockFlags::default()))
        .chain(names.iter().map(|&name| def(name, opaque)))
        .collect();
    BlockRegistry::new(defs).expect("the bench registry is valid")
}
