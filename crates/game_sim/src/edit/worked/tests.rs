//! A press with something in hand, on the shipped packs: a hoe on the top of coarse dirt.

use std::sync::LazyLock;

use game_content::blocks::LoadedPacks;
use game_content::recipes::RecipeTable;
use game_protocol::Edit;
use game_voxel::{ChunkPos, ChunkStorage};

use super::*;
use crate::{Applied, EditCooldown, EditError, Tick, try_edit_by};

static PACKS: LazyLock<(LoadedPacks, RecipeTable)> = LazyLock::new(|| {
    use game_content::test_support::{shipped, shipped_recipes};
    (shipped(), shipped_recipes())
});

const AT: BlockPos = BlockPos::new(3, 3, 3);

fn id(key: &str) -> BlockId {
    PACKS.0.registry.id_of(key).unwrap()
}

fn world(over: &str) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    world.set_block(AT, id("mossholm_survival:coarse_dirt"));
    world.set_block(Face::PosY.neighbor(AT), id(over));
    world
}

/// A press on the `face` of what is in `AT`, with `item`.
fn press(world: &mut VoxelWorld, face: Face, item: Option<&str>) -> Result<Applied, EditError> {
    let (packs, recipes) = &*PACKS;
    let body = crate::BodyMotion::DEFAULT.aabb(game_voxel::SubBlockPos::new(0, 0, 0));
    let hand = item.map(|item| InHand {
        item: packs.items.id_of(item).unwrap(),
        count: Some(1),
    });
    let actor = Actor {
        body: &body,
        hand: hand.map(|hand| (recipes.worked(), hand)),
    };
    let hit = match face {
        Face::PosY => [128, 255, 128],
        _ => [255, 128, 128],
    };
    let edit = Edit::Interact {
        block: AT,
        face,
        hit,
        expected: world.block(AT).unwrap(),
    };
    let mut cooldown = EditCooldown::default();
    try_edit_by(
        world,
        &packs.registry,
        edit,
        &[],
        Some(actor),
        &mut cooldown,
        Tick(9),
    )
}

const HOE: Option<&str> = Some("mossholm_survival:wooden_hoe");

#[test]
fn what_is_in_hand_works_the_block_it_is_used_on() {
    let mut there = world("mossholm:air");
    let applied = press(&mut there, Face::PosY, HOE).unwrap();
    assert_eq!(applied.new.first, id("mossholm_survival:dirt"));
    assert_eq!(there.block(AT), Some(id("mossholm_survival:dirt")));
    // It is done: nothing more is worked.
    assert_eq!(
        press(&mut there, Face::PosY, HOE),
        Err(EditError::NotInteractive)
    );
}

#[test]
fn a_press_that_no_rule_fits_changes_nothing() {
    for (over, face, item) in [
        ("mossholm:air", Face::PosY, None),
        (
            "mossholm:air",
            Face::PosY,
            Some("mossholm_survival:wooden_axe"),
        ),
        ("mossholm:air", Face::PosX, HOE),
        ("mossholm_survival:stone", Face::PosY, HOE),
    ] {
        let mut there = world(over);
        let before = there.clone();
        let told = press(&mut there, face, item);
        assert_eq!(
            told,
            Err(EditError::NotInteractive),
            "{over} {face:?} {item:?}"
        );
        assert_eq!(there, before);
    }
    // A fluid over it is something.
    let mut there = world("mossholm:air");
    let water = PACKS.0.registry.type_of("mossholm_survival:water").unwrap();
    let water = PACKS.0.registry.default_state(water).unwrap();
    there.set_fluid(Face::PosY.neighbor(AT), water);
    assert_eq!(
        press(&mut there, Face::PosY, HOE),
        Err(EditError::NotInteractive)
    );
}
