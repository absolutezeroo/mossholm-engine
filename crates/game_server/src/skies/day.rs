//! What the world's hour is computed from ([`WorldDay`], ADR 0080): an anchor over the world's clock,
//! so nothing is counted here, and time that stands still (a world paused, or empty) stops the
//! hour with it. Only a command moves it. Kept in the world's database, written in the transaction
//! of the tick that changes it, beside the clock.

use bevy::prelude::*;
use game_content::skies::SkyRules;
use game_persistence::{MetaKey, RealmId};
use game_sim::{DayAnchor, DayParts, HOURS_PER_THOUSANDTH, MAX_RATE};
use serde::{Deserialize, Serialize};

use crate::world::ChunkSaves;

#[cfg(test)]
mod tests;

/// The format of the record this build writes and reads.
const FORMAT: u32 = 1;

/// `world_meta`'s `day_anchor` (JSON).
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    format: u32,
    anchor: DayAnchor,
}

/// The world's day (module doc). Without a world opened: noon for ever.
#[derive(Component, Clone, PartialEq, Eq, Debug, Default)]
pub struct WorldDay(DayAnchor);

impl WorldDay {
    /// The day of a world opened at `clock` of its time, from what it `stored`, under the sky
    /// `rules`; and why what it stored could not be read. Such a world begins a day again, as a new
    /// one: a wrong hour damages nothing. A sky whose day changed keeps the hour.
    pub(crate) fn opened(
        stored: Option<&str>,
        rules: Option<&SkyRules>,
        clock: u64,
    ) -> (Self, Option<String>) {
        let sky = SkyRules::default();
        let rules = rules.unwrap_or(&sky);
        let parts = DayParts::of(rules);
        let starts_at = u32::from(rules.starts_at) * HOURS_PER_THOUSANDTH;
        let (anchor, unread) = match stored.map(read) {
            Some(Ok(anchor)) if anchor.parts == parts && anchor.clock <= clock => (anchor, None),
            // Anchored on the new parts, or at a clock that is not ahead.
            Some(Ok(anchor)) => (anchor.with_parts(clock, parts, starts_at), None),
            Some(Err(why)) => (DayAnchor::first_day(parts, starts_at, clock), Some(why)),
            None => (DayAnchor::first_day(parts, starts_at, clock), None),
        };
        (Self(anchor), unread)
    }

    /// The first day under the sky `rules` of a world whose clock is at `clock`.
    #[must_use]
    pub fn first(rules: Option<&SkyRules>, clock: u64) -> Self {
        Self::opened(None, rules, clock).0
    }

    /// It is `hour` for ever, in the units of `game_sim::HOUR`.
    pub(crate) fn still(hour: u32) -> Self {
        Self(DayAnchor::still(hour))
    }

    #[must_use]
    pub fn anchor(&self) -> &DayAnchor {
        &self.0
    }

    /// The text the world's database keeps.
    pub(crate) fn record(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(&Record {
            format: FORMAT,
            anchor: self.0.clone(),
        })
    }

    /// The hour of `realm`, whose this is, is computed from `anchor` from now on, saved with this tick. Nothing changes
    /// (`false`) while the world cannot be saved.
    #[must_use]
    pub(crate) fn change(
        &mut self,
        anchor: DayAnchor,
        realm: RealmId,
        saves: &mut ChunkSaves,
    ) -> bool {
        let next = Self(anchor);
        let kept = match next.record() {
            Ok(text) => saves.record_meta(realm, MetaKey::DayAnchor, text),
            Err(error) => {
                error!(%error, "the day cannot be written");
                false
            }
        };
        if kept {
            *self = next;
        }
        kept
    }
}

fn read(stored: &str) -> Result<DayAnchor, String> {
    let Record { format, anchor } =
        serde_json::from_str(stored).map_err(|error| error.to_string())?;
    if format != FORMAT {
        return Err(format!("format {format}, this build reads {FORMAT}"));
    }
    if anchor.rate > MAX_RATE {
        return Err(format!("a rate of {}, at most {MAX_RATE}", anchor.rate));
    }
    if anchor.ticks >= anchor.parts.ticks().max(1) {
        return Err(format!("{} ticks into a shorter day", anchor.ticks));
    }
    Ok(anchor)
}
