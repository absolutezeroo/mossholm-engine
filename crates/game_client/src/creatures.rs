//! The creatures near the player, as this client knows them (ADR 0096): what the server told of each
//! ([`CreaturesTold`]), and the way it goes between two of its messages, by the function the server steps it
//! with ([`step_player`]), its input held. Drawn by `character::creatures`, as the packs say ([`looks`]).
//!
//! The server's word is where a creature is and what it does. What parts it from where it was drawn fades in a
//! moment, so that a correction is not seen as a jump; nor is a step it goes up at once.

use std::collections::BTreeMap;

use bevy::prelude::*;
use bevy::tasks::ComputeTaskPool;
use game_protocol::{CreatureEvent, CreatureId, CreatureName, CreatureState, MoveInput};
use game_sim::{Blocks, Bodies, BodyId, BodyState, PlayerState, VoxelWorld, step_player};
use game_voxel::{Aabb, BlockRegistry, SUB_BLOCK_UNITS, SubBlockPos};

use crate::coords::sub_block_to_vec3;
use crate::net::CreaturesTold;
use crate::schedule::ClientSet;
use crate::turns::Turns;

pub(crate) mod looks;

/// The most creatures kept, whatever the server tells: far above what lives in the chunks it tells of.
const MOST_KEPT: usize = 8 * 1024;
/// Past this many creatures to step in a frame, threads share them, so many each.
const SHARE: usize = 64;
/// How fast a correction fades, by second.
const FADES: f32 = 14.0;
/// Past this many blocks a correction is a jump.
const JUMPS: f32 = 4.0;
/// The fastest a creature may be said to go, in units a tick.
const FASTEST: i32 = 8 * SUB_BLOCK_UNITS;

/// How they are drawn: the `creatures` section (INV-22), `Default` being the code default.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct CreatureSettings {
    /// How far from the camera they are drawn, in blocks.
    pub distance: f32,
    /// How many are drawn at once at most, the nearest first.
    pub most: usize,
    /// How fast they turn to where they go (1/s).
    pub turn_rate: f32,
}

impl Default for CreatureSettings {
    fn default() -> Self {
        Self {
            distance: 192.0,
            most: 512,
            turn_rate: 6.0,
        }
    }
}

/// A creature near the player.
#[derive(Clone, Debug)]
pub(crate) struct Creature {
    pub kind: CreatureName,
    body: BodyId,
    pub state: PlayerState,
    pub input: MoveInput,
    /// Where it was a tick ago.
    before: SubBlockPos,
    /// `false`: at rest, nothing is computed for it.
    moves: bool,
    /// What is left of the last correction, in blocks.
    off: Vec3,
}

/// Every creature this client was told of.
#[derive(Resource, Default, Debug)]
pub(crate) struct Creatures {
    all: BTreeMap<CreatureId, Creature>,
    turns: Turns,
}

impl Creatures {
    /// Each creature, and where it is drawn in this frame: the middle of the bottom of its box.
    pub fn drawn(&self) -> impl Iterator<Item = (CreatureId, &Creature, Vec3)> {
        self.all
            .iter()
            .map(|(&id, creature)| (id, creature, creature.drawn(self.turns.part_of(id.0))))
    }

    /// The boxes of their bodies: no block is placed in one.
    pub fn boxes(&self, bodies: &Bodies) -> impl Iterator<Item = Aabb> {
        self.all.values().map(|creature| {
            let body = bodies.of(Some(&creature.held()));
            body.aabb(creature.state.pos)
        })
    }

    /// What the server says happened. A creature it did not tell of, or one it says is where none may be, is
    /// left out.
    fn told(&mut self, event: CreatureEvent) {
        match event {
            CreatureEvent::Here {
                id,
                kind,
                body,
                state,
                input,
            } => {
                let Some(state) = state_of(state) else {
                    return;
                };
                let body = BodyId(body);
                let part = self.turns.part_of(id.0);
                if let Some(known) = self.all.get_mut(&id) {
                    known.kind = kind;
                    known.body = body;
                    known.put(state, input, part);
                    return;
                }
                if self.all.len() >= MOST_KEPT {
                    debug!("more creatures are near than this client keeps");
                    return;
                }
                let creature = Creature {
                    kind,
                    body,
                    state,
                    input,
                    before: state.pos,
                    moves: true,
                    off: Vec3::ZERO,
                };
                self.all.insert(id, creature);
            }
            CreatureEvent::Does { id, state, input } => {
                let part = self.turns.part_of(id.0);
                if let (Some(state), Some(creature)) = (state_of(state), self.all.get_mut(&id)) {
                    creature.put(state, input, part);
                }
            }
            CreatureEvent::Gone { id } => {
                self.all.remove(&id);
            }
        }
    }

    /// `seconds` go by.
    fn advance(&mut self, seconds: f32, land: Land<'_>) {
        let passed = self.turns.pass(seconds);
        let faded = (-FADES * seconds).exp();
        let mut turns = Vec::new();
        for (&id, creature) in &mut self.all {
            creature.off *= faded;
            let ticks = passed.ticks_of(id.0);
            if creature.moves && ticks > 0 {
                turns.push((creature, ticks));
            }
        }
        if turns.len() <= SHARE {
            step(&mut turns, land);
        } else {
            // Each reads the world and writes itself alone; the scope ends before anything else does.
            ComputeTaskPool::get().scope(|scope| {
                for share in turns.chunks_mut(SHARE) {
                    scope.spawn(async move { step(share, land) });
                }
            });
        }
    }
}

/// What bodies move through.
#[derive(Clone, Copy)]
struct Land<'a> {
    world: &'a VoxelWorld,
    blocks: &'a BlockRegistry,
    bodies: &'a Bodies,
}

/// Moves each by its number of ticks.
fn step(turns: &mut [(&mut Creature, u32)], land: Land<'_>) {
    for (creature, ticks) in turns {
        for _ in 0..*ticks {
            if !creature.step(land) {
                break;
            }
        }
    }
}

impl Creature {
    /// Its body, as it holds it.
    pub fn held(&self) -> BodyState {
        BodyState {
            body: self.body,
            posture: self.state.posture,
        }
    }

    /// One tick. `false`: it is at rest.
    fn step(&mut self, land: Land<'_>) -> bool {
        let was = self.state;
        self.before = was.pos;
        let body = land.bodies.motion(Some(&self.held()));
        step_player(&mut self.state, body, self.input, land.world, land.blocks);
        // The same again at every tick, until the server says otherwise.
        self.moves = self.state != was;
        if was.movement.on_ground && self.state.movement.on_ground {
            // A step up or down is taken in one tick: it is drawn going over it.
            let up = self.state.pos.y - was.pos.y;
            self.before.y += up;
            self.off.y -= up as f32 / SUB_BLOCK_UNITS as f32;
        }
        self.moves
    }

    fn drawn(&self, part: f32) -> Vec3 {
        let [from, to] = [self.before, self.state.pos].map(sub_block_to_vec3);
        from.lerp(to, part.clamp(0.0, 1.0)) + self.off
    }

    /// It is in `state` from now on, holding `input`, drawn where it was at first.
    fn put(&mut self, state: PlayerState, input: MoveInput, part: f32) {
        let drawn = self.drawn(part);
        self.state = state;
        self.input = input;
        self.before = state.pos;
        self.moves = true;
        let off = drawn - sub_block_to_vec3(state.pos);
        self.off = if off.length() < JUMPS {
            off
        } else {
            Vec3::ZERO
        };
    }
}

/// `state` as the simulation has it; `None` where no body may be, or at a speed none has.
fn state_of(state: CreatureState) -> Option<PlayerState> {
    let SubBlockPos { x, y, z } = state.vel;
    let slow = [x, y, z]
        .iter()
        .all(|speed| (-FASTEST..=FASTEST).contains(speed));
    (state.pos.block().is_in_world() && slow).then(|| state.into())
}

/// The windowed client's alone.
pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<CreatureSettings>()
        .init_resource::<Creatures>()
        .init_resource::<looks::Looks>()
        .init_resource::<looks::Reading>()
        .add_systems(
            Update,
            (looks::ask_again, looks::take_again)
                .chain()
                .in_set(ClientSet::Controls),
        )
        .add_systems(
            Update,
            follow
                .run_if(resource_exists::<Blocks>)
                .in_set(ClientSet::Scene),
        );
    crate::session::reset_on_leave::<Creatures>(app);
}

/// Takes what the server told, and moves what moves.
pub(crate) fn follow(
    time: Res<'_, Time>,
    (world, blocks, bodies): (Res<'_, VoxelWorld>, Res<'_, Blocks>, Res<'_, Bodies>),
    mut told: ResMut<'_, CreaturesTold>,
    mut creatures: ResMut<'_, Creatures>,
) {
    if told.0.is_empty() && creatures.all.is_empty() {
        return;
    }
    let land = Land {
        world: &world,
        blocks: &blocks,
        bodies: &bodies,
    };
    creatures.advance(time.delta_secs(), land);
    for event in std::mem::take(&mut told.0) {
        creatures.told(event);
    }
}

#[cfg(test)]
mod tests;
