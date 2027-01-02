//! What a creature says and heeds: the calls it makes, by itself or as a deed says, and what those of others do
//! to it.

use game_protocol::ActName;
use game_sim::TICK_HZ;

use super::{Ask, Mind, ticks_between};
use crate::creatures::KindId;
use crate::creatures::rules::{Heeds, Moves, Test};
use crate::creatures::senses::Met;
use crate::creatures::traits::by_traits;

/// How long after a call one says nothing more, in ticks.
const BREATH: u64 = TICK_HZ as u64 / 2;
/// How many calls wait at most to be heeded: it thinks at the tick after it hears one.
const MOST_HEARD: usize = 8;

/// A call of another.
#[derive(Clone, PartialEq, Debug)]
pub(in crate::creatures) struct Heard {
    pub call: ActName,
    /// The kind of the one that made it.
    pub kind: KindId,
    /// Who it is about, and where that one was.
    pub about: Option<Met>,
}

/// What it says, and is told.
#[derive(Clone, PartialEq, Debug, Default)]
pub(super) struct Says {
    /// The tick each of its voices is next to be heard at, in the order of its kind.
    voices: Vec<u64>,
    /// The tick it may say something again.
    again: u64,
    heard: Vec<Heard>,
    /// What it says at this thought.
    pub now: Option<(usize, Option<Met>)>,
}

impl Mind {
    /// It hears a call: it heeds it at its next thought.
    pub(in crate::creatures) fn hear(&mut self, heard: Heard) {
        if self.says.heard.len() < MOST_HEARD {
            self.says.heard.push(heard);
        }
    }

    /// What it heard since it last thought moves its gauges, and says who is where.
    pub(super) fn heeds(&mut self, ask: &Ask<'_>) {
        for heard in std::mem::take(&mut self.says.heard) {
            let heeds = |heeds: &&Heeds| heeds.call == heard.call && heeds.of.contains(&heard.kind);
            for heeds in ask.rules.heeds.iter().filter(heeds) {
                if !(heeds.when.as_ref()).is_none_or(|when| ask.holds(when, &self.inner)) {
                    continue;
                }
                let rules = ask.rules;
                let by = Moves::Feels(heeds.gauge);
                let adds = by_traits(rules, &self.inner.traits, by, heeds.adds);
                (rules.gauges).add(&mut self.inner.needs, heeds.gauge, adds, ask.now);
                if let Some(met) = heard.about {
                    self.inner.learn(met, ask.now);
                    let moved = (heeds.gauge, adds);
                    self.inner.blames(met.who, moved, ask.now);
                }
            }
        }
    }

    /// Makes the call `call` of its kind, unless it just made one, or did not sense by itself the one it is
    /// about; whether it does.
    pub(super) fn say(&mut self, call: usize, ask: &Ask<'_>) -> bool {
        let Some(says) = ask
            .rules
            .calls
            .get(call)
            .filter(|_| self.says.again <= ask.now)
        else {
            return false;
        };
        let about = match &says.about {
            None => None,
            Some(who) => match self.inner.find(who, ask) {
                Some(known) if !known.told => Some(known.met),
                _ => return false,
            },
        };
        self.says.again = ask.now + BREATH;
        self.says.now = Some((call, about));
        true
    }

    /// Says by itself the first of what it is time to say, unless it sleeps.
    pub(super) fn speak_up(&mut self, ask: &Ask<'_>) {
        let voices = &ask.rules.voice;
        // Not all of a herd at once as they come.
        while let Some(voice) = voices.get(self.says.voices.len()) {
            let first = ticks_between(&mut self.draws, (0.0, voice.every.most));
            self.says.voices.push(ask.now + first);
        }
        if self.is_asleep(ask.rules) {
            return;
        }
        for (index, voice) in voices.iter().enumerate() {
            let due = self.says.voices.get(index).is_some_and(|at| *at <= ask.now);
            let holds = |when: &Test| ask.holds(when, &self.inner);
            if !due || !voice.when.as_ref().is_none_or(holds) || !self.say(voice.call, ask) {
                continue;
            }
            let next =
                ask.now + ticks_between(&mut self.draws, (voice.every.least, voice.every.most));
            if let Some(at) = self.says.voices.get_mut(index) {
                *at = next;
            }
        }
    }
}
