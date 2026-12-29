//! What became of a player's gauges, statuses and life: noted where it happens ([`News`]), and told
//! once a tick as an event ([`Became`]) that whoever listens observes. What a command of a script
//! changed is not told ([`PlayerGauges::hush`]): a script would hear itself for ever. What a harm took is said
//! apart ([`Struck`]) for the server's own rules, whoever dealt it.

use bevy::prelude::*;
use game_protocol::PlayerId;
use game_sim::{GaugeNames, Gauges, Sway};
use game_voxel::ItemTypeId;

use super::{GaugeRules, PlayerGauges};
use crate::world::WorldClock;

/// The most one player's news holds until it is told: one who is being placed is not stepped, and
/// scripts may act on it meanwhile.
const MAX_NEWS: usize = 64;

/// One thing that became of a player.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum News {
    /// A gauge, by its number, arrived at its lowest or highest value.
    Reached {
        gauge: usize,
        value: i32,
    },
    Started {
        status: u16,
    },
    Ended {
        status: u16,
        why: Why,
    },
    /// A harm took `amount` thousandths.
    Dealt {
        harm: u16,
        amount: i32,
        source: Source,
    },
    Died {
        harm: Option<u16>,
        /// The player whose blow it was.
        by: Option<PlayerId>,
    },
    Respawned,
}

/// Why a status ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Why {
    Time,
    Taken,
    Fluid,
    Death,
}

impl Why {
    /// As a script reads it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Time => "time",
            Self::Taken => "taken",
            Self::Fluid => "fluid",
            Self::Death => "death",
        }
    }
}

/// What a harm came from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Source {
    Fall,
    Block,
    Fluid,
    Status,
    Command,
    Script,
    /// An item the player consumed.
    Item,
    /// A blow of a creature.
    Creature,
    /// The player `by`, that struck it with what it had in hand.
    Player {
        by: PlayerId,
        with: Option<ItemTypeId>,
    },
}

impl Source {
    /// As a script reads it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fall => "fall",
            Self::Block => "block",
            Self::Fluid => "fluid",
            Self::Status => "status",
            Self::Command => "command",
            Self::Script => "script",
            Self::Item => "item",
            Self::Creature => "creature",
            Self::Player { .. } => "player",
        }
    }
}

/// Something became of the player `player`.
#[derive(Event, Clone, Copy, Debug)]
pub(crate) struct Became {
    pub player: Entity,
    pub what: News,
}

/// A harm of the kind `harm` took something from the player `player`, a script's included: for what the server
/// does of it, never for the scripts.
#[derive(Event, Clone, Copy, Debug)]
pub(crate) struct Struck {
    pub player: Entity,
    pub harm: u16,
}

/// Adds the kind `harm` to those that took something, unless there are as many as one player's news.
pub(super) fn note_struck(dealt: &mut Vec<u16>, harm: u16) {
    if dealt.len() < MAX_NEWS {
        dealt.push(harm);
    }
}

/// Adds `what` to `news`, unless it holds as much as it may.
pub(super) fn note(news: &mut Vec<News>, what: News) {
    if news.len() < MAX_NEWS {
        news.push(what);
    }
}

/// The gauges at their lowest value and those at their highest, a bit a number.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(super) struct Ends {
    low: u64,
    high: u64,
}

// A bit a gauge.
const _: () = assert!(game_content::gauges::MAX_GAUGES <= 64);

impl PlayerGauges {
    fn ends_at(&self, rules: &Gauges, names: &GaugeNames, now: u64) -> Ends {
        let mut ends = Ends::default();
        for number in 0..names.iter().len().min(64) {
            let value = self.value(rules, number, now);
            let Some((value, bounds)) = value.zip(self.held.bounds(number)) else {
                break;
            };
            ends.low |= u64::from(value <= bounds.min) << number;
            ends.high |= u64::from(value >= bounds.max) << number;
        }
        ends
    }

    /// From `now` on, `sway` counts in what its gauges do: what its statuses do to them, all together.
    pub(super) fn sway(&mut self, rules: &Gauges, sway: Sway, now: u64) {
        let count = self.held.flows().len();
        let before: Vec<Option<i32>> = (0..count).map(|number| self.max(number)).collect();
        if !rules.set_sway(&mut self.held, sway, now) {
            return;
        }
        self.told = false;
        for (number, before) in before.into_iter().enumerate().take(64) {
            self.lowered |= u64::from(self.max(number) < before) << number;
        }
    }

    /// What became of its player since the last call, the gauges that arrived at an end included.
    pub(super) fn take_news(&mut self, rules: &Gauges, names: &GaugeNames, now: u64) -> Vec<News> {
        let mut news = std::mem::take(&mut self.harmed.news);
        let ends = self.ends_at(rules, names, now);
        // A bound that comes down to what a gauge holds is no arrival: it did not go up.
        let lowered = std::mem::take(&mut self.lowered);
        if let Some(before) = self.ends.replace(ends) {
            let new = (ends.low & !before.low) | (ends.high & !before.high & !lowered);
            for number in (0..64_usize).filter(|number| new & (1 << number) != 0) {
                if let Some(value) = self.value(rules, number, now) {
                    news.push(News::Reached {
                        gauge: number,
                        value,
                    });
                }
            }
        }
        news
    }

    /// The kinds of harm that took something since the last call, one for each time.
    pub(super) fn take_dealt(&mut self) -> Vec<u16> {
        std::mem::take(&mut self.harmed.dealt)
    }

    /// How much news it holds: what [`Self::hush`] goes back to.
    pub fn news_mark(&self) -> usize {
        self.harmed.news.len()
    }

    /// Forgets what was noted since `mark` and takes the gauges at an end as they are: what was done
    /// meanwhile is not told. The harms that took something stay ([`Struck`]).
    pub fn hush(&mut self, rules: &Gauges, names: &GaugeNames, now: u64, mark: usize) {
        self.harmed.news.truncate(mark);
        if self.ends.is_some() {
            self.ends = Some(self.ends_at(rules, names, now));
        }
    }
}

/// Tells what became of each player in the tick that is over.
pub(super) fn tell(
    rules: Option<Res<'_, GaugeRules>>,
    names: Option<Res<'_, GaugeNames>>,
    clock: Res<'_, WorldClock>,
    mut players: Query<'_, '_, (Entity, &mut PlayerGauges)>,
    mut commands: Commands<'_, '_>,
) {
    let (Some(rules), Some(names)) = (rules, names) else {
        return;
    };
    for (player, mut gauges) in &mut players {
        let gauges = gauges.bypass_change_detection();
        // First: a death among the news takes from its player what these harms wear.
        for harm in gauges.take_dealt() {
            commands.trigger(Struck { player, harm });
        }
        for what in gauges.take_news(&rules, &names, clock.ticks()) {
            commands.trigger(Became { player, what });
        }
    }
}
