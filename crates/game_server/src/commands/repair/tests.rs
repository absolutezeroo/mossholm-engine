//! `/repair` headless: who may run it, what it mends, what it answers.

use std::num::NonZeroU16;

use bevy::prelude::*;
use game_persistence::{IdentityKey, IdentityProvider, PlayerSession, StoredGrants, StoredStack};
use game_protocol::{CommandFailure, CommandOutcome, ItemId, PlayerId, ReplyText};
use game_sim::Items;
use lightyear::prelude::{ControlledBy, Lifetime};

use super::super::{Issuer, Rights, ServerRights, plugin, run, run_as};
use crate::inventory::{Inventory, InventoryLimits, ItemIds, SelectedSlot};
use crate::session::{LinkIdentity, SessionPlayer, Sessions};
use crate::world::ChunkSaves;

const PICK: &str = "mossholm_survival:wooden_pickaxe";
const BLOCK: &str = "mossholm_survival:stone";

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
            SelectedSlot(0),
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
    CommandOutcome::Done(ReplyText::new("mossholm.repair.done", args))
}

fn refused_with(outcome: &CommandOutcome, key: &str) -> bool {
    matches!(
        outcome,
        CommandOutcome::Failed { failure: CommandFailure::Refused(text), .. }
            if text.key.as_str() == key
    )
}

/// Puts one `name` of `wear` uses taken, with data, in the hand.
fn hold(app: &mut App, player: Entity, name: &str, wear: u16) {
    *app.world_mut().get_mut::<Inventory>(player).unwrap() =
        Inventory::from_stored(vec![StoredStack {
            item: ItemId::new(1).unwrap(),
            name: name.to_owned(),
            quantity: NonZeroU16::MIN,
            slot: 0,
            wear,
            data: Some(vec![7].into()),
            inside: Vec::new(),
        }]);
}

fn uses() -> u16 {
    let items = game_content::test_support::shipped().items;
    items
        .get(items.id_of(PICK).unwrap())
        .unwrap()
        .uses()
        .unwrap()
}

#[test]
fn the_item_in_the_hand_is_mended_and_stays_the_same() {
    let mut app = server_app(true);
    let (host, player) = online(&mut app, IdentityKey::local_host());
    let uses = uses();
    // Worn out, then a quarter given back, then all.
    hold(&mut app, player, PICK, uses);
    let quarter = uses.div_ceil(4);
    let outcome = command(&mut app, host, "repair 25");
    assert_eq!(outcome, done(&[PICK, &quarter.to_string()]));
    let outcome = command(&mut app, host, "repair");
    assert_eq!(outcome, done(&[PICK, &uses.to_string()]));
    let held = app
        .world()
        .get::<Inventory>(player)
        .unwrap()
        .get(0)
        .unwrap();
    assert_eq!((held.item, held.wear), (ItemId::new(1).unwrap(), 0));
    assert_eq!(held.data.as_ref().unwrap().bytes(), [7]);
}

#[test]
fn what_cannot_be_mended_is_told() {
    let mut app = server_app(true);
    let (host, player) = online(&mut app, IdentityKey::local_host());
    let told = |app: &mut App, key: &str| {
        let outcome = command(app, host, "repair");
        assert!(refused_with(&outcome, key), "{outcome:?}");
    };
    told(&mut app, "mossholm.repair.nothing");
    hold(&mut app, player, BLOCK, 0);
    told(&mut app, "mossholm.repair.never_wears");
    hold(&mut app, player, PICK, 0);
    told(&mut app, "mossholm.repair.whole");
}

#[test]
fn mending_is_a_cheat_the_default_role_does_not_hold() {
    for (cheats, identity) in [
        (true, IdentityKey::dev_client(1)),
        (false, IdentityKey::local_host()),
    ] {
        let mut app = server_app(cheats);
        let (link, player) = online(&mut app, identity);
        hold(&mut app, player, PICK, 3);
        let outcome = command(&mut app, link, "repair");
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
        let held = app
            .world()
            .get::<Inventory>(player)
            .unwrap()
            .get(0)
            .unwrap();
        assert_eq!(held.wear, 3);
    }
}

#[test]
fn the_console_has_nothing_in_its_hand() {
    let mut app = server_app(true);
    let rights = app
        .world()
        .resource::<ServerRights>()
        .rights_of(IdentityProvider::LocalHost);
    let outcome = run_as(app.world_mut(), Issuer::Console, &rights, "repair", 256);
    assert!(
        refused_with(&outcome, "mossholm.repair.no_player"),
        "{outcome:?}"
    );
}
