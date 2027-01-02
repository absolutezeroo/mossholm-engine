//! What a script can do, and everything a hostile one tries.

use std::path::Path;
use std::sync::LazyLock;

use game_content::blocks::ScriptParam;
use wasmtime::{Cache, CacheConfig};

use super::*;

mod asked;
mod boxes;
mod faults;
mod gives;
mod quota;
mod realms;
mod storage;

/// Compiled once for every test process, nextest giving each test its own: it takes seconds.
static GUEST: LazyLock<Guest> =
    LazyLock::new(|| Guest::compile_cached(&compiled_guests("tests")).expect("the guest compiles"));

/// The compiled guests kept in `target/script-guest/<folder>`, each under what it was made from
/// (the guest, the engine's settings, wasmtime's version): a changed one is compiled again. Never
/// in the system's shared temporary folder, where another user could leave code to run.
fn compiled_guests(folder: &str) -> Cache {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/script-guest")
        .join(folder);
    let mut config = CacheConfig::new();
    config.with_directory(folder);
    Cache::new(config).expect("the folder of the compiled guests opens")
}

thread_local! {
    /// The tick of [`Flat`]'s clock, for a test that lets time pass.
    static NOW: std::cell::Cell<u64> = const { std::cell::Cell::new(1234 * 30) };
    /// The realm that [`Flat`] has open beside the main one, with the player 9 and the creature 6 in it: none unless a test says so.
    static BESIDE: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    /// The one [`Flat`] answers of.
    static HERE: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

/// The height at which [`Flat`] has a block whose name is past any answer of the tests that bound them.
const LONG_NAMES: i32 = -5;

/// A world with one block and one player.
#[derive(Default)]
struct Flat;

impl ScriptWorld for Flat {
    fn cost(command: &Command) -> usize {
        if matches!(command, Command::ItemsCraft(_)) {
            16
        } else {
            1
        }
    }

    fn turn_to(&mut self, realm: Option<u32>) -> bool {
        HERE.set(realm);
        realm.is_none() || realm == BESIDE.get()
    }

    fn realm_name(&self) -> Option<String> {
        let named = HERE.get().map_or("main", |_| "ns:depths");
        Some(named.to_owned())
    }

    fn realms(&self) -> Vec<String> {
        vec!["ns:arena".to_owned(), "ns:depths".to_owned()]
    }

    fn open_realms(&self) -> Vec<u32> {
        BESIDE.get().into_iter().collect()
    }

    fn realm_key(&self) -> Option<String> {
        HERE.get().map(|_| "first".to_owned())
    }

    fn find_realm(&self, name: &str, key: Option<&str>) -> Option<u32> {
        (BESIDE.get()).filter(|_| (name, key) == ("ns:depths", Some("first")))
    }

    fn waiting(&self, player: u32) -> Vec<crate::WaitingStack> {
        let left = (player == 7).then(|| crate::WaitingStack {
            slot: 2,
            item: "ns:item".to_owned(),
            count: 12,
            wear: 1,
            realm: "ns:depths".to_owned(),
            left: 90.5,
            returns: true,
        });
        left.into_iter().collect()
    }

    fn block(&self, at: (i32, i32, i32)) -> Option<String> {
        let named = HERE.get().map_or("ns:block", |_| "ns:other");
        (at.1 == 0).then(|| named.to_owned())
    }

    fn block_box(&self, lowest: (i32, i32, i32), highest: (i32, i32, i32)) -> BlockBox {
        let block = |at: (i32, i32, i32)| match at.1 {
            LONG_NAMES => Some("x".repeat(2000)),
            _ => self.block(at),
        };
        box_of(lowest, highest, block, |name| Some(name.clone()))
    }

    fn origin(&self, at: (i32, i32, i32)) -> Option<(i32, i32, i32)> {
        (at.1 == 0).then_some((at.0, 0, 0))
    }

    fn revision(&self, at: (i32, i32, i32)) -> Option<u32> {
        (at.1 == 0).then_some(u32::MAX)
    }

    fn properties(&self, block: &str) -> Option<ScriptParam> {
        let fields = [
            ("lit", ScriptParam::Bool(true)),
            ("power", ScriptParam::Int(3)),
            ("facing", ScriptParam::Text("north".to_owned())),
        ];
        let fields = fields.map(|(key, value)| (key.to_owned(), value));
        match block {
            "ns:block[facing=north,lit=true,power=3]" => Some(ScriptParam::Map(fields.into())),
            "ns:plain" => Some(ScriptParam::Map(std::collections::BTreeMap::new())),
            _ => None,
        }
    }

    fn position(&self, player: u32) -> Option<Pos> {
        let realm = BESIDE.get().filter(|_| player == 9);
        (player == 7 || realm.is_some()).then_some(Pos {
            x: 1,
            y: 2,
            z: 3,
            realm,
        })
    }

    fn held(&self, player: u32) -> Option<String> {
        (player == 7).then(|| "ns:item".to_owned())
    }

    fn count(&self, player: u32, item: &str) -> u32 {
        if player == 7 && item == "ns:item" {
            5
        } else {
            0
        }
    }

    fn gauge(&self, player: u32, gauge: &str) -> Option<f64> {
        (player == 7 && gauge == "ns:gauge").then_some(12.5)
    }

    fn gauge_max(&self, player: u32, gauge: &str) -> Option<f64> {
        (player == 7 && gauge == "ns:gauge").then_some(20.0)
    }

    fn has_status(&self, player: u32, status: &str) -> bool {
        player == 7 && status == "ns:status"
    }

    fn creature_kind_is(&self, kind: &str, tag: &str) -> bool {
        kind == "ns:beast" && tag == "ns:group"
    }

    fn creature_deed(&self, id: u32) -> Option<String> {
        (id == 5).then(|| "sit".to_owned())
    }

    fn fluid_held(&self, at: (i32, i32, i32)) -> Option<String> {
        (at.1 == 2).then(|| "ns:fluid".to_owned())
    }

    fn fluid_amount(&self, at: (i32, i32, i32)) -> Option<u32> {
        (at.1 == 2).then_some(1_500)
    }

    fn fluid_capacity(&self, at: (i32, i32, i32)) -> Option<u32> {
        (at.1 == 2).then_some(4_000)
    }

    fn fluid_space(&self, at: (i32, i32, i32), fluid: &str) -> Option<u32> {
        (at.1 == 2 && fluid == "ns:fluid").then_some(2_500)
    }

    fn recipe(&self, name: &str) -> Option<crate::Recipe> {
        (name == "ns:made").then(|| crate::Recipe {
            name: name.to_owned(),
            at: vec!["ns:place".to_owned()],
            takes: vec![crate::Ingredient {
                items: vec!["ns:item".to_owned(), "ns:other".to_owned()],
                count: 2,
                wears: 0,
                leaves: Some("ns:left".to_owned()),
                keeps_data: false,
                improves: Some("ns:keen".to_owned()),
                level: Some(3),
            }],
            gives: vec![crate::Given {
                item: "ns:thing".to_owned(),
                count: 4,
                chance: 1000,
            }],
            group: None,
        })
    }

    fn recipes_giving(&self, item: &str, after: Option<&str>) -> Vec<String> {
        (item == "ns:thing" && after.is_none())
            .then(|| "ns:made".to_owned())
            .into_iter()
            .collect()
    }

    fn all_tables(&self, after: Option<&str>) -> Vec<String> {
        let all = ["ns:chest", "ns:nest"].into_iter();
        all.filter(|name| after.is_none_or(|after| *name > after))
            .map(str::to_owned)
            .collect()
    }

    fn tables_in_group(&self, group: &str, after: Option<&str>) -> Vec<String> {
        let all = self.all_tables(after);
        if group == "ns:found" { all } else { Vec::new() }
    }

    fn table_entries(&self, table: &str, after: u32) -> Option<Vec<LootEntry>> {
        let choice = |item: Option<&str>, table: Option<&str>| LootChoice {
            item: item.map(str::to_owned),
            table: table.map(str::to_owned),
            itself: false,
            least: 2,
            most: 3,
            weight: 5,
            conditional: table.is_some(),
        };
        let entry = |name: Option<&str>, choices: Vec<LootChoice>| LootEntry {
            name: name.map(str::to_owned),
            item: choices.is_empty().then(|| "ns:item".to_owned()),
            table: None,
            itself: false,
            choices,
            least: 1,
            most: 4,
            chance: 250,
            conditional: false,
            improved: true,
            last: name.is_none(),
        };
        let several = vec![
            choice(Some("ns:other"), None),
            choice(None, Some("ns:nest")),
        ];
        let all = [entry(Some("first"), Vec::new()), entry(None, several)];
        let after = usize::try_from(after).unwrap_or(usize::MAX);
        (table == "ns:chest").then(|| all.into_iter().skip(after).collect())
    }

    fn draw_table(
        &self,
        table: &str,
        at: Option<(i32, i32, i32)>,
        tool: Option<&str>,
    ) -> Option<(Vec<LootDrawn>, u32)> {
        let drawn = |item: &str, count| LootDrawn {
            item: item.to_owned(),
            count,
        };
        let there = at.map(|(x, _, _)| drawn("ns:item", x.unsigned_abs()));
        let with = tool.map(|tool| drawn(tool, 1));
        match table {
            "ns:chest" => Some((there.into_iter().chain(with).collect(), 2)),
            // One that looks at as many entries as a pack may have it do.
            "ns:endless" => Some((Vec::new(), 100_000)),
            _ => None,
        }
    }

    fn creature(&self, id: u32) -> Option<crate::Creature> {
        let realm = BESIDE.get().filter(|_| id == 6);
        (id == 5 || realm.is_some()).then(|| crate::Creature {
            id,
            kind: "ns:beast".to_owned(),
            at: Pos {
                x: 1,
                y: 2,
                z: 3,
                realm,
            },
        })
    }

    fn creatures_around(
        &self,
        _: (i32, i32, i32),
        _: u32,
        kind: Option<&str>,
        after: Option<u32>,
    ) -> Vec<crate::Creature> {
        let found = after.is_none() && kind.is_none_or(|kind| kind == "ns:beast");
        found
            .then(|| self.creature(5))
            .flatten()
            .into_iter()
            .collect()
    }

    fn creature_gauge(&self, id: u32, gauge: &str) -> Option<f64> {
        (matches!(id, 5 | 6) && gauge == "ns:life").then_some(4.0)
    }

    fn ground_stacks(
        &self,
        from: (i32, i32, i32),
        _: (i32, i32, i32),
        after: Option<u32>,
    ) -> Vec<crate::GroundStack> {
        (after.is_none())
            .then(|| crate::GroundStack {
                id: 7,
                at: Pos {
                    x: from.0,
                    y: from.1,
                    z: from.2,
                    realm: None,
                },
                item: "ns:item".to_owned(),
                count: 3,
                wear: 0,
                gathered: true,
            })
            .into_iter()
            .collect()
    }

    fn status_left(&self, player: u32, status: &str) -> Option<f64> {
        self.has_status(player, status).then_some(1.5)
    }

    fn yaw(&self, player: u32) -> Option<f64> {
        (player == 7).then_some(90.0)
    }

    fn pitch(&self, player: u32) -> Option<f64> {
        (player == 7).then_some(-45.0)
    }

    fn slot(&self, player: u32) -> Option<u32> {
        (player == 7).then_some(3)
    }

    fn items(&self, player: u32) -> Vec<String> {
        let items = (player == 7).then(|| vec!["ns:item".to_owned()]);
        items.unwrap_or_default()
    }

    fn stack(&self, player: u32, slot: u32) -> Option<Stack> {
        (player == 7 && slot == 3).then(|| Stack {
            item: "ns:item".to_owned(),
            count: 4,
            wear: 2,
        })
    }

    fn stack_data(&self, _: &str, _: u32, _: u32) -> Option<Vec<u8>> {
        None
    }

    fn block_data(&self, _: &str, _: (i32, i32, i32)) -> Option<Vec<u8>> {
        None
    }

    fn container_data(&self, _: &str, _: (i32, i32, i32), _: u32) -> Option<Vec<u8>> {
        None
    }

    fn container_stack(&self, at: (i32, i32, i32), slot: u32) -> Option<Stack> {
        self.stack(if at == (1, 2, 3) { 7 } else { 0 }, slot)
    }

    fn worn(&self, player: u32) -> Vec<WornStack> {
        let ring = (player == 7).then(|| WornStack {
            place: "ns:finger".to_owned(),
            slot: 8194,
            item: "ns:ring".to_owned(),
            wear: 2,
        });
        ring.into_iter().collect()
    }

    fn inside(&self, player: u32, slot: u32) -> Vec<InnerStack> {
        let held = (player == 7 && slot == 1).then(|| InnerStack {
            slot: 3,
            item: "ns:item".to_owned(),
            count: 500,
            wear: 0,
        });
        held.into_iter().collect()
    }

    fn improvements(&self, player: u32, slot: u32) -> Vec<Improvement> {
        let keen = (player == 7 && slot == 3).then(|| Improvement {
            name: "ns:keen".to_owned(),
            level: 2,
        });
        keen.into_iter().collect()
    }

    fn item_kind(&self, item: &str) -> Option<ItemKind> {
        (item == "ns:item").then(|| ItemKind {
            stack: 1,
            uses: Some(60),
            tools: vec![ItemTool {
                tool_class: "ns:pick".to_owned(),
                tier: 2,
                speed: 400,
            }],
            places: Some("ns:block".to_owned()),
            places_takes: 3,
            places_within: Some(4.5),
            projectile: None,
            thrown: false,
            drawn: true,
            consumed: false,
            holds: None,
        })
    }

    fn goes_on(&self, item: &str, block: &str) -> bool {
        (item, block) == ("ns:item", "ns:block")
    }

    fn shoots(&self, item: &str, other: &str) -> bool {
        (item, other) == ("ns:item", "ns:other")
    }

    fn all_improvements(&self, after: Option<&str>) -> Vec<String> {
        let all = ["ns:keen", "ns:tough"].into_iter();
        all.filter(|name| after.is_none_or(|after| *name > after))
            .map(str::to_owned)
            .collect()
    }

    fn improvements_fitting(&self, item: &str, after: Option<&str>) -> Vec<String> {
        let all = self.all_improvements(after);
        if item == "ns:item" { all } else { Vec::new() }
    }

    fn improvement_levels(&self, name: &str) -> Option<u32> {
        (name == "ns:keen").then_some(3)
    }

    fn improvement_excludes(&self, one: &str, other: &str) -> bool {
        one != other && one.starts_with("ns:") && other.starts_with("ns:")
    }

    fn container_improvements(&self, at: (i32, i32, i32), slot: u32) -> Vec<Improvement> {
        self.improvements(if at == (1, 2, 3) { 7 } else { 0 }, slot)
    }

    fn container_inside(&self, at: (i32, i32, i32), slot: u32) -> Vec<InnerStack> {
        self.inside(if at == (1, 2, 3) { 7 } else { 0 }, slot)
    }

    fn container_count(&self, at: (i32, i32, i32), item: &str) -> Option<u32> {
        (at == (1, 2, 3)).then(|| if item == "ns:item" { 4 } else { 0 })
    }

    fn container_space(&self, at: (i32, i32, i32), _: &str) -> Option<u32> {
        (at == (1, 2, 3)).then_some(60)
    }

    fn container_items(&self, at: (i32, i32, i32)) -> Vec<String> {
        let items = (at == (1, 2, 3)).then(|| vec!["ns:item".to_owned(), "ns:other".to_owned()]);
        items.unwrap_or_default()
    }

    fn hour(&self) -> f64 {
        HERE.get().map_or(18.5, |_| 6.0)
    }

    fn day(&self) -> u32 {
        3
    }

    fn weather(&self) -> Option<String> {
        Some("ns:weather".to_owned())
    }

    fn weather_left(&self) -> Option<f64> {
        None
    }

    fn mode(&self, player: u32) -> Option<String> {
        (player == 7).then(|| "ns:mode".to_owned())
    }

    fn mode_rule(&self, player: u32, rule: &str) -> Option<bool> {
        (player == 7 && rule == "harmed").then_some(false)
    }

    fn modes(&self) -> Vec<String> {
        vec!["ns:mode".to_owned(), "ns:other".to_owned()]
    }

    fn players(&self) -> Vec<u32> {
        vec![7, 9]
    }

    fn screen(&self, player: u32) -> Option<String> {
        (player == 7).then(|| "ns:screen".to_owned())
    }

    fn screen_input(&self, player: u32, screen: &str, input: &str) -> Option<ScriptParam> {
        let own = player == 7 && screen == "ns:screen" && input == "way";
        own.then(|| ScriptParam::Text("left".to_owned()))
    }

    fn params(&self, script: &str, block: &str) -> Option<ScriptParam> {
        if script != "ns:test" || block != "ns:block" {
            return None;
        }
        let list = ScriptParam::List(vec![ScriptParam::Int(2), ScriptParam::Bool(true)]);
        let fields = [("list", list), ("name", ScriptParam::Text("a".to_owned()))];
        let fields = fields.map(|(key, value)| (key.to_owned(), value));
        Some(ScriptParam::Map(fields.into()))
    }

    fn ticks(&self) -> u64 {
        NOW.get()
    }

    fn tick_rate(&self) -> u32 {
        30
    }
}

fn host(limits: Limits) -> ScriptHost<Flat> {
    ScriptHost::new(&GUEST, limits, &["emotes"]).expect("the guest loads")
}

impl ScriptHost<Flat> {
    /// What the scripts make of what a block gives, where nothing with data can be made.
    fn give(
        &mut self,
        world: Flat,
        giving: ItemsBlockGivesEvent,
        size: impl Fn(&str) -> Option<u32>,
    ) -> (Option<Flat>, Vec<Stack>) {
        let giving = Event::ItemsBlockGives(giving);
        self.change_gives(world, giving, size, |_, _, _| false)
    }
}

fn loaded(source: &str) -> ScriptHost<Flat> {
    let mut host = host(Limits::default());
    host.load("ns:test", source).expect("the script loads");
    host
}

/// Limits under which the first failure of a script stops it.
fn strict() -> Limits {
    Limits {
        failures: 1,
        ..Limits::default()
    }
}

/// As [`loaded`], by a server that stops a script at its first failure.
fn loaded_strict(source: &str) -> ScriptHost<Flat> {
    let mut host = host(strict());
    host.load("ns:test", source).expect("the script loads");
    host
}

fn broken(player: u32) -> Event {
    Event::BlocksBroken(BlocksBrokenEvent {
        player,
        at: Pos {
            x: 4,
            y: 0,
            z: -4,
            realm: None,
        },
        origin: Pos {
            x: 4,
            y: -1,
            z: -4,
            realm: None,
        },
        part: 1,
        block: "ns:block".to_owned(),
        was: "ns:block".to_owned(),
        revision: 3_000_000_000,
    })
}

fn run(host: &mut ScriptHost<Flat>) -> Tick {
    let (world, tick) = host.run(Flat);
    assert!(world.is_some(), "the world comes back");
    tick
}

/// The one failure of `source`'s handler of a broken block.
fn failure_of(source: &str) -> String {
    let mut host = loaded_strict(&format!("blocks.on_broken(function(event) {source} end)"));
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
            sounds.play("ns:sound", players.position(event.player))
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
    let asked: Vec<&Command> = tick.commands.iter().map(|asked| &asked.command).collect();
    assert_eq!(asked.len(), 6, "{asked:?}");
    assert!(matches!(asked[0], Command::BlocksSet(set) if set.block == "ns:other"));
    assert!(matches!(asked[1], Command::ItemsGive(give) if give.count == 3 && give.player == 7));
    assert!(matches!(asked[2], Command::ParticlesEmit(emit) if emit.at.y == 2));
    assert!(matches!(asked[3], Command::SoundsPlay(play) if play.sound == "ns:sound"));
    assert!(matches!(asked[4], Command::EmotesPlay(play) if play.emote == "ns:wave"));
    assert!(matches!(asked[5], Command::EmotesOffer(offer) if offer.emotes.len() == 2));
}

#[test]
fn a_screen_is_opened_filled_and_heard() {
    let mut host = loaded(
        r#"
        screens.on_pressed(function(event)
            assert(event.screen == "ns:screen" and event.action == "buy" and event.inputs == nil)
            assert(screens.shown(event.player) == "ns:screen")
            assert(screens.shown(99) == nil)
            screens.open(event.player, "ns:other")
            screens.set_number(event.player, "ns:other", "price", -3)
            screens.set_flag(event.player, "ns:other", "ready", true)
            screens.set_text(event.player, "ns:other", "label", "hello")
            screens.set_item(event.player, "ns:other", "shown", "ns:item", 2)
            screens.set_item(event.player, "ns:other", "shown", nil)
        end)
        screens.on_closed(function(event)
            screens.close(event.player, event.screen)
        end)
        "#,
    );
    host.push(Event::ScreensPressed(ScreensPressedEvent {
        player: 7,
        screen: "ns:screen".to_owned(),
        action: "buy".to_owned(),
        inputs: None,
    }));
    host.push(Event::ScreensClosed(ScreensClosedEvent {
        player: 7,
        screen: "ns:screen".to_owned(),
    }));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let asked: Vec<&Command> = tick.commands.iter().map(|asked| &asked.command).collect();
    assert_eq!(asked.len(), 7, "{asked:?}");
    assert!(matches!(asked[0], Command::ScreensOpen(open) if open.screen == "ns:other"));
    assert!(matches!(asked[1], Command::ScreensSetNumber(set) if set.number == -3));
    assert!(matches!(asked[2], Command::ScreensSetFlag(set) if set.flag));
    assert!(matches!(asked[3], Command::ScreensSetText(set) if set.text == "hello"));
    assert!(matches!(asked[4], Command::ScreensSetItem(set) if set.count == 2));
    assert!(matches!(asked[5], Command::ScreensSetItem(set) if set.item.is_none()));
    assert!(matches!(asked[6], Command::ScreensClose(close) if close.screen == "ns:screen"));
}

#[test]
fn a_display_is_shown_filled_and_hidden() {
    let mut host = loaded(
        r#"
        screens.on_closed(function(event)
            local player = event.player
            displays.show(player, "ns:quest")
            displays.set_number(player, "ns:quest", "done", -3)
            displays.set_flag(player, "ns:quest", "urgent", true)
            displays.set_text(player, "ns:quest", "title", "")
            displays.hide(player, "ns:quest")
            assert(not pcall(displays.show, player))
            assert(not pcall(displays.set_number, player, "ns:quest", "done", 0.5))
            assert(not pcall(displays.set_flag, player, "ns:quest", "urgent", 1))
            assert(not pcall(displays.set_text, player, "ns:quest", "title", string.rep("x", 257)))
        end)
        "#,
    );
    host.push(Event::ScreensClosed(ScreensClosedEvent {
        player: 7,
        screen: "ns:screen".to_owned(),
    }));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let asked: Vec<&Command> = tick.commands.iter().map(|asked| &asked.command).collect();
    assert_eq!(asked.len(), 5, "{asked:?}");
    assert!(matches!(asked[0], Command::DisplaysShow(show) if show.screen == "ns:quest"));
    assert!(matches!(asked[1], Command::DisplaysSetNumber(set) if set.number == -3));
    assert!(matches!(asked[2], Command::DisplaysSetFlag(set) if set.flag));
    assert!(matches!(asked[3], Command::DisplaysSetText(set) if set.text.is_empty()));
    assert!(matches!(asked[4], Command::DisplaysHide(hide) if hide.player == 7));
}

/// An input reaches a script as its kind is, and comes back from it so.
#[test]
fn the_inputs_of_a_screen_are_heard_read_and_set() {
    let mut host = loaded(
        r#"
        screens.on_entered(function(event)
            assert(event.screen == "ns:screen" and event.name == "way" and event.value == "right")
            assert(screens.input(event.player, event.screen, "way") == "left")
            assert(screens.input(event.player, event.screen, "gone") == nil)
            assert(screens.input(99, event.screen, "way") == nil)
            screens.set_input(event.player, event.screen, "way", "left")
            screens.set_input(event.player, event.screen, "count", 12)
            screens.set_input(event.player, event.screen, "half", 0.5)
            screens.refuse_option(event.player, event.screen, "way", "right", "shut")
            screens.allow_option(event.player, event.screen, "way", "left")
            for _, wrong in { {}, false } do
                assert(pcall(screens.set_input, event.player, event.screen, "way", wrong) == not wrong)
            end
            assert(not pcall(screens.set_input, event.player, event.screen, "way"))
            assert(not pcall(screens.refuse_option, event.player, event.screen, "way", "right"))
        end)
        screens.on_pressed(function(event)
            assert(event.inputs.way == "right")
            screens.close(event.player, event.screen)
        end)
        "#,
    );
    let right = ScriptParam::Text("right".to_owned());
    host.push(Event::ScreensEntered(ScreensEnteredEvent {
        player: 7,
        screen: "ns:screen".to_owned(),
        name: "way".to_owned(),
        value: Some(crate::stored_value(&right)),
    }));
    let inputs = ScriptParam::Map([("way".to_owned(), right)].into());
    host.push(Event::ScreensPressed(ScreensPressedEvent {
        player: 7,
        screen: "ns:screen".to_owned(),
        action: "go".to_owned(),
        inputs: Some(crate::stored_value(&inputs)),
    }));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let asked: Vec<&Command> = tick.commands.iter().map(|asked| &asked.command).collect();
    let set = |at: usize| match asked[at] {
        Command::ScreensSetInput(set) => set.value.as_deref().and_then(crate::read_scalar),
        other => panic!("{other:?}"),
    };
    assert_eq!(set(0), Some(ScriptParam::Text("left".to_owned())));
    assert_eq!(set(1), Some(ScriptParam::Int(12)));
    assert_eq!(set(2), None, "no kind takes a fraction");
    assert!(matches!(asked[3], Command::ScreensRefuseOption(set) if set.reason == "shut"));
    assert!(matches!(asked[4], Command::ScreensAllowOption(set) if set.option == "left"));
    assert_eq!(set(5), Some(ScriptParam::Bool(false)));
    assert!(matches!(asked[6], Command::ScreensClose(_)));
    assert_eq!(asked.len(), 7);
}

/// While no row is chosen an input holds nothing: heard and set as `nil`, which is not a value forgotten.
#[test]
fn an_input_without_a_row_is_nil() {
    let mut host = loaded(
        r#"
        screens.on_entered(function(event)
            assert(event.name == "offer" and event.value == nil)
            screens.set_input(event.player, event.screen, "offer", nil)
            assert(not pcall(screens.set_input, event.player, event.screen, "offer"))
        end)
        "#,
    );
    host.push(Event::ScreensEntered(ScreensEnteredEvent {
        player: 7,
        screen: "ns:screen".to_owned(),
        name: "offer".to_owned(),
        value: None,
    }));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let [asked] = tick.commands.as_slice() else {
        panic!("{:?}", tick.commands);
    };
    assert!(matches!(&asked.command, Command::ScreensSetInput(set) if set.value.is_none()));
}

#[test]
fn the_rows_of_a_list_are_asked_as_they_are_written() {
    let mut host = loaded(
        r#"
        blocks.on_broken(function(event)
            lists.create("all", "ns:s", "offers")
            lists.create("none", "ns:s", "offers", {})
            lists.create("two", "ns:s", "offers", { 7, 8 })
            lists.set("all", {
                { id = "bread", price = 3, ready = true },
                { id = "salt", refused = "sold_out", price = 4, ready = false },
            })
            lists.set("all", {})
            lists.remove("all", { "bread", "salt" })
            lists.remove("all", {})
            screens.show_list(event.player, "ns:s", "offers", "two")
            lists.allow("two", 9)
            lists.forbid("two", 7)
            lists.drop("two")
        end)
        "#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let asked: Vec<&Command> = tick.commands.iter().map(|asked| &asked.command).collect();
    let players = |at: usize| match asked[at] {
        Command::ListsCreate(create) => create.players.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(players(0), None, "for everyone");
    assert_eq!(players(1), Some(Vec::new()), "for nobody");
    assert_eq!(players(2), Some(vec![7, 8]));
    let rows = |at: usize| match asked[at] {
        Command::ListsSet(set) => crate::read_rows(&set.rows).expect("rows"),
        other => panic!("{other:?}"),
    };
    let text = |text: &str| ScriptParam::Text(text.to_owned());
    let set = rows(3);
    assert_eq!(set.len(), 2);
    assert_eq!(set[0].get("id"), Some(&text("bread")));
    assert_eq!(set[0].get("price"), Some(&ScriptParam::Int(3)));
    assert_eq!(set[0].get("ready"), Some(&ScriptParam::Bool(true)));
    assert_eq!((set[0].len(), set[1].len()), (3, 4));
    assert_eq!(set[1].get("refused"), Some(&text("sold_out")));
    assert!(rows(4).is_empty());
    assert!(matches!(asked[5], Command::ListsRemove(remove) if remove.ids == ["bread", "salt"]));
    assert!(matches!(asked[6], Command::ListsRemove(remove) if remove.ids.is_empty()));
    assert!(matches!(asked[7], Command::ScreensShowList(show)
        if (show.player, show.list.as_str(), show.source.as_str()) == (7, "offers", "two")));
    assert!(matches!(asked[8], Command::ListsAllow(allow) if allow.player == 9));
    assert!(matches!(asked[9], Command::ListsForbid(forbid) if forbid.player == 7));
    assert!(matches!(asked[10], Command::ListsDrop(drop) if drop.source == "two"));
    assert_eq!(asked.len(), 11);
}

/// Each is an error of the script's, which it may catch, and asks nothing.
#[test]
fn what_no_list_takes_is_an_error_of_the_script() {
    let mut host = loaded(
        r#"
        blocks.on_broken(function(event)
            local many, ids = {}, {}
            for at = 1, 1025 do many[at] = at end
            for at = 1, 1001 do ids[at] = "row" end
            for _, wrong in {
                function() lists.create("", "ns:s", "offers") end,
                function() lists.create("all", "ns:s", "offers", 7) end,
                function() lists.create("all", "ns:s", "offers", { "ada" }) end,
                function() lists.create("all", "ns:s", "offers", many) end,
                function() lists.create("all", "ns:s") end,
                function() lists.allow("all") end,
                function() lists.set("all") end,
                function() lists.set("all", "bread") end,
                function() lists.set("all", { { id = print } }) end,
                function() lists.set("all", { { id = string.rep("x", 17000) } }) end,
                function() lists.remove("all", "bread") end,
                function() lists.remove("all", { 5 }) end,
                function() lists.remove("all", ids) end,
                function() lists.drop() end,
                function() screens.show_list(event.player, "ns:s", "offers") end,
            } do
                assert(not pcall(wrong))
            end
        end)
        "#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert!(tick.commands.is_empty(), "{:?}", tick.commands);
}

/// The guest writes them, and nothing vouches for the guest.
#[test]
fn damaged_rows_are_an_error() {
    use crate::NotRows;

    let map = |fields: &[(&str, ScriptParam)]| {
        let fields = fields.iter().cloned();
        ScriptParam::Map(
            fields
                .map(|(name, value)| (name.to_owned(), value))
                .collect(),
        )
    };
    let id = |id: &str| ("id", ScriptParam::Text(id.to_owned()));
    let read = |rows: &ScriptParam| crate::read_rows(&crate::stored_value(rows));
    let list = ScriptParam::List;
    let good = list(vec![
        map(&[id("a"), ("price", ScriptParam::Int(3))]),
        map(&[id("b")]),
    ]);
    assert_eq!(read(&good).map(|rows| rows.len()), Ok(2));
    let good = crate::stored_value(&good);
    for end in 0..good.len() {
        assert!(crate::read_rows(&good[..end]).is_err(), "{end}");
    }
    assert!(crate::read_rows(&[&good[..], &[0]].concat()).is_err());

    // Counts that no bytes follow: nothing is made of them.
    let endless = [&[1, 5][..], &u32::MAX.to_le_bytes()].concat();
    assert_eq!(crate::read_rows(&endless), Err(NotRows::NoList));
    for wrong in [ScriptParam::Int(3), map(&[id("a")])] {
        assert_eq!(read(&wrong), Err(NotRows::NoList), "{wrong:?}");
    }
    let words = list(vec![ScriptParam::Text("a".to_owned())]);
    let list_in_list = list(vec![list(vec![ScriptParam::Int(1)])]);
    for wrong in [words, list_in_list] {
        assert_eq!(read(&wrong), Err(NotRows::NoRow(1)), "{wrong:?}");
    }
    let table = list(vec![map(&[id("a")]), map(&[("deep", list(Vec::new()))])]);
    let why = NotRows::Holds {
        row: 2,
        name: "deep".to_owned(),
    };
    assert_eq!(read(&table), Err(why));
}

/// What a guest hands over may be any bytes.
#[test]
fn a_damaged_scalar_is_none() {
    let text = crate::stored_value(&ScriptParam::Text("left".to_owned()));
    for end in 0..text.len() {
        assert_eq!(crate::read_scalar(&text[..end]), None, "{end}");
    }
    let longer = [&text[..], &[0]].concat();
    let table = crate::stored_value(&ScriptParam::List(Vec::new()));
    let huge = [&[1, 3][..], &1e300_f64.to_le_bytes()].concat();
    let none = [&[1, 3][..], &f64::NAN.to_le_bytes()].concat();
    let bytes = vec![1, 4, 1, 0, 0, 0, 0xff];
    for wrong in [longer, table, huge, none, bytes, vec![2, 1], vec![1, 9]] {
        assert_eq!(crate::read_scalar(&wrong), None, "{wrong:?}");
    }
}

#[test]
fn new_scripts_take_over_what_is_kept_and_what_waits() {
    let source = r#"
        blocks.on_broken(function(event)
            local seen = (storage.get("seen") or 0) + 1
            storage.set("seen", seen)
            print(seen)
        end)
    "#;
    let mut old = loaded(source);
    old.push(broken(7));
    run(&mut old);
    old.push(broken(7));
    let mut new = loaded(source);
    new.take_over(&mut old);
    assert_eq!(old.waiting(), 0);
    let tick = run(&mut new);
    assert_eq!(tick.lines, [("ns:test".to_owned(), "2".to_owned())]);
    let stats = new.take_stats(None);
    assert_eq!(stats.len(), 1);
    assert_eq!((stats[0].events, &stats[0].stopped), (1, &None));
    assert!(stats[0].steps > 0);
    assert_eq!(new.take_stats(None)[0].events, 0);
}

#[test]
fn what_is_published_is_still_read_after_new_scripts_take_over() {
    let asker = r#"blocks.on_broken(function() storage.set("public:rate", 3) end)"#;
    let machine = r#"blocks.on_broken(function() print(mods.read("ns", "public:rate")) end)"#;
    let mut old = two(asker, "");
    old.push(broken(7));
    run(&mut old);
    let mut new = two("", machine);
    new.take_over(&mut old);
    new.push(broken(7));
    let tick = run(&mut new);
    assert_eq!(tick.failures, []);
    assert_eq!(printed(&tick), ["3"]);
}

#[test]
fn what_a_script_loses_is_counted_and_asking_of_one_leaves_the_others() {
    let mut host = two_within(
        strict(),
        r#"blocks.on_broken(function() mods.send("ns:nobody", "x") end)"#,
        r#"blocks.on_broken(function() error("no") end)"#,
    );
    let waiting = Limits::default().waiting;
    host.set_clock(100, 30);
    for _ in 0..waiting + 2 {
        host.push(broken(7));
    }
    host.set_clock(160, 30);
    host.count_refused([("ns:asker".to_owned(), "items.take".to_owned())]);
    host.count_refused([("ns:none".to_owned(), "items.take".to_owned())]);
    let asker = host.take_stats(Some("ns:asker"));
    let [asker] = asker.as_slice() else {
        panic!("{asker:?}");
    };
    let waiting_now = waiting as u64 + 2;
    assert_eq!(
        (asker.received, asker.dropped, asker.waiting),
        (waiting_now, 2, waiting)
    );
    assert_eq!(asker.refused, [("items.take".to_owned(), 1)]);
    // Sixty ticks since they were queued, at thirty a second.
    assert_eq!(asker.oldest_ms, 2000);
    run(&mut host);
    let after = host.take_stats(None);
    // Its own count began again, the other's did not.
    assert_eq!(after[0].dropped, 0);
    assert!(
        after[0].refused.iter().any(|(name, _)| name == "mods.send"),
        "{:?}",
        after[0].refused
    );
    assert_eq!(after[1].dropped, 2);
    assert!(after[1].stopped.is_some());
    assert!(host.take_stats(Some("ns:none")).is_empty());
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
        at: Pos {
            x: 0,
            y: 0,
            z: 0,
            realm: None,
        },
        origin: Pos {
            x: 0,
            y: 0,
            z: 0,
            realm: None,
        },
        part: 0,
        block: "ns:block".to_owned(),
        was: "ns:block".to_owned(),
        revision: 1,
    }));
    let tick = run(&mut host);
    let who: Vec<&str> = tick
        .commands
        .iter()
        .map(|asked| asked.script.as_str())
        .collect();
    assert_eq!(who, ["ns:first", "ns:second"]);
}

/// Without it every test would compile the guest again, and nothing would say so.
#[test]
fn a_compiled_guest_is_read_back_and_runs() {
    // A folder of its own: the other tests may be writing in theirs.
    let cache = compiled_guests("read-back");
    Guest::compile_cached(&cache).expect("the guest compiles");
    let before = cache.cache_hits();
    let guest = Guest::compile_cached(&cache).expect("the guest is read back");
    assert_eq!(cache.cache_hits(), before + 1, "in {:?}", cache.directory());

    let mut host: ScriptHost<Flat> =
        ScriptHost::new(&guest, Limits::default(), &[]).expect("the guest loads");
    host.load("ns:test", "local kept = 1")
        .expect("the script loads");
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
        "modes.set(event.player, string.rep('x', 300))",
        "modes.set(event.player)",
        "modes.set(-1, 'ns:mode')",
        "modes.rule(event.player, string.rep('x', 300))",
        "modes.of('ns:mode')",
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
    let mut host = loaded_strict("players.on_left(function() error('boom') end)");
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
        ..strict()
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

#[test]
fn a_script_reads_who_is_there_what_they_hold_and_the_time() {
    let mut host = loaded(
        r#"blocks.on_broken(function(event)
            local all = players.all()
            print(#all, all[1], all[2])
            print(items.count(event.player, "ns:item"), items.count(event.player, "ns:other"))
            print(items.count(99, "ns:item"), time.now())
        end)"#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let lines: Vec<&str> = tick.lines.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(lines, ["2\t7\t9", "5\t0", "0\t1234"]);
}

#[test]
fn a_refusal_is_told_to_the_script_that_asked_alone() {
    let mut host = host(Limits::default());
    let source = r#"server.on_refused(function(event)
        print(event.command, event.why, event.player, event.name, event.count, event.at)
        items.give(event.player, event.name, event.count)
    end)"#;
    host.load("ns:asker", source).expect("loads");
    host.load("ns:other", source).expect("loads");
    host.tell(
        "ns:asker",
        Event::ServerRefused(ServerRefusedEvent {
            command: "items.take".to_owned(),
            why: "no".to_owned(),
            player: Some(7),
            at: None,
            name: Some("ns:item".to_owned()),
            count: Some(2),
        }),
    );
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let lines: Vec<(&str, &str)> = (tick.lines.iter())
        .map(|(script, line)| (script.as_str(), line.as_str()))
        .collect();
    assert_eq!(lines, [("ns:asker", "items.take\tno\t7\tns:item\t2\tnil")]);
    let [asked] = tick.commands.as_slice() else {
        panic!("{:?}", tick.commands);
    };
    assert!(asked.of_a_refusal, "its refusal would be told to nobody");
}

#[test]
fn a_timer_is_heard_once_when_due_by_the_script_that_started_it() {
    let mut host = host(Limits::default());
    let source = r#"blocks.on_broken(function(event)
        print(timers.start("cook", 0, { player = event.player }), timers.left("cook"))
        print(timers.start("later", 60), timers.stop("never"))
    end)
    timers.on_fired(function(event)
        print("fired", event.name, event.value.player, timers.left(event.name))
    end)"#;
    host.load("ns:asker", source).expect("loads");
    host.load(
        "ns:other",
        "timers.on_fired(function() print('not mine') end)",
    )
    .expect("loads");
    host.push(broken(7));
    let started = run(&mut host);
    assert_eq!(started.failures, []);
    let lines: Vec<&str> = started
        .lines
        .iter()
        .map(|(_, line)| line.as_str())
        .collect();
    // Never within the tick that starts it: one tick away.
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("true\t0.03"), "{lines:?}");
    assert_eq!(lines[1], "true\tfalse");
    assert_eq!(started.changes.len(), 2);
    // `Flat` stands still at one tick: nothing is due in it.
    assert!(!host.has_due(1234 * 30));
    assert!(host.has_due(1234 * 30 + 1));
}

#[test]
fn a_saved_timer_that_is_due_is_heard_and_gone() {
    let mut host = host(Limits::default());
    let mut saved = 10_u64.to_le_bytes().to_vec();
    // No value: the eight bytes of the tick alone.
    host.restore_timer("ns:test\u{1f}cook", &saved);
    saved.clear();
    host.restore_timer("ns:test\u{1f}damaged", &saved);
    host.restore_timer("no separator", &10_u64.to_le_bytes());
    host.load(
        "ns:test",
        "timers.on_fired(function(event) print(event.name, event.value) end)",
    )
    .expect("loads");
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let lines: Vec<&str> = tick.lines.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(lines, ["cook\tnil"]);
    let [change] = tick.changes.as_slice() else {
        panic!("{:?}", tick.changes);
    };
    assert_eq!(
        (change.key.as_str(), &change.value),
        ("ns:test\u{1f}cook", &None)
    );
    assert_eq!(run(&mut host).lines, []);
}

#[test]
fn a_timer_of_a_handler_that_fails_is_not_started() {
    let mut host = loaded(
        r#"blocks.on_broken(function() timers.start("t", 1) error("no") end)
        timers.on_fired(function() end)"#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures.len(), 1);
    assert_eq!(tick.changes, []);
    assert!(!host.has_due(u64::MAX));
}

#[test]
fn a_script_has_so_many_timers_and_waits_only_so_long() {
    let limits = Limits {
        timers: 2,
        ..Limits::default()
    };
    let mut host = host(limits);
    let source = r#"blocks.on_broken(function()
        print(timers.start("a", 1), timers.start("b", 1), timers.start("c", 1))
        print(timers.start("a", 2), timers.start("b", 1, string.rep("x", 2000)))
    end)"#;
    host.load("ns:test", source).expect("loads");
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let lines: Vec<&str> = tick.lines.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(lines, ["true\ttrue\tfalse", "true\tfalse"]);
    for seconds in ["-1", "0/0", "1e12", "math.huge"] {
        let why = failure_of(&format!("timers.start('t', {seconds})"));
        assert!(why.contains("a timer waits"), "{seconds}: {why}");
    }
}

#[test]
fn an_event_queued_for_a_timer_started_again_is_not_heard() {
    let limits = Limits::default();
    let mut timers = crate::timers::Timers::default();
    assert!(timers.start(&limits, "x".to_owned(), 1, Some(vec![1])));
    assert!(timers.pop_due(1).is_some());
    assert!(timers.start(&limits, "x".to_owned(), 2, Some(vec![2])));
    assert!(timers.pop_due(2).is_some());
    assert!(!timers.fire("x"), "the event of the first start");
    assert!(timers.fire("x"), "the event of the second");
    assert!(!timers.fire("x"));
}

#[test]
fn a_script_adds_its_commands_as_it_loads_and_tells_players() {
    let mut host = loaded_strict(
        r#"
        commands.add("hello")
        commands.add("hello")
        commands.on_typed(function(event)
            players.tell(event.player, event.name .. " " .. event.args)
            players.tell(event.player, "bye", 3)
            commands.add("late")
        end)
        "#,
    );
    assert_eq!(
        host.commands(),
        [("ns:test".to_owned(), "hello".to_owned())]
    );
    assert!(host.listens("ns:test", Hook::CommandsTyped));
    assert!(!host.listens("ns:other", Hook::CommandsTyped));
    host.tell(
        "ns:test",
        Event::CommandsTyped(CommandsTypedEvent {
            player: 7,
            name: "hello".to_owned(),
            args: "there".to_owned(),
            admin: false,
        }),
    );
    let tick = run(&mut host);
    // A command added once loaded stops the script: nothing it asked is done.
    assert_eq!(tick.failures.len(), 1, "{:?}", tick.failures);
    assert!(!host.listens("ns:test", Hook::CommandsTyped));
}

#[test]
fn a_commands_name_and_their_number_are_bounded() {
    for name in ["", "Up", "a b", "ns:x", &"a".repeat(33)] {
        let mut host = host(Limits::default());
        let source = format!(r#"commands.add("{name}")"#);
        assert!(host.load("ns:test", &source).is_err(), "{name:?}");
    }
    let mut host = host(Limits::default());
    let source = "for i = 1, 17 do commands.add('c' .. i) end";
    assert!(host.load("ns:test", source).is_err());
}

#[test]
fn a_script_reads_its_blocks_params_as_the_file_wrote_them() {
    let mut host = loaded(
        r#"
        blocks.on_broken(function(event)
            local params = blocks.params(event.block)
            assert(params.name == "a" and #params.list == 2)
            assert(params.list[1] == 2 and params.list[2] == true)
            assert(blocks.params("ns:other") == nil)
            blocks.set(event.at, "mossholm:air")
        end)
        "#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(tick.commands.len(), 1);
}

fn breaking(player: u32) -> Event {
    Event::BlocksBreaking(BlocksBreakingEvent {
        player,
        at: Pos {
            x: 4,
            y: 0,
            z: -4,
            realm: None,
        },
        block: "ns:block".to_owned(),
    })
}

#[test]
fn a_script_refuses_and_says_why_and_the_next_is_not_asked() {
    let mut host = host(Limits::default());
    let first = r#"
        blocks.on_breaking(function(event)
            if event.player == 7 then blocks.refuse("not here") end
            players.tell(event.player, "seen")
        end)
    "#;
    host.load("ns:first", first).expect("loads");
    let second = "blocks.on_breaking(function(event) players.tell(event.player, 'second') end)";
    host.load("ns:second", second).expect("loads");
    assert!(host.decides(Hook::BlocksBreaking));
    assert!(!host.decides(Hook::BlocksPlacing));

    let (world, refused) = host.decide(Flat, &breaking(7));
    assert!(world.is_some());
    let refused = refused.expect("refused");
    assert_eq!(
        (refused.script.as_str(), refused.why.as_str()),
        ("ns:first", "not here")
    );
    assert!(host.decided());
    let tick = run(&mut host);
    assert_eq!(tick.commands.len(), 1, "the first one's line alone");
    assert!(!host.decided());

    let (_, refused) = host.decide(Flat, &breaking(9));
    assert_eq!(refused, None);
    assert_eq!(run(&mut host).commands.len(), 2);
}

#[test]
fn a_transaction_is_asked_as_a_command_and_its_end_is_told_under_its_tag() {
    let mut host = loaded(
        r#"blocks.on_broken(function(e) transactions.open("buy", e.player) end)
           transactions.on_ended(function(e) print(e.tag, e.done, e.why, e.player) end)"#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    let [asked] = &tick.commands[..] else {
        panic!("{:?}", tick.commands);
    };
    let Command::TransactionsOpen(open) = &asked.command else {
        panic!("{:?}", asked.command);
    };
    assert_eq!((open.tag.as_str(), open.player), ("buy", Some(7)));
    host.tell(
        "ns:test",
        Event::TransactionsEnded(TransactionsEndedEvent {
            tag: "buy".to_owned(),
            done: false,
            why: Some("no room".to_owned()),
            player: Some(7),
        }),
    );
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(printed(&tick), ["buy\tfalse\tno room\t7"]);
}

/// What the server answers a call that opened a transaction with.
fn answering(done: bool) -> impl FnMut(Flat, Vec<Asked>) -> (Flat, Vec<(String, Event)>) {
    move |world, asked| {
        let told = (asked.iter())
            .filter_map(|asked| match &asked.command {
                Command::TransactionsOpen(open) => Some((
                    asked.script.clone(),
                    Event::TransactionsEnded(TransactionsEndedEvent {
                        tag: open.tag.clone(),
                        done,
                        why: None,
                        player: None,
                    }),
                )),
                _ => None,
            })
            .collect();
        (world, told)
    }
}

#[test]
fn what_a_call_writes_follows_its_transaction() {
    let asker = r#"
        blocks.on_broken(function()
            transactions.open("buy")
            storage.set("sold", 1)
            timers.start("later", 60)
            mods.send("other:machine", "sold")
        end)
        transactions.on_ended(function()
            print(storage.get("sold"), timers.left("later") ~= nil)
        end)"#;
    let machine = r#"mods.on_message(function() print("heard") end)"#;
    let cases = [
        (false, vec!["nil\tfalse"]),
        (true, vec!["1\ttrue", "heard"]),
    ];
    for (done, expected) in cases {
        let mut host = two(asker, machine);
        host.push(broken(7));
        let (_, asked) = host.run_each(Flat, answering(done));
        assert_eq!(asked.failures, []);
        // Answered in a later tick.
        assert!(printed(&asked).is_empty(), "{:?}", asked.lines);
        assert_eq!(asked.changes.is_empty(), !done);
        let (_, next) = host.run_each(Flat, answering(done));
        let mut lines = printed(&next);
        lines.sort_unstable();
        assert_eq!(lines, expected);
    }
}

#[test]
fn a_handler_that_opens_another_as_one_ends_runs_once_a_tick() {
    let mut host = loaded(
        r#"blocks.on_broken(function() transactions.open("again") end)
           transactions.on_ended(function() print("ended") transactions.open("again") end)"#,
    );
    host.push(broken(7));
    let (_, first) = host.run_each(Flat, answering(false));
    assert!(printed(&first).is_empty(), "{:?}", first.lines);
    for _ in 0..3 {
        let (_, tick) = host.run_each(Flat, answering(false));
        assert_eq!(printed(&tick), ["ended"]);
    }
}

#[test]
fn a_timer_heard_by_a_transaction_that_fails_does_not_fire_again() {
    let mut host = host(Limits::default());
    host.restore_timer("ns:test\u{1f}once", &10_u64.to_le_bytes());
    host.load(
        "ns:test",
        r#"timers.on_fired(function() print("fired") transactions.open("buy") end)"#,
    )
    .expect("loads");
    let (_, first) = host.run_each(Flat, answering(false));
    assert_eq!(printed(&first), ["fired"]);
    let [change] = first.changes.as_slice() else {
        panic!("{:?}", first.changes);
    };
    assert_eq!(change.value, None);
    assert!(!host.has_due(u64::MAX));
}

#[test]
fn a_transaction_with_no_tag_or_too_long_a_one_is_not_asked() {
    assert_eq!(
        failure_of("transactions.open('')"),
        "a command past its bounds"
    );
    // The guest refuses a long one before the host sees it.
    let why = failure_of("transactions.open(string.rep('x', 257))");
    assert!(why.contains("a name of more than 256 bytes"), "{why}");
}

#[test]
fn a_decision_that_opens_a_transaction_asks_nothing() {
    let mut host = loaded(
        r#"blocks.on_breaking(function(event)
            transactions.open("buy")
            items.take_slot(event.player, 1, 1)
        end)"#,
    );
    let (_, refused) = host.decide(Flat, &breaking(7));
    assert_eq!(refused, None);
    assert!(run(&mut host).commands.is_empty());
}

#[test]
fn a_decision_that_writes_data_asks_nothing_but_its_refusal() {
    let mut host = loaded(
        r#"blocks.on_breaking(function(event)
            items.take_slot(event.player, 1, 1)
            items.give(event.player, "ns:item", 1, { n = 1 })
            players.tell(event.player, "done")
            if event.player == 9 then blocks.refuse("no") end
        end)"#,
    );
    let (world, refused) = host.decide(Flat, &breaking(7));
    assert_eq!(refused, None);
    let tick = run(&mut host);
    assert!(tick.commands.is_empty(), "{:?}", tick.commands);
    assert_eq!(tick.lines.len(), 1, "{:?}", tick.lines);
    let (_, refused) = host.decide(world.expect("given back"), &breaking(9));
    assert_eq!(refused.expect("refused").why, "no");
    assert!(run(&mut host).commands.is_empty());
}

#[test]
fn a_script_that_decides_and_fails_refuses_until_it_is_loaded_again() {
    let source =
        "blocks.on_breaking(function(event) if event.player == 7 then error('no') end end)";
    let mut host = loaded_strict(source);
    let (world, refused) = host.decide(Flat, &breaking(7));
    assert!(world.is_some());
    assert_eq!(refused.expect("refused").why, "");
    assert_eq!(run(&mut host).failures.len(), 1);
    // Stopped, and still asked: nothing is opened by its failing.
    assert!(host.decides(Hook::BlocksBreaking));
    let (_, refused) = host.decide(Flat, &breaking(9));
    assert!(refused.is_some());
}

#[test]
fn decisions_past_a_ticks_steps_refuse() {
    let limits = Limits {
        tick_steps: 1,
        ..Limits::default()
    };
    let mut host = host(limits);
    host.load("ns:test", "blocks.on_breaking(function() end)")
        .expect("loads");
    assert_eq!(host.decide(Flat, &breaking(7)).1, None);
    assert!(host.decide(Flat, &breaking(7)).1.is_some());
    // The next tick has its steps again.
    run(&mut host);
    assert_eq!(host.decide(Flat, &breaking(7)).1, None);
}

#[test]
fn a_refusal_outside_a_decision_is_a_command_like_another() {
    let mut host = loaded("blocks.on_broken(function() blocks.refuse() end)");
    host.push(broken(7));
    let tick = run(&mut host);
    assert!(
        matches!(&tick.commands[0].command, Command::BlocksRefuse(refuse) if refuse.why.is_empty())
    );
}

#[test]
fn a_script_reads_and_changes_what_a_player_has_of_the_gauges_and_statuses() {
    let mut host = loaded(
        r#"blocks.on_broken(function(event)
            local who = event.player
            print(gauges.get(who, "ns:gauge"), gauges.max(who, "ns:gauge"), gauges.get(who, "ns:other"))
            print(statuses.has(who, "ns:status"), statuses.left(who, "ns:status"))
            print(statuses.has(who, "ns:other"), statuses.left(who, "ns:other"))
            gauges.add(who, "ns:gauge", -2.5)
            gauges.set(who, "ns:gauge", 0 / 0)
            statuses.give(who, "ns:status")
            statuses.give(who, "ns:status", 0.5)
            statuses.take(who, "ns:status")
            harms.deal(who, "ns:harm", 3)
        end)"#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let lines: Vec<&str> = tick.lines.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(lines, ["12.5\t20\tnil", "true\t1.5", "false\tnil"]);
    let asked: Vec<&Command> = tick.commands.iter().map(|one| &one.command).collect();
    assert!(matches!(asked[0], Command::GaugesAdd(add) if add.amount == -2.5));
    // What is no number is the server's to refuse.
    assert!(matches!(asked[1], Command::GaugesSet(set) if set.value.is_nan()));
    assert!(matches!(asked[2], Command::StatusesGive(give) if give.seconds.is_none()));
    assert!(matches!(asked[3], Command::StatusesGive(give) if give.seconds == Some(0.5)));
    assert!(matches!(asked[4], Command::StatusesTake(take) if take.status == "ns:status"));
    assert!(matches!(asked[5], Command::HarmsDeal(deal) if deal.amount == 3.0));
}

#[test]
fn an_amount_that_is_none_and_a_name_past_its_bounds_stop_the_script() {
    let why = failure_of(r#"gauges.add(event.player, "ns:gauge", "3")"#);
    assert!(why.contains("an amount is a number"), "{why}");
    let why = failure_of(r#"harms.deal(event.player, string.rep("a", 257), 1)"#);
    assert!(why.contains("a name of more than 256 bytes"), "{why}");
    let why = failure_of(r#"statuses.give(event.player, "ns:status", true)"#);
    assert!(why.contains("an amount is a number"), "{why}");
}

#[test]
fn a_script_hears_what_becomes_of_gauges_statuses_and_harms() {
    let mut host = loaded(
        r#"gauges.on_reached(function(e) print("reached", e.player, e.gauge, e.value) end)
        statuses.on_started(function(e) print("started", e.player, e.status) end)
        statuses.on_ended(function(e) print("ended", e.player, e.status, e.why) end)
        harms.on_dealt(function(e) print("dealt", e.player, e.harm, e.amount, e.source, e.by, e.item) end)
        harms.on_died(function(e) print("died", e.player, e.harm, e.by) end)
        harms.on_respawned(function(e) print("back", e.player) end)"#,
    );
    let player = 7;
    let status = || "ns:status".to_owned();
    for event in [
        Event::GaugesReached(GaugesReachedEvent {
            player,
            gauge: "ns:gauge".to_owned(),
            value: 0.0,
        }),
        Event::StatusesStarted(StatusesStartedEvent {
            player,
            status: status(),
        }),
        Event::StatusesEnded(StatusesEndedEvent {
            player,
            status: status(),
            why: "time".to_owned(),
        }),
        Event::HarmsDealt(HarmsDealtEvent {
            player,
            harm: "ns:harm".to_owned(),
            amount: 1.5,
            source: "fall".to_owned(),
            by: None,
            item: None,
        }),
        Event::HarmsDealt(HarmsDealtEvent {
            player,
            harm: "ns:harm".to_owned(),
            amount: 2.0,
            source: "player".to_owned(),
            by: Some(9),
            item: Some("ns:item".to_owned()),
        }),
        Event::HarmsDied(HarmsDiedEvent {
            player,
            harm: None,
            by: None,
        }),
        Event::HarmsDied(HarmsDiedEvent {
            player,
            harm: Some("ns:harm".to_owned()),
            by: Some(9),
        }),
        Event::HarmsRespawned(HarmsRespawnedEvent { player }),
    ] {
        host.push(event);
    }
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let lines: Vec<&str> = tick.lines.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(
        lines,
        [
            "reached\t7\tns:gauge\t0",
            "started\t7\tns:status",
            "ended\t7\tns:status\ttime",
            "dealt\t7\tns:harm\t1.5\tfall\tnil\tnil",
            "dealt\t7\tns:harm\t2\tplayer\t9\tns:item",
            "died\t7\tnil\tnil",
            "died\t7\tns:harm\t9",
            "back\t7",
        ]
    );
}

#[test]
fn a_script_reads_changes_and_hears_the_hour_and_the_weather() {
    let mut host = loaded(
        r#"time.on_part(function(e)
            print("part", e.part, time.hour(), time.day(), weather.current(), weather.left())
            time.set(6)
            time.set_rate(0)
            weather.set("ns:other")
            weather.set("ns:other", 90)
            weather.free()
        end)
        weather.on_changed(function(e) print("weather", e.weather) end)"#,
    );
    host.push(Event::TimePart(TimePartEvent {
        part: "night".to_owned(),
    }));
    host.push(Event::WeatherChanged(WeatherChangedEvent {
        weather: "ns:other".to_owned(),
    }));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let lines: Vec<&str> = tick.lines.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(
        lines,
        ["part\tnight\t18.5\t3\tns:weather\tnil", "weather\tns:other",]
    );
    let asked: Vec<&Command> = tick.commands.iter().map(|one| &one.command).collect();
    assert!(matches!(asked[0], Command::TimeSet(set) if set.hour == 6.0));
    assert!(matches!(asked[1], Command::TimeSetRate(set) if set.times == 0.0));
    assert!(matches!(asked[2], Command::WeatherSet(set) if set.seconds.is_none()));
    assert!(matches!(asked[3], Command::WeatherSet(set) if set.seconds == Some(90.0)));
    assert!(matches!(asked[4], Command::WeatherFree(_)));
}

#[test]
fn a_script_reads_changes_and_hears_the_mode_of_a_player() {
    let mut host = loaded(
        r#"modes.on_changed(function(e)
            print(e.player, e.was, e.mode)
            print(modes.of(7), modes.of(9), table.concat(modes.all(), " "))
            print(modes.rule(7, "harmed"), modes.rule(7, "nothing"), modes.rule(9, "harmed"))
            modes.set(e.player, "ns:other")
        end)"#,
    );
    for was in [None, Some("ns:other")] {
        host.push(Event::ModesChanged(ModesChangedEvent {
            player: 7,
            was: was.map(str::to_owned),
            mode: "ns:mode".to_owned(),
        }));
    }
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let lines: Vec<&str> = tick.lines.iter().map(|(_, line)| line.as_str()).collect();
    let read = ["ns:mode\tnil\tns:mode ns:other", "false\tnil\tnil"];
    assert_eq!(
        lines,
        [
            "7\tnil\tns:mode",
            read[0],
            read[1],
            "7\tns:other\tns:mode",
            read[0],
            read[1],
        ]
    );
    assert!(matches!(
        tick.commands.iter().map(|one| &one.command).collect::<Vec<_>>()[..],
        [Command::ModesSet(first), Command::ModesSet(_)]
            if first.player == 7 && first.mode == "ns:other"
    ));
}

#[test]
fn a_script_loads_reads_and_changes_a_container() {
    let mut host = loaded(
        r#"containers.on_loaded(function(e)
            local at, away = e.at, { x = 9, y = 9, z = 9 }
            print(containers.count(at, "ns:item"), containers.space(at, "ns:item"))
            print(table.concat(containers.items(at), " "))
            print(containers.count(away, "ns:item"), containers.space(away, "ns:item"), #containers.items(away))
            containers.load(at)
            containers.give(at, "ns:item", 2)
            containers.take(at, "ns:item", 3)
            containers.deposit(7, at, "ns:item", 4)
            containers.withdraw(7, at, "ns:item", 5)
        end)"#,
    );
    let at = Pos {
        x: 1,
        y: 2,
        z: 3,
        realm: None,
    };
    let event = Event::ContainersLoaded(ContainersLoadedEvent { at });
    host.tell("ns:test", event);
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let lines: Vec<&str> = tick.lines.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(lines, ["4\t60", "ns:item ns:other", "nil\tnil\t0"]);
    let asked: Vec<&Command> = tick.commands.iter().map(|one| &one.command).collect();
    assert!(matches!(asked[0], Command::ContainersLoad(load) if load.at.z == 3));
    assert!(matches!(asked[1], Command::ContainersGive(give) if give.count == 2));
    assert!(matches!(asked[2], Command::ContainersTake(take) if take.count == 3));
    assert!(matches!(asked[3], Command::ContainersDeposit(moved) if moved.player == 7));
    assert!(matches!(asked[4], Command::ContainersWithdraw(moved) if moved.count == 5));
}

#[test]
fn a_count_of_a_container_past_its_bounds_stops_the_script() {
    let why = failure_of(r#"containers.give({ x = 0, y = 0, z = 0 }, "ns:item", 0)"#);
    assert!(why.contains("a count"), "{why}");
    let why = failure_of(r#"containers.load({ x = 0.5, y = 0, z = 0 })"#);
    assert!(!why.is_empty(), "{why}");
}

#[test]
fn a_script_reads_and_changes_the_fluid_a_block_keeps() {
    let mut host = loaded(
        r#"blocks.on_broken(function(e)
            local at, away = { x = 1, y = 2, z = 3 }, { x = 9, y = 9, z = 9 }
            print(fluids.held(at), fluids.amount(at), fluids.capacity(at), fluids.space(at, "ns:fluid"))
            print(fluids.held(away), fluids.amount(away), fluids.capacity(away), fluids.space(at, "ns:none"))
            fluids.put(at, "ns:fluid", 4294967295)
            fluids.take(at, "ns:other", 1)
            fluids.move(at, away, 250)
        end)"#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(
        printed(&tick),
        ["ns:fluid\t1500\t4000\t2500", "nil\tnil\tnil\tnil"]
    );
    let asked: Vec<&Command> = tick.commands.iter().map(|one| &one.command).collect();
    assert!(
        matches!(asked[0], Command::FluidsPut(put) if put.fluid == "ns:fluid" && put.amount == u32::MAX)
    );
    assert!(
        matches!(asked[1], Command::FluidsTake(take) if take.fluid == "ns:other" && take.at.z == 3)
    );
    assert!(matches!(asked[2], Command::FluidsMove(of) if (of.at.y, of.to.y) == (2, 9)));
}

#[test]
fn a_script_reads_recipes_and_asks_them_made() {
    let mut host = loaded(
        r#"blocks.on_broken(function(e)
            local recipe = recipes.get("ns:made")
            local taken, given = recipe.takes[1], recipe.gives[1]
            print(recipe.name, recipe.at[1], recipe.group)
            print(#taken.items, taken.count, taken.wears, taken.leaves, taken.keeps_data)
            print(taken.improves, taken.level)
            print(given.item, given.count, given.chance)
            print(recipes.get("ns:none"), recipes.giving("ns:thing")[1], #recipes.taking("ns:thing"),
                #recipes.at("ns:place", "ns:made"))
            items.craft(e.player, "ns:made", 1024)
            containers.craft({ x = 1, y = 2, z = 3 }, "ns:made", 1)
        end)"#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(
        printed(&tick),
        [
            "ns:made\tns:place\tnil",
            "2\t2\t0\tns:left\tfalse",
            "ns:keen\t3",
            "ns:thing\t4\t1000",
            "nil\tns:made\t0\t0",
        ]
    );
    let asked: Vec<&Command> = tick.commands.iter().map(|one| &one.command).collect();
    assert!(matches!(asked[0], Command::ItemsCraft(of) if of.player == 7 && of.times == 1024));
    assert!(matches!(asked[1], Command::ContainersCraft(of) if of.recipe == "ns:made"));
}

#[test]
fn a_script_reads_loot_tables_and_draws_from_one() {
    let mut host = loaded(
        r#"blocks.on_broken(function(e)
            local all = loot.all()
            assert(#all == 2 and all[1] == "ns:chest" and #loot.all("ns:chest") == 1)
            assert(#loot.in_group("ns:found") == 2 and #loot.in_group("ns:found", "ns:nest") == 0)
            assert(#loot.in_group("ns:none") == 0)
            local first, second = unpack(loot.entries("ns:chest"))
            print(first.name, first.item, first.table, first.itself, #first.choices)
            print(first.least, first.most, first.chance, first.conditional, first.improved, first.last)
            print(second.name, second.item, #second.choices, second.last)
            local one, other = second.choices[1], second.choices[2]
            print(one.item, one.table, one.itself, one.least, one.most, one.weight, one.conditional)
            print(other.item, other.table, other.conditional)
            assert(#loot.entries("ns:chest", 1) == 1 and #loot.entries("ns:chest", 64) == 0)
            assert(loot.entries("ns:none") == nil and loot.draw("ns:none") == nil)
            assert(#loot.draw("ns:chest") == 0)
            local drawn = loot.draw("ns:chest", { x = 9, y = 0, z = 0 }, "ns:other")
            print(#drawn, drawn[1].item, drawn[1].count, drawn[2].item, drawn[2].count)
            assert(#loot.draw("ns:chest", nil, "ns:other") == 1)
        end)"#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(
        printed(&tick),
        [
            "first\tns:item\tnil\tfalse\t0",
            "1\t4\t250\tfalse\ttrue\tfalse",
            "nil\tnil\t2\ttrue",
            "ns:other\tnil\tfalse\t2\t3\t5\tfalse",
            "nil\tns:nest\ttrue",
            "2\tns:item\t9\tns:other\t1",
        ]
    );
    for source in [
        "loot.in_group()",
        "loot.entries()",
        "loot.entries('ns:chest', -1)",
        "loot.entries('ns:chest', 0.5)",
        "loot.draw()",
        "loot.draw('ns:chest', 3)",
        "loot.draw('ns:chest', nil, {})",
    ] {
        failure_of(source);
    }
    // Each counts as several questions, of those that one event may ask.
    for source in ["loot.draw('ns:chest')", "loot.entries('ns:chest')"] {
        let why = failure_of(&format!("for _ = 1, 40 do {source} end"));
        assert!(why.contains("more questions"), "{why}");
    }
}

/// What a draw looks at is spent of the steps of its tick, and of those of its event.
#[test]
fn a_draw_costs_what_it_looks_at() {
    let steps = |source: &str| {
        let mut host = loaded(&format!("blocks.on_broken(function() {source} end)"));
        host.push(broken(7));
        let tick = run(&mut host);
        (tick.steps, tick.failures.len())
    };
    let (small, failed) = steps("loot.draw('ns:chest')");
    let (large, failed_too) = steps("loot.draw('ns:endless')");
    assert_eq!((failed, failed_too), (0, 0));
    assert!(large > small + 1_900_000, "{small}, then {large}");
    let (_, failed) = steps("loot.draw('ns:endless') loot.draw('ns:endless')");
    assert_eq!(failed, 1);
}

#[test]
fn a_script_reads_what_lies_on_the_ground_and_asks_to_move_it() {
    let mut host = loaded(
        r#"blocks.on_broken(function(e)
            local at, to = { x = 1, y = 2, z = 3 }, { x = 4, y = 5, z = 6 }
            local found = ground.stacks(at, to)[1]
            print(found.id, found.at.y, found.item, found.count, found.wear, found.gathered)
            print(#ground.stacks(at, to, found.id), ground.stack(found.id), ground.data(found.id))
            ground.drop(at, "ns:item", 2)
            ground.take(found.id, 1)
            ground.store(found.id, to, 1)
            ground.give(found.id, e.player, 1)
            ground.eject_container(at, 2, 1, to)
            ground.eject_player(e.player, 3, 1, to)
            ground.set_gathered(found.id, false)
        end)"#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(printed(&tick), ["7\t2\tns:item\t3\t0\ttrue", "0\tnil\tnil"]);
    let asked: Vec<&Command> = tick.commands.iter().map(|one| &one.command).collect();
    assert!(matches!(asked[0], Command::GroundDrop(of) if of.count == 2 && of.data.is_none()));
    assert!(matches!(asked[1], Command::GroundTake(of) if (of.id, of.count) == (7, 1)));
    assert!(matches!(asked[2], Command::GroundStore(of) if of.at.x == 4));
    assert!(matches!(asked[3], Command::GroundGive(of) if of.player == 7));
    assert!(matches!(asked[4], Command::GroundEjectContainer(of) if (of.slot, of.to.z) == (2, 6)));
    assert!(matches!(asked[5], Command::GroundEjectPlayer(of) if (of.slot, of.to.y) == (3, 5)));
    assert!(matches!(asked[6], Command::GroundSetGathered(of) if of.id == 7 && !of.gathered));
}

#[test]
fn what_is_past_the_bounds_of_a_craft_or_of_the_ground_stops_the_script() {
    let cell = "{ x = 0, y = 0, z = 0 }";
    for times in ["0", "1025", "0.5", "0/0", "'1'"] {
        let why = failure_of(&format!("items.craft(event.player, 'ns:made', {times})"));
        assert!(why.contains("a number of times"), "{times}: {why}");
    }
    for count in ["0", "65536", "-1", "1.5"] {
        for asked in [
            format!("ground.drop({cell}, 'ns:item', {count})"),
            format!("ground.take(1, {count})"),
        ] {
            let why = failure_of(&asked);
            assert!(why.contains("a count"), "{asked}: {why}");
        }
    }
    for id in ["-1", "4294967296", "0.5"] {
        let why = failure_of(&format!("ground.take({id}, 1)"));
        assert!(why.contains("a stack's id"), "{id}: {why}");
    }
    let why = failure_of("containers.craft({ x = 0, y = 0, z = 0 }, string.rep('x', 257), 1)");
    assert!(!why.is_empty(), "{why}");
}

#[test]
fn a_script_reads_creatures_asks_about_them_and_hears_of_them() {
    let mut host = loaded(
        r#"creatures.add_use("ns:beast", "ns:item")
        creatures.add_use(nil, nil)
        creatures.on_used(function(e) print(e.player, e.id, e.kind, e.at.x, e.item, e.taken) end)
        creatures.on_made(function(e) print(e.id, e.tag) end)
        creatures.on_died(function(e)
            print(e.id, e.kind, e.by, e.item)
            local at = { x = 0, y = 0, z = 0 }
            local found = creatures.around(at, 8)[1]
            print(found.id, found.kind, found.at.z, #creatures.around(at, 8, "ns:other"))
            print(#creatures.around(at, 8, nil, found.id), creatures.get(6))
            print(creatures.gauge(5, "ns:life"), creatures.gauge(5, "ns:none"))
            creatures.spawn("ns:beast", at, "mine")
            creatures.remove(5)
            creatures.harm(5, "ns:harm", 2)
            creatures.harm(5, "ns:harm", 2, 7)
            creatures.add(5, "ns:life", -1)
        end)"#,
    );
    let uses = vec![
        (Some("ns:beast".to_owned()), Some("ns:item".to_owned())),
        (None, None),
    ];
    assert_eq!(host.creature_uses(), uses);
    let at = Pos {
        x: 1,
        y: 2,
        z: 3,
        realm: None,
    };
    let kind = || "ns:beast".to_owned();
    host.push(Event::CreaturesUsed(CreaturesUsedEvent {
        player: 7,
        id: 5,
        kind: kind(),
        at,
        item: None,
        taken: false,
    }));
    host.push(Event::CreaturesMade(CreaturesMadeEvent {
        id: 5,
        kind: kind(),
        at,
        tag: Some("mine".to_owned()),
    }));
    host.push(Event::CreaturesDied(CreaturesDiedEvent {
        id: 5,
        kind: kind(),
        at,
        by: Some(7),
        item: None,
        by_creature: None,
    }));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(
        printed(&tick),
        [
            "7\t5\tns:beast\t1\tnil\tfalse",
            "5\tmine",
            "5\tns:beast\t7\tnil",
            "5\tns:beast\t3\t0",
            "0\tnil",
            "4\tnil",
        ]
    );
    let asked: Vec<&Command> = tick.commands.iter().map(|one| &one.command).collect();
    assert!(matches!(asked[0], Command::CreaturesSpawn(of) if of.tag.as_deref() == Some("mine")));
    assert!(matches!(asked[1], Command::CreaturesRemove(of) if of.id == 5));
    assert!(matches!(asked[2], Command::CreaturesHarm(of) if of.by.is_none()));
    assert!(matches!(asked[3], Command::CreaturesHarm(of) if of.by == Some(7)));
    assert!(matches!(asked[4], Command::CreaturesAdd(of) if of.amount == -1.0));
}

#[test]
fn a_script_asks_a_creature_for_a_deed_and_hears_what_becomes_of_it() {
    let mut host = loaded(
        r#"creatures.on_deed(function(e)
            print(e.id, e.deed, e.phase, e.player)
            creatures.request_deed(e.id, "sit")
            creatures.request_deed(e.id, "follow", 7)
        end)
        creatures.on_harmed(function(e)
            print(e.id, e.harm, e.by, creatures.trust(e.id, 7))
            creatures.set_trust(e.id, 7, 40)
        end)"#,
    );
    let at = Pos {
        x: 1,
        y: 2,
        z: 3,
        realm: None,
    };
    host.push(Event::CreaturesDeed(CreaturesDeedEvent {
        id: 5,
        kind: "ns:beast".to_owned(),
        at,
        deed: "sit".to_owned(),
        phase: "done".to_owned(),
        player: None,
        other: None,
    }));
    host.push(Event::CreaturesHarmed(CreaturesHarmedEvent {
        id: 5,
        kind: "ns:beast".to_owned(),
        at,
        harm: "ns:blow".to_owned(),
        by: Some(7),
        by_creature: None,
    }));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(printed(&tick), ["5\tsit\tdone\tnil", "5\tns:blow\t7\tnil"]);
    let asked: Vec<&Command> = tick.commands.iter().map(|one| &one.command).collect();
    assert!(matches!(asked[0], Command::CreaturesRequestDeed(of) if of.player.is_none()));
    assert!(matches!(asked[1], Command::CreaturesRequestDeed(of) if of.player == Some(7)));
    assert!(
        matches!(asked[2], Command::CreaturesSetTrust(of) if of.player == 7 && of.value == 40.0)
    );
}

#[test]
fn what_a_handler_keeps_on_a_creature_it_reads_back() {
    let mut host = loaded(
        r#"creatures.on_used(function(e)
            print(creatures.data(e.id))
            creatures.set_data(e.id, { name = "one" })
            print(creatures.data(e.id).name, creatures.data(e.id + 1))
            creatures.set_data(e.id, nil)
            print(creatures.data(e.id))
        end)"#,
    );
    host.push(Event::CreaturesUsed(CreaturesUsedEvent {
        player: 7,
        id: 5,
        kind: "ns:beast".to_owned(),
        at: Pos {
            x: 1,
            y: 2,
            z: 3,
            realm: None,
        },
        item: None,
        taken: false,
    }));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(printed(&tick), ["nil", "one\tnil", "nil"]);
    let asked: Vec<&Command> = tick.commands.iter().map(|one| &one.command).collect();
    assert!(matches!(asked[0], Command::CreaturesSetData(of) if of.id == 5 && of.value.is_some()));
    assert!(matches!(asked[1], Command::CreaturesSetData(of) if of.value.is_none()));
}

/// What a dead creature kept is kept while its death waits to be heard.
#[test]
fn the_deaths_no_script_has_heard_yet_are_named() {
    let mut host = loaded("creatures.on_died(function() end)");
    for id in [5, 9] {
        host.push(Event::CreaturesDied(CreaturesDiedEvent {
            id,
            kind: "ns:beast".to_owned(),
            at: Pos {
                x: 0,
                y: 0,
                z: 0,
                realm: None,
            },
            by: None,
            item: None,
            by_creature: None,
        }));
    }
    assert_eq!(
        host.unheard_deaths().into_iter().collect::<Vec<_>>(),
        [5, 9]
    );
    run(&mut host);
    assert!(host.unheard_deaths().is_empty());
}

/// What a script hands in for the statuses of creatures and the cells of structures is held to the bounds.
#[test]
fn a_creature_status_or_a_structure_out_of_bounds_stops_the_script() {
    for source in [
        "creatures.has_status(5, string.rep('x', 300))",
        "creatures.status_left(-1, 'ns:status')",
        "creatures.give_status(5, string.rep('x', 300))",
        "creatures.give_status(-1, 'ns:status')",
        "creatures.take_status(5, string.rep('x', 300))",
        "for _ = 1, 65 do creatures.give_status(5, 'ns:status') end",
        "blocks.structure({ x = 0.5, y = 0, z = 0 })",
        "blocks.structure(event.at, nil, { x = 1e10, y = 0, z = 0 })",
    ] {
        failure_of(source);
    }
    // Each reading is several questions: an event asks a few dozen of them at most.
    let why = failure_of("for _ = 1, 40 do blocks.structure(event.at) end");
    assert!(why.contains("questions"), "{why}");
}

/// One that answers each arrival with another has no more commands than any handler.
#[test]
fn a_script_that_spawns_at_each_arrival_is_stopped() {
    let mut host = loaded_strict(
        "creatures.on_came(function(e) for _ = 1, 65 do creatures.spawn(e.kind, e.at) end end)",
    );
    host.push(Event::CreaturesCame(CreaturesCameEvent {
        id: 5,
        kind: "ns:beast".to_owned(),
        at: Pos {
            x: 0,
            y: 0,
            z: 0,
            realm: None,
        },
        how: "spawned".to_owned(),
        was: None,
    }));
    let tick = run(&mut host);
    assert_eq!(tick.failures.len(), 1, "{:?}", tick.failures);
    assert!(tick.commands.is_empty());
    assert!(!host.hears(Hook::CreaturesCame));
}

/// A deed is asked about one thing, and a script hears of the other creature.
#[test]
fn a_script_asks_about_a_creature_or_a_place_and_hears_who_did_it() {
    let mut host = loaded(
        r#"creatures.on_harmed(function(e)
            print(e.by_creature, creatures.kind_is("ns:beast", "ns:group"), creatures.kind_is("ns:beast", "ns:other"))
            print(creatures.deed(e.id), creatures.deed(e.id + 1))
            creatures.request_deed(e.id, "sit", { creature = e.by_creature })
            creatures.request_deed(e.id, "sit", { at = e.at })
            creatures.request_deed(e.id, "sit", { player = 7 })
        end)"#,
    );
    host.push(Event::CreaturesHarmed(CreaturesHarmedEvent {
        id: 5,
        kind: "ns:beast".to_owned(),
        at: Pos {
            x: 1,
            y: 2,
            z: 3,
            realm: None,
        },
        harm: "ns:blow".to_owned(),
        by: None,
        by_creature: Some(9),
    }));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(printed(&tick), ["9\ttrue\tfalse", "sit\tnil"]);
    let asked: Vec<_> = (tick.commands.iter())
        .filter_map(|one| match &one.command {
            Command::CreaturesRequestDeed(of) => {
                Some((of.player, of.creature, of.at.map(|at| (at.x, at.y, at.z))))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        asked,
        [
            (None, Some(9), None),
            (None, None, Some((1, 2, 3))),
            (Some(7), None, None),
        ]
    );
}

#[test]
fn a_deed_about_two_things_or_none_stops_the_script() {
    for source in [
        "creatures.request_deed(5, 'sit', {})",
        "creatures.request_deed(5, 'sit', { x = 1, y = 2, z = 3 })",
        "creatures.request_deed(5, 'sit', { player = 7, creature = 9 })",
        "creatures.request_deed(5, 'sit', { creature = -1 })",
        "creatures.request_deed(5, 'sit', { at = 3 })",
        "creatures.request_deed(5, 'sit', 'there')",
        "creatures.kind_is(string.rep('x', 70000), 'ns:group')",
        "for _ = 1, 10000 do creatures.deed(5) end",
    ] {
        failure_of(source);
    }
}

/// A handler that decides an action reads no creature: what it would keep on one is dropped.
#[test]
fn a_decision_keeps_nothing_on_a_creature() {
    let mut host = loaded(r#"blocks.on_breaking(function() creatures.set_data(5, { n = 1 }) end)"#);
    let (_, refused) = host.decide(Flat, &breaking(7));
    assert_eq!(refused, None);
    let tick = run(&mut host);
    assert!(tick.commands.is_empty(), "{:?}", tick.commands);
}

#[test]
fn a_block_hears_of_a_stack_that_came_to_rest_on_it() {
    let mut host = loaded(
        r#"blocks.on_item_rested(function(e)
            print(e.at.x, e.block, e.id, e.item, e.count)
        end)"#,
    );
    host.tell(
        "ns:test",
        Event::BlocksItemRested(crate::BlocksItemRestedEvent {
            at: Pos {
                x: 4,
                y: 0,
                z: 0,
                realm: None,
            },
            block: "ns:block".to_owned(),
            id: u32::MAX,
            item: "ns:item".to_owned(),
            count: 3,
        }),
    );
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(printed(&tick), ["4\tns:block\t4294967295\tns:item\t3"]);
}

#[test]
fn an_amount_of_a_fluid_past_its_bounds_stops_the_script() {
    let cell = "{ x = 0, y = 0, z = 0 }";
    for amount in ["0", "-1", "0.5", "4294967296", "0/0", "'1'"] {
        for asked in [
            format!("fluids.put({cell}, 'ns:fluid', {amount})"),
            format!("fluids.take({cell}, 'ns:fluid', {amount})"),
            format!("fluids.move({cell}, {cell}, {amount})"),
        ] {
            let why = failure_of(&asked);
            assert!(why.contains("an amount"), "{asked}: {why}");
        }
    }
    let why = failure_of(&format!("fluids.put({cell}, string.rep('x', 257), 1)"));
    assert!(!why.is_empty());
}

#[test]
fn a_script_hears_what_a_player_puts_in_a_container_and_takes_out() {
    let mut host = loaded(
        r#"local function say(what)
            return function(e) print(what, e.player, e.at.x, e.item, e.count) end
        end
        containers.on_put(say("put"))
        containers.on_taken(say("taken"))"#,
    );
    let at = Pos {
        x: 1,
        y: 2,
        z: 3,
        realm: None,
    };
    let item = "ns:item".to_owned();
    host.push(Event::ContainersPut(ContainersPutEvent {
        player: 7,
        at,
        item: item.clone(),
        count: 4,
    }));
    host.push(Event::ContainersTaken(ContainersTakenEvent {
        player: 7,
        at,
        item,
        count: 2,
    }));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let lines: Vec<&str> = tick.lines.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(lines, ["put\t7\t1\tns:item\t4", "taken\t7\t1\tns:item\t2"]);
}

fn putting(count: u32) -> Event {
    Event::ContainersPutting(ContainersPuttingEvent {
        player: 7,
        at: Pos {
            x: 1,
            y: 2,
            z: 3,
            realm: None,
        },
        item: "ns:item".to_owned(),
        count,
        slot: 1,
    })
}

#[test]
fn a_script_refuses_what_a_player_is_about_to_put_in_a_container() {
    let mut host = loaded(
        r#"containers.on_putting(function(e)
            if e.count > e.slot then containers.refuse("not there") end
        end)"#,
    );
    assert!(host.decides(Hook::ContainersPutting));
    assert!(!host.decides(Hook::ContainersTaking));
    let (world, refused) = host.decide(Flat, &putting(1));
    assert!(refused.is_none());
    let (_, refused) = host.decide(world.expect("given back"), &putting(2));
    assert_eq!(refused.expect("refused").why, "not there");
}

fn wearing(from_slot: Option<u32>) -> Event {
    Event::ItemsWearing(ItemsWearingEvent {
        player: 7,
        item: "ns:ring".to_owned(),
        place: "ns:finger".to_owned(),
        slot: 8194,
        from_slot,
    })
}

#[test]
fn a_script_refuses_what_a_player_is_about_to_put_on() {
    let mut host = loaded(
        r#"items.on_wearing(function(e)
            assert(e.player == 7 and e.item == "ns:ring")
            assert(e.place == "ns:finger" and e.slot == 8194)
            if e.from_slot == nil then items.refuse("not out of a box") end
            if e.from_slot == 2 then items.refuse() end
        end)"#,
    );
    assert!(host.decides(Hook::ItemsWearing));
    assert!(!host.decides(Hook::ItemsTakingOff));
    let (world, refused) = host.decide(Flat, &wearing(Some(1)));
    assert!(refused.is_none());
    let (world, refused) = host.decide(world.expect("given back"), &wearing(None));
    assert_eq!(refused.expect("refused").why, "not out of a box");
    let (_, refused) = host.decide(world.expect("given back"), &wearing(Some(2)));
    assert_eq!(refused.expect("refused").why, "");
}

fn using(item: Option<&str>) -> Event {
    Event::CreaturesUsing(CreaturesUsingEvent {
        player: 7,
        id: 5,
        kind: "ns:beast".to_owned(),
        at: Pos {
            x: 1,
            y: 2,
            z: 3,
            realm: None,
        },
        item: item.map(str::to_owned),
    })
}

fn harming() -> Event {
    Event::CreaturesHarming(CreaturesHarmingEvent {
        player: 7,
        id: 5,
        kind: "ns:beast".to_owned(),
        at: Pos {
            x: 1,
            y: 2,
            z: 3,
            realm: None,
        },
        item: None,
        harm: "ns:blow".to_owned(),
    })
}

#[test]
fn a_script_refuses_what_a_player_is_about_to_do_to_a_creature() {
    let mut host = loaded(
        r#"creatures.on_using(function(e)
            assert(e.player == 7 and e.id == 5 and e.kind == "ns:beast" and e.at.z == 3)
            assert(creatures.get(e.id).kind == "ns:beast")
            if e.item == nil then creatures.refuse("not by hand") end
        end)
        creatures.on_harming(function(e)
            assert(e.harm == "ns:blow" and e.item == nil)
            creatures.refuse()
        end)"#,
    );
    assert!(host.decides(Hook::CreaturesUsing));
    assert!(host.decides(Hook::CreaturesHarming));
    let (world, refused) = host.decide(Flat, &using(Some("ns:item")));
    assert!(refused.is_none());
    let (world, refused) = host.decide(world.expect("given back"), &using(None));
    assert_eq!(refused.expect("refused").why, "not by hand");
    let (_, refused) = host.decide(world.expect("given back"), &harming());
    assert_eq!(refused.expect("refused").why, "");
}

/// One blow asks about each creature it meets: however much that costs, the players' edits are still judged.
#[test]
fn what_deciding_about_creatures_costs_is_not_taken_from_the_edits() {
    let mut host = host(Limits {
        tick_steps: 1,
        ..Limits::default()
    });
    let source = "creatures.on_harming(function() end)
        blocks.on_breaking(function() end)";
    host.load("ns:test", source).expect("loads");
    let (world, refused) = host.decide(Flat, &harming());
    assert!(refused.is_none());
    let (world, refused) = host.decide(world.expect("given back"), &harming());
    assert!(refused.is_some(), "its own steps are spent");
    let (_, refused) = host.decide(world.expect("given back"), &breaking(7));
    assert!(refused.is_none(), "not those of the edits");
}

/// What is read before the use may have changed when it is written: a decision that writes on a creature
/// makes nothing but its refusal. One whose reason is past the bound stops the script, which refuses from then on.
#[test]
fn a_decision_about_a_creature_writes_nothing_on_it_and_its_reason_is_bounded() {
    let mut host = loaded_strict(
        r#"creatures.on_using(function(e)
            creatures.set_data(e.id, 1)
            creatures.remove(e.id)
        end)
        creatures.on_harming(function() creatures.refuse(("x"):rep(300)) end)"#,
    );
    let (world, refused) = host.decide(Flat, &using(None));
    assert!(refused.is_none());
    let tick = run(&mut host);
    assert!(tick.commands.is_empty());
    let (world, refused) = host.decide(world.expect("given back"), &harming());
    assert_eq!(refused.expect("refused").why, "");
    let (_, refused) = host.decide(world.expect("given back"), &using(None));
    assert!(refused.is_some());
}

#[test]
fn a_script_that_fails_deciding_what_is_taken_off_refuses_from_then_on() {
    let mut host =
        loaded_strict(r#"items.on_taking_off(function() items.refuse(("x"):rep(300)) end)"#);
    let off = Event::ItemsTakingOff(ItemsTakingOffEvent {
        player: 7,
        item: "ns:ring".to_owned(),
        place: "ns:finger".to_owned(),
        slot: 8194,
    });
    let (world, refused) = host.decide(Flat, &off);
    assert_eq!(refused.expect("refused").why, "");
    let (_, refused) = host.decide(world.expect("given back"), &off);
    assert!(refused.is_some());
}

#[test]
fn a_script_hears_what_is_worn_and_reads_it() {
    let mut host = loaded(
        r#"local function say(what)
            return function(e)
                local worn = items.worn(e.player)
                assert(#worn == 1 and #items.worn(99) == 0)
                assert(not pcall(function() worn[1].slot = 1 end))
                print(what, e.item, e.place, e.slot, worn[1].place, worn[1].slot, worn[1].item, worn[1].wear)
            end
        end
        items.on_worn(say("on"))
        items.on_taken_off(say("off"))"#,
    );
    let (item, place) = ("ns:ring".to_owned(), "ns:finger".to_owned());
    host.push(Event::ItemsTakenOff(ItemsTakenOffEvent {
        player: 7,
        item: item.clone(),
        place: place.clone(),
        slot: 8193,
    }));
    host.push(Event::ItemsWorn(ItemsWornEvent {
        player: 7,
        item,
        place,
        slot: 8194,
    }));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let lines: Vec<&str> = tick.lines.iter().map(|(_, line)| line.as_str()).collect();
    let read = "ns:finger\t8194\tns:ring\t2";
    assert_eq!(
        lines,
        [
            format!("off\tns:ring\tns:finger\t8193\t{read}"),
            format!("on\tns:ring\tns:finger\t8194\t{read}"),
        ]
    );
}

#[test]
fn a_script_that_fails_deciding_a_container_refuses_from_then_on() {
    let mut host =
        loaded_strict(r#"containers.on_putting(function() containers.refuse(("x"):rep(300)) end)"#);
    let (world, refused) = host.decide(Flat, &putting(1));
    assert_eq!(refused.expect("refused").why, "");
    let (_, refused) = host.decide(world.expect("given back"), &putting(1));
    assert!(refused.is_some());
}

#[test]
fn a_script_reads_where_a_player_looks_and_what_its_slots_hold() {
    let mut host = loaded(
        r#"containers.on_loaded(function(e)
            print(players.yaw(7), players.pitch(7), players.slot(7), players.yaw(8))
            local held = items.slot(7, players.slot(7))
            print(held.item, held.count, held.wear, items.slot(7, 1), items.slot(7, 0))
            print(table.concat(items.all(7), " "), #items.all(8))
            print(containers.slot(e.at, 3).count, containers.slot(e.at, 1))
        end)"#,
    );
    let at = Pos {
        x: 1,
        y: 2,
        z: 3,
        realm: None,
    };
    host.tell(
        "ns:test",
        Event::ContainersLoaded(ContainersLoadedEvent { at }),
    );
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let lines: Vec<&str> = tick.lines.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(
        lines,
        [
            "90\t-45\t3\tnil",
            "ns:item\t4\t2\tnil\tnil",
            "ns:item\t0",
            "4\tnil",
        ]
    );
}

#[test]
fn a_script_hears_a_signal_reach_a_block_of_its_own() {
    let mut host = loaded(
        r#"blocks.on_signalled(function(e)
            print(e.at.x, e.block, e.was, e.strength, e.came)
        end)"#,
    );
    let at = Pos {
        x: 1,
        y: 2,
        z: 3,
        realm: None,
    };
    host.tell(
        "ns:test",
        Event::BlocksSignalled(BlocksSignalledEvent {
            at,
            origin: at,
            part: 0,
            block: "ns:block[lit=true]".to_owned(),
            was: "ns:block[lit=false]".to_owned(),
            revision: 4,
            strength: 15,
            came: true,
        }),
    );
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let lines: Vec<&str> = tick.lines.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(
        lines,
        ["1\tns:block[lit=true]\tns:block[lit=false]\t15\ttrue"]
    );
}

#[test]
fn a_script_hears_the_structure_of_its_block_come() {
    let mut host = loaded(
        r#"blocks.on_matched(function(e)
            print(e.at.x, e.block, e.was, e.stands, e.turns, e.mirrored)
        end)"#,
    );
    let at = Pos {
        x: 1,
        y: 2,
        z: 3,
        realm: None,
    };
    host.tell(
        "ns:test",
        Event::BlocksMatched(BlocksMatchedEvent {
            at,
            origin: at,
            part: 0,
            block: "ns:block[formed=true]".to_owned(),
            was: "ns:block[formed=false]".to_owned(),
            revision: 4,
            stands: true,
            turns: 3,
            mirrored: true,
        }),
    );
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let lines: Vec<&str> = tick.lines.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(
        lines,
        ["1\tns:block[formed=true]\tns:block[formed=false]\ttrue\t3\ttrue"]
    );
}

#[test]
fn an_event_says_which_block_it_is_what_it_was_and_when() {
    let mut host = loaded(
        r#"blocks.on_broken(function(e)
            assert(e.origin.x == 4 and e.origin.y == -1 and e.part == 1)
            assert(e.was == "ns:block")
            -- Past what a signed number of 32 bits holds.
            assert(e.revision == 3000000000)
            assert(not pcall(function() e.origin.x = 1 end))
        end)"#,
    );
    host.push(broken(7));
    assert_eq!(run(&mut host).failures, []);
}

#[test]
fn a_script_asks_for_the_origin_the_number_and_the_properties_of_a_block() {
    let mut host = loaded(
        r#"blocks.on_broken(function(e)
            local origin = blocks.origin(e.at)
            assert(origin.x == 4 and origin.z == 0)
            assert(blocks.revision(e.at) == 4294967295)
            local high = { x = 0, y = 9, z = 0 }
            assert(blocks.origin(high) == nil and blocks.revision(high) == nil)
            local has = blocks.properties("ns:block[facing=north,lit=true,power=3]")
            assert(has.lit == true and has.power == 3 and has.facing == "north")
            assert(next(blocks.properties("ns:plain")) == nil)
            assert(blocks.properties("ns:nothing") == nil)
        end)"#,
    );
    host.push(broken(7));
    assert_eq!(run(&mut host).failures, []);
    for source in [
        "blocks.origin(5)",
        "blocks.revision({ x = 0.5, y = 0, z = 0 })",
        "blocks.properties(nil)",
        "blocks.properties(string.rep('x', 300))",
        "while true do blocks.origin(event.at) end",
        "while true do blocks.properties('ns:plain') end",
    ] {
        failure_of(source);
    }
    // Asked of the world, which is there in a handler alone.
    refused_at_load("blocks.revision({ x = 0, y = 0, z = 0 })");
}

#[test]
fn a_block_is_asked_for_only_where_another_is() {
    let mut host = loaded(
        r#"blocks.on_broken(function(e)
            blocks.set(e.at, "ns:new", "mossholm:air")
            blocks.set(e.at, "ns:new")
            blocks.set(e.at, "ns:new", nil)
        end)"#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let conditions: Vec<Option<String>> = (tick.commands.into_iter())
        .filter_map(|asked| match asked.command {
            Command::BlocksSet(set) => Some(set.was),
            _ => None,
        })
        .collect();
    assert_eq!(conditions, [Some("mossholm:air".to_owned()), None, None]);
    for source in [
        "blocks.set(event.at, 'ns:new', 5)",
        "blocks.set(event.at, 'ns:new', false)",
        "blocks.set(event.at, 'ns:new', string.rep('x', 300))",
    ] {
        failure_of(source);
    }
}

/// What a handler of a change asks is marked, so that what it changes raises no such event.
#[test]
fn what_is_asked_on_hearing_a_change_is_marked() {
    let mut host = loaded(
        r#"local function put(at) blocks.set(at, "ns:block") end
           blocks.on_changed(function(e) print(e.was, e.block) put(e.at) end)
           blocks.on_neighbor_changed(function(e) print(e.beside.x, e.there) put(e.at) end)
           blocks.on_broken(function(e) put(e.at) end)"#,
    );
    let at = Pos {
        x: 1,
        y: 2,
        z: 3,
        realm: None,
    };
    let (was, block) = ("ns:old".to_owned(), "ns:block".to_owned());
    host.tell(
        "ns:test",
        Event::BlocksChanged(BlocksChangedEvent {
            at,
            origin: at,
            part: 0,
            was,
            block,
            revision: 1,
        }),
    );
    let (beside, block, there) = (at, "ns:block".to_owned(), "ns:other".to_owned());
    host.tell(
        "ns:test",
        Event::BlocksNeighborChanged(BlocksNeighborChangedEvent {
            at,
            origin: at,
            part: 0,
            block,
            beside,
            there,
        }),
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let lines: Vec<&str> = tick.lines.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(lines, ["ns:old\tns:block", "1\tns:other"]);
    let marked: Vec<bool> = tick
        .commands
        .iter()
        .map(|asked| asked.of_a_change)
        .collect();
    assert_eq!(marked, [true, true, false]);
}

/// A flood of changes leaves room for what a script cannot miss.
#[test]
fn news_of_blocks_takes_half_of_a_queue() {
    let limits = Limits {
        waiting: 4,
        ..Limits::default()
    };
    let mut host = host(limits);
    host.load(
        "ns:test",
        r#"blocks.on_changed(function() print("news") end)
           blocks.on_broken(function() print("broken") end)"#,
    )
    .expect("the script loads");
    for _ in 0..10 {
        let at = Pos {
            x: 1,
            y: 2,
            z: 3,
            realm: None,
        };
        let (was, block) = ("ns:old".to_owned(), "ns:block".to_owned());
        host.tell(
            "ns:test",
            Event::BlocksChanged(BlocksChangedEvent {
                at,
                origin: at,
                part: 0,
                was,
                block,
                revision: 1,
            }),
        );
    }
    host.push(broken(7));
    let tick = run(&mut host);
    let lines: Vec<&str> = tick.lines.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(lines, ["news", "news", "broken"]);
}

/// A refusal is heard in the place of what it refuses: a handler of changes that answers its
/// own refusals raises no more events than the handler of changes would.
#[test]
fn what_is_asked_on_hearing_the_refusal_of_a_change_is_marked_too() {
    let mut host = loaded(
        r#"blocks.on_changed(function(e) blocks.set(e.at, "ns:none") end)
           server.on_refused(function(e) blocks.set(e.at, "ns:block") end)"#,
    );
    let at = Pos {
        x: 1,
        y: 2,
        z: 3,
        realm: None,
    };
    let (was, block) = ("ns:old".to_owned(), "ns:block".to_owned());
    host.tell(
        "ns:test",
        Event::BlocksChanged(BlocksChangedEvent {
            at,
            origin: at,
            part: 0,
            was,
            block,
            revision: 1,
        }),
    );
    let mut marked = Vec::new();
    let refuse = |world: Flat, asked: Vec<Asked>| {
        let told = (asked.iter())
            .filter(|asked| !asked.of_a_refusal)
            .map(|asked| {
                let heard = ServerRefusedEvent {
                    command: "blocks.set".to_owned(),
                    why: "no".to_owned(),
                    player: None,
                    at: Some(at),
                    name: None,
                    count: None,
                };
                (asked.script.clone(), Event::ServerRefused(heard))
            })
            .collect();
        marked.extend(asked.iter().map(|asked| asked.of_a_change));
        (world, told)
    };
    host.run_each(Flat, refuse);
    assert_eq!(marked, [true, true]);
}

#[test]
fn a_script_hears_an_item_consumed_and_opens_a_harmless_area() {
    let mut host = loaded(
        r#"items.on_consumed(function(e)
               local corner = { x = 0, y = 0, z = 0 }
               areas.protect("z", corner, corner, {}, false, e.item == "ns:item")
           end)"#,
    );
    let item = "ns:item".to_owned();
    host.push(Event::ItemsConsumed(ItemsConsumedEvent { player: 7, item }));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert!(
        matches!(&tick.commands[0].command, Command::AreasProtect(area) if area.harmless && !area.usable)
    );
}

/// What is let go launches something, and what that meets is told with only what there is of it.
#[test]
fn a_script_hears_what_is_drawn_and_what_flies_and_launches() {
    let mut host = loaded(
        r#"items.on_released(function(e)
            print(e.player, e.item, e.power)
            projectiles.launch("ns:bolt", 90, -45.5, e.power / 10, nil, e.player, "ns:item")
            projectiles.launch("ns:bolt", 0, 0, 5, { x = 1, y = 2, z = 3 })
        end)
        projectiles.on_met(function(e)
            print(e.projectile, e.item, e.by, e.at.x, e.block and e.block.y, e.player, e.creature, e.ends, e.stack)
        end)"#,
    );
    host.push(Event::ItemsReleased(ItemsReleasedEvent {
        player: 7,
        item: "ns:item".to_owned(),
        power: 60,
    }));
    let at = Pos {
        x: 1,
        y: 2,
        z: 3,
        realm: None,
    };
    let met = ProjectilesMetEvent {
        projectile: "ns:bolt".to_owned(),
        item: None,
        by: None,
        at,
        block: Some(Pos {
            x: 1,
            y: 1,
            z: 3,
            realm: None,
        }),
        player: None,
        creature: None,
        ends: false,
        stack: None,
    };
    host.push(Event::ProjectilesMet(met.clone()));
    host.push(Event::ProjectilesMet(ProjectilesMetEvent {
        item: Some("ns:item".to_owned()),
        by: Some(7),
        block: None,
        creature: Some(9),
        ends: true,
        stack: Some(12),
        ..met
    }));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(
        printed(&tick),
        [
            "7\tns:item\t60",
            "ns:bolt\tnil\tnil\t1\t1\tnil\tnil\tfalse\tnil",
            "ns:bolt\tns:item\t7\t1\tnil\tnil\t9\ttrue\t12",
        ]
    );
    let asked: Vec<&Command> = tick.commands.iter().map(|one| &one.command).collect();
    let [
        Command::ProjectilesLaunch(first),
        Command::ProjectilesLaunch(second),
    ] = asked[..]
    else {
        panic!("{asked:?}");
    };
    assert_eq!((first.yaw, first.pitch, first.speed), (90.0, -45.5, 6.0));
    assert_eq!(
        (first.by, first.item.as_deref()),
        (Some(7), Some("ns:item"))
    );
    assert!(first.at.is_none() && second.at.is_some() && second.by.is_none());
    assert!(second.item.is_none());
}

#[test]
fn a_script_hears_what_a_player_makes_throws_and_picks_up() {
    let mut host = loaded(
        r#"items.on_crafted(function(e) print(e.player, e.recipe, e.times) end)
        local function say(what)
            return function(e) print(what, e.player, e.id, e.at.x, e.item, e.count) end
        end
        ground.on_thrown(say("thrown"))
        ground.on_picked_up(say("picked up"))
        ground.on_picked_up(function(e) print(e.source) end)"#,
    );
    let (player, id, count) = (7, u32::MAX, 4);
    let at = Pos {
        x: 1,
        y: 2,
        z: 3,
        realm: None,
    };
    let item = "ns:item".to_owned();
    host.push(Event::ItemsCrafted(ItemsCraftedEvent {
        player,
        recipe: "ns:recipe".to_owned(),
        times: 3,
    }));
    host.push(Event::GroundThrown(GroundThrownEvent {
        player,
        id,
        at,
        item: item.clone(),
        count,
    }));
    for source in [Some("creature".to_owned()), None] {
        host.push(Event::GroundPickedUp(GroundPickedUpEvent {
            player,
            id,
            at,
            item: item.clone(),
            count,
            source,
        }));
    }
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(
        printed(&tick),
        [
            "7\tns:recipe\t3",
            "thrown\t7\t4294967295\t1\tns:item\t4",
            "picked up\t7\t4294967295\t1\tns:item\t4",
            "creature",
            "picked up\t7\t4294967295\t1\tns:item\t4",
            "nil",
        ]
    );
}

#[test]
fn a_script_hears_an_item_used_on_a_block_or_on_none() {
    let mut host = loaded(
        r#"items.on_used(function(e)
               print(e.player, e.item, e.at and e.at.x)
           end)"#,
    );
    let item = "ns:item".to_owned();
    for at in [
        Some(Pos {
            x: 3,
            y: 0,
            z: 0,
            realm: None,
        }),
        None,
    ] {
        let item = item.clone();
        host.push(Event::ItemsUsed(ItemsUsedEvent {
            player: 7,
            item,
            at,
        }));
    }
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let lines: Vec<&str> = tick.lines.iter().map(|(_, line)| line.as_str()).collect();
    assert_eq!(lines, ["7\tns:item\t3", "7\tns:item\tnil"]);
}

/// The bytes a script gives for each `set_data` it asks, in order.
fn data_set(source: &str) -> Vec<Option<Vec<u8>>> {
    let mut host = loaded(&format!("blocks.on_broken(function(event) {source} end)"));
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    (tick.commands.into_iter())
        .filter_map(|asked| match asked.command {
            Command::ItemsSetData(set) => Some(set.value),
            _ => None,
        })
        .collect()
}

#[test]
fn a_tooltip_is_asked_as_its_lines_and_its_bar() {
    let mut host = loaded(
        r#"blocks.on_broken(function(event)
            items.set_label(event.player, 2, { "plain", { "ns.stored", 12, 0.5 } }, 0.25)
            items.set_label(event.player, 2, nil)
        end)"#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let set: Vec<_> = (tick.commands.into_iter())
        .filter_map(|asked| match asked.command {
            Command::ItemsSetLabel(set) => Some(set),
            _ => None,
        })
        .collect();
    assert_eq!(set.len(), 2);
    assert_eq!((set[0].slot, set[0].bar), (2, Some(0.25)));
    assert_eq!(set[0].lines[0].text, "plain");
    assert_eq!(set[0].lines[1].text, "ns.stored");
    assert_eq!(set[0].lines[1].args, ["12", "0.5"]);
    assert!(set[1].lines.is_empty() && set[1].bar.is_none());
}

#[test]
fn a_tooltip_past_its_bounds_is_not_asked() {
    let mut host = loaded(
        r#"blocks.on_broken(function(event)
            local bad = {
                { "1", "2", "3", "4", "5" },
                { string.rep("x", 65) },
                { { "a", 1, 2, 3, 4, 5 } },
                { { "a", string.rep("x", 33) } },
                { {} },
                { true },
                { "\255" },
                "not a table",
            }
            for _, lines in ipairs(bad) do
                assert(not pcall(items.set_label, event.player, 1, lines))
                assert(not pcall(items.give, event.player, "ns:item", 1, { n = 1 }, lines))
            end
            assert(not pcall(items.set_label, event.player, 1, nil, "half"))
            assert(not pcall(items.set_label, event.player, 1))
        end)"#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert!(tick.commands.is_empty());
}

#[test]
fn equal_tables_are_written_as_equal_bytes() {
    let written = data_set(
        r#"
        local one, two = {}, {}
        for _, key in ipairs({ "b", "a", "c" }) do one[key] = key end
        for i = 1, 20 do one[i] = i end
        for i = 20, 1, -1 do two[i] = i end
        for _, key in ipairs({ "c", "a", "b" }) do two[key] = key end
        items.set_data(event.player, 1, one)
        items.set_data(event.player, 1, two)
        items.set_data(event.player, 1, nil)
        "#,
    );
    assert_eq!(written.len(), 3, "{written:?}");
    assert!(written[0].is_some());
    assert_eq!(written[0], written[1]);
    assert_eq!(written[2], None);
}

#[test]
fn a_handler_reads_the_data_it_set() {
    let written = data_set(
        r#"
        assert(items.data(event.player, 1) == nil)
        items.set_data(event.player, 1, { n = 1 })
        assert(items.data(event.player, 1).n == 1)
        assert(items.data(event.player, 2) == nil)
        items.set_data(event.player, 1, nil)
        assert(items.data(event.player, 1) == nil)
        "#,
    );
    assert_eq!(written.len(), 2);
}

#[test]
fn a_handler_reads_the_data_it_set_on_a_block() {
    let mut host = loaded(
        r#"blocks.on_broken(function(event)
            assert(blocks.data(event.at) == nil)
            blocks.set_data(event.at, { n = 1 })
            assert(blocks.data(event.at).n == 1)
            assert(containers.data(event.at, 1) == nil)
            blocks.set_data(event.at, nil)
            assert(blocks.data(event.at) == nil)
        end)"#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let written: Vec<bool> = (tick.commands.into_iter())
        .filter_map(|asked| match asked.command {
            Command::BlocksSetData(set) => Some(set.value.is_some()),
            _ => None,
        })
        .collect();
    assert_eq!(written, [true, false]);
}

#[test]
fn data_that_cannot_be_kept_on_a_block_stops_the_script() {
    for source in [
        "blocks.set_data(event.at)",
        "blocks.set_data(event.at, function() end)",
        "blocks.set_data(event.at, string.rep('x', 20000))",
        "blocks.set_data(5, 1)",
        "blocks.data(nil)",
    ] {
        failure_of(source);
    }
}

#[test]
fn data_that_cannot_be_kept_stops_the_script() {
    for source in [
        "items.set_data(event.player, 1)",
        "items.set_data(event.player, 1, function() end)",
        "items.set_data(event.player, 1, { [true] = 1 })",
        "items.set_data(event.player, 1, string.rep('x', 20000))",
        "local t = {} t[1] = t items.set_data(event.player, 1, t)",
        "items.give(event.player, 'ns:item', 1, function() end)",
    ] {
        failure_of(source);
    }
}

/// A slot there is not, 0 as one past the last, is the server's to refuse: the script goes on, and hears
/// of it (`server.on_refused`).
#[test]
fn a_slot_that_is_not_there_is_asked_as_any_other() {
    let mut host =
        loaded("blocks.on_broken(function(event) items.set_data(event.player, 0, 1) end)");
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let asked: Vec<&Command> = tick.commands.iter().map(|asked| &asked.command).collect();
    assert!(matches!(asked[..], [Command::ItemsSetData(set)] if set.slot == 0));
}

#[test]
fn a_script_reads_what_improves_a_stack_and_asks_for_more() {
    let mut host = loaded(
        r#"blocks.on_broken(function(event)
            local at = { x = 1, y = 2, z = 3 }
            local has = items.improvements(event.player, 3)
            assert(#has == 1 and has[1].name == "ns:keen" and has[1].level == 2)
            assert(not pcall(function() has[1].level = 9 end))
            assert(#items.improvements(event.player, 1) == 0)
            assert(#containers.improvements(at, 3) == 1)
            items.improve(event.player, 3, "ns:keen")
            items.improve(event.player, 3, "ns:keen", 0)
            containers.improve(at, 2, "ns:tough", 4)
        end)"#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let asked: Vec<&Command> = tick.commands.iter().map(|asked| &asked.command).collect();
    assert_eq!(asked.len(), 3, "{asked:?}");
    assert!(
        matches!(asked[0], Command::ItemsImprove(one) if one.player == 7 && one.slot == 3 && one.name == "ns:keen" && one.level.is_none())
    );
    assert!(matches!(asked[1], Command::ItemsImprove(one) if one.level == Some(0)));
    assert!(
        matches!(asked[2], Command::ContainersImprove(one) if one.slot == 2 && one.level == Some(4))
    );
    for source in [
        "items.improve(event.player, 3)",
        "items.improve(event.player, 3, 'ns:keen', -1)",
        "items.improve(event.player, 3, 'ns:keen', 101)",
        "items.improve(event.player, 3, 'ns:keen', 1.5)",
    ] {
        failure_of(source);
    }
}

#[test]
fn a_script_reads_what_an_item_is() {
    let mut host = loaded(
        r#"blocks.on_broken(function()
            local kind = items.kind("ns:item")
            assert(kind.stack == 1 and kind.uses == 60 and #kind.tools == 1)
            local tool = kind.tools[1]
            assert(tool.class == "ns:pick" and tool.tier == 2 and tool.speed == 400)
            assert(kind.places == "ns:block" and kind.places_takes == 3 and kind.places_within == 4.5)
            assert(kind.projectile == nil and not kind.thrown and kind.drawn and not kind.consumed)
            assert(kind.holds == nil)
            assert(not pcall(function() kind.uses = 1 end))
            assert(not pcall(function() tool.tier = 9 end))
            assert(items.kind("ns:none") == nil)
            assert(items.goes_on("ns:item", "ns:block") and not items.goes_on("ns:item", "ns:other"))
            assert(items.shoots("ns:item", "ns:other") and not items.shoots("ns:other", "ns:item"))
        end)"#,
    );
    host.push(broken(7));
    assert_eq!(run(&mut host).failures, []);
    for source in [
        "items.kind()",
        "items.kind({})",
        "items.goes_on('ns:item')",
        "items.shoots('ns:item')",
    ] {
        failure_of(source);
    }
}

#[test]
fn a_script_lists_what_stacks_may_be_improved_by() {
    let mut host = loaded(
        r#"blocks.on_broken(function()
            local all = improvements.all()
            assert(#all == 2 and all[1] == "ns:keen")
            assert(#improvements.all("ns:keen") == 1 and #improvements.all("ns:tough") == 0)
            assert(#improvements.fitting("ns:item") == 2 and #improvements.fitting("ns:item", "ns:keen") == 1)
            assert(#improvements.fitting("ns:other") == 0)
            assert(improvements.levels("ns:keen") == 3 and improvements.levels("ns:none") == nil)
            assert(improvements.excludes("ns:keen", "ns:tough"))
            assert(not improvements.excludes("ns:keen", "ns:keen"))
        end)"#,
    );
    host.push(broken(7));
    assert_eq!(run(&mut host).failures, []);
    for source in [
        "improvements.fitting()",
        "improvements.levels()",
        "improvements.excludes('ns:keen')",
    ] {
        failure_of(source);
    }
}

/// What a script asks as it hears of a stack improved or mended is said to follow from it, as what follows from a
/// change of blocks: two scripts cannot answer each other for ever.
#[test]
fn a_script_hears_of_a_stack_improved_or_mended() {
    let mut host = loaded(
        r#"items.on_improved(function(e)
            print(e.player, e.at, e.slot, e.item, e.improvement, e.level, e.was)
            items.improve(7, 1, "ns:keen")
        end)
        items.on_mended(function(e)
            print(e.player, e.at.y, e.slot, e.item, e.uses)
        end)
        blocks.on_broken(function(e)
            items.improve(e.player, 1, "ns:keen")
        end)"#,
    );
    host.push(Event::ItemsImproved(ItemsImprovedEvent {
        player: Some(7),
        at: None,
        slot: 1,
        item: "ns:item".to_owned(),
        improvement: "ns:keen".to_owned(),
        level: 2,
        was: 0,
    }));
    host.push(Event::ItemsMended(ItemsMendedEvent {
        player: None,
        at: Some(Pos {
            x: 1,
            y: 2,
            z: 3,
            realm: None,
        }),
        slot: 4,
        item: "ns:item".to_owned(),
        uses: 12,
    }));
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(
        printed(&tick),
        [
            "7\tnil\t1\tns:item\tns:keen\t2\t0",
            "nil\t2\t4\tns:item\t12"
        ]
    );
    let follows: Vec<bool> = (tick.commands.iter())
        .map(|asked| asked.of_a_change)
        .collect();
    assert_eq!(follows, [true, false]);
}

#[test]
fn a_script_asks_to_mend_a_stack() {
    let mut host = loaded(
        "blocks.on_broken(function(event)
            items.mend(event.player, 3, 20)
            containers.mend({ x = 1, y = 2, z = 3 }, 2, 65535)
        end)",
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let asked: Vec<&Command> = tick.commands.iter().map(|asked| &asked.command).collect();
    assert!(
        matches!(
            asked[..],
            [Command::ItemsMend(one), Command::ContainersMend(other)]
                if (one.player, one.slot, one.uses) == (7, 3, 20) && (other.slot, other.uses) == (2, 65535)
        ),
        "{asked:?}"
    );
    for source in [
        "items.mend(event.player, 3)",
        "items.mend(event.player, 3, 0)",
        "items.mend(event.player, 3, 65536)",
        "items.mend(event.player, 3, 1.5)",
    ] {
        failure_of(source);
    }
}

#[test]
fn a_script_reads_and_moves_what_a_stack_holds() {
    let mut host = loaded(
        r#"blocks.on_broken(function(event)
            local held = items.inside(event.player, 1)
            assert(#held == 1 and held[1].slot == 3 and held[1].count == 500)
            assert(held[1].item == "ns:item" and held[1].wear == 0)
            assert(#items.inside(event.player, 2) == 0)
            assert(#containers.inside({ x = 1, y = 2, z = 3 }, 1) == 1)
            items.put_inside(event.player, 1, 2, 5)
            items.take_inside(event.player, 1, 3, 70)
            containers.put_inside({ x = 1, y = 2, z = 3 }, 1, 2, 5)
            containers.take_inside({ x = 1, y = 2, z = 3 }, 1, 3, 70)
        end)"#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    let asked: Vec<&Command> = tick.commands.iter().map(|asked| &asked.command).collect();
    assert_eq!(asked.len(), 4, "{asked:?}");
    assert!(
        matches!(asked[0], Command::ItemsPutInside(put) if put.slot == 1 && put.from_slot == 2 && put.count == 5)
    );
    assert!(
        matches!(asked[3], Command::ContainersTakeInside(take) if take.inner_slot == 3 && take.count == 70)
    );
}

#[test]
fn a_move_inside_that_cannot_be_asked_stops_the_script() {
    for source in [
        "items.put_inside(event.player, 1, 2, 0)",
        "items.put_inside(event.player, 1, 2)",
        "items.take_inside(event.player, 1, 'a', 1)",
        "items.put_inside(event.player, 1, 2, 70000)",
    ] {
        failure_of(source);
    }
}

/// Two scripts of two packs, `ns:asker` and `other:machine`.
fn two(asker: &str, machine: &str) -> ScriptHost<Flat> {
    two_within(Limits::default(), asker, machine)
}

fn two_within(limits: Limits, asker: &str, machine: &str) -> ScriptHost<Flat> {
    let mut host = host(limits);
    host.load("ns:asker", asker).expect("the script loads");
    host.load("other:machine", machine)
        .expect("the script loads");
    host
}

fn printed(tick: &Tick) -> Vec<&str> {
    tick.lines.iter().map(|(_, line)| line.as_str()).collect()
}

#[test]
fn a_message_is_heard_by_its_receiver_alone_the_next_run() {
    let mut host = two(
        r#"blocks.on_broken(function()
               print(mods.has("other:machine"), mods.has("ns:nobody"))
               mods.send("other:machine", "charge", { n = 5 })
           end)
           mods.on_message(function() print("not for the sender") end)"#,
        r#"mods.on_message(function(e) print(e.sender, e.topic, e.value.n) end)"#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(printed(&tick), ["true\tfalse"]);
    assert!(tick.commands.is_empty(), "the server is not asked");
    assert_eq!(host.waiting(), 1);
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(printed(&tick), ["ns:asker\tcharge\t5"]);
    assert_eq!(host.waiting(), 0);
}

#[test]
fn a_message_to_whom_hears_none_is_refused_to_its_sender() {
    let mut host = two(
        r#"blocks.on_broken(function() mods.send("other:machine", "charge") end)
           server.on_refused(function(e) print(e.command, e.name) end)"#,
        r#"blocks.on_broken(function() end)"#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(printed(&tick), ["mods.send\tother:machine"]);
}

/// Two scripts answering each other exchange once a run, whatever steps are left.
#[test]
fn two_scripts_cannot_answer_each_other_within_a_run() {
    let answer = |to: &str| {
        format!(r#"mods.on_message(function() print("heard") mods.send("{to}", "again") end)"#)
    };
    let mut host = two(&answer("other:machine"), &answer("ns:asker"));
    host.tell(
        "ns:asker",
        Event::ModsMessage(ModsMessageEvent {
            sender: "other:machine".to_owned(),
            topic: "start".to_owned(),
            value: None,
        }),
    );
    for _ in 0..3 {
        let tick = run(&mut host);
        assert_eq!(printed(&tick), ["heard"]);
    }
}

#[test]
fn a_public_key_is_read_by_another_pack_and_no_other_key() {
    let mut host = two(
        r#"blocks.on_broken(function()
               storage.set("public:rate", 3)
               storage.set("secret", 4)
           end)"#,
        r#"blocks.on_placed(function()
               print(mods.read("ns", "public:rate"), mods.read("ns", "secret"),
                   mods.read("nobody", "public:rate"))
           end)"#,
    );
    host.push(broken(7));
    host.push(Event::BlocksPlaced(BlocksPlacedEvent {
        player: 7,
        at: Pos {
            x: 0,
            y: 0,
            z: 0,
            realm: None,
        },
        origin: Pos {
            x: 0,
            y: 0,
            z: 0,
            realm: None,
        },
        part: 0,
        block: "ns:block".to_owned(),
        was: "mossholm:air".to_owned(),
        revision: 1,
    }));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(printed(&tick), ["3\tnil\tnil"]);
}

/// What an event that fails published is not.
#[test]
fn a_failed_event_publishes_nothing() {
    let mut host = two_within(
        strict(),
        r#"blocks.on_broken(function()
               storage.set("public:rate", 3)
               error("no")
           end)"#,
        r#"blocks.on_broken(function() print(mods.read("ns", "public:rate"), mods.has("ns:asker")) end)"#,
    );
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(printed(&tick), ["nil\tfalse"]);
}

#[test]
fn news_of_blocks_says_which_block_it_is_and_when() {
    let mut host = loaded(
        r#"blocks.on_changed(function(e)
            assert(e.origin.y == -1 and e.part == 1 and e.revision == 9 and e.was == "ns:a")
            print("changed")
        end)
        blocks.on_neighbor_changed(function(e)
            assert(e.origin.y == -1 and e.part == 1 and e.there == "ns:b")
            print("beside")
        end)"#,
    );
    let at = Pos {
        x: 0,
        y: 0,
        z: 0,
        realm: None,
    };
    let origin = Pos {
        x: 0,
        y: -1,
        z: 0,
        realm: None,
    };
    host.tell(
        "ns:test",
        Event::BlocksChanged(BlocksChangedEvent {
            at,
            origin,
            part: 1,
            was: "ns:a".to_owned(),
            block: "ns:b".to_owned(),
            revision: 9,
        }),
    );
    host.tell(
        "ns:test",
        Event::BlocksNeighborChanged(BlocksNeighborChangedEvent {
            at,
            origin,
            part: 1,
            block: "ns:a".to_owned(),
            beside: at,
            there: "ns:b".to_owned(),
        }),
    );
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(printed(&tick), ["changed", "beside"]);
}

/// A world that keeps no network answers nothing, and what is asked of one is bounded.
#[test]
fn a_script_asks_of_networks_within_bounds() {
    let mut host = loaded(
        r#"networks.on_changed(function(e)
            assert(networks.at(e.at, e.kind) == nil)
            assert(networks.count(e.network) == 0 and networks.count(e.network, "ns:a") == 0)
            assert(#networks.members(e.network, nil, e.at) == 0)
            for _, wrong in {
                function() networks.count(-1) end,
                function() networks.count(4294967296) end,
                function() networks.members(1, nil, 5) end,
                function() networks.members(1, 5) end,
                function() networks.at({ x = 0.5, y = 0, z = 0 }, "ns:power") end,
                function() networks.at(e.at, string.rep("a", 100000)) end,
            } do
                assert(not pcall(wrong))
            end
            print(e.kind, e.network)
        end)"#,
    );
    host.tell(
        "ns:test",
        Event::NetworksChanged(NetworksChangedEvent {
            kind: "ns:power".to_owned(),
            network: 3,
            at: Pos {
                x: 0,
                y: 0,
                z: 0,
                realm: None,
            },
        }),
    );
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(printed(&tick), ["ns:power\t3"]);
}

/// The scripts `ns:a` and `ns:b` of a pack at data version `version`, over what was saved of
/// it, and why any was stopped.
fn versioned(
    limits: Limits,
    saved: Option<u32>,
    version: u32,
    a: &str,
    b: &str,
) -> (ScriptHost<Flat>, Vec<Failure>) {
    let mut host = host(limits);
    if let Some(saved) = saved {
        host.restore("ns", "\u{1f}data", saved.to_le_bytes().to_vec());
    }
    for (name, source) in [("ns:a", a), ("ns:b", b)] {
        host.expect_data(name, version);
        host.load(name, source).expect("the script loads");
    }
    let stopped = host.check_data();
    (host, stopped)
}

/// The data version a tick asks to save.
fn saved_version(tick: &Tick) -> Option<u32> {
    let change = (tick.changes.iter()).find(|change| change.key == "\u{1f}data")?;
    let bytes = change.value.as_deref()?;
    Some(u32::from_le_bytes(bytes.try_into().expect("four bytes")))
}

const HEARS_BROKEN: &str = r#"blocks.on_broken(function() print("heard") end)"#;

#[test]
fn an_upgrade_runs_before_anything_else_of_its_pack_and_is_saved_with_the_version() {
    let upgrade = r#"
        storage.on_upgrade(function(event)
            for index = 1, 600 do storage.set("k/" .. index, index) end
            print(event.was .. ">" .. event.version)
        end)
    "#;
    // `a` loads first and hears the broken block: it still runs after the upgrade.
    let (mut host, stopped) = versioned(Limits::default(), None, 2, HEARS_BROKEN, upgrade);
    assert_eq!(stopped, []);
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    // 600 writes: past the questions of an ordinary event.
    assert_eq!(printed(&tick), ["0>2", "heard"]);
    assert_eq!(saved_version(&tick), Some(2));
}

#[test]
fn data_of_the_pack_s_version_is_left_alone_and_newer_data_stops_it() {
    let upgrade = r#"storage.on_upgrade(function() print("upgraded") end)"#;
    let (mut host, stopped) = versioned(Limits::default(), Some(2), 2, upgrade, HEARS_BROKEN);
    assert_eq!(stopped, []);
    host.push(broken(7));
    assert_eq!(printed(&run(&mut host)), ["heard"]);

    let (mut host, stopped) = versioned(Limits::default(), Some(3), 2, upgrade, HEARS_BROKEN);
    assert_eq!(stopped.len(), 2, "{stopped:?}");
    assert!(stopped[0].why.contains("newer"), "{stopped:?}");
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!((printed(&tick).len(), tick.changes.len()), (0, 0));
}

#[test]
fn a_failed_upgrade_writes_nothing_and_stops_the_pack() {
    let upgrade = r#"
        storage.on_upgrade(function()
            storage.set("half", 1)
            error("no")
        end)
    "#;
    let (mut host, _) = versioned(Limits::default(), Some(1), 2, upgrade, HEARS_BROKEN);
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures.len(), 2, "{:?}", tick.failures);
    assert_eq!((printed(&tick).len(), saved_version(&tick)), (0, None));
    assert_eq!(tick.changes, []);
}

#[test]
fn an_upgrade_that_never_ends_is_stopped() {
    let limits = Limits {
        load_steps: 50_000_000,
        ..Limits::default()
    };
    let forever = "storage.on_upgrade(function() while true do end end)";
    let (mut host, _) = versioned(limits, None, 1, forever, HEARS_BROKEN);
    let tick = run(&mut host);
    assert_eq!(tick.failures.len(), 2, "{:?}", tick.failures);
    assert_eq!(saved_version(&tick), None);
}

#[test]
fn a_pack_whose_upgrade_may_be_missing_or_doubled_is_stopped() {
    let upgrade = "storage.on_upgrade(function() end)";
    let (_, stopped) = versioned(Limits::default(), None, 1, upgrade, upgrade);
    assert_eq!(stopped.len(), 2, "{stopped:?}");

    // One script did not load: it may be the one that makes the upgrade.
    let mut host = host(Limits::default());
    host.expect_data("ns:a", 1);
    host.load("ns:a", HEARS_BROKEN).expect("loads");
    host.expect_data("ns:b", 1);
    assert!(host.load("ns:b", "nonsense(").is_err());
    assert_eq!(host.check_data().len(), 1);
}

#[test]
fn keys_are_listed_in_order_and_those_of_the_engine_neither_read_nor_written() {
    let source = r#"
        blocks.on_broken(function()
            for index = 1, 300 do storage.set(string.format("a/%03d", index), index) end
            storage.set("b", 1)
            local first = storage.keys("a/")
            local rest = storage.keys("a/", first[#first])
            print(#first .. " " .. first[1] .. " " .. #rest .. " " .. rest[#rest])
            print(tostring(storage.set("\31data", 9)) .. " " .. tostring(storage.get("\31data")))
            print(#storage.keys("\31") .. " " .. #storage.keys("", "b"))
        end)
    "#;
    let limits = Limits {
        reads: 1000,
        ..Limits::default()
    };
    let mut host = host(limits);
    host.restore("ns", "\u{1f}data", 4u32.to_le_bytes().to_vec());
    host.load("ns:test", source).expect("loads");
    host.push(broken(7));
    let tick = run(&mut host);
    assert_eq!(tick.failures, []);
    assert_eq!(printed(&tick), ["256 a/001 44 a/300", "false nil", "0 0"]);
    assert!(failure_of(r#"storage.keys(string.rep("a", 300))"#).contains("256 bytes"));
}

#[test]
fn an_operator_sees_what_a_pack_keeps_and_clears_it_all_but_its_version() {
    let mut host = host(Limits::default());
    host.restore("ns", "\u{1f}data", 4u32.to_le_bytes().to_vec());
    host.restore("ns", "b", vec![1; 3]);
    host.restore("ns", "a", vec![1; 5]);
    host.restore("other", "a", vec![1]);
    let ns = Stored {
        pack: "ns".to_owned(),
        keys: 2,
        bytes: 10,
        first: vec!["a".to_owned(), "b".to_owned()],
    };
    assert_eq!(host.stored(Some("ns")), [ns]);
    assert_eq!(host.stored(None).len(), 2);
    assert!(!host.has_unsaved());

    assert_eq!(host.clear_storage("nobody"), None);
    assert_eq!(host.clear_storage("ns"), Some(2));
    assert!(host.has_unsaved());
    assert_eq!(host.stored(Some("ns")), []);
    assert_eq!(host.clear_storage("ns"), None, "nothing left");
    // Handed over by a run that has no event, the version kept.
    let tick = run(&mut host);
    let forgotten: Vec<_> = (tick.changes.iter())
        .map(|change| (&*change.pack, &*change.key, change.value.as_deref()))
        .collect();
    assert_eq!(forgotten, [("ns", "a", None), ("ns", "b", None)]);
    assert!(!host.has_unsaved());
}

#[test]
fn an_upgrade_cannot_write_without_end() {
    // Each turn would leave the host the large value to hold until the call ends.
    let upgrade = r#"
        storage.on_upgrade(function()
            local large = string.rep("x", 16000)
            while true do
                assert(storage.set("a", large), "full")
                assert(storage.set("a", "small"), "full")
            end
        end)
    "#;
    let (mut host, _) = versioned(Limits::default(), None, 1, upgrade, HEARS_BROKEN);
    let tick = run(&mut host);
    assert_eq!(tick.failures.len(), 2, "{:?}", tick.failures);
    assert!(tick.failures[0].why.contains("full"), "{:?}", tick.failures);
    assert_eq!(tick.changes, []);
}

#[test]
fn an_upgrade_that_opens_a_transaction_stays_only_if_it_is_made() {
    let upgrade = r#"
        storage.on_upgrade(function()
            storage.set("k", 1)
            transactions.open("upgrade")
        end)
    "#;
    for done in [true, false] {
        let (mut host, _) = versioned(Limits::default(), None, 1, upgrade, HEARS_BROKEN);
        let (_, tick) = host.run_each(Flat, answering(done));
        assert_eq!(saved_version(&tick), done.then_some(1), "{tick:?}");
        assert_eq!(tick.failures.len(), if done { 0 } else { 2 });
    }
}

#[test]
fn an_upgrade_still_waiting_at_a_reload_runs_once() {
    let upgrade = r#"storage.on_upgrade(function() print("upgraded") end)"#;
    let (mut old, _) = versioned(Limits::default(), None, 1, upgrade, HEARS_BROKEN);
    let (mut new, _) = versioned(Limits::default(), None, 1, upgrade, HEARS_BROKEN);
    assert_eq!(new.take_over(&mut old), []);
    let tick = run(&mut new);
    assert_eq!(printed(&tick), ["upgraded"]);
    assert_eq!(saved_version(&tick), Some(1));
}
