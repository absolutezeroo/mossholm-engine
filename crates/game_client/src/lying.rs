//! The stacks that lie in the world, as this client knows them (ADR 0091): what the server told of each
//! ([`LyingTold`]), and the way it goes between two of its messages, by the function the server steps it with
//! ([`step_lying`]). Drawn, and heard, by `character::held::lying`.
//!
//! The server's word is where a stack is. What parts it from where it was drawn fades in a moment, so that a
//! correction is not seen as a jump.

use std::collections::BTreeMap;

use bevy::prelude::*;
use bevy::tasks::ComputeTaskPool;
use game_protocol::{LyingEnd, LyingEvent, LyingId, LyingStack};
use game_sim::{Blocks, LyingBody, TICK_HZ, VoxelWorld, step_lying};
use game_voxel::{BlockRegistry, ItemTypeId, SUB_BLOCK_UNITS, SubBlockPos};

use crate::coords::sub_block_to_vec3;
use crate::net::LyingTold;
use crate::schedule::ClientSet;

/// The most stacks kept, whatever the server tells: far above what lies in the chunks it tells of.
const MOST_KEPT: usize = 32 * 1024;
/// The most ticks one frame steps: after a longer one, stacks are late rather than the frame longer still.
const MOST_TICKS: u32 = 8;
/// The parts of a tick its clock counts.
const PARTS: u32 = 1 << 16;
/// Past this many stacks to step in a frame, threads share them, so many each.
const SHARE: usize = 256;
/// How fast a correction fades, by second.
const FADES: f32 = 14.0;
/// Past this many blocks a correction is a jump.
const JUMPS: f32 = 4.0;
/// How fast a stack comes down for its landing to be heard, in units a tick: about 2 blocks a second.
const LANDS: i32 = SUB_BLOCK_UNITS / 15;
/// The fastest a stack may be said to go, in units a tick.
const FASTEST: i32 = 8 * SUB_BLOCK_UNITS;

/// How they are drawn: the `lying` section (INV-22), `Default` being the code default.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct LyingSettings {
    /// How far from the camera they are drawn, in blocks.
    pub distance: f32,
    /// How many are drawn at once at most, the nearest first.
    pub most: usize,
}

impl Default for LyingSettings {
    fn default() -> Self {
        Self {
            distance: 128.0,
            most: 4096,
        }
    }
}

/// A stack that lies in the world.
#[derive(Clone, Debug)]
pub(crate) struct Lies {
    pub kind: ItemTypeId,
    pub count: u16,
    body: LyingBody,
    /// Where it was a tick ago.
    before: SubBlockPos,
    /// `false`: at rest, nothing is computed for it.
    moves: bool,
    /// What is left of the last correction, in blocks.
    off: Vec3,
}

/// Part of a stack on its way to who took it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Flies {
    pub kind: ItemTypeId,
    pub count: u16,
    pub from: Vec3,
    pub to: Vec3,
    /// The seconds since it was taken.
    pub since_s: f32,
}

/// What happened to a stack, to be heard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum LyingDid {
    Comes,
    Lands,
    Taken,
    Destroyed,
}

/// See [`LyingDid`].
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct LyingHappened {
    pub did: LyingDid,
    pub kind: ItemTypeId,
    pub at: Vec3,
}

/// Every stack this client was told of.
#[derive(Resource, Default, Debug)]
pub(crate) struct Lying {
    stacks: BTreeMap<LyingId, Lies>,
    /// By a number of their own, as many may leave one stack.
    flying: BTreeMap<u32, Flies>,
    flown: u32,
    /// What happened in this frame.
    pub happened: Vec<LyingHappened>,
    /// What went by of a tick, in [`PARTS`]. Each stack has its turns at a moment of its own ([`own_part`]):
    /// all of them in the one frame where a tick ends would hold that frame back, thirty times a second.
    part: u32,
}

impl Lying {
    /// Each stack, and where it is drawn in this frame: the middle of the bottom of its box.
    pub fn drawn(&self) -> impl Iterator<Item = (LyingId, &Lies, Vec3)> {
        self.stacks
            .iter()
            .map(|(&id, lies)| (id, lies, lies.drawn(part_of(id, self.part))))
    }

    pub fn flying(&self) -> impl Iterator<Item = (u32, &Flies)> {
        self.flying.iter().map(|(&number, flies)| (number, flies))
    }

    /// What flies and is there after the seconds `lasts` gives of its kind.
    pub fn arrive(&mut self, lasts: impl Fn(ItemTypeId) -> f32) {
        self.flying
            .retain(|_, flies| flies.since_s < lasts(flies.kind));
    }

    fn happens(&mut self, did: LyingDid, kind: ItemTypeId, at: Vec3) {
        self.happened.push(LyingHappened { did, kind, at });
    }

    /// What the server says happened. A stack it did not tell of, or one it says is where none may be,
    /// is left out.
    fn told(&mut self, event: LyingEvent) {
        match event {
            LyingEvent::Here(stack) => self.come(stack),
            LyingEvent::Came(stack) => {
                self.come(stack);
                self.happens(LyingDid::Comes, stack.kind, sub_block_to_vec3(stack.at));
            }
            LyingEvent::Moves { id, at, vel } => {
                if let (Some(body), Some(lies)) = (body_of(at, vel), self.stacks.get_mut(&id)) {
                    lies.put(body, true, part_of(id, self.part));
                }
            }
            LyingEvent::Rests { id, at } => {
                let body = body_of(at, SubBlockPos::default());
                if let (Some(body), Some(lies)) = (body, self.stacks.get_mut(&id)) {
                    lies.put(body, false, part_of(id, self.part));
                }
            }
            LyingEvent::Count { id, count } => {
                if let Some(lies) = self.stacks.get_mut(&id) {
                    lies.count = count.get();
                }
            }
            LyingEvent::Taken { id, to, left } => {
                let Some(lies) = self.stacks.get_mut(&id) else {
                    return;
                };
                let (kind, from) = (lies.kind, lies.drawn(part_of(id, self.part)));
                let count = lies.count.saturating_sub(left).max(1);
                lies.count = left;
                if left == 0 {
                    self.stacks.remove(&id);
                }
                self.happens(LyingDid::Taken, kind, from);
                if to.block().is_in_world() && self.flying.len() < MOST_KEPT {
                    let flies = Flies {
                        kind,
                        count,
                        from,
                        to: sub_block_to_vec3(to),
                        since_s: 0.0,
                    };
                    self.flown = self.flown.wrapping_add(1);
                    self.flying.insert(self.flown, flies);
                }
            }
            LyingEvent::Gone { id, why } => {
                let Some(lies) = self.stacks.remove(&id) else {
                    return;
                };
                if why == LyingEnd::Destroyed {
                    let at = lies.drawn(part_of(id, self.part));
                    self.happens(LyingDid::Destroyed, lies.kind, at);
                }
            }
        }
    }

    fn come(&mut self, stack: LyingStack) {
        let Some(body) = body_of(stack.at, stack.vel) else {
            return;
        };
        if self.stacks.len() >= MOST_KEPT && !self.stacks.contains_key(&stack.id) {
            debug!("more stacks lie around than this client keeps");
            return;
        }
        let lies = Lies {
            kind: stack.kind,
            count: stack.count.get(),
            body,
            before: stack.at,
            moves: true,
            off: Vec3::ZERO,
        };
        self.stacks.insert(stack.id, lies);
    }

    /// `seconds` go by.
    fn advance(&mut self, seconds: f32, world: &VoxelWorld, blocks: &BlockRegistry) {
        for flies in self.flying.values_mut() {
            flies.since_s += seconds;
        }
        let from = self.part;
        let due = u64::from(from) + (seconds * TICK_HZ as f32 * PARTS as f32).round() as u64;
        self.part = (due % u64::from(PARTS)) as u32;
        let faded = (-FADES * seconds).exp();
        let mut turns = Vec::new();
        for (&id, lies) in &mut self.stacks {
            lies.off *= faded;
            let ticks = ticks_of(id, from, due);
            if lies.moves && ticks > 0 {
                turns.push((lies, ticks));
            }
        }
        let landed = if turns.len() <= SHARE {
            step(&mut turns, world, blocks)
        } else {
            // Each reads the world and writes itself alone; the scope ends before anything else does.
            let shares = ComputeTaskPool::get().scope(|scope| {
                for share in turns.chunks_mut(SHARE) {
                    scope.spawn(async move { step(share, world, blocks) });
                }
            });
            shares.concat()
        };
        for (kind, at) in landed {
            self.happens(LyingDid::Lands, kind, at);
        }
    }
}

/// Where in a tick the turns of stack `id` are: spread by the golden ratio.
fn own_part(id: LyingId) -> u32 {
    id.0.wrapping_mul(0x9E37_79B9) >> 16
}

/// What went by of stack `id`'s own tick, 0 to 1, when `part` did of the clock's.
fn part_of(id: LyingId, part: u32) -> f32 {
    ((part + own_part(id)) % PARTS) as f32 / PARTS as f32
}

/// The ticks of stack `id` that end while the clock goes from `from` to `due`.
fn ticks_of(id: LyingId, from: u32, due: u64) -> u32 {
    let ended = |at: u64| (at + u64::from(own_part(id))) / u64::from(PARTS);
    let ticks = ended(due) - ended(u64::from(from));
    ticks.min(u64::from(MOST_TICKS)) as u32
}

/// Moves each by its number of ticks. Returns what came down, and where.
fn step(
    turns: &mut [(&mut Lies, u32)],
    world: &VoxelWorld,
    blocks: &BlockRegistry,
) -> Vec<(ItemTypeId, Vec3)> {
    let mut landed = Vec::new();
    for (lies, ticks) in turns {
        for _ in 0..*ticks {
            let was = lies.body;
            lies.before = was.at;
            // Its chunk may still be on its way: tried again.
            let Some(now) = step_lying(world, blocks, &was) else {
                break;
            };
            if now == was {
                lies.moves = false;
                break;
            }
            if now.grounded && !was.grounded && was.vel.y < -LANDS {
                landed.push((lies.kind, sub_block_to_vec3(now.at)));
            }
            lies.body = now;
        }
    }
    landed
}

impl Lies {
    fn drawn(&self, part: f32) -> Vec3 {
        let [from, to] = [self.before, self.body.at].map(sub_block_to_vec3);
        from.lerp(to, part.clamp(0.0, 1.0)) + self.off
    }

    /// It is `body` from now on, drawn where it was at first.
    fn put(&mut self, body: LyingBody, moves: bool, part: f32) {
        let drawn = self.drawn(part);
        self.body = body;
        self.before = body.at;
        self.moves = moves;
        let off = drawn - sub_block_to_vec3(body.at);
        self.off = if off.length() < JUMPS {
            off
        } else {
            Vec3::ZERO
        };
    }
}

/// The body at `at` going by `vel`; `None` where no stack may be, or at a speed none has.
fn body_of(at: SubBlockPos, vel: SubBlockPos) -> Option<LyingBody> {
    let slow = [vel.x, vel.y, vel.z]
        .iter()
        .all(|speed| (-FASTEST..=FASTEST).contains(speed));
    (at.block().is_in_world() && slow).then_some(LyingBody {
        at,
        vel,
        grounded: false,
    })
}

/// The windowed client's alone.
pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<LyingTold>()
        .init_resource::<LyingSettings>()
        .init_resource::<Lying>()
        .add_systems(
            Update,
            follow
                .run_if(resource_exists::<Blocks>)
                .in_set(ClientSet::Scene),
        );
    crate::session::reset_on_leave::<LyingTold>(app);
    crate::session::reset_on_leave::<Lying>(app);
}

/// Takes what the server told, and moves what moves.
pub(crate) fn follow(
    time: Res<'_, Time>,
    (world, blocks): (Res<'_, VoxelWorld>, Res<'_, Blocks>),
    mut told: ResMut<'_, LyingTold>,
    mut lying: ResMut<'_, Lying>,
) {
    let still = lying.stacks.is_empty() && lying.flying.is_empty() && lying.happened.is_empty();
    if told.0.is_empty() && still {
        return;
    }
    let lying = &mut *lying;
    lying.happened.clear();
    lying.advance(time.delta_secs(), &world, &blocks.0);
    for event in std::mem::take(&mut told.0) {
        lying.told(event);
    }
}

#[cfg(test)]
mod tests;
