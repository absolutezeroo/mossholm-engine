//! What scripts ask of the body of a player: its gauges, its statuses, the harms it takes. The numbers and the
//! names a script gives are judged here; what follows is the gauges' ([`crate::gauges`]), as for a block or
//! a command. Nothing of it is told to the scripts: the one that asks knows.

use game_content::gauges::MAX_GAUGE_VALUE;
use game_content::statuses::MAX_STATUS_MS;
use game_sim::status_ticks;

use super::Present;
use crate::gauges::{BodyRules, Lasting, Moment, Source};

impl Present<'_, '_> {
    /// Adds `amount` to a gauge, or takes away under 0.
    pub(super) fn add_to_gauge(
        &mut self,
        player: u32,
        gauge: &str,
        amount: f64,
        now: u64,
    ) -> Result<(), String> {
        let amount = thousandths(amount).ok_or("the amount is no number or past a million")?;
        self.set_gauge(player, gauge, now, |held| held.saturating_add(amount))
    }

    /// Sets a gauge to `value`, brought within its bounds.
    pub(super) fn put_gauge(
        &mut self,
        player: u32,
        gauge: &str,
        value: f64,
        now: u64,
    ) -> Result<(), String> {
        let value = thousandths(value).ok_or("the value is no number or past a million")?;
        self.set_gauge(player, gauge, now, |_| value)
    }

    /// Gives a status for `seconds`, as long as its file says without them.
    pub(super) fn give_status(
        &mut self,
        player: u32,
        (status, seconds): (&str, Option<f64>),
        at: Moment,
        now: u64,
    ) -> Result<(), String> {
        let lasts = seconds.map(duration).transpose()?;
        self.with_lasting(player, at, now, |bodies, on| {
            let kind = status_of(bodies, status)?;
            let kept = "the player keeps that status as it is, or has too many";
            on.give(kind, lasts)
                .then_some(())
                .ok_or_else(|| kept.to_owned())
        })
    }

    pub(super) fn take_status(
        &mut self,
        player: u32,
        status: &str,
        at: Moment,
        now: u64,
    ) -> Result<(), String> {
        self.with_lasting(player, at, now, |bodies, on| {
            let kind = status_of(bodies, status)?;
            (on.end(kind).then_some(()))
                .ok_or_else(|| "the player does not have that status".to_owned())
        })
    }

    /// Harms a player as a block would: what resists the harm takes from it.
    pub(super) fn deal_harm(
        &mut self,
        player: u32,
        (harm, amount): (&str, f64),
        at: Moment,
        now: u64,
    ) -> Result<(), String> {
        let amount = (thousandths(amount).filter(|amount| *amount > 0))
            .ok_or("a harm takes more than 0, a million at most")?;
        self.with_lasting(player, at, now, |bodies, on| {
            let kind = (bodies.touch.kind(harm)).ok_or_else(|| format!("no harm {harm:?}"))?;
            on.deal(kind, amount, Source::Script);
            Ok(())
        })
    }

    /// Gives the gauge `gauge` of `player` what `to` gives from what it holds, in thousandths.
    fn set_gauge(
        &mut self,
        player: u32,
        gauge: &str,
        now: u64,
        to: impl FnOnce(i32) -> i32,
    ) -> Result<(), String> {
        let names = self.gauge_names.as_deref();
        let number = names.and_then(|names| names.number(gauge));
        let (Some(number), Some(names), Some(rules)) = (number, names, self.gauge_rules.as_deref())
        else {
            return Err(format!("no gauge {gauge:?}"));
        };
        let entity = self.living(player)?;
        let none = "the player has no gauges";
        let Ok((.., Some(mut gauges), _, _, _, _, _)) = self.players.get_mut(entity) else {
            return Err(none.to_owned());
        };
        let held = gauges.value(rules, number, now).ok_or(none)?;
        let mark = gauges.news_mark();
        gauges.set(rules, number, to(held), now).ok_or(none)?;
        gauges.hush(rules, names, now, mark);
        Ok(())
    }

    /// Does `ask` to the statuses of `player` and what they act on.
    fn with_lasting(
        &mut self,
        player: u32,
        at: Moment,
        now: u64,
        ask: impl FnOnce(&BodyRules, &mut Lasting<'_, '_>) -> Result<(), String>,
    ) -> Result<(), String> {
        let (Some(bodies), Some(rules), Some(names)) = (
            self.body_rules.as_deref(),
            self.gauge_rules.as_deref(),
            self.gauge_names.as_deref(),
        ) else {
            return Err("the server has no gauges".to_owned());
        };
        let entity = self.living(player)?;
        let Ok((.., Some(mut gauges), Some(mut statuses), _, _, _, _)) =
            self.players.get_mut(entity)
        else {
            return Err("the player has no statuses".to_owned());
        };
        let mark = gauges.news_mark();
        let done = ask(
            bodies,
            &mut Lasting {
                bodies,
                rules,
                gauges: &mut gauges,
                statuses: &mut statuses,
                at,
            },
        );
        gauges.hush(rules, names, now, mark);
        done
    }
}

/// The number of the status of that full name.
fn status_of(bodies: &BodyRules, name: &str) -> Result<u16, String> {
    (bodies.statuses.number(name)).ok_or_else(|| format!("no status {name:?}"))
}

/// `amount` of a gauge in thousandths, `None` for one that is no number or past
/// [`MAX_GAUGE_VALUE`].
pub(in crate::scripts) fn thousandths(amount: f64) -> Option<i32> {
    let parts = (amount * 1000.0).round();
    // Within an `i32` once checked, so the cast keeps it.
    (parts.abs() <= f64::from(MAX_GAUGE_VALUE)).then_some(parts as i32)
}

/// The ticks of a status that lasts `seconds`, more than none and no longer than a file may say.
pub(in crate::scripts) fn duration(seconds: f64) -> Result<u32, &'static str> {
    let ms = (seconds * 1000.0).ceil();
    // What is no number is in no range.
    if (1.0..=f64::from(MAX_STATUS_MS)).contains(&ms) {
        Ok(status_ticks(ms as u32))
    } else {
        Err("a status lasts more than 0 seconds, a million at most")
    }
}
