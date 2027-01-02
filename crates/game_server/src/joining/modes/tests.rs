//! A mode kept with its player, and what a change of mode does to what the player held and was at.

use std::num::{NonZeroU8, NonZeroU16};

use bevy::ecs::system::RunSystemOnce;
use game_content::modes::{Flight, ModeRules};
use game_net::{Act, PlayerAction};
use game_persistence::{ItemOp, ItemOwner, PlayerSession, StoredAside, StoredStack};
use game_protocol::{FIRST_GRID_SLOT, ItemId, PlayerId};
use game_sim::{GameModes, Items, PlayerMode, Tick};

use super::*;
use crate::inventory::{InventoryLimits, ItemIds, ItemSystem};
use crate::mode_switch::{ModeChanged, ModeChanger, ModeSwitch, NotChanged};
use crate::screens::ScreenSession;

/// `a:free` (blocks are free, its own set), `a:guest` (blocks are free, the set without a name), `a:plain` (the
/// first) and `b:other` (its own set).
fn modes() -> ModeTable {
    let free = ModeRules {
        free_blocks: true,
        fly: Flight::May,
        inventory: Some("a:free".to_owned()),
        ..ModeRules::default()
    };
    let guest = ModeRules {
        inventory: None,
        ..free.clone()
    };
    let other = ModeRules {
        inventory: Some("b:set".to_owned()),
        ..ModeRules::default()
    };
    let modes = [
        ("a:free", free),
        ("a:guest", guest),
        ("a:plain", ModeRules::default()),
        ("b:other", other),
    ];
    let named = modes.map(|(name, rules)| (name.to_owned(), rules));
    ModeTable::new(named.into(), Some(PLAIN)).unwrap()
}

const FREE: u8 = 0;
const GUEST: u8 = 1;
const PLAIN: u8 = 2;
const OTHER: u8 = 3;

const WHOSE: SessionPlayer = SessionPlayer {
    player: PlayerId::FIRST,
    session: PlayerSession::FIRST,
};

fn stack(item: u64, slot: u16) -> StoredStack {
    StoredStack {
        item: ItemId::new(item).unwrap(),
        name: "ns:thing".to_owned(),
        quantity: NonZeroU16::MIN,
        slot,
        wear: 0,
        data: None,
        inside: Vec::new(),
    }
}

fn items(held: &Inventory) -> Vec<(u16, u64)> {
    (held.iter())
        .map(|(slot, stack)| (slot, stack.item.get()))
        .collect()
}

fn save(mode: Option<&str>, holds: &str, aside: &[(u8, &str)]) -> ModeSave {
    ModeSave {
        player: WHOSE.player,
        session: WHOSE.session,
        mode: mode.map(str::to_owned),
        holds: holds.to_owned(),
        aside: (aside.iter())
            .map(|&(number, name)| (NonZeroU8::new(number).unwrap(), name.to_owned()))
            .collect(),
    }
}

fn enter(stored: Option<StoredMode>, world: u8, held: &mut Inventory) -> (KeptMode, ChunkSaves) {
    let mut saves = ChunkSaves::default();
    let of_world = (&modes(), Some(world), Lent::default());
    let kept = KeptMode::entering(stored, held, of_world, WHOSE, &mut saves);
    (kept, saves)
}

/// What a realm lends: the mode `a:free`, and a set of its own.
fn lent() -> Lent {
    Lent {
        mode: Some(FREE),
        set: Some("r:set".to_owned()),
    }
}

/// A player of a world from before there were modes is in the world's, whose set is what it holds.
#[test]
fn one_never_saved_follows_the_world_and_keeps_its_stacks() {
    for (world, set) in [(PLAIN, ""), (FREE, "a:free")] {
        let mut held = Inventory::from_stored(vec![stack(1, 0)]);
        let (kept, saves) = enter(None, world, &mut held);
        assert_eq!((kept.now(), items(&held)), (Some(world), vec![(0, 1)]));
        assert!(saves.pending_item_ops().is_empty());
        assert_eq!(saves.pending_modes(), [save(None, set, &[])]);
    }
}

fn stored(mode: Option<&str>, holds: &str, aside: &[(u8, &str, u64)]) -> Option<StoredMode> {
    Some(StoredMode {
        mode: mode.map(str::to_owned),
        holds: holds.to_owned(),
        aside: (aside.iter())
            .map(|&(number, name, item)| StoredAside {
                number: NonZeroU8::new(number).unwrap(),
                name: name.to_owned(),
                items: vec![stack(item, 0)],
            })
            .collect(),
    })
}

/// Back in the mode it was in, whatever the world's is, nothing is written again.
#[test]
fn one_saved_comes_back_in_its_mode() {
    let mut held = Inventory::from_stored(vec![stack(1, 0)]);
    let row = stored(Some("a:free"), "a:free", &[(1, "", 2)]);
    let (kept, saves) = enter(row, PLAIN, &mut held);
    assert_eq!((kept.now(), items(&held)), (Some(FREE), vec![(0, 1)]));
    assert_eq!(kept.aside.names(), [(NonZeroU8::MIN, String::new())]);
    assert!(saves.pending_modes().is_empty() && saves.pending_item_ops().is_empty());
}

/// The mode of a pack taken away: the world's, with what the player held there; and both come back with the
/// pack, for the name stayed written.
#[test]
fn a_mode_whose_pack_is_gone_waits_for_it() {
    let mut held = Inventory::from_stored(vec![stack(1, 0)]);
    let row = stored(Some("gone:mode"), "gone:set", &[(1, "", 2)]);
    let (kept, saves) = enter(row, PLAIN, &mut held);
    assert_eq!((kept.now(), items(&held)), (Some(PLAIN), vec![(0, 2)]));
    let expected = save(Some("gone:mode"), "", &[(2, "gone:set")]);
    assert_eq!(saves.pending_modes(), [expected]);
    let owners: Vec<_> = (saves.pending_item_ops().iter())
        .map(ItemOp::owners)
        .collect();
    let own = ItemOwner::Player(WHOSE.player);
    let aside = |number| ItemOwner::Aside(WHOSE.player, NonZeroU8::new(number).unwrap());
    assert_eq!(owners, [[own, aside(2)], [aside(1), own]]);
}

/// Player 1 in `a:plain`, holding the stack 1 in its first slot, in an app that has only what a change needs.
fn game() -> (App, Entity) {
    let mut app = App::new();
    app.insert_resource(GameModes(modes()))
        .insert_resource(Items(game_content::items::ItemRegistry::default()))
        .insert_resource(ItemIds::default())
        .insert_resource(WorldMode(Some(PLAIN)))
        .init_resource::<InventoryLimits>()
        .init_resource::<ChunkSaves>()
        .init_resource::<Told>()
        .add_observer(
            |changed: On<'_, '_, ModeChanged>, mut told: ResMut<'_, Told>| {
                told.0.push(*changed);
            },
        );
    let mut held = Inventory::from_stored(vec![stack(1, 0)]);
    let (kept, _) = enter(None, PLAIN, &mut held);
    let player = app
        .world_mut()
        .spawn((WHOSE, held, kept, PlayerMode(PLAIN)))
        .id();
    (app, player)
}

#[derive(Resource, Default)]
struct Told(Vec<ModeChanged>);

fn change(app: &mut App, player: Entity, to: u8) -> Result<bool, NotChanged> {
    app.world_mut()
        .run_system_once(move |mut changer: ModeChanger<'_, '_>| changer.change(player, to))
        .unwrap()
}

fn holds(app: &App, player: Entity) -> Vec<(u16, u64)> {
    items(app.world().get::<Inventory>(player).unwrap())
}

fn mode_of(app: &App, player: Entity) -> u8 {
    app.world().get::<PlayerMode>(player).unwrap().0
}

/// Its stacks wait for it, those of the other mode come, and whoever listens is told once.
#[test]
fn stacks_go_and_come_with_the_mode() {
    let (mut app, player) = game();
    let revision = app.world().get::<Inventory>(player).unwrap().revision();
    assert_eq!(change(&mut app, player, FREE), Ok(true));
    assert_eq!((holds(&app, player), mode_of(&app, player)), (vec![], FREE));
    // What a client asks of the slots it saw before is refused.
    let now = app.world().get::<Inventory>(player).unwrap().revision();
    assert_ne!(now, revision);
    assert_eq!(change(&mut app, player, PLAIN), Ok(true));
    assert_eq!(
        (holds(&app, player), mode_of(&app, player)),
        (vec![(0, 1)], PLAIN)
    );
    // A tick's last word is what is saved.
    let saves = app.world().resource::<ChunkSaves>();
    assert_eq!(saves.pending_modes(), [save(Some("a:plain"), "", &[])]);
    assert_eq!(saves.pending_item_ops().len(), 2);
    let told = &app.world().resource::<Told>().0;
    let expected = [(PLAIN, FREE), (FREE, PLAIN)].map(|(from, to)| ModeChanged {
        player,
        from: Some(from),
        to,
    });
    assert_eq!(told[..], expected);
}

/// Two modes of one set share it: no stack moves.
#[test]
fn modes_of_one_set_share_their_stacks() {
    let (mut app, player) = game();
    assert_eq!(change(&mut app, player, GUEST), Ok(true));
    assert_eq!(
        (holds(&app, player), mode_of(&app, player)),
        (vec![(0, 1)], GUEST)
    );
    let saves = app.world().resource::<ChunkSaves>();
    assert!(saves.pending_item_ops().is_empty());
    assert_eq!(saves.pending_modes(), [save(Some("a:guest"), "", &[])]);
}

/// The mode it is in already: chosen from now on, and nothing else ends.
#[test]
fn the_same_mode_is_only_written_down() {
    let (mut app, player) = game();
    let mut screen = ScreenSession::default();
    screen.open(0);
    app.world_mut().entity_mut(player).insert(screen);
    assert_eq!(change(&mut app, player, PLAIN), Ok(false));
    let saves = app.world().resource::<ChunkSaves>();
    assert_eq!(saves.pending_modes(), [save(Some("a:plain"), "", &[])]);
    assert!(app.world().resource::<Told>().0.is_empty());
    let screen = app.world().get::<ScreenSession>(player).unwrap();
    assert_eq!(screen.current(), Some(0));
}

/// One that came in with another set's stacks, its sets aside too many that day, gets those of its mode by
/// asking for the mode it is in.
#[test]
fn the_same_mode_gives_back_its_own_stacks() {
    let (mut app, player) = game();
    let mut kept = app.world_mut().get_mut::<KeptMode>(player).unwrap();
    "b:set".clone_into(&mut kept.holds);
    assert_eq!(change(&mut app, player, PLAIN), Ok(false));
    assert_eq!(holds(&app, player), []);
    let saves = app.world().resource::<ChunkSaves>();
    let expected = save(Some("a:plain"), "", &[(1, "b:set")]);
    assert_eq!(saves.pending_modes(), [expected]);
    assert!(app.world().resource::<Told>().0.is_empty());
    assert_eq!(change(&mut app, player, OTHER), Ok(true));
    assert_eq!(holds(&app, player), [(0, 1)]);
}

/// What it had open is closed, what it was at is over, and what lay in the grid went aside with the rest: there
/// is no room to give it back, and nowhere to throw it.
#[test]
fn what_the_player_was_at_ends() {
    let (mut app, player) = game();
    app.insert_resource(InventoryLimits {
        slots: 1,
        ..InventoryLimits::default()
    });
    let mut screen = ScreenSession::default();
    screen.open(0);
    let action = PlayerAction {
        act: Act::mining(Tick(3), 40),
        ..PlayerAction::default()
    };
    let held = Inventory::from_stored(vec![stack(1, 0), stack(2, FIRST_GRID_SLOT)]);
    app.world_mut()
        .entity_mut(player)
        .insert((screen, action, held));
    assert_eq!(change(&mut app, player, OTHER), Ok(true));
    let world = app.world();
    assert_eq!(world.get::<ScreenSession>(player).unwrap().current(), None);
    assert_eq!(world.get::<PlayerAction>(player).unwrap().act, Act::Nothing);
    assert_eq!(holds(&app, player), []);
    change(&mut app, player, PLAIN).unwrap();
    assert_eq!(holds(&app, player), [(0, 1), (FIRST_GRID_SLOT, 2)]);
}

/// What cannot be saved does not happen, nor does a mode there is not.
#[test]
fn a_change_that_cannot_be_kept_is_refused() {
    let (mut app, player) = game();
    assert_eq!(change(&mut app, player, 9), Err(NotChanged::NoMode));
    let nobody = app.world_mut().spawn_empty().id();
    assert_eq!(change(&mut app, nobody, FREE), Err(NotChanged::NoPlayer));
    app.world_mut().resource_mut::<ChunkSaves>().halt("a test");
    assert_eq!(change(&mut app, player, FREE), Err(NotChanged::NotSaving));
    assert_eq!(
        (holds(&app, player), mode_of(&app, player)),
        (vec![(0, 1)], PLAIN)
    );
}

fn lend(app: &mut App, player: Entity, lent: Lent) -> Result<Option<ModeChanged>, NotChanged> {
    let gives = move |mut switch: ModeSwitch<'_, '_>, mut items: ItemSystem<'_, '_>| {
        switch.lend(player, lent.clone(), None, &mut items, None)
    };
    app.world_mut().run_system_once(gives).unwrap()
}

/// The mode a realm lends is never written as the player's own, which comes back with its stacks.
#[test]
fn what_a_realm_lends_goes_with_it() {
    let (mut app, player) = game();
    let came = ModeChanged {
        player,
        from: Some(PLAIN),
        to: FREE,
    };
    assert_eq!(lend(&mut app, player, lent()), Ok(Some(came)));
    assert_eq!((holds(&app, player), mode_of(&app, player)), (vec![], FREE));
    let saves = app.world().resource::<ChunkSaves>();
    let expected = save(None, "r:set", &[(1, "")]);
    assert_eq!(saves.pending_modes(), [expected]);
    // Nobody chooses another there, nor the same again.
    assert_eq!(change(&mut app, player, PLAIN), Err(NotChanged::OfRealm));
    assert_eq!(lend(&mut app, player, lent()), Ok(None));

    let left = ModeChanged {
        player,
        from: Some(FREE),
        to: PLAIN,
    };
    assert_eq!(lend(&mut app, player, Lent::default()), Ok(Some(left)));
    assert_eq!(
        (holds(&app, player), mode_of(&app, player)),
        (vec![(0, 1)], PLAIN)
    );
    let saves = app.world().resource::<ChunkSaves>();
    assert_eq!(saves.pending_modes(), [save(None, "", &[])]);
}

/// A realm with a set of slots alone: the mode stays the player's, to change there too, and the set does not move.
#[test]
fn a_set_lent_is_held_in_any_mode() {
    let (mut app, player) = game();
    let set = Lent {
        mode: None,
        ..lent()
    };
    assert_eq!(lend(&mut app, player, set), Ok(None));
    assert_eq!(
        (holds(&app, player), mode_of(&app, player)),
        (vec![], PLAIN)
    );
    assert_eq!(change(&mut app, player, FREE), Ok(true));
    let kept = app.world().get::<KeptMode>(player).unwrap();
    assert_eq!(kept.holds, "r:set");
    // What was chosen there is still so outside, with the stacks of that mode.
    assert_eq!(lend(&mut app, player, Lent::default()), Ok(None));
    let kept = app.world().get::<KeptMode>(player).unwrap();
    assert_eq!((kept.now(), &*kept.holds), (Some(FREE), "a:free"));
}

/// What comes back to a player is put in its own slots alone: a realm may lend others by itself, or with a mode that has a set.
#[test]
fn slots_lent_are_not_the_players_own() {
    let own = |app: &App, player: Entity| {
        let kept = app.world().get::<KeptMode>(player).unwrap();
        kept.has_own_slots(Some(&modes()), Some(PLAIN))
    };
    let of = |mode: Option<u8>, set: Option<&str>| Lent {
        mode,
        set: set.map(str::to_owned),
    };
    for (lent, still) in [
        (of(Some(FREE), None), false),
        (of(None, Some("r:set")), false),
        // One that has no set of its own leaves the player what it holds.
        (of(Some(GUEST), None), true),
    ] {
        let (mut app, player) = game();
        assert!(own(&app, player));
        lend(&mut app, player, lent.clone()).unwrap();
        assert_eq!(own(&app, player), still, "{lent:?}");
        lend(&mut app, player, Lent::default()).unwrap();
        assert!(own(&app, player), "after {lent:?}");
    }
    // A mode of the player's own choice, with its set, is where its things go.
    let (mut app, player) = game();
    change(&mut app, player, OTHER).unwrap();
    assert!(own(&app, player));
}

/// Saved in a realm that lent it a mode, the server killed there: back in it, it has the same; back elsewhere, its own.
#[test]
fn one_saved_with_what_is_lent_enters_with_it_or_without() {
    for (lent, expected) in [
        (lent(), (FREE, "r:set", vec![(0, 1)])),
        (Lent::default(), (PLAIN, "", vec![(0, 2)])),
    ] {
        let mut held = Inventory::from_stored(vec![stack(1, 0)]);
        let mut saves = ChunkSaves::default();
        let row = stored(None, "r:set", &[(1, "", 2)]);
        let of_world = (&modes(), Some(PLAIN), lent.clone());
        let kept = KeptMode::entering(row, &mut held, of_world, WHOSE, &mut saves);
        assert_eq!((kept.now(), &*kept.holds, items(&held)), {
            let (mode, set, held) = expected;
            (Some(mode), set, held)
        });
        assert_eq!((kept.chosen, kept.lent), (None, lent));
    }
}
