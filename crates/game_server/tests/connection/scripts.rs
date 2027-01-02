//! A mod's script, end to end: what a client does is heard by it, and what it asks reaches the
//! client.

use std::num::NonZeroU16;
use std::path::Path;

use game_content::items::{Durability, ItemRegistry};
use game_content::screens::{ScreenDef, ScreenDefs, ValueDef, ValueKind};
use game_net::IntentChannel;
use game_persistence::{DbSettings, ModEntry, WorldDb};
use game_protocol::{BoundedText, ClientIntent, ScreenValue, UiToClient, WorldToClient};
use game_server::{
    ContentRules, Inventory, PackScreens, PackScript, ReservoirRules, ScriptSettings, ServerRights,
    TouchRules, insert_scripts, watch_scripts,
};
use game_server::{MainState as _, RealmBlocks};
use game_sim::{Items, Tick};
use game_voxel::{BlockId, BlockPos, Cell, ItemTypeId};
use lightyear::prelude::MessageSender;

use crate::commands::send_command;
use crate::support::{Net, NetOptions, Received, TempDir, send_break, send_break_at, server_block};

/// A connected player, a server running `source`, and two blocks beside the player: nothing
/// stands in them once broken.
fn with_script(source: &str) -> (Net, [BlockPos; 2]) {
    let mut net = Net::new();
    net.own_player();
    let script = PackScript {
        name: "ns:test".to_owned(),
        source: source.to_owned(),
        data_version: 0,
        realms: false,
    };
    insert_scripts(&mut net.server, &[script], &[]);
    let (_, feet) = net.server_players()[0];
    let under = feet.0.block();
    let cells = [1, -1].map(|east| BlockPos::new(under.x + east, under.y - 1, under.z));
    net.step_until(|net| {
        cells
            .iter()
            .all(|&cell| server_block(net, cell).is_some_and(|block| block != BlockId::AIR))
    });
    (net, cells)
}

/// The blocks the client was told `cell` holds, in order.
fn told(net: &Net, cell: BlockPos) -> Vec<BlockId> {
    let received = net.client.world().resource::<Received>();
    received
        .messages
        .iter()
        .filter_map(|message| match message {
            WorldToClient::BlockChanged { pos, block, .. } if *pos == cell => Some(*block),
            _ => None,
        })
        .collect()
}

/// How many of `item` the one player holds.
fn holds(net: &mut Net, item: &str) -> u32 {
    let (player, _) = net.server_players()[0];
    let inventory = net.server.world().get::<Inventory>(player);
    inventory
        .into_iter()
        .flat_map(Inventory::iter)
        .filter(|(_, stack)| stack.name == item)
        .map(|(_, stack)| u32::from(stack.quantity.get()))
        .sum()
}

#[test]
fn a_script_puts_back_what_a_player_broke() {
    let (mut net, [cell, _]) =
        with_script("blocks.on_broken(function(event) blocks.set(event.at, event.block) end)");
    let before = server_block(&net, cell).expect("loaded");
    send_break(&mut net, 0, cell);
    net.step_until(|net| told(net, cell) == [BlockId::AIR, before]);
    assert_eq!(server_block(&net, cell), Some(before));
}

/// What a break is told with is what the world says, and a change asked for where something else
/// stands is refused, its reason naming what does.
#[test]
fn a_script_hears_what_was_there_and_changes_it_only_as_it_expects() {
    let (mut net, [cell, _]) = with_script(
        r#"local before
        blocks.on_broken(function(event)
            assert(event.was == event.block and event.part == 0)
            local origin = blocks.origin(event.at)
            assert(origin.x == event.origin.x and origin.x == event.at.x)
            -- Not the event's when something else changed in the chunk since.
            assert(event.revision > 0 and blocks.revision(event.at) > 0)
            assert(type(blocks.properties(event.was)) == "table")
            before = event
            blocks.set(event.at, event.was, event.was)
        end)
        server.on_refused(function(event)
            assert(event.command == "blocks.set")
            assert(event.why == "the cell holds mossholm:air")
            blocks.set(before.at, before.was, "mossholm:air")
        end)"#,
    );
    let before = server_block(&net, cell).expect("loaded");
    send_break(&mut net, 0, cell);
    net.step_until(|net| told(net, cell) == [BlockId::AIR, before]);
}

/// The first break gives items, past two commands that are refused; holding them, the player
/// finds the second block put back.
#[test]
fn a_script_gives_items_and_reads_what_is_held() {
    let shipped = game_content::test_support::shipped();
    let (_, kind) = shipped.items.iter().next().expect("the game has items");
    let item = kind.name.clone();
    let source = format!(
        r#"blocks.on_broken(function(event)
            if players.held(event.player) == "{item}" then
                blocks.set(event.at, event.block)
            else
                blocks.set(event.at, "ns:no_such_block")
                items.give(event.player, "ns:no_such_item", 1)
                items.give(event.player, "{item}", 1)
            end
        end)"#
    );
    let (mut net, [first, second]) = with_script(&source);
    let before = server_block(&net, second).expect("loaded");
    assert_eq!(holds(&mut net, &item), 0);
    send_break(&mut net, 0, first);
    net.step_until(|net| holds(net, &item) == 1);
    assert_eq!(server_block(&net, first), Some(BlockId::AIR));
    // Past the pause between two breaks.
    for _ in 0..30 {
        net.step();
    }
    send_break(&mut net, 1, second);
    net.step_until(|net| told(net, second) == [BlockId::AIR, before]);
    assert_eq!(holds(&mut net, &item), 1);
}

/// The first break gives two items. The second asks to take three, more than held: nothing is
/// taken, the refusal is heard, and its handler puts the block back. The third takes both.
#[test]
fn a_script_takes_all_or_nothing_and_hears_why_not() {
    let shipped = game_content::test_support::shipped();
    let (_, kind) = shipped.items.iter().next().expect("the game has items");
    let item = kind.name.clone();
    let source = format!(
        r#"local where
        blocks.on_broken(function(event)
            where = event
            local held = items.count(event.player, "{item}")
            if held == 0 then
                items.give(event.player, "{item}", 2)
            elseif storage.get("asked") then
                items.take(event.player, "{item}", held)
            else
                storage.set("asked", true)
                items.take(event.player, "{item}", held + 1)
            end
        end)
        server.on_refused(function(event)
            if event.command == "items.take" and event.count == 3 then
                blocks.set(where.at, where.block)
            end
        end)"#
    );
    let (mut net, [first, second]) = with_script(&source);
    let before = server_block(&net, second).expect("loaded");
    send_break(&mut net, 0, first);
    net.step_until(|net| holds(net, &item) == 2);
    // Past the pause between two breaks.
    for _ in 0..30 {
        net.step();
    }
    send_break(&mut net, 1, second);
    net.step_until(|net| told(net, second) == [BlockId::AIR, before]);
    assert_eq!(holds(&mut net, &item), 2, "nothing was taken");
    for _ in 0..30 {
        net.step();
    }
    send_break(&mut net, 2, second);
    net.step_until(|net| holds(net, &item) == 0);
}

#[test]
fn a_scripts_timer_puts_back_what_a_player_broke() {
    let (mut net, [cell, _]) = with_script(
        r#"blocks.on_broken(function(event)
            timers.start("back", 1, { at = event.at, block = event.block })
        end)
        timers.on_fired(function(event)
            blocks.set(event.value.at, event.value.block)
        end)"#,
    );
    let before = server_block(&net, cell).expect("loaded");
    send_break(&mut net, 0, cell);
    net.step_until(|net| told(net, cell) == [BlockId::AIR, before]);
    assert_eq!(server_block(&net, cell), Some(before));
}

#[test]
fn a_script_moves_a_player() {
    let (mut net, [cell, _]) = with_script(
        r#"blocks.on_broken(function(event)
            local at = event.at
            players.teleport(event.player, { x = at.x, y = at.y + 1, z = at.z })
        end)"#,
    );
    send_break(&mut net, 0, cell);
    net.step_until(|net| {
        let (_, feet) = net.server_players()[0];
        let stands = feet.0.block();
        (stands.x, stands.z) == (cell.x, cell.z)
    });
}

/// Two breaks arriving together, late, made one pause apart: the second handler counts what the first
/// one's command gave.
#[test]
fn a_handler_sees_what_was_given_before_it_ran() {
    let shipped = game_content::test_support::shipped();
    let (_, kind) = shipped.items.iter().next().expect("the game has items");
    let item = kind.name.clone();
    let source = format!(
        r#"blocks.on_broken(function(event)
            if items.count(event.player, "{item}") == 0 then
                items.give(event.player, "{item}", 1)
            end
        end)"#
    );
    let (mut net, [first, second]) = with_script(&source);
    // Both past for the server, which then does both in the tick they come in.
    let now = net.server.world().resource::<game_sim::Tick>().0;
    let last = now.wrapping_sub(1);
    let pause = game_sim::EDIT_COOLDOWN_TICKS;
    send_break_at(&mut net, 0, first, last.wrapping_sub(pause));
    send_break_at(&mut net, 1, second, last);
    net.step_until(|net| {
        [first, second]
            .iter()
            .all(|&cell| server_block(net, cell) == Some(BlockId::AIR))
    });
    assert_eq!(holds(&mut net, &item), 1);
}

/// The last use of an item is heard while its player holds it still, and it is gone after.
#[test]
fn a_script_reads_what_was_used_at_its_last_use() {
    const TOOL: &str = "mossholm_survival:wooden_pickaxe";
    let source = format!(
        r#"local broken
        blocks.on_broken(function(event)
            broken = event
            items.give(event.player, "{TOOL}", 1)
        end)
        items.on_used(function(event)
            assert(event.item == "{TOOL}")
            assert(items.slot(event.player, 1) ~= nil, "it is gone already")
            blocks.set(broken.at, broken.block)
        end)"#
    );
    let (mut net, [cell, _]) = with_script(&source);
    // One use takes all there are, and leaves nothing: rules of the server alone.
    let mut shipped = game_content::test_support::shipped();
    let kind = shipped.items.id_of(TOOL).unwrap();
    let types = shipped.items.iter().map(|(_, item)| {
        let mut item = item.clone();
        if item.name == TOOL {
            let mut wears = Durability::of(1);
            wears.costs.told = 1;
            item.durability = Some(wears);
        }
        item
    });
    shipped.items = ItemRegistry::new(types.collect(), &shipped.registry).unwrap();
    net.server.insert_resource(Items(shipped.items));
    let before = server_block(&net, cell).expect("loaded");
    send_break(&mut net, 0, cell);
    net.step_until(|net| holds(net, TOOL) == 1);
    let tick = net.client.world().resource::<Tick>().0;
    net.client
        .world_mut()
        .get_mut::<MessageSender<ClientIntent>>(net.client_entity)
        .unwrap()
        .send::<IntentChannel>(ClientIntent::UseItem {
            tick,
            item: kind,
            at: None,
        });
    net.step_until(|net| told(net, cell) == [BlockId::AIR, before]);
    assert_eq!(holds(&mut net, TOOL), 0);
}

/// A call that writes data is made whole or not at all: a take that fails keeps the data written
/// before it from being written, and a stack with data is not taken by name nor counted.
#[test]
fn a_call_that_writes_data_is_made_whole_or_not_at_all() {
    let shipped = game_content::test_support::shipped();
    let (_, kind) = (shipped.items.iter())
        .find(|(_, item)| item.max_stack >= 8)
        .expect("the game has an item that stacks");
    let item = kind.name.clone();
    let source = format!(
        r#"local where
        blocks.on_broken(function(event)
            where = event
            local p = event.player
            local kept = items.data(p, 1)
            if kept == nil then
                items.give(p, "{item}", 2, {{ n = 1 }})
            elseif storage.get("asked") then
                -- One plain item only if the take that failed left the data as it was.
                items.set_data(p, 1, {{ n = kept.n + 1 }})
                items.give(p, "{item}", if kept.n == 1 and items.count(p, "{item}") == 3 then 1 else 7)
            else
                storage.set("asked", true)
                items.set_data(p, 1, {{ n = 5 }})
                items.take(p, "{item}", 1)
            end
        end)
        server.on_refused(function(event)
            if event.command == "items.take" then
                items.give(event.player, "{item}", 3)
                blocks.set(where.at, where.block)
            end
        end)"#
    );
    let (mut net, [first, second]) = with_script(&source);
    let before = server_block(&net, second).expect("loaded");
    send_break(&mut net, 0, first);
    net.step_until(|net| holds(net, &item) == 2);
    // Past the pause between two breaks.
    for _ in 0..30 {
        net.step();
    }
    send_break(&mut net, 1, second);
    // The refusal is heard: three plain items, in a stack of their own, and the block put back.
    net.step_until(|net| holds(net, &item) == 5 && told(net, second) == [BlockId::AIR, before]);
    for _ in 0..30 {
        net.step();
    }
    send_break(&mut net, 2, second);
    net.step_until(|net| holds(net, &item) != 5);
    assert_eq!(holds(&mut net, &item), 6);
}

/// An exchange that cannot give its whole reward takes nothing, and is answered either way.
#[test]
fn a_transaction_is_made_whole_or_not_at_all_and_answered() {
    let shipped = game_content::test_support::shipped();
    let (_, plain) = (shipped.items.iter())
        .find(|(_, item)| item.max_stack >= 8)
        .expect("the game has an item that stacks");
    let (_, bulky) = (shipped.items.iter())
        .find(|(_, item)| item.max_stack == 1)
        .expect("the game has an item that does not stack");
    let (item, tool) = (plain.name.clone(), bulky.name.clone());
    let source = format!(
        r#"local times = 0
        blocks.on_broken(function(event)
            local p = event.player
            times += 1
            if times == 1 then
                items.give(p, "{item}", 2)
            else
                transactions.open("buy", p)
                items.take(p, "{item}", 1)
                items.give(p, "{tool}", 1000)
            end
        end)
        transactions.on_ended(function(e)
            if e.tag == "buy" and not e.done then
                transactions.open("again", e.player)
                items.take(e.player, "{item}", 1)
            elseif e.tag == "again" and e.done then
                items.give(e.player, "{item}", 5)
            end
        end)"#
    );
    let (mut net, [first, second]) = with_script(&source);
    send_break(&mut net, 0, first);
    net.step_until(|net| holds(net, &item) == 2);
    // Past the pause between two breaks.
    for _ in 0..30 {
        net.step();
    }
    send_break(&mut net, 1, second);
    // Two, none of them paid to the exchange that failed, one paid to the next, five given.
    net.step_until(|net| holds(net, &item) == 6);
    assert_eq!(holds(&mut net, &tool), 0);
}

/// A transaction opened twice, then one with a write that cannot be made: nothing of either is done, what is
/// no part of a transaction included, the end says why, and the refusal names the command at fault. One that
/// can be made is followed by the rest of its call.
#[test]
fn a_transaction_that_fails_takes_the_rest_of_its_call_with_it() {
    let shipped = game_content::test_support::shipped();
    let (_, kind) = shipped.items.iter().next().expect("the game has items");
    let source = format!(
        r#"local item, start, up = "{item}", nil, nil
        local refused = {{}}
        local broken
        local function ask(p)
            items.give(p, item, 1)
            players.teleport(p, up)
        end
        local function is_untouched(p)
            return items.count(p, item) == 0 and players.position(p).y == start.y
        end
        blocks.on_broken(function(event)
            broken = event
            start = players.position(event.player)
            up = {{ x = start.x, y = start.y + 3, z = start.z }}
            transactions.open("two", event.player)
            transactions.open("again", event.player)
            ask(event.player)
        end)
        server.on_refused(function(event)
            table.insert(refused, event.command)
        end)
        transactions.on_ended(function(e)
            local p = e.player
            if e.tag == "two" then
                assert(not e.done and e.why == "a call opens one transaction" and is_untouched(p))
                transactions.open("data", p)
                ask(p)
                blocks.set_data({{ x = start.x, y = start.y - 1, z = start.z }}, {{ n = 1 }})
            elseif e.tag == "data" then
                assert(not e.done and e.why == "blocks keep no data here" and is_untouched(p))
                transactions.open("whole", p)
                ask(p)
            else
                assert(e.tag == "whole" and e.done and e.why == nil)
                assert(items.count(p, item) == 1 and players.position(p).y > start.y)
                assert(table.concat(refused, " ") == "transactions.open blocks.set_data")
                blocks.set(broken.at, broken.block)
            end
        end)"#,
        item = kind.name
    );
    let (mut net, [first, _]) = with_script(&source);
    let before = server_block(&net, first).expect("loaded");
    send_break(&mut net, 0, first);
    net.step_until(|net| told(net, first) == [BlockId::AIR, before]);
}

/// Blocks are set all or none, each cell once, and nothing is paid for one that is refused.
#[test]
fn a_transaction_sets_all_its_blocks_or_none() {
    let shipped = game_content::test_support::shipped();
    let (_, kind) = (shipped.items.iter())
        .find(|(_, item)| item.max_stack >= 8)
        .expect("the game has an item that stacks");
    let item = kind.name.clone();
    let source = format!(
        r#"local seen = {{}}
        blocks.on_broken(function(event)
            table.insert(seen, event)
            local p = event.player
            if #seen == 1 then
                items.give(p, "{item}", 2)
                -- The second set cannot be made: the first is not either.
                transactions.open("far", p)
                blocks.set(event.at, event.block)
                blocks.set({{ x = event.at.x, y = 1000000, z = event.at.z }}, event.block)
                items.take(p, "{item}", 1)
            else
                transactions.open("twice", p)
                blocks.set(event.at, event.block)
                blocks.set(event.at, event.block)
            end
        end)
        transactions.on_ended(function(e)
            if e.tag == "far" and not e.done then
                items.give(e.player, "{item}", 1)
            elseif e.tag == "twice" and not e.done then
                transactions.open("both", e.player)
                for _, broken in seen do
                    blocks.set(broken.at, broken.block)
                end
            elseif e.tag == "both" and e.done then
                items.give(e.player, "{item}", 4)
            end
        end)"#
    );
    let (mut net, [first, second]) = with_script(&source);
    let before = [first, second].map(|cell| server_block(&net, cell));
    send_break(&mut net, 0, first);
    // The first call failed whole, its plain gift of two with it: then one was given.
    net.step_until(|net| holds(net, &item) == 1);
    assert_eq!(server_block(&net, first), Some(BlockId::AIR));
    // Past the pause between two breaks.
    for _ in 0..30 {
        net.step();
    }
    send_break(&mut net, 1, second);
    net.step_until(|net| holds(net, &item) == 5);
    assert_eq!([first, second].map(|cell| server_block(&net, cell)), before);
}

/// A block set and filled in one exchange, read back, then emptied: its look follows, and an exchange that
/// asks for more than it takes gives nothing.
#[test]
fn a_script_fills_a_block_and_empties_it() {
    let mut shipped = game_content::test_support::shipped();
    shipped.rules.reservoirs = game_content::blocks::load_reservoirs(&shipped).unwrap();
    let (_, kind) = (shipped.items.iter())
        .find(|(_, item)| item.max_stack >= 8)
        .expect("the game has an item that stacks");
    let item = kind.name.clone();
    let source = format!(
        r#"local water, tank = "mossholm_survival:water", nil
        blocks.on_broken(function(event)
            local p = event.player
            if tank == nil then
                tank = event.at
                transactions.open("fill", p)
                blocks.set(tank, "mossholm_survival:water_tank[level=0]")
                fluids.put(tank, water, 8000)
                items.give(p, "{item}", 1)
            else
                assert(fluids.held(tank) == water and fluids.capacity(tank) == 8000)
                assert(fluids.amount(tank) == 8000 and fluids.space(tank, water) == 0)
                assert(fluids.amount(event.at) == nil)
                transactions.open("more", p)
                items.give(p, "{item}", 1)
                fluids.put(tank, water, 1)
            end
        end)
        transactions.on_ended(function(e)
            if e.tag == "more" and not e.done then
                fluids.take(tank, water, 8000)
                items.give(e.player, "{item}", 2)
            end
        end)"#
    );
    let (mut net, [first, second]) = with_script(&source);
    let rules = ReservoirRules::new(&shipped.rules.reservoirs, &shipped.registry);
    game_server::insert_content_rules(
        &mut net.server,
        std::sync::Arc::new(ContentRules {
            reservoirs: rules.into(),
            ..ContentRules::default()
        }),
    );
    let state = |level: u8| {
        let name = format!("mossholm_survival:water_tank[level={level}]");
        Some(shipped.registry.id_of(&name).expect("a state"))
    };
    send_break(&mut net, 0, first);
    net.step_until(|net| server_block(net, first) == state(15));
    assert_eq!(holds(&mut net, &item), 1);
    // Past the pause between two breaks.
    for _ in 0..30 {
        net.step();
    }
    send_break(&mut net, 1, second);
    net.step_until(|net| server_block(net, first) == state(0));
    assert_eq!(holds(&mut net, &item), 3, "nothing of the one refused");
}

/// What a tick may write of data is counted on every stack it is written on: a gift of several
/// stacks past it gives nothing.
#[test]
fn data_past_what_a_tick_may_write_gives_nothing() {
    let shipped = game_content::test_support::shipped();
    let (_, kind) = (shipped.items.iter())
        .find(|(_, item)| item.max_stack == 1)
        .expect("the game has an item that does not stack");
    let item = kind.name.clone();
    let source = format!(
        r#"local where
        blocks.on_broken(function(event)
            where = event
            -- Some 15 KiB on each of five stacks, past the 64 KiB of a tick.
            items.give(event.player, "{item}", 5, string.rep("x", 15000))
        end)
        server.on_refused(function(event)
            blocks.set(where.at, where.block)
        end)"#
    );
    let (mut net, [first, _]) = with_script(&source);
    let before = server_block(&net, first).expect("loaded");
    send_break(&mut net, 0, first);
    net.step_until(|net| told(net, first) == [BlockId::AIR, before]);
    assert_eq!(holds(&mut net, &item), 0);
}

/// The first break protects both cells for nobody: the second is refused.
#[test]
fn a_protected_area_keeps_a_player_out() {
    let (mut net, [first, second]) = with_script(
        r#"blocks.on_broken(function(event)
            local at = event.at
            areas.protect("here", { x = at.x - 2, y = at.y, z = at.z },
                { x = at.x + 2, y = at.y, z = at.z }, {}, false)
        end)"#,
    );
    let before = server_block(&net, second).expect("loaded");
    send_break(&mut net, 0, first);
    net.step_until(|net| server_block(net, first) == Some(BlockId::AIR));
    // Past the pause between two breaks.
    for _ in 0..30 {
        net.step();
    }
    send_break(&mut net, 1, second);
    for _ in 0..30 {
        net.step();
    }
    assert_eq!(server_block(&net, second), Some(before));
}

/// What the client was told of its screens, in order.
fn told_of_screens(net: &Net) -> Vec<UiToClient> {
    let ui = &net.client.world().resource::<Received>().ui;
    ui.iter()
        .filter(|message| !matches!(message, UiToClient::Slots { .. }))
        .cloned()
        .collect()
}

/// Breaking a block opens a screen with a price; pressing its button breaks the other one.
#[test]
fn a_script_opens_a_screen_and_hears_its_button() {
    let (mut net, [first, second]) = with_script(
        r#"
        blocks.on_broken(function(event)
            storage.set("at", event.at)
            screens.open(event.player, "ns:shop")
            screens.set_number(event.player, "ns:shop", "price", 7)
            screens.set_number(event.player, "ns:shop", "price", 101)
        end)
        screens.on_pressed(function(event)
            assert(event.screen == "ns:shop" and event.action == "buy")
            assert(screens.shown(event.player) == "ns:shop")
            local at = storage.get("at")
            blocks.set({ x = at.x - 2, y = at.y, z = at.z }, "mossholm:air")
        end)
        "#,
    );
    let price = ValueDef {
        name: "price".to_owned(),
        kind: ValueKind::Number { min: 0, max: 100 },
    };
    let shop = ScreenDef {
        values: vec![price],
        actions: vec!["buy".to_owned()],
        ..ScreenDef::default()
    };
    net.server.insert_resource(PackScreens {
        defs: ScreenDefs::new([("ns:shop".to_owned(), shop)].into()),
        inventory: None,
    });
    send_break(&mut net, 0, first);
    net.step_until(|net| told_of_screens(net).len() >= 2);
    for _ in 0..10 {
        net.step();
    }
    // The price past its bounds is not told.
    let opened = [
        UiToClient::OpenScreen {
            session: 1,
            screen: 0,
        },
        UiToClient::ScreenValue {
            session: 1,
            value: 0,
            now: ScreenValue::Number(7),
        },
    ];
    assert_eq!(told_of_screens(&net), opened);
    net.client
        .world_mut()
        .get_mut::<MessageSender<ClientIntent>>(net.client_entity)
        .unwrap()
        .send::<IntentChannel>(ClientIntent::ScreenAction {
            session: 1,
            action: 0,
        });
    net.step_until(|net| server_block(net, second) == Some(BlockId::AIR));
}

/// The first block broken shows a display, whose values are told once with their last; the second hides it. What is
/// asked of one that is not shown, or that is a screen to open, is refused.
#[test]
fn a_script_writes_over_the_game_and_takes_it_away() {
    let (mut net, [first, second]) = with_script(
        r#"
        blocks.on_broken(function(event)
            local player = event.player
            if storage.get("shown") then
                displays.hide(player, "ns:quest")
                return
            end
            storage.set("shown", true)
            displays.set_number(player, "ns:quest", "done", 9)
            displays.show(player, "ns:shop")
            displays.show(player, "ns:gone")
            displays.show(player, "ns:quest")
            for done = 1, 4 do
                displays.set_number(player, "ns:quest", "done", done)
            end
            displays.set_number(player, "ns:quest", "done", 11)
            displays.set_flag(player, "ns:quest", "done", true)
            displays.set_text(player, "ns:quest", "title", "To the mill")
            displays.set_text(player, "ns:quest", "title", string.rep("x", 17))
            displays.set_text(player, "ns:quest", "gone", "x")
        end)
        "#,
    );
    with_quest(&mut net);
    send_break(&mut net, 0, first);
    net.step_until(|net| told_of_screens(net).len() >= 3);
    // Past the pause between two breaks.
    for _ in 0..30 {
        net.step();
    }
    let shown = [
        UiToClient::DisplayShown {
            screen: 0,
            shown: true,
        },
        UiToClient::DisplayValue {
            screen: 0,
            value: 1,
            now: ScreenValue::Number(4),
        },
        UiToClient::DisplayValue {
            screen: 0,
            value: 0,
            now: ScreenValue::Text(BoundedText::new("To the mill").unwrap()),
        },
    ];
    assert_eq!(told_of_screens(&net), shown);
    send_break(&mut net, 1, second);
    net.step_until(|net| told_of_screens(net).len() == 4);
    let hidden = UiToClient::DisplayShown {
        screen: 0,
        shown: false,
    };
    assert_eq!(told_of_screens(&net).last(), Some(&hidden));
}

/// The screens `ns:quest`, which a display may show, and `ns:shop`, which asks something.
fn with_quest(net: &mut Net) {
    let value = |name: &str, kind| ValueDef {
        name: name.to_owned(),
        kind,
    };
    let quest = ScreenDef {
        values: vec![
            value("title", ValueKind::Text { max_length: 16 }),
            value("done", ValueKind::Number { min: 0, max: 10 }),
        ],
        ..ScreenDef::default()
    };
    let shop = ScreenDef {
        actions: vec!["buy".to_owned()],
        ..quest.clone()
    };
    let screens = [("ns:quest".to_owned(), quest), ("ns:shop".to_owned(), shop)];
    net.server.insert_resource(PackScreens {
        defs: ScreenDefs::new(screens.into()),
        inventory: None,
    });
}

/// What the scripts of before showed goes with them: nothing keeps it true. What is asked for a player who left stops
/// nothing.
#[test]
fn a_reload_takes_away_what_scripts_wrote_over_the_game() {
    const SOURCE: &str = r#"
        blocks.on_broken(function(event)
            displays.show(event.player + 1, "ns:quest")
            displays.show(event.player, "ns:quest")
        end)
    "#;
    let (mut net, [cell, _]) = with_script(SOURCE);
    with_quest(&mut net);
    let _folder = watch_on_disk(&mut net, SOURCE, 0);
    send_break(&mut net, 0, cell);
    net.step_until(|net| told_of_screens(net).len() == 1);
    send_command(&mut net, 1, "scripts reload");
    net.step_until(|net| told_of_screens(net).len() == 2);
    let shown = |shown| UiToClient::DisplayShown { screen: 0, shown };
    assert_eq!(told_of_screens(&net), [shown(true), shown(false)]);
}

/// The screen `ns:shop`, which shows an item and a text.
fn with_shown_item(net: &mut Net) {
    let value = |name: &str, kind| ValueDef {
        name: name.to_owned(),
        kind,
    };
    let shop = ScreenDef {
        values: vec![
            value("shown", ValueKind::Item),
            value("why", ValueKind::Text { max_length: 256 }),
        ],
        ..ScreenDef::default()
    };
    net.server.insert_resource(PackScreens {
        defs: ScreenDefs::new([("ns:shop".to_owned(), shop)].into()),
        inventory: None,
    });
}

/// What the client is told when the screen of [`with_shown_item`] shows `item`.
fn shows_item(item: Option<(ItemTypeId, u16)>) -> UiToClient {
    let item = item.map(|(kind, count)| (kind, NonZeroU16::new(count).unwrap()));
    UiToClient::ScreenValue {
        session: 1,
        value: 0,
        now: ScreenValue::Item(item),
    }
}

/// What the client is told when the screen of [`with_shown_item`] shows `text`.
fn shows_text(text: &str) -> UiToClient {
    UiToClient::ScreenValue {
        session: 1,
        value: 1,
        now: ScreenValue::Text(BoundedText::new(text).unwrap()),
    }
}

/// What is asked of a value that shows an item is told in the order it was asked. What is refused tells the
/// client nothing, so what was shown stays, and the script hears each refusal afterwards, in the same order: an
/// unknown item comes before an unknown value, and before a value of another kind.
#[test]
fn a_screen_shows_an_item_until_told_otherwise_and_refusals_are_heard_in_order() {
    let shipped = game_content::test_support::shipped();
    let (kind, item) = shipped.items.iter().next().expect("the game has items");
    let item = &item.name;
    let source = format!(
        r#"blocks.on_broken(function(event)
            local p = event.player
            screens.open(p, "ns:shop")
            screens.set_item(p, "ns:shop", "shown", "{item}", 3)
            screens.set_item(p, "ns:shop", "shown", "ns:nothing", 2)
            screens.set_item(p, "ns:shop", "gone", "ns:nothing")
            screens.set_item(p, "ns:shop", "why", "ns:nothing")
            screens.set_item(p, "ns:shop", "gone", "{item}")
            screens.set_item(p, "ns:shop", "why", "{item}")
            screens.set_item(p, "ns:shop", "why", nil)
            screens.set_item(p, "ns:shop", "shown", nil)
            screens.set_item(p, "ns:shop", "shown", "{item}")
            screens.set_item(p, "ns:shop", "shown", "{item}", 65535)
        end)
        server.on_refused(function(event)
            local told = event.command .. " " .. event.name .. ": " .. event.why
            screens.set_text(event.player, "ns:shop", "why", told)
        end)"#
    );
    let (mut net, [cell, _]) = with_script(&source);
    with_shown_item(&mut net);
    send_break(&mut net, 0, cell);
    let no_item = "no such item, or no count of it";
    let no_value = "the screen has no value \"gone\"";
    let wrong_kind = "the value is not of its kind or past its bounds";
    let refused = |name: &str, why: &str| shows_text(&format!("screens.set_item {name}: {why}"));
    let expected = [
        UiToClient::OpenScreen {
            session: 1,
            screen: 0,
        },
        shows_item(Some((kind, 3))),
        shows_item(None),
        shows_item(Some((kind, 1))),
        shows_item(Some((kind, 65535))),
        refused("shown", no_item),
        refused("gone", no_item),
        refused("why", no_item),
        refused("gone", no_value),
        refused("why", wrong_kind),
        refused("why", wrong_kind),
    ];
    net.step_until(|net| told_of_screens(net).len() >= expected.len());
    for _ in 0..10 {
        net.step();
    }
    assert_eq!(told_of_screens(&net), expected);
}

/// What a call asks a screen to show is not told when the transaction it opened fails.
#[test]
fn a_transaction_that_fails_leaves_the_item_a_screen_shows() {
    let shipped = game_content::test_support::shipped();
    let (kind, item) = shipped.items.iter().next().expect("the game has items");
    let item = &item.name;
    let source = format!(
        r#"local times = 0
        blocks.on_broken(function(event)
            local p = event.player
            times += 1
            if times == 1 then
                screens.open(p, "ns:shop")
                screens.set_item(p, "ns:shop", "shown", "{item}", 3)
            else
                transactions.open("buy", p)
                screens.set_item(p, "ns:shop", "shown", nil)
                items.take(p, "{item}", 1)
            end
        end)
        transactions.on_ended(function(event)
            screens.set_text(event.player, "ns:shop", "why", if event.done then "made" else "not made")
        end)"#
    );
    let (mut net, [first, second]) = with_script(&source);
    with_shown_item(&mut net);
    assert_eq!(holds(&mut net, item), 0, "nothing to take");
    send_break(&mut net, 0, first);
    net.step_until(|net| told_of_screens(net).len() >= 2);
    // Past the pause between two breaks.
    for _ in 0..30 {
        net.step();
    }
    send_break(&mut net, 1, second);
    net.step_until(|net| told_of_screens(net).len() >= 3);
    for _ in 0..10 {
        net.step();
    }
    let expected = [
        UiToClient::OpenScreen {
            session: 1,
            screen: 0,
        },
        shows_item(Some((kind, 3))),
        shows_text("not made"),
    ];
    assert_eq!(told_of_screens(&net), expected);
}

/// A box says of each cell what a question about that cell alone says: the first block of a cell of two, and `false`
/// where the world is not loaded.
#[test]
fn a_box_of_blocks_is_what_each_cell_says() {
    let source = r#"blocks.on_broken(function(event)
        local at = event.at
        local low = { x = at.x - 3, y = at.y - 2, z = at.z - 1 }
        local box = blocks.get_box({ x = at.x + 3, y = at.y + 2, z = at.z + 1 }, low)
        assert(#box == 7 * 5 * 3)
        for dy = 0, 4 do for dz = 0, 2 do for dx = 0, 6 do
            local alone = blocks.get({ x = low.x + dx, y = low.y + dy, z = low.z + dz })
            assert(box[1 + dx + dz * 7 + dy * 7 * 3] == (alone or false))
        end end end
        -- The cell of two blocks, two to the west.
        assert(box[1 + 1 + 1 * 7 + 2 * 7 * 3] == "mossholm_survival:oak_planks")
        local far = blocks.get_box({ x = at.x + 100000, y = at.y, z = at.z },
                                   { x = at.x + 100001, y = at.y, z = at.z })
        assert(#far == 2 and far[1] == false and far[2] == false)
        blocks.set(at, event.block)
    end)"#;
    let (mut net, [cell, west]) = with_script(source);
    let blocks = game_content::test_support::shipped_registry();
    let id = |name: &str| blocks.id_of(name).unwrap();
    let two = Cell {
        first: id("mossholm_survival:oak_planks"),
        second: id("mossholm_survival:amethyst_block"),
    };
    let mut world = net
        .server
        .world_mut()
        .main_state_mut::<RealmBlocks>()
        .unwrap();
    world.set_cell(west, two).expect("loaded");
    let before = server_block(&net, cell).expect("loaded");
    send_break(&mut net, 0, cell);
    net.step_until(|net| told(net, cell) == [BlockId::AIR, before]);
}

/// A server running `scripts`, each a name and its source, whose settings give each pack `commands` a tick, with a
/// connected player and the cell of a block beside it.
fn with_few_commands(commands: usize, scripts: &[(&str, &str)]) -> (Net, BlockPos) {
    let mut net = Net::new();
    net.own_player();
    let mut settings = *net.server.world().resource::<ScriptSettings>();
    settings.limits.pack_tick_commands = commands;
    net.server.insert_resource(settings);
    let scripts: Vec<PackScript> = (scripts.iter())
        .map(|&(name, source)| PackScript {
            name: name.to_owned(),
            source: source.to_owned(),
            data_version: 0,
            realms: false,
        })
        .collect();
    insert_scripts(&mut net.server, &scripts, &[]);
    let (_, feet) = net.server_players()[0];
    let under = feet.0.block();
    let cell = BlockPos::new(under.x + 1, under.y - 1, under.z);
    net.step_until(|net| server_block(net, cell).is_some_and(|block| block != BlockId::AIR));
    (net, cell)
}

/// A mod asks all the commands it may, over and over: another's one command is made all the same. Its own are for a
/// cell apart: those that wait their turn are made too, a tick later.
#[test]
fn a_mod_that_spends_its_commands_leaves_those_of_another() {
    let noisy = r#"blocks.on_broken(function(event)
        local above = { x = event.at.x, y = event.at.y + 3, z = event.at.z }
        for _ = 1, 8 do blocks.set(above, "mossholm:air") end
    end)"#;
    let quiet = r#"blocks.on_broken(function(event)
        blocks.set(event.at, event.block)
    end)"#;
    let scripts = [("noisy:a", noisy), ("noisy:b", noisy), ("quiet:a", quiet)];
    let (mut net, cell) = with_few_commands(8, &scripts);
    let before = server_block(&net, cell).expect("loaded");
    send_break(&mut net, 0, cell);
    net.step_until(|net| told(net, cell).contains(&BlockId::AIR));
    for _ in 0..30 {
        net.step();
    }
    assert_eq!(told(&net, cell), [BlockId::AIR, before]);
}

/// What a handler keeps goes with what it asks: a script that has no commands left does not count as done what
/// the server did not do. Each event writes that it gave an item, and gives it.
#[test]
fn no_event_keeps_what_it_wrote_when_its_commands_are_past_the_quota() {
    let shipped = game_content::test_support::shipped();
    let (_, kind) = (shipped.items.iter())
        .find(|(_, item)| item.max_stack >= 8)
        .expect("the game has an item that stacks");
    let item = kind.name.clone();
    // Four messages heard in one tick, each a gift that is written down with it.
    let source = format!(
        r#"blocks.on_broken(function(event)
            for number = 1, 4 do
                mods.send("ns:gives", "gift", {{ player = event.player }})
            end
        end)
        mods.on_message(function(event)
            local given = (storage.get("given") or 0) + 1
            storage.set("given", given)
            items.give(event.value.player, "{item}", 1)
            -- All four are written: the gifts are to be there.
            assert(given <= 4)
        end)"#
    );
    let (mut net, cell) = with_few_commands(2, &[("ns:gives", source.as_str())]);
    send_break(&mut net, 0, cell);
    net.step_until(|net| told(net, cell).contains(&BlockId::AIR));
    for _ in 0..60 {
        net.step();
    }
    assert_eq!(holds(&mut net, &item), 4, "as many as are written as given");
}

/// An event past the commands of a tick is made whole, and the pack's next one waits its turn: nothing is refused.
#[test]
fn an_event_past_the_ticks_commands_is_made_whole_and_the_next_waits() {
    let source = r#"blocks.on_broken(function(event)
        mods.send("ns:test", "again", { at = event.at, block = event.block })
        blocks.set(event.at, event.block)
        blocks.set(event.at, "mossholm:air")
    end)
    mods.on_message(function(event)
        blocks.set(event.value.at, event.value.block)
    end)"#;
    let (mut net, cell) = with_few_commands(1, &[("ns:test", source)]);
    let before = server_block(&net, cell).expect("loaded");
    send_break(&mut net, 0, cell);
    net.step_until(|net| told(net, cell).len() >= 4);
    for _ in 0..10 {
        net.step();
    }
    let air = BlockId::AIR;
    assert_eq!(told(&net, cell), [air, before, air, before]);
}

/// Breaks the block `east` of the player in the world at `path`, on a server running `source`
/// with what the world kept for it: what that cell then holds.
fn run_on_disk(path: &Path, source: &str, east: i32) -> (Vec<ModEntry>, BlockId) {
    let mut db = WorldDb::open(path, DbSettings::default()).unwrap();
    let kept = db.client.mod_data_blocking().unwrap();
    let (mut net, writer) = Net::with_database(db, NetOptions::default());
    net.own_player();
    let script = PackScript {
        name: "ns:test".to_owned(),
        source: source.to_owned(),
        data_version: 0,
        realms: false,
    };
    insert_scripts(&mut net.server, &[script], &kept);
    let (_, feet) = net.server_players()[0];
    let under = feet.0.block();
    let cell = BlockPos::new(under.x + east, under.y - 1, under.z);
    net.step_until(|net| server_block(net, cell).is_some_and(|block| block != BlockId::AIR));
    let before = server_block(&net, cell).unwrap();
    send_break(&mut net, 0, cell);
    net.step_until(|net| told(net, cell).contains(&BlockId::AIR));
    for _ in 0..3 {
        net.step();
    }
    let held = server_block(&net, cell).unwrap();
    assert!(held == BlockId::AIR || held == before);
    drop(net);
    writer.shutdown().unwrap();
    (kept, held)
}

/// The script counts what is broken and puts back from the second on: the count of one run is
/// there in the next.
#[test]
fn what_a_script_keeps_is_there_after_a_restart() {
    let source = r#"blocks.on_broken(function(event)
        local seen = storage.get("seen") or { broken = 0 }
        seen.broken += 1
        storage.set("seen", seen)
        if seen.broken == 2 then
            blocks.set(event.at, event.block)
        end
    end)"#;
    let temp = TempDir::new("script_storage");
    let path = temp.path().join("world.sqlite");
    let (kept, first) = run_on_disk(&path, source, 1);
    assert_eq!(kept, []);
    assert_eq!(first, BlockId::AIR);
    let (kept, second) = run_on_disk(&path, source, -1);
    let [entry] = kept.as_slice() else {
        panic!("{kept:?}");
    };
    assert_eq!((entry.pack.as_str(), entry.key.as_str()), ("ns", "seen"));
    assert_ne!(second, BlockId::AIR, "the second broken is put back");
}

/// A script's `/name` is typed: it hears it, and answers the player.
#[test]
fn a_script_hears_its_command_and_answers_the_player() {
    let (mut net, _) = with_script(
        r#"
        commands.add("hello")
        commands.on_typed(function(event)
            players.tell(event.player, "hello " .. event.args .. (event.admin and " !" or ""))
        end)
        "#,
    );
    send_command(&mut net, 1, "hello you two");
    let notices = |net: &Net| -> Vec<(String, u8)> {
        let received = net.client.world().resource::<Received>();
        (received.messages.iter())
            .filter_map(|message| match message {
                WorldToClient::Notice { text, seconds } => {
                    Some((text.as_str().to_owned(), *seconds))
                }
                _ => None,
            })
            .collect()
    };
    net.step_until(|net| !notices(net).is_empty());
    assert_eq!(notices(&net), [("hello you two".to_owned(), 8)]);
}

/// What a script gives once it changed the mode goes to the new mode's inventory, what it gave before waits in
/// the old one's, and no script hears a change that a script made.
#[test]
fn a_script_changes_the_mode_then_gives_to_its_inventory() {
    let shipped = game_content::test_support::shipped();
    let (_, kind) = shipped.items.iter().next().expect("the game has items");
    let item = kind.name.clone();
    let source = format!(
        r#"local survival, creative = "mossholm_survival:survival", "mossholm_survival:creative"
        local again = false
        modes.on_changed(function() error("a script made it") end)
        server.on_refused(function(event)
            assert(event.command == "modes.set" and event.name == "ns:none")
            again = true
        end)
        blocks.on_broken(function(event)
            local player = event.player
            if again then
                assert(modes.of(player) == creative)
                assert(modes.rule(player, "free_blocks") and not modes.rule(player, "harmed"))
                modes.set(player, survival)
            else
                modes.set(player, survival)
                items.give(player, "{item}", 1)
                modes.set(player, creative)
                items.give(player, "{item}", 2)
                modes.set(player, "ns:none")
            end
        end)"#
    );
    let (mut net, [first, second]) = with_script(&source);
    send_break(&mut net, 0, first);
    net.step_until(|net| holds(net, &item) == 2);
    // Past the pause between two breaks, the refusal heard.
    for _ in 0..30 {
        net.step();
    }
    send_break(&mut net, 1, second);
    net.step_until(|net| holds(net, &item) == 1);
}

/// Asked before the edit: the block stays and the player is told why. The other, allowed,
/// breaks.
#[test]
fn a_script_refuses_a_break_before_it_is_made() {
    let (mut net, [first, second]) = with_script(
        r#"local kept
        blocks.on_breaking(function(event)
            kept = kept or event.at.x
            if event.at.x == kept then blocks.refuse("kept") end
        end)"#,
    );
    let before = server_block(&net, first).expect("loaded");
    send_break(&mut net, 0, first);
    net.step_until(|net| {
        let received = net.client.world().resource::<Received>();
        (received.messages.iter()).any(|message| {
            matches!(message, WorldToClient::Notice { text, .. } if text.as_str() == "kept")
        })
    });
    assert_eq!(server_block(&net, first), Some(before));
    assert_eq!(told(&net, first), Vec::<BlockId>::new());
    send_break(&mut net, 1, second);
    net.step_until(|net| server_block(net, second) == Some(BlockId::AIR));
}

/// Whether the client was shown a line that holds `part`.
fn is_told(net: &Net, part: &str) -> bool {
    let received = net.client.world().resource::<Received>();
    (received.messages.iter()).any(|message| {
        matches!(message, WorldToClient::Notice { text, .. } if text.as_str().contains(part))
    })
}

/// The first break makes the script run for ever: it is loaded again behind the game, and puts back the second.
#[test]
fn a_script_that_ran_too_long_is_loaded_again() {
    let (mut net, [first, second]) = with_script(
        r#"blocks.on_broken(function(event)
            if event.at.x > players.position(event.player).x then while true do end end
            blocks.set(event.at, event.block)
        end)"#,
    );
    let before = server_block(&net, second).expect("loaded");
    send_break(&mut net, 0, first);
    net.step_until(|net| told(net, first) == [BlockId::AIR]);
    // Past the pause between two breaks.
    for _ in 0..30 {
        net.step();
    }
    send_break(&mut net, 1, second);
    net.step_until(|net| told(net, second) == [BlockId::AIR, before]);
    assert!(!is_told(&net, "stopped"));
}

/// A script that decides runs for ever: nothing it is asked about is done from then on, and who may load the scripts
/// again is told so.
#[test]
fn a_script_that_decides_and_runs_too_long_stays_closed_and_an_admin_is_told() {
    let (mut net, [first, second]) =
        with_script("blocks.on_breaking(function() while true do end end)");
    let owner = (net.server.world().resource::<ServerRights>())
        .rights_of(game_persistence::IdentityProvider::LocalHost);
    net.server.world_mut().entity_mut(net.link).insert(owner);
    let before = [first, second].map(|cell| server_block(&net, cell));
    send_break(&mut net, 0, first);
    net.step_until(|net| is_told(net, "The script ns:test is stopped"));
    for _ in 0..60 {
        net.step();
    }
    send_break(&mut net, 1, second);
    for _ in 0..30 {
        net.step();
    }
    let after = [first, second].map(|cell| server_block(&net, cell));
    assert_eq!(after, before);
}

/// The pack `ns` on the disk, its script `source`, to be loaded again by the player, who owns the world.
fn watch_on_disk(net: &mut Net, source: &str, data_version: u32) -> TempDir {
    let temp = TempDir::new(&format!("script-reload-{data_version}"));
    let pack = temp.path().join("ns");
    std::fs::create_dir_all(pack.join("scripts")).unwrap();
    let manifest =
        format!(r#"(id: "ns", version: "1.0.0", api_version: 1, data_version: {data_version})"#);
    std::fs::write(pack.join("pack.ron"), manifest).unwrap();
    std::fs::write(pack.join("scripts/test.luau"), source).unwrap();
    watch_scripts(&mut net.server, temp.path(), &["ns".to_owned()]);
    let owner = (net.server.world().resource::<ServerRights>())
        .rights_of(game_persistence::IdentityProvider::LocalHost);
    net.server.world_mut().entity_mut(net.link).insert(owner);
    temp
}

/// The scripts loaded again are older than what their pack keeps: they are stopped, and who may load them again is told
/// so, once.
#[test]
fn an_admin_is_told_of_a_script_that_a_reload_stops() {
    const SOURCE: &str = "blocks.on_broken(function() end)";
    let mut net = Net::new();
    net.own_player();
    let newer = PackScript {
        name: "ns:test".to_owned(),
        source: SOURCE.to_owned(),
        data_version: 2,
        realms: false,
    };
    insert_scripts(&mut net.server, &[newer], &[]);
    let _folder = watch_on_disk(&mut net, SOURCE, 1);

    send_command(&mut net, 1, "scripts reload");
    net.step_until(|net| is_told(net, "The script ns:test is stopped"));
    for _ in 0..60 {
        net.step();
    }
    let received = net.client.world().resource::<Received>();
    let told = (received.messages.iter()).filter(|message| {
        matches!(message, WorldToClient::Notice { text, .. } if text.as_str().contains("is stopped"))
    });
    assert_eq!(told.count(), 1);
}

/// The first break gives what a recipe takes, has it made, and drops two of what it took away from
/// the player. The second finds them lying and gives them back.
#[test]
fn a_script_crafts_and_moves_what_lies_on_the_ground() {
    let shipped = game_content::test_support::shipped();
    let recipes = game_content::test_support::shipped_recipes();
    let name = |item| shipped.items.get(item).expect("an item").name.clone();
    // One that only takes and gives, what it gives first being none of what it takes.
    let recipe = (recipes.recipes().iter())
        .find(|recipe| {
            let taken = &recipe.ingredients;
            recipe.chances.is_empty()
                && taken.iter().all(|wanted| {
                    wanted.wears == 0 && wanted.leaves.is_none() && !wanted.keeps_data
                })
                && !(taken.iter()).any(|wanted| wanted.items.contains(&recipe.gives[0].0))
        })
        .expect("the game has such a recipe");
    let gives: String = (recipe.ingredients.iter())
        .map(|wanted| {
            let (item, count) = (name(wanted.items[0]), wanted.count);
            format!("items.give(event.player, \"{item}\", {count})\n")
        })
        .collect();
    let taken = name(recipe.ingredients[0].items[0]);
    let (made, count) = (name(recipe.gives[0].0), u32::from(recipe.gives[0].1));
    let recipe = recipe.name.clone();
    let source = format!(
        r#"blocks.on_broken(function(event)
            local at = event.at
            local low = {{ x = at.x - 7, y = at.y - 6, z = at.z }}
            local high = {{ x = at.x + 7, y = at.y + 9, z = at.z + 12 }}
            if storage.get("made") then
                local found = ground.stacks(low, high)[1]
                if found then
                    ground.give(found.id, event.player, found.count)
                end
            else
                storage.set("made", true)
                {gives}
                items.craft(event.player, "{recipe}", 1)
                ground.drop({{ x = at.x, y = at.y + 3, z = at.z + 6 }}, "{taken}", 2)
            end
        end)"#
    );
    let (mut net, [first, second]) = with_script(&source);
    send_break(&mut net, 0, first);
    net.step_until(|net| holds(net, &made) == count);
    assert_eq!(holds(&mut net, &taken), 0, "what it takes was taken");
    // Past the pause between two breaks, and time to fall.
    for _ in 0..60 {
        net.step();
    }
    send_break(&mut net, 1, second);
    net.step_until(|net| holds(net, &taken) == 2);
}

/// A craft without what it takes, more than a command makes lie, a stack that is not there and an
/// empty slot: each is refused, and nothing is made to lie.
#[test]
fn what_cannot_be_crafted_or_moved_is_refused_and_nothing_lies() {
    let shipped = game_content::test_support::shipped();
    let recipes = game_content::test_support::shipped_recipes();
    let (_, kind) = shipped.items.iter().next().expect("the game has items");
    let (item, too_many) = (kind.name.clone(), u32::from(kind.max_stack) * 16 + 1);
    let recipe = recipes.recipes().first().expect("the game has recipes");
    let recipe = recipe.name.clone();
    let source = format!(
        r#"local where
        local refused = 0
        blocks.on_broken(function(event)
            where = event
            local at = event.at
            items.craft(event.player, "{recipe}", 1)
            ground.drop({{ x = at.x, y = at.y + 3, z = at.z + 6 }}, "{item}", {too_many})
            ground.take(4294967295, 1)
            ground.eject_player(event.player, 1, 1, at)
        end)
        server.on_refused(function(event)
            refused = refused + 1
            local at = where.at
            local low = {{ x = at.x - 7, y = at.y - 6, z = at.z }}
            local high = {{ x = at.x + 7, y = at.y + 9, z = at.z + 12 }}
            if refused == 4 and #ground.stacks(low, high) == 0 then
                items.give(where.player, "{item}", 1)
            end
        end)"#
    );
    let (mut net, [first, _]) = with_script(&source);
    send_break(&mut net, 0, first);
    net.step_until(|net| holds(net, &item) == 1);
}

/// What a script asks of a body is read by the next handler, and each refusal says why in its own words: what is
/// no number or past its bounds, what no pack has, a player who left or is dead.
#[test]
fn what_a_script_asks_of_a_body_is_done_or_refused_with_why() {
    let source = r#"local life, burn = "mossholm_survival:life", "mossholm_survival:burn"
        local where, refused = nil, {}
        commands.add("change")
        commands.add("ask")
        commands.on_typed(function(event)
            local p = event.player
            if event.name == "change" then
                gauges.set(p, life, 7)
                gauges.add(p, life, -2.5)
                statuses.give(p, "m:held", 1)
                return
            end
            assert(gauges.get(p, life) == 4.5)
            assert(statuses.has(p, "m:held") and statuses.left(p, "m:held") <= 1)
            gauges.add(p, life, 0 / 0)
            gauges.set(p, life, 1e9)
            gauges.set(p, "ns:none", 5)
            gauges.set(99, life, 5)
            statuses.take(p, "m:held")
            statuses.take(p, "m:held")
            statuses.give(p, "m:held", 0)
            statuses.give(p, "m:none")
            statuses.give(99, "m:held")
            harms.deal(p, "ns:none", 1)
            harms.deal(p, burn, 0)
            harms.deal(p, burn, 100)
        end)
        harms.on_died(function(event)
            gauges.add(event.player, life, 1)
            statuses.give(event.player, "m:held")
            harms.deal(event.player, burn, 1)
        end)
        local whys = {
            "gauges.add: the amount is no number or past a million",
            "gauges.set: the value is no number or past a million",
            "gauges.set: no gauge \"ns:none\"",
            "gauges.set: the player left",
            "statuses.take: the player does not have that status",
            "statuses.give: a status lasts more than 0 seconds, a million at most",
            "statuses.give: no status \"m:none\"",
            "statuses.give: the player left",
            "harms.deal: no harm \"ns:none\"",
            "harms.deal: a harm takes more than 0, a million at most",
            "gauges.add: the player is dead",
            "statuses.give: the player is dead",
            "harms.deal: the player is dead",
        }
        server.on_refused(function(event)
            table.insert(refused, event.command .. ": " .. event.why)
            assert(refused[#refused] == whys[#refused], refused[#refused])
            if #refused == #whys then
                blocks.set({ x = CELL_X, y = CELL_Y, z = CELL_Z }, "mossholm:air")
            end
        end)"#;
    let mut net = Net::new();
    net.own_player();
    let (_, feet) = net.server_players()[0];
    let under = feet.0.block();
    let cell = BlockPos::new(under.x + 1, under.y - 1, under.z);
    let source = [("CELL_X", cell.x), ("CELL_Y", cell.y), ("CELL_Z", cell.z)]
        .into_iter()
        .fold(source.to_owned(), |source, (name, at)| {
            source.replace(name, &at.to_string())
        });
    let script = PackScript {
        name: "ns:test".to_owned(),
        source,
        data_version: 0,
        realms: false,
    };
    insert_scripts(&mut net.server, &[script], &[]);

    let mut shipped = game_content::test_support::shipped();
    let manifest = game_content::pack::parse_manifest(game_content::test_support::GAME_MANIFEST);
    let harms = game_content::pack_rules::HarmSource {
        dir: game_content::test_support::GAME_DIR,
        manifest: &manifest.unwrap(),
        files: &game_content::test_support::GAME_HARM_FILES,
    };
    let harms = game_content::pack_rules::load_harms(&[harms], &shipped).unwrap();
    let touch = TouchRules::new(&shipped.rules.touch, &harms, &shipped.registry);
    let manifest = game_content::pack::parse_manifest(
        r#"(id: "m", version: "0.1.0", api_version: 1, depends: [(id: "mossholm", version: "*")])"#,
    );
    let statuses = game_content::pack_rules::StatusSource {
        dir: "content/m",
        manifest: &manifest.unwrap(),
        files: &[("held.ron", "(lasts_s: 2, body: (walk: -100))")],
        changes: &[],
    };
    // The shipped fluids, blocks, items and gauges name statuses of their own pack: none is asked about here.
    shipped.rules.fluids.clear();
    shipped.rules.consumed = Default::default();
    shipped.rules.responds = Default::default();
    shipped.rules.held = Default::default();
    shipped.gauges = Default::default();
    let none = game_content::harms::PackHarms::default();
    let statuses = game_content::pack_rules::load_statuses(&[statuses], &shipped, &none).unwrap();
    game_server::insert_content_rules(
        &mut net.server,
        std::sync::Arc::new(ContentRules {
            touch: touch.into(),
            statuses: statuses.into(),
            ..ContentRules::default()
        }),
    );

    net.step_until(|net| server_block(net, cell).is_some_and(|block| block != BlockId::AIR));
    send_command(&mut net, 1, "change");
    send_command(&mut net, 2, "ask");
    net.step_until(|net| server_block(net, cell) == Some(BlockId::AIR));
}

/// Two commands typed in one tick: the handler of the second reads what that of the first changed in each
/// thing the server lends the scripts, its players' inventories, blocks, containers, fluids, lying stacks
/// and creatures. A script that reads anything else stops, and the last block stays.
#[test]
fn a_handler_reads_all_that_the_one_before_it_changed() {
    let temp = TempDir::new("script-lent");
    let options = NetOptions {
        container_rules: true,
        ..NetOptions::default()
    };
    let (mut net, writer, player) =
        crate::items::open_with(&temp.path().join("world.sqlite"), options);
    let mut shipped = game_content::test_support::shipped();
    shipped.rules.reservoirs = game_content::blocks::load_reservoirs(&shipped).unwrap();
    let all = ContentRules::new(&shipped.rules, &shipped.registry, Default::default());
    game_server::insert_content_rules(
        &mut net.server,
        std::sync::Arc::new(ContentRules {
            containers: all.containers,
            opens: all.opens,
            reservoirs: all.reservoirs,
            ..ContentRules::default()
        }),
    );
    let (_, kind) = (shipped.items.iter())
        .find(|(_, item)| item.max_stack >= 8)
        .expect("the game has an item that stacks");
    let (_, feet) = net.server_players()[0];
    let under = feet.0.block();
    let [ready, looked] = [1, -1].map(|east| BlockPos::new(under.x + east, under.y - 1, under.z));
    let source = format!(
        r#"local item, water = "{item}", "mossholm_survival:water"
        local x, y, z = {x}, {y}, {z}
        local chest, tank = {{ x = x + 3, y = y - 1, z = z }}, {{ x = x + 5, y = y - 1, z = z }}
        local low, high = {{ x = x - 6, y = y - 7, z = z }}, {{ x = x + 8, y = y + 8, z = z + 12 }}
        local loaded, hen, revision = false, nil, nil
        local function when_ready()
            if loaded and hen then
                blocks.set({{ x = x + 1, y = y - 1, z = z }}, "mossholm:air")
            end
        end
        commands.add("prepare")
        commands.add("change")
        commands.add("look")
        containers.on_loaded(function()
            loaded = true
            when_ready()
        end)
        creatures.on_made(function(event)
            hen = event.id
            when_ready()
        end)
        commands.on_typed(function(event)
            local p = event.player
            if event.name == "prepare" then
                blocks.set(chest, "mossholm_survival:chest")
                containers.load(chest)
                creatures.spawn("mossholm_survival:hen", {{ x = x + 2, y = y + 2, z = z }})
            elseif event.name == "change" then
                revision = blocks.revision(tank)
                blocks.set(tank, "mossholm_survival:water_tank[level=0]")
                fluids.put(tank, water, 3000)
                containers.give(chest, item, 3)
                items.give(p, item, 2)
                ground.drop({{ x = x + 1, y = y + 2, z = z + 6 }}, item, 4)
                creatures.set_data(hen, {{ n = 5 }})
            else
                assert(string.find(blocks.get(tank), "water_tank", 1, true))
                assert(blocks.revision(tank) ~= revision)
                assert(fluids.held(tank) == water and fluids.amount(tank) == 3000)
                assert(containers.count(chest, item) == 3)
                assert(items.count(p, item) == 2)
                assert(ground.stacks(low, high)[1].count == 4)
                assert(creatures.data(hen).n == 5)
                blocks.set({{ x = x - 1, y = y - 1, z = z }}, "mossholm:air")
            end
        end)"#,
        item = kind.name,
        x = under.x,
        y = under.y,
        z = under.z,
    );
    let script = PackScript {
        name: "ns:test".to_owned(),
        source,
        data_version: 0,
        realms: false,
    };
    insert_scripts(&mut net.server, &[script], &[]);
    net.step_until(|net| {
        [ready, looked]
            .iter()
            .all(|&cell| server_block(net, cell).is_some_and(|block| block != BlockId::AIR))
    });
    send_command(&mut net, 1, "prepare");
    net.step_until(|net| server_block(net, ready) == Some(BlockId::AIR));
    // In one frame of the client: the server reads both in the same tick.
    send_command(&mut net, 2, "change");
    send_command(&mut net, 3, "look");
    net.step_until(|net| server_block(net, looked) == Some(BlockId::AIR));
    crate::items::close(net, writer, player);
}

/// A script makes a creature, reads it, has it trust a player, harms it, then to death, and hears of both.
#[test]
fn a_script_makes_a_creature_and_harms_it_to_death() {
    let temp = TempDir::new("script-creatures");
    crate::items::run(&temp.path().join("world.sqlite"), &mut |net| {
        let shipped = game_content::test_support::shipped();
        let manifest =
            game_content::pack::parse_manifest(game_content::test_support::GAME_MANIFEST);
        let harms = game_content::pack_rules::HarmSource {
            dir: game_content::test_support::GAME_DIR,
            manifest: &manifest.unwrap(),
            files: &game_content::test_support::GAME_HARM_FILES,
        };
        let harms = game_content::pack_rules::load_harms(&[harms], &shipped).unwrap();
        let touch = TouchRules::new(&shipped.rules.touch, &harms, &shipped.registry);
        game_server::insert_content_rules(
            &mut net.server,
            std::sync::Arc::new(ContentRules {
                touch: touch.into(),
                ..ContentRules::default()
            }),
        );
        let source = r#"local hen, cell, who = "mossholm_survival:hen", nil, nil
            commands.add("go")
            commands.on_typed(function(event)
                who = event.player
                local feet = players.position(event.player)
                cell = { x = feet.x + 1, y = feet.y - 1, z = feet.z }
                creatures.spawn(hen, { x = feet.x + 2, y = feet.y + 2, z = feet.z }, "prey")
            end)
            creatures.on_made(function(event)
                assert(event.tag == "prey" and event.kind == hen)
                assert(creatures.get(event.id).kind == hen)
                assert(creatures.around(event.at, 4, hen)[1].id == event.id)
                assert(creatures.gauge(event.id, "mossholm_survival:life") == 4)
                creatures.set_data(event.id, { name = "one" })
                creatures.set_trust(event.id, who, 40)
                creatures.harm(event.id, "mossholm_survival:burn", 1)
            end)
            creatures.on_harmed(function(event)
                assert(event.harm == "mossholm_survival:burn" and event.by == nil)
                assert(creatures.trust(event.id, who) == 40)
                creatures.harm(event.id, "mossholm_survival:burn", 100)
            end)
            creatures.on_died(function(event)
                assert(event.kind == hen and event.by == nil)
                assert(creatures.get(event.id) == nil)
                assert(creatures.data(event.id).name == "one")
                blocks.set(cell, "mossholm:air")
            end)"#;
        let script = PackScript {
            name: "ns:test".to_owned(),
            source: source.to_owned(),
            data_version: 0,
            realms: false,
        };
        insert_scripts(&mut net.server, &[script], &[]);
        let (_, feet) = net.server_players()[0];
        let under = feet.0.block();
        let cell = BlockPos::new(under.x + 1, under.y - 1, under.z);
        net.step_until(|net| server_block(net, cell).is_some_and(|block| block != BlockId::AIR));
        send_command(net, 1, "go");
        net.step_until(|net| server_block(net, cell) == Some(BlockId::AIR));
    });
}
