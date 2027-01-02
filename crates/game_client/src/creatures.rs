//! The creatures near the player, as this client knows them (ADR 0096): what the server told of each
//! ([`CreaturesTold`]), and the way it goes between two of its messages, by the function the server steps it
//! with ([`step_player`]), its input held. Drawn by `character::creatures`, as the packs say ([`looks`]).
//!
//! The server's word is where a creature is and what it does. What parts it from where it was drawn fades in a
//! moment, so that a correction is not seen as a jump; nor is a step it goes up at once.

use std::collections::BTreeMap;

use bevy::prelude::*;
use bevy::tasks::ComputeTaskPool;
use game_protocol::{
    ActName, ContentName, CreatureEvent, CreatureId, CreatureName, CreatureState, Looked, MoveInput,
};
use game_sim::{Blocks, Bodies, BodyId, BodyState, PlayerState, SimPos, VoxelWorld, step_player};
use game_voxel::{Aabb, BlockRegistry, SUB_BLOCK_UNITS, SubBlockPos};

use crate::coords::sub_block_to_vec3;
use crate::net::CreaturesTold;
use crate::schedule::ClientSet;
use crate::turns::Turns;
use crate::units::to_blocks_f32;

pub(crate) mod looks;

/// The most creatures kept, whatever the server tells: far above what lives in the chunks it tells of.
const MOST_KEPT: usize = 8 * 1024;
/// The most calls heard in a frame.
const MOST_CALLS: usize = 256;
/// The most harms seen and heard in a frame.
const MOST_STRUCK: usize = 64;
/// Past this many creatures to step in a frame, threads share them, so many each.
const SHARE: usize = 64;
/// How fast a correction fades, by second.
const FADES: f32 = 14.0;
/// Past this many blocks a correction is a jump.
const JUMPS: f32 = 4.0;
/// The fastest a creature may be said to go, in units a tick.
const FASTEST: i32 = 8 * SUB_BLOCK_UNITS;
/// How far a player a creature looks at may be from where the server says, in units: what a fast one goes
/// while the message is on its way.
const LOOKED_WITHIN: i64 = 12 * SUB_BLOCK_UNITS as i64;

/// How they are drawn: the `creatures` section (INV-22), `Default` being the code default.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct CreatureSettings {
    /// How far from the camera they are drawn, in blocks.
    pub distance: f32,
    /// How many are drawn at once at most, the nearest first.
    pub most: usize,
    /// How fast they turn to where they go (1/s).
    pub turn_rate: f32,
    /// How many critters there are around the player at once at most.
    pub critters: usize,
}

impl Default for CreatureSettings {
    fn default() -> Self {
        Self {
            distance: 192.0,
            most: 512,
            turn_rate: 6.0,
            critters: 64,
        }
    }
}

/// A creature near the player.
#[derive(Clone, Debug)]
pub(crate) struct Creature {
    pub kind: CreatureName,
    /// What tells it from the others of its kind: its coat and its size go by it.
    pub own: u8,
    body: BodyId,
    pub state: PlayerState,
    pub input: MoveInput,
    /// What it does while its body rests: a name of its look's.
    pub act: Option<ActName>,
    pub looks_at: Option<LooksAt>,
    /// What is seen of it besides: a name of its look's.
    pub shows: Option<ActName>,
    /// Where it was a tick ago.
    before: SubBlockPos,
    /// `false`: at rest, nothing is computed for it.
    moves: bool,
    /// What is left of the last correction, in blocks.
    off: Vec3,
    /// The last harm that struck it, and how many seconds ago.
    pub hurt: Option<(ContentName, f32)>,
}

/// Whom a creature looks at.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum LooksAt {
    /// Followed from then on: it was the nearest to where the server said.
    Player(Entity),
    Creature(CreatureId),
}

/// The calls that creatures made since the last frame, by the names of their kinds.
#[derive(Resource, Default, Debug)]
pub(crate) struct Called(pub Vec<(CreatureId, ActName)>);

/// Every creature this client was told of.
#[derive(Resource, Default, Debug)]
pub(crate) struct Creatures {
    all: BTreeMap<CreatureId, Creature>,
    turns: Turns,
    struck: Vec<Hurt>,
}

/// A harm that struck a creature. It may have died of it, and be no more.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Hurt {
    /// The kind of harm, `pack:name`.
    pub by: ContentName,
    /// The middle of its body, where it was drawn.
    pub at: Vec3,
}

impl Creatures {
    /// Each creature, and where it is drawn in this frame: the middle of the bottom of its box.
    pub fn drawn(&self) -> impl Iterator<Item = (CreatureId, &Creature, Vec3)> {
        self.all
            .iter()
            .map(|(&id, creature)| (id, creature, creature.drawn(self.turns.part_of(id.0))))
    }

    pub fn get(&self, id: CreatureId) -> Option<&Creature> {
        self.all.get(&id)
    }

    /// Where the feet of `id` are drawn in this frame.
    pub fn feet(&self, id: CreatureId) -> Option<Vec3> {
        let creature = self.all.get(&id)?;
        Some(creature.drawn(self.turns.part_of(id.0)))
    }

    /// The boxes of their bodies: no block is placed in one.
    pub fn boxes(&self, bodies: &Bodies) -> impl Iterator<Item = Aabb> {
        self.all.values().map(|creature| {
            let body = bodies.of(Some(&creature.held()));
            body.aabb(creature.state.pos)
        })
    }

    /// The boxes of their bodies where they are drawn in this frame, for what the simulation asks of them.
    pub fn boxes_drawn(&self, bodies: &Bodies) -> impl Iterator<Item = (CreatureId, Aabb)> {
        self.all.iter().map(|(&id, creature)| {
            let at = creature.state.pos;
            let off = creature.drawn(self.turns.part_of(id.0)) - sub_block_to_vec3(at);
            // Counted from where it is, which is exact however far that is.
            let [x, y, z] = (off * SUB_BLOCK_UNITS as f32).round().as_ivec3().to_array();
            let feet = SubBlockPos::new(
                at.x.saturating_add(x),
                at.y.saturating_add(y),
                at.z.saturating_add(z),
            );
            (id, bodies.of(Some(&creature.held())).aabb(feet))
        })
    }

    /// The harms that struck creatures since the last frame.
    pub fn struck(&self) -> &[Hurt] {
        &self.struck
    }

    /// The nearest whose body, where it is drawn, the ray from `from` towards `way` meets before `most` blocks, no
    /// farther than `reach` from `eye`.
    pub fn aimed(
        &self,
        (from, way, most): (Vec3, Vec3, f32),
        (eye, reach): (Vec3, f32),
        bodies: &Bodies,
    ) -> Option<CreatureId> {
        let met = self.all.iter().filter_map(|(&id, creature)| {
            let body = bodies.of(Some(&creature.held()));
            let aabb = body.aabb(creature.state.pos);
            let drawn = creature.drawn(self.turns.part_of(id.0));
            let off = drawn - sub_block_to_vec3(creature.state.pos);
            let [min, max] = [aabb.min, aabb.max].map(|corner| sub_block_to_vec3(corner) + off);
            if eye.distance(eye.clamp(min, max)) > reach {
                return None;
            }
            let far = enters((from, way), (min, max))?;
            (far < most).then_some((far, id))
        });
        (met.min_by(|(one, _), (other, _)| one.total_cmp(other))).map(|(_, id)| id)
    }

    /// What the server says happened. A creature it did not tell of, or one it says is where none may be, is
    /// left out. `players`: who is there, and where.
    fn told<P>(&mut self, event: CreatureEvent, bodies: &Bodies, players: impl Fn() -> P)
    where
        P: Iterator<Item = (Entity, SubBlockPos)>,
    {
        match event {
            CreatureEvent::Here {
                id,
                kind,
                body,
                state,
                input,
                own,
            } => {
                let Some(state) = state_of(state) else {
                    return;
                };
                let body = BodyId(body);
                let part = self.turns.part_of(id.0);
                if let Some(known) = self.all.get_mut(&id) {
                    (known.kind, known.own) = (kind, own);
                    known.body = body;
                    known.shows = None;
                    known.put(state, input, part);
                    return;
                }
                if self.all.len() >= MOST_KEPT {
                    debug!("more creatures are near than this client keeps");
                    return;
                }
                let creature = Creature {
                    kind,
                    own,
                    body,
                    state,
                    input,
                    act: None,
                    looks_at: None,
                    shows: None,
                    before: state.pos,
                    moves: true,
                    off: Vec3::ZERO,
                    hurt: None,
                };
                self.all.insert(id, creature);
            }
            CreatureEvent::Does { id, state, input } => {
                let part = self.turns.part_of(id.0);
                if let (Some(state), Some(creature)) = (state_of(state), self.all.get_mut(&id)) {
                    creature.put(state, input, part);
                }
            }
            CreatureEvent::Gone { id } | CreatureEvent::Dies { id } => {
                self.all.remove(&id);
            }
            CreatureEvent::Acts { id, act, looks_at } => {
                if let Some(creature) = self.all.get_mut(&id) {
                    creature.act = act;
                    creature.looks_at = looks_at.and_then(|looked| match looked {
                        Looked::Player(feet) => nearest(players(), feet).map(LooksAt::Player),
                        Looked::Creature(id) => Some(LooksAt::Creature(id)),
                    });
                }
            }
            CreatureEvent::Shows { id, what } => {
                if let Some(creature) = self.all.get_mut(&id) {
                    creature.shows = what;
                }
            }
            // Heard, and nothing else ([`follow`]).
            CreatureEvent::Calls { .. } => {}
            CreatureEvent::Hurt { id, by } => {
                let part = self.turns.part_of(id.0);
                if let Some(creature) = self.all.get_mut(&id) {
                    let up = to_blocks_f32(bodies.of(Some(&creature.held())).height) / 2.0;
                    if self.struck.len() < MOST_STRUCK {
                        let at = creature.drawn(part) + Vec3::Y * up;
                        self.struck.push(Hurt { by: by.clone(), at });
                    }
                    creature.hurt = Some((by, 0.0));
                }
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
            if let Some((_, ago)) = &mut creature.hurt {
                *ago += seconds;
            }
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

/// How far along the ray from `from` towards `way` it enters the box from `min` to `max`, 0 from inside.
fn enters((from, way): (Vec3, Vec3), (min, max): (Vec3, Vec3)) -> Option<f32> {
    // Along an axis it does not go, both are infinite, on the same side of it when it is outside: it enters after it
    // leaves.
    let (one, other) = ((min - from) / way, (max - from) / way);
    let enters = one.min(other).max_element().max(0.0);
    let leaves = one.max(other).min_element();
    (enters <= leaves).then_some(enters)
}

/// The one of `players` nearest to `place`, within [`LOOKED_WITHIN`].
fn nearest(
    players: impl Iterator<Item = (Entity, SubBlockPos)>,
    place: SubBlockPos,
) -> Option<Entity> {
    let axis = |a: i32, b: i32| i64::from(a) - i64::from(b);
    players
        .filter_map(|(player, feet)| {
            let away = [
                axis(feet.x, place.x),
                axis(feet.y, place.y),
                axis(feet.z, place.z),
            ];
            // Each axis first: the squares of what is left are small.
            away.iter()
                .all(|by| by.abs() <= LOOKED_WITHIN)
                .then(|| (away.iter().map(|by| by * by).sum::<i64>(), player))
        })
        .min()
        .map(|(_, player)| player)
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
        .init_resource::<Called>()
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
    crate::session::land::reset_with_land::<Creatures>(app);
    crate::session::land::reset_with_land::<Called>(app);
}

/// Takes what the server told, and moves what moves.
pub(crate) fn follow(
    time: Res<'_, Time>,
    (world, blocks, bodies): (Res<'_, VoxelWorld>, Res<'_, Blocks>, Res<'_, Bodies>),
    mut told: ResMut<'_, CreaturesTold>,
    // Where the server has them: a little ahead of where the others are drawn, which no head shows.
    players: Query<'_, '_, (Entity, &SimPos)>,
    (mut creatures, mut called): (ResMut<'_, Creatures>, ResMut<'_, Called>),
) {
    if !called.0.is_empty() {
        called.0.clear();
    }
    if !creatures.struck.is_empty() {
        creatures.struck.clear();
    }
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
        if let CreatureEvent::Calls { id, call } = event {
            if called.0.len() < MOST_CALLS {
                called.0.push((id, call));
            }
            continue;
        }
        creatures.told(event, &bodies, || {
            players.iter().map(|(player, feet)| (player, feet.0))
        });
    }
}

#[cfg(test)]
mod tests;
