//! Stacks lying in the world over the real link (ADR 0091): what a player throws is told to its client, comes
//! back to who walks over it, and is still there after a restart.

use std::num::NonZeroU16;

use game_content::loot::PackLoot;
use game_content::worldgen::WorldBiomes;
use game_protocol::{ItemId, LyingEvent, MoveInput, Seen, SlotAction, WorldToClient};
use game_server::{MainState as _, RealmBlocks};
use game_server::{PackScript, insert_scripts};
use game_voxel::{BlockId, BlockPos};

use crate::items::{command, held_by_server, run, told};
use crate::slots::{ask, counts, here, told_revision};
use crate::support::{Net, Received, TempDir, break_and_save, hold_move, server_block};

/// Every event of a lying stack the client was told, in order.
fn events(net: &Net) -> Vec<LyingEvent> {
    let received = &net.client.world().resource::<Received>().messages;
    let told = received.iter().filter_map(|message| match message {
        WorldToClient::Lying { events } => Some(events.as_slice().to_vec()),
        _ => None,
    });
    told.flatten().collect()
}

/// Throws `count` of what the client holds in the slot 0.
pub(crate) fn throw(net: &mut Net, count: u16) {
    let (_, item, held) = told(net)[0];
    let action = SlotAction::Drop {
        from: Seen {
            at: here(0),
            item: ItemId::new(item).unwrap(),
            count: NonZeroU16::new(held).unwrap(),
            revision: told_revision(net).0,
        },
        count: NonZeroU16::new(count).unwrap(),
    };
    ask(net, action);
}

fn looks(net: &mut Net, pitch: i8) {
    let input = MoveInput {
        pitch,
        ..MoveInput::default()
    };
    hold_move(net, input);
    net.steps(10);
}

#[test]
fn what_is_thrown_at_ones_feet_comes_back() {
    let temp = TempDir::new("thrown-back");
    let path = temp.path().join("world.sqlite");
    run(&path, &mut |net| {
        command(net, 1, "give amethyst_block 10");
        net.step_until(|net| counts(net) == [(0, 10)]);
        looks(net, -127);
        throw(net, 4);
        net.step_until(|net| counts(net) == [(0, 6)]);
        net.step_until(|net| counts(net) == [(0, 10)]);
        assert_eq!(told(net), held_by_server(net));
        let events = events(net);
        assert!(
            matches!(events.first(), Some(LyingEvent::Came(stack)) if stack.count.get() == 4),
            "{events:?}"
        );
        assert!(
            matches!(events.last(), Some(LyingEvent::Taken { left: 0, .. })),
            "{events:?}"
        );
    });
}

/// The stack a script hears picked up is the one it heard thrown, and what it gives for it is heard by none.
#[test]
fn a_script_hears_what_is_thrown_then_picked_up() {
    let script = PackScript {
        name: "ns:test".to_owned(),
        source: r#"local thrown
            ground.on_thrown(function(event) thrown = event end)
            ground.on_picked_up(function(event)
                assert(event.id == thrown.id and event.item == thrown.item)
                assert(event.player == thrown.player and event.count == thrown.count)
                assert(event.source == "player")
                items.give(event.player, "mossholm_survival:amber_lamp", event.count)
            end)"#
            .to_owned(),
        data_version: 0,
        realms: false,
    };
    let temp = TempDir::new("thrown-heard");
    let path = temp.path().join("world.sqlite");
    run(&path, &mut |net| {
        insert_scripts(&mut net.server, std::slice::from_ref(&script), &[]);
        command(net, 1, "give amethyst_block 10");
        net.step_until(|net| counts(net) == [(0, 10)]);
        looks(net, -127);
        throw(net, 4);
        net.step_until(|net| counts(net) == [(0, 10), (1, 4)]);
        net.steps(20);
        assert_eq!(counts(net), [(0, 10), (1, 4)]);
    });
}

#[test]
fn what_lies_there_is_there_after_a_restart() {
    let temp = TempDir::new("thrown-kept");
    let path = temp.path().join("world.sqlite");
    let mut rested = None;
    run(&path, &mut |net| {
        command(net, 1, "give amethyst_block 10");
        net.step_until(|net| counts(net) == [(0, 10)]);
        looks(net, 0);
        throw(net, 10);
        net.step_until(|net| {
            rested = events(net).iter().find_map(|event| match event {
                LyingEvent::Rests { at, .. } => Some(*at),
                _ => None,
            });
            rested.is_some()
        });
        assert_eq!(counts(net), []);
    });
    run(&path, &mut |net| {
        net.step_until(|net| !events(net).is_empty());
        let events = events(net);
        assert!(
            matches!(
                events[..],
                [LyingEvent::Here(stack)] if stack.count.get() == 10 && Some(stack.at) == rested
            ),
            "{events:?}, left at {rested:?}"
        );
        assert_eq!(counts(net), []);
    });
}

/// A block that asks for no tool, and gives itself.
const PLANKS: &str = "mossholm_survival:oak_planks";

/// Has blocks give what the packs say, and puts [`PLANKS`] beside the player, at its feet: where.
fn with_planks(net: &mut Net) -> BlockPos {
    let shipped = game_content::test_support::shipped();
    let land = crate::support::worldgen(&shipped.registry);
    game_server::insert_loot(
        &mut net.server,
        &PackLoot::default(),
        &WorldBiomes::of(&land),
    );
    (net.server.world_mut()).remove_resource::<game_server::AsksNoInventory>();
    let (_, feet) = net.server_players()[0];
    let feet = feet.0.block();
    let beside = BlockPos::new(feet.x + 1, feet.y, feet.z);
    let block = shipped.registry.id_of(PLANKS).unwrap();
    net.step_until(|net| server_block(net, beside).is_some());
    let mut world = net
        .server
        .world_mut()
        .main_state_mut::<RealmBlocks>()
        .unwrap();
    world.set_block(beside, block).unwrap();
    beside
}

/// Has the player go to what came to rest, until it holds `count` of one thing: what is tossed goes any way, and may
/// lie out of reach.
fn walk_to(net: &mut Net, count: u16) {
    net.step_until(|net| {
        let rested = events(net).iter().find_map(|event| match event {
            LyingEvent::Rests { at, .. } => Some(*at),
            _ => None,
        });
        net.hold = rested.or(net.hold);
        counts(net) == [(0, count)]
    });
    // One that is held cannot leave.
    net.hold = None;
}

/// What a script makes of what a block gives is what its player picks up. It reads who broke it, and the cell as it
/// is by then.
#[test]
fn a_script_changes_what_a_broken_block_gives() {
    const FOUND: &str = "mossholm_survival:amber_lamp";
    let script = PackScript {
        name: "ns:test".to_owned(),
        source: format!(
            r#"items.on_block_gives(function(event)
                assert(event.block == "{PLANKS}" and event.way == "broken" and not event.tool)
                assert(players.position(event.player) and items.count(event.player, "{PLANKS}") == 0)
                assert(blocks.get(event.at) == "mossholm:air")
                assert(#event.gives == 1 and event.gives[1].item == "{PLANKS}")
                items.give_less("{PLANKS}", 1)
                items.give_more("{FOUND}", 3)
            end)"#
        ),
        data_version: 0,
        realms: false,
    };
    let temp = TempDir::new("block-gives-more");
    let path = temp.path().join("world.sqlite");
    run(&path, &mut |net| {
        insert_scripts(&mut net.server, std::slice::from_ref(&script), &[]);
        let beside = with_planks(net);
        break_and_save(net, 1, beside);
        walk_to(net, 3);
        assert_eq!(told(net), held_by_server(net));
    });
}

/// A block broken in a mode whose blocks give: what it gives lies where it was, comes to who
/// broke it as it walks up, and is still theirs after a restart, the block being gone.
#[test]
fn what_a_broken_block_gives_is_picked_up_and_kept() {
    let temp = TempDir::new("block-gives");
    let path = temp.path().join("world.sqlite");
    let mut broken = None;
    run(&path, &mut |net| {
        let beside = with_planks(net);
        break_and_save(net, 1, beside);
        walk_to(net, 1);
        assert_eq!(told(net), held_by_server(net));
        broken = Some(beside);
    });
    run(&path, &mut |net| {
        net.step_until(|net| counts(net) == [(0, 1)]);
        // Its chunk may come after what the player holds.
        net.step_until(|net| server_block(net, broken.unwrap()) == Some(BlockId::AIR));
    });
}

/// What a script adds with data to what a block gives is a stack like any other: picked up, it says what it carries, and
/// it is there with it after a restart.
#[test]
fn what_a_script_adds_to_a_block_carries_its_data() {
    const FOUND: &str = "mossholm_survival:amber_lamp";
    let script = PackScript {
        name: "ns:test".to_owned(),
        source: format!(
            r#"items.on_block_gives(function(event)
                items.give_less("{PLANKS}", 1)
                items.give_more("{FOUND}", 2, {{ of = event.player }}, {{ "a line" }})
            end)
            local function read(player)
                local kept = items.data(player, 1)
                if kept then players.tell(player, "it says " .. kept.of) end
            end
            ground.on_picked_up(function(event)
                assert(event.source == "block")
                read(event.player)
            end)
            blocks.on_broken(function(event) read(event.player) end)"#
        ),
        data_version: 0,
        realms: false,
    };
    let said = |net: &Net| {
        let received = &net.client.world().resource::<Received>().messages;
        received.iter().any(|message| {
            matches!(message, WorldToClient::Notice { text, .. } if text.as_str().starts_with("it says "))
        })
    };
    let temp = TempDir::new("block-gives-data");
    let path = temp.path().join("world.sqlite");
    run(&path, &mut |net| {
        insert_scripts(&mut net.server, std::slice::from_ref(&script), &[]);
        let beside = with_planks(net);
        break_and_save(net, 1, beside);
        walk_to(net, 2);
        net.step_until(|net| said(net));
        assert_eq!(told(net), held_by_server(net));
    });
    run(&path, &mut |net| {
        insert_scripts(&mut net.server, std::slice::from_ref(&script), &[]);
        net.step_until(|net| counts(net) == [(0, 2)]);
        // Another block, for the script to read what is held.
        let beside = with_planks(net);
        break_and_save(net, 1, beside);
        net.step_until(|net| said(net));
    });
}
