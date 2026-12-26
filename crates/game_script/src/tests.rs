//! What a script can do, and everything a hostile one tries.

use std::sync::LazyLock;

use super::*;

/// Compiled once a test process: it takes seconds.
static GUEST: LazyLock<Guest> = LazyLock::new(|| Guest::compile().expect("the guest compiles"));

/// A world with one block and one player.
#[derive(Default)]
struct Flat;

impl ScriptWorld for Flat {
    fn block(&self, at: (i32, i32, i32)) -> Option<String> {
        (at.1 == 0).then(|| "ns:block".to_owned())
    }

    fn position(&self, player: u32) -> Option<(i32, i32, i32)> {
        (player == 7).then_some((1, 2, 3))
    }

    fn held(&self, player: u32) -> Option<String> {
        (player == 7).then(|| "ns:item".to_owned())
    }
}

fn host(limits: Limits) -> ScriptHost<Flat> {
    ScriptHost::new(&GUEST, limits, &["emotes"]).expect("the guest loads")
}

fn loaded(source: &str) -> ScriptHost<Flat> {
    let mut host = host(Limits::default());
    host.load("ns:test", source).expect("the script loads");
    host
}

fn broken(player: u32) -> Event {
    Event::BlocksBroken(BlocksBrokenEvent {
        player,
        at: Pos { x: 4, y: 0, z: -4 },
        block: "ns:block".to_owned(),
    })
}

fn run(host: &mut ScriptHost<Flat>) -> Tick {
    let (world, tick) = host.run(Flat);
    assert!(world.is_some(), "the world comes back");
    tick
}

/// The one failure of `source`'s handler of a broken block.
fn failure_of(source: &str) -> String {
    let mut host = loaded(&format!("blocks.on_broken(function(event) {source} end)"));
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures.len(), 1, "{:?}", tick.failures);
    assert!(tick.commands.is_empty());
    assert!(
        !host.hears(Hook::BlocksBroken),
        "a failed script is stopped"
    );
    tick.failures[0].why.clone()
}

fn refused_at_load(source: &str) -> String {
    match host(Limits::default()).load("ns:test", source) {
        Err(LoadError::Script { why, .. }) => why,
        other => panic!("loaded: {other:?}"),
    }
}

#[test]
fn a_script_says_what_it_hears() {
    let host = loaded("blocks.on_broken(function() end) players.on_left(function() end)");
    assert!(host.hears(Hook::BlocksBroken));
    assert!(host.hears(Hook::PlayersLeft));
    assert!(!host.hears(Hook::BlocksPlaced));
}

#[test]
fn an_event_is_read_and_answered_in_order() {
    let mut host = loaded(
        r#"
        blocks.on_broken(function(event)
            local at = event.at
            assert(event.block == "ns:block" and at.x == 4 and at.z == -4)
            assert(blocks.get(at) == "ns:block")
            assert(blocks.get({ x = 0, y = 9, z = 0 }) == nil)
            assert(players.held(event.player) == "ns:item")
            assert(players.position(99) == nil)
            blocks.set(at, "ns:other")
            items.give(event.player, "ns:item", 3)
            particles.emit("ns:effect", players.position(event.player))
        end)
        blocks.on_broken(function(event)
            emotes.play(event.player, "ns:wave")
            emotes.offer(event.player, { "ns:wave", "ns:bow" })
        end)
        "#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let asked: Vec<&Command> = tick.commands.iter().map(|(_, command)| command).collect();
    assert_eq!(asked.len(), 5, "{asked:?}");
    assert!(matches!(asked[0], Command::BlocksSet(set) if set.block == "ns:other"));
    assert!(matches!(asked[1], Command::ItemsGive(give) if give.count == 3 && give.player == 7));
    assert!(matches!(asked[2], Command::ParticlesEmit(emit) if emit.at.y == 2));
    assert!(matches!(asked[3], Command::EmotesPlay(play) if play.emote == "ns:wave"));
    assert!(matches!(asked[4], Command::EmotesOffer(offer) if offer.emotes.len() == 2));
}

#[test]
fn what_it_keeps_stays_until_reload() {
    let mut host = loaded(
        r#"
        local seen = 0
        players.on_joined(function(event)
            seen += 1
            print("seen", seen, event.player)
        end)
        "#,
    );
    for player in [1, 2] {
        host.push(Event::PlayersJoined(PlayersJoinedEvent { player }));
    }
    let tick = run(&mut host);
    let lines: Vec<&str> = tick.lines.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(lines, ["seen\t1\t1", "seen\t2\t2"]);
    host.clear();
    assert!(!host.hears(Hook::PlayersJoined));
}

#[test]
fn scripts_hear_an_event_in_the_order_loaded() {
    let mut host = host(Limits::default());
    for name in ["ns:first", "ns:second"] {
        let source = "blocks.on_used(function(event) blocks.set(event.at, \"ns:block\") end)";
        host.load(name, source).expect("loads");
    }
    host.push(Event::BlocksUsed(BlocksUsedEvent {
        player: 1,
        at: Pos { x: 0, y: 0, z: 0 },
        block: "ns:block".to_owned(),
    }));
    let tick = run(&mut host);
    let who: Vec<&str> = tick
        .commands
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(who, ["ns:first", "ns:second"]);
}

#[test]
fn an_experimental_module_needs_the_owners_word() {
    let mut host: ScriptHost<Flat> =
        ScriptHost::new(&GUEST, Limits::default(), &[]).expect("loads");
    let error = host.load("ns:test", "emotes.on_asked(function() end)");
    let Err(LoadError::Script { why, .. }) = error else {
        panic!("loaded: {error:?}");
    };
    assert!(why.contains("experimental"), "{why}");
    assert!(ScriptHost::<Flat>::new(&GUEST, Limits::default(), &["ns:none"]).is_err());
}

#[test]
fn the_sandbox_holds() {
    for source in [
        "io.write('x')",
        "os.time()",
        "require('x')",
        "load('return 1')",
        "loadstring('return 1')()",
        "blocks.set = nil",
        "table.insert = nil",
        "x = 1 getfenv().blocks.get = nil",
    ] {
        refused_at_load(source);
    }
    // The world is read and changed from a handler only.
    for source in [
        "blocks.get({ x = 0, y = 0, z = 0 })",
        "items.give(1, 'ns:item', 1)",
    ] {
        let why = refused_at_load(source);
        assert!(why.contains("handler"), "{why}");
    }
    assert!(refused_at_load("this is not Luau").contains("ns:test"));
}

#[test]
fn values_out_of_bounds_stop_the_script() {
    for source in [
        "blocks.set({ x = 1.5, y = 0, z = 0 }, 'ns:block')",
        "blocks.set({ x = 0/0, y = 0, z = 0 }, 'ns:block')",
        "blocks.set({ x = 1e10, y = 0, z = 0 }, 'ns:block')",
        "blocks.set({}, 'ns:block')",
        "blocks.set(event.at, string.rep('x', 300))",
        "blocks.set(event.at, 12)",
        "items.give(event.player, 'ns:item', 0)",
        "items.give(-1, 'ns:item', 1)",
        "emotes.offer(event.player, table.create(65, 'ns:wave'))",
        "emotes.offer(event.player, { 'ns:wave', 1 })",
        "for _ = 1, 65 do blocks.set(event.at, 'ns:block') end",
        "error({})",
    ] {
        failure_of(source);
    }
}

#[test]
fn an_endless_loop_is_stopped() {
    assert_eq!(failure_of("while true do end"), "it ran too long");
    // Catching the error does not buy time.
    let why = failure_of("while true do pcall(function() while true do end end) end");
    assert_eq!(why, "it ran too long");
    assert_eq!(refused_at_load("while true do end"), "it ran too long");
}

#[test]
fn a_loop_inside_a_library_call_is_stopped() {
    let why = failure_of("string.find(string.rep('a', 5000), '.-.-.-.-b$')");
    assert_eq!(why, "it ran too long");
}

#[test]
fn memory_is_capped() {
    let why =
        failure_of("local all = {} while true do table.insert(all, buffer.create(65536)) end");
    assert!(!why.is_empty());
    failure_of("local s = 'x' while true do s = s .. s end");
}

#[test]
fn deep_recursion_is_an_error() {
    failure_of("local function down(n) return down(n + 1) + 1 end down(0)");
    // Recursion through the C side, which has its own stack.
    failure_of(
        "local t = setmetatable({}, { __index = function(t, k) return t[k] end }) return t.x",
    );
}

#[test]
fn questions_are_counted() {
    let why = failure_of("while true do blocks.get(event.at) end");
    assert!(why.contains("questions"), "{why}");
}

#[test]
fn the_log_is_bounded() {
    let mut host = loaded(
        "local long = string.rep('é', 2000)
        blocks.on_broken(function() for _ = 1, 100 do print(long) end end)",
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(tick.lines.len(), 16);
    assert!(tick.lines.iter().all(|(_, line)| line.len() <= 1024));
}

#[test]
fn a_huge_answer_is_not_copied() {
    let limits = Limits {
        answer_bytes: 1024,
        ..Limits::default()
    };
    let mut host = host(limits);
    let source = "blocks.on_broken(function(event)
        for _ = 1, 64 do blocks.set(event.at, string.rep('x', 200)) end
    end)";
    host.load("ns:test", source).expect("loads");
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures.len(), 1, "{:?}", tick.failures);
    assert!(tick.commands.is_empty());
}

#[test]
fn a_busy_tick_defers_in_order_and_drops_past_the_queue() {
    let limits = Limits {
        tick_steps: 1,
        waiting: 3,
        ..Limits::default()
    };
    let mut host = host(limits);
    host.load(
        "ns:test",
        "players.on_joined(function(event) print(event.player) end)",
    )
    .expect("loads");
    for player in 1..=5 {
        host.push(Event::PlayersJoined(PlayersJoinedEvent { player }));
    }
    let mut seen = Vec::new();
    let tick = run(&mut host);
    assert_eq!((tick.dropped, tick.waiting), (2, 2));
    seen.extend(tick.lines);
    for _ in 0..2 {
        seen.extend(run(&mut host).lines);
    }
    let players: Vec<&str> = seen.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(players, ["1", "2", "3"]);
}

#[test]
fn a_costly_script_does_not_take_the_others_turn() {
    let mut host = host(Limits {
        tick_steps: 2_000_000,
        ..Limits::default()
    });
    host.load(
        "ns:costly",
        "players.on_joined(function() for _ = 1, 2000 do end print('costly') end)",
    )
    .expect("loads");
    host.load(
        "ns:cheap",
        "players.on_joined(function() print('cheap') end)",
    )
    .expect("loads");
    for player in 1..=50 {
        host.push(Event::PlayersJoined(PlayersJoinedEvent { player }));
    }
    let tick = run(&mut host);
    let of = |name: &str| tick.lines.iter().filter(|(who, _)| who == name).count();
    assert_eq!(of("ns:cheap"), 50, "all of the cheap one's events ran");
    assert!((1..50).contains(&of("ns:costly")), "{}", of("ns:costly"));
    assert_eq!(tick.waiting, 50 - of("ns:costly"));
}

#[test]
fn a_failed_script_leaves_the_others_running() {
    let mut host = loaded("players.on_left(function() error('boom') end)");
    host.load("ns:other", "players.on_left(function() print('here') end)")
        .expect("loads");
    host.push(Event::PlayersLeft(PlayersLeftEvent { player: 1 }));
    host.push(Event::PlayersLeft(PlayersLeftEvent { player: 2 }));
    let tick = run(&mut host);
    assert_eq!(tick.failures.len(), 1);
    assert!(
        tick.failures[0].why.contains("boom"),
        "{}",
        tick.failures[0].why
    );
    assert_eq!(tick.lines.len(), 2);
}

#[test]
fn events_that_ask_nothing_cost_no_memory() {
    let mut host = host(Limits {
        memory_bytes: 4 * 1024 * 1024,
        tick_steps: u64::MAX,
        waiting: usize::MAX,
        ..Limits::default()
    });
    let source = "players.on_joined(function() end)
        players.on_left(function(event) emotes.offer(event.player, {}) end)";
    host.load("ns:test", source).expect("loads");
    // Enough of them to fill that memory, did each keep a few bytes.
    for _ in 0..5 {
        for player in 1..=20_000 {
            host.push(Event::PlayersJoined(PlayersJoinedEvent { player }));
            host.push(Event::PlayersLeft(PlayersLeftEvent { player }));
        }
        let tick = run(&mut host);
        assert_eq!(tick.failures, []);
    }
}

#[test]
fn any_bytes_may_be_printed() {
    let mut host = loaded(
        r#"
        blocks.on_broken(function()
            print("a" .. string.rep("é", 600))
            print("\255\192\128 \237\160\128 end")
            print("one\ntwo\27[31m\0three")
            print(string.rep("x", 1022) .. "€€")
        end)
        "#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let lines: Vec<&str> = tick.lines.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0], format!("a{}", "é".repeat(511)));
    assert_eq!(lines[1], "??? ??? end");
    assert_eq!(lines[2], "one two [31m three");
    assert_eq!(lines[3], "x".repeat(1022));
    // What is not text never reaches the server, and says so.
    for source in [
        "blocks.set(event.at, '\\255')",
        "emotes.offer(event.player, { '\\255' })",
    ] {
        let why = failure_of(source);
        assert!(why.contains("name"), "{why}");
    }
    assert!(failure_of("error('a\\255\\nb')").ends_with("a? b"));
}

#[test]
fn a_stopped_script_leaves_the_queue() {
    let mut host = host(Limits {
        waiting: 4,
        tick_steps: 1,
        ..Limits::default()
    });
    host.load("ns:bad", "players.on_joined(function() error('boom') end)")
        .expect("loads");
    host.load("ns:good", "players.on_left(function() end)")
        .expect("loads");
    for player in 1..=4 {
        host.push(Event::PlayersJoined(PlayersJoinedEvent { player }));
    }
    let tick = run(&mut host);
    assert_eq!((tick.failures.len(), tick.waiting), (1, 0));
    host.push(Event::PlayersLeft(PlayersLeftEvent { player: 1 }));
    assert_eq!(run(&mut host).dropped, 0);
}

#[test]
fn a_sound_recursion_through_the_libraries_runs() {
    let mut host = loaded(
        r#"
        local function down(n)
            if n == 0 then return "" end
            return (string.gsub("x", "x", function() return down(n - 1) end))
        end
        players.on_joined(function() down(150) print("done") end)
        "#,
    );
    host.push(Event::PlayersJoined(PlayersJoinedEvent { player: 1 }));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(tick.lines.len(), 1);
}

#[test]
fn every_entry_of_the_api_is_there() {
    let mut source = String::new();
    for module in game_content::script_api::API {
        let names = (module.events.iter())
            .map(|event| format!("on_{}", event.name))
            .chain(module.reads.iter().map(|read| read.name.to_owned()))
            .chain(
                module
                    .commands
                    .iter()
                    .map(|command| command.name.to_owned()),
            );
        for name in names {
            let module = module.name;
            source.push_str(&format!(
                "assert(type({module}.{name}) == 'function', '{name}')\n"
            ));
        }
    }
    loaded(&source);
}

/// The committed guest is the one its sources make (`cargo xtask script-guest`).
#[test]
fn the_guest_is_built_of_the_sources_beside_it() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let inputs = include_str!("../guest/mossholm.inputs");
    let mut files = 0;
    for line in inputs.lines().skip(1) {
        let (hash, name) = line.split_once(' ').expect("a hash and a file");
        let mut contents = std::fs::read(format!("{root}/{name}")).expect(name);
        if !name.ends_with(".wasm") {
            contents.retain(|byte| *byte != b'\r');
        }
        assert_eq!(
            blake3::hash(&contents).to_string(),
            hash,
            "{name} changed: run `cargo xtask script-guest`"
        );
        files += 1;
    }
    let guest = format!("{root}/crates/game_script/guest");
    let sources = std::fs::read_dir(guest)
        .expect("the guest's folder")
        .filter_map(Result::ok)
        .filter(|entry| {
            let path = entry.path();
            path.extension()
                .is_some_and(|found| ["c", "cpp", "h"].iter().any(|known| found == *known))
        })
        .count();
    // The contract, the tool that builds and the guest itself.
    assert_eq!(files, sources + 3, "a source file is not listed");
}
