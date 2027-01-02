//! A realm made on demand, from the first who goes there to its end, as scripts ask for it and hear of it (ADR 0109): what its player left
//! there is theirs again or not, as its file says, and each item is there once, in the game as in the world's database.

use bevy::prelude::*;
use game_protocol::CommandOutcome;
use game_server::{InRealm, PackScript, Placing, WorldLimits, WorldRealms, insert_scripts};

use crate::items::{close, command, open};
use crate::lying::throw;
use crate::passage::lines;
use crate::realms::describe_arena_that;
use crate::slots::counts;
use crate::support::{Net, TempDir};

const SOURCE: &str = r#"
    local who
    local function say(...)
        local words = {}
        for _, word in { ... } do table.insert(words, tostring(word)) end
        players.tell(who, table.concat(words, " "))
    end
    commands.add("go")
    commands.add("over")
    commands.on_typed(function(event)
        who = event.player
        if event.name == "over" then
            realms.close("mymod:arena", event.args)
        else
            if event.args ~= "shut" then realms.open("mymod:arena", event.args, { who }) end
            players.send(who, "mymod:arena", event.args)
        end
    end)
    players.on_going(function(event)
        if event.key == "shut" then players.refuse("it is shut") end
    end)
    players.on_realm_refused(function(event) say("stays", event.to, event.key, event.why) end)
    realms.on_opened(function(event)
        assert(realms.find("mymod:arena", event.key) == event.number and realms.key(event.number) == event.key)
        say("opened", event.key, event.made)
    end)
    realms.on_emptied(function(event) say("emptied", event.key) end)
    realms.on_ended(function(event) say("ended", event.key) end)
    held.on_added(function(event)
        for _, left in held.list(event.player) do
            say("waits", left.count, left.realm, left.returns)
        end
    end)
"#;

fn done(net: &mut Net, line: &str) {
    net.steps(10);
    let outcome = command(net, 1, line);
    assert!(matches!(outcome, CommandOutcome::Done(_)), "{outcome:?}");
}

fn carried(net: &Net) -> u32 {
    counts(net).iter().map(|&(_, count)| u32::from(count)).sum()
}

fn hears(net: &mut Net, line: &str) {
    net.step_until(|net| lines(net).iter().any(|said| said == line));
}

/// Plays a realm that says `on_end` of what its player brought, of which 4 out of 10 lie there as it ends.
fn ends(name: &str, on_end: &str, then: impl FnOnce(&mut Net)) {
    let temp = TempDir::new(name);
    let (mut net, writer, host) = open(&temp.path().join("world.sqlite"));
    describe_arena_that(
        &mut net,
        40,
        &format!(", kept: false, on_end: {on_end}, ends_after_s: 1"),
    );
    let script = PackScript {
        name: "mymod:test".to_owned(),
        source: SOURCE.to_owned(),
        data_version: 0,
        realms: true,
    };
    insert_scripts(&mut net.server, &[script], &[]);
    (net.server.world_mut())
        .resource_mut::<WorldLimits>()
        .unload_delay_ticks = 5;
    let player = net.server_players()[0].0;
    let is_in = |net: &Net| net.server.world().get::<InRealm>(player).unwrap().0;
    let stands = |net: &Net| net.server.world().get::<Placing>(player).is_none();
    let open = |net: &Net| net.server.world().resource::<WorldRealms>().open().count();
    done(&mut net, "give amethyst_block 10");
    net.step_until(|net| counts(net) == [(0, 10)]);

    // Refused before it opens: no land is made for who does not go.
    done(&mut net, "go shut");
    hears(&mut net, "stays mymod:arena shut refused");
    assert!(lines(&net).iter().any(|said| said == "it is shut"));
    net.steps(20);
    assert_eq!((open(&net), is_in(&net).is_main()), (0, true));

    done(&mut net, "go first");
    hears(&mut net, "opened first true");
    net.step_until(|net| !is_in(net).is_main() && stands(net));
    let first = is_in(&net);
    throw(&mut net, 4);
    net.step_until(|net| carried(net) == 6);
    done(&mut net, "over first");
    hears(&mut net, "emptied first");
    assert!(is_in(&net).is_main());
    hears(&mut net, "ended first");
    assert_eq!(open(&net), 0);
    then(&mut net);

    // Another by the same key is another land.
    done(&mut net, "go first");
    net.step_until(|net| !is_in(net).is_main() && stands(net));
    assert_ne!(is_in(&net), first);
    let made = lines(&net);
    let made = made.iter().filter(|said| *said == "opened first true");
    assert_eq!(made.count(), 2);
    close(net, writer, host);
}

#[test]
fn what_was_left_waits_until_it_is_asked_for() {
    ends("ending-holds", "hold(days: 1)", |net| {
        hears(net, "waits 4 mymod:arena false");
        net.steps(60);
        assert_eq!(carried(net), 6, "it waits");
        done(net, "held take");
        net.step_until(|net| carried(net) == 10);
        let CommandOutcome::Done(said) = command(net, 2, "held") else {
            panic!("it says what waits");
        };
        assert_eq!(said.key.as_str(), "mossholm.held.none");
    });
}

#[test]
fn what_was_left_comes_back_by_itself() {
    ends("ending-gives", "way_back(days: 1)", |net| {
        hears(net, "waits 4 mymod:arena true");
        net.step_until(|net| carried(net) == 10);
    });
}

#[test]
fn what_was_left_is_gone_where_the_file_says_it() {
    ends("ending-destroys", "destroy", |net| {
        net.steps(60);
        assert_eq!(carried(net), 6);
        assert!(!lines(net).iter().any(|said| said.starts_with("waits")));
    });
}
