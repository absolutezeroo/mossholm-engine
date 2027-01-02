//! Player saves in a headless app: each player in its own phase of the interval, a player that
//! did not move writes nothing, the leave save on despawn, a player waiting for its placement
//! never saved, the final sweep, and nothing recorded once halted.

use bevy::ecs::system::RunSystemOnce;
use game_persistence::{PlayerSession, RealmId};
use game_protocol::{MoveInput, PlayerId};
use game_sim::{MoveState, PlayerInput, SimPos};
use game_voxel::SubBlockPos;

use super::*;
use crate::session::Placing;

const INTERVAL: u32 = 4;

fn feet(x: i32) -> SubBlockPos {
    SubBlockPos::new(x, 64 << 12, 0)
}

fn app() -> App {
    let mut app = App::new();
    app.insert_resource(Tick(0))
        .insert_resource(JoinLimits {
            save_interval_ticks: INTERVAL,
            ..JoinLimits::default()
        })
        .init_resource::<ChunkSaves>()
        .add_observer(save_on_leave);
    app
}

/// Player `raw` at `x`, its row holding `x` too.
fn spawn(app: &mut App, raw: u32, x: i32) -> Entity {
    let player = PlayerId::new(raw).unwrap();
    let saved = PlayerSnapshot {
        realm: RealmId::MAIN,
        pos: feet(x),
        yaw: 0,
        flying: false,
        noclip: false,
    };
    app.world_mut()
        .spawn((
            SessionPlayer {
                player,
                session: PlayerSession::FIRST,
            },
            SimPos(feet(x)),
            PlayerInput(MoveInput::default()),
            MoveState::default(),
            LastSaved(saved),
        ))
        .id()
}

fn pending(app: &App) -> Vec<(u32, i32)> {
    app.world()
        .resource::<ChunkSaves>()
        .pending_player_saves()
        .iter()
        .map(|save| (save.player.get(), save.snapshot.pos.x))
        .collect()
}

/// Runs `system` once at tick `tick`.
fn run_at<M>(app: &mut App, tick: u32, system: impl IntoSystem<(), (), M>) {
    app.insert_resource(Tick(tick));
    app.world_mut().run_system_once(system).unwrap();
}

#[test]
fn a_moved_player_is_saved_in_its_own_phase_and_a_still_one_never() {
    let mut app = app();
    let moving = spawn(&mut app, 1, 0);
    spawn(&mut app, 2, 0);
    app.world_mut().get_mut::<SimPos>(moving).unwrap().0 = feet(5);
    // Player 1 saves at the ticks where (tick + 1) % 4 == 0: 3, 7, ...
    for tick in 0..3 {
        run_at(&mut app, tick, save_players_on_interval);
        assert!(pending(&app).is_empty(), "tick {tick}: not its phase");
    }
    run_at(&mut app, 3, save_players_on_interval);
    assert_eq!(pending(&app), [(1, 5)]);
    // Its phase again, unmoved since: nothing new (the same save stays pending).
    run_at(&mut app, 7, save_players_on_interval);
    assert_eq!(pending(&app), [(1, 5)]);
    // Player 2 never moved: never saved, in any phase.
    for tick in 0..2 * INTERVAL {
        run_at(&mut app, tick, save_players_on_interval);
    }
    assert!(pending(&app).iter().all(|&(raw, _)| raw != 2));
}

#[test]
fn a_leaving_player_is_saved_where_it_left() {
    let mut app = app();
    let player = spawn(&mut app, 3, 0);
    app.world_mut().get_mut::<SimPos>(player).unwrap().0 = feet(9);
    app.world_mut().despawn(player);
    assert_eq!(pending(&app), [(3, 9)]);

    // Unmoved since its last save: nothing.
    let unmoved = spawn(&mut app, 4, 2);
    app.world_mut().despawn(unmoved);
    assert_eq!(pending(&app), [(3, 9)]);
}

/// A player still waiting for its placement keeps its saved row: never saved, on leave nor on
/// the interval.
#[test]
fn a_player_waiting_for_its_placement_is_never_saved() {
    let mut app = app();
    let player = spawn(&mut app, 5, 0);
    app.world_mut().entity_mut(player).insert(Placing {
        since: Tick(0),
        noclip: false,
        at_spawn: false,
    });
    app.world_mut().get_mut::<SimPos>(player).unwrap().0 = feet(7);
    for tick in 0..INTERVAL {
        run_at(&mut app, tick, save_players_on_interval);
    }
    run_at(&mut app, 0, save_players_on_stop);
    app.world_mut().despawn(player);
    assert!(pending(&app).is_empty());
}

/// The final sweep saves every player still present that moved, whatever its phase.
#[test]
fn the_final_sweep_saves_every_moved_player() {
    let mut app = app();
    let (a, b) = (spawn(&mut app, 6, 0), spawn(&mut app, 7, 0));
    app.world_mut().get_mut::<SimPos>(a).unwrap().0 = feet(1);
    app.world_mut().get_mut::<SimPos>(b).unwrap().0 = feet(2);
    run_at(&mut app, 0, save_players_on_stop);
    assert_eq!(pending(&app), [(6, 1), (7, 2)]);
}

/// Halted: nothing recorded, and the last save is not moved on (nothing reached the writer).
#[test]
fn nothing_is_recorded_once_the_saves_halted() {
    let mut app = app();
    let player = spawn(&mut app, 8, 0);
    app.world_mut().resource_mut::<ChunkSaves>().halt("a test");
    app.world_mut().get_mut::<SimPos>(player).unwrap().0 = feet(3);
    run_at(&mut app, 0, save_players_on_stop);
    assert!(pending(&app).is_empty());
    assert_eq!(app.world().get::<LastSaved>(player).unwrap().0.pos, feet(0));
}

/// Review of S4c-7: an update may run two simulation steps; a player whose phase falls on the
/// skipped tick is still due (it was never saved at the interval when only even ticks were
/// seen and its phase was odd).
#[test]
fn a_phase_on_a_skipped_tick_is_still_due() {
    // Player 1, interval 4: in phase at ticks 3, 7, 11...
    assert!(due(Tick(2), Tick(3), 1, 4));
    assert!(due(Tick(2), Tick(4), 1, 4), "tick 3 skipped");
    assert!(!due(Tick(4), Tick(6), 1, 4));
    assert!(due(Tick(6), Tick(8), 1, 4), "tick 7 skipped");
    // Only even ticks seen, for a whole run: due once per interval all the same.
    let mut seen = 0;
    for step in 1..=10 {
        if due(Tick(2 * step - 2), Tick(2 * step), 1, 4) {
            seen += 1;
        }
    }
    assert_eq!(seen, 5, "20 ticks of an interval of 4");
    // A gap of more than an interval: due.
    assert!(due(Tick(0), Tick(100), 1, 4));
    // The same tick twice (no step): never due twice.
    assert!(!due(Tick(3), Tick(3), 1, 4));
}

/// The interval system with ticks advancing by two: a player of an odd phase is saved.
#[test]
fn an_odd_phase_is_saved_when_ticks_advance_by_two() {
    let mut app = app();
    let player = spawn(&mut app, 1, 0);
    app.world_mut().get_mut::<SimPos>(player).unwrap().0 = feet(5);
    let mut system = IntoSystem::into_system(save_players_on_interval);
    system.initialize(app.world_mut());
    for tick in [0, 2] {
        app.insert_resource(Tick(tick));
        system.run((), app.world_mut()).unwrap();
        assert!(pending(&app).is_empty(), "tick {tick}");
    }
    // Tick 3, its phase, is skipped: seen at tick 4.
    app.insert_resource(Tick(4));
    system.run((), app.world_mut()).unwrap();
    assert_eq!(pending(&app), [(1, 5)]);
}

/// A save carries the movement modes in effect (`MoveState`), flying and
/// noclipping, never the input's wishes.
#[test]
fn a_snapshot_carries_the_modes_in_effect() {
    let input = PlayerInput(MoveInput {
        yaw: 9,
        buttons: 0,
        fly_speed: 0,
        modes: 0,
        pitch: 0,
    });
    let state = MoveState {
        prev_buttons: MoveInput::FLY,
        prev_modes: MoveInput::NOCLIP,
        ..MoveState::default()
    };
    let elsewhere = InRealm(RealmId::new(7).unwrap());
    let saved = snapshot((&elsewhere, &SimPos(feet(3))), &input, &state);
    assert!(saved.flying && saved.noclip);
    assert_eq!(saved.realm, RealmId::new(7).unwrap(), "where it stands");
    assert_eq!(saved.yaw, 9);
    let walking = snapshot(
        (&elsewhere, &SimPos(feet(3))),
        &input,
        &MoveState::default(),
    );
    assert!(!walking.flying && !walking.noclip);
}

/// What is left of its cooldowns goes with it, where it stands or not.
#[test]
fn a_leaving_player_is_saved_with_what_it_waits_for() {
    let mut app = app();
    let player = spawn(&mut app, 3, 0);
    let rows = vec![game_persistence::StoredCooldown {
        name: "a:horn".to_owned(),
        left: 20,
        lasts: 30,
    }];
    let waits = Cooldowns::entering(rows, Tick(0));
    app.world_mut().entity_mut(player).insert(waits);
    app.insert_resource(Tick(5));
    app.world_mut().despawn(player);
    let saved = app.world().resource::<ChunkSaves>().pending_cooldowns();
    assert_eq!((saved.len(), saved[0].player.get()), (1, 3));
    let held = &saved[0].cooldowns[0];
    assert_eq!((held.left, held.lasts), (15, 30));
}
