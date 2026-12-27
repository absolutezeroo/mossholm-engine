//! Fluids taken and poured with what is in hand, on the shipped packs: a bucket, of water and of lava.

use std::sync::LazyLock;

use game_content::blocks::LoadedPacks;
use game_content::recipes::RecipeTable;
use game_voxel::{ChunkPos, ChunkStorage, Face, SubBlockPos};

use super::*;
use crate::{Actor, Applied, BodyMotion, EditCooldown, Tick, edit_cells, try_edit_by};

static PACKS: LazyLock<(LoadedPacks, RecipeTable)> = LazyLock::new(|| {
    use game_content::test_support::{shipped, shipped_recipes};
    (shipped(), shipped_recipes())
});

const AT: BlockPos = BlockPos::new(3, 3, 3);
const ABOVE: BlockPos = BlockPos::new(3, 4, 3);

/// The state of `key`, a name of the game pack, or the default one of its type.
fn id(key: &str) -> BlockId {
    let registry = &PACKS.0.registry;
    let key = format!("mossholm_survival:{key}");
    (registry.id_of(&key))
        .or_else(|| registry.default_state(registry.type_of(&key)?))
        .unwrap()
}

/// `fluid` at `level`, 0 its source.
fn fluid(name: &str, level: u8) -> BlockId {
    id(&format!("{name}[fluid_falling=false,fluid_level={level}]"))
}

/// A chunk of air with `block` in [`AT`].
fn world(block: &str) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    world.set_block(AT, id(block));
    world
}

fn hand(item: &str, count: Option<u16>) -> InHand {
    let item = PACKS.0.items.id_of(&format!("mossholm_survival:{item}"));
    InHand {
        item: item.unwrap(),
        count,
    }
}

/// Makes `edit` with `held`; the cells named beforehand are those it changes.
fn act(world: &mut VoxelWorld, edit: Edit, held: Option<InHand>) -> Result<Applied, EditError> {
    let (packs, recipes) = &*PACKS;
    let body = BodyMotion::DEFAULT.aabb(SubBlockPos::new(0, 0, 0));
    let hand = held.map(|held| (recipes.worked(), held));
    let named = edit_cells(world, &packs.registry, edit, &[], hand);
    let before = world.clone();
    let made = try_edit_by(
        world,
        &packs.registry,
        edit,
        &[],
        Some(Actor { body: &body, hand }),
        &mut EditCooldown::default(),
        Tick(9),
    );
    match &made {
        Ok(applied) => assert_eq!(named, Ok(vec![applied.pos])),
        Err(error) => {
            assert_eq!(named.as_ref(), Err(error));
            assert_eq!(*world, before, "refused, and the world changed");
        }
    }
    made
}

fn pour(world: &mut VoxelWorld, face: Face, name: &str) -> Result<Applied, EditError> {
    let edit = Edit::Pour {
        against: AT,
        face,
        fluid: fluid(name, 0),
    };
    act(world, edit, Some(hand(&format!("{name}_bucket"), Some(1))))
}

fn scoop(world: &mut VoxelWorld, expected: BlockId, item: &str) -> Result<Applied, EditError> {
    let edit = Edit::Scoop {
        cell: ABOVE,
        expected,
    };
    act(world, edit, Some(hand(item, Some(3))))
}

#[test]
fn a_source_is_taken_and_poured_back() {
    let water = fluid("water", 0);
    let mut there = world("stone");
    let applied = pour(&mut there, Face::PosY, "water").unwrap();
    assert_eq!((applied.pos, applied.old), (ABOVE, applied.new));
    assert_eq!(
        (applied.old_fluid, applied.new_fluid),
        (BlockId::AIR, water)
    );
    assert_eq!(there.fluid(ABOVE), Some(water));

    let applied = scoop(&mut there, water, "bucket").unwrap();
    assert_eq!((applied.pos, applied.old), (ABOVE, applied.new));
    assert_eq!(
        (applied.old_fluid, applied.new_fluid),
        (water, BlockId::AIR)
    );
    assert_eq!(there.fluid(ABOVE), Some(BlockId::AIR));
    // Asked twice in one frame, the second finds it gone.
    assert_eq!(scoop(&mut there, water, "bucket"), Err(EditError::Stale));
}

#[test]
fn only_a_whole_source_is_taken_by_what_takes_it() {
    let (source, flow) = (fluid("water", 0), fluid("water", 1));
    let mut there = world("stone");
    there.set_fluid(ABOVE, flow);
    assert_eq!(scoop(&mut there, source, "bucket"), Err(EditError::Stale));
    assert_eq!(
        scoop(&mut there, flow, "bucket"),
        Err(EditError::NotCarried)
    );
    there.set_fluid(ABOVE, source);
    for item in ["water_bucket", "glass_bottle", "stick"] {
        assert_eq!(
            scoop(&mut there, source, item),
            Err(EditError::NotCarried),
            "{item}"
        );
    }
    let edit = Edit::Scoop {
        cell: ABOVE,
        expected: source,
    };
    for held in [None, Some(hand("bucket", Some(0)))] {
        assert_eq!(act(&mut there, edit, held), Err(EditError::NotCarried));
    }
    // Air is no fluid, whatever is expected.
    there.set_fluid(ABOVE, BlockId::AIR);
    assert_eq!(
        scoop(&mut there, BlockId::AIR, "bucket"),
        Err(EditError::NotCarried)
    );
}

#[test]
fn what_is_poured_is_what_the_hand_holds() {
    let mut there = world("stone");
    let edit = |fluid| Edit::Pour {
        against: AT,
        face: Face::PosY,
        fluid,
    };
    let of_water = Some(hand("water_bucket", None));
    for (fluid, held) in [
        (fluid("lava", 0), of_water),
        (fluid("water", 1), of_water),
        (id("stone"), of_water),
        (BlockId(u16::MAX), of_water),
        (fluid("water", 0), Some(hand("bucket", None))),
        (fluid("water", 0), None),
    ] {
        assert_eq!(
            act(&mut there, edit(fluid), held),
            Err(EditError::NotCarried),
            "{fluid:?} with {held:?}"
        );
    }
    assert!(act(&mut there, edit(fluid("water", 0)), of_water).is_ok());
}

/// A flow becomes a source and another fluid gives its place; where its source is already, and in a full block, it
/// has nowhere to go.
#[test]
fn it_goes_in_place_of_any_fluid_but_its_own_source() {
    let water = fluid("water", 0);
    for before in [fluid("water", 3), fluid("lava", 0), fluid("lava", 2)] {
        let mut there = world("stone");
        there.set_fluid(ABOVE, before);
        let applied = pour(&mut there, Face::PosY, "water").unwrap();
        assert_eq!((applied.old_fluid, applied.new_fluid), (before, water));
    }
    let mut there = world("stone");
    there.set_fluid(ABOVE, water);
    assert_eq!(
        pour(&mut there, Face::PosY, "water"),
        Err(EditError::Occupied)
    );
    let mut there = world("stone");
    there.set_block(ABOVE, id("stone"));
    assert_eq!(
        pour(&mut there, Face::PosY, "water"),
        Err(EditError::Occupied)
    );
}

#[test]
fn a_block_that_holds_fluid_is_filled_then_the_cell_beside_it() {
    let water = fluid("water", 0);
    let block = "ladder";
    assert!(
        (PACKS.0.registry).fits_fluid(Cell::single(id(block)), water),
        "the pack's ladder holds fluid"
    );
    let mut there = world(block);
    let applied = pour(&mut there, Face::PosY, "water").unwrap();
    assert_eq!((applied.pos, applied.new.first), (AT, id(block)));
    assert_eq!(there.fluid(AT), Some(water));
    // What stands in a source is no obstacle to it.
    let emptied = Edit::Scoop {
        cell: AT,
        expected: water,
    };
    let applied = act(&mut there.clone(), emptied, Some(hand("bucket", Some(1)))).unwrap();
    assert_eq!(
        (applied.new.first, applied.new_fluid),
        (id(block), BlockId::AIR)
    );
    let applied = pour(&mut there, Face::PosY, "water").unwrap();
    assert_eq!(applied.pos, ABOVE);
}

#[test]
fn what_a_fluid_washes_away_gives_its_place() {
    let mut there = world("cobweb");
    let applied = pour(&mut there, Face::PosX, "water").unwrap();
    assert_eq!((applied.pos, applied.old.first), (AT, id("cobweb")));
    assert_eq!(applied.new, Cell::single(BlockId::AIR));
    assert_eq!(there.fluid(AT), Some(fluid("water", 0)));
    // Beside a full block too.
    let mut there = world("stone");
    there.set_block(ABOVE, id("cobweb"));
    let applied = pour(&mut there, Face::PosY, "lava").unwrap();
    assert_eq!((applied.pos, applied.new.first), (ABOVE, BlockId::AIR));
}

/// A part of a block of several cells is not taken from the others, whatever washes that block away.
#[test]
fn a_block_of_several_cells_is_not_poured_into() {
    let (packs, recipes) = &*PACKS;
    let registry = &packs.registry;
    let full = hand("water_bucket", Some(1));
    let (water, _) = recipes.worked().pours().poured_by(full.item).unwrap();
    let washes = |name: &str| PouredFluid {
        washes: vec![format!("mossholm_survival:{name}")],
        ..water.clone()
    };
    let source = fluid("water", 0);
    let into = |name: &str| {
        let there = world(name);
        entered(&there, registry, AT, (&washes(name), source), &[]).unwrap()
    };
    assert!(registry.is_part(id("oak_door")));
    assert_eq!(into("oak_door"), None);
    assert_eq!(into("stone"), Some(Cell::single(BlockId::AIR)));
}

#[test]
fn nothing_is_poured_out_of_the_loaded_world() {
    let mut there = world("stone");
    let edge = BlockPos::new(3, 31, 3);
    there.set_block(edge, id("stone"));
    let edit = |against, face| Edit::Pour {
        against,
        face,
        fluid: fluid("water", 0),
    };
    let held = Some(hand("water_bucket", Some(1)));
    let beyond = Face::PosY.neighbor(edge);
    assert_eq!(
        act(&mut there, edit(edge, Face::PosY), held),
        Err(EditError::NotLoaded(beyond))
    );
    // The block it was poured against went meanwhile.
    assert_eq!(
        act(&mut there, edit(ABOVE, Face::PosY), held),
        Err(EditError::TargetChanged)
    );
    let far = BlockPos::new(i32::MAX, 3, 3);
    assert_eq!(
        act(&mut there, edit(far, Face::PosX), held),
        Err(EditError::OutOfWorld(far))
    );
}

#[test]
fn an_item_filled_or_emptied_is_the_other() {
    let (packs, recipes) = &*PACKS;
    let becomes = |edit, item| {
        let hand = (recipes.worked(), hand(item, Some(1)));
        let (item, _) = exchanged(&packs.registry, edit, hand)?;
        Some(packs.items.get(item).unwrap().name.as_str())
    };
    let scoop = |name| Edit::Scoop {
        cell: AT,
        expected: fluid(name, 0),
    };
    let pour = Edit::Pour {
        against: AT,
        face: Face::PosY,
        fluid: fluid("water", 0),
    };
    for (edit, item, expected) in [
        (
            scoop("water"),
            "bucket",
            Some("mossholm_survival:water_bucket"),
        ),
        (
            scoop("lava"),
            "bucket",
            Some("mossholm_survival:lava_bucket"),
        ),
        (pour, "water_bucket", Some("mossholm_survival:bucket")),
        (scoop("water"), "stick", None),
        (pour, "bucket", None),
        (Edit::Break { block: AT }, "bucket", None),
    ] {
        assert_eq!(becomes(edit, item), expected, "{edit:?} with {item}");
    }
}
