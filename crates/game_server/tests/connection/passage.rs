//! A player goes from one realm to another and comes back, over the real link (ADR 0109): its client is told of the other
//! land before anything of it, and what it asks of the land it left is not done in the other.

use std::collections::BTreeMap;

use bevy::prelude::*;
use game_content::blocks::{Leads, LeadsTo};
use game_persistence::RealmId;
use game_protocol::{
    ClientIntent, CommandFailure, CommandLine, CommandOutcome, Edit, EditResult, WorldToClient,
};
use game_server::{
    InRealm, LeadRules, MainState as _, PackScript, Placing, RealmBlocks, RealmLimits,
    insert_scripts, open_realm,
};
use game_sim::{Blocks, EDIT_COOLDOWN_TICKS, PlayModes, PlayerMode, SimPos};
use game_voxel::{BlockId, BlockPos, SUB_BLOCK_UNITS};

use crate::gauges::with_harms;
use crate::items::{close, command, open};
use crate::realms::{arena, describe_arena, describe_arena_that, in_arena, leave, other};
use crate::slots::counts;
use crate::support::pair::{answer, request};
use crate::support::{CreaturesReceived, Guest, Net, Received, TempDir, send};

/// The ground of the arena: its players arrive on it, over its middle.
const GROUND: BlockPos = BlockPos::new(0, 40, 0);

fn done(net: &mut Net, line: &str) {
    net.steps(10);
    let outcome = command(net, 1, line);
    assert!(matches!(outcome, CommandOutcome::Done(_)), "{outcome:?}");
}

/// Why `line` was not done.
fn refused(net: &mut Net, line: &str) -> String {
    net.steps(10);
    let outcome = command(net, 1, line);
    let why = match &outcome {
        CommandOutcome::Failed {
            failure: CommandFailure::Refused(why),
            ..
        } => Some(why.key.as_str().to_owned()),
        _ => None,
    };
    assert!(why.is_some(), "{line}: {outcome:?}");
    why.unwrap_or_default()
}

fn realm_of(net: &Net, player: Entity) -> RealmId {
    net.server.world().get::<InRealm>(player).unwrap().0
}

/// Whether `player` stands in the arena.
fn is_in_arena(net: &mut Net, player: Entity) -> bool {
    arena(net) == Some(realm_of(net, player)) && net.server.world().get::<Placing>(player).is_none()
}

/// Whether `client` holds the ground of the land it is shown.
fn holds_ground(client: &App) -> bool {
    let received = client.world().resource::<Received>();
    received.held.contains(&GROUND.chunk())
}

fn received(net: &Net) -> &Received {
    net.client.world().resource::<Received>()
}

#[test]
fn a_player_goes_to_a_realm_and_comes_back() {
    let temp = TempDir::new("passage-back");
    let (mut net, writer, host) = open(&temp.path().join("world.sqlite"));
    describe_arena(&mut net, GROUND.y);
    let player = net.server_players()[0].0;
    done(&mut net, "give amethyst_block 10");
    net.step_until(|net| counts(net) == [(0, 10)]);
    done(&mut net, "creature hen 2");
    let creatures = |net: &Net| {
        let told = net.client.world().resource::<CreaturesReceived>();
        (told.0.len(), told.1.clone())
    };
    net.step_until(|net| creatures(net).0 >= 2);

    done(&mut net, "realm arena");
    net.step_until(|net| is_in_arena(net, player) && holds_ground(&net.client));
    let feet = net.server.world().get::<SimPos>(player).unwrap().0;
    assert_eq!(
        feet.block(),
        BlockPos::new(GROUND.x, GROUND.y + 1, GROUND.z)
    );
    let told = received(&net);
    let [first] = told.realms()[..] else {
        panic!("{:?}", told.realms());
    };
    assert_eq!((first.epoch, first.arrival), (1, feet.block().chunk()));
    let name = first.realm.as_ref().map(|name| name.as_str());
    assert_eq!(name, Some("mymod:arena"));
    // Nothing of the land it left comes after: no chunk of it is taken back, the client having forgotten them all.
    let after = told
        .messages
        .iter()
        .skip_while(|message| !matches!(message, WorldToClient::EnterRealm(_)));
    let unloads = after.filter(|message| matches!(message, WorldToClient::ChunkUnload { .. }));
    assert_eq!(unloads.count(), 0);
    // It is told the hour and the weather again: it has forgotten those of the world.
    let hours = (told.messages.iter().rev())
        .take_while(|message| !matches!(message, WorldToClient::EnterRealm(_)))
        .filter(|message| matches!(message, WorldToClient::DayTime(_)));
    assert!(hours.count() > 0);
    // The mark came, and no creature after it: there is none here.
    net.step_until(|net| !creatures(net).1.is_empty());
    net.steps(20);
    let (events, marks) = creatures(&net);
    assert_eq!(marks, [(1, events)]);
    assert_eq!(counts(&net), [(0, 10)], "what it carries goes with it");

    // What it does, it does there.
    let asked = request(&net, 1, Edit::Break { block: GROUND });
    send(&mut net.client, net.client_entity, asked);
    net.step_until(|net| answer(&net.client, 1).is_some());
    assert_eq!(answer(&net.client, 1), Some(EditResult::Accepted));
    assert_eq!(in_arena(&mut net, GROUND), Some(BlockId::AIR));
    assert_eq!(refused(&mut net, "realm arena"), "mossholm.realm.there");

    done(&mut net, "realm main");
    net.step_until(|net| realm_of(net, player).is_main() && creatures(net).1.len() == 2);
    let told = received(&net).realms();
    assert_eq!((told.len(), told[1].epoch), (2, 2));
    assert_eq!(told[1].realm, None);
    // The hens are told of again, as to somebody who comes.
    net.step_until(|net| creatures(net).0 > events);
    close(net, writer, host);
}

/// The lines scripts told the player.
pub(crate) fn lines(net: &Net) -> Vec<String> {
    let messages = received(net).messages.iter();
    let lines = messages.filter_map(|message| match message {
        WorldToClient::Notice { text, .. } => Some(text.as_str().to_owned()),
        _ => None,
    });
    lines.collect()
}

/// A script sends a player to a realm and hears that it is there, or why it is not; sent again too soon, it stays: two scripts that
/// send one player to and fro would show it a land at each tick.
#[test]
fn a_script_sends_a_player_and_hears_what_becomes_of_it() {
    let temp = TempDir::new("passage-script");
    let (mut net, writer, host) = open(&temp.path().join("world.sqlite"));
    describe_arena_that(&mut net, GROUND.y, ", extent: 64");
    let cooldown = |net: &mut Net, ticks: u32| {
        let world = net.server.world_mut();
        world.resource_mut::<RealmLimits>().passage_cooldown_ticks = ticks;
    };
    cooldown(&mut net, 100_000);
    let player = net.server_players()[0].0;
    let script = PackScript {
        name: "ns:test".to_owned(),
        source: r#"commands.add("go")
            commands.on_typed(function(event)
                if event.args == "far" then
                    local here = players.position(event.player)
                    players.teleport(event.player, { x = 1000, y = here.y, z = here.z, realm = here.realm })
                else
                    players.send(event.player, event.args)
                end
            end)
            players.on_realm_changed(function(event)
                local name = if event.to then realms.name(event.to) else "main"
                assert(event.from == nil or event.to == nil)
                players.tell(event.player, "in " .. name)
                -- As another script would, at once.
                if event.to then players.send(event.player, "main") end
            end)
            players.on_realm_refused(function(event)
                players.tell(event.player, event.to .. " " .. event.why)
            end)
            server.on_refused(function(event)
                players.tell(event.player, event.why)
            end)"#
            .to_owned(),
        data_version: 0,
        realms: true,
    };
    insert_scripts(&mut net.server, &[script], &[]);

    done(&mut net, "go mymod:none");
    net.step_until(|net| lines(net).len() == 1);
    done(&mut net, "go mymod:arena");
    net.step_until(|net| lines(net).len() == 3);
    let just_before = "the player was sent to another realm just before";
    assert_eq!(
        lines(&net),
        ["no realm \"mymod:none\"", "in mymod:arena", just_before]
    );
    net.step_until(|net| is_in_arena(net, player));
    done(&mut net, "go far");
    net.step_until(|net| lines(net).len() == 4);
    assert_eq!(lines(&net)[3], "the cell is past how far that realm goes");

    cooldown(&mut net, 1);
    done(&mut net, "go main");
    net.step_until(|net| lines(net).len() == 5);
    done(&mut net, "go main");
    net.step_until(|net| lines(net).len() == 6);
    assert_eq!(lines(&net)[4..], ["in main", "main there"]);
    assert!(realm_of(&net, player).is_main());
    close(net, writer, host);
}

/// A client that does not say that it forgot the land it left is in the other like anyone, and nothing it asks is done
/// there, until it does.
#[test]
fn nothing_is_done_of_what_was_asked_in_the_land_left() {
    let temp = TempDir::new("passage-silent");
    let (mut net, writer, host) = open(&temp.path().join("world.sqlite"));
    describe_arena(&mut net, GROUND.y);
    let mut guest = Guest::join(&mut net);
    guest.app.world_mut().resource_mut::<Received>().keeps_lands = true;
    let (entity, player) = other(&mut net, host);
    done(&mut net, &format!("realm arena {}", player.get()));
    guest.step_until(&mut net, "the guest is in the arena", |net, guest| {
        is_in_arena(net, entity) && holds_ground(&guest.app)
    });

    let link = guest.entity;
    let asked = request(&net, 1, Edit::Break { block: GROUND });
    send(&mut guest.app, link, asked);
    let line = CommandLine::new("whoami").unwrap();
    let request_id = 7;
    send(
        &mut guest.app,
        link,
        ClientIntent::Command { request_id, line },
    );
    // Those of no land it is waited for in.
    for epoch in [0, 2, 9] {
        send(&mut guest.app, link, ClientIntent::RealmEntered { epoch });
    }
    for _ in 0..30 {
        guest.step(&mut net);
    }
    assert_ne!(in_arena(&mut net, GROUND), Some(BlockId::AIR));
    assert_eq!(answer(&guest.app, 1), None);
    let marks = |guest: &Guest| guest.app.world().resource::<CreaturesReceived>().1.len();
    assert_eq!(marks(&guest), 0);
    let replies: Vec<_> = (guest.app.world().resource::<Received>().messages.iter())
        .filter_map(|message| match message {
            WorldToClient::CommandReply {
                request_id,
                outcome:
                    CommandOutcome::Failed {
                        failure: CommandFailure::Refused(why),
                        ..
                    },
            } => Some((*request_id, why.key.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(replies, [(7, "mossholm.realm.written_before")]);

    send(
        &mut guest.app,
        link,
        ClientIntent::RealmEntered { epoch: 1 },
    );
    guest.step_until(&mut net, "the mark comes", |_, guest| marks(guest) == 1);
    for _ in 0..EDIT_COOLDOWN_TICKS {
        guest.step(&mut net);
    }
    let asked = request(&net, 2, Edit::Break { block: GROUND });
    send(&mut guest.app, link, asked);
    guest.step_until(&mut net, "the break is answered", |_, guest| {
        answer(&guest.app, 2).is_some()
    });
    assert_eq!(in_arena(&mut net, GROUND), Some(BlockId::AIR));
    leave(&mut net, &mut guest, player);
    drop(guest);
    close(net, writer, host);
}

/// A block that leads to a realm leads back in it, and throws nobody to and fro: who comes out on the one it came by stays there.
#[test]
fn a_block_leads_to_a_realm_and_back() {
    const GATE: &str = "mossholm_survival:amethyst_block";
    let temp = TempDir::new("passage-gate");
    let (mut net, writer, host) = open(&temp.path().join("world.sqlite"));
    describe_arena(&mut net, GROUND.y);
    let world = net.server.world_mut();
    let registry = world.resource::<Blocks>().0.clone();
    let gate = registry.type_of(GATE).unwrap();
    let gate = registry.default_state(gate).unwrap();
    let leads = Leads {
        to: LeadsTo::Realm("mymod:arena".to_owned()),
        whose: None,
        after_ms: 0,
    };
    let leads = BTreeMap::from([(GATE.to_owned(), vec![Some(leads)])]);
    world.insert_resource(LeadRules::new(&leads, &registry));
    world.insert_resource(RealmLimits {
        passage_cooldown_ticks: 1,
        idle_ticks: 600,
        ..RealmLimits::default()
    });
    let player = net.server_players()[0].0;
    // It jumps, and comes down on one: laid where it stands, it would lead it nowhere.
    let jumps = |net: &mut Net| {
        let mut feet = net.server.world_mut().get_mut::<SimPos>(player).unwrap();
        feet.0.y += 2 * SUB_BLOCK_UNITS;
    };
    let stood = net.server.world().get::<SimPos>(player).unwrap().0;
    let under = |feet: BlockPos| BlockPos::new(feet.x, feet.y - 1, feet.z);
    net.steps(5);
    let mut here = net.server.world_mut().main_state_mut::<RealmBlocks>();
    here.as_mut().unwrap().set_block(under(stood.block()), gate);
    net.steps(20);
    assert!(realm_of(&net, player).is_main());
    jumps(&mut net);
    net.step_until(|net| is_in_arena(net, player) && holds_ground(&net.client));

    net.steps(5);
    let there = realm_of(&net, player);
    let there = open_realm(net.server.world_mut(), there);
    let mut there = net
        .server
        .world_mut()
        .get_mut::<RealmBlocks>(there)
        .unwrap();
    there.set_block(GROUND, gate);
    jumps(&mut net);
    net.step_until(|net| realm_of(net, player).is_main());
    assert_eq!(
        net.server.world().get::<SimPos>(player).unwrap().0.block(),
        stood.block()
    );
    net.steps(60);
    assert!(realm_of(&net, player).is_main());
    assert_eq!(received(&net).realms().len(), 2, "shown each land once");
    close(net, writer, host);
}

/// Who dies on the way stays where the dead come back, and the dead go nowhere.
#[test]
fn the_dead_do_not_pass() {
    let temp = TempDir::new("passage-dead");
    let (mut net, writer, host) = open(&temp.path().join("world.sqlite"));
    describe_arena(&mut net, GROUND.y);
    with_harms(&mut net);
    let player = net.server_players()[0].0;
    // A realm that no thread has made yet: it is dead before it opens.
    send_both(&mut net, ["realm arena", "harm burn 100"]);
    net.step_until(|net| arena(net).is_some());
    net.steps(20);
    assert!(realm_of(&net, player).is_main());
    assert!(received(&net).realms().is_empty());
    assert_eq!(refused(&mut net, "realm arena"), "mossholm.realm.dead");
    close(net, writer, host);
}

/// Who asked for a realm that does not open is told that it goes nowhere, and nothing else of it changes.
#[test]
fn who_cannot_enter_a_realm_is_told() {
    let temp = TempDir::new("passage-refused");
    let (mut net, writer, host) = open(&temp.path().join("world.sqlite"));
    describe_arena(&mut net, GROUND.y);
    let limits = RealmLimits {
        open_most: 0,
        ..RealmLimits::default()
    };
    net.server.insert_resource(limits);
    let player = net.server_players()[0].0;
    let told = |net: &Net| {
        let notice = |message: &&WorldToClient| matches!(message, WorldToClient::StaysInRealm);
        received(net).messages.iter().filter(notice).count()
    };
    done(&mut net, "realm arena");
    net.step_until(|net| told(net) == 1);
    net.steps(20);
    assert_eq!(told(&net), 1, "once");
    assert!(realm_of(&net, player).is_main());
    assert!(received(&net).realms().is_empty());
    close(net, writer, host);
}

/// Back is where one was, not where one comes; the dead come back where the file of the realm says, the main one unless it
/// says it; and whoever leaves on the way is found where its rows say, whenever it leaves.
#[test]
fn a_player_goes_back_the_way_it_came() {
    let temp = TempDir::new("passage-way");
    let path = temp.path().join("world.sqlite");
    let (mut net, writer, host) = open(&path);
    describe_arena(&mut net, GROUND.y);
    with_harms(&mut net);
    let player = net.server_players()[0].0;
    let stood = net.server.world().get::<SimPos>(player).unwrap().0;
    done(&mut net, "realm arena");
    net.step_until(|net| is_in_arena(net, player) && holds_ground(&net.client));
    done(&mut net, "realm back");
    let at = |net: &Net| net.server.world().get::<SimPos>(player).unwrap().0;
    net.step_until(|net| realm_of(net, player).is_main());
    assert_eq!(at(&net), stood);
    assert_eq!(refused(&mut net, "realm back"), "mossholm.realm.there");

    done(&mut net, "realm arena");
    net.step_until(|net| is_in_arena(net, player) && holds_ground(&net.client));
    done(&mut net, "harm burn 100");
    net.steps(5);
    send(&mut net.client, net.client_entity, ClientIntent::ComeBack);
    net.step_until(|net| realm_of(net, player).is_main());
    close(net, writer, host);

    for ticks in 0..12 {
        let (mut net, writer, host) = open(&path);
        describe_arena(&mut net, GROUND.y);
        let player = net.server_players()[0].0;
        // No realm was described yet as it joined: it came one place back, in the main one.
        net.step_until(|net| net.server.world().get::<Placing>(player).is_none());
        assert!(realm_of(&net, player).is_main(), "left after {ticks} ticks");
        send_both(&mut net, ["realm arena", "whoami"]);
        net.steps(ticks);
        close(net, writer, host);
    }
}

/// Sends both lines in the same frame.
fn send_both(net: &mut Net, lines: [&str; 2]) {
    for (request_id, line) in (10..).zip(lines) {
        let line = CommandLine::new(line).unwrap();
        let asked = ClientIntent::Command { request_id, line };
        send(&mut net.client, net.client_entity, asked);
    }
}

/// The mode and the slots of a realm are those of whoever is in it, and its own are found again outside, the server stopped in
/// between included.
#[test]
fn what_a_realm_lends_is_left_in_it() {
    let temp = TempDir::new("passage-lends");
    let path = temp.path().join("world.sqlite");
    let says =
        r#", mode: "mossholm_survival:creative", inventory: "mymod:arena", comes_back: arrival"#;
    let in_mode = |net: &mut Net, player: Entity| {
        let mode = net.server.world().get::<PlayerMode>(player).copied();
        let name = move |modes: PlayModes<'_>| {
            let named = mode.and_then(|mode| modes.table().get(mode.0));
            named.map(|(name, _)| name.to_owned())
        };
        let world = net.server.world_mut();
        bevy::ecs::system::RunSystemOnce::run_system_once(world, name).unwrap()
    };
    let named = |name: &str| Some(format!("mossholm_survival:{name}"));

    let (mut net, writer, host) = open(&path);
    describe_arena_that(&mut net, GROUND.y, says);
    let player = net.server_players()[0].0;
    done(&mut net, "mode survival");
    done(&mut net, "give amethyst_block 10");
    net.step_until(|net| counts(net) == [(0, 10)]);
    done(&mut net, "realm arena");
    net.step_until(|net| is_in_arena(net, player) && counts(net).is_empty());
    assert_eq!(in_mode(&mut net, player), named("creative"));
    assert_eq!(refused(&mut net, "mode survival"), "mossholm.mode.of_realm");
    done(&mut net, "give amethyst_block 3");
    net.step_until(|net| counts(net) == [(0, 3)]);
    close(net, writer, host);

    let (mut net, writer, host) = open(&path);
    describe_arena_that(&mut net, GROUND.y, says);
    let player = net.server_players()[0].0;
    // The realm is described after the player came here: it is in the main one, with its own.
    assert_eq!(realm_of(&net, player), RealmId::MAIN);
    net.step_until(|net| counts(net) == [(0, 10)]);
    assert_eq!(in_mode(&mut net, player), named("survival"));
    done(&mut net, "realm arena");
    net.step_until(|net| is_in_arena(net, player) && counts(net) == [(0, 3)]);
    done(&mut net, "realm main");
    net.step_until(|net| realm_of(net, player).is_main() && counts(net) == [(0, 10)]);
    assert_eq!(in_mode(&mut net, player), named("survival"));
    close(net, writer, host);
}
