//! Items (step I2): given by command, saved with the tick that gave them, there again after the
//! server restarts.

use game_persistence::{DbSettings, WorldDb};
use game_protocol::{CommandOutcome, ReplyText};
use game_server::Inventory;
use game_server::world::ChunkSaves;

use crate::commands::{command_replies, send_command};
use crate::support::{Net, NetOptions, TempDir, leave, session_player};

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

/// Runs a server on the file at `path` as its host, in a world that allows cheats, does `play`
/// once the player is saved, lets it leave, waits for its saves and closes the database.
fn run(path: &std::path::Path, play: &mut dyn FnMut(&mut Net)) {
    let db = WorldDb::open(path, DbSettings::default()).unwrap();
    let options = NetOptions {
        host_link: true,
        allow_cheats: true,
        ..NetOptions::default()
    };
    let (mut net, writer) = Net::with_database(db, options);
    net.step_until(|net| session_player(net).is_some());
    let player = session_player(&mut net).unwrap().0.player;
    let unconfirmed = |net: &Net| {
        net.server
            .world()
            .resource::<ChunkSaves>()
            .is_player_unconfirmed(player)
    };
    net.step_until(|net| !unconfirmed(net));
    play(&mut net);
    net.step_until(|net| !unconfirmed(net));
    leave(&mut net);
    net.step_until(|net| !unconfirmed(net));
    assert!(
        !net.server.world().resource::<ChunkSaves>().halted(),
        "every operation was where the database had it"
    );
    drop(net);
    writer.shutdown().unwrap();
}

/// Sends `line` and returns its answer.
fn command(net: &mut Net, request: u32, line: &str) -> CommandOutcome {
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
    });
    run(&path, &mut |net| {
        let (held, stored_ids) = stacks(net);
        assert_eq!(held, expected);
        assert_eq!(stored_ids, ids);
    });
}
