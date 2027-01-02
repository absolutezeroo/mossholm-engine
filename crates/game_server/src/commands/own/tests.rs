//! Each command that acts on whoever typed it, typed by the player's own link and by a second link of the same identity.

use crate::realm::{MainState as _, RealmBlocks};
use bevy::prelude::*;
use game_persistence::{IdentityKey, PlayerSession};
use game_protocol::{CommandFailure, CommandOutcome, MoveInput, PlayerId};
use game_sim::{Blocks, Items, PlayerInput, SimPos};
use game_voxel::{BlockPos, SubBlockPos};

use super::super::status::tests::owner_app;
use super::super::{Rights, run};
use crate::creatures::tests::{Shipped, field, shipped};
use crate::creatures::{CreatureLimits, Creatures};
use crate::effects::{ParticlesAsked, SoundsAsked};
use crate::inventory::{Inventory, InventoryLimits, ItemIds, SelectedSlot};
use crate::mechanisms::{BlockUpdates, trace::MechanismTrace};
use crate::session::{LinkIdentity, SessionPlayer};

/// Every command that reads [`OwnPlayer`](super::OwnPlayer), on a thing that is there. A new one is added here.
const COMMANDS: [&str; 20] = [
    "apart",
    "body",
    "creature cow",
    "creature_region cow",
    "creature_remove 9",
    "drain",
    "gauge life 7",
    "give wooden_pickaxe",
    "harm burn",
    "improve keen",
    "mode",
    "noclip on",
    "particle a:b",
    "pour water",
    "repair",
    "sound a:b",
    "status slowness",
    "vitals",
    "why",
    "why 1 2 3",
];

/// The owner in an open field, with all that any of [`COMMANDS`] reads: its link and its player.
fn playing() -> (App, Entity, Entity) {
    let (mut app, link, player) = owner_app();
    let Shipped {
        blocks,
        items,
        bodies,
        kinds,
        ..
    } = shipped();
    let body = bodies.players();
    app.init_main::<BlockUpdates>()
        .init_resource::<CreatureLimits>()
        .init_main::<Creatures>()
        .init_resource::<InventoryLimits>()
        .init_main::<MechanismTrace>()
        .init_resource::<ParticlesAsked>()
        .init_resource::<SoundsAsked>()
        .insert_resource(ItemIds::default())
        .insert_main(RealmBlocks(field()))
        .insert_resource(Blocks(blocks))
        .insert_resource(Items(items))
        .insert_resource(bodies)
        .insert_resource(kinds);
    app.world_mut().entity_mut(player).insert((
        SessionPlayer {
            player: PlayerId::new(1).unwrap(),
            session: PlayerSession::FIRST,
        },
        SimPos(SubBlockPos::from_block(BlockPos::new(0, 0, 0))),
        body,
        Inventory::default(),
        SelectedSlot(0),
        PlayerInput(MoveInput::default()),
    ));
    (app, link, player)
}

/// Whether `link` is told that it has no player. A command that could not run at all fails the test.
#[track_caller]
fn has_no_player(app: &mut App, link: Entity, line: &str) -> bool {
    let rights = app.world().get::<Rights>(link).unwrap().clone();
    match run(app.world_mut(), link, &rights, line, 256) {
        CommandOutcome::Done(_) => false,
        CommandOutcome::Failed {
            failure: CommandFailure::Refused(why),
            ..
        } => {
            let key = why.key.as_str();
            assert_ne!(key, "mossholm.command.failed", "{line}");
            key.ends_with(".no_player")
        }
        CommandOutcome::Failed { failure, .. } => panic!("{line}: {failure:?}"),
    }
}

/// INV-28: a second link of an identity that is online was given no player, and no command lets it act on the first one's.
#[test]
fn a_second_link_of_an_online_identity_acts_with_no_command() {
    let (mut app, link, player) = playing();
    let rights = app.world().get::<Rights>(link).unwrap().clone();
    let second = (rights, LinkIdentity(IdentityKey::local_host()));
    let second = app.world_mut().spawn(second).id();
    for line in COMMANDS {
        assert!(has_no_player(&mut app, second, line), "{line}");
    }
    let world = app.world();
    assert_eq!(world.get::<Inventory>(player).unwrap().iter().count(), 0);
    assert_eq!(world.main_state::<BlockUpdates>().unwrap().flow.writes(), 0);
    assert_eq!(world.main_state::<Creatures>().unwrap().counts().0, 0);
    // It is the second link that was refused, not what was asked.
    for line in COMMANDS {
        assert!(!has_no_player(&mut app, link, line), "{line}");
    }
}
