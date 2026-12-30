//! Holding the use button on an item that is consumed (ADR 0086). It begins when the press has nothing
//! else to do: no block that answers a use, and no place for the block the item puts down. It goes on
//! while the button is held, then begins again on the next one of the stack, once its cooldown is over.
//!
//! The time and what comes of it are the server's: this client says when it starts and when it stops
//! (`ClientIntent::Consume`), and takes it to be over when the count the server keeps of its player
//! (`PlayerAction::consumed`) changes. Not told in time, it was refused or lost, and is asked again.

use bevy::prelude::*;
use game_net::{IntentChannel, PlayerAction};
use game_protocol::ClientIntent;
use game_sim::{GaugeNames, Items, TICK_HZ, Tick, is_under, status_ticks};
use game_voxel::ItemTypeId;
use lightyear::prelude::LocalTimelineShift;

use super::editing::{SelectedBlock, Senders};
use super::mining::UnderWay;
use crate::cooldowns::Cooldowns;
use crate::input::{Actions, action};
use crate::local_player::LocalPlayer;
use crate::player::control::Hotbar;
use crate::session::ToldGauges;

/// The ticks between the end of one and the start of the next: the server answers no start sooner after
/// another.
const REST: u32 = TICK_HZ / 5;

/// What is held to be consumed. A change of either ends it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Held {
    slot: usize,
    item: ItemTypeId,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Progress {
    held: Held,
    since: Tick,
    /// In ticks.
    needed: u32,
    /// The server's count of what its player consumed, at the start.
    count: u8,
}

/// The item being consumed, while the button is held on one.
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
    /// The use button goes down, and nothing else answers it.
    pub(super) fn press(&mut self) {
        self.pressed = true;
    }

    /// The button is held on `held`, which takes `needed` ticks, at `now`, the server's count being
    /// `count`. `may`: it may begin. Gives whether it starts: the server is to be told.
    fn hold(&mut self, held: Held, needed: u32, (now, count, may): (Tick, u8, bool)) -> bool {
        if let Some(progress) = self.progress {
            let spent = now.0.wrapping_sub(progress.since.0);
            if progress.count == count && spent <= progress.needed + TICK_HZ {
                return false;
            }
            self.progress = None;
            self.over = Some(now);
        }
        let rests = (self.over).is_some_and(|over| now.0.wrapping_sub(over.0) < REST);
        if rests || !may {
            return false;
        }
        self.starts = self.starts.wrapping_add(1);
        self.told = true;
        self.progress = Some(Progress {
            held,
            since: now,
            needed: needed.max(1),
            count,
        });
        true
    }

    /// Whether the server is to be told that it stopped: once for the starts it was told of.
    #[must_use]
    fn stop(&mut self) -> bool {
        self.pressed = false;
        self.progress = None;
        std::mem::take(&mut self.told)
    }

    /// What is consumed.
    pub fn item(&self) -> Option<ItemTypeId> {
        self.progress.map(|progress| progress.held.item)
    }

    /// How far it is along at `now`; `None` past its time, until the server says what came of it.
    pub fn under_way(&self, now: Tick) -> Option<UnderWay> {
        let progress = self.progress?;
        let spent = now.0.wrapping_sub(progress.since.0);
        (spent <= progress.needed + TICK_HZ).then_some(UnderWay {
            start: self.starts,
            spent,
            needed: progress.needed,
        })
    }
}

pub(super) fn plugin(app: &mut App) {
    crate::session::reset_on_leave::<Consuming>(app);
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
    (tick, cooldowns): (Res<'_, Tick>, Res<'_, Cooldowns>),
    players: Query<'_, '_, &PlayerAction, With<LocalPlayer>>,
    mut consuming: ResMut<'_, Consuming>,
    mut senders: Senders<'_, '_>,
) {
    if !consuming.pressed {
        return;
    }
    let now = *tick;
    let held = hotbar.get(selected.0).item.map(|item| Held {
        slot: selected.0,
        item,
    });
    // Another slot, or another item come in this one: what is in hand now was not asked for.
    let same = (consuming.progress).is_none_or(|progress| Some(progress.held) == held);
    let kind = held.and_then(|held| items.as_ref()?.get(held.item));
    let wanted = held
        .filter(|_| same && actions.pressed(action::USE) && !actions.pressed(action::BREAK))
        .and_then(|held| {
            let consumed = kind?.consumed.as_ref()?;
            Some((held, consumed))
        });
    let Some((held, consumed)) = wanted else {
        stop(&mut consuming, now, &mut senders);
        return;
    };
    // A gauge this player is not told of is the server's to judge.
    let may = consumed.while_under.iter().all(|(name, under)| {
        let value = (|| {
            let gauges = gauges.as_ref()?;
            let number = gauges.number(name)?;
            let (_, bounds) = gauges.get(number)?;
            told.as_ref()?.value(number, now, bounds)
        })();
        value.is_none_or(|(value, bounds)| is_under(value, *under, bounds.max))
    }) && !cooldowns.waits(
        kind.and_then(|kind| kind.cooldown.as_ref())
            .filter(|_| !hotbar.free_items),
        now,
    );
    let count = players.single().map_or(0, |action| action.consumed);
    if consuming.hold(held, status_ticks(consumed.takes_ms), (now, count, may))
        && let Ok(mut sender) = senders.single_mut()
    {
        sender.send::<IntentChannel>(ClientIntent::Consume {
            tick: now.0,
            item: Some(held.item),
        });
    }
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
}
