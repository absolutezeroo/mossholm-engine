//! The creatures of the world (ADR 0096): where each is, what it is doing, and how it moves. The server alone
//! has them; clients are told of those near their player ([`tell`]) and work out the way between.
//!
//! Each has a mind ([`mind`]) that writes the input its body is moved by, with the function that moves
//! players (`game_sim::step_player`). It is an entry of [`Creatures`] and no entity: no system written for
//! players meets one by accident.
//!
//! The cost follows the players (INV-30): one farther than `creatures_alive_radius` from all of them neither
//! thinks nor moves, one at rest is not stepped, and a mind is asked only when it said it would think again.
//! What a creature does is worked out from its number, the ticks and what is around it, in the order of the
//! numbers. One that senses others looks for them in the chunks around it, among the kinds its file speaks of
//! alone, and now and then for those of its group ([`herd`]). What one says is heard by those that heed it, at the
//! next tick ([`calls`]). What players use on one is judged by its kind's file ([`touched`]), and mods' scripts read
//! them, act on them and hear of them ([`scripted`]). One that something stops asks for a way round it, which is looked for on
//! other threads ([`ways`]).
//!
//! Two that are ready have young ([`breeds`]), which have of their parents what differs from one to another ([`traits`]).
//! One that is young becomes another kind as its time comes ([`grown`]). What they give, dead or alive, is drawn from the
//! packs' tables ([`yields`]).
//!
//! Some eat what lies on the ground ([`eats`]), and some have others come around them ([`brings`]).
//!
//! What harms one takes from the gauges of its kind, and it dies of it ([`harmed`]): falls, blocks and fluids too ([`suffers`]). They strike one another, and the
//! players ([`blows`]).
//!
//! How many live in each region, and how those that died are made up for, is counted apart ([`stocks`]).
//!
//! They are saved with the world ([`kept`]): each comes back with its chunk. Where they come from in the first
//! place, the packs say ([`spawns`]).

mod blows;
mod breeds;
mod brings;
mod calls;
mod eats;
mod grown;
pub(crate) mod harmed;
mod herd;
mod judged;
mod kept;
mod kinds;
pub(crate) mod lab;
mod light;
mod mind;
mod over;
mod paths;
mod rules;
mod scripted;
mod senses;
mod spawns;
mod statuses;
mod stocks;
mod suffers;
mod tell;
mod touched;
mod traits;
mod way;
mod ways;
mod yields;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use bevy::ecs::query::QueryData;
use bevy::prelude::*;
use game_content::dangers::DangerRules;
use game_persistence::{CreatureWrite, RealmId, StoredTrait};
use game_protocol::{ActName, ContentName, CreatureId, LyingId, MoveInput, PlayerId};
use game_sim::{
    Blocks, Bodies, BodyChange, BodyMotion, BodyState, DAY_HOURS, GaugesHeld, Items, MoveAbilities,
    MoveState, PlayModes, PlayerMode, PlayerState, SimPos, SimSet, SimVel, Sway, TICK_HZ,
    VoxelWorld, overlaps_solid, step_player,
};
use game_voxel::{Aabb, BlockPos, BlockRegistry, ChunkPos, SUB_BLOCK_UNITS, SubBlockPos};

use crate::danger::{WorldDanger, part};
use crate::edit::Work;
use crate::gauges::{BodyRules, Dead, StruckPlayers};
use crate::inventory::StackData;
use crate::inventory::{Inventory, SelectedSlot};
use crate::lying::Lying;
use crate::protected::SafePlaces;
use crate::realm::{InRealm, Numbers, RealmBlocks, Realms, Turns};
use crate::round_robin::round_robin;
use crate::schedule::{ServerSet, Step};
use crate::session::SessionPlayer;
use crate::skies::WorldDay;
use crate::streaming::ChunkStream;
use crate::trail::Trail;
use crate::world::{ChunkSaves, WorldClock};
pub(crate) use blows::Shot;
use blows::{KILL_KNOWN, Lands};
use brings::Brings;
use calls::{Called, Calls, Noise};
pub(crate) use eats::eat_lying;
use harmed::DiesOf;
pub(crate) use judged::{ChangesLeft, CreatureJudge, Leaving, LeftJudge, LetsTouch, Touching};
pub(crate) use kept::StoredIndex;
use kept::{Kept, Row};
pub(crate) use kinds::{Kind, KindId, Kinds, Perils, what_hurts};
pub(crate) use light::WorldDaylight;
use mind::DeedNews;
pub(crate) use mind::Phase;
use mind::{About, Ask, Asked, Mind, Shown, Thought};
use over::Lights;
pub(crate) use over::{Above, Over};
use paths::{Found, search};
pub(crate) use rules::Throws;
use scripted::CreatureNews;
pub(crate) use scripted::{
    Came, CreatureCame, CreatureDeed, CreatureDied, CreatureHarmed, CreatureUsed, DeedAbout,
    Remains, SeenCreature,
};
pub(crate) use senses::HowLoud;
use senses::{Met, Other, apart, keep_nearest};
pub(crate) use spawns::WorldSpawns;
pub(crate) use tell::{KnownCreatures, tell_creatures};
pub(crate) use touched::{TouchesCreature, answer_touches};
use way::{Around, Wet};
pub(crate) use yields::Tool;
pub(crate) use yields::leave_yields;
use yields::{Yield, Yields};

/// Default and range of `creatures_most`.
pub(crate) const DEFAULT_CREATURES_MOST: u32 = 2000;
pub(crate) const CREATURES_MOST_RANGE: RangeInclusive<u32> = 0..=20_000;
/// Default and range of `creature_groups_per_100_pieces`.
pub(crate) const DEFAULT_CREATURE_GROUPS: u32 = 60;
pub(crate) const CREATURE_GROUPS_RANGE: RangeInclusive<u32> = 0..=1000;
/// Default and range of `creatures_moved_per_tick`.
pub(crate) const DEFAULT_CREATURES_MOVED_PER_TICK: u32 = 1000;
pub(crate) const CREATURES_MOVED_PER_TICK_RANGE: RangeInclusive<u32> = 16..=16_384;
/// Default and range of `creatures_told_radius`.
pub(crate) const DEFAULT_CREATURES_TOLD_RADIUS: u32 = 4;
pub(crate) const CREATURES_TOLD_RADIUS_RANGE: RangeInclusive<u32> = 1..=16;
/// Default and range of `creatures_alive_radius`.
pub(crate) const DEFAULT_CREATURES_ALIVE_RADIUS: u32 = 5;
pub(crate) const CREATURES_ALIVE_RADIUS_RANGE: RangeInclusive<u32> = 1..=32;

/// Default and range of `creature_ways_per_tick`.
pub(crate) const DEFAULT_CREATURE_WAYS_PER_TICK: u32 = 16;
pub(crate) const CREATURE_WAYS_PER_TICK_RANGE: RangeInclusive<u32> = 1..=256;
/// Default and range of `creature_way_places`.
pub(crate) const DEFAULT_CREATURE_WAY_PLACES: u32 = 4000;
pub(crate) const CREATURE_WAY_PLACES_RANGE: RangeInclusive<u32> = 100..=20_000;
/// Default and range of `creature_way_threads`.
pub(crate) const DEFAULT_CREATURE_WAY_THREADS: u32 = 1;
pub(crate) const CREATURE_WAY_THREADS_RANGE: RangeInclusive<u32> = 1..=8;

/// Default and range of `creature_save_interval_ticks`.
pub(crate) const DEFAULT_CREATURE_SAVE_INTERVAL: u32 = 5 * 60 * TICK_HZ;
pub(crate) const CREATURE_SAVE_INTERVAL_RANGE: RangeInclusive<u32> = TICK_HZ..=3600 * TICK_HZ;

/// Every how many ticks it is worked out which are near a player.
const NEAR_EVERY: u64 = 15;
/// The clients are told again of one that moves, at least this often in ticks: what a client lacks of the
/// world around it makes it go another way there.
const TOLD_AGAIN: u64 = 2 * TICK_HZ as u64;
/// Past this many changed cells in a tick, every creature of their chunks is woken instead of those beside.
const MOST_LOOKED_AROUND: usize = 256;
/// How far from its feet a changed cell may matter to a body, in blocks: sideways, and up and down.
const BESIDE: (i32, i32) = (3, 4);
/// How often one that senses others looks about it: while a player is within so many blocks, every so many ticks.
const LOOKS: [(f32, u64); 2] = [(24.0, 8), (48.0, 15)];
/// The same with no player so near.
const LOOKS_FAR: u64 = 30;
/// How many others one look meets at most, before the nearest of them are kept: past it, those of the chunks
/// that come later in the order of their places are not met.
const MOST_MET: usize = 256;
/// How far from a block being put down a creature may stand and still be in its way, in blocks: more than a
/// large block and a body are wide.
const NEAR_A_BLOCK: i32 = 8;

/// What a tick may still do for the creatures, all realms together.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct TickShare {
    /// How many think.
    think: usize,
    /// How many are moved.
    step: usize,
    /// How many times the light of a place is worked out.
    look: u8,
}

impl TickShare {
    /// Those of a whole tick, by `creatures_moved_per_tick`.
    fn of(most: usize) -> Self {
        Self {
            think: most,
            step: most,
            look: over::LOOKED_FOR,
        }
    }
}

/// The limits of the creatures (`server.ron`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct CreatureLimits {
    /// How many there are at most, in all the realms.
    pub most: usize,
    /// How many groups come with a hundred pieces of land at most, whatever the files that name its biome ask for.
    pub land_groups: u32,
    /// How many are moved in one tick at most, and how many think: the others wait their turn.
    pub moved_per_tick: usize,
    /// How far from its player a client is told of them, in chunks.
    pub told_radius: i32,
    /// How far from a player one lives, in columns of chunks: past the told radius, whatever is asked, so that
    /// no client sees one stop.
    pub alive_radius: i32,
    /// How many searches of a way begin in one tick at most: the others wait.
    pub ways_per_tick: usize,
    /// How many places a search looks at, at most.
    pub way_places: usize,
    /// The threads that search.
    pub way_threads: usize,
    /// Whether their blows strike players.
    pub strike_players: bool,
    /// Whether they break and open blocks.
    pub change_blocks: bool,
    /// How often one that lives is saved, in ticks, besides when it goes somewhere else.
    pub save_interval: u64,
}

impl Default for CreatureLimits {
    fn default() -> Self {
        Self::of(
            (DEFAULT_CREATURES_MOST, DEFAULT_CREATURE_GROUPS),
            DEFAULT_CREATURES_MOVED_PER_TICK,
            (
                DEFAULT_CREATURES_TOLD_RADIUS,
                DEFAULT_CREATURES_ALIVE_RADIUS,
            ),
            (
                DEFAULT_CREATURE_WAYS_PER_TICK,
                DEFAULT_CREATURE_WAY_PLACES,
                DEFAULT_CREATURE_WAY_THREADS,
            ),
            DEFAULT_CREATURE_SAVE_INTERVAL,
            (true, true),
        )
    }
}

impl CreatureLimits {
    pub(crate) fn of(
        (most, land_groups): (u32, u32),
        moved_per_tick: u32,
        (told, alive): (u32, u32),
        (ways, places, threads): (u32, u32, u32),
        save_interval: u32,
        (strike_players, change_blocks): (bool, bool),
    ) -> Self {
        let chunks = |radius: u32| i32::try_from(radius).unwrap_or(i32::MAX);
        Self {
            most: most as usize,
            land_groups,
            moved_per_tick: moved_per_tick as usize,
            told_radius: chunks(told),
            alive_radius: chunks(alive.max(told.saturating_add(1))),
            ways_per_tick: ways as usize,
            way_places: places as usize,
            way_threads: threads as usize,
            strike_players,
            change_blocks,
            save_interval: save_interval.into(),
        }
    }

    /// What creatures' blows take from players, in percent of what their files say: nothing where the server spares them, whatever
    /// the danger of the world.
    fn strikes(&self, danger: DangerRules) -> u16 {
        if self.strike_players {
            danger.strikes
        } else {
            0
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
    /// What is seen of what it does, besides how it moves.
    shown: Shown,
    /// Which of what its kind may show is seen of it.
    mark: Mark,
    called: Called,
    /// The tick it last heard a call that it heeds.
    heard: Option<u64>,
    /// Where it was in the last ticks, for who strikes it.
    trail: Trail,
    /// What the database has of it; `None` for one that only passes.
    row: Option<Row>,
    /// What mods keep on it: saved with its row.
    data: Option<StackData>,
    /// The statuses it has: saved with its row.
    lasts: statuses::Lasts,
    /// The traits it was born with, by their names: none for one that came otherwise, whose traits its number draws. Of
    /// those its kind has no more, what it grows into may.
    born: Vec<StoredTrait>,
    /// Whether it may have young, as it last thought.
    ready: bool,
    suffers: suffers::Suffers,
}

/// Which of what its kind may show is seen of a creature, by its number there.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Mark {
    /// Not known before its first thought: no client is told of one whose kind shows something until then.
    #[default]
    NotYet,
    Is(Option<usize>),
}

/// How one comes into the world.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Comes {
    pub feet: SubBlockPos,
    pub yaw: u16,
    /// It is not kept, and goes when no player is near.
    pub passing: Option<Passing>,
}

/// When one that only passes goes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Passing {
    /// Farther than this from every player, in blocks...
    pub beyond: f32,
    /// ...for so many ticks.
    pub after: u64,
    /// It is there to harm players: it goes at once from a calm world.
    pub dangerous: bool,
    /// Since when it is, if it is.
    since: Option<u64>,
}

impl Passing {
    pub(crate) const fn new(beyond: f32, after: u64) -> Self {
        Self {
            beyond,
            after,
            dangerous: false,
            since: None,
        }
    }
}

/// Those whose feet are in one chunk, by their kind: who looks for a kind meets no other.
type InChunk = BTreeMap<KindId, BTreeSet<CreatureId>>;

/// Why there is no creature more.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NotMade {
    /// There are as many as there may be.
    TooMany,
    /// Its body is not free there, or the place is not loaded.
    NoRoom,
}

/// What of a thought goes to others.
struct Made {
    /// Among the calls of its kind, and who it is about.
    call: Option<(usize, Option<Met>)>,
    /// Among the strikes of its kind, and whom it is for.
    blow: Option<(usize, Other)>,
    /// The one it is to have young with.
    breeds: Option<CreatureId>,
    /// Those that are to come around it.
    brings: Vec<Brings>,
}

/// Every creature of the world.
#[derive(Component, Clone, PartialEq, Debug, Default)]
pub struct Creatures {
    all: BTreeMap<CreatureId, Creature>,
    /// Those whose feet are in each chunk that has some.
    chunks: BTreeMap<ChunkPos, InChunk>,
    /// The players they may sense, as the last tick left them.
    players: Vec<Met>,
    /// Those that broke or placed blocks lately.
    noisy: BTreeMap<PlayerId, Noise>,
    /// How much light there is where it was asked for.
    lights: Lights,
    /// Those whose body is stepped, and whether it moved since it was woken.
    moving: BTreeMap<CreatureId, bool>,
    /// When each that lives thinks next.
    thinks: BTreeSet<(u64, CreatureId)>,
    /// The ways they ask for, not looked for yet, by the tick they were asked at.
    asks: BTreeMap<(u64, CreatureId), Asked>,
    /// Ticks, from the world's clock at its opening on: they go on when it stands still.
    now: u64,
    /// The world's clock at the last of them.
    clock: u64,
    /// The number the next one gets is counted with those of the other realms.
    numbers: Numbers,
    /// The last one stepped: the turn of the others comes after it.
    stepped: Option<CreatureId>,
    /// What the clients are to be told: the state of these, and that those are no more.
    changed: BTreeSet<CreatureId>,
    /// Those whose [`Shown`] is another.
    acted: BTreeSet<CreatureId>,
    /// Those whose [`Mark`] is another.
    marked: BTreeSet<CreatureId>,
    /// The calls made.
    called: Vec<(CreatureId, ActName)>,
    /// The harms that took something, each by its kind.
    hurt: Vec<(CreatureId, ContentName)>,
    /// What scripts have yet to hear, in the order it happened: what became of the told deeds, and who was
    /// harmed and lived.
    news: Vec<CreatureNews>,
    /// When the first of the statuses of each that has one that ends does.
    ends: BTreeSet<(u64, CreatureId)>,
    gone: Vec<CreatureId>,
    /// Those of them that died.
    died: BTreeSet<CreatureId>,
    /// Those that leave at the end of the tick, dead.
    dying: BTreeMap<CreatureId, DiesOf>,
    /// The blows that land in the tick.
    blows: Vec<Lands>,
    /// What they threw in it, until it flies.
    pub(crate) shots: Vec<Shot>,
    /// What they take from players, in percent of what their files say, by the danger of the world and the settings of the server:
    /// of a blow as it lands, and of what they threw as it strikes.
    pub(crate) strikes_players: u16,
    /// Those that others killed lately, and when: who was after one knows that it has it.
    killed: BTreeMap<CreatureId, u64>,
    /// What the database has of them, and is to have.
    kept: Kept,
    /// Those that only pass.
    passing: BTreeMap<CreatureId, Passing>,
    /// The columns of chunks that came since their land was last looked at.
    land_came: BTreeSet<(i32, i32)>,
    /// What those that live left, in the order they did.
    yields: Vec<Yield>,
    /// Those that ask for one of a stack that lies beside them.
    eats: Vec<(CreatureId, LyingId)>,
    /// Those that have others come, until their turn.
    brings: Vec<(CreatureId, Brings)>,
    /// What they ask of the blocks, until the edits take it.
    works: Vec<Work>,
    /// Those whose body was stepped in the tick: where each was before, or that it came to rest.
    went: Vec<(CreatureId, Option<SubBlockPos>)>,
    /// When each of those that something there harms is looked at again.
    burns: BTreeSet<(u64, CreatureId)>,
    /// The statuses that the harms and the fluids of the tick give.
    harm_gives: Vec<(CreatureId, Box<str>)>,
    /// The statuses that those which thought in the tick have by themselves.
    renews: Vec<(CreatureId, Box<str>)>,
    /// Who struck one that does something back, until the next blows land.
    struck_by: Vec<(CreatureId, Other)>,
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

    /// How many there may be here, when there are so many in `all` the realms and `most` at most: what the others leave.
    pub(crate) fn most_here(&self, all: usize, most: usize) -> usize {
        most.saturating_sub(all.saturating_sub(self.all.len()))
    }

    /// Forgets what the tick has to tell, where there is neither a player, a script nor a world to hear it: what nobody takes
    /// grows without end. The calls made are apart (`called`), for who counts them.
    fn nobody_hears(&mut self) {
        self.news.clear();
        self.renews.clear();
        self.hurt.clear();
        self.gone.clear();
        self.died.clear();
        self.changed.clear();
        self.acted.clear();
    }

    pub(crate) fn get(&self, id: CreatureId) -> Option<&Creature> {
        self.all.get(&id)
    }

    /// A creature of `kind` more, standing at `feet`, `most` here in all.
    pub(crate) fn make(
        &mut self,
        (id, kind): (KindId, &Kind),
        feet: SubBlockPos,
        land: Land<'_>,
        most: usize,
    ) -> Result<CreatureId, NotMade> {
        let comes = Comes {
            feet,
            yaw: 0,
            passing: None,
        };
        let number = self.make_as((id, kind), comes, land, most)?;
        self.came(number, kind, Came::Spawned);
        Ok(number)
    }

    /// The same, as `comes` says, told to nobody.
    pub(crate) fn make_as(
        &mut self,
        (id, kind): (KindId, &Kind),
        comes: Comes,
        land: Land<'_>,
        most: usize,
    ) -> Result<CreatureId, NotMade> {
        if self.all.len() >= most {
            return Err(NotMade::TooMany);
        }
        let body = land.bodies.of(Some(&kind.body_in(Default::default())));
        if overlaps_solid(land.world, land.blocks, body.aabb(comes.feet)) {
            return Err(NotMade::NoRoom);
        }
        let needs = kind.rules.gauges.held(self.now, |_| None);
        let number = self.put((id, needs), comes).ok_or(NotMade::TooMany)?;
        self.lives(number);
        if comes.passing.is_none() {
            let row = self.new_row(number);
            if let Some(creature) = self.all.get_mut(&number) {
                creature.row = row;
            }
            self.write_by(number, self.now);
        }
        if let Some(creature) = self.all.get_mut(&number) {
            creature.born_with(kind, Vec::new(), (number, self.now));
        }
        Ok(number)
    }

    /// One more, as `comes` says, that has `needs` and waits for a player. `None`: no number is left for it.
    fn put(&mut self, (kind, needs): (KindId, GaugesHeld), comes: Comes) -> Option<CreatureId> {
        // Once around after 4 billion: never one of the same number as another that is there.
        let number = CreatureId(self.numbers.give_around());
        if self.all.contains_key(&number) {
            return None;
        }
        let chunk = comes.feet.block().chunk();
        let creature = Creature {
            kind,
            chunk,
            state: PlayerState {
                pos: comes.feet,
                abilities: MoveAbilities::OF_CREATURES,
                ..PlayerState::default()
            },
            input: MoveInput {
                yaw: comes.yaw,
                ..MoveInput::default()
            },
            mind: Mind::new(u64::from(number.0), needs),
            thinks: None,
            told: self.now,
            shown: Shown::default(),
            mark: Mark::default(),
            called: Called::default(),
            heard: None,
            trail: Trail::default(),
            row: None,
            data: None,
            lasts: statuses::Lasts::default(),
            born: Vec::new(),
            ready: false,
            suffers: suffers::Suffers::default(),
        };
        self.all.insert(number, creature);
        self.put_in(chunk, kind, number);
        self.passing
            .extend(comes.passing.map(|passing| (number, passing)));
        self.changed.insert(number);
        Some(number)
    }

    /// The feet of `id` are in `chunk`.
    fn put_in(&mut self, chunk: ChunkPos, kind: KindId, id: CreatureId) {
        let kinds = self.chunks.entry(chunk).or_default();
        kinds.entry(kind).or_default().insert(id);
    }

    /// They are there no more.
    fn take_out(&mut self, chunk: ChunkPos, kind: KindId, id: CreatureId) {
        let Some(kinds) = self.chunks.get_mut(&chunk) else {
            return;
        };
        if let Some(ids) = kinds.get_mut(&kind) {
            ids.remove(&id);
            if ids.is_empty() {
                kinds.remove(&kind);
            }
        }
        if kinds.is_empty() {
            self.chunks.remove(&chunk);
        }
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
            self.writes_as_it_lives(id);
        }
    }

    /// It is left as it is until a player is near.
    fn sleeps(&mut self, id: CreatureId) {
        if let Some(at) = (self.all.get_mut(&id)).and_then(|creature| creature.thinks.take()) {
            self.thinks.remove(&(at, id));
            self.write_by(id, self.now);
        }
        self.moving.remove(&id);
    }

    /// `chunk` leaves the memory, and what lives in it with it: what is to be written of them.
    pub(crate) fn unload(&mut self, chunk: ChunkPos, kinds: &Kinds) -> Vec<CreatureWrite> {
        self.row_unwanted(chunk);
        let there = self.chunks.remove(&chunk).unwrap_or_default();
        let mut writes = Vec::new();
        for id in there.into_values().flatten() {
            self.sleeps(id);
            writes.extend(self.leaves(id, chunk, kinds));
            self.forget(id);
        }
        writes
    }

    /// Those of `only`, or of any kind, within `far` blocks of `at` are no more: how many.
    pub(crate) fn remove_around(&mut self, at: BlockPos, far: i32, only: Option<KindId>) -> usize {
        let from = SubBlockPos::from_block(at);
        let near: Vec<CreatureId> = (self.chunks_from(corners(at, far)))
            .flat_map(|(_, there)| there.iter())
            .filter(|(kind, _)| only.is_none_or(|only| only == **kind))
            .flat_map(|(_, ids)| ids.iter().copied())
            .filter(|id| {
                (self.all.get(id)).is_some_and(|it| apart(it.state.pos, from) <= far as f32)
            })
            .collect();
        for &id in &near {
            self.remove(id);
        }
        near.len()
    }

    /// `id` is no more, in the world's database too.
    fn remove(&mut self, id: CreatureId) {
        self.sleeps(id);
        if let Some(creature) = self.all.get(&id) {
            let (chunk, kind, row) = (creature.chunk, creature.kind, creature.row);
            self.take_out(chunk, kind, id);
            self.drop_row(id, row);
        }
        self.forget(id);
    }

    /// `id` is no more, for the clients too.
    fn forget(&mut self, id: CreatureId) {
        if let Some(creature) = self.all.remove(&id)
            && let Some(end) = creature.lasts.next_end
        {
            self.ends.remove(&(end, id));
        }
        self.changed.remove(&id);
        self.acted.remove(&id);
        self.marked.remove(&id);
        self.passing.remove(&id);
        self.dying.remove(&id);
        self.gone.push(id);
    }

    /// Those that only pass go once they are far from every one of `players` for long enough, and the dangerous ones at once if
    /// the world is `calm`.
    fn let_go(&mut self, players: &[SubBlockPos], calm: bool) {
        let now = self.now;
        let mut gone = Vec::new();
        for (&id, passing) in &mut self.passing {
            let Some(creature) = self.all.get(&id) else {
                continue;
            };
            let at = creature.state.pos;
            let near = (players.iter()).any(|player| apart(*player, at) <= passing.beyond);
            // One that waits far from all would wait for ever.
            if creature.thinks.is_none() || calm && passing.dangerous {
                gone.push((id, creature.chunk, creature.kind));
            } else if near {
                passing.since = None;
            } else if now.saturating_sub(*passing.since.get_or_insert(now)) >= passing.after {
                gone.push((id, creature.chunk, creature.kind));
            }
        }
        for (id, chunk, kind) in gone {
            self.sleeps(id);
            self.take_out(chunk, kind, id);
            self.forget(id);
        }
    }

    /// The box of each in the chunks around `at`, for who puts a block there.
    pub(crate) fn boxes_near<'a>(
        &'a self,
        at: BlockPos,
        kinds: &'a Kinds,
        bodies: &'a Bodies,
    ) -> impl Iterator<Item = Aabb> + 'a {
        self.chunks_from(corners(at, NEAR_A_BLOCK))
            .flat_map(|(_, kinds)| kinds.values().flatten())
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
    ) -> impl Iterator<Item = (ChunkPos, &InChunk)> + '_ {
        (low.x..=high.x).flat_map(move |x| {
            (low.y..=high.y).flat_map(move |y| {
                let row = ChunkPos::new(x, y, low.z)..=ChunkPos::new(x, y, high.z);
                self.chunks.range(row).map(|(&chunk, kinds)| (chunk, kinds))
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
        for (&chunk, kinds) in &self.chunks {
            let these = if near(chunk) { &mut wake } else { &mut leave };
            these.extend(kinds.values().flatten().copied());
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
            for (chunk, kinds) in self.chunks_from((low.chunk(), high.chunk())) {
                looked += 1;
                if looked > MOST_LOOKED_AROUND {
                    whole.insert(chunk);
                    continue;
                }
                woken.extend(kinds.values().flatten().copied().filter(|id| {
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
            let kinds = self.chunks.get(&chunk).into_iter();
            woken.extend(kinds.flat_map(BTreeMap::values).flatten().copied());
        }
        for id in woken {
            if self.all.get(&id).is_some_and(|it| it.thinks.is_some()) {
                self.moving.entry(id).or_insert(false);
            }
        }
    }

    /// `id` thinks at the next tick, if it lives.
    fn thinks_soon(&mut self, id: CreatureId) {
        let at = self.now + 1;
        if let Some(creature) = self.all.get_mut(&id)
            && let Some(thinks) = creature.thinks
            && thinks > at
        {
            self.thinks.remove(&(thinks, id));
            self.thinks.insert((at, id));
            creature.thinks = Some(at);
        }
    }

    /// The way asked for the longest ago that is still waited for, with the body that asks it.
    fn next_asked<'a>(
        &mut self,
        kinds: &'a Kinds,
        bodies: &Bodies,
    ) -> Option<(CreatureId, BodyMotion, &'a Kind, Asked)> {
        while let Some(((_, id), asked)) = self.asks.pop_first() {
            if let Some(creature) = self.all.get(&id)
                && creature.mind.waits_for(asked.number)
                && let Some(kind) = kinds.get(creature.kind)
            {
                let body = kind.body_in(creature.state.posture);
                return Some((id, bodies.of(Some(&body)), kind, asked));
            }
        }
        None
    }

    /// What became of the way that `id` asked for by `number`.
    fn found(&mut self, id: CreatureId, number: u32, found: Found) {
        if let Some(creature) = self.all.get_mut(&id) {
            creature.mind.found(number, found);
            self.thinks_soon(id);
        }
    }

    /// Looks for every way asked for, here and now, `most` places each: without a server, there is no tick to
    /// be late.
    fn look_now(&mut self, kinds: &Kinds, land: Land<'_>, most: usize) {
        while let Some((id, body, kind, asked)) = self.next_asked(kinds, land.bodies) {
            let around = Around {
                world: land.world,
                blocks: land.blocks,
                body: &body,
                ground: &kind.rules.ground,
            };
            let found = search(&around, asked.from, asked.goal, most);
            self.found(id, asked.number, found);
        }
    }

    /// Who is near `creature` of `kind`: those that matter to it as far as it may sense, and those of its group.
    fn about(
        &self,
        (id, creature): (CreatureId, &Creature),
        kind: &Kind,
        (kinds, bodies): (&Kinds, &Bodies),
    ) -> About {
        let feet = creature.state.pos;
        let rules = &kind.rules;
        let far = rules.reach;
        let mut near = Vec::new();
        let mut nearest = f32::INFINITY;
        for met in &self.players {
            let away = apart(met.feet, feet);
            nearest = nearest.min(away);
            if rules.matters.players && away <= far {
                near.push((away, *met));
            }
        }
        let again = (LOOKS.iter())
            .find(|(within, _)| nearest <= *within)
            .map_or(LOOKS_FAR, |(_, every)| *every);
        if !rules.matters.kinds.is_empty() {
            let there = self.chunks_from(corners(feet.block(), far.ceil() as i32));
            let others = there
                .flat_map(|(_, there)| {
                    let matter = rules.matters.kinds.iter();
                    matter.filter_map(move |kind| there.get(kind))
                })
                .flatten()
                .filter(|other| **other != id)
                .take(MOST_MET);
            near.extend(others.filter_map(|other| {
                let there = self.all.get(other)?;
                let away = apart(there.state.pos, feet);
                (away <= far).then_some(())?;
                let kind = kinds.get(there.kind)?;
                (!there.mind.is_hidden(&kind.rules)).then_some(())?;
                Some((away, there.met((*other, self.now), kind, bodies)))
            }));
        }
        // Whoever struck it or its young matters, whatever its file says of that one's kind.
        for blamed in creature.mind.blamed(rules.blames, self.now) {
            if let Other::Creature(other) = blamed
                && let Some(there) = self.all.get(&other)
                && let Some(kind) = kinds.get(there.kind)
                && !rules.matters.kinds.contains(&there.kind)
            {
                let away = apart(there.state.pos, feet);
                if away <= far && !there.mind.is_hidden(&kind.rules) {
                    near.push((away, there.met((other, self.now), kind, bodies)));
                }
            }
        }
        keep_nearest(&mut near);
        let group = rules.group.as_ref();
        let herd = group.map(|group| self.herd_of((id, creature), group, (kinds, bodies)));
        let mut herd = herd.unwrap_or_default();
        herd.parent = self.parent_of(creature, (kinds, bodies));
        if rules.matters.young {
            herd.young = self.young_of(creature, (kinds, bodies));
        }
        if rules.matters.mate {
            herd.partner = self.partner_of((id, creature), kind, (kinds, bodies));
        }
        if rules.matters.young || rules.matters.mate {
            // One that keeps to nobody looks for them as often as another does for its group.
            herd.is_new |= group.is_none() && creature.mind.gathers(self.now);
        }
        About {
            near,
            again,
            herd,
            over: self.stands_in((id, creature), kind, (kinds, bodies)),
        }
    }

    /// What `id` is to know before it thinks: who is near, when it is to look about it, and the light where it is,
    /// for a kind that asks.
    fn looks_about(
        &mut self,
        id: CreatureId,
        kinds: &Kinds,
        land: Land<'_>,
        over: Over<'_>,
    ) -> (Option<About>, Option<u8>) {
        let now = self.now;
        let found = (self.all.get(&id)).and_then(|it| Some((it, kinds.get(it.kind)?)));
        let Some((creature, kind)) = found else {
            return (None, None);
        };
        let rules = &kind.rules;
        let looks = creature.mind.looks(rules, now);
        let mut about = looks.then(|| self.about((id, creature), kind, (kinds, land.bodies)));
        let feet = creature.state.pos;
        let body = land.bodies.of(Some(&kind.body_in(creature.state.posture)));
        let mut light = |feet: SubBlockPos, eyes: i32| {
            let y = feet.y.saturating_add(eyes);
            self.lights
                .at(land, over, SubBlockPos { y, ..feet }.block(), now)
        };
        // Nearer than the dark leaves of its sight, one is seen in any light, and past the whole of it in none.
        let sight = rules.senses.and_then(|by| by.sees);
        let in_doubt = |far: f32| {
            sight.is_some_and(|sight| (sight.range * sight.dark..=sight.range).contains(&far))
        };
        for (far, met) in about.iter_mut().flat_map(|about| &mut about.near) {
            if rules.lit_others || in_doubt(*far) {
                met.lit = Some(light(met.feet, met.eyes));
            }
        }
        (about, rules.lit.then(|| light(feet, body.eyes)))
    }

    /// Why the creature `id` does what it does, in lines ([`Mind::why`]).
    pub(crate) fn why(
        &self,
        id: CreatureId,
        kinds: &Kinds,
        land: Land<'_>,
        over: Over<'_>,
    ) -> Option<Vec<String>> {
        let name = |other: Other| match other {
            Other::Player(_) => "a player".to_owned(),
            Other::Creature(id) => (self.all.get(&id))
                .and_then(|other| kinds.get(other.kind))
                .map_or_else(
                    || "one that is gone".to_owned(),
                    |kind| kind.name.as_str().to_owned(),
                ),
        };
        self.asked(id, kinds, (land, over), |creature, ask| {
            let mut lines = creature.mind.why(ask, name);
            if creature.thinks.is_none() {
                lines.insert(0, "far from every player: it waits".to_owned());
            }
            lines
        })
    }

    /// What `then` says of the creature `id`, given what its mind is asked with now.
    fn asked<T>(
        &self,
        id: CreatureId,
        kinds: &Kinds,
        (land, over): (Land<'_>, Over<'_>),
        then: impl FnOnce(&Creature, &Ask<'_>) -> T,
    ) -> Option<T> {
        let creature = self.all.get(&id)?;
        let kind = kinds.get(creature.kind)?;
        let body = land.bodies.of(Some(&kind.body_in(creature.state.posture)));
        let around = Around {
            world: land.world,
            blocks: land.blocks,
            body: &body,
            ground: &kind.rules.ground,
        };
        let ask = Ask {
            rules: &kind.rules,
            around,
            state: &creature.state,
            now: self.now,
            over,
            wet: around.wet(creature.state.pos).unwrap_or(Wet::Dry),
            lit: (kind.rules.lit).then(|| {
                let feet = creature.state.pos;
                let y = feet.y.saturating_add(body.eyes);
                over.light(land, SubBlockPos { y, ..feet }.block())
            }),
        };
        Some(then(creature, &ask))
    }

    /// The nearest whose box the ray from `eyes` towards `way` meets within `reach`, both in blocks: which, and
    /// how far.
    pub(crate) fn aimed_at(
        &self,
        (eyes, way): ([f32; 3], [f32; 3]),
        reach: f32,
        (kinds, bodies): (&Kinds, &Bodies),
    ) -> Option<(CreatureId, f32)> {
        let [x, y, z] = eyes.map(|axis| axis.floor() as i32);
        // A body may be wide: past the reach by as much as one is.
        let blocks = reach.ceil() as i32 + NEAR_A_BLOCK;
        self.chunks_from(corners(BlockPos::new(x, y, z), blocks))
            .flat_map(|(_, there)| there.values().flatten())
            .filter_map(|&id| {
                let creature = self.all.get(&id)?;
                let state = &creature.state;
                let body = kinds.get(creature.kind)?.body_in(state.posture);
                let far = met_by((eyes, way), bodies.of(Some(&body)).aabb(state.pos))?;
                (far <= reach).then_some((id, far))
            })
            .min_by(|(_, one), (_, other)| one.total_cmp(other))
    }

    /// One tick: the minds whose time has come, the longest waiting first, then the bodies that move, those
    /// after the last one moved first; `most` of each at most.
    fn tick(&mut self, kinds: &Kinds, land: Land<'_>, over: Over<'_>, left: &mut TickShare) {
        self.now += 1;
        self.lights.left = left.look;
        let now = self.now;
        self.blows.clear();
        self.went.clear();
        self.killed.retain(|_, at| *at + KILL_KNOWN > now);
        let due: Vec<(u64, CreatureId)> = (self.thinks)
            .range(..=(self.now, CreatureId(u32::MAX)))
            .take(left.think)
            .copied()
            .collect();
        left.think = left.think.saturating_sub(due.len());
        let (mut calls, mut births, mut brought) = (Vec::new(), Vec::new(), Vec::new());
        for &(at, id) in &due {
            self.thinks.remove(&(at, id));
            let Some(made) = self.think(id, kinds, land, over) else {
                continue;
            };
            let Made {
                call,
                blow,
                breeds,
                brings,
            } = made;
            calls.extend(call.map(|(call, about)| Calls { id, call, about }));
            (self.blows).extend(blow.map(|(by, who)| Lands { id, by, who }));
            births.extend(breeds.map(|with| (id, with)));
            brought.extend(brings.into_iter().map(|brings| (id, brings)));
        }
        self.make_calls(calls, kinds);
        self.births(births, kinds, (land, over));
        self.others_come(brought, kinds, land);
        for (_, id) in due {
            self.grows(id, kinds, (land, over));
        }
        left.look = self.lights.left;
        let turn: Vec<_> = (round_robin(&self.moving, self.stepped).take(left.step)).collect();
        left.step = left.step.saturating_sub(turn.len());
        // None had its turn where nothing was left.
        self.stepped = turn.last().copied().or(self.stepped);
        for id in turn {
            self.step(id, kinds, land);
        }
    }

    /// What `id` does from now on, and what of it goes to others.
    fn think(
        &mut self,
        id: CreatureId,
        kinds: &Kinds,
        land: Land<'_>,
        over: Over<'_>,
    ) -> Option<Made> {
        let moves = self.moving.contains_key(&id);
        let now = self.now;
        // Before it is taken to be changed: it looks at the others.
        let (about, lit) = self.looks_about(id, kinds, land, over);
        let quarry = (self.all.get(&id)).and_then(|creature| creature.mind.quarry());
        let quarry = quarry.map(|who| self.quarry(who, kinds, land));
        let clear = quarry.is_some_and(|quarry| self.is_clear(id, quarry, kinds, land));
        let creature = self.all.get_mut(&id)?;
        if let Some(quarry) = quarry {
            creature.mind.follows(quarry, clear);
        }
        let Some(kind) = kinds.get(creature.kind) else {
            creature.thinks = None;
            return None;
        };
        let body = land.bodies.of(Some(&kind.body_in(creature.state.posture)));
        let around = Around {
            world: land.world,
            blocks: land.blocks,
            body: &body,
            ground: &kind.rules.ground,
        };
        let Some(wet) = around.wet(creature.state.pos) else {
            // Beside what is not loaded: it is stopped there too. It is seen, if as nothing yet.
            if creature.mark == Mark::NotYet {
                creature.mark = Mark::Is(None);
            }
            let next = now + NEAR_EVERY;
            creature.thinks = Some(next);
            self.thinks.insert((next, id));
            return None;
        };
        let ask = Ask {
            rules: &kind.rules,
            around,
            state: &creature.state,
            now,
            over,
            wet,
            lit,
        };
        let Thought {
            input,
            shown,
            asks,
            calls: call,
            deals: blow,
            next,
            told,
            gives,
            breeds,
            eats,
            brings,
            works,
        } = creature.mind.think(&ask, creature.input, moves, about);
        let from = creature.state.pos;
        let mark = Mark::Is(creature.mind.mark(&ask));
        if mark != creature.mark {
            creature.mark = mark;
            self.marked.insert(id);
        }
        creature.ready = creature.is_ready(&ask);
        let has = creature.mind.has(&ask).map(|status| (id, status.into()));
        self.renews.extend(has);
        for news in told {
            let cell = creature.state.pos.block();
            let deed = CreatureDeed::of(news, (self.kept.realm, id, cell), kind);
            self.news.extend(deed.map(CreatureNews::Deed));
        }
        if let Some(asked) = asks {
            self.asks.insert((now, id), asked);
        }
        // Of what its own gauges do as time passes.
        if creature.mind.is_dead(&kind.rules, now) {
            self.dying.entry(id).or_insert(DiesOf::Itself);
        }
        creature.thinks = Some(next);
        self.thinks.insert((next, id));
        if shown != creature.shown {
            creature.shown = shown;
            self.acted.insert(id);
        }
        if input != creature.input {
            creature.input = input;
            creature.told = now;
            self.changed.insert(id);
        }
        // Also one that holds the same: what stopped it may be gone.
        if input.buttons != 0 || !creature.state.movement.on_ground {
            self.moving.entry(id).or_insert(false);
        }
        if !gives.is_empty() {
            let cell = creature.state.pos.block();
            let times = creature.mind.gives_so_much(&kind.rules);
            for table in gives {
                self.leaves_there(cell, Yields::Table(table, Tool::default(), times));
            }
            // With the gauges it was paid with.
            self.write_by(id, now);
        }
        if let Some(stack) = eats {
            self.asks_to_eat(id, stack);
        }
        if let Some((cells, does)) = works {
            let number = self.all.get(&id)?.mind.waits_for_answer()?;
            self.asks_to_work(Work {
                by: id,
                number,
                from,
                cells,
                does,
            });
        }
        Some(Made {
            call,
            blow,
            breeds,
            brings,
        })
    }

    /// Works out what is seen of `id`, and whether it may have young, without waiting for its next thought.
    fn marks(&mut self, id: CreatureId, kinds: &Kinds, by: (Land<'_>, Over<'_>)) {
        let mark = self.asked(id, kinds, by, |creature, ask| {
            (creature.mind.mark(ask), creature.is_ready(ask))
        });
        if let Some(((mark, ready), creature)) = mark.zip(self.all.get_mut(&id)) {
            (creature.mark, creature.ready) = (Mark::Is(mark), ready);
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
            let own = land.bodies.motion(Some(&kind.body_in(was.posture)));
            let change = creature.lasts.body;
            // Worked out only for one that something changes.
            let changed = (change != BodyChange::default()).then(|| change.on(own));
            step_player(
                &mut creature.state,
                changed.as_ref().unwrap_or(own),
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
            self.went.push((id, None));
            return;
        }
        self.went.push((id, Some(was.pos)));
        // It was there until the tick before this one.
        creature
            .trail
            .leaves(now.saturating_sub(1), was.pos, was.posture);
        // One that begins to by itself, its ground gone, is told of at once.
        let begins = self.moving.insert(id, true) == Some(false) && creature.told != now;
        if begins || now.saturating_sub(creature.told) >= TOLD_AGAIN {
            creature.told = now;
            self.changed.insert(id);
        }
        let (from, to) = (creature.chunk, creature.state.pos.block().chunk());
        if from != to {
            creature.chunk = to;
            let kind = creature.kind;
            self.take_out(from, kind, id);
            self.put_in(to, kind, id);
            self.write_by(id, now);
        }
    }
}

impl Creature {
    /// What all that is its own is drawn from, `id` being the one it has: the same whenever it comes back.
    fn seed(&self, id: CreatureId) -> u64 {
        (self.row).map_or(u64::from(id.0), |row| row.key.get().unsigned_abs())
    }

    /// It is one of `kind` that was `born` with these traits, `id` being its own, from the tick `now` on.
    fn born_with(&mut self, kind: &Kind, born: Vec<StoredTrait>, (id, now): (CreatureId, u64)) {
        let traits = traits::worked(&kind.rules, &born, self.seed(id));
        self.born = born;
        self.mind.takes_traits(traits);
        // With a status, its gauges are worked out again at the next tick, with what raises them: not without it before.
        let paces = traits::paces(&kind.rules, self.mind.traits());
        if self.lasts.is_empty() && !paces.is_empty() {
            self.mind.sway(&kind.rules, Sway::default(), now);
        }
    }

    /// Whether it may have young now: one that only passes has none.
    fn is_ready(&self, ask: &Ask<'_>) -> bool {
        self.row.is_some() && self.mind.is_ready(ask)
    }

    /// As the others may sense it at the tick `now`, `id` being its own.
    fn met(&self, (id, now): (CreatureId, u64), kind: &Kind, bodies: &Bodies) -> Met {
        let state = &self.state;
        let body = bodies.of(Some(&kind.body_in(state.posture)));
        Met {
            who: Other::Creature(id),
            kind: Some(self.kind),
            feet: state.pos,
            eyes: body.eyes,
            half: body.half_width,
            loud: (kind.loud.moved(SimVel(state.vel), &state.movement)).max(self.called.loud(now)),
            works: 0.0,
            sneaks: state.movement.prev_buttons & MoveInput::SNEAK != 0,
            is_nothing: false,
            lit: None,
            holds: None,
        }
    }
}

/// The most a creature's `hears` may be (`game_content`'s own bound).
const MOST_HEARS: f32 = 3.0;

/// The corners of the cube of chunks `blocks` around `at`.
fn corners(at: BlockPos, blocks: i32) -> (ChunkPos, ChunkPos) {
    let corner = |by: i32| {
        BlockPos::new(
            at.x.saturating_add(by),
            at.y.saturating_add(by),
            at.z.saturating_add(by),
        )
        .chunk()
    };
    (corner(-blocks), corner(blocks))
}

/// How far along the ray from `eyes` towards `way` it enters `aabb`, all in blocks.
fn met_by((eyes, way): ([f32; 3], [f32; 3]), aabb: Aabb) -> Option<f32> {
    let blocks =
        |at: SubBlockPos| [at.x, at.y, at.z].map(|axis| axis as f32 / SUB_BLOCK_UNITS as f32);
    let (min, max) = (blocks(aabb.min), blocks(aabb.max));
    let (mut enters, mut leaves) = (0.0_f32, f32::INFINITY);
    for ((from, way), (min, max)) in eyes.iter().zip(way).zip(min.iter().zip(max)) {
        if way.abs() < 1e-6 {
            if !(*min..=max).contains(from) {
                return None;
            }
            continue;
        }
        let (one, other) = ((min - from) / way, (max - from) / way);
        enters = enters.max(one.min(other));
        leaves = leaves.min(one.max(other));
    }
    (enters <= leaves).then_some(enters)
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
        .init_resource::<HowLoud>()
        .init_resource::<WorldDaylight>()
        .init_resource::<ways::Ways>()
        .init_resource::<WorldSpawns>()
        .init_resource::<BodyRules>()
        .init_resource::<StruckPlayers>();
    Creatures::begin(app.world_mut(), Creatures::default());
    app.register_required_components::<ChunkStream, tell::KnownCreatures>();
    crate::realm::forgets_with_land::<tell::KnownCreatures>(app);
    app.add_systems(
        FixedUpdate,
        // From where the players are once they moved.
        (
            statuses::end_statuses,
            step_creatures,
            scripted::report_to_scripts,
            ways::look_for_ways,
            spawns::make_spawns,
        )
            .chain()
            .after(SimSet::Movement)
            .run_if(resource_exists::<Blocks>)
            .run_if(crate::schedule::running),
    );
    app.add_systems(
        FixedPostUpdate,
        // Once all that strikes them did: each says so of itself. Who struck is read as it is once the tick was told
        // to the players.
        harmed::die
            .in_set(harmed::Dies)
            .after(crate::gauges::GaugeStep::Told)
            .before(crate::lying::LyingTurn)
            .run_if(crate::schedule::running),
    );
    app.add_systems(
        Update,
        // Before the chunks, one after the other with the senders that write the link's stream.
        tell_creatures
            .in_set(ServerSet::Send)
            .after(crate::lying::tell_lying)
            .before(Step::SendChunks)
            .run_if(crate::schedule::running),
    );
    app.add_systems(
        Update,
        kept::keep_creatures
            .in_set(ServerSet::Unload)
            .before(crate::world::unload_idle_chunks)
            .run_if(resource_exists::<Blocks>)
            .run_if(crate::schedule::running),
    );
    app.add_systems(
        crate::schedule::FinalSave,
        kept::keep_creatures_on_stop
            .before(Step::SavePlayersOnStop)
            .before(crate::world::commit_chunk_saves),
    );
}

/// A player as a creature may sense it.
type Sensed = (
    &'static SimPos,
    &'static SimVel,
    &'static MoveState,
    Option<&'static BodyState>,
    &'static SessionPlayer,
    Option<&'static PlayerMode>,
    (Option<&'static Inventory>, Option<&'static SelectedSlot>),
    Has<Dead>,
    &'static InRealm,
);

/// What the creatures of a realm live in.
#[derive(QueryData)]
#[query_data(mutable)]
pub(crate) struct LivedLand {
    world: &'static RealmBlocks,
    lying: Option<&'static Lying>,
    danger: Option<&'static WorldDanger>,
    creatures: &'static mut Creatures,
}

/// The players of each realm as its creatures may sense them.
type MetInRealms = BTreeMap<RealmId, Vec<Met>>;

/// One tick of the creatures of each realm.
fn step_creatures(
    mut realms: Realms<'_, '_, LivedLand>,
    (blocks, bodies): (Res<'_, Blocks>, Res<'_, Bodies>),
    (kinds, loud, limits): (Res<'_, Kinds>, Res<'_, HowLoud>, Res<'_, CreatureLimits>),
    (clock, saves): (Option<Res<'_, WorldClock>>, Option<Res<'_, ChunkSaves>>),
    mut above: Above<'_, '_>,
    (players, modes, items): (Query<'_, '_, Sensed>, PlayModes<'_>, Option<Res<'_, Items>>),
    (rules, safe): (Res<'_, BodyRules>, SafePlaces<'_, '_>),
    mut struck: ResMut<'_, StruckPlayers>,
    mut turns: Local<'_, Turns>,
) {
    let mut left = TickShare::of(limits.moved_per_tick);
    // Looked at once, and only where a creature is.
    let mut met: Option<MetInRealms> = None;
    for realm in turns.of(&realms) {
        let Some(mut lived) = realms.get_mut(realm) else {
            continue;
        };
        let danger = lived.danger.map_or(DangerRules::PLAIN, WorldDanger::rules);
        let creatures = lived.creatures.bypass_change_detection();
        if let Some(clock) = &clock {
            creatures.clock = clock.ticks();
        }
        if creatures.all.is_empty() {
            creatures.now += 1;
            continue;
        }
        if creatures.now.is_multiple_of(NEAR_EVERY) {
            let here = players.iter().filter(|(.., shown)| shown.0 == realm);
            let at: Vec<SubBlockPos> = here.map(|(at, ..)| at.0).collect();
            let chunks: Vec<_> = at.iter().map(|at| at.block().chunk()).collect();
            creatures.look_who_lives(&chunks, limits.alive_radius);
            creatures.let_go(&at, danger.comes == 0);
        }
        let land = Land {
            world: lived.world,
            blocks: &blocks,
            bodies: &bodies,
        };
        let sensed = met.get_or_insert_with(|| {
            sensed_players(&players, (&bodies, &loud, &modes), items.as_deref())
        });
        creatures.meet(sensed.remove(&realm).unwrap_or_default(), &kinds);
        let over = Over {
            keeps: saves.as_ref().is_none_or(|saves| saves.accepts_edits()),
            lying: lived.lying,
            ..above.over(realm)
        };
        creatures.tick(&kinds, land, over, &mut left);
        let strikes = limits.strikes(danger);
        let safe = safe.of(realm);
        let spares = |met: &Met| safe.hold(met.feet) || (met.kind.is_none() && strikes == 0);
        let mut players = creatures.land_blows(&kinds, land, &rules.touch, spares);
        for struck in &mut players {
            struck.amount = part(struck.amount, strikes);
        }
        creatures.strikes_players = strikes;
        creatures.suffer(&kinds, land, &rules, |feet| safe.hold(feet));
        // Written only then: a write marks it changed.
        if !players.is_empty() {
            struck.0.extend(players);
        }
    }
}

/// The players as creatures sense them, by realm. The dead are not there.
fn sensed_players(
    players: &Query<'_, '_, Sensed>,
    (bodies, loud, modes): (&Bodies, &HowLoud, &PlayModes<'_>),
    items: Option<&Items>,
) -> MetInRealms {
    let in_hand = |inventory: Option<&Inventory>, slot: Option<&SelectedSlot>| {
        let held = inventory?.get(slot.map_or(0, |slot| slot.0))?;
        items?.id_of(&held.name)
    };
    let mut all = MetInRealms::new();
    for (at, vel, movement, state, session, mode, (inventory, slot), dead, shown) in players {
        if dead {
            continue;
        }
        let (body, loud) = (bodies.of(state), loud.of_player(state, bodies));
        all.entry(shown.0).or_default().push(Met {
            who: Other::Player(session.player),
            kind: None,
            feet: at.0,
            eyes: body.eyes,
            half: body.half_width,
            loud: loud.moved(*vel, movement),
            works: loud.work,
            sneaks: movement.prev_buttons & MoveInput::SNEAK != 0,
            is_nothing: !modes.rules(mode).sensed,
            lit: None,
            holds: in_hand(inventory, slot),
        });
    }
    all
}

/// The hour the creatures of a world live at; noon without a day.
pub(crate) fn hour(day: Option<&WorldDay>, clock: Option<&WorldClock>) -> u32 {
    day.zip(clock).map_or(DAY_HOURS / 2, |(day, clock)| {
        day.anchor().hour(clock.ticks())
    })
}

#[cfg(test)]
pub(crate) mod tests;
