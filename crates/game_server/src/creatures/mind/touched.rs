//! What becomes of a creature that a player uses something on (ADR 0102): which of its rules that is, what it feels of
//! it, and the deed it begins.

use game_persistence::StoredTrust;
use game_protocol::{MoveInput, PlayerId};
use game_voxel::{ItemTypeId, SubBlockPos};

use super::steps::Goes;
use super::{Ask, Mind};
use crate::creatures::rules::{Rules, Takes};
use crate::creatures::senses::{Met, Other, trust_in};

impl Mind {
    /// How much it trusts each player it does not take for a stranger.
    pub(in crate::creatures) fn trusts(&self) -> &[StoredTrust] {
        &self.inner.trusts
    }

    /// It comes back with what it felt, and where its home was.
    pub(in crate::creatures) fn remembers(
        &mut self,
        trusts: Vec<StoredTrust>,
        home: Option<SubBlockPos>,
    ) {
        (self.inner.trusts, self.inner.home) = (trusts, home);
    }

    /// The rule that `player` using `item`, or an empty hand, is: its number.
    pub(in crate::creatures) fn rule_of(
        &self,
        ask: &Ask<'_>,
        player: PlayerId,
        item: Option<ItemTypeId>,
    ) -> Option<usize> {
        let trust = trust_in(self.trusts(), player);
        let fits = |rule: &Takes| rule.is_of(item) && self.may(rule, trust, ask);
        ask.rules.takes.iter().position(fits)
    }

    fn may(&self, rule: &Takes, trust: i32, ask: &Ask<'_>) -> bool {
        trust >= rule.trusts && (rule.when.as_ref()).is_none_or(|when| ask.holds(when, &self.inner))
    }

    /// `player`, seen as `met` if it is, did what `rule` says at the tick `now`, `clock` being the world's time.
    pub(in crate::creatures) fn touched(
        &mut self,
        rules: &Rules,
        rule: &Takes,
        (player, met): (PlayerId, Option<Met>),
        (now, clock): (u64, u64),
    ) {
        for &(gauge, by) in &rule.gauges {
            rules.gauges.add(&mut self.inner.needs, gauge, by, now);
        }
        if rule.trust != 0 {
            self.inner.trust(player, rule.trust, clock);
        }
        // It feels the hand, whoever it saw or did not.
        if let Some(met) = met {
            self.inner.learn(met, now);
        }
        if let Some(deed) = rule.does {
            self.wanted = Some((deed, Other::Player(player)));
        }
    }

    /// Begins the deed that was asked for, unless it is at one of a higher rank: it flees rather than eats.
    pub(super) fn do_what_is_wanted(&mut self, ask: &Ask<'_>, input: &mut MoveInput) {
        let does = &ask.rules.does;
        let Some((index, about)) = self.wanted.take() else {
            return;
        };
        let Some(deed) = does.get(index) else {
            return;
        };
        let before = self.doing;
        let rank = |at: usize| does.get(at).map(|deed| deed.rank);
        if before.is_some_and(|doing| rank(doing.deed) > Some(deed.rank)) {
            return;
        }
        let mut begun = MoveInput {
            buttons: 0,
            ..*input
        };
        let route = std::mem::take(&mut self.route);
        if self.begin((index, deed), Some(about), ask, &mut begun) != Goes::On {
            self.route = route;
            return;
        }
        *input = begun;
        if let Some(before) = before {
            self.rest(ask.rules, before.deed, Goes::Done, ask.now);
        }
    }

    /// Whom it trusts, and which of its rules may be done, by one it does not know too.
    pub(super) fn why_trusts(
        &self,
        ask: &Ask<'_>,
        name: impl Fn(Other) -> String,
        lines: &mut Vec<String>,
    ) {
        for trust in self.trusts() {
            let who = name(Other::Player(trust.player));
            lines.push(format!("trusts {who} {:.1}", trust.value as f32 / 1000.0));
        }
        for rule in &ask.rules.takes {
            let trust = rule.trusts as f32 / 1000.0;
            let how = if !self.may(rule, i32::MAX, ask) {
                "its `when` does not hold".to_owned()
            } else if rule.trusts > 0 {
                format!("by one it trusts {trust:.1}")
            } else {
                "by anyone".to_owned()
            };
            lines.push(format!("takes {}: {how}", rule.name));
        }
    }
}
