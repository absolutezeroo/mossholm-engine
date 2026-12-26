//! A mod's script, end to end: what a client does is heard by it, and what it asks reaches the
//! client.

use game_protocol::WorldToClient;
use game_server::{Inventory, PackScript, ScriptSettings, insert_scripts};
use game_voxel::{BlockId, BlockPos};

use crate::support::{Net, Received, send_break, server_block};

/// A connected player, a server running `source`, and two blocks beside the player: nothing
/// stands in them once broken.
fn with_script(source: &str) -> (Net, [BlockPos; 2]) {
    let mut net = Net::new();
    net.own_player();
    let script = PackScript {
        name: "ns:test".to_owned(),
        source: source.to_owned(),
    };
    insert_scripts(&mut net.server, &[script]);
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

#[test]
fn commands_past_the_ticks_share_are_refused() {
    let mut net = Net::new();
    net.own_player();
    let mut settings = *net.server.world().resource::<ScriptSettings>();
    settings.commands_per_tick = 1;
    net.server.insert_resource(settings);
    let source = r#"blocks.on_broken(function(event)
        blocks.set(event.at, event.block)
        blocks.set(event.at, "mossholm:air")
    end)"#;
    let script = PackScript {
        name: "ns:test".to_owned(),
        source: source.to_owned(),
    };
    insert_scripts(&mut net.server, &[script]);
    let (_, feet) = net.server_players()[0];
    let under = feet.0.block();
    let cell = BlockPos::new(under.x + 1, under.y - 1, under.z);
    net.step_until(|net| server_block(net, cell).is_some_and(|block| block != BlockId::AIR));
    let before = server_block(&net, cell).expect("loaded");
    send_break(&mut net, 0, cell);
    net.step_until(|net| told(net, cell) == [BlockId::AIR, before]);
    assert_eq!(
        server_block(&net, cell),
        Some(before),
        "the second was refused"
    );
}
