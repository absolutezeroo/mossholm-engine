//! What a creature knows of the others near it (ADR 0097): it sees, hears and smells them, one way being
//! enough, and remembers where each last was for a while. Those it feels something for move its gauges.
//!
//! It looks about every few ticks, the less often the farther the nearest player is, and at the few nearest
//! only: a crowd costs no more than a handful.

use game_content::creatures::{CreatureSenses, Sight};
use game_protocol::{CreatureId, MoveInput, PlayerId};
use game_sim::{GaugesHeld, MoveState, SimVel, TICK_HZ, VoxelWorld};
use game_voxel::spatial::raycast_cells;
use game_voxel::{BlockFlags, BlockRegistry, SUB_BLOCK_UNITS, SubBlockPos, spatial::RayCell};

use super::KindId;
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
/// How far a step, a run and a block broken or placed are heard, in blocks, by one that hears at 1.
const STEP_HEARD: f32 = 8.0;
const RUN_HEARD: f32 = 16.0;
pub(super) const WORK_HEARD: f32 = 24.0;
/// What sneaking leaves of how far one is seen.
const SNEAKING_SEEN: f32 = 0.5;
/// What sleep leaves of how well it hears.
const ASLEEP_HEARS: f32 = 0.5;

/// One that a creature may know of.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Other {
    Player(PlayerId),
    Creature(CreatureId),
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
    /// How far it is heard, in blocks, by one that hears at 1.
    pub loud: f32,
    pub sneaks: bool,
    /// A player that builds freely: watched, and nothing else.
    pub is_nothing: bool,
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

/// How much one at `far` blocks counts for a feeling that reaches `within`: whole in the nearer half.
fn share(far: f32, within: f32) -> f32 {
    let half = within / 2.0;
    ((within - far) / half).clamp(0.0, 1.0)
}

/// What a creature needs and knows: what its mind decides from.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Inner {
    pub needs: GaugesHeld,
    pub knows: Vec<Known>,
    /// The tick of its last look about it, and of the next.
    pub looked: u64,
    pub looks: u64,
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
        let hears = by.hears * if self.asleep { ASLEEP_HEARS } else { 1.0 };
        far <= by.smells
            || far <= met.loud * hears
            || (!self.asleep && by.sees.is_some_and(|sight| self.sees(sight, met, far)))
    }

    fn sees(&self, sight: Sight, met: &Met, far: f32) -> bool {
        let range = sight.range * if met.sneaks { SNEAKING_SEEN } else { 1.0 };
        if far > range {
            return false;
        }
        turned_from((self.feet, self.yaw), met.feet) <= sight.angle / 2.0
            && sees_through(
                (self.world, self.blocks),
                (self.feet, self.eyes),
                (met.feet, met.eyes),
            )
    }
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
        near.sort_by(|(far, one), (farther, other)| {
            far.total_cmp(farther).then(one.who.cmp(&other.who))
        });
        near.truncate(MOST_LOOKED_AT);
        for (far, met) in near {
            if !from.senses(by, &met, far) {
                continue;
            }
            let known = self.knows.iter_mut().find(|known| known.met.who == met.who);
            if let Some(known) = known {
                known.met = met;
                known.at = now;
            } else {
                self.knows.push(Known {
                    met,
                    at: now,
                    struck: 0,
                });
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
                    || !feels.of.names(&known.met)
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
        self.knows.iter().find(|known| known.met.who == who)
    }

    /// The nearest it knows that `whom` says, or the one that is the cause.
    pub fn find(&self, whom: &Whom, ask: &Ask<'_>) -> Option<&Known> {
        let far = |known: &Known| apart(known.met.feet, ask.state.pos);
        match whom {
            Whom::Player | Whom::Kinds(_) => (self.knows.iter())
                .filter(|known| whom.names(&known.met))
                .min_by(|one, other| far(one).total_cmp(&far(other))),
            Whom::Cause(gauge) => {
                let moves = |known: &Known| {
                    let feels = ask.rules.feels.iter().filter(|feels| {
                        feels.gauge == *gauge
                            && (feels.each_s > 0 || feels.at_once > 0)
                            && feels.of.names(&known.met)
                    });
                    // Those it may feel it for, by how much; the farther ones after all of them.
                    feels
                        .map(|feels| {
                            let most = feels.each_s.max(feels.at_once) as f32;
                            most * share(far(known), feels.within)
                        })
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
    /// Whether `met` is one of these; nobody is a cause by itself.
    fn names(&self, met: &Met) -> bool {
        match self {
            Self::Player => met.kind.is_none(),
            Self::Kinds(kinds) => met.kind.is_some_and(|kind| kinds.contains(&kind)),
            Self::Cause(_) => false,
        }
    }
}
