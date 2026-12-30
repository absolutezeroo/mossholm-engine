//! The cheat mark: noted by a flying player, sent once, never again once recorded; written to
//! a real world database and read back by the world list's peek.

use std::time::Duration;

use game_persistence::{MetaKey, PlayerSession, peek_meta};
use game_protocol::{MoveInput, PlayerId};
use game_sim::MoveState;

use super::*;
use crate::opening::{OpenedStore, open_world_database};
use crate::session::SessionPlayer;
use crate::test_support::{TempDir, shipped_content, wait_until, worlds_config};
use crate::world::open_world;

fn app() -> App {
    let mut app = App::new();
    app.add_plugins(plugin);
    app
}

fn player(app: &mut App, state: MoveState) -> Entity {
    let id = PlayerId::new(1).unwrap();
    app.world_mut()
        .spawn((
            state,
            SessionPlayer {
                player: id,
                session: PlayerSession::FIRST,
            },
        ))
        .id()
}

fn flying() -> MoveState {
    MoveState {
        prev_buttons: MoveInput::FLY,
        ..MoveState::default()
    }
}

#[test]
fn a_flying_player_marks_the_world_once() {
    let mut app = app();
    let walker = player(&mut app, MoveState::default());
    app.update();
    assert!(!app.world().resource::<CheatMark>().is_recorded());
    *app.world_mut().get_mut::<MoveState>(walker).unwrap() = flying();
    app.update();
    // No database here: recorded for the run.
    assert!(app.world().resource::<CheatMark>().is_recorded());
}

/// Flying in a mode that flies is playing by its rules: no cheat, unlike anyone else's flight.
#[test]
fn a_flight_a_mode_gives_is_no_cheat() {
    use game_content::modes::{Flight, ModeRules, ModeTable};
    let flies = ModeRules {
        fly: Flight::May,
        ..ModeRules::default()
    };
    let modes = [("a:air", flies), ("a:land", ModeRules::default())];
    let modes = modes.map(|(name, rules)| (name.to_owned(), rules));
    let mut app = app();
    app.insert_resource(game_sim::GameModes(
        ModeTable::new(modes.into(), None).unwrap(),
    ));
    let player = player(&mut app, flying());
    app.world_mut()
        .entity_mut(player)
        .insert(game_sim::PlayerMode(0));
    app.update();
    assert!(!app.world().resource::<CheatMark>().is_recorded());
    app.world_mut()
        .entity_mut(player)
        .insert((game_sim::PlayerMode(1), flying()));
    app.update();
    assert!(app.world().resource::<CheatMark>().is_recorded());
}

/// A status has it fly, which its rights do not: no cheat. With the right, it is one again.
#[test]
fn a_flight_a_status_gives_is_no_cheat() {
    let mut app = app();
    let player = player(&mut app, flying());
    app.world_mut()
        .entity_mut(player)
        .insert(MoveAbilities::default());
    app.update();
    assert!(!app.world().resource::<CheatMark>().is_recorded());
    let by_right = MoveAbilities {
        fly: true,
        ..MoveAbilities::default()
    };
    app.world_mut()
        .entity_mut(player)
        .insert((by_right, flying()));
    app.update();
    assert!(app.world().resource::<CheatMark>().is_recorded());
}

#[test]
fn a_world_already_marked_looks_at_nothing() {
    let mut app = app();
    app.insert_resource(CheatMark::new(true));
    player(&mut app, flying());
    app.update();
    assert_eq!(*app.world().resource::<CheatMark>(), CheatMark::new(true));
}

/// The mark reaches the world database, where the world list reads it; a full queue keeps
/// it for the next tick.
#[test]
fn the_mark_is_written_once_to_the_world_database() {
    let worlds = TempDir::new("cheats", "mark");
    let config = worlds_config(&worlds.0);
    let (registry, pack) = shipped_content();
    let opened = open_world(&config.world_to_open(), &registry, &pack).unwrap();
    let OpenedStore { world, closer } =
        open_world_database(&config.world_store_settings(), opened, &registry).unwrap();
    assert_eq!(world.report.cheats_used, None);
    let path = world.dir.join(crate::world::DATABASE_FILE);
    let mut app = app();
    app.insert_resource(world.database);
    app.world_mut().resource_mut::<CheatMark>().note();
    app.update();
    assert!(app.world().resource::<CheatMark>().is_recorded());
    wait_until(Duration::from_secs(30), || {
        let mut database = app.world_mut().resource_mut::<WorldDatabase>();
        while let Ok(Some(_)) = database.0.try_recv() {}
        database.0.pending() == 0
    });
    let written = peek_meta(&path, MetaKey::CheatsUsed).unwrap();
    assert!(
        written.as_deref().is_some_and(|date| date.ends_with('Z')),
        "{written:?}"
    );
    drop(app);
    closer.close().unwrap();
    // Reopened: the report says so, and the server starts with the mark recorded.
    let opened = open_world(&config.world_to_open(), &registry, &pack).unwrap();
    let OpenedStore { world, closer } =
        open_world_database(&config.world_store_settings(), opened, &registry).unwrap();
    assert_eq!(world.report.cheats_used, written);
    assert!(world.rules().cheats_used);
    drop(world);
    closer.close().unwrap();
}

/// A full queue keeps the mark due (never recorded, never dropped); the next chance sends it.
#[test]
fn a_full_queue_keeps_the_mark_for_the_next_tick() {
    let mut mark = CheatMark::default();
    mark.note();
    mark.send_with(|request| Err(SendError::Full(Box::new(request))));
    assert!(mark.is_due() && !mark.is_recorded());
    let mut sent = None;
    mark.send_with(|request| {
        sent = Some(request);
        Ok(game_persistence::RequestId(7))
    });
    assert!(mark.is_recorded() && !mark.is_due());
    assert!(matches!(
        sent,
        Some(Request::SetMeta {
            key: MetaKey::CheatsUsed,
            ..
        })
    ));
    // Recorded: nothing more is sent.
    mark.note();
    mark.send_with(|_| panic!("sent twice"));
}
