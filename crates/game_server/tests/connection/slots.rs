//! Slot actions and screens over the real link: what a client asks is done by the server,
//! journaled and told back; one that no longer matches changes nothing and brings the inventory
//! again; the inventory screen is opened only by the server, when asked.

use std::num::NonZeroU16;

use game_net::IntentChannel;
use game_protocol::{ClientIntent, Container, ItemId, Seen, SlotAction, SlotRef, UiToClient};
use game_server::SelectedSlot;
use lightyear::prelude::MessageSender;

use crate::items::{command, held_by_server, run, told};
use crate::support::{Net, Received, TempDir};

fn intent(net: &mut Net, intent: ClientIntent) {
    net.client
        .world_mut()
        .get_mut::<MessageSender<ClientIntent>>(net.client_entity)
        .unwrap()
        .send::<IntentChannel>(intent);
}

pub(crate) fn ask(net: &mut Net, action: SlotAction) {
    intent(net, ClientIntent::Slot(action));
}

/// The `(session, screen)` of every screen the client was told to open.
fn opened(net: &Net) -> Vec<(u16, u16)> {
    net.client
        .world()
        .resource::<Received>()
        .ui
        .iter()
        .filter_map(|message| match *message {
            UiToClient::OpenScreen { session, screen } => Some((session, screen)),
            _ => None,
        })
        .collect()
}

pub(crate) fn here(slot: u16) -> SlotRef {
    SlotRef {
        container: Container::Player,
        slot,
    }
}

/// The revision the client was told last, and how many times it was sent the whole inventory.
pub(crate) fn told_revision(net: &Net) -> (u32, usize) {
    let mut revision = 0;
    let mut wholes = 0;
    for message in &net.client.world().resource::<Received>().ui {
        if let UiToClient::Slots {
            revision: now,
            clear,
            ..
        } = message
        {
            revision = *now;
            wholes += usize::from(*clear);
        }
    }
    (revision, wholes)
}

/// `(slot, quantity)` of what the client holds.
pub(crate) fn counts(net: &Net) -> Vec<(u16, u16)> {
    told(net).iter().map(|&(slot, _, n)| (slot, n)).collect()
}

#[test]
fn a_clients_slot_actions_are_done_by_the_server_and_a_stale_one_resends() {
    let temp = TempDir::new("slot-actions");
    let path = temp.path().join("world.sqlite");
    run(&path, &mut |net| {
        command(net, 1, "give amethyst_block 10");
        net.step_until(|net| counts(net) == [(0, 10)]);
        let (revision, wholes) = told_revision(net);
        let (slot, item, _) = told(net)[0];
        let part = SlotAction::Move {
            from: Seen {
                at: here(slot),
                item: ItemId::new(item).unwrap(),
                count: NonZeroU16::new(10).unwrap(),
                revision,
            },
            to: here(5),
            count: NonZeroU16::new(4).unwrap(),
        };
        ask(net, part.clone());
        net.step_until(|net| counts(net) == [(0, 6), (5, 4)]);
        assert_eq!(told_revision(net).1, wholes, "only the slots that changed");

        // Asked twice again, it no longer matches: nothing changes, and the whole inventory
        // comes back.
        ask(net, part.clone());
        ask(net, part);
        net.step_until(|net| told_revision(net).1 > wholes);
        assert_eq!(counts(net), [(0, 6), (5, 4)]);
        let client = told(net);
        assert_eq!(client, held_by_server(net));

        // Out of range and not answered yet: nothing changes.
        ask(net, SlotAction::SelectHotbar { slot: 250 });
        ask(net, SlotAction::QuickStack);
        ask(net, SlotAction::SelectHotbar { slot: 3 });
        net.step_until(|net| {
            let world = net.server.world_mut();
            world
                .query::<&SelectedSlot>()
                .iter(world)
                .any(|selected| selected.0 == 3)
        });
        assert_eq!(client, held_by_server(net));
    });
    run(&path, &mut |net| {
        net.step_until(|net| counts(net) == [(0, 6), (5, 4)]);
    });
}

/// Each asking opens a new session on the pack's inventory screen.
#[test]
fn the_inventory_screen_is_opened_by_the_server_when_asked() {
    let temp = TempDir::new("screens");
    let path = temp.path().join("world.sqlite");
    let screens = game_content::test_support::shipped().screens;
    let inventory = screens.number_of("mossholm_survival:inventory").unwrap();
    run(&path, &mut |net| {
        intent(net, ClientIntent::OpenInventory);
        net.step_until(|net| opened(net).len() == 1);
        let (session, screen) = opened(net)[0];
        assert_eq!(screen, inventory);
        intent(net, ClientIntent::CloseScreen { session });
        intent(net, ClientIntent::OpenInventory);
        net.step_until(|net| opened(net).len() == 2);
        assert_ne!(opened(net)[1].0, session);
    });
}
