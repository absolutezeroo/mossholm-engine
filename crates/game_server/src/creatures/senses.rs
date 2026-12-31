//! What a creature knows of the others near it (ADR 0097): it sees, hears and smells them, one way being
//! enough, and remembers where each last was for a while. Those it feels something for move its gauges.
//!
//! It looks about every few ticks, the less often the farther the nearest player is, and at the few nearest
//! only: a crowd costs no more than a handful.

use game_content::creatures::{CreatureSenses, Sight};
use game_persistence::{MAX_CREATURE_TRUSTS, MAX_TRUST, StoredTrust};
use game_protocol::{CreatureId, MoveInput, PlayerId};
use game_sim::{GaugesHeld, MoveState, SimVel, TICK_HZ, VoxelWorld};
use game_voxel::raycast::raycast_cells;
use game_voxel::{
    BlockFlags, BlockRegistry, ItemTypeId, SUB_BLOCK_UNITS, SubBlockPos, raycast::RayCell,
};

use super::KindId;
use super::herd::Herd;
use super::mind::Ask;
use super::rules::Whom;
use super::way::yaw_to;

/// How many others one knows of.
pub(super) const MOST_KNOWN: usize = 8;
/// How many of those that are near it looks at, the nearest first.
const MOST_LOOKED_AT: usize = 16;
/// How long it remembers one it senses no more, in ticks.
const REMEMBERS: u64 = 10 * TICK_HZ as u64;
/// The most time one look counts for, in ticks: it did not look before that.
const LOOK_COUNTS: u64 = TICK_HZ as u64;
/// How long who made a gauge go up by a call or a blow counts as its cause, in ticks.
const BLAMED: u64 = 30 * TICK_HZ as u64;
/// How far a step, a run and a block broken or placed are heard, in blocks, by one that hears at 1.
const STEP_HEARD: f32 = 8.0;
pub(super) const RUN_HEARD: f32 = 16.0;
pub(super) const WORK_HEARD: f32 = 24.0;
/// What a wall leaves of how far one is heard.
const THROUGH_A_WALL: f32 = 0.5;
/// The light under which one is seen the least far, and from which it is seen as far as may be.
const DARK: u8 = 4;
const LIT: u8 = 9;
/// What sneaking leaves of how far one is seen.
const SNEAKING_SEEN: f32 = 0.5;
/// What sleep leaves of how well it hears.
pub(super) const ASLEEP_HEARS: f32 = 0.5;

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
    pub sneaks: bool,
    /// A player whose mode is not `sensed`: watched, and nothing else.
    pub is_nothing: bool,
    /// The light where it is, from 0 to 15, when that says whether it is seen.
    pub lit: Option<u8>,
    /// What a player has in hand.
    pub holds: Option<ItemTypeId>,
}

/// How far the body that moved so is heard.
pub(super) fn loudness(vel: SimVel, movement: &MoveState) -> f32 {
    let still = vel.0.x == 0 && vel.0.z == 0;
    let held = |button: u8| movement.prev_buttons & button != 0;
    if still || !movement.on_ground || movement.flying() || held(MoveInput::SNEAK) {
        0.0
    } else if held(MoveInput::SPRINT) {
        RUN_HEARD
    } else {
        STEP_HEARD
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

/// How far a creature with `senses` may sense anything, in blocks: beyond, nobody is looked at.
pub(super) fn reach(senses: &CreatureSenses) -> f32 {
    let sees = senses.sees.map_or(0.0, |sight| sight.range);
    sees.max(senses.smells).max(senses.hears * WORK_HEARD)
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
        let hears = met.loud * by.hears * if self.asleep { ASLEEP_HEARS } else { 1.0 };
        far <= by.smells
            || far <= hears * THROUGH_A_WALL
            || (far <= hears && self.nothing_hides(met))
            || (!self.asleep && by.sees.is_some_and(|sight| self.sees(sight, met, far)))
    }

    fn sees(&self, sight: Sight, met: &Met, far: f32) -> bool {
        let sneaks = if met.sneaks { SNEAKING_SEEN } else { 1.0 };
        let range = sight.range * sneaks * shown(sight.dark, met.lit);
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

/// What is left of how far one is seen, `lit` being the light where it is, for one of whose sight the dark leaves
/// `dark`.
fn shown(dark: f32, lit: Option<u8>) -> f32 {
    lit.map_or(1.0, |lit| {
        let share = f32::from(lit.saturating_sub(DARK)) / f32::from(LIT - DARK);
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
        self.knows.retain(|known| known.at + REMEMBERS > now);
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
            Some(known) => (known.met, known.at, known.told) = (met, now, true),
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
            known.met = Met {
                lit: known.met.lit,
                ..met
            };
        }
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
            (known.met, known.at, known.told) = (met, now, false);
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

    /// Those that are the cause of one of its gauges at the tick `now` for what they did.
    pub fn blamed(&self, now: u64) -> impl Iterator<Item = Other> + '_ {
        let blames = self.blames.iter();
        blames
            .filter(move |blame| blame.at + BLAMED > now)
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
            let amount = amount.round() as i32;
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
            .chain(&band.young);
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
                            && blame.at + BLAMED > ask.now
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
            | Self::Young => false,
        }
    }
}
