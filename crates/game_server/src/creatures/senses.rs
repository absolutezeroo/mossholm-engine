//! What a creature knows of the others near it (ADR 0097): it sees, hears and smells them, one way being
//! enough, and remembers where each last was for a while. Those it feels something for move its gauges.
//!
//! It looks about every few ticks, the less often the farther the nearest player is, and at the few nearest
//! only: a crowd costs no more than a handful.

use bevy::prelude::Resource;
use game_content::bodies::{BodyNoise, BodyNoises};
use game_content::creatures::{CreatureSenses, Sight};
use game_persistence::{MAX_CREATURE_TRUSTS, MAX_TRUST, StoredTrust};
use game_protocol::{CreatureId, MoveInput, PlayerId};
use game_sim::{Bodies, BodyId, BodyState, GaugesHeld, MoveState, SimVel, TICK_HZ, VoxelWorld};
use game_voxel::raycast::raycast_cells;
use game_voxel::{
    BlockFlags, BlockRegistry, ItemTypeId, SUB_BLOCK_UNITS, SubBlockPos, raycast::RayCell,
};

use super::herd::Herd;
use super::mind::Ask;
use super::rules::{Moves, Whom};
use super::traits::by_traits;
use super::way::yaw_to;
use super::{KindId, Land};

/// How many others one knows of.
pub(super) const MOST_KNOWN: usize = 8;
/// How many of those that are near it looks at, the nearest first.
const MOST_LOOKED_AT: usize = 16;
/// The most time one look counts for, in ticks: it did not look before that.
const LOOK_COUNTS: u64 = TICK_HZ as u64;
/// No noise is heard farther, in blocks, however loud it is and however well one hears: a look costs the chunks as
/// far as anything may be sensed.
pub(super) const MOST_HEARD: f32 = 72.0;

/// How far what a body does is heard, in blocks, by one that hears at 1.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Loudness {
    pub step: f32,
    pub run: f32,
    /// A block it breaks or places.
    pub work: f32,
}

impl Loudness {
    /// That of a body whose file says nothing of it, and of the engine's own.
    pub const DEFAULT: Self = Self {
        step: 8.0,
        run: 16.0,
        work: 24.0,
    };

    fn of(noise: BodyNoise) -> Self {
        let blocks = |units: Option<i32>, otherwise: f32| {
            units.map_or(otherwise, |units| units as f32 / SUB_BLOCK_UNITS as f32)
        };
        Self {
            step: blocks(noise.step, Self::DEFAULT.step),
            run: blocks(noise.run, Self::DEFAULT.run),
            work: blocks(noise.work, Self::DEFAULT.work),
        }
    }

    /// How far a body that moved so is heard.
    pub(super) fn moved(self, vel: SimVel, movement: &MoveState) -> f32 {
        let still = vel.0.x == 0 && vel.0.z == 0;
        let held = |button: u8| movement.prev_buttons & button != 0;
        if still || !movement.on_ground || movement.flying() || held(MoveInput::SNEAK) {
            0.0
        } else if held(MoveInput::SPRINT) {
            self.run
        } else {
            self.step
        }
    }
}

/// How loud each body is, by its number ([`BodyId`]): those past the end are [`Loudness::DEFAULT`].
#[derive(Resource, Clone, PartialEq, Debug, Default)]
pub(crate) struct HowLoud(Vec<Loudness>);

impl HowLoud {
    /// Those of `noises`, among `bodies`.
    pub(crate) fn new(noises: &BodyNoises, bodies: &Bodies) -> Self {
        let mut all = Vec::new();
        for (name, noise) in noises {
            let Some(BodyId(id)) = bodies.named(name) else {
                continue;
            };
            let place = usize::from(id);
            if all.len() <= place {
                all.resize(place + 1, Loudness::DEFAULT);
            }
            if let Some(loud) = all.get_mut(place) {
                *loud = Loudness::of(*noise);
            }
        }
        Self(all)
    }

    pub(super) fn of(&self, BodyId(id): BodyId) -> Loudness {
        let own = self.0.get(usize::from(id)).copied();
        own.unwrap_or(Loudness::DEFAULT)
    }

    /// That of a player whose body is held as `state` says: without it, the one players get among `bodies`.
    pub(super) fn of_player(&self, state: Option<&BodyState>, bodies: &Bodies) -> Loudness {
        self.of(state.map_or_else(|| bodies.players().body, |state| state.body))
    }

    /// How far the loudest thing that any body does is heard: no less than without a word of the packs.
    pub(super) fn loudest(&self) -> f32 {
        (self.0.iter())
            .flat_map(|loud| [loud.step, loud.run, loud.work])
            .fold(Loudness::DEFAULT.work, f32::max)
    }
}

/// One that a creature may know of.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Other {
    Player(PlayerId),
    Creature(CreatureId),
}

impl Other {
    pub(crate) fn creature(self) -> Option<CreatureId> {
        match self {
            Self::Creature(creature) => Some(creature),
            Self::Player(_) => None,
        }
    }

    pub(crate) fn player(self) -> Option<PlayerId> {
        match self {
            Self::Player(player) => Some(player),
            Self::Creature(_) => None,
        }
    }
}

/// One as it is now, for those that may sense it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Met {
    pub who: Other,
    /// `None`: a player.
    pub kind: Option<KindId>,
    pub feet: SubBlockPos,
    /// Over its feet, in units.
    pub eyes: i32,
    /// From the middle of its body to its side, in units.
    pub half: i32,
    /// How far it is heard, in blocks, by one that hears at 1.
    pub loud: f32,
    /// The same of a block it breaks or places, for a player.
    pub works: f32,
    pub sneaks: bool,
    /// A player whose mode is not `sensed`: watched, and nothing else.
    pub is_nothing: bool,
    /// The light where it is, from 0 to 15, when that says whether it is seen.
    pub lit: Option<u8>,
    /// What a player has in hand.
    pub holds: Option<ItemTypeId>,
}

impl Met {
    /// The same, in the light that `before` was last seen in when nobody looked at where this one is.
    fn lit_as(self, before: &Self) -> Self {
        let lit = self.lit.or(before.lit);
        Self { lit, ..self }
    }
}

/// One it knows of.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Known {
    pub met: Met,
    /// The tick it was last sensed.
    pub at: u64,
    /// Which of its feelings had their `at_once` for it, a bit each.
    struck: u16,
    /// A call told it of this one since it last sensed it: it tells nobody of it.
    pub told: bool,
}

impl Known {
    fn new(met: Met, at: u64) -> Self {
        Self {
            met,
            at,
            struck: 0,
            told: false,
        }
    }
}

/// The group of one, as it knows of it.
#[derive(Clone, PartialEq, Debug, Default)]
pub(super) struct Band {
    pub leader: Option<Known>,
    pub mate: Option<Known>,
    /// The one it came with or was born of.
    pub parent: Option<Known>,
    /// The nearest that came with it or was born of it.
    pub young: Option<Known>,
    /// The nearest it may have young with.
    pub partner: Option<Known>,
    /// Itself counted; 0 before it looked.
    pub count: usize,
}

/// Distance between two places in blocks.
pub(super) fn apart(one: SubBlockPos, other: SubBlockPos) -> f32 {
    let along = |a: i32, b: i32| (i64::from(a) - i64::from(b)) as f32 / SUB_BLOCK_UNITS as f32;
    let (x, y, z) = (
        along(one.x, other.x),
        along(one.y, other.y),
        along(one.z, other.z),
    );
    (x * x + y * y + z * z).sqrt()
}

/// How far a creature with `senses` may sense anything, in blocks, where the loudest noise is heard at `loudest`:
/// beyond, nobody is looked at.
pub(super) fn reach(senses: &CreatureSenses, loudest: f32) -> f32 {
    let sees = senses.sees.map_or(0.0, |sight| sight.range);
    let hears = (senses.hears * loudest).min(MOST_HEARD);
    sees.max(senses.smells).max(hears)
}

/// How much one that has `trusts` trusts `player`, in thousandths.
pub(super) fn trust_in(trusts: &[StoredTrust], player: PlayerId) -> i32 {
    (trusts.iter().find(|trust| trust.player == player)).map_or(0, |trust| trust.value)
}

/// How much one at `far` blocks counts for a feeling that reaches `within`: whole in the nearer half.
fn share(far: f32, within: f32) -> f32 {
    let half = within / 2.0;
    ((within - far) / half).clamp(0.0, 1.0)
}

/// Keeps of `near` those that one looks at, the nearest first, each with how far it is.
pub(super) fn keep_nearest(near: &mut Vec<(f32, Met)>) {
    near.sort_by(|(far, one), (farther, other)| {
        far.total_cmp(farther).then(one.who.cmp(&other.who))
    });
    near.truncate(MOST_LOOKED_AT);
}

/// What a creature needs and knows: what its mind decides from.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Inner {
    pub needs: GaugesHeld,
    pub knows: Vec<Known>,
    pub band: Band,
    /// The players it trusts, each once; the others are strangers.
    pub trusts: Vec<StoredTrust>,
    /// What each trait of its kind is for it, in thousandths, in their order.
    pub traits: Vec<i32>,
    /// Where its home is, once it has one.
    pub home: Option<SubBlockPos>,
    pub harmed: Option<LastHarm>,
    /// Who made its gauges go up otherwise than by being sensed: the last for each.
    blames: Vec<Blame>,
    /// The tick of its last look about it, and of the next.
    pub looked: u64,
    pub looks: u64,
}

/// The last harm that took something from a creature.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct LastHarm {
    pub at: u64,
    pub by: Option<Other>,
}

/// One that made a gauge go up at once, by a call that was about it or by its blow.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Blame {
    gauge: usize,
    who: Other,
    /// In thousandths.
    by: i32,
    at: u64,
}

/// Where one senses from.
#[derive(Clone, Copy)]
pub(super) struct Sensing<'a> {
    pub world: &'a VoxelWorld,
    pub blocks: &'a BlockRegistry,
    pub feet: SubBlockPos,
    pub eyes: i32,
    pub yaw: u16,
    pub asleep: bool,
}

impl Sensing<'_> {
    /// Whether `met` is sensed, at `far` blocks.
    fn senses(&self, by: &CreatureSenses, met: &Met, far: f32) -> bool {
        let hears = met.loud * by.hears * if self.asleep { by.asleep } else { 1.0 };
        far <= by.smells
            || far <= hears * by.through_walls
            || (far <= hears && self.nothing_hides(met))
            || (!self.asleep && by.sees.is_some_and(|sight| self.sees(sight, met, far)))
    }

    fn sees(&self, sight: Sight, met: &Met, far: f32) -> bool {
        let sneaks = if met.sneaks { sight.sneaking } else { 1.0 };
        let range = sight.range * sneaks * shown(sight, met.lit);
        far <= range
            && turned_from((self.feet, self.yaw), met.feet) <= sight.angle / 2.0
            && self.nothing_hides(met)
    }

    fn nothing_hides(&self, met: &Met) -> bool {
        sees_through(
            (self.world, self.blocks),
            (self.feet, self.eyes),
            (met.feet, met.eyes),
        )
    }
}

/// What the light where one is leaves of how far `sight` sees it.
fn shown(sight: Sight, lit: Option<u8>) -> f32 {
    let (Sight { dark, .. }, (dim, whole)) = (sight, sight.lit);
    lit.map_or(1.0, |lit| {
        // The file was checked: the first is under the second.
        let share =
            f32::from(lit.saturating_sub(dim)) / f32::from(whole.saturating_sub(dim).max(1));
        dark + (1.0 - dark) * share.min(1.0)
    })
}

/// How far aside of the way `yaw` one at `from` would turn to face `to`, in degrees.
pub(super) fn turned_from((from, yaw): (SubBlockPos, u16), to: SubBlockPos) -> f32 {
    let (x, z) = (to.x.saturating_sub(from.x), to.z.saturating_sub(from.z));
    // Right over or under it, no way is before nor behind.
    if (x, z) == (0, 0) {
        return 0.0;
    }
    let off = yaw_to(x, z).wrapping_sub(yaw).cast_signed();
    f32::from(off.unsigned_abs()) / 65_536.0 * 360.0
}

/// Farther than this from a player, no body is seen to come, in blocks.
const SEEN_FROM: f32 = 128.0;

/// Whether a player whose feet are at `from` and whose eyes are `eyes` units over them may see a body `tall` that stands at
/// `feet`, wherever they look: its feet, its middle or its head. What comes does so where this is not, when it can.
pub(super) fn may_see(
    land: Land<'_>,
    (from, eyes): (SubBlockPos, i32),
    (feet, tall): (SubBlockPos, i32),
) -> bool {
    apart(from, feet) <= SEEN_FROM
        && [0, tall / 2, tall]
            .into_iter()
            .any(|up| sees_through((land.world, land.blocks), (from, eyes), (feet, up)))
}

/// Whether nothing hides one place from the other, each some units over feet, and all between is loaded.
pub(super) fn sees_through(
    (world, blocks): (&VoxelWorld, &BlockRegistry),
    (from, eyes): (SubBlockPos, i32),
    (to, up): (SubBlockPos, i32),
) -> bool {
    let place = |feet: SubBlockPos, over: i32| {
        [feet.x, feet.y.saturating_add(over), feet.z]
            .map(|axis| axis as f32 / SUB_BLOCK_UNITS as f32)
    };
    let (from, to) = (place(from, eyes), place(to, up));
    let way = [0, 1, 2].map(|axis: usize| {
        to.get(axis).copied().unwrap_or_default() - from.get(axis).copied().unwrap_or_default()
    });
    let long = (way.iter().map(|axis| axis * axis).sum::<f32>()).sqrt();
    let mut unknown = false;
    let hidden = raycast_cells(from, way, long, |cell| match world.cell(cell) {
        None => {
            unknown = true;
            RayCell::Unknown
        }
        Some(cell) => {
            let hides = |id| blocks.is(id, BlockFlags::OPAQUE);
            if hides(cell.first) || hides(cell.second) {
                RayCell::Full
            } else {
                RayCell::Empty
            }
        }
    });
    hidden.is_none() && !unknown
}

impl Inner {
    pub fn new(needs: GaugesHeld) -> Self {
        Self {
            needs,
            knows: Vec::new(),
            band: Band::default(),
            trusts: Vec::new(),
            traits: Vec::new(),
            home: None,
            harmed: None,
            blames: Vec::new(),
            looked: 0,
            looks: 0,
        }
    }

    /// One look about it at the tick `now`: which of `near` it senses, each with how far it is, and what that
    /// does to it.
    pub fn look(
        &mut self,
        ask: &Ask<'_>,
        (by, from): (&CreatureSenses, Sensing<'_>),
        mut near: Vec<(f32, Met)>,
    ) {
        let now = ask.now;
        keep_nearest(&mut near);
        for (far, met) in near {
            if !from.senses(by, &met, far) {
                continue;
            }
            let known = self.knows.iter_mut().find(|known| known.met.who == met.who);
            if let Some(known) = known {
                known.met = met;
                known.at = now;
                known.told = false;
            } else {
                self.knows.push(Known::new(met, now));
            }
        }
        self.knows
            .retain(|known| known.at + ask.rules.remembers > now);
        // The last sensed, then the nearest.
        self.knows.sort_by(|one, other| {
            let far = |known: &Known| apart(known.met.feet, from.feet);
            (other.at.cmp(&one.at))
                .then(far(one).total_cmp(&far(other)))
                .then(one.met.who.cmp(&other.met.who))
        });
        self.knows.truncate(MOST_KNOWN);
        self.feel(
            ask,
            from.feet,
            now.saturating_sub(self.looked).min(LOOK_COUNTS),
        );
        self.looked = now;
    }

    /// A call says where `met` is, at the tick `now`: it knows it as if it had sensed it, unless it just did.
    pub fn learn(&mut self, met: Met, now: u64) {
        let known = self.knows.iter_mut().find(|known| known.met.who == met.who);
        match known {
            Some(known) if !known.told && known.at + LOOK_COUNTS > now => {}
            Some(known) => {
                (known.met, known.at, known.told) = (met.lit_as(&known.met), now, true);
            }
            None => {
                self.knows.truncate(MOST_KNOWN - 1);
                self.knows.push(Known {
                    told: true,
                    ..Known::new(met, now)
                });
            }
        }
    }

    /// The one it is after is now as `met` says: it does not lose sight of it between two looks, as long as it sensed it
    /// in the last one.
    pub fn keeps_eyes_on(&mut self, met: Met) {
        let known = self.knows.iter_mut().find(|known| known.met.who == met.who);
        if let Some(known) = known.filter(|known| known.at >= self.looked) {
            known.met = met.lit_as(&known.met);
        }
    }

    /// The light where `known` is, as it last sensed it: one of its group too, which it knows of without that.
    pub fn light_on(&self, known: &Known) -> Option<u8> {
        known.met.lit.or_else(|| self.knows(known.met.who)?.met.lit)
    }

    /// It knows nothing more of where `who` is.
    pub fn forget(&mut self, who: Other) {
        self.knows.retain(|known| known.met.who != who);
    }

    /// `by` struck it at the tick `now`: it felt where that one is, as surely as if it saw it.
    pub fn struck(&mut self, by: Option<Met>, now: u64) {
        self.harmed = Some(LastHarm {
            at: now,
            by: by.map(|met| met.who),
        });
        let Some(met) = by else {
            return;
        };
        let known = self.knows.iter_mut().find(|known| known.met.who == met.who);
        if let Some(known) = known {
            (known.met, known.at, known.told) = (met.lit_as(&known.met), now, false);
        } else {
            self.knows.truncate(MOST_KNOWN - 1);
            self.knows.push(Known::new(met, now));
        }
    }

    /// `who` made its gauge `gauge` go by `by` at the tick `now`: it is its cause for a while, if that made it go up.
    pub fn blames(&mut self, who: Other, (gauge, by): (usize, i32), now: u64) {
        if by > 0 {
            self.blames.retain(|blame| blame.gauge != gauge);
            let at = now;
            self.blames.push(Blame { gauge, who, by, at });
        }
    }

    /// Those that are the cause of one of its gauges at the tick `now` for what they did in the last `ticks`.
    pub fn blamed(&self, ticks: u64, now: u64) -> impl Iterator<Item = Other> + '_ {
        let blames = self.blames.iter();
        blames
            .filter(move |blame| blame.at + ticks > now)
            .map(|blame| blame.who)
    }

    /// It trusts `player` that much more, or less, at the time `clock` of the world. It forgets one it trusts no more,
    /// and past [`MAX_CREATURE_TRUSTS`] the one it trusts the least, then the one it has not seen for the longest.
    pub fn trust(&mut self, player: PlayerId, by: i32, clock: u64) {
        let was = trust_in(&self.trusts, player);
        let value = was.saturating_add(by).clamp(0, MAX_TRUST);
        self.trusts.retain(|trust| trust.player != player);
        if value == 0 {
            return;
        }
        if self.trusts.len() >= MAX_CREATURE_TRUSTS {
            let least = (self.trusts.iter().enumerate())
                .min_by_key(|(_, trust)| (trust.value, trust.seen))
                .map(|(at, _)| at);
            if let Some(least) = least {
                self.trusts.remove(least);
            }
        }
        self.trusts.push(StoredTrust {
            player,
            value,
            seen: clock,
        });
        self.trusts.sort_by_key(|trust| trust.player);
    }

    /// Its group is `herd` at the tick `now`.
    pub fn keep_to(&mut self, herd: &Herd, now: u64) {
        let known = |met: Option<Met>| met.map(|met| Known::new(met, now));
        self.band = Band {
            leader: known(herd.leader),
            mate: known(herd.mate),
            parent: known(herd.parent),
            young: known(herd.young),
            partner: known(herd.partner),
            count: herd.count,
        };
    }

    /// What those it senses now do to its gauges, in `ticks`.
    fn feel(&mut self, ask: &Ask<'_>, feet: SubBlockPos, ticks: u64) {
        let rules = ask.rules;
        for (at, feels) in rules.feels.iter().enumerate() {
            if !(feels.when.as_ref()).is_none_or(|when| ask.holds(when, self)) {
                continue;
            }
            let once = 1_u16.checked_shl(u32::try_from(at).unwrap_or(u32::MAX));
            let mut amount = 0.0;
            for known in &mut self.knows {
                let far = apart(known.met.feet, feet);
                if known.at != ask.now
                    || known.met.is_nothing
                    || far >= feels.within
                    || !feels.of.names(&known.met, &self.trusts)
                {
                    continue;
                }
                amount +=
                    feels.each_s as f32 * share(far, feels.within) * ticks as f32 / TICK_HZ as f32;
                if let Some(once) = once
                    && known.struck & once == 0
                {
                    known.struck |= once;
                    amount += feels.at_once as f32;
                }
            }
            // `as` saturates.
            let amount = by_traits(
                rules,
                &self.traits,
                Moves::Feels(feels.gauge),
                amount.round() as i32,
            );
            if amount != 0 {
                rules
                    .gauges
                    .add(&mut self.needs, feels.gauge, amount, ask.now);
            }
        }
    }

    pub fn knows(&self, who: Other) -> Option<&Known> {
        let band = &self.band;
        let group = (band.leader.iter())
            .chain(&band.mate)
            .chain(&band.parent)
            .chain(&band.young)
            .chain(&band.partner);
        (self.knows.iter().chain(group)).find(|known| known.met.who == who)
    }

    /// The same for a step of a deed that is about `about`: that one as long as it is known and `whom` says it,
    /// however near another comes. The first that is chosen among several is noted there, and another once
    /// that one is forgotten.
    pub fn find_for(
        &self,
        about: &mut Option<Other>,
        whom: &Whom,
        ask: &Ask<'_>,
    ) -> Option<&Known> {
        let kept = about.and_then(|who| self.knows.iter().find(|known| known.met.who == who));
        if let Some(kept) = kept.filter(|kept| whom.names(&kept.met, &self.trusts)) {
            return Some(kept);
        }
        let found = self.find(whom, ask)?;
        if kept.is_none() && whom.names(&found.met, &self.trusts) {
            *about = Some(found.met.who);
        }
        Some(found)
    }

    /// The nearest it knows that `whom` says, or the one that is the cause.
    pub fn find(&self, whom: &Whom, ask: &Ask<'_>) -> Option<&Known> {
        let far = |known: &Known| apart(known.met.feet, ask.state.pos);
        match whom {
            Whom::Player
            | Whom::Kinds(_)
            | Whom::Trusted(_)
            | Whom::Stranger(_)
            | Whom::Holding(_) => (self.knows.iter())
                .filter(|known| whom.names(&known.met, &self.trusts))
                .min_by(|one, other| far(one).total_cmp(&far(other))),
            Whom::Leader => self.band.leader.as_ref(),
            Whom::Group => self.band.mate.as_ref(),
            Whom::Parent => self.band.parent.as_ref(),
            Whom::Young => self.band.young.as_ref(),
            Whom::Mate => self.band.partner.as_ref(),
            // Whatever its mode: one does not strike unseen.
            Whom::Striker => self.knows((self.harmed?).by?),
            Whom::Cause(gauge) => {
                let moves = |known: &Known| {
                    let feels = ask.rules.feels.iter().filter(|feels| {
                        feels.gauge == *gauge
                            && (feels.each_s > 0 || feels.at_once > 0)
                            && feels.of.names(&known.met, &self.trusts)
                    });
                    // Those it may feel it for, by how much; the farther ones after all of them.
                    let felt = feels.map(|feels| {
                        let most = feels.each_s.max(feels.at_once) as f32;
                        most * share(far(known), feels.within)
                    });
                    let blamed = self.blames.iter().filter(|blame| {
                        blame.gauge == *gauge
                            && blame.who == known.met.who
                            && blame.at + ask.rules.blames > ask.now
                    });
                    felt.chain(blamed.map(|blame| blame.by as f32))
                        .reduce(|one, other| one + other)
                };
                (self.knows.iter())
                    .filter(|known| !known.met.is_nothing)
                    .filter_map(|known| Some((moves(known)?, known)))
                    .max_by(|(one, known), (other, than)| {
                        one.total_cmp(other).then(far(than).total_cmp(&far(known)))
                    })
                    .map(|(_, known)| known)
            }
        }
    }
}

impl Whom {
    /// Whether `met` is one of these, for one that has `trusts`; nobody is a cause, nor of a group, by itself.
    fn names(&self, met: &Met, trusts: &[StoredTrust]) -> bool {
        let trust = || match met.who {
            Other::Player(player) => Some(trust_in(trusts, player)),
            Other::Creature(_) => None,
        };
        match self {
            Self::Player => met.kind.is_none(),
            Self::Kinds(kinds) => met.kind.is_some_and(|kind| kinds.contains(&kind)),
            Self::Trusted(least) => trust().is_some_and(|trust| trust >= *least),
            Self::Stranger(under) => trust().is_some_and(|trust| trust < *under),
            Self::Holding(items) => met.holds.is_some_and(|item| items.contains(&item)),
            Self::Cause(_)
            | Self::Leader
            | Self::Group
            | Self::Striker
            | Self::Parent
            | Self::Young
            | Self::Mate => false,
        }
    }
}
