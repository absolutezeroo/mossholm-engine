//! What becomes of a creature that a player uses something on (ADR 0102): which of its rules that is, what it feels of
//! it, and the deed it begins.

use game_persistence::StoredTrust;
use game_protocol::{MoveInput, PlayerId};
use game_voxel::{BlockPos, ItemTypeId, SubBlockPos};

use super::steps::Goes;
use super::{Ask, Mind, Phase, Wanted};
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
            self.wanted = Some(Wanted {
                deed,
                about: Some(Other::Player(player)),
                place: None,
            });
        }
    }

    /// Has it do the deed of this number, about `about`, met as `met` if it is, at `place` if it is to be somewhere: at its
    /// next thought. One that is at it already goes on.
    pub(in crate::creatures) fn request(
        &mut self,
        deed: usize,
        (about, met): (Option<Other>, Option<Met>),
        place: Option<BlockPos>,
        now: u64,
    ) {
        let at_it = |doing: super::Doing| {
            doing.deed == deed
                && about.is_none_or(|about| doing.about == Some(about))
                && place.is_none_or(|place| self.place == Some(place))
        };
        if self.doing.is_some_and(at_it) {
            // The last asked wins: one noted before it is forgotten.
            self.wanted = None;
            return;
        }
        if let Some(met) = met {
            self.inner.learn(met, now);
        }
        self.wanted = Some(Wanted { deed, about, place });
    }

    /// From now on it trusts `player` by `value`, at the time `clock` of the world.
    pub(in crate::creatures) fn set_trust(&mut self, player: PlayerId, value: i32, clock: u64) {
        let by = value.saturating_sub(trust_in(self.trusts(), player));
        self.inner.trust(player, by, clock);
    }

    /// Begins the deed that was asked for, unless it is at one of a higher rank: it flees rather than eats.
    pub(super) fn do_what_is_wanted(&mut self, ask: &Ask<'_>, input: &mut MoveInput) {
        let does = &ask.rules.does;
        let Some(wanted) = self.wanted.take() else {
            return;
        };
        let (index, about) = (wanted.deed, wanted.about);
        let Some(deed) = does.get(index) else {
            return;
        };
        let before = self.doing;
        let rank = |at: usize| does.get(at).map(|deed| deed.rank);
        let ends = self.news.len();
        if before.is_some_and(|doing| rank(doing.deed) > Some(deed.rank)) {
            self.tell(ask.rules, ends, (index, Phase::Refused, about));
            return;
        }
        let mut begun = MoveInput {
            buttons: 0,
            ..*input
        };
        let route = std::mem::take(&mut self.route);
        let place = std::mem::replace(&mut self.place, wanted.place);
        let goes = self.begin((index, deed), about, ask, &mut begun);
        if goes != Goes::On {
            (self.route, self.place) = (route, place);
            if goes == Goes::Failed {
                self.tell(ask.rules, ends, (index, Phase::Refused, about));
            }
            return;
        }
        *input = begun;
        if let Some(before) = before {
            self.tell(ask.rules, ends, (before.deed, Phase::Cut, before.about));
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
