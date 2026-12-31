//! The client plays with the server's registry, never its own pack's order.

use bevy::prelude::*;
use game_server::{Interest, StreamingLimits};
use game_sim::{Blocks, VoxelWorld};
use game_voxel::{BlockRegistry, ChunkPos, registry::BlockDef};

use super::edits::{Game, flat_world};
use crate::video_options::view_distance::ViewDistance;

/// The shipped registry with its blocks after air in reverse order: a world whose ids differ
/// from the content's order (blocks added and removed since it was created, ADR 0009).
fn reordered_registry() -> BlockRegistry {
    let core = crate::content::load_shipped_registry().unwrap();
    let mut defs: Vec<BlockDef> = core
        .iter()
        .map(|(_, name, flags, color)| BlockDef {
            name: name.to_owned(),
            flags,
            color,
        })
        .collect();
    defs[1..].reverse();
    let reordered = BlockRegistry::new(defs).unwrap();
    assert_ne!(
        reordered.id_of("mossholm_survival:stone"),
        core.id_of("mossholm_survival:stone")
    );
    reordered
}

/// The bug N8 exists for: a server whose block ids differ from the content's order. Each
/// client installs the server's registry, so a stone chunk on the server is stone on the
/// client, by name.
#[test]
fn clients_play_with_the_servers_ids() {
    let registry = reordered_registry();
    let stone = registry.id_of("mossholm_survival:stone").unwrap();
    let mut game = Game::start_with_registry(
        registry.clone(),
        |stone| flat_world(stone, -1..=1, -1..=1),
        StreamingLimits {
            interest: Interest::new(2, 1).unwrap(),
            ..StreamingLimits::default()
        },
        [ViewDistance::default(); 2],
    );
    let below = ChunkPos::new(0, -1, 0);
    game.step_until(|game| {
        game.clients
            .iter()
            .all(|(app, _)| app.world().resource::<VoxelWorld>().chunk(below).is_some())
    });
    for (app, _) in &game.clients {
        let installed = &app.world().resource::<Blocks>().0;
        assert_eq!(installed, &registry, "the server's registry, ids included");
        let chunk = app.world().resource::<VoxelWorld>().chunk(below).unwrap();
        let block = chunk.get(game_voxel::LocalPos::new(0, 0, 0).unwrap());
        assert_eq!(block, stone);
        assert_eq!(installed.name(block), Some("mossholm_survival:stone"));
        // Its looks are resolved against that registry too: the server's stone id shows the
        // stone texture, not the look of the block that id names in the content's order.
        let looks = app.world().resource::<crate::terrain::chunks::PackLooks>();
        let stone_layer = u16::try_from(
            looks
                .0
                .textures
                .iter()
                .position(|name| name == "mossholm_survival:stone")
                .unwrap()
                + 1,
        )
        .unwrap();
        let appearances = app
            .world()
            .resource::<crate::terrain::chunks::Appearances>();
        let shown = appearances.0.get(stone);
        assert!(
            shown.faces.iter().all(|face| face.layer == stone_layer),
            "{shown:?}"
        );
    }
}
