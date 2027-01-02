//! What a script refuses before a player throws a stack or picks one up, over the real link: the client that moved it
//! already is told again what it holds, and why.

use std::num::NonZeroU16;

use game_protocol::{ItemId, MoveInput, Seen, SlotAction, WorldToClient};
use game_server::{PackScript, insert_scripts};

use crate::items::{command, held_by_server, run, told};
use crate::slots::{ask, counts, here, told_revision};
use crate::support::{Net, Received, TempDir, hold_move};

const BLOCK: &str = "mossholm_survival:amethyst_block";

fn script(source: String) -> PackScript {
    PackScript {
        name: "ns:test".to_owned(),
        source,
        data_version: 0,
        realms: false,
    }
}

/// Throws `count` of what the client holds in the slot 0, at its feet.
fn throw(net: &mut Net, count: u16) {
    let input = MoveInput {
        pitch: -127,
        ..MoveInput::default()
    };
    hold_move(net, input);
    net.steps(10);
    let (_, item, held) = told(net)[0];
    let from = Seen {
        at: here(0),
        item: ItemId::new(item).unwrap(),
        count: NonZeroU16::new(held).unwrap(),
        revision: told_revision(net).0,
    };
    let count = NonZeroU16::new(count).unwrap();
    ask(net, SlotAction::Drop { from, count });
}

/// How often the client was told `text`.
fn said(net: &Net, text: &str) -> usize {
    let received = &net.client.world().resource::<Received>().messages;
    let told = received.iter().filter(
        |message| matches!(message, WorldToClient::Notice { text: said, .. } if said.as_str() == text),
    );
    told.count()
}

#[test]
fn what_a_script_refuses_to_have_thrown_or_picked_up_stays() {
    let source = format!(
        r#"local asked = 0
        ground.on_throwing(function(event)
            assert(event.item == "{BLOCK}" and event.from_slot == 1)
            assert(items.count(event.player, "{BLOCK}") == 10)
            if event.count == 3 then ground.refuse("not three") end
        end)
        ground.on_picking_up(function(event)
            assert(ground.stack(event.id).count == 4 and event.count == 4)
            assert(items.count(event.player, "{BLOCK}") == 6)
            asked += 1
            if asked < 3 then ground.refuse("kept") end
        end)"#
    );
    let temp = TempDir::new("asked-before");
    let path = temp.path().join("world.sqlite");
    run(&path, &mut |net| {
        insert_scripts(&mut net.server, &[script(source.clone())], &[]);
        command(net, 1, "give amethyst_block 10");
        net.step_until(|net| counts(net) == [(0, 10)]);
        let wholes = told_revision(net).1;
        throw(net, 3);
        net.step_until(|net| told_revision(net).1 > wholes && said(net, "not three") == 1);
        assert_eq!(counts(net), [(0, 10)]);
        assert_eq!(told(net), held_by_server(net));

        throw(net, 4);
        net.step_until(|net| counts(net) == [(0, 6)]);
        // Refused twice, two seconds apart, and told why once.
        net.step_until(|net| counts(net) == [(0, 10)]);
        assert_eq!(said(net, "kept"), 1);
        assert_eq!(told(net), held_by_server(net));
    });
    run(&path, &mut |net| {
        net.step_until(|net| counts(net) == [(0, 10)]);
    });
}

/// A script that fails as it decides refuses that one: nothing is thrown, and nothing is lost.
#[test]
fn a_script_that_fails_keeps_what_would_be_thrown() {
    let source = r#"ground.on_throwing(function() error("broken") end)"#.to_owned();
    let temp = TempDir::new("asked-failing");
    let path = temp.path().join("world.sqlite");
    run(&path, &mut |net| {
        insert_scripts(&mut net.server, &[script(source.clone())], &[]);
        command(net, 1, "give amethyst_block 10");
        net.step_until(|net| counts(net) == [(0, 10)]);
        for _ in 0..2 {
            let wholes = told_revision(net).1;
            throw(net, 3);
            net.step_until(|net| told_revision(net).1 > wholes);
            assert_eq!(counts(net), [(0, 10)]);
        }
        assert_eq!(told(net), held_by_server(net));
    });
}
