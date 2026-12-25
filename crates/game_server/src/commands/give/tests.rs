//! `/give` headless: who may run it, how an item is named, what it answers.

use bevy::prelude::*;
use game_persistence::{IdentityKey, IdentityProvider, PlayerSession, StoredGrants};
use game_protocol::{CommandFailure, CommandOutcome, PlayerId, ReplyText};
use game_sim::Items;
use lightyear::prelude::{ControlledBy, Lifetime};

use super::super::{Issuer, Rights, ServerRights, plugin, run, run_as};
use crate::inventory::{Inventory, InventoryLimits, ItemIds};
use crate::session::{LinkIdentity, SessionPlayer, Sessions};
use crate::world::ChunkSaves;

const PICK: &str = "mossholm_survival:wooden_pickaxe";

/// A server app with the shipped items; `cheats` is the world's `allow_cheats`.
fn server_app(cheats: bool) -> App {
    let mut app = App::new();
    app.add_plugins(plugin)
        .init_resource::<ChunkSaves>()
        .init_resource::<Sessions>()
        .init_resource::<InventoryLimits>()
        .insert_resource(ItemIds::default())
        .insert_resource(Items(game_content::test_support::shipped().items));
    app.world_mut()
        .resource_mut::<ServerRights>()
        .cheats_allowed = cheats;
    app
}

/// Player 1 online through a link of `identity`: the link and the player.
fn online(app: &mut App, identity: IdentityKey) -> (Entity, Entity) {
    let player_id = PlayerId::new(1).unwrap();
    let rights = app.world().resource::<ServerRights>().rights_with(
        identity.provider(),
        &StoredGrants::default(),
        0,
    );
    let link = app
        .world_mut()
        .spawn((rights, LinkIdentity(identity.clone())))
        .id();
    let player = app
        .world_mut()
        .spawn((
            SessionPlayer {
                player: player_id,
                session: PlayerSession::FIRST,
            },
            ControlledBy {
                owner: link,
                lifetime: Lifetime::SessionBased,
            },
            Inventory::default(),
        ))
        .id();
    let mut sessions = app.world_mut().resource_mut::<Sessions>();
    sessions.mark_online(player_id, player);
    sessions.mark_known(identity, player_id);
    (link, player)
}

fn command(app: &mut App, link: Entity, line: &str) -> CommandOutcome {
    let rights = app.world().get::<Rights>(link).unwrap().clone();
    run(app.world_mut(), link, &rights, line, 256)
}

fn done(args: &[&str]) -> CommandOutcome {
    CommandOutcome::Done(ReplyText::new("mossholm.give.done", args))
}

fn refused_with(outcome: &CommandOutcome, key: &str) -> bool {
    matches!(
        outcome,
        CommandOutcome::Failed { failure: CommandFailure::Refused(text), .. }
            if text.key.as_str() == key
    )
}

fn count(app: &App, player: Entity) -> u32 {
    app.world()
        .get::<Inventory>(player)
        .unwrap()
        .iter()
        .map(|(_, stack)| u32::from(stack.quantity.get()))
        .sum()
}

#[test]
fn the_owner_gives_itself_items_by_their_full_name_or_its_end() {
    let mut app = server_app(true);
    let (host, player) = online(&mut app, IdentityKey::local_host());
    assert_eq!(
        command(&mut app, host, "give wooden_pickaxe"),
        done(&[PICK, "1"])
    );
    let line = format!("give {PICK} 3");
    assert_eq!(command(&mut app, host, &line), done(&[PICK, "3"]));
    assert_eq!(count(&app, player), 4);

    let outcome = command(&mut app, host, "give no_such_thing");
    assert!(
        refused_with(&outcome, "mossholm.give.unknown"),
        "{outcome:?}"
    );
    assert_eq!(count(&app, player), 4);
}

#[test]
fn giving_is_a_cheat_the_default_role_does_not_hold() {
    for (cheats, identity) in [
        (true, IdentityKey::dev_client(1)),
        (false, IdentityKey::local_host()),
    ] {
        let mut app = server_app(cheats);
        let (link, player) = online(&mut app, identity);
        let outcome = command(&mut app, link, "give wooden_pickaxe");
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
        assert_eq!(count(&app, player), 0);
    }
}

#[test]
fn the_console_holds_nothing_to_give_to() {
    let mut app = server_app(true);
    let rights = app
        .world()
        .resource::<ServerRights>()
        .rights_of(IdentityProvider::LocalHost);
    let outcome = run_as(
        app.world_mut(),
        Issuer::Console,
        &rights,
        "give wooden_pickaxe",
        256,
    );
    assert!(
        refused_with(&outcome, "mossholm.give.no_player"),
        "{outcome:?}"
    );
}
