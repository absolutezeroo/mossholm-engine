//! Players' gauges in a headless app: each goes by what its player does, a player being placed waits,
//! what was saved comes back, and nothing is told nor saved again that did not change.

use crate::realm::{MainState as _, RealmBlocks};
use game_content::gauges::{GaugeSource, load_gauges};
use game_content::pack::parse_manifest;
use game_sim::VoxelWorld;
use game_sim::{TICK_HZ, player_bundle};
use game_voxel::{ChunkPos, ChunkStorage, SubBlockPos};

use super::*;

mod harmed;
mod lasting;

const SECOND: u64 = TICK_HZ as u64;

/// A gauge that falls by 1 a second while its player stands still, and one that never moves, in a
/// world of air around the origin.
fn app() -> App {
    let manifest = parse_manifest(r#"(id: "m", version: "0.1.0", api_version: 1)"#).unwrap();
    let files = [
        (
            "calm.ron",
            "(max: 10, changes: [(each_s: -1, when: still)])",
        ),
        ("life.ron", "(max: 20)"),
    ];
    let source = GaugeSource {
        dir: "content/m",
        manifest: &manifest,
        files: &files,
        changes: &[],
    };
    let gauges = load_gauges(&[source]).unwrap().gauges;
    let mut world = VoxelWorld::default();
    for y in -1..=0 {
        for z in -1..=0 {
            for x in -1..=0 {
                world.insert_chunk(ChunkPos::new(x, y, z), ChunkStorage::default());
            }
        }
    }
    let mut app = App::new();
    app.insert_main(RealmBlocks(world))
        .insert_resource(Blocks(game_content::test_support::shipped_registry()))
        .init_resource::<Bodies>()
        .init_resource::<BodyRules>()
        .init_resource::<DeathRecap>()
        .insert_resource(WorldClock::at(0))
        .insert_resource(Tick(0))
        .insert_resource(GaugeNames(gauges.table()))
        .insert_resource(GaugeRules(Gauges::new(&gauges)))
        .add_systems(FixedPostUpdate, step);
    app
}

fn spawn(app: &mut App, stored: &[StoredGauge]) -> Entity {
    let world = app.world_mut();
    let gauges = PlayerGauges::entering(
        world.resource::<GaugeRules>(),
        world.resource::<GaugeNames>(),
        stored,
        0,
    );
    let feet = SubBlockPos::new(0, 0, 0);
    let realm = crate::realm::InRealm::default();
    let player = world.spawn((player_bundle(feet), realm, gauges, Statuses::default()));
    player.id()
}

fn run_at(app: &mut App, clock: u64) {
    app.insert_resource(WorldClock::at(clock))
        // They go together here: both by one a tick.
        .insert_resource(Tick(u32::try_from(clock).unwrap()));
    app.world_mut().run_schedule(FixedPostUpdate);
}

fn value(app: &App, player: Entity, number: usize, clock: u64) -> i32 {
    let rules = app.world().resource::<GaugeRules>();
    let gauges = app.world().get::<PlayerGauges>(player).unwrap();
    gauges.value(rules, number, clock).unwrap()
}

fn row(gauge: &str, value: i32) -> StoredGauge {
    StoredGauge {
        gauge: gauge.to_owned(),
        value,
    }
}

#[test]
fn a_gauge_goes_by_what_its_player_does() {
    let mut app = app();
    let player = spawn(&mut app, &[]);
    run_at(&mut app, 0);
    assert_eq!(value(&app, player, 0, 3 * SECOND), 7_000);
    // Carried along, it no longer stands still.
    let elsewhere = SubBlockPos::new(500, 0, 0);
    app.world_mut().get_mut::<SimPos>(player).unwrap().0 = elsewhere;
    run_at(&mut app, 3 * SECOND);
    assert_eq!(value(&app, player, 0, 60 * SECOND), 7_000);
    assert_eq!(value(&app, player, 1, 60 * SECOND), 20_000);
}

#[test]
fn a_player_being_placed_waits_and_one_in_a_chunk_not_there_goes_on_as_before() {
    let mut app = app();
    let player = spawn(&mut app, &[]);
    app.world_mut()
        .entity_mut(player)
        .insert(Placing::at_spawn(Tick(0)));
    run_at(&mut app, 0);
    assert_eq!(value(&app, player, 0, 60 * SECOND), 10_000);
    app.world_mut().entity_mut(player).remove::<Placing>();
    run_at(&mut app, 60 * SECOND);
    assert_eq!(value(&app, player, 0, 61 * SECOND), 9_000);
    let far = SubBlockPos::new(1 << 24, 0, 0);
    app.world_mut().get_mut::<SimPos>(player).unwrap().0 = far;
    run_at(&mut app, 61 * SECOND);
    assert_eq!(value(&app, player, 0, 62 * SECOND), 8_000);
}

/// By name: a gauge the world has no more is left alone, and one it has since starts as its file says.
#[test]
fn what_was_saved_comes_back_and_the_time_away_does_not_count() {
    let mut app = app();
    let player = spawn(&mut app, &[row("m:calm", 4_000), row("gone:heat", 1)]);
    assert_eq!(value(&app, player, 0, 900 * SECOND), 4_000);
    assert_eq!(value(&app, player, 1, 0), 20_000);
}

#[test]
fn what_did_not_change_is_neither_told_nor_saved_again() {
    let mut app = app();
    let player = spawn(&mut app, &[]);
    run_at(&mut app, 0);
    let mut gauges = app.world_mut().get_mut::<PlayerGauges>(player).unwrap();
    assert!(!gauges.told, "a player who enters is told");
    gauges.told = true;
    run_at(&mut app, 5);
    assert!(app.world().get::<PlayerGauges>(player).unwrap().told);

    let save = |app: &mut App, clock| {
        app.world_mut()
            .resource_scope(|world, rules: Mut<'_, GaugeRules>| {
                world.resource_scope(|world, names: Mut<'_, GaugeNames>| {
                    let mut gauges = world.get_mut::<PlayerGauges>(player).unwrap();
                    gauges.gauges_to_save(&rules, &names, clock)
                })
            })
    };
    let first = save(&mut app, SECOND).unwrap();
    assert_eq!(first, [row("m:calm", 9_000), row("m:life", 20_000)]);
    assert_eq!(save(&mut app, SECOND), None);
    assert!(save(&mut app, 2 * SECOND).is_some());
    let mut gauges = app.world_mut().get_mut::<PlayerGauges>(player).unwrap();
    gauges.not_saved();
    assert!(
        save(&mut app, 2 * SECOND).is_some(),
        "refused: offered again"
    );
}

#[test]
fn a_message_says_the_values_of_its_tick() {
    let mut app = app();
    let player = spawn(&mut app, &[]);
    run_at(&mut app, 0);
    let held = &app.world().get::<PlayerGauges>(player).unwrap().held;
    let rules = app.world().resource::<GaugeRules>();
    let told = now(rules, held, WorldClock::at(2 * SECOND), Tick(77)).unwrap();
    assert_eq!(told.tick, 77);
    let told: Vec<_> = (told.gauges.as_slice().iter())
        .map(|gauge| (gauge.gauge, gauge.value, gauge.rate))
        .collect();
    assert_eq!(told, [(0, 8_000, -1_000), (1, 20_000, 0)]);
}

#[derive(Resource, Default)]
struct Told(Vec<News>);

#[test]
fn an_end_reached_is_told_once_and_what_a_script_changed_is_not() {
    let mut app = app();
    app.init_resource::<Told>()
        .add_systems(FixedPostUpdate, news::tell.after(step))
        .add_observer(|became: On<'_, '_, Became>, mut told: ResMut<'_, Told>| {
            told.0.push(became.what);
        });
    let player = spawn(&mut app, &[]);
    // Full as it enters: that is no arrival.
    run_at(&mut app, 0);
    run_at(&mut app, 10 * SECOND);
    run_at(&mut app, 11 * SECOND);
    let emptied = News::Reached { gauge: 0, value: 0 };
    assert_eq!(app.world().resource::<Told>().0, [emptied]);
    let rules = app.world().resource::<GaugeRules>().0.clone();
    let names = app.world().resource::<GaugeNames>().clone();
    let mut gauges = app.world_mut().get_mut::<PlayerGauges>(player).unwrap();
    let mark = gauges.news_mark();
    gauges.set(&rules, 1, 0, 11 * SECOND);
    gauges.hush(&rules, &names, 11 * SECOND, mark);
    run_at(&mut app, 12 * SECOND);
    assert_eq!(app.world().resource::<Told>().0, [emptied]);
    let mut gauges = app.world_mut().get_mut::<PlayerGauges>(player).unwrap();
    gauges.set(&rules, 1, 20_000, 12 * SECOND);
    run_at(&mut app, 13 * SECOND);
    let filled = News::Reached {
        gauge: 1,
        value: 20_000,
    };
    assert_eq!(app.world().resource::<Told>().0, [emptied, filled]);
}
