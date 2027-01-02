//! `/why` headless: who may, which block it is about, and that its answer fits a reply.

use crate::realm::{MainState as _, RealmBlocks};
use game_persistence::{IdentityKey, IdentityProvider, PlayerSession, StoredGrants};
use game_protocol::{CommandFailure, CommandOutcome, PlayerId};
use game_sim::{Blocks, Tick};
use game_voxel::{ChunkPos, ChunkStorage, SubBlockPos};
use lightyear::prelude::{ControlledBy, Lifetime};

use super::super::{Issuer, Rights, ServerRights, plugin, run, run_as};
use super::*;
use crate::edit::test_game::{Game, at};
use crate::session::{LinkIdentity, Sessions};
use crate::world::{ChunkSaves, ServerSky, WorldClock};

const BLOCKS: [(&str, &str); 2] = [
    ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
    ("rock.ron", "(color: (1, 1, 1))"),
];

/// The cell the player stands in, and the one its eyes are level with, two blocks before it.
const FEET: BlockPos = BlockPos::new(8, 8, 8);
const AIMED: BlockPos = BlockPos::new(8, 9, 6);

/// A world with one rock, at [`AIMED`], and its owner at [`FEET`], who looks to the north.
fn owner_app() -> (App, Entity, Entity) {
    let mut game = Game::of(&BLOCKS);
    game.load(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    game.set(AIMED, "rock");
    let mut app = App::new();
    app.add_plugins(plugin)
        .init_resource::<ChunkSaves>()
        .init_resource::<Sessions>()
        .init_resource::<WorldClock>()
        .init_resource::<Bodies>()
        .insert_main(RealmBlocks(game.world))
        .insert_resource(Blocks(game.registry))
        .insert_main(game.updates)
        .insert_main(game.trace)
        .insert_resource(Tick(game.now));
    let identity = IdentityKey::local_host();
    let player = PlayerId::new(1).unwrap();
    let rights = app.world().resource::<ServerRights>().rights_with(
        identity.provider(),
        &StoredGrants::default(),
        0,
    );
    let world = app.world_mut();
    let link = world.spawn((rights, LinkIdentity(identity.clone()))).id();
    let mut feet = SubBlockPos::from_block(FEET);
    feet.x += SUB_BLOCK_UNITS / 2;
    feet.z += SUB_BLOCK_UNITS / 2;
    let session = SessionPlayer {
        player,
        session: PlayerSession::FIRST,
    };
    let owner = ControlledBy {
        owner: link,
        lifetime: Lifetime::SessionBased,
    };
    let input = PlayerInput(MoveInput::default());
    let entity = world.spawn((SimPos(feet), owner, session, input)).id();
    let mut sessions = world.resource_mut::<Sessions>();
    sessions.mark_online(player, entity);
    sessions.mark_known(identity, player);
    (app, link, entity)
}

fn command(app: &mut App, link: Entity, line: &str) -> CommandOutcome {
    let rights = app.world().get::<Rights>(link).unwrap().clone();
    run(app.world_mut(), link, &rights, line, 256)
}

/// What the command said, its pieces together.
#[track_caller]
fn said(outcome: &CommandOutcome) -> String {
    let CommandOutcome::Done(text) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(text.key.as_str(), "mossholm.why.said");
    assert_eq!(
        text.args.as_slice().len(),
        MAX_REPLY_ARGS,
        "one for each place of the text"
    );
    text.args
        .as_slice()
        .iter()
        .map(|piece| piece.as_str())
        .collect()
}

#[track_caller]
fn refused(outcome: &CommandOutcome, why: &str) {
    let CommandOutcome::Failed {
        failure: CommandFailure::Refused(text),
        ..
    } = outcome
    else {
        panic!("{outcome:?}");
    };
    assert_eq!(text.key.as_str(), format!("mossholm.why.{why}"));
}

#[test]
fn the_block_aimed_at_or_named_is_told_of() {
    let (mut app, link, player) = owner_app();
    let expected = "mossholm:rock at 8 9 6; nothing happened here since it is watched";
    assert_eq!(said(&command(&mut app, link, "why")), expected);
    assert_eq!(said(&command(&mut app, link, "why 8 9 6")), expected);
    // It looks the other way: nothing there.
    let input = MoveInput {
        yaw: 1 << 15,
        ..MoveInput::default()
    };
    app.world_mut()
        .entity_mut(player)
        .insert(PlayerInput(input));
    refused(&command(&mut app, link, "why"), "nothing");
    refused(&command(&mut app, link, "why 8 9"), "place");
    refused(&command(&mut app, link, "why 8 9000 6"), "not_loaded");
}

/// The light that spawns and deeds are judged by, where the world knows its sky: noon without a day, and nothing over
/// the rock.
#[test]
fn the_light_for_creatures_is_told_last() {
    let (mut app, link, _) = owner_app();
    app.init_main::<ServerSky>();
    let said = said(&command(&mut app, link, "why 8 9 6"));
    assert!(
        said.ends_with("; light for creatures at 8 10 6: 15"),
        "{said}"
    );
}

#[test]
fn the_console_names_the_place() {
    let (mut app, _, _) = owner_app();
    let rights = app
        .world()
        .resource::<ServerRights>()
        .rights_of(IdentityProvider::LocalHost);
    let world = app.world_mut();
    refused(
        &run_as(world, Issuer::Console, &rights, "why", 256),
        "no_player",
    );
    let there = run_as(world, Issuer::Console, &rights, "why 8 9 6", 256);
    assert!(said(&there).starts_with("mossholm:rock at 8 9 6"));
}

#[test]
fn nobody_without_the_capability_learns_of_it() {
    let (mut app, link, _) = owner_app();
    let rights = app
        .world()
        .resource::<ServerRights>()
        .rights_of(IdentityProvider::LanDevice);
    let outcome = run(app.world_mut(), link, &rights, "why 8 9 6", 256);
    assert!(
        matches!(
            outcome,
            CommandOutcome::Failed {
                failure: CommandFailure::UnknownCommand,
                ..
            }
        ),
        "{outcome:?}"
    );
    assert_eq!(
        app.world()
            .main_state::<MechanismTrace>()
            .unwrap()
            .entries(Watcher::Player(PlayerId::new(1).unwrap()))
            .count(),
        0
    );
}

#[test]
fn a_fifth_is_told_to_wait() {
    let (mut app, link, _) = owner_app();
    let mut trace = app.world_mut().main_state_mut::<MechanismTrace>().unwrap();
    for id in 2..=5 {
        let who = Watcher::Player(PlayerId::new(id).unwrap());
        assert!(trace.watch(who, at(0, 0, 0), 0));
    }
    refused(&command(&mut app, link, "why"), "too_many");
}

/// One who leaves gives their place to another.
#[test]
fn a_player_who_leaves_watches_no_more() {
    let (mut app, link, player) = owner_app();
    let who = Watcher::Player(PlayerId::new(1).unwrap());
    said(&command(&mut app, link, "why"));
    let mut trace = app.world_mut().main_state_mut::<MechanismTrace>().unwrap();
    for id in 2..=4 {
        let other = Watcher::Player(PlayerId::new(id).unwrap());
        assert!(trace.watch(other, AIMED, 0));
    }
    assert!(!trace.watch(Watcher::Host, AIMED, 0), "four watch");
    assert!(trace.watch(who, AIMED, 0));
    app.world_mut().despawn(player);
    let mut trace = app.world_mut().main_state_mut::<MechanismTrace>().unwrap();
    assert!(trace.watch(Watcher::Host, AIMED, 0));
}

#[test]
fn a_long_answer_is_cut_and_says_so() {
    let most = MAX_REPLY_ARGS * MAX_REPLY_ARG_BYTES;
    for text in [String::new(), "a".repeat(500), "a".repeat(most)] {
        let cut = pieces(&text);
        assert_eq!(cut.len(), MAX_REPLY_ARGS);
        assert_eq!(cut.concat(), text);
    }
    // The last two fill no argument to its last byte, or do.
    let odd = format!("a{}", "é".repeat(most));
    for text in ["a".repeat(most + 1), "é".repeat(most), odd] {
        let cut = pieces(&text);
        assert_eq!(cut.len(), MAX_REPLY_ARGS);
        assert!(cut.iter().all(|piece| piece.len() <= MAX_REPLY_ARG_BYTES));
        assert!(cut.concat().ends_with("..."));
        assert!(text.starts_with(cut.concat().trim_end_matches('.')));
    }
}

#[test]
fn a_look_follows_the_input() {
    let towards = |yaw, pitch| {
        let input = MoveInput {
            yaw,
            pitch,
            ..MoveInput::default()
        };
        look(input).map(|axis| (axis * 100.0).round() as i32)
    };
    assert_eq!(towards(0, 0), [0, 0, -100]);
    // A quarter turn counter-clockwise.
    assert_eq!(towards(1 << 14, 0), [-100, 0, 0]);
    assert_eq!(towards(0, 127)[1], 100);
    assert_eq!(towards(0, -128)[1], -100);
}
