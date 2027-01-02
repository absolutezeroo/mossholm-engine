//! The edits of two realms in one frame (ADR 0109): the same cell of each is two cells, and a tick does no more for
//! two than for one.

use game_voxel::{BlockId, Face};

use super::paid_tests::{ABOVE, Bench, FLOOR, assert_accepted, floor, place_on};
use super::*;
use crate::edit::stock::AsksNoInventory;
use crate::realm::open_realm;

fn number() -> RealmId {
    RealmId::new(3).unwrap()
}

/// The [`Bench`] where whoever builds has every block, and the entity of a second realm with the same floor.
fn two_realms() -> (Bench, Entity) {
    let mut bench = Bench::new();
    bench.app.init_resource::<AsksNoInventory>();
    let (blocks, messages) = floor(&bench.packs);
    let other = open_realm(bench.app.world_mut(), number());
    bench
        .app
        .world_mut()
        .entity_mut(other)
        .insert((blocks, messages));
    (bench, other)
}

/// The second player goes to the other realm.
fn second_leaves(bench: &mut Bench) {
    let second = bench.players[1];
    let world = bench.app.world_mut();
    world.entity_mut(second).insert(InRealm(number()));
}

fn block_of(bench: &Bench, realm: Entity, pos: BlockPos) -> BlockId {
    let blocks = bench.app.world().get::<RealmBlocks>(realm).unwrap();
    blocks.block(pos).unwrap()
}

/// Both place a block in the same cell, in the same tick: of one realm, one of them would be refused.
#[test]
fn an_edit_is_made_in_the_realm_of_its_player() {
    let (mut bench, other) = two_realms();
    second_leaves(&mut bench);
    let blocks = ["stone", "dirt"].map(|name| bench.block(&format!("mossholm_survival:{name}")));
    for (who, block) in blocks.into_iter().enumerate() {
        bench.edit(who, place_on(FLOOR, block));
    }
    let frame = bench.run();
    let mut frames = bench.app.world_mut().get_mut::<FrameEdits>(other).unwrap();
    let there = std::mem::take(&mut *frames);
    assert_eq!([bench.at(ABOVE), block_of(&bench, other, ABOVE)], blocks);
    for (frame, block) in [frame, there].iter().zip(blocks) {
        assert_accepted(frame);
        let changed: Vec<(BlockPos, BlockId)> = (frame.records())
            .map(|record| (record.pos, record.block))
            .collect();
        assert_eq!(changed, [(ABOVE, block)]);
    }
}

/// A block is placed where a player of another realm stands, and not where one of the same does.
#[test]
fn a_player_is_in_the_way_of_its_own_realm_alone() {
    let (mut bench, _) = two_realms();
    let stone = bench.block("mossholm_survival:stone");
    // Where the second stands.
    let under = BlockPos::new(0, 0, 2);
    let feet = Face::PosY.neighbor(under);
    bench.edit(0, place_on(under, stone));
    let refused = bench.run();
    assert!(refused.acks[0].2.is_some());
    assert_eq!(bench.at(feet), BlockId::AIR);

    second_leaves(&mut bench);
    bench.edit(0, place_on(under, stone));
    assert_accepted(&bench.run());
    assert_eq!(bench.at(feet), stone);
}

/// One whose realm is not open changes nothing, in that realm nor in another.
#[test]
fn a_player_of_no_open_realm_edits_nothing() {
    let mut bench = Bench::new();
    bench.app.init_resource::<AsksNoInventory>();
    let stone = bench.block("mossholm_survival:stone");
    second_leaves(&mut bench);
    bench.edit(1, place_on(FLOOR, stone));
    let refused = bench.run();
    assert!(refused.acks[0].2.is_some());
    assert_eq!(bench.at(ABOVE), BlockId::AIR);
}

/// Three checks are owed in each, and a tick makes two: what the first realm leaves is the next one's, and each tick
/// begins with another.
#[test]
fn the_realms_share_the_checks_of_a_tick() {
    let mut bench = Bench::new();
    bench
        .app
        .insert_resource(MechanismLimits {
            block_updates_per_tick: 2,
            ..MechanismLimits::default()
        })
        .init_main::<StaleChunks>()
        .init_main::<ServerSky>()
        .init_main::<ChunkHolders>()
        .init_main::<ParticlesAsked>()
        .init_main::<SoundsAsked>()
        .init_resource::<BodiesStruck>()
        .init_resource::<WorldClock>()
        .add_systems(Update, settle_edits);
    let (blocks, messages) = floor(&bench.packs);
    let other = open_realm(bench.app.world_mut(), number());
    let mut realm = bench.app.world_mut().entity_mut(other);
    realm.insert((blocks, messages));
    let main = bench.app.main_state_mut::<BlockUpdates>().unwrap();
    let owe = |mut updates: Mut<'_, BlockUpdates>| {
        for x in 0..3 {
            updates.push(BlockPos::new(x, 0, 0));
        }
    };
    owe(main);
    let world = bench.app.world_mut();
    owe(world.get_mut::<BlockUpdates>(other).unwrap());

    let mut owed = Vec::new();
    for _ in 0..3 {
        bench.app.update();
        let main = bench.app.main_state::<BlockUpdates>().unwrap().len();
        let world = bench.app.world();
        owed.push((main, world.get::<BlockUpdates>(other).unwrap().len()));
    }
    assert_eq!(owed, [(1, 3), (1, 1), (0, 0)]);
}
