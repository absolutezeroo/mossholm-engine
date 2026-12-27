//! The creatures of the world (ADR 0095): where each is, what it is doing, and how it moves. The server alone
//! has them; clients are told of those near their player ([`tell`]) and work out the way between.
//!
//! Each has a mind ([`mind`]) that writes the input its body is moved by, with the function that moves
//! players (`game_sim::step_player`). It is an entry of [`Creatures`] and no entity: no system written for
//! players meets one by accident.
//!
//! The cost follows the players (INV-30): one farther than `creatures_alive_radius` from all of them neither
//! thinks nor moves, one at rest is not stepped, and a mind is asked only when it said it would think again.
//! What a creature does is worked out from its number and the ticks alone, in the order of the numbers.
//!
//! They are not saved yet: one goes with its chunk.

mod kinds;
mod mind;
mod tell;
mod way;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use bevy::prelude::*;
use game_protocol::{CreatureId, MoveInput};
use game_sim::{
    Blocks, Bodies, PlayerState, SimPos, SimSet, TICK_HZ, VoxelWorld, overlaps_solid, step_player,
};
use game_voxel::{Aabb, BlockPos, BlockRegistry, ChunkPos, SUB_BLOCK_UNITS, SubBlockPos};

use crate::round_robin::round_robin;
use crate::schedule::ServerSet;
use crate::session::SessionPlayer;
use crate::streaming::ChunkStream;
pub(crate) use kinds::{Kind, KindId, Kinds};
use mind::{Mind, Thought};
use way::Around;

/// Default and range of `creatures_most`.
pub(crate) const DEFAULT_CREATURES_MOST: u32 = 2000;
pub(crate) const CREATURES_MOST_RANGE: RangeInclusive<u32> = 0..=20_000;
/// Default and range of `creatures_moved_per_tick`.
pub(crate) const DEFAULT_CREATURES_MOVED_PER_TICK: u32 = 1000;
pub(crate) const CREATURES_MOVED_PER_TICK_RANGE: RangeInclusive<u32> = 16..=16_384;
/// Default and range of `creatures_told_radius`.
pub(crate) const DEFAULT_CREATURES_TOLD_RADIUS: u32 = 4;
pub(crate) const CREATURES_TOLD_RADIUS_RANGE: RangeInclusive<u32> = 1..=16;
/// Default and range of `creatures_alive_radius`.
pub(crate) const DEFAULT_CREATURES_ALIVE_RADIUS: u32 = 5;
pub(crate) const CREATURES_ALIVE_RADIUS_RANGE: RangeInclusive<u32> = 1..=32;

/// Every how many ticks it is worked out which are near a player.
const NEAR_EVERY: u64 = 15;
/// The clients are told again of one that moves, at least this often in ticks: what a client lacks of the
/// world around it makes it go another way there.
const TOLD_AGAIN: u64 = 2 * TICK_HZ as u64;
/// Past this many changed cells in a tick, every creature of their chunks is woken instead of those beside.
const MOST_LOOKED_AROUND: usize = 256;
/// How far from its feet a changed cell may matter to a body, in blocks: sideways, and up and down.
const BESIDE: (i32, i32) = (3, 4);
/// How far from a block being put down a creature may stand and still be in its way, in blocks: more than a
/// large block and a body are wide.
const NEAR_A_BLOCK: i32 = 8;

/// The limits of the creatures (`server.ron`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct CreatureLimits {
    /// How many there are in the world at most.
    pub most: usize,
    /// How many are moved in one tick at most, and how many think: the others wait their turn.
    pub moved_per_tick: usize,
    /// How far from its player a client is told of them, in chunks.
    pub told_radius: i32,
    /// How far from a player one lives, in columns of chunks: past the told radius, whatever is asked, so that
    /// no client sees one stop.
    pub alive_radius: i32,
}

impl Default for CreatureLimits {
    fn default() -> Self {
        Self::of(
            DEFAULT_CREATURES_MOST,
            DEFAULT_CREATURES_MOVED_PER_TICK,
            (
                DEFAULT_CREATURES_TOLD_RADIUS,
                DEFAULT_CREATURES_ALIVE_RADIUS,
            ),
        )
    }
}

impl CreatureLimits {
    pub(crate) fn of(most: u32, moved_per_tick: u32, (told, alive): (u32, u32)) -> Self {
        let chunks = |radius: u32| i32::try_from(radius).unwrap_or(i32::MAX);
        Self {
            most: most as usize,
            moved_per_tick: moved_per_tick as usize,
            told_radius: chunks(told),
            alive_radius: chunks(alive.max(told.saturating_add(1))),
        }
    }
}

/// One creature.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Creature {
    pub kind: KindId,
    /// The chunk its feet are in.
    chunk: ChunkPos,
    pub state: PlayerState,
    /// What its body is moved by, until its mind writes another.
    pub input: MoveInput,
    mind: Mind,
    /// The tick its mind thinks next, as in [`Creatures::thinks`]; `None` far from every player.
    thinks: Option<u64>,
    /// The tick the clients were last to be told of it.
    told: u64,
}

/// Why there is no creature more.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NotMade {
    /// There are as many as there may be.
    TooMany,
    /// Its body is not free there, or the place is not loaded.
    NoRoom,
}

/// Every creature of the world.
#[derive(Resource, Clone, PartialEq, Debug, Default)]
pub struct Creatures {
    all: BTreeMap<CreatureId, Creature>,
    /// Those whose feet are in each chunk that has some.
    chunks: BTreeMap<ChunkPos, BTreeSet<CreatureId>>,
    /// Those whose body is stepped, and whether it moved since it was woken.
    moving: BTreeMap<CreatureId, bool>,
    /// When each that lives thinks next.
    thinks: BTreeSet<(u64, CreatureId)>,
    /// Ticks of this run.
    now: u64,
    /// The number the next one gets.
    next: u32,
    /// The last one stepped: the turn of the others comes after it.
    stepped: Option<CreatureId>,
    /// What the clients are to be told: the state of these, and that those are no more.
    changed: BTreeSet<CreatureId>,
    gone: Vec<CreatureId>,
}

/// What the bodies of creatures are moved in.
#[derive(Clone, Copy)]
pub(crate) struct Land<'a> {
    pub world: &'a VoxelWorld,
    pub blocks: &'a BlockRegistry,
    pub bodies: &'a Bodies,
}

impl Creatures {
    /// How many there are, and how many of them are being moved.
    pub(crate) fn counts(&self) -> (usize, usize) {
        (self.all.len(), self.moving.len())
    }

    pub(crate) fn get(&self, id: CreatureId) -> Option<&Creature> {
        self.all.get(&id)
    }

    /// A creature of `kind` more, standing at `feet`, `most` in all.
    pub(crate) fn make(
        &mut self,
        (id, kind): (KindId, &Kind),
        feet: SubBlockPos,
        land: Land<'_>,
        most: usize,
    ) -> Result<CreatureId, NotMade> {
        if self.all.len() >= most {
            return Err(NotMade::TooMany);
        }
        let state = PlayerState {
            pos: feet,
            ..PlayerState::default()
        };
        let body = land.bodies.of(Some(&kind.body_in(state.posture)));
        if overlaps_solid(land.world, land.blocks, body.aabb(feet)) {
            return Err(NotMade::NoRoom);
        }
        let number = CreatureId(self.next);
        // Once around after 4 billion: never one of the same number as another that is there.
        self.next = self.next.wrapping_add(1);
        if self.all.contains_key(&number) {
            return Err(NotMade::TooMany);
        }
        let chunk = feet.block().chunk();
        let creature = Creature {
            kind: id,
            chunk,
            state,
            input: MoveInput::default(),
            mind: Mind::new(u64::from(number.0)),
            thinks: None,
            told: self.now,
        };
        self.all.insert(number, creature);
        self.chunks.entry(chunk).or_default().insert(number);
        self.changed.insert(number);
        self.lives(number);
        Ok(number)
    }

    /// It lives from the next tick on, if it did not.
    fn lives(&mut self, id: CreatureId) {
        let Some(creature) = self.all.get_mut(&id) else {
            return;
        };
        if creature.thinks.is_none() {
            // Not all at once: those of a place woke together.
            let at = self.now + 1 + u64::from(id.0 % 8);
            creature.thinks = Some(at);
            self.thinks.insert((at, id));
            self.moving.entry(id).or_insert(false);
        }
    }

    /// It is left as it is until a player is near.
    fn sleeps(&mut self, id: CreatureId) {
        if let Some(at) = (self.all.get_mut(&id)).and_then(|creature| creature.thinks.take()) {
            self.thinks.remove(&(at, id));
        }
        self.moving.remove(&id);
    }

    /// `chunk` leaves the memory, and what lives in it with it.
    pub(crate) fn unload(&mut self, chunk: ChunkPos) {
        for id in self.chunks.remove(&chunk).unwrap_or_default() {
            self.sleeps(id);
            self.all.remove(&id);
            self.changed.remove(&id);
            self.gone.push(id);
        }
    }

    /// The box of each in the chunks around `at`, for who puts a block there.
    pub(crate) fn boxes_near<'a>(
        &'a self,
        at: BlockPos,
        kinds: &'a Kinds,
        bodies: &'a Bodies,
    ) -> impl Iterator<Item = Aabb> + 'a {
        let corner = |by: i32| {
            BlockPos::new(
                at.x.saturating_add(by),
                at.y.saturating_add(by),
                at.z.saturating_add(by),
            )
            .chunk()
        };
        self.chunks_from((corner(-NEAR_A_BLOCK), corner(NEAR_A_BLOCK)))
            .flat_map(|(_, ids)| ids)
            .filter_map(move |id| {
                let creature = self.all.get(id)?;
                let state = &creature.state;
                let body = kinds.get(creature.kind)?.body_in(state.posture);
                Some(bodies.of(Some(&body)).aabb(state.pos))
            })
    }

    /// The chunks where some are from the corner `low` to the corner `high`, both included.
    fn chunks_from(
        &self,
        (low, high): (ChunkPos, ChunkPos),
    ) -> impl Iterator<Item = (ChunkPos, &BTreeSet<CreatureId>)> + '_ {
        (low.x..=high.x).flat_map(move |x| {
            (low.y..=high.y).flat_map(move |y| {
                let row = ChunkPos::new(x, y, low.z)..=ChunkPos::new(x, y, high.z);
                self.chunks.range(row).map(|(&chunk, ids)| (chunk, ids))
            })
        })
    }

    /// Those near one of `players` live, the others are left as they are.
    fn look_who_lives(&mut self, players: &[ChunkPos], radius: i32) {
        let reach = i64::from(radius) * i64::from(radius);
        let near = |chunk: ChunkPos| {
            players.iter().any(|at| {
                let (x, z) = (
                    i64::from(at.x) - i64::from(chunk.x),
                    i64::from(at.z) - i64::from(chunk.z),
                );
                x * x + z * z <= reach
            })
        };
        let (mut wake, mut leave) = (Vec::new(), Vec::new());
        for (&chunk, ids) in &self.chunks {
            let these = if near(chunk) { &mut wake } else { &mut leave };
            these.extend(ids.iter().copied());
        }
        for id in wake {
            self.lives(id);
        }
        for id in leave {
            self.sleeps(id);
        }
    }

    /// The bodies beside the cells of `changed` are stepped again: what they stood on may be gone.
    pub(crate) fn wake_around(&mut self, changed: impl IntoIterator<Item = BlockPos>) {
        if self.all.is_empty() {
            return;
        }
        let (aside, above) = BESIDE;
        let (mut looked, mut woken, mut whole) = (0, BTreeSet::new(), BTreeSet::new());
        for cell in changed {
            let corner = |by: i32| {
                BlockPos::new(
                    cell.x.saturating_add(by * aside),
                    cell.y.saturating_add(by * above),
                    cell.z.saturating_add(by * aside),
                )
            };
            let (low, high) = (corner(-1), corner(1));
            for (chunk, ids) in self.chunks_from((low.chunk(), high.chunk())) {
                looked += 1;
                if looked > MOST_LOOKED_AROUND {
                    whole.insert(chunk);
                    continue;
                }
                woken.extend(ids.iter().copied().filter(|id| {
                    self.all.get(id).is_some_and(|creature| {
                        let at = creature.state.pos.block();
                        (low.x..=high.x).contains(&at.x)
                            && (low.y..=high.y).contains(&at.y)
                            && (low.z..=high.z).contains(&at.z)
                    })
                }));
            }
        }
        for chunk in whole {
            woken.extend(self.chunks.get(&chunk).into_iter().flatten().copied());
        }
        for id in woken {
            if self.all.get(&id).is_some_and(|it| it.thinks.is_some()) {
                self.moving.entry(id).or_insert(false);
            }
        }
    }

    /// One tick: the minds whose time has come, the longest waiting first, then the bodies that move, those
    /// after the last one moved first; `most` of each at most.
    fn tick(&mut self, kinds: &Kinds, land: Land<'_>, most: usize) {
        self.now += 1;
        let due: Vec<(u64, CreatureId)> = (self.thinks)
            .range(..=(self.now, CreatureId(u32::MAX)))
            .take(most)
            .copied()
            .collect();
        for (at, id) in due {
            self.thinks.remove(&(at, id));
            self.think(id, kinds, land);
        }
        let turn: Vec<_> = round_robin(&self.moving, self.stepped).take(most).collect();
        self.stepped = turn.last().copied();
        for id in turn {
            self.step(id, kinds, land);
        }
    }

    fn think(&mut self, id: CreatureId, kinds: &Kinds, land: Land<'_>) {
        let moves = self.moving.contains_key(&id);
        let now = self.now;
        let Some(creature) = self.all.get_mut(&id) else {
            return;
        };
        let Some(kind) = kinds.get(creature.kind) else {
            creature.thinks = None;
            return;
        };
        let body = land.bodies.of(Some(&kind.body_in(creature.state.posture)));
        let around = Around {
            world: land.world,
            blocks: land.blocks,
            body: &body,
        };
        let held = (&creature.state, creature.input);
        let Thought { input, next } = creature.mind.think(&kind.does, &around, held, (now, moves));
        creature.thinks = Some(next);
        self.thinks.insert((next, id));
        if input != creature.input {
            creature.input = input;
            creature.told = now;
            self.changed.insert(id);
        }
        // Also one that holds the same: what stopped it may be gone.
        if input.buttons != 0 || !creature.state.movement.on_ground {
            self.moving.entry(id).or_insert(false);
        }
    }

    fn step(&mut self, id: CreatureId, kinds: &Kinds, land: Land<'_>) {
        let now = self.now;
        let Some(creature) = self.all.get_mut(&id) else {
            self.moving.remove(&id);
            return;
        };
        let was = creature.state;
        if let Some(kind) = kinds.get(creature.kind) {
            step_player(
                &mut creature.state,
                land.bodies.motion(Some(&kind.body_in(was.posture))),
                creature.input,
                land.world,
                land.blocks,
            );
        }
        if creature.state == was {
            // The same again at every tick until something changes. Told once where it stopped, if it moved.
            if self.moving.remove(&id) == Some(true) {
                creature.told = now;
                self.changed.insert(id);
            }
            return;
        }
        // One that begins to by itself, its ground gone, is told of at once.
        let begins = self.moving.insert(id, true) == Some(false) && creature.told != now;
        if begins || now.saturating_sub(creature.told) >= TOLD_AGAIN {
            creature.told = now;
            self.changed.insert(id);
        }
        let (from, to) = (creature.chunk, creature.state.pos.block().chunk());
        if from != to {
            creature.chunk = to;
            if let Some(ids) = self.chunks.get_mut(&from) {
                ids.remove(&id);
                if ids.is_empty() {
                    self.chunks.remove(&from);
                }
            }
            self.chunks.entry(to).or_default().insert(id);
        }
    }
}

/// The place for a body near `at`: the middle of a cell with a floor under it, the nearest up or down.
pub(crate) fn floor_near(land: Land<'_>, kind: &Kind, at: BlockPos) -> Option<SubBlockPos> {
    let body = land.bodies.of(Some(&kind.body_in(Default::default())));
    let free = |feet: SubBlockPos| !overlaps_solid(land.world, land.blocks, body.aabb(feet));
    // The cell itself, then one up, one down, two up...
    (0..=2 * FLOOR_WITHIN).find_map(|step| {
        let up = if step % 2 == 0 {
            -step / 2
        } else {
            step / 2 + 1
        };
        let cell = BlockPos::new(at.x, at.y.saturating_add(up), at.z);
        // Past the world, a place in units comes round again.
        if !cell.is_in_world() {
            return None;
        }
        let cell = SubBlockPos::from_block(cell);
        let half = SUB_BLOCK_UNITS / 2;
        let feet = SubBlockPos::new(cell.x + half, cell.y, cell.z + half);
        let under = SubBlockPos::new(feet.x, feet.y - SUB_BLOCK_UNITS / 16, feet.z);
        (free(feet) && !free(under)).then_some(feet)
    })
}

/// How far up and down [`floor_near`] looks, in blocks.
const FLOOR_WITHIN: i32 = 12;

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<CreatureLimits>()
        .init_resource::<Kinds>()
        .init_resource::<Creatures>();
    app.register_required_components::<ChunkStream, tell::KnownCreatures>();
    app.add_systems(
        FixedUpdate,
        // From where the players are once they moved.
        step_creatures
            .after(SimSet::Movement)
            .run_if(resource_exists::<Blocks>)
            .run_if(crate::shutdown::running),
    );
    app.add_systems(
        Update,
        // Before the chunks, one after the other with the senders that write the link's stream.
        tell::tell_creatures
            .in_set(ServerSet::Send)
            .after(crate::lying::tell_lying)
            .before(crate::streaming::stream_chunks)
            .run_if(crate::shutdown::running),
    );
}

fn step_creatures(
    (world, blocks, bodies): (Res<'_, VoxelWorld>, Res<'_, Blocks>, Res<'_, Bodies>),
    (kinds, limits): (Res<'_, Kinds>, Res<'_, CreatureLimits>),
    players: Query<'_, '_, &SimPos, With<SessionPlayer>>,
    mut creatures: ResMut<'_, Creatures>,
) {
    if creatures.all.is_empty() {
        return;
    }
    let creatures = creatures.bypass_change_detection();
    if creatures.now % NEAR_EVERY == 0 {
        let players: Vec<_> = players.iter().map(|at| at.0.block().chunk()).collect();
        creatures.look_who_lives(&players, limits.alive_radius);
    }
    let land = Land {
        world: &world,
        blocks: &blocks,
        bodies: &bodies,
    };
    creatures.tick(&kinds, land, limits.moved_per_tick);
}

#[cfg(test)]
pub(crate) mod tests;
