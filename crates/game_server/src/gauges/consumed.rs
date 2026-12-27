//! What the packs' items do to who consumes them (ADR 0086), on the world's numbers
//! ([`ConsumedKinds`]): asked before it begins ([`ConsumedKind::may_begin`]), done at once when its time
//! is over ([`Lasting::consumed`]). When that is, is `consuming`'s.

use std::collections::BTreeMap;

use game_content::items::ConsumedItems;
use game_sim::{GaugeNames, Gauges, is_under, status_ticks};

use super::status::{Lasting, StatusKinds};
use super::{PlayerGauges, Source};
use crate::mechanisms::TouchRules;

/// What an item does as it is consumed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct ConsumedKind {
    /// The gauges that must be under a value, in thousandths, for it to begin.
    under: Vec<(usize, i32)>,
    /// What it adds to gauges, in thousandths, and the kind of harm that is.
    gauges: Vec<(usize, i32, Option<u16>)>,
    /// The statuses it gives, for how many ticks when it says so, and how often, in percent.
    gives: Vec<(u16, Option<u32>, u8)>,
    ends: Vec<u16>,
    ends_all: bool,
    /// The item it leaves, by name.
    pub leaves: Option<String>,
}

/// What the packs' items do as they are consumed, by the item's name.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct ConsumedKinds(BTreeMap<String, ConsumedKind>);

impl ConsumedKinds {
    /// What names a gauge, a harm or a status that is not there does nothing: the content's loader
    /// checked them.
    pub fn new(
        packs: &ConsumedItems,
        touch: &TouchRules,
        statuses: &StatusKinds,
        names: &GaugeNames,
    ) -> Self {
        let kinds = packs.iter().map(|(item, rules)| {
            let kind = ConsumedKind {
                under: (rules.while_under.iter())
                    .filter_map(|under| Some((names.number(&under.gauge)?, under.value)))
                    .collect(),
                gauges: (rules.gauges.iter())
                    .filter_map(|moved| {
                        let harm = moved.harm.as_deref().and_then(|harm| touch.kind(harm));
                        Some((names.number(&moved.gauge)?, moved.by, harm))
                    })
                    .collect(),
                gives: (rules.gives.iter())
                    .filter_map(|given| {
                        let lasts = given.lasts_s.and_then(|ms| u32::try_from(ms).ok());
                        let status = statuses.number(&given.status)?;
                        Some((status, lasts.map(status_ticks), given.chance))
                    })
                    .collect(),
                ends: (rules.ends.iter())
                    .filter_map(|status| statuses.number(status))
                    .collect(),
                ends_all: rules.ends_all,
                leaves: rules.leaves.clone(),
            };
            (item.to_owned(), kind)
        });
        Self(kinds.collect())
    }

    pub fn get(&self, item: &str) -> Option<&ConsumedKind> {
        self.0.get(item)
    }
}

impl ConsumedKind {
    /// Whether a player with these `gauges` may begin to consume it at `now`.
    pub fn may_begin(&self, rules: &Gauges, gauges: &PlayerGauges, now: u64) -> bool {
        (self.under.iter()).all(|&(gauge, under)| {
            (gauges.value(rules, gauge, now))
                .zip(gauges.max(gauge))
                .is_some_and(|(value, max)| is_under(value, under, max))
        })
    }
}

impl Lasting<'_, '_> {
    /// The player consumed the item that does `kind`. `draw`: a number under 100, another at each call,
    /// that says whether a status comes.
    pub(crate) fn consumed(&mut self, kind: &ConsumedKind, mut draw: impl FnMut() -> u8) {
        if kind.ends_all {
            self.end_all();
        }
        for &status in &kind.ends {
            self.end(status);
        }
        self.move_gauges(&kind.gauges, Source::Item);
        for &(status, lasts, chance) in &kind.gives {
            if draw() < chance {
                self.give(status, lasts);
            }
        }
        self.give_harms();
    }
}
