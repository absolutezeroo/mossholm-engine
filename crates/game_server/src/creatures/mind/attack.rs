//! How a creature goes after another and strikes it (ADR 0097): it runs to it, begins a blow each time it is near
//! enough, and has done once that one is dead. The mind says that a blow lands, and on whom; whether it strikes is
//! judged once all have thought ([`crate::creatures::blows`]).

use game_content::creatures::Pace;
use game_protocol::MoveInput;
use game_sim::BodyMotion;
use game_voxel::{SUB_BLOCK_UNITS, SubBlockPos};

use super::flight::is_aloft;
use super::steps::{Goes, OFF_LOOK, is_in_the_air, towards, turn};
use super::{Act, Ask, Mind};
use crate::creatures::paths::Goal;
use crate::creatures::senses::{Met, Other};

/// How near one that throws comes to who it has not in sight, in blocks.
const NO_VIEW: f32 = 0.5;

/// An attack under way.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Attack {
    pub who: Other,
    /// Among the strikes of its kind.
    pub by: usize,
    /// After how many blows that struck it is over.
    pub blows: Option<u8>,
    pub pace: Pace,
    /// The tick the blow under way lands at.
    pub lands: Option<u64>,
    /// The tick the next one may begin at.
    pub next: u64,
    /// Whether it is at a blow, for those who see it.
    pub swings: bool,
}

/// What became of the one that a creature is after.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(in crate::creatures) enum Quarry {
    There(Met),
    /// It hid, or is no more there.
    Lost,
    /// Another creature killed it, or this one did.
    Killed,
}

/// How far the body of `met` is from the body `own` whose feet are at `feet`, in blocks: 0 when they touch.
pub(in crate::creatures) fn between(own: &BodyMotion, feet: SubBlockPos, met: &Met) -> f32 {
    let wide = i64::from(own.half_width) + i64::from(met.half);
    let aside = |one: i32, other: i32| (i64::from(one.abs_diff(other)) - wide).max(0) as f32;
    let (x, z) = (aside(feet.x, met.feet.x), aside(feet.z, met.feet.z));
    // From the top of the lower one to the feet of the other.
    let over = i64::from(met.feet.y) - i64::from(feet.y) - i64::from(own.height);
    let under = i64::from(feet.y) - i64::from(met.feet.y) - i64::from(met.eyes);
    let y = over.max(under).max(0) as f32;
    (x * x + y * y + z * z).sqrt() / SUB_BLOCK_UNITS as f32
}

impl Mind {
    /// Whom it is after.
    pub(in crate::creatures) fn quarry(&self) -> Option<Other> {
        match self.doing?.act {
            Act::Attacks(attack) => Some(attack.who),
            _ => None,
        }
    }

    /// By which of its strikes it attacks.
    pub(in crate::creatures) fn strikes_by(&self) -> Option<usize> {
        match self.doing?.act {
            Act::Attacks(attack) => Some(attack.by),
            _ => None,
        }
    }

    /// The one it is after is so now, whatever it last sensed of it, and with nothing between if `clear`.
    pub(in crate::creatures) fn follows(&mut self, quarry: Quarry, clear: bool) {
        self.clear = clear;
        let Some(who) = self.quarry() else {
            return;
        };
        match quarry {
            Quarry::There(met) => self.inner.keeps_eyes_on(met),
            Quarry::Lost => self.inner.forget(who),
            Quarry::Killed => {
                self.inner.forget(who);
                self.killed = Some(who);
            }
        }
    }

    /// Its last blow struck.
    pub(in crate::creatures) fn struck_it(&mut self) {
        self.hits = self.hits.saturating_add(1);
    }

    /// Begins to go after `who`.
    pub(super) fn begin_attack(
        &mut self,
        ask: &Ask<'_>,
        input: &mut MoveInput,
        (who, by, blows, pace): (Other, usize, Option<u8>, Pace),
    ) -> (Goes, Act) {
        // Whether anything is between is looked at from its next thought on.
        (self.hits, self.killed, self.clear) = (0, None, false);
        let mut attack = Attack {
            who,
            by,
            blows,
            pace,
            lands: None,
            // The pace of its blows goes on from one attack to the next.
            next: self.next_blow.max(ask.now),
            swings: false,
        };
        let goes = self.attack_on(&mut attack, ask, input);
        (goes, Act::Attacks(attack))
    }

    /// Goes on with it, one more look at it.
    pub(super) fn attack_on(
        &mut self,
        attack: &mut Attack,
        ask: &Ask<'_>,
        input: &mut MoveInput,
    ) -> Goes {
        if self.killed == Some(attack.who) || attack.blows.is_some_and(|blows| self.hits >= blows) {
            return Goes::Done;
        }
        let known = self.inner.knows(attack.who).map(|known| known.met);
        let Some(met) = known.filter(|met| !met.is_nothing) else {
            return Goes::Failed;
        };
        let Some(strike) = ask.rules.strikes.get(attack.by) else {
            return Goes::Failed;
        };
        let (now, at) = (ask.now, ask.state.pos);
        let far = between(ask.around.body, at, &met);
        // What it throws stops at what is between; a blow is told so as it lands.
        let clear = strike.throws.is_none() || self.clear;
        if attack.lands.is_none() && attack.next <= now && far <= strike.reach && clear {
            attack.lands = Some(now + strike.lands);
            attack.next = now + strike.every;
            self.next_blow = attack.next;
        }
        if attack.lands.is_some_and(|lands| lands <= now) {
            attack.lands = None;
            self.deals = Some((attack.by, attack.who));
        }
        attack.swings = attack.lands.is_some() || now < attack.next;
        let close = match &strike.throws {
            // It keeps on it: one that runs is out of reach before the blow lands.
            None => strike.reach / 2.0,
            Some(_) if clear => strike.reach,
            // On, until nothing is between.
            Some(_) => NO_VIEW,
        };
        let flies = attack.pace.flies();
        if far <= close && (flies || !is_in_the_air(ask)) {
            input.buttons = if flies && is_aloft(ask) {
                MoveInput::FLY
            } else {
                0
            };
            turn(input, towards(at, met.feet), OFF_LOOK);
            return Goes::On;
        }
        let wide = ask.around.body.half_width.saturating_add(met.half);
        // `as` saturates.
        let near = wide.saturating_add((close * SUB_BLOCK_UNITS as f32) as i32);
        let goal = Goal::Near { at: met.feet, near };
        self.head(ask, input, (goal, met.feet), attack.pace)
    }
}
