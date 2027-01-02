//! Holding the use button on an item that is consumed (ADR 0086). It begins when the press has nothing
//! else to do: no block that answers a use, and no place for the block the item puts down. It goes on
//! while the button is held, then begins again on the next one of the stack, once its cooldown is over.
//!
//! The time and what comes of it are the server's: this client says when it starts and when it stops
//! (`ClientIntent::Consume`), and takes it to be over when the count the server keeps of its player
//! (`PlayerAction::consumed`) changes. Not told in time, it was refused or lost, and is asked again.
//!
//! An item that is drawn (ADR 0106) begins the same way, stays drawn for as long as the button is held, and is let go
//! with it (`ClientIntent::LetGo`). One the server does not say is drawn after a while was refused: the button does
//! nothing more until it is pressed again. What is thrown without being drawn is so once for each press.

use bevy::prelude::*;
use game_content::items::{Drawn, ItemType};
use game_net::{Act, IntentChannel, PlayerAction};
use game_protocol::ClientIntent;
use game_sim::{GaugeNames, Items, TICK_HZ, Tick, blow_ticks, is_under, status_ticks};
use game_voxel::ItemTypeId;
use lightyear::prelude::LocalTimelineShift;

use super::editing::{SelectedBlock, Senders};
use super::mining::UnderWay;
use crate::cooldowns::Cooldowns;
use crate::input::{Actions, action};
use crate::local_player::{LocalHand, LocalPlayer};
use crate::player::control::Hotbar;
use crate::session::ToldGauges;

/// The ticks between the end of one and the start of the next: the server answers no start sooner after
/// another.
const REST: u32 = TICK_HZ / 5;
/// The ticks the server has to say that what was begun is drawn.
const ANSWERED: u32 = TICK_HZ;

/// What is held to be consumed, or drawn. A change of either ends it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Held {
    slot: usize,
    item: ItemTypeId,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Progress {
    held: Held,
    since: Tick,
    /// In ticks: until it is over, or until it has all its power.
    needed: u32,
    /// Until when it shows without a word of the server.
    shown: Shown,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Shown {
    /// It is consumed: until its time is over, or the server's count of what its player consumed is no more this one.
    Consumed(u8),
    /// It is drawn: until it is let go.
    Drawn,
}

/// The item being consumed, or drawn, while the button is held on one.
#[derive(Resource, Default, Debug)]
pub struct Consuming {
    /// The button was pressed for this, and is still held.
    pressed: bool,
    progress: Option<Progress>,
    /// The tick the last one was over.
    over: Option<Tick>,
    /// The starts so far, wrapping: the last one's number.
    starts: u32,
    /// The server was told of a start, and not that it ended.
    told: bool,
}

impl Consuming {
    /// One that `item` has been drawn in since `since`.
    #[cfg(test)]
    pub(crate) fn drawing(item: ItemTypeId, since: Tick) -> Self {
        let mut consuming = Self::default();
        consuming.start(Held { slot: 0, item }, 1, since, Shown::Drawn);
        consuming
    }

    /// The use button goes down, and nothing else answers it.
    pub(super) fn press(&mut self) {
        self.pressed = true;
    }

    /// The button is held on `held`, which takes `needed` ticks, at `now`, the server's count being
    /// `count`. `may`: it may begin. Gives whether it starts: the server is to be told.
    fn hold(&mut self, held: Held, needed: u32, (now, count, may): (Tick, u8, bool)) -> bool {
        if let Some(progress) = self.progress {
            let spent = now.0.wrapping_sub(progress.since.0);
            if progress.shown == Shown::Consumed(count) && spent <= progress.needed + TICK_HZ {
                return false;
            }
            self.progress = None;
            self.over = Some(now);
        }
        may && self.start(held, needed, now, Shown::Consumed(count))
    }

    /// The button is held on `held`, which has all its power after `needed` ticks, at `now`. `told`: the server says that
    /// it is drawn. As [`Self::hold`].
    fn draw(&mut self, held: Held, needed: u32, (now, told, may): (Tick, bool, bool)) -> bool {
        if let Some(progress) = self.progress {
            if !told && now.0.wrapping_sub(progress.since.0) > ANSWERED {
                // Refused, or ended there by something else.
                (self.pressed, self.progress, self.told) = (false, None, false);
            }
            return false;
        }
        may && self.start(held, needed, now, Shown::Drawn)
    }

    /// Whether it starts: not right after the last one.
    fn start(&mut self, held: Held, needed: u32, now: Tick, shown: Shown) -> bool {
        if (self.over).is_some_and(|over| now.0.wrapping_sub(over.0) < REST) {
            return false;
        }
        self.starts = self.starts.wrapping_add(1);
        self.told = true;
        self.progress = Some(Progress {
            held,
            since: now,
            needed: needed.max(1),
            shown,
        });
        true
    }

    /// The button goes up at `now` over what is drawn: for how many ticks it was, if the server is to be told.
    fn let_go(&mut self, now: Tick) -> Option<u32> {
        let progress = self.progress?;
        self.over = Some(now);
        self.stop().then(|| now.0.wrapping_sub(progress.since.0))
    }

    /// Whether the server is to be told that it stopped: once for the starts it was told of.
    #[must_use]
    fn stop(&mut self) -> bool {
        self.pressed = false;
        self.progress = None;
        std::mem::take(&mut self.told)
    }

    /// What is consumed, or drawn.
    pub fn item(&self) -> Option<ItemTypeId> {
        self.progress.map(|progress| progress.held.item)
    }

    /// How far it is along at `now`; `None` past its time, until the server says what came of it. What is drawn has none.
    pub fn under_way(&self, now: Tick) -> Option<UnderWay> {
        let progress = self.progress?;
        let spent = now.0.wrapping_sub(progress.since.0);
        let shows = progress.shown == Shown::Drawn || spent <= progress.needed + TICK_HZ;
        shows.then_some(UnderWay {
            start: self.starts,
            spent,
            needed: progress.needed,
        })
    }
}

pub(super) fn plugin(app: &mut App) {
    crate::session::land::reset_with_land::<Consuming>(app);
    app.init_resource::<Consuming>().add_observer(shift);
}

/// Tells the server that nothing is consumed any more, if it was told of something.
pub(super) fn stop(
    consuming: &mut ResMut<'_, Consuming>,
    tick: Tick,
    senders: &mut Senders<'_, '_>,
) {
    if !consuming.pressed && consuming.progress.is_none() && !consuming.told {
        return;
    }
    if consuming.stop()
        && let Ok(mut sender) = senders.single_mut()
    {
        sender.send::<IntentChannel>(ClientIntent::Consume {
            tick: tick.0,
            item: None,
        });
    }
}

/// While the player's controls are off (a menu, the free camera, death), nothing holds the button.
pub(super) fn consume_nothing(
    tick: Option<Res<'_, Tick>>,
    mut consuming: ResMut<'_, Consuming>,
    mut senders: Senders<'_, '_>,
) {
    if let Some(tick) = tick {
        stop(&mut consuming, *tick, &mut senders);
    }
}

/// Goes on with what the button is held on. After the frame's edits: a press they took is not one.
#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system: each parameter is a resource it uses"
)]
pub(super) fn consume_in_hand(
    actions: Actions<'_, '_>,
    (selected, hotbar): (Res<'_, SelectedBlock>, Res<'_, Hotbar>),
    items: Option<Res<'_, Items>>,
    (gauges, told): (Option<Res<'_, GaugeNames>>, Option<Res<'_, ToldGauges>>),
    (tick, mut cooldowns): (Res<'_, Tick>, ResMut<'_, Cooldowns>),
    players: Query<'_, '_, &PlayerAction, With<LocalPlayer>>,
    (mut consuming, mut hand): (ResMut<'_, Consuming>, Option<ResMut<'_, LocalHand>>),
    mut senders: Senders<'_, '_>,
) {
    if !consuming.pressed {
        return;
    }
    let now = *tick;
    let in_slot = hotbar.get(selected.0);
    let held = in_slot.item.map(|item| Held {
        slot: selected.0,
        item,
    });
    // Another slot, or another item come in this one: what is in hand now was not asked for.
    let same = (consuming.progress).is_none_or(|progress| Some(progress.held) == held);
    let kind = held.and_then(|held| items.as_ref()?.get(held.item));
    let Some(((held, kind), true)) = held
        .zip(kind)
        .zip(Some(same && !actions.pressed(action::BREAK)))
    else {
        stop(&mut consuming, now, &mut senders);
        return;
    };
    let action = players.single().ok();
    let cooldown = kind.cooldown.as_ref().filter(|_| !hotbar.free_items);
    let ready = !cooldowns.waits(cooldown, now);
    let pressed = actions.pressed(action::USE);
    if kind.drawn.is_some() || kind.throws.is_some() {
        let drawn = action.is_some_and(|action| matches!(action.act, Act::Drawing { .. }));
        let does = consuming.throws(
            (held, kind),
            pressed,
            (
                now,
                drawn,
                ready && (hotbar.free_items || !in_slot.worn_out),
            ),
        );
        if let Some(intent) = does.tells
            && let Ok(mut sender) = senders.single_mut()
        {
            sender.send::<IntentChannel>(intent);
        }
        if does.leaves {
            if let Some(cooldown) = cooldown {
                cooldowns.sent(cooldown, now);
            }
            // The arm goes at once: what comes of it is the server's word.
            if let Some(hand) = &mut hand
                && kind.throws.is_some()
            {
                hand.used = hand.used.wrapping_add(1);
            }
        }
        return;
    }
    let Some(consumed) = kind.consumed.as_ref().filter(|_| pressed) else {
        stop(&mut consuming, now, &mut senders);
        return;
    };
    // A gauge this player is not told of is the server's to judge.
    let may = ready
        && consumed.while_under.iter().all(|(name, under)| {
            let value = (|| {
                let gauges = gauges.as_ref()?;
                let number = gauges.number(name)?;
                let (_, bounds) = gauges.get(number)?;
                told.as_ref()?.value(number, now, bounds)
            })();
            value.is_none_or(|(value, bounds)| is_under(value, *under, bounds.max))
        });
    let count = action.map_or(0, |action| action.consumed);
    if consuming.hold(held, status_ticks(consumed.takes_ms), (now, count, may))
        && let Ok(mut sender) = senders.single_mut()
    {
        sender.send::<IntentChannel>(ClientIntent::Consume {
            tick: now.0,
            item: Some(held.item),
        });
    }
}

/// What a frame does with an item that is drawn or thrown.
#[derive(PartialEq, Debug, Default)]
struct Does {
    /// What the server is told.
    tells: Option<ClientIntent>,
    /// It is let go of, with some power: its cooldown starts.
    leaves: bool,
}

impl Consuming {
    /// Goes on with `held`, of the type `kind`, that is drawn or thrown, the button being held or not: at `now`, the
    /// server saying that it is drawn or not, and `may`: it may begin.
    fn throws(
        &mut self,
        (held, kind): (Held, &ItemType),
        pressed: bool,
        (now, told, may): (Tick, bool, bool),
    ) -> Does {
        let begins = ClientIntent::Consume {
            tick: now.0,
            item: Some(held.item),
        };
        let Some(drawn) = kind.drawn else {
            // At once, and once: it ends by itself.
            let leaves = pressed && may;
            self.pressed = pressed && !may;
            return Does {
                tells: leaves.then_some(begins),
                leaves,
            };
        };
        if pressed {
            let starts = self.draw(held, blow_ticks(drawn.full_ms), (now, told, may));
            return Does {
                tells: starts.then_some(begins),
                leaves: false,
            };
        }
        let Some(ticks) = self.let_go(now) else {
            self.pressed = false;
            return Does::default();
        };
        Does {
            tells: Some(ClientIntent::LetGo { tick: now.0 }),
            leaves: power_after(drawn, ticks).is_some(),
        }
    }
}

/// The power, in percent, of what was drawn for `ticks` ticks; `None`: too little to do anything.
pub(crate) fn power_after(drawn: Drawn, ticks: u32) -> Option<u8> {
    let ms = u64::from(ticks) * 1000 / u64::from(TICK_HZ);
    drawn.power(u32::try_from(ms).unwrap_or(u32::MAX))
}

/// The client's clock jumped: what it counts moves with it.
fn shift(shift: On<'_, '_, LocalTimelineShift>, mut consuming: ResMut<'_, Consuming>) {
    let moved = |tick: Tick| Tick(tick.0.wrapping_add_signed(shift.delta));
    if let Some(progress) = consuming.progress.as_mut() {
        progress.since = moved(progress.since);
    }
    consuming.over = consuming.over.map(moved);
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELD: Held = Held {
        slot: 2,
        item: ItemTypeId(3),
    };

    /// One after the other as the server counts them, a rest between two.
    #[test]
    fn the_next_one_begins_once_the_server_counted_the_last() {
        let mut consuming = Consuming::default();
        assert!(consuming.hold(HELD, 20, (Tick(100), 7, true)));
        let under_way = UnderWay {
            start: 1,
            spent: 5,
            needed: 20,
        };
        assert_eq!(consuming.under_way(Tick(105)), Some(under_way));
        // Its time is over here, not yet there.
        assert!(!consuming.hold(HELD, 20, (Tick(121), 7, true)));
        assert!(consuming.under_way(Tick(121)).is_some());
        assert!(!consuming.hold(HELD, 20, (Tick(124), 8, true)));
        assert_eq!(consuming.under_way(Tick(124)), None);
        assert!(!consuming.hold(HELD, 20, (Tick(124 + REST - 1), 8, true)));
        assert!(consuming.hold(HELD, 20, (Tick(124 + REST), 8, true)));
        assert_eq!(consuming.starts, 2);
    }

    /// Refused, or lost on the way: nothing is ever counted.
    #[test]
    fn one_never_counted_is_asked_again() {
        let mut consuming = Consuming::default();
        assert!(consuming.hold(HELD, 20, (Tick(100), 7, true)));
        let last = 100 + 20 + TICK_HZ;
        assert!(!consuming.hold(HELD, 20, (Tick(last), 7, true)));
        assert!(!consuming.hold(HELD, 20, (Tick(last + 1), 7, true)));
        assert!(consuming.hold(HELD, 20, (Tick(last + 1 + REST), 7, true)));
    }

    #[test]
    fn it_waits_until_it_may_and_the_server_is_told_of_an_end_once() {
        let mut consuming = Consuming::default();
        consuming.press();
        assert!(!consuming.hold(HELD, 20, (Tick(100), 0, false)));
        assert!(!consuming.stop(), "never told of a start");
        assert!(consuming.hold(HELD, 20, (Tick(101), 0, true)));
        assert!(consuming.stop() && !consuming.stop());
        assert_eq!(consuming.item(), None);
    }
    fn launcher(drawn: Option<Drawn>) -> ItemType {
        ItemType {
            drawn,
            throws: Some(game_content::items::Throws {
                takes: Vec::new(),
                speed: 20_000,
            }),
            ..ItemType::plain("mod:launcher")
        }
    }

    const DRAWN: Drawn = Drawn {
        least_ms: 200,
        full_ms: 1000,
    };

    /// Drawn for as long as the button is held, whatever its time; let go once, with it.
    #[test]
    fn what_is_drawn_is_let_go_with_the_button() {
        let mut consuming = Consuming::default();
        let kind = launcher(Some(DRAWN));
        consuming.press();
        let begins = consuming.throws((HELD, &kind), true, (Tick(100), false, true));
        let start = ClientIntent::Consume {
            tick: 100,
            item: Some(HELD.item),
        };
        assert_eq!((begins.tells, begins.leaves), (Some(start), false));
        for tick in 101..400 {
            let does = consuming.throws((HELD, &kind), true, (Tick(tick), true, true));
            assert_eq!(does, Does::default());
        }
        assert_eq!(consuming.under_way(Tick(399)).unwrap().needed, 30);
        let goes = consuming.throws((HELD, &kind), false, (Tick(400), true, true));
        let end = ClientIntent::LetGo { tick: 400 };
        assert_eq!((goes.tells, goes.leaves), (Some(end), true));
        assert!(!consuming.pressed && consuming.item().is_none());
        assert!(!consuming.stop(), "the server knows");
    }

    /// Too soon, it is told all the same and nothing waits for it; stopped otherwise, it is not let go.
    #[test]
    fn a_tap_and_a_change_of_mind_throw_nothing() {
        let mut consuming = Consuming::default();
        let kind = launcher(Some(DRAWN));
        consuming.press();
        consuming.throws((HELD, &kind), true, (Tick(100), false, true));
        let goes = consuming.throws((HELD, &kind), false, (Tick(103), false, true));
        assert!(goes.tells.is_some() && !goes.leaves);
        consuming.press();
        let soon = consuming.throws((HELD, &kind), true, (Tick(104), false, true));
        assert_eq!(soon, Does::default(), "it rests");
        consuming.throws((HELD, &kind), true, (Tick(103 + REST), false, true));
        assert!(consuming.stop() && !consuming.pressed);
    }

    /// The server refused it, for nothing to throw: it is not shown for ever, nor asked again under the same press.
    #[test]
    fn one_the_server_never_says_is_drawn_ends() {
        let mut consuming = Consuming::default();
        let kind = launcher(Some(DRAWN));
        consuming.press();
        consuming.throws((HELD, &kind), true, (Tick(100), false, true));
        consuming.throws((HELD, &kind), true, (Tick(100 + ANSWERED), false, true));
        assert!(consuming.item().is_some());
        consuming.throws((HELD, &kind), true, (Tick(101 + ANSWERED), false, true));
        assert!(consuming.item().is_none() && !consuming.pressed && !consuming.stop());
    }

    #[test]
    fn what_is_not_drawn_is_thrown_once_a_press() {
        let mut consuming = Consuming::default();
        let kind = launcher(None);
        consuming.press();
        let waits = consuming.throws((HELD, &kind), true, (Tick(100), false, false));
        assert_eq!(waits, Does::default());
        assert!(consuming.pressed, "it goes once its cooldown is over");
        let goes = consuming.throws((HELD, &kind), true, (Tick(101), false, true));
        assert!(goes.tells.is_some() && goes.leaves && !consuming.pressed);
        assert!(!consuming.stop());
    }
}
