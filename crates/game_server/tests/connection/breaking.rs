//! Two players, one block, and in each hand a tool with one use left: one of them has the block, wears its tool out and
//! gets what the block gives; the other is refused and keeps its last use. So says the closed file, and the same world
//! opened again (`docs/specs/playtesting.md`).

use game_content::loot::PackLoot;
use game_content::test_support::shipped;
use game_content::worldgen::WorldBiomes;
use game_protocol::{ClientIntent, Edit, EditResult, WorldToClient};
use game_server::AsksNoInventory;
use game_server::{MainState as _, RealmBlocks};
use game_sim::Items;
use game_voxel::{BlockId, BlockPos};
use serde_json::json;

use crate::slots::here;
use crate::support::pair::{Pair, Who, all_of, answer, floor, place_on, request};
use crate::support::{
    Case, Expected, Finding, Net, Received, Stage, registry, server_block, stored_stacks, wear_out,
    worldgen,
};

const CHEST: &str = "mossholm_survival:chest";
const TOOL: &str = "mossholm_survival:wooden_pickaxe";
/// It gives nothing to a hand, and itself to that tool: no table of the packs is loaded here.
const BLOCK: &str = "mossholm_survival:stone";
/// The number of each player's break.
const BREAK: u32 = 1;

/// How many times `who` was told that the block of `cell` went.
fn told_gone(pair: &Pair<'_>, who: Who, cell: BlockPos) -> usize {
    let messages = &pair.app(who).world().resource::<Received>().messages;
    let gone = messages.iter().filter(|message| {
        matches!(
            message,
            WorldToClient::BlockChanged { pos, block: BlockId::AIR, .. } if *pos == cell
        )
    });
    gone.count()
}

/// Ends the case unless what the two have is what it must be.
#[track_caller]
fn expect_of_both(
    pair: &mut Pair<'_>,
    (rule, when): (&'static str, &str),
    found: [u16; 2],
    expected: [u16; 2],
) {
    let of = |two: [u16; 2]| json!({ "host": two[0], "guest": two[1] });
    let tick = pair.tick();
    pair.case.note(tick, "server", rule, &of(found));
    pair.case.judge((found != expected).then(|| Finding {
        rule,
        item: TOOL.to_owned(),
        shape: "other",
        when: when.to_owned(),
        expected: of(expected),
        found: of(found),
    }));
}

/// The uses taken from the one tool of each.
fn wear(pair: &mut Pair<'_>) -> [u16; 2] {
    Who::BOTH.map(|who| {
        let worn = pair.wear_of(who, TOOL);
        assert_eq!(worn.len(), 1, "{who:?} has one tool");
        worn[0]
    })
}

fn settle(pair: &mut Pair<'_>) {
    pair.case.stage(Stage::Settle);
    pair.until("each client reads what is", Pair::agree);
}

/// A chest by the host, and the block beside it, saved both.
fn put_down(net: &mut Net) -> [BlockPos; 2] {
    let under = floor(net, 1);
    let beside = BlockPos::new(under.x, under.y, under.z + 1);
    let whole = server_block(net, under).unwrap();
    let mut world = net
        .server
        .world_mut()
        .main_state_mut::<RealmBlocks>()
        .unwrap();
    world.set_block(beside, whole).unwrap();
    let above = BlockPos::new(beside.x, beside.y + 1, beside.z);
    world.set_block(above, BlockId::AIR).unwrap();
    [
        place_on(net, 0, under, CHEST),
        place_on(net, 1, beside, BLOCK),
    ]
}

/// The host is given two tools and hands one over through the chest, so that each has one in its hand.
fn share_tools(pair: &mut Pair<'_>, chest: BlockPos) {
    pair.command(&format!("give {TOOL} 2"));
    pair.until("the host reads its tools", Pair::agree);
    for who in Who::BOTH {
        pair.use_container(who, chest, CHEST);
    }
    let put = all_of(pair.app(Who::Host), here(1), pair.there(Who::Host, 0));
    pair.send(Who::Host, put);
    pair.until("the guest sees the tool", |pair| {
        pair.shown(Who::Guest) == 1
    });
    let take = all_of(pair.app(Who::Guest), pair.there(Who::Guest, 0), here(0));
    pair.send(Who::Guest, take);
    pair.until("each has a tool", |pair| {
        Who::BOTH.map(|who| pair.carries(who, TOOL)) == [1, 1]
    });
}

/// Both ask for it at once: the guest's leaves after the server's tick and the host's before the next, which reads both.
fn both(pair: &mut Pair<'_>, asked: &ClientIntent) {
    pair.send(Who::Guest, asked.clone());
    pair.step();
    pair.send(Who::Host, asked.clone());
}

#[test]
fn a_block_broken_by_two_goes_once_and_wears_one_tool() {
    let mut case = Case::new(
        "breaking::a_block_broken_by_two_goes_once_and_wears_one_tool",
        "BREAK-01",
        "block.break",
        json!({ "players": 2, "uses_left": 1 }),
    );
    let packs = shipped();
    let kind = packs.items.id_of(TOOL).unwrap();
    let uses = packs.items.get(kind).unwrap().uses().unwrap();
    let all = [(TOOL, 2), (BLOCK, 1)].map(|(item, total)| Expected {
        item,
        total,
        place: None,
    });

    let mut cells = None;
    let mut pair = Pair::open(&mut case, None, |net| cells.insert(put_down(net)).to_vec());
    let [chest, cell] = cells.unwrap();
    share_tools(&mut pair, chest);
    settle(&mut pair);
    pair.close();
    assert_eq!(wear_out(&case.world_file(), TOOL, uses - 1), 2);
    case.stage(Stage::Prepare);

    let mut pair = Pair::open(&mut case, None, |net| {
        let land = worldgen(&registry());
        game_server::insert_loot(
            &mut net.server,
            &PackLoot::default(),
            &WorldBiomes::of(&land),
        );
        vec![cell]
    });
    let world = pair.net.server.world_mut();
    world.remove_resource::<AsksNoInventory>();
    let item = world.resource::<Items>().id_of(TOOL);
    assert_eq!(wear(&mut pair), [uses - 1; 2]);
    let there = server_block(&pair.net, cell);
    assert_eq!(there, registry().id_of(BLOCK), "saved with the world");

    pair.case.stage(Stage::Play);
    let tick = pair.tick().unwrap();
    let mine = ClientIntent::Mine {
        tick,
        block: cell,
        item,
    };
    both(&mut pair, &mine);
    pair.step();
    pair.step();
    let asked = request(&pair.net, BREAK, Edit::Break { block: cell });
    both(&mut pair, &asked);
    pair.until("both are answered", |pair| {
        (Who::BOTH.iter()).all(|&who| answer(pair.app(who), BREAK).is_some())
    });
    let answers = Who::BOTH.map(|who| answer(pair.app(who), BREAK));
    let accepted = answers.map(|answer| u16::from(answer == Some(EditResult::Accepted)));
    // Whoever the server hears first: one of the two, and one alone.
    let winner = if accepted[0] == 1 {
        Who::Host
    } else {
        Who::Guest
    };
    let one = Who::BOTH.map(|who| u16::from(who == winner));
    expect_of_both(&mut pair, ("edit.accepted", "as it broke"), accepted, one);
    let worn = one.map(|broke| uses - 1 + broke);
    settle(&mut pair);
    let found = wear(&mut pair);
    expect_of_both(&mut pair, ("tool.wear", "before it closed"), found, worn);
    let told = Who::BOTH.map(|who| told_gone(&pair, who, cell));
    assert_eq!(told, [1, 1], "each is told once that it went");
    pair.close();
    let stored = stored_stacks(&case.world_file());
    case.check_total("once closed", &stored, &all);

    let mut pair = Pair::open(&mut case, None, |_| vec![cell]);
    assert_eq!(server_block(&pair.net, cell), Some(BlockId::AIR));
    settle(&mut pair);
    let found = wear(&mut pair);
    expect_of_both(&mut pair, ("tool.wear", "opened again"), found, worn);
    pair.close();
    let stored = stored_stacks(&case.world_file());
    case.check_total("opened and closed again", &stored, &all);
}
