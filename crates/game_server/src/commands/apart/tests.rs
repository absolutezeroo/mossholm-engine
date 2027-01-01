//! `/apart` headless: each reason, the stack it is said of, and nothing said of what the stacks carry.

use std::num::NonZeroU16;

use bevy::prelude::*;
use game_persistence::{IdentityKey, IdentityProvider, PlayerSession, StoredGrants, StoredStack};
use game_protocol::{CommandFailure, CommandOutcome, ItemId, PlayerId, ReplyText};
use game_sim::Items;
use lightyear::prelude::{ControlledBy, Lifetime};

use super::super::{Issuer, Rights, ServerRights, plugin, run, run_as};
use crate::inventory::{Inventory, SelectedSlot, StackData};
use crate::session::{LinkIdentity, SessionPlayer, Sessions};

const PICK: &str = "mossholm_survival:wooden_pickaxe";
const BLOCK: &str = "mossholm_survival:stone";

/// A server app with the shipped items and player 1 online, an ordinary one: its link and the player.
fn online() -> (App, Entity, Entity) {
    let mut app = App::new();
    app.add_plugins(plugin)
        .init_resource::<Sessions>()
        .insert_resource(Items(game_content::test_support::shipped().items));
    let identity = IdentityKey::dev_client(1);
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
    (app, link, player)
}

/// `quantity` of `name` in `slot`, with `data`.
fn stack(slot: u16, name: &str, quantity: u16, data: Option<&StackData>) -> StoredStack {
    StoredStack {
        item: ItemId::new(u64::from(slot) + 1).unwrap(),
        name: name.to_owned(),
        quantity: NonZeroU16::new(quantity).unwrap(),
        slot,
        wear: 0,
        data: data.map(|data| data.clone().into_bytes().as_ref().into()),
        inside: Vec::new(),
    }
}

/// What `line` answers a player who carries `stacks`, the first slot in hand.
fn asked(stacks: Vec<StoredStack>, line: &str) -> CommandOutcome {
    let (mut app, link, player) = online();
    *app.world_mut().get_mut::<Inventory>(player).unwrap() = Inventory::from_stored(stacks);
    let rights = app.world().get::<Rights>(link).unwrap().clone();
    run(app.world_mut(), link, &rights, line, 256)
}

fn done(key: &str, args: &[&str]) -> CommandOutcome {
    CommandOutcome::Done(ReplyText::new(&format!("mossholm.apart.{key}"), args))
}

fn refused_with(outcome: &CommandOutcome, key: &str) -> bool {
    matches!(
        outcome,
        CommandOutcome::Failed { failure: CommandFailure::Refused(text), .. }
            if text.key.as_str() == format!("mossholm.apart.{key}")
    )
}

#[test]
fn each_reason_is_said_of_its_slot() {
    let two = |other| vec![stack(0, BLOCK, 5, None), other];
    let worn = StoredStack {
        wear: 3,
        ..stack(4, BLOCK, 5, None)
    };
    let holding = StoredStack {
        inside: vec![stack(0, PICK, 1, None)],
        ..stack(4, BLOCK, 5, None)
    };
    let data = StackData::with(None, "a_mod", Some(b"one")).unwrap();
    let full = game_content::test_support::shipped().items;
    let full = full.get(full.id_of(BLOCK).unwrap()).unwrap().max_stack;
    for (other, key) in [
        (stack(4, PICK, 1, None), "item"),
        (holding, "inside"),
        (worn, "wear"),
        (stack(4, BLOCK, 5, Some(&data)), "data"),
        (stack(4, BLOCK, full, None), "full"),
        (stack(4, BLOCK, 5, None), "nothing_does"),
    ] {
        assert_eq!(asked(two(other.clone()), "apart 5"), done(key, &["5"]));
        // Unasked, another item is none to compare with.
        let unasked = asked(two(other), "apart");
        match key {
            "item" => assert!(refused_with(&unasked, "alone"), "{unasked:?}"),
            key => assert_eq!(unasked, done(key, &["5"])),
        }
    }
}

/// Two items that look the same, each with its key: that they differ is said, neither key nor whose it is.
#[test]
fn what_the_stacks_carry_is_never_said() {
    let key = |key: &[u8]| StackData::with(None, "a_mod", Some(key)).unwrap();
    let (one, other) = (key(b"secret-one"), key(b"secret-two"));
    let stacks = vec![
        stack(0, PICK, 1, Some(&one)),
        stack(2, PICK, 1, Some(&other)),
    ];
    let outcome = asked(stacks, "apart");
    assert_eq!(outcome, done("data", &["3"]));
}

/// The first that stays apart, not one that only waits to be put with it.
#[test]
fn unasked_the_first_that_stays_apart_is_told() {
    let data = StackData::with(None, "a_mod", Some(b"one")).unwrap();
    let stacks = vec![
        stack(0, BLOCK, 5, None),
        stack(1, BLOCK, 5, None),
        stack(2, BLOCK, 5, Some(&data)),
    ];
    assert_eq!(asked(stacks, "apart"), done("data", &["3"]));
}

#[test]
fn there_is_nothing_to_compare_with() {
    let hand = || vec![stack(0, BLOCK, 5, None)];
    for (stacks, line, key) in [
        (Vec::new(), "apart", "nothing"),
        (hand(), "apart", "alone"),
        (hand(), "apart 1", "same"),
        (hand(), "apart 9", "empty"),
    ] {
        let outcome = asked(stacks, line);
        assert!(refused_with(&outcome, key), "{line}: {outcome:?}");
    }
    let (mut app, ..) = online();
    let rights = app
        .world()
        .resource::<ServerRights>()
        .rights_of(IdentityProvider::LocalHost);
    let outcome = run_as(app.world_mut(), Issuer::Console, &rights, "apart", 256);
    assert!(refused_with(&outcome, "no_player"), "{outcome:?}");
}
