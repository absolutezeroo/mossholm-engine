//! What the button does with a weapon in hand: its pace, its chain, when it mines, and what the server is told.

use bevy::ecs::system::RunSystemOnce;
use game_content::items::StrikeBlow;
use game_content::modes::{ModeRules, ModeTable};
use game_sim::{GameModes, MoveState, SimVel};
use game_voxel::{ChunkPos, ChunkStorage, SUB_BLOCK_UNITS};

use super::*;
use crate::net::players::smoothing::Body;

const SWORD: Held = (0, Some(ItemTypeId(7)));
const OTHER: Held = (1, Some(ItemTypeId(8)));
const PRESSED: Button = Button {
    held: true,
    pressed: true,
};
const HELD: Button = Button {
    held: true,
    pressed: false,
};
const FREE: Button = Button {
    held: false,
    pressed: false,
};

/// Two blows: 15 ticks and 24 ticks before the next one, landing after 5 and 8.
fn chain() -> Strikes {
    let blow = |arc, every_ms, lands_ms| StrikeBlow {
        arc,
        every_ms,
        lands_ms,
    };
    Strikes {
        reach: 3 * SUB_BLOCK_UNITS,
        chain_ms: 600,
        blows: vec![blow(50, 500, 167), blow(110, 800, 267)],
    }
}

/// The ticks of `100..100 + ticks` in which a blow begins, the button being as `button` says in each.
fn begins(striking: &mut Striking, ticks: u32, button: impl Fn(u32) -> Button) -> Vec<u32> {
    let strikes = chain();
    (0..ticks)
        .filter(|&tick| {
            // Two frames in each tick: nothing begins twice.
            let now = Tick(100 + tick);
            let began = striking.step(button(tick), Some((SWORD, &strikes)), now, |_| {
                Press::Strikes
            });
            let again = striking.step(
                Button {
                    pressed: false,
                    ..button(tick)
                },
                Some((SWORD, &strikes)),
                now,
                |_| panic!("asked at a press alone"),
            );
            assert!(!again);
            began
        })
        .collect()
}

#[test]
fn the_button_held_down_goes_on_at_the_pace_of_the_chain() {
    let mut striking = Striking::default();
    let button = |tick| if tick == 0 { PRESSED } else { HELD };
    assert_eq!(begins(&mut striking, 70, button), [0, 15, 39, 54]);
}

/// Pressed at every tick or once a blow: as fast. One waits, not several, though the button is let go.
#[test]
fn pressing_fast_wins_nothing() {
    assert_eq!(
        begins(&mut Striking::default(), 50, |_| PRESSED),
        [0, 15, 39]
    );
    let taps = |tick| if tick < 6 { PRESSED } else { FREE };
    assert_eq!(begins(&mut Striking::default(), 60, taps), [0, 15]);
    // Held for a moment and let go before the next one: one blow.
    let short = |tick| match tick {
        0 => PRESSED,
        1..10 => HELD,
        _ => FREE,
    };
    assert_eq!(begins(&mut Striking::default(), 60, short), [0]);
}

#[test]
fn a_press_that_finds_nobody_mines_until_it_is_let_go() {
    let (mut striking, strikes) = (Striking::default(), chain());
    let hand = Some((SWORD, &strikes));
    assert!(!striking.step(PRESSED, hand, Tick(100), |_| Press::Mines));
    assert!(!striking.strikes);
    assert!(!striking.step(HELD, hand, Tick(101), |_| Press::Strikes));
    assert!(!striking.strikes, "whoever comes by since");
    striking.step(FREE, hand, Tick(102), |_| Press::Strikes);
    assert!(striking.step(PRESSED, hand, Tick(103), |_| Press::Strikes));
    assert!(striking.strikes);
}

/// Failed otherwise: a tool pressed at the sky and brought to a block, the button held, mined nothing.
#[test]
fn a_swing_into_the_air_is_one_and_leaves_the_button_to_mine() {
    let (mut striking, strikes) = (Striking::default(), chain());
    let hand = Some((SWORD, &strikes));
    assert!(striking.step(PRESSED, hand, Tick(100), |_| Press::Swings));
    assert!(!striking.strikes);
    for tick in 101..140 {
        assert!(!striking.step(HELD, hand, Tick(tick), |_| Press::Strikes));
    }
    // Pressed before the last one is over, it does not wait.
    assert!(striking.step(PRESSED, hand, Tick(140), |_| Press::Swings));
    assert!(!striking.step(PRESSED, hand, Tick(142), |_| Press::Swings));
    assert!(!striking.step(HELD, hand, Tick(180), |_| Press::Strikes));
}

/// The blow that comes says how wide it looks; another item, or too long a wait, begins the chain again.
#[test]
fn the_chain_goes_on_and_begins_again() {
    let strikes = chain();
    let arc_at = |striking: &mut Striking, held, tick| {
        let mut asked = None;
        striking.step(PRESSED, Some((held, &strikes)), Tick(tick), |arc| {
            asked = Some(arc);
            Press::Strikes
        });
        striking.step(FREE, Some((held, &strikes)), Tick(tick), |_| Press::Strikes);
        asked.unwrap()
    };
    let mut striking = Striking::default();
    assert_eq!(arc_at(&mut striking, SWORD, 100), 50);
    assert_eq!(arc_at(&mut striking, SWORD, 115), 110);
    assert_eq!(arc_at(&mut striking, SWORD, 139), 50);
    assert_eq!(arc_at(&mut striking, OTHER, 154), 50);
    // The pace and the 18 ticks of the chain, then one more.
    assert_eq!(arc_at(&mut striking, OTHER, 154 + 15 + 18), 110);
    assert_eq!(arc_at(&mut striking, OTHER, 187 + 24 + 18 + 1), 50);
}

/// What was put away strikes no more, and what comes in its place does not mine by the same press.
#[test]
fn what_is_put_away_strikes_nobody() {
    let (mut striking, strikes) = (Striking::default(), chain());
    let hand = Some((SWORD, &strikes));
    assert!(striking.step(PRESSED, hand, Tick(100), |_| Press::Strikes));
    assert!(
        !striking.step(PRESSED, hand, Tick(103), |_| Press::Strikes),
        "waits"
    );
    assert!(!striking.step(HELD, None, Tick(104), |_| Press::Strikes));
    assert!(striking.strikes && !striking.waits);
    assert!(!striking.step(HELD, None, Tick(120), |_| Press::Strikes));
    // A press of its own is another matter.
    assert!(!striking.step(PRESSED, None, Tick(121), |_| Press::Strikes));
    assert!(!striking.strikes);
}

#[test]
fn it_is_under_way_until_it_lands_and_lands_once() {
    let (mut striking, strikes) = (Striking::default(), chain());
    assert_eq!(
        (striking.under_way(Tick(9)), striking.landed(Tick(9))),
        (None, 0)
    );
    striking.step(PRESSED, Some((SWORD, &strikes)), Tick(100), |_| {
        Press::Strikes
    });
    let under_way = |spent| {
        Some(UnderWay {
            start: 1,
            spent,
            needed: 5,
        })
    };
    assert_eq!(striking.under_way(Tick(100)), under_way(0));
    assert_eq!(striking.landed(Tick(104)), 0);
    assert_eq!(striking.under_way(Tick(104)), under_way(4));
    assert_eq!(striking.under_way(Tick(105)), None);
    assert_eq!(
        (striking.landed(Tick(105)), striking.landed(Tick(300))),
        (1, 1)
    );
}

/// Failed otherwise: after a jump back of the clock no blow began before the clock caught up.
#[test]
fn the_pace_follows_the_clocks_jump() {
    let strikes = chain();
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::app_state::plugin, plugin));
    let press = |app: &mut App, tick| {
        let mut striking = app.world_mut().resource_mut::<Striking>();
        striking.step(PRESSED, Some((SWORD, &strikes)), Tick(tick), |_| {
            Press::Strikes
        })
    };
    assert!(press(&mut app, 100));
    app.world_mut().trigger(LocalTimelineShift { delta: -20 });
    assert!(!press(&mut app, 94));
    assert!(press(&mut app, 95));
}

/// What the server would judge by: the item's own blows, else the bare hand's.
#[test]
fn a_hand_strikes_with_what_it_holds_or_bare() {
    use crate::player::control::HotbarSlot;
    let shipped = game_content::test_support::shipped();
    let items = Items(shipped.items.clone());
    let sword = items.id_of("mossholm_survival:iron_sword").unwrap();
    let stick = items.id_of("mossholm_survival:stick").unwrap();
    let own = items.get(sword).unwrap().strikes.as_ref();
    let hand = items.hand();
    assert!(own.is_some() && hand.is_some() && own != hand);
    let slot = |item, worn_out, count| HotbarSlot {
        block: None,
        item,
        worn_out,
        count,
    };
    let slots = vec![
        slot(Some(sword), false, 1),
        slot(Some(sword), true, 1),
        slot(Some(sword), false, 2),
        slot(Some(stick), false, 9),
        slot(None, false, 0),
    ];
    let world = VoxelWorld::default();
    let strikes = |free_items, may| {
        let hotbar = Hotbar {
            slots: slots.clone(),
            free_items,
        };
        [0, 1, 2, 3, 4].map(|slot| {
            let before = Before {
                world: &world,
                blocks: &shipped.registry,
                camera: None,
                block: None,
                hotbar: &hotbar,
                slot,
                items: Some(&items),
                may,
                hands: HandsChange::default(),
            };
            before.weapon().map(|((_, strikes), by_itself)| {
                assert_eq!(by_itself, Some(strikes) == own);
                by_itself
            })
        })
    };
    let [own, bare] = [Some(true), Some(false)];
    assert_eq!(strikes(false, true), [own, bare, bare, bare, bare]);
    assert_eq!(strikes(true, true), [own, own, own, bare, bare]);
    assert_eq!(strikes(false, false), [None; 5], "its mode does not let it");
}

/// Whether a press of a bare hand strikes, with a player drawn two blocks before the eyes and a block `block` blocks
/// away: where players harm one another as `harm` says, that player being of the mode `mode`, and dead or not.
fn strikes_a_player(harm: bool, (mode, dead): (u8, bool), block: f32) -> bool {
    let shipped = game_content::test_support::shipped();
    let (registry, items) = (shipped.registry, Items(shipped.items));
    let mut voxels = VoxelWorld::default();
    for (x, z) in [(-1, -1), (-1, 0), (0, -1), (0, 0)] {
        voxels.insert_chunk(ChunkPos::new(x, 0, z), ChunkStorage::default());
    }
    let spared = ModeRules {
        harmed: false,
        ..ModeRules::PLAIN
    };
    let modes = [("a:plain", ModeRules::PLAIN), ("a:spared", spared)];
    let modes = modes.map(|(name, rules)| (name.to_owned(), rules));
    let mut world = World::new();
    world.insert_resource(GameModes(ModeTable::new(modes.into(), None).unwrap()));
    world.init_resource::<Striking>();
    world.init_resource::<Bodies>();
    world.insert_resource(PlayersHarmPlayers(harm));
    let own = SubBlockPos::new(0, 0, 0);
    world.spawn((LocalPlayer, SimPos(own)));
    let body = Body {
        pos: SimPos(SubBlockPos {
            z: -2 * SUB_BLOCK_UNITS,
            ..own
        }),
        vel: SimVel::default(),
        movement: MoveState::default(),
        held: None,
    };
    let abilities = MoveAbilities {
        inert: dead,
        ..MoveAbilities::default()
    };
    world.spawn((OtherPlayer::drawn_as(body), PlayerMode(mode), abilities));
    let mut camera = OrbitCamera::default();
    (camera.yaw, camera.pitch) = (0.0, 0.0);
    let presses = move |mut fighting: Fighting<'_, '_>, mut senders: Senders<'_, '_>| {
        let before = Before {
            world: &voxels,
            blocks: &registry,
            camera: Some(&camera),
            block: Some(block),
            hotbar: &Hotbar::default(),
            slot: 0,
            items: Some(&items),
            may: true,
            hands: HandsChange::default(),
        };
        fighting.press(PRESSED, &before, Tick(100), &mut senders)
    };
    world.run_system_once(presses).unwrap()
}

/// Whoever may not be struck stops no pickaxe: the block behind is mined.
#[test]
fn a_press_strikes_a_player_only_where_it_may_be_harmed() {
    let (alive, dead, spared) = ((0, false), (0, true), (1, false));
    assert!(strikes_a_player(true, alive, 2.5));
    assert!(!strikes_a_player(true, alive, 1.0), "a block before it");
    assert!(!strikes_a_player(false, alive, 2.5), "not in this world");
    assert!(!strikes_a_player(true, dead, 2.5));
    assert!(!strikes_a_player(true, spared, 2.5), "its mode spares it");
}

/// Hands that a status slows, or hurries, keep the chain and its order: the blow lands, then the next one begins.
#[test]
fn a_status_changes_the_pace_of_the_blows() {
    let button = |tick| if tick == 0 { PRESSED } else { HELD };
    let begins_with = |recover| {
        let mut striking = Striking {
            hands: HandsChange {
                recover,
                ..HandsChange::default()
            },
            ..Striking::default()
        };
        let begins = begins(&mut striking, 70, button);
        let last = striking.last.unwrap();
        assert!(last.lands <= last.every);
        begins
    };
    // 15 and 24 ticks, twice as fast: 8 and 12; at half the speed: 30 and 48.
    assert_eq!(begins_with(100)[..5], [0, 8, 20, 28, 40]);
    assert_eq!(begins_with(-50), [0, 30]);
}
