//! A stack that holds stacks, opened on its screen: what goes in and out of it by slot actions, what is refused,
//! and when it closes.

use crate::realm::MainState as _;
use game_content::blocks::{PackSource, load_packs};
use game_content::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST};
use game_content::{items::ItemTags, pack_rules::load_holders};
use game_persistence::{PlayerSession, StoredStack};
use game_protocol::{Container, PlayerId, Seen, SlotAction, SlotRef};
use game_sim::{Items, Tick};

use super::super::requests::{UiRequest, UiRequests, apply_ui_requests, give_grids_back};
use super::super::{Containers, Holders, InventoryLimits, ItemIds, SlotActionLimits};
use super::*;
use crate::screens::ScreenSession;
use crate::session::SessionPlayer;
use crate::world::ChunkSaves;

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "*")])"#;
const ITEMS: [(&str, &str); 4] = [
    ("dust.ron", "()"),
    ("grain.ron", "()"),
    // Its slots hold more than an inventory's.
    (
        "trunk.ron",
        r#"(holds: (slots: 3, per_slot: 150, rejects: ["m:grain"], screen: "m:inside"))"#,
    ),
    // And fewer.
    (
        "purse.ron",
        r#"(holds: (slots: 2, per_slot: 10, screen: "m:inside"))"#,
    ),
];
const SCREENS: [(&str, &str); 1] = [(
    "inside.ron",
    r#"(slots: [(name: "in", count: 2, from: Held), (name: "mine", count: 6)])"#,
)];

const TRUNK: &str = "m:trunk";
const PURSE: &str = "m:purse";
const DUST: &str = "m:dust";
const GRAIN: &str = "m:grain";

/// A stack of `name` in `slot`, its id one more than the slot.
fn stack(slot: u16, name: &str, quantity: u16) -> StoredStack {
    StoredStack {
        item: ItemId::new(u64::from(slot) + 1).unwrap(),
        name: name.to_owned(),
        quantity: NonZeroU16::new(quantity).unwrap(),
        slot,
        wear: 0,
        data: None,
        inside: Vec::new(),
    }
}

/// The same, holding these, whose ids are past those of the slots.
fn holding(slot: u16, name: &str, inside: Vec<StoredStack>) -> StoredStack {
    let inside = inside.into_iter().map(|held| StoredStack {
        item: ItemId::new(held.item.get() + 50 + u64::from(slot) * 10).unwrap(),
        ..held
    });
    StoredStack {
        inside: inside.collect(),
        ..stack(slot, name, 1)
    }
}

struct Game {
    app: App,
    player: Entity,
    session: u16,
}

impl Game {
    /// A player of 6 slots with these, who opened the one in the slot 0.
    fn opened(stacks: Vec<StoredStack>) -> Self {
        let engine = PackSource {
            dir: ENGINE_DIR,
            manifest: ENGINE_MANIFEST,
            block_files: &ENGINE_BLOCK_FILES[..],
            tag_files: &[],
            item_files: &[],
            item_change_files: &[],
            projectile_files: &[],
            body_files: &[],
            body_change_files: &[],
            screen_files: &[],
            sky_files: &[],
            gauge_files: &[],
            gauge_change_files: &[],
            mode_files: &[],
            mode_change_files: &[],
            hand_files: &[],
        };
        let pack = PackSource {
            dir: "content/m",
            manifest: MANIFEST,
            block_files: &[],
            item_files: &ITEMS,
            item_change_files: &[],
            screen_files: &SCREENS,
            ..engine
        };
        let loaded = load_packs(&[engine, pack]).unwrap();
        let holders = load_holders(&loaded, &ItemTags::default()).unwrap();
        let screen = loaded.screens.number_of("m:inside").unwrap();
        let mut app = App::new();
        app.insert_resource(Holders(Arc::new(holders)))
            .insert_resource(PackScreens {
                inventory: None,
                defs: loaded.screens,
            })
            .insert_resource(Items(loaded.items))
            .insert_resource(ItemIds::of(1000..2000))
            .insert_resource(InventoryLimits {
                slots: 6,
                ..InventoryLimits::default()
            })
            .insert_resource(SlotActionLimits {
                burst: 100,
                refill_ticks: 1,
            })
            .init_resource::<ChunkSaves>()
            .init_resource::<Tick>()
            .init_main::<Containers>()
            .init_resource::<crate::screens::Lists>()
            .add_systems(Update, (apply_ui_requests, give_grids_back).chain());
        let who = SessionPlayer {
            player: PlayerId::new(1).unwrap(),
            session: PlayerSession::FIRST,
        };
        let player = (app.world_mut())
            .spawn((who, Inventory::from_stored(stacks)))
            .id();
        let mut session = app.world_mut().get_mut::<ScreenSession>(player).unwrap();
        let session = session.open_holder(screen, (0, ItemId::new(1).unwrap()));
        Self {
            app,
            player,
            session,
        }
    }

    fn inventory(&self) -> &Inventory {
        self.app.world().get::<Inventory>(self.player).unwrap()
    }

    fn at(&self, inside: bool, slot: u16) -> SlotRef {
        let container = if inside {
            Container::Screen {
                session: self.session,
            }
        } else {
            Container::Player
        };
        SlotRef { container, slot }
    }

    /// What its client sees in a slot, inside the holder or not.
    fn seen(&self, inside: bool, slot: u16) -> Seen {
        let mine = self.inventory();
        let held = if inside {
            (mine.get(0).unwrap().inside.as_deref()).and_then(|inside| inside.get(&slot))
        } else {
            mine.get(slot)
        };
        let held = held.expect("a stack there");
        Seen {
            at: self.at(inside, slot),
            item: held.item,
            count: held.quantity,
            revision: mine.revision(),
        }
    }

    /// Asks it and ends the frame: whether it was done.
    fn asks(&mut self, action: SlotAction) -> bool {
        let refused = |game: &Self| {
            let requests = game.app.world().get::<UiRequests>(game.player);
            requests.unwrap().refused
        };
        let before = refused(self);
        let mut requests = (self.app.world_mut())
            .get_mut::<UiRequests>(self.player)
            .unwrap();
        requests.push(UiRequest::Slot(action));
        self.app.update();
        refused(self) == before
    }

    fn quick(&mut self, inside: bool, slot: u16) -> bool {
        let from = self.seen(inside, slot);
        self.asks(SlotAction::QuickMove { from })
    }

    fn moves(&mut self, from: (bool, u16), to: (bool, u16), count: u16) -> bool {
        let action = SlotAction::Move {
            from: self.seen(from.0, from.1),
            to: self.at(to.0, to.1),
            count: NonZeroU16::new(count).unwrap(),
        };
        self.asks(action)
    }

    /// `(slot, item, count)` of what its player carries, then of what is inside the first.
    fn holds(&self) -> [Vec<(u16, String, u16)>; 2] {
        let one = |(slot, held): (u16, &HeldStack)| (slot, held.name.clone(), held.quantity.get());
        let mine = self.inventory();
        let holder = mine.get(0).and_then(|held| held.inside.as_deref());
        let inside = holder.into_iter().flatten();
        [
            mine.iter().map(one).collect(),
            inside.map(|(&slot, held)| one((slot, held))).collect(),
        ]
    }

    fn is_open(&self) -> bool {
        let session = self.app.world().get::<ScreenSession>(self.player).unwrap();
        session.holder().is_some()
    }

    fn unconfirmed(&self) -> bool {
        let saves = self.app.world().resource::<ChunkSaves>();
        saves.is_player_unconfirmed(PlayerId::new(1).unwrap())
    }
}

fn is(slot: u16, name: &str, count: u16) -> (u16, String, u16) {
    (slot, name.to_owned(), count)
}

#[test]
fn a_stack_sent_in_fills_slots_that_hold_fewer_and_the_rest_stays() {
    let mut game = Game::opened(vec![stack(0, PURSE, 1), stack(1, DUST, 25)]);
    assert!(game.quick(false, 1));
    let [mine, inside] = game.holds();
    assert_eq!(mine, [is(0, PURSE, 1), is(1, DUST, 5)]);
    assert_eq!(inside, [is(0, DUST, 10), is(1, DUST, 10)]);
    // By hand too: what a slot holds, no more.
    let mut game = Game::opened(vec![stack(0, PURSE, 1), stack(1, DUST, 25)]);
    assert!(game.moves((false, 1), (true, 1), 25));
    assert!(!game.moves((false, 1), (true, 1), 15), "full");
    let [mine, inside] = game.holds();
    assert_eq!(mine, [is(0, PURSE, 1), is(1, DUST, 15)]);
    assert_eq!(inside, [is(1, DUST, 10)]);
    assert!(game.is_open());
}

#[test]
fn what_comes_out_is_in_stacks_of_its_usual_size() {
    let inside = vec![stack(0, DUST, 150)];
    let mut game = Game::opened(vec![holding(0, TRUNK, inside)]);
    assert!(game.moves((true, 0), (false, 5), 150));
    let [mine, left] = game.holds();
    assert_eq!(mine, [is(0, TRUNK, 1), is(5, DUST, 99)]);
    assert_eq!(left, [is(0, DUST, 51)]);
    assert!(game.quick(true, 0));
    let [mine, left] = game.holds();
    assert_eq!(mine, [is(0, TRUNK, 1), is(1, DUST, 51), is(5, DUST, 99)]);
    assert_eq!(left, []);
    assert!(!game.inventory().get(0).unwrap().holds_stacks());
}

/// Its operation names the holder alone: its player is not loaded again before it is written.
#[test]
fn what_moves_inside_alone_makes_its_player_wait_too() {
    let mut game = Game::opened(vec![holding(0, TRUNK, vec![stack(0, DUST, 120)])]);
    assert!(!game.unconfirmed());
    assert!(game.moves((true, 0), (true, 1), 120));
    assert_eq!(game.holds()[1], [is(1, DUST, 120)]);
    assert!(game.unconfirmed());
    assert_eq!(game.inventory().revision(), 1);
}

#[test]
fn what_it_does_not_take_a_full_holder_and_itself_do_not_go_in() {
    let mut game = Game::opened(vec![
        stack(0, TRUNK, 1),
        stack(1, GRAIN, 5),
        holding(2, PURSE, vec![stack(0, GRAIN, 1)]),
        stack(3, PURSE, 1),
    ]);
    let before = game.inventory().clone();
    for slot in [0, 1, 2] {
        assert!(!game.quick(false, slot), "{slot}");
        assert!(!game.moves((false, slot), (true, 0), 1), "{slot}");
        let swap = SlotAction::Swap {
            from: game.seen(false, slot),
            to: game.at(true, 1),
        };
        assert!(!game.asks(swap), "{slot}");
        assert_eq!(game.inventory(), &before, "{slot}");
    }
    // An empty one does.
    assert!(game.quick(false, 3));
    assert_eq!(game.holds()[1], [is(0, PURSE, 1)]);
}

#[test]
fn a_swap_that_would_overfill_a_slot_is_refused() {
    let inside = vec![stack(0, DUST, 150)];
    let mut game = Game::opened(vec![holding(0, TRUNK, inside), stack(1, PURSE, 1)]);
    let before = game.inventory().clone();
    let swap = SlotAction::Swap {
        from: game.seen(true, 0),
        to: game.at(false, 1),
    };
    assert!(!game.asks(swap));
    assert_eq!(game.inventory(), &before);
}

#[test]
fn all_the_holders_of_a_player_hold_so_many_stacks_together() {
    let mut game = Game::opened(vec![
        stack(0, TRUNK, 1),
        holding(1, PURSE, vec![stack(0, GRAIN, 1)]),
        stack(2, DUST, 5),
        stack(3, DUST, 5),
    ]);
    (game.app.world_mut())
        .resource_mut::<InventoryLimits>()
        .inner_stacks = 2;
    assert!(game.quick(false, 2));
    assert!(!game.moves((false, 3), (true, 1), 5));
    // Onto one that is there, it needs no other.
    assert!(game.quick(false, 3));
    assert_eq!(game.holds()[1], [is(0, DUST, 10)]);
}

#[test]
fn it_closes_once_the_stack_is_not_where_it_was() {
    let mut game = Game::opened(vec![holding(0, TRUNK, vec![stack(0, DUST, 7)])]);
    let shown = game.seen(true, 0);
    assert!(game.moves((false, 0), (false, 4), 1));
    assert!(!game.is_open());
    let moved = game.inventory().get(4).unwrap();
    assert_eq!(moved.inside_len(), 1, "with all it holds");
    // Asked of the screen that closed.
    let late = SlotAction::Move {
        from: Seen {
            revision: game.inventory().revision(),
            ..shown
        },
        to: game.at(false, 2),
        count: shown.count,
    };
    assert!(!game.asks(late));
    assert_eq!(game.inventory().inside_total(), 1);
}
