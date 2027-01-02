//! What is worn, on its own: put on, taken off, put back where it belongs, and worn out by harms.

use crate::realm::{MainState as _, RealmBlocks};
use std::sync::{LazyLock, Mutex};

use bevy::ecs::system::RunSystemOnce as _;
use game_content::blocks::{LoadedPacks, PackSource, load_packs};
use game_content::pack::parse_manifest;
use game_content::pack_rules::{HarmSource, load_harms};
use game_content::screens::SlotHolder;
use game_content::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST};
use game_content::worn::{WornSlotSource, load_worn_slots};
use game_persistence::{PlayerSession, StoredStack};
use game_protocol::{Container, FIRST_GRID_SLOT, PlayerId, Seen, SlotAction, SlotRef};
use game_sim::{GaugeNames, Items, Tick};
use proptest::prelude::*;

use super::super::actions::{Planned, Rejected, Rules, plan};
use super::super::chances::Drawn;
use super::super::requests::{UiRequest, UiRequests, apply_ui_requests};
use super::super::system::Changes;
use super::super::{Containers, ItemIds, SlotActionLimits, sync};
use super::*;
use crate::mechanisms::{FlowRules, TouchRules};
use crate::screens::{PackScreens, ScreenSession};

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "*")])"#;
const SLOTS: u16 = 9;
const RING: &str = "m:ring";
const HAT: &str = "m:hat";
const PLAIN: &str = "m:plain";

/// `m:head` is the slot 0, `m:finger` the slots 1 and 2.
static CONTENT: LazyLock<LoadedPacks> = LazyLock::new(|| {
    let engine = PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &ENGINE_BLOCK_FILES,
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
        gauge_files: &[("life.ron", "(max: 20, at_min: die)")],
        screen_files: &[(
            "bag.ron",
            r#"(slots: [(name: "bag", count: 9), (name: "worn", from: Worn)])"#,
        )],
        item_files: &[
            ("plain.ron", "()"),
            (
                "ring.ron",
                r#"(worn: (slot: "m:finger", gives: ["m:calm"], by_use: true))"#,
            ),
            (
                "hat.ron",
                r#"(durability: (max: 5, costs: (harmed: {"m:blow": 2}), at_end: broken),
                    worn: (slot: "m:head", gives: ["m:calm"]))"#,
            ),
        ],
        ..engine
    };
    let mut loaded = load_packs(&[engine, pack]).unwrap();
    let manifest = parse_manifest(MANIFEST).unwrap();
    let slots = WornSlotSource {
        dir: "content/m",
        manifest: &manifest,
        files: &[
            ("finger.ron", "(order: 2, count: 2)"),
            ("head.ron", "(order: 1)"),
        ],
    };
    let slots = load_worn_slots(&[slots]).unwrap();
    game_content::worn::settle(&mut loaded, &slots).unwrap();
    loaded
});

fn worn() -> &'static HeldItems {
    &CONTENT.rules.held
}

fn on(number: u16) -> u16 {
    FIRST_WORN_SLOT + number
}

fn owner() -> ItemOwner {
    ItemOwner::Player(PlayerId::FIRST)
}

fn count(n: u16) -> NonZeroU16 {
    NonZeroU16::new(n).unwrap()
}

/// An inventory of `stacks` as `(slot, item, quantity)`, numbered from 1 in that order.
fn inventory(stacks: &[(u16, &str, u16)]) -> Inventory {
    let stored = (1..).zip(stacks).map(|(id, &(slot, name, quantity))| {
        let item = ItemId::new(id).unwrap();
        StoredStack {
            item,
            name: name.to_owned(),
            quantity: count(quantity),
            slot,
            wear: 0,
            data: None,
            inside: Vec::new(),
        }
    });
    Inventory::from_stored(stored.collect())
}

/// Every stack, worn or not.
fn all(inventory: &Inventory) -> Vec<(u16, &str, u16)> {
    (inventory.all())
        .map(|(slot, held)| (slot, held.name.as_str(), held.quantity.get()))
        .collect()
}

fn here(slot: u16) -> SlotRef {
    SlotRef {
        container: Container::Player,
        slot,
    }
}

fn seen(inventory: &Inventory, slot: u16) -> Seen {
    let held = inventory.get(slot).unwrap();
    Seen {
        at: here(slot),
        item: held.item,
        count: held.quantity,
        revision: inventory.revision(),
    }
}

/// Plans `action` on a screen that shows the hotbar, the bag and every slot, and applies it.
fn act(inventory: &mut Inventory, action: &SlotAction) -> Result<(), Rejected> {
    let rules = Rules {
        items: &CONTENT.items,
        slots: SLOTS,
        groups: &[
            (SlotHolder::Player, 3),
            (SlotHolder::Worn, 3),
            (SlotHolder::Player, 6),
        ],
        shown: &[0, 1, 2],
        worn: Some(worn()),
        grid: None,
        recipes: None,
        catalogue: true,
        drawn: Drawn::ALL,
        owner: owner(),
        other: None,
        ground: None,
    };
    let mut next = 1_000;
    let planned = plan(inventory, &rules, action, || {
        next += 1;
        ItemId::new(next)
    })?;
    if let Planned::Ops(ops) = planned {
        for op in &ops {
            actions::apply(inventory, op);
        }
    }
    Ok(())
}

#[test]
fn a_thing_goes_in_its_slot_alone_and_in_no_other() {
    let start = [(0, RING, 3), (1, HAT, 1), (2, PLAIN, 1)];
    let mut mine = inventory(&start);
    let moved = |mine: &Inventory, from, to| SlotAction::Move {
        from: seen(mine, from),
        to: here(to),
        count: mine.get(from).unwrap().quantity,
    };
    // One of a stack is put on, the rest stays.
    let ring = moved(&mine, 0, on(1));
    act(&mut mine, &ring).unwrap();
    let hat = moved(&mine, 1, on(0));
    act(&mut mine, &hat).unwrap();
    assert_eq!(
        all(&mine),
        [
            (0, RING, 2),
            (2, PLAIN, 1),
            (on(0), HAT, 1),
            (on(1), RING, 1)
        ]
    );
    let before = mine.clone();
    for (from, to) in [
        (0, on(0)),
        (2, on(2)),
        (on(1), on(0)),
        (0, on(3)),
        (0, on(1)),
        (0, u16::MAX),
    ] {
        let action = moved(&mine, from, to);
        assert!(act(&mut mine, &action).is_err(), "{from} to {to}");
        assert_eq!(mine, before);
    }
    // From one of its slots to the other, and back in the bag.
    let other = moved(&mine, on(1), on(2));
    act(&mut mine, &other).unwrap();
    let off = moved(&mine, on(2), 5);
    act(&mut mine, &off).unwrap();
    assert_eq!(
        all(&mine),
        [(0, RING, 2), (2, PLAIN, 1), (5, RING, 1), (on(0), HAT, 1)]
    );
}

#[test]
fn an_exchange_leaves_one_thing_in_each_slot() {
    let mut mine = inventory(&[(0, RING, 1), (1, RING, 4), (2, HAT, 1), (on(1), RING, 1)]);
    let swap = |mine: &Inventory, from| SlotAction::Swap {
        from: seen(mine, from),
        to: here(on(1)),
    };
    let one = swap(&mine, 0);
    act(&mut mine, &one).unwrap();
    assert_eq!(mine.get(0).unwrap().item, ItemId::new(4).unwrap());
    for from in [1, 2] {
        let action = swap(&mine, from);
        assert_eq!(act(&mut mine, &action), Err(Rejected::Refused));
    }
    // Asked from the slot itself, what would come into it is judged too.
    let out = SlotAction::Swap {
        from: seen(&mine, on(1)),
        to: here(2),
    };
    assert_eq!(act(&mut mine, &out), Err(Rejected::Refused));
}

/// What gathers, sorts, spreads or makes new things never fills nor empties one of these slots.
#[test]
fn nothing_but_a_move_of_it_touches_what_is_worn() {
    let mut mine = inventory(&[
        (0, RING, 1),
        (3, RING, 1),
        (on(1), RING, 1),
        (on(2), RING, 1),
    ]);
    let gather = SlotAction::Merge {
        into: seen(&mine, 0),
    };
    act(&mut mine, &gather).unwrap();
    assert_eq!(
        all(&mine),
        [(0, RING, 2), (on(1), RING, 1), (on(2), RING, 1)]
    );
    let into = SlotAction::Merge {
        into: seen(&mine, on(1)),
    };
    assert!(act(&mut mine, &into).is_err());
    let _ = act(
        &mut mine,
        &SlotAction::Sort {
            container: Container::Player,
        },
    );
    assert_eq!(mine.worn().count(), 2);
    let everything = SlotAction::DiscardAll {
        revision: mine.revision(),
    };
    act(&mut mine, &everything).unwrap();
    assert_eq!(all(&mine), [(on(1), RING, 1), (on(2), RING, 1)]);
}

#[test]
fn a_quick_move_puts_on_and_takes_off() {
    let mut mine = inventory(&[(0, RING, 3), (4, PLAIN, 2)]);
    for left in [2, 1] {
        let quick = SlotAction::QuickMove {
            from: seen(&mine, 0),
        };
        act(&mut mine, &quick).unwrap();
        assert_eq!(mine.get(0).unwrap().quantity, count(left));
    }
    assert_eq!(mine.worn().count(), 2);
    // Every slot taken: the bag, as any other thing.
    let quick = SlotAction::QuickMove {
        from: seen(&mine, 0),
    };
    act(&mut mine, &quick).unwrap();
    assert_eq!(mine.get(0), None);
    assert_eq!(mine.worn().count(), 2);
    let off = SlotAction::QuickMove {
        from: seen(&mine, on(1)),
    };
    act(&mut mine, &off).unwrap();
    assert_eq!(mine.worn().count(), 1);
    assert_eq!(
        mine.iter()
            .map(|(_, held)| held.quantity.get())
            .sum::<u16>(),
        4
    );

    let full: Vec<(u16, &str, u16)> = (0..SLOTS).map(|slot| (slot, PLAIN, 64)).collect();
    let mut mine = inventory(&[&full[..], &[(on(0), HAT, 1)]].concat());
    let off = SlotAction::QuickMove {
        from: seen(&mine, on(0)),
    };
    assert_eq!(act(&mut mine, &off), Err(Rejected::Invalid));
}

#[test]
fn putting_on_by_use_exchanges_with_what_is_there() {
    let put = |mine: &mut Inventory, slot: u16| -> bool {
        let item = mine.get(slot).unwrap().item;
        let ops = putting_on(mine, worn(), (owner(), SLOTS), (slot, item), || {
            ItemId::new(1_000)
        });
        for op in ops.iter().flatten() {
            actions::apply(mine, op);
        }
        ops.is_some()
    };
    let mut mine = inventory(&[(0, RING, 2), (1, HAT, 1), (2, PLAIN, 1), (on(0), HAT, 1)]);
    assert!(put(&mut mine, 0) && put(&mut mine, 1));
    assert_eq!(mine.get(on(1)).unwrap().quantity, count(1));
    assert_eq!(mine.get(on(0)).unwrap().item, ItemId::new(2).unwrap());
    assert_eq!(mine.get(1).unwrap().item, ItemId::new(4).unwrap());
    // Worn nowhere, or worn already.
    assert!(!put(&mut mine, 2) && !put(&mut mine, on(0)));

    // One of several takes the place of another, which needs a slot to go to.
    let mut mine = inventory(&[(0, RING, 2), (on(1), RING, 1), (on(2), RING, 1)]);
    assert!(put(&mut mine, 0));
    assert_eq!(mine.get(1).unwrap().item, ItemId::new(2).unwrap());
    let mut full: Vec<(u16, &str, u16)> = (0..SLOTS).map(|slot| (slot, RING, 2)).collect();
    full.extend([(on(1), RING, 1), (on(2), RING, 1)]);
    let mut mine = inventory(&full);
    let before = mine.clone();
    assert!(!put(&mut mine, 0));
    assert_eq!(mine, before);
}

/// Settles `stacks` and says what is where, each by its number, and what the database was told.
fn settled(stacks: &[(u16, &str, u16)]) -> (Vec<(u16, u64)>, usize) {
    let mut mine = inventory(stacks);
    let mut saves = ChunkSaves::default();
    let moved = settle(&mut mine, worn(), (owner(), SLOTS), &mut saves);
    let told = saves.pending_item_ops().len();
    assert_eq!((moved, mine.revision()), (told > 0, u32::from(told > 0)));
    let held = mine.all().map(|(slot, held)| (slot, held.item.get()));
    (held.collect(), told)
}

/// Another pack changed the numbers: each is found by the name of the slot its item says.
#[test]
fn what_a_change_of_packs_moved_goes_back_where_it_is_worn() {
    // Each in the place of another, or in a slot that is no more.
    let (held, told) = settled(&[(on(0), RING, 1), (on(1), HAT, 1), (on(9), RING, 1)]);
    assert_eq!((held, told), (vec![(on(0), 2), (on(1), 3), (on(2), 1)], 3));
    let (held, told) = settled(&[(on(0), RING, 1), (on(1), HAT, 1), (on(2), RING, 1)]);
    assert_eq!((held, told), (vec![(on(0), 2), (on(1), 1), (on(2), 3)], 1));
    // Nothing to do, nothing told.
    let (held, told) = settled(&[(0, PLAIN, 3), (on(0), HAT, 1), (on(2), RING, 1)]);
    assert_eq!((held.len(), told), (3, 0));
    // An item that is worn nowhere now, one that the content lost, and one ring too many.
    let (held, _) = settled(&[
        (0, PLAIN, 1),
        (on(0), PLAIN, 1),
        (on(1), "gone:thing", 1),
        (on(2), RING, 1),
        (on(3), RING, 1),
        (on(4), RING, 1),
    ]);
    assert_eq!(held.len(), 6);
    let bag: Vec<u16> = (held.iter().map(|(slot, _)| *slot))
        .filter(|slot| *slot < FIRST_GRID_SLOT)
        .collect();
    assert_eq!(bag, [0, 1, 2, 3]);
    assert_eq!(held[4].0, on(1));
    assert_eq!(held[5].0, on(2));
}

/// Kept, giving nothing, until there is room.
#[test]
fn what_has_no_place_waits_for_room() {
    let mut stacks: Vec<(u16, &str, u16)> = (0..SLOTS).map(|slot| (slot, PLAIN, 64)).collect();
    stacks.push((on(1), PLAIN, 1));
    assert_eq!(settled(&stacks).1, 0);
    let mut game = app(&stacks);
    game.app.update();
    let changed = |game: &Game| {
        let player = game.app.world().entity(game.player);
        player.get_ref::<Inventory>().unwrap().last_changed()
    };
    // Not marked changed, which would have it tried at every frame.
    let before = changed(&game);
    game.app.update();
    assert_eq!(game.held().worn().count(), 1);
    assert_eq!(changed(&game), before);

    let destroyed = ItemOp::Destroy {
        from: SavedStack {
            item: game.held().get(3).unwrap().item,
            at: ItemSlot {
                owner: owner(),
                slot: 3,
            },
            quantity: count(64),
        },
        count: count(64),
    };
    let mut held = (game.app.world_mut().get_mut::<Inventory>(game.player)).unwrap();
    actions::apply(&mut held, &destroyed);
    game.app.update();
    assert_eq!(game.held().worn().count(), 0);
    assert_eq!(game.held().get(3).unwrap().quantity, count(1));
}

/// What cannot be journaled is not moved, nor forgotten: it is put in place once the world saves again.
#[test]
fn what_is_astray_waits_for_the_saves() {
    let mut game = app(&[(on(0), RING, 1)]);
    (game.app.world_mut().resource_mut::<ChunkSaves>()).halt("test");
    game.app.update();
    game.app.update();
    assert_eq!(all(game.held()), [(on(0), RING, 1)]);
    game.app.insert_resource(ChunkSaves::default());
    game.app.update();
    assert_eq!(all(game.held()), [(on(1), RING, 1)]);
    assert!(!game.app.world().entity(game.player).contains::<Unsettled>());
}

/// The others are told what lies in its place, broken or not, in the order of the slots: at its player's turn alone,
/// and nothing while it wears the same.
#[test]
fn the_others_are_told_what_a_player_wears() {
    const EVERY: u32 = 3;
    // How many times that was written in `ticks`, the hat put on or taken off before each if `moving`.
    fn told(game: &mut Game, ticks: u32, moving: bool) -> usize {
        let written = |game: &Game| {
            let player = game.app.world().entity(game.player);
            player.get_ref::<PlayerWorn>().unwrap().last_changed()
        };
        let mut times = 0;
        for _ in 0..ticks {
            if moving {
                let world = game.app.world_mut();
                let mut held = world.get_mut::<Inventory>(game.player).unwrap();
                let (from, to) = match held.get(0) {
                    Some(_) => (0, on(0)),
                    None => (on(0), 0),
                };
                let action = SlotAction::Move {
                    from: seen(&held, from),
                    to: here(to),
                    count: NonZeroU16::MIN,
                };
                act(&mut held, &action).unwrap();
            }
            let before = written(game);
            game.app.world_mut().resource_mut::<Tick>().0 += 1;
            game.app.update();
            times += usize::from(written(game) != before);
        }
        times
    }
    fn shown(game: &Game) -> Vec<&'static str> {
        let worn = (game.app.world().get::<PlayerWorn>(game.player)).unwrap();
        (worn.items.as_slice().iter())
            .map(|&item| CONTENT.items.get(item).unwrap().name.as_str())
            .collect()
    }
    let mut game = app(&[(0, HAT, 1), (2, PLAIN, 1), (on(1), RING, 1)]);
    game.app
        .init_resource::<Tick>()
        .insert_resource(GazeLimits { every: EVERY })
        .add_systems(Update, show_worn.after(put_in_place));
    assert_eq!(told(&mut game, EVERY, false), 1);
    assert_eq!(shown(&game), [RING]);
    assert_eq!(told(&mut game, 10 * EVERY, false), 0);

    // An even number of changes, more than are told: it ends as it began.
    let times = told(&mut game, 10 * EVERY, true);
    assert!((1..=10).contains(&times), "{times}");
    told(&mut game, EVERY, false);
    assert_eq!(shown(&game), [RING]);
    let times = told(&mut game, 1, true) + told(&mut game, EVERY, false);
    assert_eq!((times, shown(&game)), (1, vec![HAT, RING]));

    // What is not in its place gives nothing, and is not seen.
    let world = game.app.world_mut();
    world.resource_mut::<ChunkSaves>().halt("test");
    let mut held = world.get_mut::<Inventory>(game.player).unwrap();
    *held = inventory(&[(on(0), RING, 1)]);
    told(&mut game, EVERY, false);
    assert!(shown(&game).is_empty());
}

struct Game {
    app: App,
    player: Entity,
}

impl Game {
    fn held(&self) -> &Inventory {
        self.app.world().get::<Inventory>(self.player).unwrap()
    }
}

/// A player with these stacks, in an app that puts things back and wears them.
fn app(stacks: &[(u16, &str, u16)]) -> Game {
    let manifest = parse_manifest(MANIFEST).unwrap();
    let harms = HarmSource {
        dir: "content/m",
        manifest: &manifest,
        files: &[
            ("blow.ron", r#"(takes_from: "m:life")"#),
            ("arrow.ron", r#"(takes_from: "m:life", kind_of: "m:blow")"#),
            ("cold.ron", r#"(takes_from: "m:life")"#),
        ],
    };
    let harms = load_harms(&[harms], &CONTENT).unwrap();
    let touch = TouchRules::new(&CONTENT.rules.touch, &harms, &CONTENT.registry);
    let names = GaugeNames(CONTENT.gauges.table());
    let mut app = App::new();
    app.insert_resource(BodyRules::new(
        FlowRules::default().into(),
        touch.into(),
        &names,
    ))
    .insert_resource(Items(CONTENT.items.clone()))
    .insert_resource(WornItems(Arc::new(worn().clone())))
    .insert_resource(InventoryLimits {
        slots: SLOTS,
        ..InventoryLimits::default()
    })
    .init_resource::<ItemIds>()
    .init_resource::<ChunkSaves>()
    .add_systems(Update, put_in_place)
    .add_observer(wear_by_harm);
    let session = SessionPlayer {
        player: PlayerId::FIRST,
        session: PlayerSession::FIRST,
    };
    let player = app.world_mut().spawn((session, inventory(stacks))).id();
    Game { app, player }
}

/// What was asked: the item, its slot, the one it comes from, and whether it is put on.
type Asked = Arc<Mutex<Vec<(String, u16, Option<u16>, bool)>>>;

/// Lets nobody put `keeps_off` on, and keeps what it is asked.
struct Keeps {
    keeps_off: &'static str,
    asked: Asked,
}

impl LetsWear for Keeps {
    fn lets_wear(&mut self, _: &mut VoxelWorld, wearing: &Wearing<'_>) -> bool {
        // The inventory is the one before the action.
        if let Some(from) = wearing.from {
            assert_eq!(wearing.inventory.get(from).unwrap().name, wearing.item);
        }
        let asked = (
            wearing.item.to_owned(),
            wearing.slot,
            wearing.from,
            wearing.put_on,
        );
        self.asked.lock().unwrap().push(asked);
        !(wearing.put_on && wearing.item == self.keeps_off)
    }
}

/// What was told: the item, its place, its slot, and whether it is on.
#[derive(Resource, Default)]
struct Heard(Vec<(String, String, u16, bool)>);

/// [`app`] whose player has open a screen with all its slots, the hats being kept off, and that tells what is
/// worn.
fn playing(stacks: &[(u16, &str, u16)]) -> (Game, Asked) {
    let mut game = app(stacks);
    let asked = Asked::default();
    let judge = Keeps {
        keeps_off: HAT,
        asked: Arc::clone(&asked),
    };
    let screen = CONTENT.screens.number_of("m:bag");
    game.app
        .insert_resource(WornJudge(Some(Box::new(judge))))
        // Never one of those the stacks have.
        .insert_resource(ItemIds::of(1_000..2_000))
        .insert_resource(PackScreens {
            defs: CONTENT.screens.clone(),
            inventory: screen,
        })
        .init_resource::<SlotActionLimits>()
        .init_resource::<Containers>()
        .init_main::<RealmBlocks>()
        .init_resource::<Tick>()
        .init_resource::<Heard>()
        .init_resource::<crate::screens::Lists>()
        .add_systems(Update, apply_ui_requests.before(put_in_place))
        .add_systems(Update, tell_worn.after(put_in_place))
        .add_observer(
            |changed: On<'_, '_, WornChanged>, mut heard: ResMut<'_, Heard>| {
                let (item, place) = (changed.item.clone(), changed.place.clone());
                heard.0.push((item, place, changed.slot, changed.on));
            },
        );
    let mut session = (game.app.world_mut()).get_mut::<ScreenSession>(game.player);
    session.as_mut().unwrap().open(screen.unwrap());
    game.app.update();
    (game, asked)
}

impl Game {
    fn request(&mut self, action: SlotAction) {
        let mut requests = (self.app.world_mut())
            .get_mut::<UiRequests>(self.player)
            .unwrap();
        requests.push(UiRequest::Slot(action));
        self.app.update();
    }

    fn swap(&mut self, from: u16, to: u16) {
        let from = seen(self.held(), from);
        self.request(SlotAction::Swap { from, to: here(to) });
    }

    fn heard(&mut self) -> Vec<(String, String, u16, bool)> {
        std::mem::take(&mut self.app.world_mut().resource_mut::<Heard>().0)
    }
}

#[test]
fn what_a_player_would_put_on_or_take_off_is_asked_before_and_told_after() {
    let (mut game, asked) = playing(&[(0, RING, 2), (1, HAT, 1), (on(0), HAT, 1)]);
    let taken = |asked: &Asked| std::mem::take(&mut *asked.lock().unwrap());
    let ring = |slot, from, put_on| (RING.to_owned(), slot, from, put_on);
    let told = |slot, on| (RING.to_owned(), "m:finger".to_owned(), slot, on);
    // What one comes with is not told.
    assert_eq!(game.heard(), []);
    // One of two.
    let from = seen(game.held(), 0);
    let part = SlotAction::Move {
        from,
        to: here(on(1)),
        count: count(1),
    };
    game.request(part);
    assert_eq!(taken(&asked), [ring(on(1), Some(0), true)]);
    assert_eq!(game.heard(), [told(on(1), true)]);
    // From one of its slots to the other, it stays on.
    game.request(SlotAction::Move {
        from: seen(game.held(), on(1)),
        to: here(on(2)),
        count: count(1),
    });
    let worn: Vec<u16> = game.held().worn().map(|(slot, _)| slot).collect();
    assert_eq!(worn, [0, 2], "the hat, then the ring");
    assert_eq!((taken(&asked), game.heard()), (vec![], vec![]));
    // In the place of another, which is asked and told first.
    game.swap(0, on(2));
    let both = [ring(on(2), None, false), ring(on(2), Some(0), true)];
    assert_eq!(taken(&asked), both);
    assert_eq!(game.heard(), [told(on(2), false), told(on(2), true)]);
    // One refusal keeps the whole action, what would come off included.
    let before = game.held().clone();
    game.swap(1, on(0));
    let asked: Vec<bool> = (taken(&asked).into_iter())
        .map(|(.., put_on)| put_on)
        .collect();
    assert_eq!(asked, [false, true]);
    assert_eq!(game.held(), &before);
    assert_eq!(game.heard(), []);
    let requests = game.app.world().get::<UiRequests>(game.player).unwrap();
    assert_eq!(requests.refused, 1);
}

/// Neither asked nor refused, but told: what a death, a mode or a script does.
#[test]
fn what_goes_without_its_player_is_told_and_not_asked() {
    let (mut game, asked) = playing(&[(on(0), HAT, 1), (on(1), RING, 1)]);
    let mut held = (game.app.world_mut().get_mut::<Inventory>(game.player)).unwrap();
    *held = Inventory::default();
    game.app.update();
    let gone: Vec<(String, u16, bool)> = (game.heard().into_iter())
        .map(|(item, _, slot, on)| (item, slot, on))
        .collect();
    assert_eq!(
        gone,
        [
            (HAT.to_owned(), on(0), false),
            (RING.to_owned(), on(1), false)
        ]
    );
    assert!(asked.lock().unwrap().is_empty());
    // An inventory that changes otherwise tells nothing.
    let mut held = (game.app.world_mut().get_mut::<Inventory>(game.player)).unwrap();
    *held = inventory(&[(0, HAT, 1), (3, PLAIN, 2)]);
    game.app.update();
    assert_eq!(game.heard(), []);
}

/// Refused, a use does nothing and takes no id.
#[test]
fn what_is_refused_by_use_leaves_everything_as_it_was() {
    let mut game = app(&[(0, RING, 2), (on(1), RING, 1), (on(2), RING, 1)]);
    let before = game.held().clone();
    let player = game.player;
    let mut put = |refuses: bool| {
        let ring = ItemId::new(1).unwrap();
        let mut asked = Vec::new();
        let done = move |mut items: ItemSystem<'_, '_>| {
            let done = items.put_on(player, (0, ring), |wearing| {
                asked.push((wearing.slot, wearing.from, wearing.put_on));
                !(refuses && wearing.put_on)
            });
            (done, std::mem::take(&mut asked))
        };
        game.app.world_mut().run_system_once(done).unwrap()
    };
    let both = vec![(on(1), None, false), (on(1), Some(0), true)];
    assert_eq!(put(true), (false, both.clone()));
    assert!(!put(true).0);
    let ids = game.app.world_mut().resource_mut::<ItemIds>().allocate();
    assert_eq!((game.held(), ids), (&before, ItemId::new(1)));
    let saves = game.app.world().resource::<ChunkSaves>();
    assert!(saves.pending_item_ops().is_empty());
}

/// By the nearest kind it names, only in its slot, and no more once it is worn out.
#[test]
fn a_harm_wears_what_is_worn_against_it() {
    let mut game = app(&[(0, HAT, 1), (on(0), HAT, 1), (on(1), RING, 1)]);
    let strike = |game: &mut Game, harm: &str| {
        let harm = game.app.world().resource::<BodyRules>().touch.kind(harm);
        let (player, harm) = (game.player, harm.unwrap());
        game.app.world_mut().trigger(Struck { player, harm });
        let wear = |slot| game.held().get(slot).unwrap().wear;
        (wear(0), wear(on(0)))
    };
    assert_eq!(strike(&mut game, "m:blow"), (0, 2));
    assert_eq!(strike(&mut game, "m:cold"), (0, 2));
    assert_eq!(strike(&mut game, "m:arrow"), (0, 4));
    // It has one use left: that one is its last, and it stays where it is.
    assert_eq!(strike(&mut game, "m:blow"), (0, 5));
    assert_eq!(strike(&mut game, "m:blow"), (0, 5));
}

/// Broken and put on by its use in one frame, a tool pays for the block where it is now.
#[test]
fn a_tool_put_on_as_it_mines_pays_all_the_same() {
    let hat = CONTENT.items.id_of(HAT).unwrap();
    let after = |stacks: &[(u16, &str, u16)]| {
        let mut game = app(stacks);
        let player = game.player;
        let mined = move |mut items: ItemSystem<'_, '_>| items.wear(player, hat, 0);
        game.app.world_mut().run_system_once(mined).unwrap();
        let worn_by = |(slot, held): (u16, &HeldStack)| (slot, held.wear);
        game.held().all().map(worn_by).collect::<Vec<_>>()
    };
    assert_eq!(after(&[(on(0), HAT, 1)]), [(on(0), 1)]);
    // What is carried pays first.
    assert_eq!(after(&[(4, HAT, 1), (on(0), HAT, 1)]), [(4, 1), (on(0), 0)]);
}

/// Each in its own slot gives, as often as it is worn, and nothing once it is worn out or elsewhere.
#[test]
fn what_is_worn_gives_from_its_slot_alone() {
    let kinds = GivenKinds::of_worn(&[(RING, &[7]), (HAT, &[7])]);
    let items = WornItems(Arc::new(worn().clone()));
    let given = |mine: &Inventory| {
        given_by(
            (mine, Some(SelectedSlot(0))),
            &CONTENT.items,
            (&kinds, Some(&items), None),
        )
    };
    let times = |times: usize| ItemsGive::of(std::iter::repeat_n(7, times));
    let mut mine = inventory(&[
        (0, RING, 1),
        (on(0), HAT, 1),
        (on(1), RING, 1),
        (on(2), RING, 1),
    ]);
    assert_eq!(given(&mine), times(3));
    let hat = mine.stacks.get_mut(&on(0)).unwrap();
    hat.wear = 5;
    assert_eq!(given(&mine), times(2));
    assert_eq!(
        given(&inventory(&[(on(0), RING, 1), (0, RING, 1)])),
        times(0)
    );
}

/// What pays, counts and makes sees only what is carried; what is told, dropped and set aside sees all.
#[test]
fn what_is_worn_is_not_carried() {
    let mine = inventory(&[(0, RING, 2), (on(1), RING, 1)]);
    assert_eq!(super::super::plain(&mine, u16::MAX, RING), 2);
    assert_eq!(sync::shown(&mine, &CONTENT.items).len(), 2);
    let mut game = app(&[(0, RING, 2), (on(1), RING, 1)]);
    let ring = CONTENT.items.id_of(RING).unwrap();
    let player = game.player;
    let took = game
        .app
        .world_mut()
        .run_system_once(move |mut items: ItemSystem<'_, '_>| {
            let mut changes = Changes::default();
            let more = items.take(&mut changes, player, ring, 3);
            let mut changes = Changes::default();
            let all = items.take(&mut changes, player, ring, 2);
            items.commit(&mut changes).unwrap();
            (more.is_ok(), all.is_ok())
        })
        .unwrap();
    assert_eq!(took, (false, true));
    assert_eq!(all(game.held()), [(on(1), RING, 1)]);
}

proptest! {
    /// Whatever was saved in these slots, no stack is lost, doubled or cut, and settling again does nothing.
    #[test]
    fn settling_keeps_every_stack(
        stacks in proptest::collection::btree_map(
            prop_oneof![0..SLOTS, (0..34_u16).prop_map(on)],
            (0..4_usize, 1..3_u16),
            0..40,
        ),
    ) {
        let names = [RING, HAT, PLAIN, "gone:thing"];
        let stacks: Vec<(u16, &str, u16)> = (stacks.into_iter())
            .map(|(slot, (name, quantity))| (slot, names[name], quantity))
            .collect();
        let mut mine = inventory(&stacks);
        let sorted = |held: &Inventory| {
            let mut all: Vec<(u64, u16)> = (held.all())
                .map(|(_, held)| (held.item.get(), held.quantity.get()))
                .collect();
            all.sort_unstable();
            all
        };
        let before = sorted(&mine);
        let mut saves = ChunkSaves::default();
        settle(&mut mine, worn(), (owner(), SLOTS), &mut saves);
        prop_assert_eq!(sorted(&mine), before);
        prop_assert!(!settle(&mut mine, worn(), (owner(), SLOTS), &mut saves));
        // One left astray has no free slot of its own, nor any in the bag.
        for (number, held) in mine.worn().filter(|&at| !in_place(worn(), at)) {
            prop_assert!(mine.free_slot(SLOTS).is_none(), "{} in {number}", held.name);
        }
    }
}
