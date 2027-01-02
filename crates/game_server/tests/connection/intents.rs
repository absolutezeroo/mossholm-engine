//! Where what clients ask goes: each link's own player, whatever else comes in the same frame.

use bevy::prelude::*;
use game_protocol::{ClientIntent, Edit, WorldToClient};
use game_server::{Inventory, PackScript, insert_scripts};
use game_sim::Tick;
use game_voxel::{BlockId, BlockPos};
use lightyear::prelude::ControlledBy;

use crate::support::pair::request;
use crate::support::{Guest, Net, Received, send, server_block};

const TOOL: &str = "mossholm_survival:wooden_pickaxe";

/// How many of `item` the host's player has, then the guest's.
fn held(net: &mut Net, item: &str) -> [u32; 2] {
    let host = net.link;
    let world = net.server.world_mut();
    let mut players = world.query::<(&Inventory, &ControlledBy)>();
    let mut held = [0, 0];
    for (inventory, link) in players.iter(world) {
        let of = usize::from(link.owner != host);
        held[of] = (inventory.iter())
            .filter(|(_, stack)| stack.name == item)
            .map(|(_, stack)| u32::from(stack.quantity.get()))
            .sum();
    }
    held
}

/// The view distances `app` was answered.
fn views(app: &App) -> Vec<u8> {
    let messages = &app.world().resource::<Received>().messages;
    let answers = messages.iter().filter_map(|message| match message {
        WorldToClient::ViewDistance { chunks } => Some(*chunks),
        _ => None,
    });
    answers.collect()
}

/// Two players ask in the same frame. A use on a block gives one, a use on none gives five: the guest's second use took
/// the place of its first, its view is the last it asked for, and nothing it asked is done to the host's player.
#[test]
fn what_two_links_ask_in_a_frame_goes_to_the_player_of_each() {
    let mut net = Net::new();
    net.own_player();
    let mut guest = Guest::join(&mut net);
    let shipped = game_content::test_support::shipped();
    let (_, given) = (shipped.items.iter())
        .find(|(_, item)| item.max_stack >= 16)
        .expect("the game has an item that stacks");
    let given = &given.name;
    let source = format!(
        r#"blocks.on_broken(function(event)
            items.give(event.player, "{TOOL}", 1)
        end)
        items.on_used(function(event)
            items.give(event.player, "{given}", if event.at then 1 else 5)
        end)"#
    );
    let script = PackScript {
        name: "ns:test".to_owned(),
        source,
        data_version: 0,
        realms: false,
    };
    insert_scripts(&mut net.server, &[script], &[]);
    // Both stand where players come in.
    let (_, feet) = net.server_players()[0];
    let under = feet.0.block();
    let [first, second] = [1, -1].map(|east| BlockPos::new(under.x + east, under.y - 1, under.z));
    guest.step_until(&mut net, "both have the land", |net, guest| {
        let solid = |cell| server_block(net, cell).is_some_and(|block| block != BlockId::AIR);
        let received = guest.app.world().resource::<Received>();
        solid(first) && solid(second) && received.held.contains(&second.chunk())
    });
    let host = net.client_entity;
    let asked = request(&net, 0, Edit::Break { block: first });
    send(&mut net.client, host, asked);
    let asked = request(&net, 0, Edit::Break { block: second });
    send(&mut guest.app, guest.entity, asked);
    guest.step_until(&mut net, "both have the tool", |net, _| {
        held(net, TOOL) == [1, 1]
    });
    assert_eq!(held(&mut net, given), [0, 0]);

    let tick = net.server.world().resource::<Tick>().0;
    let item = shipped.items.id_of(TOOL).unwrap();
    let uses = |at| ClientIntent::UseItem { tick, item, at };
    send(&mut net.client, host, uses(None));
    for asked in [
        ClientIntent::SetViewDistance { chunks: 5 },
        uses(None),
        ClientIntent::SetViewDistance { chunks: 6 },
        uses(Some(second)),
    ] {
        send(&mut guest.app, guest.entity, asked);
    }
    guest.step_until(&mut net, "all of it is answered", |net, guest| {
        held(net, given).iter().all(|&count| count > 0) && !views(&guest.app).is_empty()
    });
    for _ in 0..30 {
        guest.step(&mut net);
    }
    assert_eq!(held(&mut net, given), [5, 1]);
    assert_eq!(
        (views(&net.client), views(&guest.app)),
        (Vec::new(), vec![6])
    );
}
