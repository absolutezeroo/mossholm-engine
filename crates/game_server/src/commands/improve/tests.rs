//! `/improve` headless: who may run it, what it puts on and takes away, what it answers.

use std::num::NonZeroU16;

use bevy::prelude::*;
use game_persistence::{IdentityKey, IdentityProvider, PlayerSession, StoredGrants, StoredStack};
use game_protocol::{CommandFailure, CommandOutcome, ItemId, PlayerId, ReplyText};
use game_sim::Items;
use lightyear::prelude::{ControlledBy, Lifetime};

use super::super::{Issuer, Rights, ServerRights, plugin, run, run_as};
use crate::inventory::{Inventory, InventoryLimits, ItemIds, SelectedSlot, improving, kept};
use crate::session::{LinkIdentity, SessionPlayer, Sessions};
use crate::world::ChunkSaves;

const PICK: &str = "mossholm_survival:wooden_pickaxe";
const BLOCK: &str = "mossholm_survival:stone";
const KEEN: &str = "mossholm_survival:keen";
const FILES: [(&str, &str); 2] = [
    (
        "blunt.ron",
        r#"(on: ["mossholm_survival:wooden_pickaxe"], excludes: ["mossholm_survival:keen"])"#,
    ),
    (
        "keen.ron",
        r#"(on: ["mossholm_survival:wooden_pickaxe"], levels: 3)"#,
    ),
];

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
    improving(app.world_mut(), &FILES);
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
    CommandOutcome::Done(ReplyText::new("mossholm.improve.done", args))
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

fn level(app: &App, player: Entity) -> Option<u8> {
    let inventory = app.world().get::<Inventory>(player).unwrap();
    let all = kept(inventory.get(0).unwrap().data.as_ref());
    all.into_iter()
        .find_map(|(name, level)| (name == KEEN).then_some(level))
}

#[test]
fn the_item_in_the_hand_is_improved_by_a_level_or_to_one() {
    let mut app = server_app(true);
    let (host, player) = online(&mut app, IdentityKey::local_host());
    hold(&mut app, player, PICK, 0);
    let line = format!("improve {KEEN}");
    assert_eq!(command(&mut app, host, &line), done(&[KEEN, "1"]));
    assert_eq!(
        command(&mut app, host, &format!("{line} 3")),
        done(&[KEEN, "3"])
    );
    assert_eq!(level(&app, player), Some(3));
    let gone = command(&mut app, host, &format!("{line} 0"));
    let told = ReplyText::new("mossholm.improve.gone", &[KEEN]);
    assert_eq!(gone, CommandOutcome::Done(told));
    assert_eq!(level(&app, player), None);
}

#[test]
fn what_cannot_be_improved_is_told() {
    let mut app = server_app(true);
    let (host, player) = online(&mut app, IdentityKey::local_host());
    let told = |app: &mut App, line: &str, key: &str| {
        let outcome = command(app, host, &format!("improve {line}"));
        let key = format!("mossholm.improve.{key}");
        assert!(refused_with(&outcome, &key), "{line}: {outcome:?}");
    };
    *app.world_mut().get_mut::<Inventory>(player).unwrap() = Inventory::default();
    told(&mut app, KEEN, "nothing");
    hold(&mut app, player, BLOCK, 0);
    told(&mut app, KEEN, "not_for_it");
    hold(&mut app, player, PICK, 0);
    told(&mut app, "gone:one", "unknown");
    told(&mut app, &format!("{KEEN} 4"), "no_such_level");
    told(&mut app, &format!("{KEEN} 0"), "has_not");
    command(&mut app, host, &format!("improve {KEEN} 3"));
    told(&mut app, KEEN, "already");
    told(&mut app, "mossholm_survival:blunt", "excluded");
    app.world_mut().resource_mut::<ChunkSaves>().halt("a test");
    told(&mut app, KEEN, "not_saving");
}

#[test]
fn improving_is_a_cheat_the_default_role_does_not_hold() {
    for (cheats, identity) in [
        (true, IdentityKey::dev_client(1)),
        (false, IdentityKey::local_host()),
    ] {
        let mut app = server_app(cheats);
        let (link, player) = online(&mut app, identity);
        hold(&mut app, player, PICK, 0);
        let outcome = command(&mut app, link, &format!("improve {KEEN}"));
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
        assert_eq!(level(&app, player), None);
    }
}

#[test]
fn the_console_has_nothing_in_its_hand() {
    let mut app = server_app(true);
    let rights = app
        .world()
        .resource::<ServerRights>()
        .rights_of(IdentityProvider::LocalHost);
    let line = format!("improve {KEEN}");
    let outcome = run_as(app.world_mut(), Issuer::Console, &rights, &line, 256);
    assert!(
        refused_with(&outcome, "mossholm.improve.no_player"),
        "{outcome:?}"
    );
}
