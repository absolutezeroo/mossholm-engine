//! What the button does with a weapon in hand: its pace, its chain, when it mines, and what the server is told.

use game_content::items::StrikeBlow;

use super::*;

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
        reach: 3 * game_voxel::SUB_BLOCK_UNITS,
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
