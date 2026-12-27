//! Creatures over the real link, in a world that is kept (ADR 0096): those a player leaves behind are there
//! once each after a restart, and one that was taken away never comes back.

use std::collections::BTreeMap;

use game_protocol::{CommandOutcome, CreatureEvent, ReplyText};

use crate::items::{command, run};
use crate::support::{CreaturesReceived, Net, TempDir};

/// The kind and the look of its own of each creature the client knows of, sorted: what stays the same as long
/// as one lives, restarts included.
fn there(net: &Net) -> Vec<(String, u8)> {
    let mut known = BTreeMap::new();
    for event in &net.client.world().resource::<CreaturesReceived>().0 {
        match event {
            CreatureEvent::Here { id, kind, own, .. } => {
                known.insert(*id, (kind.as_str().to_owned(), *own));
            }
            CreatureEvent::Gone { id } => {
                known.remove(id);
            }
            _ => {}
        }
    }
    let mut known: Vec<_> = known.into_values().collect();
    known.sort_unstable();
    known
}

fn done(key: &str, args: &[&str]) -> CommandOutcome {
    CommandOutcome::Done(ReplyText::new(key, args))
}

#[test]
fn creatures_are_there_once_each_after_restarts() {
    const HEN: &str = "mossholm_survival:hen";
    let temp = TempDir::new("creatures-kept");
    let path = temp.path().join("world.sqlite");
    let mut left = Vec::new();
    // Closed without the final save: what the database has is what was recorded as they lived.
    run(&path, &mut |net| {
        let made = command(net, 1, "creature hen 3");
        assert_eq!(made, done("mossholm.creature.made", &[HEN, "3"]));
        net.step_until(|net| there(net).len() == 3);
        net.steps(60);
        left = there(net);
        assert_eq!(left.len(), 3, "{left:?}");
    });
    // Twice: one that came back is no second row at the next stop.
    for restart in 1..=2 {
        run(&path, &mut |net| {
            net.step_until(|net| there(net).len() >= left.len());
            net.steps(60);
            assert_eq!(there(net), left, "restart {restart}");
        });
    }
    run(&path, &mut |net| {
        net.step_until(|net| there(net).len() == left.len());
        let removed = command(net, 1, "creature_remove 64 hen");
        assert_eq!(removed, done("mossholm.creature.removed", &["3"]));
        net.step_until(|net| there(net).is_empty());
    });
    run(&path, &mut |net| {
        net.steps(60);
        assert_eq!(there(net), []);
    });
}
