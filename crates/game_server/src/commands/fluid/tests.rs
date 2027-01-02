//! `/pour` and `/drain` headless: who may, which names are fluids, and what the edit systems
//! are asked to write.

use crate::realm::{MainState as _, RealmBlocks};
use game_persistence::{IdentityKey, PlayerSession, StoredGrants};
use game_protocol::{CommandFailure, CommandOutcome, PlayerId, ReplyText};
use game_sim::VoxelWorld;
use game_voxel::ChunkStorage;
use lightyear::prelude::{ControlledBy, Lifetime};

use super::super::{Rights, ServerRights, plugin, run};
use super::*;
use crate::session::{LinkIdentity, SessionPlayer, Sessions};
use crate::world::ChunkSaves;

/// The owner standing in cell (1, 2, 1) of a loaded chunk of air, stone at (2, 2, 1).
fn owner_app(cheats: bool) -> (App, Entity) {
    let registry = game_content::test_support::shipped_registry();
    let stone = registry.id_of("mossholm_survival:stone").unwrap();
    let mut voxels = VoxelWorld::default();
    let cell = BlockPos::new(2, 2, 1);
    voxels.insert_chunk(
        cell.chunk(),
        ChunkStorage::from_fn(|at| {
            if cell.chunk().block(at) == cell {
                stone
            } else {
                BlockId::AIR
            }
        }),
    );
    let mut app = App::new();
    app.add_plugins(plugin)
        .init_resource::<ChunkSaves>()
        .init_resource::<Sessions>()
        .init_main::<BlockUpdates>()
        .insert_resource(Blocks(registry))
        .insert_main(RealmBlocks(voxels));
    app.world_mut()
        .resource_mut::<ServerRights>()
        .cheats_allowed = cheats;
    let identity = IdentityKey::local_host();
    let link = join(&mut app, 1, identity);
    (app, link)
}

fn join(app: &mut App, raw: u32, identity: IdentityKey) -> Entity {
    let player = PlayerId::new(raw).unwrap();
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
            SimPos(game_voxel::SubBlockPos::from_block(BlockPos::new(1, 2, 1))),
        ))
        .id();
    let mut sessions = app.world_mut().resource_mut::<Sessions>();
    sessions.mark_online(player, entity);
    sessions.mark_known(identity, player);
    link
}

fn command(app: &mut App, link: Entity, line: &str) -> CommandOutcome {
    let rights = app.world().get::<Rights>(link).unwrap().clone();
    run(app.world_mut(), link, &rights, line, 256)
}

fn refused_with(outcome: &CommandOutcome, key: &str) -> bool {
    matches!(
        outcome,
        CommandOutcome::Failed { failure: CommandFailure::Refused(text), .. }
            if text.key.as_str() == key
    )
}

fn unknown(outcome: &CommandOutcome) -> bool {
    matches!(
        outcome,
        CommandOutcome::Failed {
            failure: CommandFailure::UnknownCommand,
            ..
        }
    )
}

fn asked(app: &App) -> usize {
    app.world()
        .main_state::<BlockUpdates>()
        .unwrap()
        .flow
        .writes()
}

#[test]
fn a_fluid_is_poured_by_its_name_or_the_end_of_it() {
    let (mut app, owner) = owner_app(true);
    for name in ["water", "mossholm_survival:lava"] {
        assert_eq!(
            command(&mut app, owner, &format!("pour {name}")),
            CommandOutcome::Done(ReplyText::new("mossholm.fluid.poured", &[name]))
        );
    }
    let before = asked(&app);
    assert!(before > 0);
    for name in ["stone", "nothing", "survival:water"] {
        let outcome = command(&mut app, owner, &format!("pour {name}"));
        assert!(refused_with(&outcome, "mossholm.fluid.unknown"), "{name}");
    }
    assert_eq!(asked(&app), before);
}

/// Only cells that hold fluid are asked for, within the radius.
#[test]
fn a_drain_empties_what_is_near() {
    let (mut app, owner) = owner_app(true);
    let source = source_named(app.world().resource::<Blocks>(), "water").unwrap();
    let mut world = app.world_mut().main_state_mut::<RealmBlocks>().unwrap();
    for at in [
        BlockPos::new(1, 2, 1),
        BlockPos::new(1, 2, 3),
        BlockPos::new(1, 2, 12),
    ] {
        world.set_fluid(at, source).unwrap();
    }
    for (line, cells) in [("drain", "1"), ("drain 2", "2")] {
        assert_eq!(
            command(&mut app, owner, line),
            CommandOutcome::Done(ReplyText::new("mossholm.fluid.drained", &[cells]))
        );
    }
    assert!(!matches!(
        command(&mut app, owner, "drain 9"),
        CommandOutcome::Done(_)
    ));
}

/// No fluid goes into a full block or a chunk that is not loaded, nor past what may wait.
#[test]
fn nothing_is_poured_where_no_fluid_fits() {
    let (mut app, owner) = owner_app(true);
    for cell in [BlockPos::new(2, 2, 1), BlockPos::new(500, 2, 1)] {
        let feet = game_voxel::SubBlockPos::from_block(cell);
        let mut players = app.world_mut().query::<&mut SimPos>();
        players.single_mut(app.world_mut()).unwrap().0 = feet;
        let outcome = command(&mut app, owner, "pour water");
        assert!(refused_with(&outcome, "mossholm.fluid.no_room"), "{cell:?}");
    }
    assert_eq!(asked(&app), 0);
}

/// Failed before: the player was looked up by the identity alone, so a second link of an online
/// identity, which was given no player (INV-28), poured and drained where the first one stands.
#[test]
fn a_second_link_of_an_online_identity_pours_nothing() {
    let (mut app, owner) = owner_app(true);
    let rights = app.world().get::<Rights>(owner).unwrap().clone();
    let second = app
        .world_mut()
        .spawn((rights, LinkIdentity(IdentityKey::local_host())))
        .id();
    for line in ["pour water", "drain"] {
        let outcome = command(&mut app, second, line);
        assert!(
            refused_with(&outcome, "mossholm.fluid.no_player"),
            "{outcome:?}"
        );
    }
    assert_eq!(asked(&app), 0);
}

#[test]
fn nobody_without_the_capability_nor_where_cheats_are_forbidden() {
    let (mut app, _) = owner_app(true);
    let guest = join(&mut app, 2, IdentityKey::dev_client(2));
    assert!(unknown(&command(&mut app, guest, "pour water")));
    assert!(unknown(&command(&mut app, guest, "drain")));
    let (mut app, owner) = owner_app(false);
    assert!(unknown(&command(&mut app, owner, "pour water")));
    assert_eq!(asked(&app), 0);
}
