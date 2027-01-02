//! Items: given by command, saved with the tick that gave them, there again after the
//! server restarts.

use std::collections::BTreeMap;

use game_net::IntentChannel;
use game_persistence::{DbSettings, WorldDb, WriterThread};
use game_protocol::{ClientIntent, CommandOutcome, Container, PlayerId, ReplyText, UiToClient};
use game_server::{ChunkSaves, Inventory};
use game_sim::{Items, Tick};
use game_voxel::{BlockId, BlockPos};
use lightyear::prelude::MessageSender;

use crate::commands::{command_replies, send_command};
use crate::support::{
    Net, NetOptions, Received, TempDir, leave, send_break, server_block, session_player,
};

/// Every stack of the one player online, as `(slot, type, quantity)`, and their ids.
fn stacks(net: &mut Net) -> (Vec<(u16, String, u16)>, Vec<u64>) {
    let world = net.server.world_mut();
    let inventories: Vec<Inventory> = world.query::<&Inventory>().iter(world).cloned().collect();
    assert_eq!(inventories.len(), 1, "one player: {inventories:?}");
    let inventory = &inventories[0];
    let held = inventory
        .iter()
        .map(|(slot, stack)| (slot, stack.name.clone(), stack.quantity.get()))
        .collect();
    let ids = inventory
        .iter()
        .map(|(_, stack)| stack.item.get())
        .collect();
    (held, ids)
}

/// What the client's copy of its inventory holds, as the UI channel's messages say: the first
/// one empties it (and any sent whole again), each one sets or empties slots.
/// `(slot, id, quantity)`.
pub(crate) fn told(net: &Net) -> Vec<(u16, u64, u16)> {
    let received = &net.client.world().resource::<Received>().ui;
    let mut held = BTreeMap::new();
    for (index, message) in received.iter().enumerate() {
        let UiToClient::Slots {
            container: Container::Player,
            clear,
            changes,
            ..
        } = message
        else {
            continue;
        };
        assert!(index > 0 || *clear, "the first empties: {received:?}");
        if *clear {
            held.clear();
        }
        for change in changes.as_slice() {
            match change.stack {
                Some(stack) => held.insert(change.slot, (stack.item.get(), stack.count.get())),
                None => held.remove(&change.slot),
            };
        }
    }
    held.into_iter()
        .map(|(slot, (item, count))| (slot, item, count))
        .collect()
}

/// The server's inventory as [`told`] gives the client's.
pub(crate) fn held_by_server(net: &mut Net) -> Vec<(u16, u64, u16)> {
    let (held, ids) = stacks(net);
    held.iter()
        .zip(ids)
        .map(|((slot, _, count), id)| (*slot, id, *count))
        .collect()
}

/// Whether something of `player` waits for the database.
pub(crate) fn unconfirmed(net: &Net, player: PlayerId) -> bool {
    let saves = net.server.world().resource::<ChunkSaves>();
    saves.is_player_unconfirmed(player)
}

/// A server on the file at `path`, in a world that allows cheats, with its host in game and saved.
pub(crate) fn open(path: &std::path::Path) -> (Net, WriterThread, PlayerId) {
    open_with(path, NetOptions::default())
}

/// [`open`] with these `options`, the host and the cheats added.
pub(crate) fn open_with(
    path: &std::path::Path,
    options: NetOptions,
) -> (Net, WriterThread, PlayerId) {
    let db = WorldDb::open(path, DbSettings::default()).unwrap();
    let options = NetOptions {
        host_link: true,
        allow_cheats: true,
        ..options
    };
    let (mut net, writer) = Net::with_database(db, options);
    net.step_until(|net| session_player(net).is_some());
    let player = session_player(&mut net).unwrap().0.player;
    net.step_until(|net| !unconfirmed(net, player));
    (net, writer, player)
}

/// `player` leaves, its saves are waited for and the database closes.
pub(crate) fn close(mut net: Net, writer: WriterThread, player: PlayerId) {
    leave(&mut net);
    net.step_until(|net| !unconfirmed(net, player));
    assert!(
        !net.server.world().resource::<ChunkSaves>().halted(),
        "every operation was where the database had it"
    );
    drop(net);
    writer.shutdown().unwrap();
}

/// Does `play` between [`open`] and [`close`], what it did saved before the player leaves.
pub(crate) fn run(path: &std::path::Path, play: &mut dyn FnMut(&mut Net)) {
    let (mut net, writer, player) = open(path);
    play(&mut net);
    net.step_until(|net| !unconfirmed(net, player));
    close(net, writer, player);
}

/// Sends `line` and returns its answer.
pub(crate) fn command(net: &mut Net, request: u32, line: &str) -> CommandOutcome {
    let before = command_replies(net).len();
    send_command(net, request, line);
    net.step_until(|net| command_replies(net).len() > before);
    command_replies(net).pop().unwrap().1
}

fn given(name: &str, count: &str) -> CommandOutcome {
    CommandOutcome::Done(ReplyText::new("mossholm.give.done", &[name, count]))
}

#[test]
fn a_player_keeps_what_it_was_given_across_restarts() {
    const PICK: &str = "mossholm_survival:wooden_pickaxe";
    const BLOCK: &str = "mossholm_survival:amethyst_block";
    let temp = TempDir::new("player-items");
    let path = temp.path().join("world.sqlite");
    let expected = [
        (0, PICK.to_owned(), 1),
        (1, PICK.to_owned(), 1),
        (2, BLOCK.to_owned(), 99),
        (3, BLOCK.to_owned(), 61),
    ];
    let mut ids = Vec::new();
    run(&path, &mut |net| {
        // A tool wears and never stacks; a block stacks to 99, then into a free slot; more of
        // it tops the last stack up.
        assert_eq!(command(net, 1, "give wooden_pickaxe 2"), given(PICK, "2"));
        assert_eq!(
            command(net, 2, "give amethyst_block 150"),
            given(BLOCK, "150")
        );
        assert_eq!(
            command(net, 3, "give amethyst_block 10"),
            given(BLOCK, "10")
        );
        let (held, given_ids) = stacks(net);
        assert_eq!(held, expected);
        ids = given_ids;
        // The client was told the same, as it happened.
        let server = held_by_server(net);
        net.step_until(|net| told(net) == server);
    });
    run(&path, &mut |net| {
        let (held, stored_ids) = stacks(net);
        assert_eq!(held, expected);
        assert_eq!(stored_ids, ids);
        // On joining, the whole inventory.
        let server = held_by_server(net);
        net.step_until(|net| told(net) == server);
    });
}

/// The uses taken from each stack of the one player online, as the server holds it.
fn worn(net: &mut Net) -> Vec<u16> {
    let world = net.server.world_mut();
    let mut inventories = world.query::<&Inventory>();
    inventories
        .iter(world)
        .flat_map(|inventory| inventory.iter().map(|(_, stack)| stack.wear))
        .collect()
}

/// The wear the client was last told of the stack in `slot`.
fn told_wear(net: &Net, slot: u16) -> Option<u16> {
    let received = &net.client.world().resource::<Received>().ui;
    received
        .iter()
        .rev()
        .find_map(|message| {
            let UiToClient::Slots { changes, .. } = message else {
                return None;
            };
            let change = changes
                .as_slice()
                .iter()
                .find(|change| change.slot == slot)?;
            Some(change.stack.map(|stack| stack.wear))
        })
        .flatten()
}

/// Through the edit, the item system, the tick's transaction and the client: the tool a block
/// was mined with loses a use, and still has lost it after a restart.
#[test]
fn a_mined_block_wears_the_tool_it_was_mined_with() {
    const PICK: &str = "mossholm_survival:wooden_pickaxe";
    let temp = TempDir::new("tool-wear");
    let path = temp.path().join("world.sqlite");
    run(&path, &mut |net| {
        assert_eq!(command(net, 1, "give wooden_pickaxe 1"), given(PICK, "1"));
        let item = net.server.world().resource::<Items>().id_of(PICK);
        let (_, feet) = net.server_players()[0];
        let below = feet.0.block();
        let block = BlockPos::new(below.x, below.y - 1, below.z);
        let tick = net.client.world().resource::<Tick>().0;
        net.client
            .world_mut()
            .get_mut::<MessageSender<ClientIntent>>(net.client_entity)
            .unwrap()
            .send::<IntentChannel>(ClientIntent::Mine { tick, block, item });
        send_break(net, 0, block);
        net.step_until(|net| server_block(net, block) == Some(BlockId::AIR));
        net.step_until(|net| told_wear(net, 0) == Some(1));
        assert_eq!(worn(net), [1]);
    });
    run(&path, &mut |net| assert_eq!(worn(net), [1]));
}
