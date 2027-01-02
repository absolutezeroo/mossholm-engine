//! Every command a script may ask, with what the run of a tick knows of it before and after it is made.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use game_content::script_api::API;
use game_persistence::RealmId;
use game_script::{
    Event, Guest, Limits, ModsSendCommand, PlayersJoinedEvent, ScriptHost, made_together,
};

use super::super::world::{Land, Lands, Looked};
use super::*;
use crate::mechanisms::BlockScripts;
use crate::screens::Lists;

/// Each call, and what is known of what it asks: what its refusal tells, what it costs when not 1, whether it
/// changes stacks, whose inventory or gauges it changes, whether it changes the sky, and whether its call is
/// made whole or not at all. `p` is the player 7, `at` and `to` two cells.
const COMMANDS: &[(&str, &str)] = &[
    (r#"blocks.set(at, "ns:a")"#, "at=1,2,3 name=ns:a"),
    ("blocks.set_data(at, 1)", "at=1,2,3 together"),
    ("blocks.set_label(at, nil, 0.5)", "at=1,2,3 together"),
    (r#"blocks.refuse("why")"#, ""),
    (r#"players.tell(p, "text", 8)"#, "player=7"),
    ("players.teleport(p, at)", "player=7 at=1,2,3"),
    (r#"players.send(p, "ns:r")"#, "player=7 name=ns:r"),
    (r#"players.refuse("why")"#, ""),
    (r#"realms.open("ns:r")"#, "name=ns:r cost=16"),
    (r#"realms.close("ns:r")"#, "name=ns:r"),
    ("held.give(p, 1)", "player=7 holds=7"),
    (
        r#"items.give(p, "ns:a", 2)"#,
        "player=7 name=ns:a count=2 stacks holds=7",
    ),
    (
        r#"items.give(p, "ns:a", 2, 1)"#,
        "player=7 name=ns:a count=2 stacks holds=7 together",
    ),
    (
        r#"items.take(p, "ns:a", 2)"#,
        "player=7 name=ns:a count=2 stacks holds=7",
    ),
    (
        "items.take_slot(p, 1, 2)",
        "player=7 count=2 stacks holds=7",
    ),
    (
        "items.set_data(p, 1, 1)",
        "player=7 stacks holds=7 together",
    ),
    (
        r#"items.improve(p, 1, "ns:a", 2)"#,
        "player=7 name=ns:a stacks holds=7 together",
    ),
    (
        "items.mend(p, 1, 2)",
        "player=7 count=2 stacks holds=7 together",
    ),
    (
        r#"items.craft(p, "ns:a", 2)"#,
        "player=7 name=ns:a count=2 cost=16 stacks holds=7",
    ),
    (
        "items.set_label(p, 1, nil, 0.5)",
        "player=7 stacks holds=7 together",
    ),
    (
        "items.put_inside(p, 1, 3, 2)",
        "player=7 count=2 cost=16 stacks holds=7",
    ),
    (
        "items.take_inside(p, 1, 3, 2)",
        "player=7 count=2 cost=16 stacks holds=7",
    ),
    (r#"items.refuse("why")"#, ""),
    ("containers.load(at)", "at=1,2,3"),
    (
        r#"containers.give(at, "ns:a", 2)"#,
        "at=1,2,3 name=ns:a count=2 stacks",
    ),
    (
        r#"containers.take(at, "ns:a", 2)"#,
        "at=1,2,3 name=ns:a count=2 stacks",
    ),
    ("containers.take_slot(at, 1, 2)", "at=1,2,3 count=2 stacks"),
    ("containers.set_data(at, 1, 1)", "at=1,2,3 stacks together"),
    (
        r#"containers.improve(at, 1, "ns:a")"#,
        "at=1,2,3 name=ns:a stacks together",
    ),
    (
        "containers.mend(at, 1, 2)",
        "at=1,2,3 count=2 stacks together",
    ),
    (
        r#"containers.craft(at, "ns:a", 2)"#,
        "at=1,2,3 name=ns:a count=2 cost=16 stacks",
    ),
    (
        "containers.set_label(at, 1, nil, 0.5)",
        "at=1,2,3 stacks together",
    ),
    (
        "containers.put_inside(at, 1, 3, 2)",
        "at=1,2,3 count=2 cost=16 stacks",
    ),
    (
        "containers.take_inside(at, 1, 3, 2)",
        "at=1,2,3 count=2 cost=16 stacks",
    ),
    (
        r#"containers.deposit(p, at, "ns:a", 2)"#,
        "player=7 at=1,2,3 name=ns:a count=2 stacks holds=7",
    ),
    (
        r#"containers.withdraw(p, at, "ns:a", 2)"#,
        "player=7 at=1,2,3 name=ns:a count=2 stacks holds=7",
    ),
    (r#"containers.refuse("why")"#, ""),
    (r#"fluids.put(at, "ns:a", 2)"#, "at=1,2,3 name=ns:a count=2"),
    (
        r#"fluids.take(at, "ns:a", 2)"#,
        "at=1,2,3 name=ns:a count=2",
    ),
    ("fluids.move(at, to, 2)", "at=1,2,3 count=2"),
    (
        r#"ground.drop(at, "ns:a", 2)"#,
        "at=1,2,3 name=ns:a count=2 cost=16 stacks",
    ),
    (r#"ground.refuse("why")"#, ""),
    (r#"projectiles.refuse("why")"#, ""),
    ("ground.take(9, 2)", "count=2 cost=16 stacks"),
    ("ground.set_gathered(9, false)", "cost=16 stacks"),
    ("ground.store(9, at, 2)", "at=1,2,3 count=2 cost=16 stacks"),
    (
        "ground.give(9, p, 2)",
        "player=7 count=2 cost=16 stacks holds=7",
    ),
    (
        "ground.eject_container(at, 1, 2, to)",
        "at=1,2,3 count=2 cost=16 stacks",
    ),
    (
        "ground.eject_player(p, 1, 2, to)",
        "player=7 count=2 cost=16 stacks holds=7",
    ),
    (r#"particles.emit("ns:a", at)"#, "at=1,2,3 name=ns:a"),
    (r#"sounds.play("ns:a", at)"#, "at=1,2,3 name=ns:a"),
    ("time.set(12)", "sky"),
    ("time.set_rate(2)", "sky"),
    (r#"weather.set("ns:a")"#, "name=ns:a sky"),
    ("weather.free()", "sky"),
    (r#"areas.protect("a", at, to, {}, true, false)"#, "name=a"),
    (r#"areas.release("a")"#, "name=a"),
    (r#"screens.open(p, "ns:s")"#, "player=7 name=ns:s"),
    (r#"screens.close(p, "ns:s")"#, "player=7 name=ns:s"),
    (
        r#"screens.set_number(p, "ns:s", "a", 2)"#,
        "player=7 name=a",
    ),
    (
        r#"screens.set_flag(p, "ns:s", "a", true)"#,
        "player=7 name=a",
    ),
    (
        r#"screens.set_text(p, "ns:s", "a", "text")"#,
        "player=7 name=a",
    ),
    (
        r#"screens.set_item(p, "ns:s", "a", "ns:a", 2)"#,
        "player=7 name=a",
    ),
    (
        r#"screens.set_input(p, "ns:s", "a", "b")"#,
        "player=7 name=a",
    ),
    (
        r#"screens.refuse_option(p, "ns:s", "a", "b", "c")"#,
        "player=7 name=a",
    ),
    (
        r#"screens.allow_option(p, "ns:s", "a", "b")"#,
        "player=7 name=a",
    ),
    (
        r#"screens.show_list(p, "ns:s", "a", "rows")"#,
        "player=7 name=a",
    ),
    (r#"displays.show(p, "ns:s")"#, "player=7 name=ns:s"),
    (r#"displays.hide(p, "ns:s")"#, "player=7 name=ns:s"),
    (
        r#"displays.set_number(p, "ns:s", "a", 2)"#,
        "player=7 name=a",
    ),
    (
        r#"displays.set_flag(p, "ns:s", "a", true)"#,
        "player=7 name=a",
    ),
    (
        r#"displays.set_text(p, "ns:s", "a", "text")"#,
        "player=7 name=a",
    ),
    (r#"lists.create("rows", "ns:s", "a", { p })"#, "name=rows"),
    (r#"lists.allow("rows", p)"#, "player=7 name=rows"),
    (r#"lists.forbid("rows", p)"#, "player=7 name=rows"),
    (
        r#"lists.set("rows", { { id = "a" } })"#,
        "name=rows cost=16",
    ),
    (r#"lists.remove("rows", { "a" })"#, "name=rows cost=16"),
    (r#"lists.drop("rows")"#, "name=rows"),
    (r#"gauges.add(p, "ns:a", 2)"#, "player=7 name=ns:a vitals=7"),
    (r#"gauges.set(p, "ns:a", 2)"#, "player=7 name=ns:a vitals=7"),
    (r#"statuses.give(p, "ns:a")"#, "player=7 name=ns:a vitals=7"),
    (r#"statuses.take(p, "ns:a")"#, "player=7 name=ns:a vitals=7"),
    (r#"harms.deal(p, "ns:a", 2)"#, "player=7 name=ns:a vitals=7"),
    (
        r#"modes.set(p, "ns:a")"#,
        "player=7 name=ns:a cost=16 holds=7",
    ),
    (
        r#"creatures.spawn("ns:a", at)"#,
        "at=1,2,3 name=ns:a cost=16",
    ),
    ("creatures.remove(9)", ""),
    (r#"creatures.request_deed(9, "a", p)"#, "player=7 name=a"),
    ("creatures.set_trust(9, p, 2)", "player=7"),
    (r#"creatures.refuse("why")"#, ""),
    (r#"items.give_more("ns:a", 2)"#, "name=ns:a count=2"),
    (r#"items.give_less("ns:a", 2)"#, "name=ns:a count=2"),
    (r#"creatures.harm(9, "ns:a", 2, p)"#, "player=7 name=ns:a"),
    ("creatures.set_data(9, 1)", ""),
    (r#"creatures.add(9, "ns:a", 2)"#, "name=ns:a"),
    (r#"creatures.give_status(9, "ns:a", 2)"#, "name=ns:a"),
    (r#"creatures.take_status(9, "ns:a")"#, "name=ns:a"),
    (
        r#"projectiles.launch("ns:a", 90, 0, 20, at)"#,
        "at=1,2,3 name=ns:a",
    ),
    (
        r#"projectiles.launch("ns:a", 90, 0, 20, nil, p, "ns:b")"#,
        "player=7 name=ns:a",
    ),
    (r#"emotes.play(p, "ns:a")"#, "player=7 name=ns:a"),
    (r#"emotes.offer(p, { "ns:a" })"#, "player=7"),
    (
        r#"transactions.open("tag", p)"#,
        "player=7 name=tag together",
    ),
];

fn told_of(command: &Command) -> String {
    let about = About::of(command);
    let refused = about.refused("why".to_owned());
    assert_eq!(refused.why, "why");
    let mut told = refused.command;
    let mut say = |what: &str, value: Option<String>| {
        if let Some(value) = value {
            told = format!("{told} {what}={value}");
        }
    };
    say("player", refused.player.map(|player| player.to_string()));
    let at = refused.at.map(|at| format!("{},{},{}", at.x, at.y, at.z));
    say("at", at);
    say("name", refused.name);
    say("count", refused.count.map(|count| count.to_string()));
    say("cost", (about.cost != 1).then(|| about.cost.to_string()));
    if about.effect == Effect::Stacks {
        told.push_str(" stacks");
    }
    for (what, player) in [
        ("holds", about.touched_player()),
        ("vitals", about.changed_vitals()),
    ] {
        if let Some(player) = player {
            told = format!("{told} {what}={player}");
        }
    }
    for (what, is) in [
        (" sky", about.effect == Effect::Sky),
        (" together", made_together(command)),
    ] {
        if is {
            told.push_str(what);
        }
    }
    told
}

/// The command that `call` asks, as `module.name`.
fn name(call: &str) -> String {
    call.split('(').next().unwrap_or_default().to_owned()
}

/// What scripts read of a world where nothing is.
fn empty_world() -> Looked {
    Looked {
        lands: Lands::only(RealmId::MAIN, Land::default()),
        lists: Lists::default(),
        blocks: Arc::new(game_content::test_support::shipped().registry),
        players: BTreeMap::new(),
        now: 0,
        scripted: BlockScripts::default(),
        gauge_names: Arc::default(),
        container_slots: Arc::default(),
        items: Arc::default(),
        worn: Arc::default(),
        gone: None,
        reservoirs: Arc::default(),
        matches: Arc::default(),
        remains: BTreeMap::new(),
        creature_kinds: Arc::default(),
        recipes: Arc::default(),
        loot: Arc::default(),
        realms: Arc::default(),
        modes: Arc::default(),
    }
}

/// A script asks every command of the API, but the one that the runtime makes itself: each is known as said
/// above. A command added to the API fails here until it has its line.
#[test]
fn every_command_is_known_for_what_it_changes() {
    let experimental: Vec<&str> = game_content::script_api::experimental().collect();
    let guest = Guest::compile().expect("the guest compiles");
    let mut host = ScriptHost::new(&guest, Limits::DEFAULT, &experimental).expect("a host");
    let calls: Vec<&str> = COMMANDS.iter().map(|(call, _)| *call).collect();
    // An event asks 64 at most: each part in its own script, which hear it in the order they came.
    for (number, part) in calls.chunks(40).enumerate() {
        let source = format!(
            "players.on_joined(function(event)
                local p = event.player
                local at, to = {{ x = 1, y = 2, z = 3 }}, {{ x = 4, y = 5, z = 6 }}
                {}
            end)",
            part.join("\n")
        );
        (host.load(&format!("ns:part_{number}"), &source)).expect("the script loads");
    }
    host.push(Event::PlayersJoined(PlayersJoinedEvent { player: 7 }));
    let (_, ran) = host.run(empty_world());
    assert!(ran.failures.is_empty(), "{:?}", ran.failures);

    let told: Vec<String> = (ran.commands.iter())
        .map(|asked| told_of(&asked.command))
        .collect();
    let expected: Vec<String> = (COMMANDS.iter())
        .map(|(call, known)| format!("{} {known}", name(call)).trim_end().to_owned())
        .collect();
    assert_eq!(told, expected);

    let sent = ModsSendCommand {
        to: "ns:other".to_owned(),
        topic: "about".to_owned(),
        value: None,
    };
    assert_eq!(told_of(&Command::ModsSend(sent)), "mods.send name=ns:other");

    let asked: BTreeSet<String> = (calls.into_iter().map(name))
        .chain(["mods.send".to_owned()])
        .collect();
    let all: BTreeSet<String> = (API.iter())
        .flat_map(|module| {
            (module.commands.iter()).map(move |command| format!("{}.{}", module.name, command.name))
        })
        .collect();
    assert_eq!(asked, all);
}
