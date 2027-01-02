//! `/body` headless: who may, which names are bodies, and that a body is only taken where it fits.

use crate::realm::{MainState as _, RealmBlocks};
use game_content::bodies::{Body, PackBodies};
use game_persistence::{IdentityKey, PlayerSession, StoredGrants};
use game_protocol::{CommandFailure, CommandOutcome, PlayerId};
use game_sim::VoxelWorld;
use game_sim::{BodyId, Posture, Tick};
use game_voxel::{BlockId, BlockPos, ChunkStorage, SUB_BLOCK_UNITS as U, SubBlockPos};
use lightyear::prelude::{ControlledBy, Lifetime};

use super::super::{Issuer, Rights, ServerRights, plugin, run, run_as};
use super::*;
use crate::session::{LinkIdentity, SessionPlayer, Sessions};
use crate::world::ChunkSaves;

/// Players have `a:small`; `a:tall` needs two and a half blocks, or one and a half sneaking when
/// `folds`.
fn bodies(folds: bool) -> Bodies {
    let sized = |height| Body {
        height: Some(height),
        eyes: Some(height - U / 4),
        ..Body::default()
    };
    let mut tall = sized(5 * U / 2);
    if folds {
        tall.postures.sneaking = Some(game_content::bodies::BodyPosture {
            height: Some(3 * U / 2),
            eyes: Some(U),
            ..Default::default()
        });
    }
    let list = vec![
        ("a:small".to_owned(), sized(U)),
        ("a:tall".to_owned(), tall),
    ];
    Bodies::of_packs(&PackBodies::new(list, Some(0)).unwrap()).unwrap()
}

/// The owner standing on y = 2, under a ceiling whose lowest cell is at `ceiling`.
fn owner_app(cheats: bool, ceiling: i32, bodies: Bodies) -> (App, Entity, Entity) {
    let registry = game_content::test_support::shipped_registry();
    let stone = registry.id_of("mossholm_survival:stone").unwrap();
    let feet = SubBlockPos::new(3 * U / 2, 2 * U, 3 * U / 2);
    let chunk = BlockPos::new(1, 2, 1).chunk();
    let mut voxels = VoxelWorld::default();
    voxels.insert_chunk(
        chunk,
        ChunkStorage::from_fn(|at| {
            if chunk.block(at).y >= ceiling {
                stone
            } else {
                BlockId::AIR
            }
        }),
    );
    let mut app = App::new();
    let state = bodies.players();
    app.add_plugins(plugin)
        .init_resource::<ChunkSaves>()
        .init_resource::<Sessions>()
        .init_main::<crate::mechanisms::BlockUpdates>()
        .init_main::<crate::mechanisms::trace::MechanismTrace>()
        .insert_resource(bodies)
        .insert_resource(Blocks(registry))
        .insert_main(RealmBlocks(voxels));
    app.world_mut()
        .resource_mut::<ServerRights>()
        .cheats_allowed = cheats;
    let identity = IdentityKey::local_host();
    let player = PlayerId::new(1).unwrap();
    let rights = app.world().resource::<ServerRights>().rights_with(
        identity.provider(),
        &StoredGrants::default(),
        0,
    );
    let link = app
        .world_mut()
        .spawn((rights, LinkIdentity(identity.clone())))
        .id();
    let entity = app
        .world_mut()
        .spawn((
            SessionPlayer {
                player,
                session: PlayerSession::FIRST,
            },
            ControlledBy {
                owner: link,
                lifetime: Lifetime::SessionBased,
            },
            SimPos(feet),
            state,
        ))
        .id();
    let mut sessions = app.world_mut().resource_mut::<Sessions>();
    sessions.mark_online(player, entity);
    sessions.mark_known(identity, player);
    (app, link, entity)
}

fn command(app: &mut App, link: Entity, line: &str) -> CommandOutcome {
    let rights = app.world().get::<Rights>(link).unwrap().clone();
    run(app.world_mut(), link, &rights, line, 256)
}

fn done(key: &str, args: &[&str]) -> CommandOutcome {
    CommandOutcome::Done(ReplyText::new(key, args))
}

fn refused_with(outcome: &CommandOutcome, key: &str) -> bool {
    matches!(
        outcome,
        CommandOutcome::Failed { failure: CommandFailure::Refused(text), .. }
            if text.key.as_str() == key
    )
}

fn held(app: &App, player: Entity) -> BodyState {
    *app.world().get::<BodyState>(player).unwrap()
}

#[test]
fn a_body_is_taken_by_name_and_the_players_own_comes_back() {
    let (mut app, link, player) = owner_app(true, 10, bodies(false));
    for name in ["tall", "a:tall"] {
        assert_eq!(
            command(&mut app, link, &format!("body {name}")),
            done("mossholm.body.taken", &[name])
        );
        assert_eq!(held(&app, player).body, BodyId(2));
    }
    assert_eq!(
        command(&mut app, link, "body"),
        done("mossholm.body.players", &[])
    );
    assert_eq!(held(&app, player).body, BodyId(1));
    let outcome = command(&mut app, link, "body nobody");
    assert!(
        refused_with(&outcome, "mossholm.body.unknown"),
        "{outcome:?}"
    );
}

/// Never into a wall, which it could then walk through: taken low where a posture of it fits, else
/// not at all.
#[test]
fn a_body_is_only_taken_where_it_fits() {
    let (mut app, link, player) = owner_app(true, 4, bodies(false));
    let before = held(&app, player);
    let outcome = command(&mut app, link, "body tall");
    assert!(
        refused_with(&outcome, "mossholm.body.no_room"),
        "{outcome:?}"
    );
    assert_eq!(held(&app, player), before);

    let (mut app, link, player) = owner_app(true, 4, bodies(true));
    let _ = command(&mut app, link, "body tall");
    assert_eq!(
        held(&app, player),
        BodyState {
            body: BodyId(2),
            posture: Posture::Sneaking
        }
    );
}

#[test]
fn a_player_still_being_placed_keeps_its_body() {
    let (mut app, link, player) = owner_app(true, 10, bodies(false));
    app.world_mut()
        .entity_mut(player)
        .insert(Placing::at_spawn(Tick(0)));
    let outcome = command(&mut app, link, "body tall");
    assert!(
        refused_with(&outcome, "mossholm.body.no_room"),
        "{outcome:?}"
    );
}

/// A cheat: nobody has it where the world forbids them, the owner included.
#[test]
fn a_world_without_cheats_knows_no_such_command() {
    let (mut app, link, player) = owner_app(false, 10, bodies(false));
    let outcome = command(&mut app, link, "body tall");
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
    assert_eq!(held(&app, player).body, BodyId(1));
}

/// The players' own is refused where it does not fit too: only a smaller one stands there.
#[test]
fn the_players_body_is_not_taken_back_where_it_does_not_fit() {
    let list = vec![
        ("a:big".to_owned(), Body::default()),
        (
            "a:small".to_owned(),
            Body {
                height: Some(U),
                eyes: Some(U / 2),
                ..Body::default()
            },
        ),
    ];
    let bodies = Bodies::of_packs(&PackBodies::new(list, Some(0)).unwrap()).unwrap();
    let small = BodyState {
        body: BodyId(2),
        ..BodyState::default()
    };
    let (mut app, link, player) = owner_app(true, 3, bodies);
    app.world_mut().entity_mut(player).insert(small);
    let outcome = command(&mut app, link, "body");
    assert!(
        refused_with(&outcome, "mossholm.body.no_room"),
        "{outcome:?}"
    );
    assert_eq!(held(&app, player), small);
}

/// A box reaching into a chunk not loaded is refused: a player there could not move.
#[test]
fn a_body_reaching_an_unloaded_chunk_is_not_taken() {
    let (mut app, link, player) = owner_app(true, 32, bodies(false));
    let near_the_top = SubBlockPos::new(3 * U / 2, 30 * U, 3 * U / 2);
    app.world_mut().get_mut::<SimPos>(player).unwrap().0 = near_the_top;
    let outcome = command(&mut app, link, "body tall");
    assert!(
        refused_with(&outcome, "mossholm.body.no_room"),
        "{outcome:?}"
    );
}

#[test]
fn the_console_and_a_link_without_a_player_have_no_body() {
    let (mut app, link, player) = owner_app(true, 10, bodies(false));
    let rights = app.world().get::<Rights>(link).unwrap().clone();
    let outcome = run_as(app.world_mut(), Issuer::Console, &rights, "body tall", 256);
    assert!(
        refused_with(&outcome, "mossholm.body.no_player"),
        "{outcome:?}"
    );
    app.world_mut().entity_mut(player).despawn();
    let outcome = command(&mut app, link, "body tall");
    assert!(
        refused_with(&outcome, "mossholm.body.no_player"),
        "{outcome:?}"
    );
}
