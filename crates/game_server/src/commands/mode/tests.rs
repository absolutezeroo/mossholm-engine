//! `/mode` headless: who may, whom it acts on, which names are modes, what it answers.

use bevy::prelude::*;
use game_content::modes::{ModeRules, ModeTable};
use game_persistence::{
    IdentityKey, IdentityProvider, PlayerSession, StoredCapability, StoredGrants,
};
use game_protocol::{CommandFailure, CommandOutcome, PlayerId, ReplyText};
use game_sim::{GameModes, PlayerMode};
use lightyear::prelude::{ControlledBy, Lifetime};

use super::super::{Issuer, Rights, ServerRights, plugin, run, run_as};
use crate::inventory::{Inventory, InventoryLimits};
use crate::joining::KeptMode;
use crate::session::{LinkIdentity, SessionPlayer, Sessions};
use crate::world::ChunkSaves;

/// A server app with the modes `a:free`, `a:plain`, `b:free`; `cheats` is the world's `allow_cheats`.
fn server_app(cheats: bool) -> App {
    let named = ["a:free", "a:plain", "b:free"].map(|name| (name.to_owned(), ModeRules::default()));
    let mut app = App::new();
    app.add_plugins(plugin)
        .insert_resource(GameModes(ModeTable::new(named.into(), Some(1)).unwrap()))
        .init_resource::<ChunkSaves>()
        .init_resource::<Sessions>()
        .init_resource::<InventoryLimits>();
    app.world_mut()
        .resource_mut::<ServerRights>()
        .cheats_allowed = cheats;
    app
}

/// Player `number` online through a link of `identity` holding `grants`: the link and the player.
fn online(
    app: &mut App,
    number: u32,
    identity: IdentityKey,
    grants: &StoredGrants,
) -> (Entity, Entity) {
    let player_id = PlayerId::new(number).unwrap();
    let rights = app
        .world()
        .resource::<ServerRights>()
        .rights_with(identity.provider(), grants, 0);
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
            KeptMode::default(),
        ))
        .id();
    let mut sessions = app.world_mut().resource_mut::<Sessions>();
    sessions.mark_online(player_id, player);
    sessions.mark_known(identity, player_id);
    (link, player)
}

fn host(app: &mut App) -> (Entity, Entity) {
    online(app, 1, IdentityKey::local_host(), &StoredGrants::default())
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

fn mode_of(app: &App, player: Entity) -> Option<u8> {
    app.world().get::<PlayerMode>(player).map(|mode| mode.0)
}

/// By its full name, or the part after the pack when one mode alone has it.
#[test]
fn a_mode_is_named_as_a_gauge_is() {
    let mut app = server_app(true);
    let (link, player) = host(&mut app);
    for (line, name, number) in [
        ("mode plain", "a:plain", 1),
        ("mode b:free", "b:free", 2),
        // Its own number is itself.
        ("mode a:free 1", "a:free", 0),
    ] {
        let outcome = command(&mut app, link, line);
        assert_eq!(outcome, done("mossholm.mode.set", &[name]), "{line}");
        assert_eq!(mode_of(&app, player), Some(number), "{line}");
    }
    let said = command(&mut app, link, "mode");
    let all = "a:free, a:plain, b:free";
    assert_eq!(said, done("mossholm.mode.is", &["a:free", all]));
    for line in ["mode free", "mode c:free", "mode \"\""] {
        let outcome = command(&mut app, link, line);
        assert!(
            refused_with(&outcome, "mossholm.mode.unknown"),
            "{line}: {outcome:?}"
        );
    }
    assert_eq!(mode_of(&app, player), Some(0));
}

/// A cheat: nobody has the command where the world forbids them, nor who lacks the capability.
#[test]
fn it_is_a_cheat() {
    let mut app = server_app(false);
    let (link, player) = host(&mut app);
    let mut open = server_app(true);
    let nothing = StoredGrants::default();
    let (guest, guest_player) = online(&mut open, 2, IdentityKey::dev_client(2), &nothing);
    for (app, link, player) in [(&mut app, link, player), (&mut open, guest, guest_player)] {
        let outcome = command(app, link, "mode a:free");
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
        assert_eq!(mode_of(app, player), None);
    }
}

/// Of the others, those that rank strictly below; the console, anyone, and never itself.
#[test]
fn others_must_rank_below() {
    let mut app = server_app(true);
    let (link, owner) = host(&mut app);
    let may = StoredGrants {
        role: None,
        capabilities: vec![StoredCapability {
            name: crate::roles::MODE.to_owned(),
            expires_ms: None,
        }],
    };
    let (second, second_player) = online(&mut app, 2, IdentityKey::dev_client(2), &may);
    let (_, third_player) = online(&mut app, 3, IdentityKey::dev_client(3), &may);

    let outcome = command(&mut app, second, "mode a:free 3");
    assert!(
        refused_with(&outcome, "mossholm.rule.target_not_below"),
        "{outcome:?}"
    );
    let outcome = command(&mut app, second, "mode a:free 1");
    assert!(refused_with(&outcome, "mossholm.rule.owner"), "{outcome:?}");
    let outcome = command(&mut app, second, "mode a:free 9");
    assert!(
        refused_with(&outcome, "mossholm.target.offline"),
        "{outcome:?}"
    );
    assert_eq!(
        (mode_of(&app, owner), mode_of(&app, third_player)),
        (None, None)
    );

    let outcome = command(&mut app, link, "mode a:free 2");
    assert_eq!(outcome, done("mossholm.mode.set_other", &["2", "a:free"]));
    assert_eq!(mode_of(&app, second_player), Some(0));

    let rights = app
        .world()
        .resource::<ServerRights>()
        .rights_of(IdentityProvider::LocalHost);
    let mut console = |line| run_as(app.world_mut(), Issuer::Console, &rights, line, 256);
    assert_eq!(
        console("mode b:free 1"),
        done("mossholm.mode.set_other", &["1", "b:free"])
    );
    for line in ["mode", "mode a:free"] {
        let outcome = console(line);
        assert!(
            refused_with(&outcome, "mossholm.mode.no_player"),
            "{line}: {outcome:?}"
        );
    }
}
