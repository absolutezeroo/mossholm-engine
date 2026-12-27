//! Changes of mode over the real link (ADR 0099): what a client asked before it saw the change destroys nothing
//! of what came with it, and one that leaves meanwhile finds the stacks of each mode again.

use std::path::Path;

use game_protocol::{CommandOutcome, ReplyText, SlotAction};
use game_server::SelectedSlot;
use game_sim::PlayerMode;

use crate::commands::send_command;
use crate::items::{close, command, held_by_server, open, run, told};
use crate::slots::{ask, counts, told_revision};
use crate::support::{Net, TempDir};

/// Runs `line`, which is done, at a pace the server allows; then the client is told it holds `held`.
fn done(net: &mut Net, line: &str, held: &[(u16, u16)]) {
    net.steps(10);
    let outcome = command(net, 1, line);
    assert!(
        matches!(outcome, CommandOutcome::Done(_)),
        "{line}: {outcome:?}"
    );
    net.step_until(|net| counts(net) == held);
}

/// Ten blocks in survival, three in creative, where it stays.
fn hold_some_in_each(net: &mut Net) {
    done(net, "mode survival", &[]);
    done(net, "give amethyst_block 10", &[(0, 10)]);
    done(net, "mode creative", &[]);
    done(net, "give amethyst_block 3", &[(0, 3)]);
}

/// Asks for `action`, then waits until the server answered it: the slot chosen after it is `then`.
fn asked(net: &mut Net, action: SlotAction, then: u8) {
    ask(net, action);
    ask(net, SlotAction::SelectHotbar { slot: then });
    net.step_until(|net| {
        let world = net.server.world_mut();
        (world.query::<&SelectedSlot>().iter(world)).any(|slot| slot.0 == u16::from(then))
    });
}

/// The other end of the player's link knows its mode, and a request to discard everything goes by the mode the
/// server reads it in and by the stacks its client had seen.
#[test]
fn what_was_asked_before_a_change_of_mode_destroys_nothing_after_it() {
    let temp = TempDir::new("mode-requests");
    run(&temp.path().join("world.sqlite"), &mut |net| {
        let player = net.own_player();
        done(net, "mode survival", &[]);
        done(net, "give amethyst_block 10", &[(0, 10)]);
        let (in_survival, _) = told_revision(net);
        done(net, "mode creative", &[]);
        let creative = (game_content::test_support::shipped().modes).named("creative");
        assert!(creative.is_some());
        net.step_until(|net| {
            let mode = net.client.world().get::<PlayerMode>(player);
            mode.map(|mode| mode.0) == creative
        });
        done(net, "give amethyst_block 3", &[(0, 3)]);

        // Asked in survival, read in creative, where everything may be discarded: all of it is told again.
        let (in_creative, wholes) = told_revision(net);
        let revision = in_survival;
        asked(net, SlotAction::DiscardAll { revision }, 3);
        net.step_until(|net| told_revision(net).1 > wholes);
        assert_eq!(counts(net), [(0, 3)]);

        // Asked in creative, read in survival, which has no catalogue; nor may it be asked there.
        done(net, "mode survival", &[(0, 10)]);
        let (now, _) = told_revision(net);
        for (revision, then) in [(in_creative, 4), (now, 5)] {
            asked(net, SlotAction::DiscardAll { revision }, then);
            net.steps(2);
            assert_eq!(counts(net), [(0, 10)], "revision {revision}");
            assert_eq!(told(net), held_by_server(net));
        }
        done(net, "mode creative", &[(0, 3)]);
    });
}

/// Plays `line` in the world at `path` and leaves `ticks` later, answered or not.
fn leave_after(path: &Path, line: &str, ticks: usize) {
    let (mut net, writer, player) = open(path);
    send_command(&mut net, 1, line);
    net.steps(ticks);
    close(net, writer, player);
}

/// Whether the change was made or not by the time the link ends, both modes still have their stacks.
#[test]
fn who_leaves_as_its_mode_changes_keeps_the_stacks_of_both() {
    let temp = TempDir::new("mode-leaves");
    let path = temp.path().join("world.sqlite");
    run(&path, &mut hold_some_in_each);
    for ticks in 0..3 {
        leave_after(&path, "mode survival", ticks);
        run(&path, &mut |net| {
            done(net, "mode survival", &[(0, 10)]);
            done(net, "mode creative", &[(0, 3)]);
        });
    }
}

/// The mode is the player's own: it comes back in it, whatever the world's is.
#[test]
fn a_player_comes_back_in_the_mode_it_left_in() {
    let temp = TempDir::new("mode-kept");
    let path = temp.path().join("world.sqlite");
    run(&path, &mut hold_some_in_each);
    run(&path, &mut |net| {
        net.step_until(|net| counts(net) == [(0, 3)]);
        let CommandOutcome::Done(ReplyText { key, args }) = command(net, 1, "mode") else {
            panic!("refused");
        };
        assert_eq!(key.as_str(), "mossholm.mode.is");
        let now = args.as_slice().first().map(|name| name.as_str());
        assert_eq!(now, Some("mossholm_survival:creative"));
    });
}
