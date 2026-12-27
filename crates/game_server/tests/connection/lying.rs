//! Stacks lying in the world over the real link (ADR 0091): what a player throws is told to its client, comes
//! back to who walks over it, and is still there after a restart.

use std::num::NonZeroU16;

use game_protocol::{ItemId, LyingEvent, MoveInput, Seen, SlotAction, WorldToClient};

use crate::items::{command, held_by_server, run, told};
use crate::slots::{ask, counts, here, told_revision};
use crate::support::{Net, Received, TempDir, hold_move};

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
fn throw(net: &mut Net, count: u16) {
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
