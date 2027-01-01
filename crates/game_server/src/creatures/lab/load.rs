//! What many creatures at once cost, measured without the game: how long a tick takes, how late minds think, and
//! how long one waits for a way. Behind `cargo xtask creature-lab --scene`.
//!
//! The ticks are the server's own, with its default limits, one after the other without a pause. Ways are
//! looked for as there, some at each tick and each from a snapshot, but by this thread: how long each took is put to
//! the account of the server's threads, and its answer comes at the tick where they would have it. So the time a search
//! takes and the time one waits for it are told apart, and a machine that is slow makes both longer. Left out:
//! the clients that are told, the database, and the light of places (an open sky). On a farm, what is eaten is taken from
//! what lies by this thread too, without the item system.

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::num::NonZeroU16;
use std::time::{Duration, Instant};

use game_content::skies::Daylight;
use game_protocol::{CreatureId, ItemId, MoveInput, PlayerId};
use game_sim::{Bodies, BodyMotion, DayAnchor, LyingBody, TICK_DURATION, TICK_HZ, VoxelWorld};
use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos, SubBlockPos};

use super::{CreatureLabError, asked_for, everyone, field, read};
use crate::creatures::mind::Asked;
use crate::creatures::paths::{Found, Goal, region, search};
use crate::creatures::rules::Step;
use crate::creatures::senses::{Loudness, Met, Other};
use crate::creatures::way::Around;
use crate::creatures::ways::{TICKS_AT_ONCE, snapshot};
use crate::creatures::{
    CreatureLimits, Creatures, Kind, KindId, Kinds, Land, NEAR_EVERY, Over, floor_near,
};
use crate::lying::{Gathered, Lies, Lying};
use crate::world::PackWorldgen;

/// How many times a scene is played: one run alone says little of a machine that does something else.
const RUNS: usize = 3;
/// The most creatures of a scene, and the longest it lasts, in seconds.
const MOST: u32 = 5000;
const MOST_SECONDS: f32 = 3600.0;
/// How long they live before anything is measured, in seconds.
const WARM_UP: u32 = 5;
/// How many blocks of the field they are put in, aside.
const ROOM: i32 = 224;
/// How far apart those of a crowd are, in blocks.
const CLOSE: i32 = 2;
/// How many of what it eats lie at the feet of each, on a farm.
const PILE: NonZeroU16 = NonZeroU16::MIN.saturating_add(3);
/// How many are in one place when one of them is frightened, and how far such places are apart at most.
const TOGETHER: u32 = 50;
const PLACES_APART: i32 = 40;
/// How long who frightens them stays, in seconds.
const FRIGHT: u32 = 3;
/// The half side of the maze, in cells, and how far apart its walls are and how high, in blocks.
const HALF_MAZE: i32 = 16;
const CELL: i32 = 4;
const WALLS: i32 = 3;
/// Those who look for a way are in so many cells aside, in the middle of it.
const SEEKERS: i32 = 20;
/// One that waited so long for a way gave up, in seconds.
const GIVES_UP: f64 = 5.0;

/// What the creatures are put in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scene {
    /// All over the field.
    Scattered,
    /// As many in one crowd.
    Packed,
    /// In groups of fifty, where a player runs into the middle one for three seconds.
    Panic,
    /// In a maze, where all want to go somewhere at the same tick, half of them to one place.
    Maze,
    /// In one crowd, where some of what each kind eats lies at the feet of each.
    Farm,
}

impl Scene {
    pub const ALL: [Self; 5] = [
        Self::Scattered,
        Self::Packed,
        Self::Panic,
        Self::Maze,
        Self::Farm,
    ];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Scattered => "scattered",
            Self::Packed => "packed",
            Self::Panic => "panic",
            Self::Maze => "maze",
            Self::Farm => "farm",
        }
    }

    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|scene| scene.name() == name)
    }
}

/// What is measured.
#[derive(Clone, PartialEq, Debug)]
pub struct CreatureLoad {
    /// The kinds, by name, and how many of each.
    pub kinds: Vec<(String, u32)>,
    /// The block of the field, as in a lab.
    pub floor: Option<String>,
    pub scene: Scene,
    /// How long it is measured; a maze ends once all have their answer.
    pub seconds: f32,
}

/// One thing measured, in each run.
#[derive(Clone, PartialEq, Debug)]
pub struct LoadLine {
    pub what: &'static str,
    pub runs: Vec<f32>,
}

/// What a scene came to.
#[derive(Clone, PartialEq, Debug)]
pub struct CreatureLoadReport {
    pub scene: Scene,
    pub count: u32,
    pub floor: String,
    pub lines: Vec<LoadLine>,
}

/// What one run came to.
type Run = Vec<(&'static str, f32)>;

/// Plays `load` with the content of a world to be made of `blocks` and `content`.
pub fn run_creature_load(
    blocks: &BlockRegistry,
    content: &PackWorldgen,
    load: &CreatureLoad,
) -> Result<CreatureLoadReport, CreatureLabError> {
    let (kinds, bodies, day, _) = read(blocks, content)?;
    let days = (day.anchor(), content.rules.daylight);
    measure(&kinds, (blocks, &bodies), days, load)
}

/// [`run_creature_load`] with what is read of the content.
fn measure(
    kinds: &Kinds,
    (blocks, bodies): (&BlockRegistry, &Bodies),
    days: (&DayAnchor, Daylight),
    load: &CreatureLoad,
) -> Result<CreatureLoadReport, CreatureLabError> {
    if !(load.seconds > 0.0 && load.seconds <= MOST_SECONDS) {
        return Err(CreatureLabError::Seconds(load.seconds));
    }
    let (asked, floor) = asked_for(
        kinds,
        blocks,
        (&load.kinds[..], load.floor.as_deref()),
        MOST,
    )?;
    let these: Vec<(KindId, &Kind)> = everyone(&asked).collect();
    let mut world = field(floor);
    if load.scene == Scene::Maze {
        build_maze(&mut world, floor);
    }
    let land = Land {
        world: &world,
        blocks,
        bodies,
    };
    let mut lines: Vec<LoadLine> = Vec::new();
    for _ in 0..RUNS {
        let run = match load.scene {
            Scene::Maze => all_seek(&these, land)?,
            _ => all_live(&these, (kinds, land), days, load)?,
        };
        for (at, (what, value)) in run.into_iter().enumerate() {
            match lines.get_mut(at) {
                Some(line) => line.runs.push(value),
                None => lines.push(LoadLine {
                    what,
                    runs: vec![value],
                }),
            }
        }
    }
    Ok(CreatureLoadReport {
        scene: load.scene,
        count: u32::try_from(these.len()).unwrap_or(u32::MAX),
        floor: blocks.name(floor).unwrap_or_default().to_owned(),
        lines,
    })
}

/// `count` cells `apart` blocks from one another, row after row around the origin.
fn rows(count: u32, apart: i32) -> impl Iterator<Item = (i32, i32)> {
    let side = side_of(count);
    let at = move |place: i32| (place - side / 2) * apart;
    (0..side)
        .flat_map(move |z| (0..side).map(move |x| (at(x), at(z))))
        .take(count as usize)
}

/// The side of the smallest square of `count` cells.
fn side_of(count: u32) -> i32 {
    let side = count.isqrt();
    let side = if side * side < count { side + 1 } else { side };
    i32::try_from(side).unwrap_or(i32::MAX).max(1)
}

/// Where each of `count` is put, and where a player comes.
fn places(scene: Scene, count: u32) -> (Vec<(i32, i32)>, (i32, i32)) {
    let spread = |count: u32| ROOM / side_of(count);
    match scene {
        Scene::Scattered | Scene::Maze => (rows(count, spread(count)).collect(), (0, 0)),
        Scene::Packed | Scene::Farm => (rows(count, CLOSE).collect(), (0, 0)),
        Scene::Panic => {
            let groups = count.div_ceil(TOGETHER);
            let middles: Vec<_> = rows(groups, spread(groups).min(PLACES_APART)).collect();
            let each = middles.iter().flat_map(|&(x, z)| {
                rows(TOGETHER, CLOSE).map(move |(by_x, by_z)| (x + by_x, z + by_z))
            });
            let middle = middles.get(middles.len() / 2).copied();
            (
                each.take(count as usize).collect(),
                middle.unwrap_or_default(),
            )
        }
    }
}

/// A search that is under way for the server.
struct Answer {
    id: CreatureId,
    number: u32,
    found: Found,
    /// The tick it was asked at.
    since: u64,
    /// When the server's thread has it, in milliseconds of the world's clock.
    done: f64,
}

/// The server's threads that search, by the world's clock.
struct Searches {
    limits: CreatureLimits,
    /// When each has done all that it was given.
    free: Vec<f64>,
    under_way: Vec<Answer>,
    told: Told,
}

/// What came of the searches so far.
#[derive(Default)]
struct Told {
    /// How long each took, in milliseconds.
    took: Vec<f64>,
    /// How long each was waited for, in ticks.
    waited: Vec<f64>,
    whole: u32,
    part: u32,
    nowhere: u32,
}

/// When the tick `now` is, in milliseconds of the world's clock.
fn when(now: u64) -> f64 {
    now as f64 * millis(TICK_DURATION)
}

fn millis(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

impl Searches {
    fn new(limits: CreatureLimits) -> Self {
        Self {
            limits,
            free: vec![0.0; limits.way_threads],
            under_way: Vec::new(),
            told: Told::default(),
        }
    }

    /// Whether no other may begin.
    fn is_full(&self) -> bool {
        self.under_way.len() >= TICKS_AT_ONCE * self.limits.ways_per_tick
    }

    /// Looks for what `id` asked at the tick `since` and that begins at the tick `now`: how long the tick itself
    /// was kept by it.
    fn begin(
        &mut self,
        (now, since): (u64, u64),
        (id, asked): (CreatureId, Asked),
        (body, kind): (BodyMotion, &Kind),
        land: Land<'_>,
    ) -> Duration {
        let begun = Instant::now();
        let part = snapshot(land.world, region(asked.from, &asked.goal));
        let kept = begun.elapsed();
        let begun = Instant::now();
        let around = Around {
            world: &part,
            blocks: land.blocks,
            body: &body,
            ground: &kind.rules.ground,
        };
        let found = search(&around, asked.from, asked.goal, self.limits.way_places);
        let took = millis(begun.elapsed());
        self.told.took.push(took);
        let mut done = when(now) + took;
        // The first of the threads that is free has it.
        if let Some(free) = self
            .free
            .iter_mut()
            .min_by(|one, other| one.total_cmp(other))
        {
            *free = free.max(when(now)) + took;
            done = *free;
        }
        // What it asked for before is given up.
        self.under_way.retain(|answer| answer.id != id);
        self.under_way.push(Answer {
            id,
            number: asked.number,
            found,
            since,
            done,
        });
        kept
    }

    /// Those that are done by the tick `now`.
    fn answers(&mut self, now: u64) -> Vec<Answer> {
        let done: Vec<Answer> = (self.under_way)
            .extract_if(.., |answer| answer.done <= when(now))
            .collect();
        for answer in &done {
            self.told
                .waited
                .push(now.saturating_sub(answer.since) as f64);
            match answer.found {
                Found::Whole(_) => self.told.whole += 1,
                Found::Part(_) => self.told.part += 1,
                Found::Nowhere => self.told.nowhere += 1,
            }
        }
        done
    }
}

impl Told {
    fn lines(self) -> Run {
        let gives_up = GIVES_UP * f64::from(TICK_HZ);
        let too_long = self.waited.iter().filter(|ticks| **ticks >= gives_up);
        let too_long = too_long.count() as f32;
        let searches = self.took.len() as f32;
        let [took, took_99, took_most] = spread(self.took);
        let [waited, waited_99, waited_most] = spread(self.waited);
        vec![
            ("ways looked for", searches),
            ("one search, half of them within (ms)", took),
            ("one search, 99 % within (ms)", took_99),
            ("one search, at most (ms)", took_most),
            ("waits for a way, half within (ticks)", waited),
            ("waits for a way, 99 % within (ticks)", waited_99),
            ("waits for a way, at most (ticks)", waited_most),
            ("waited until it gave up", too_long),
            ("ways found whole", self.whole as f32),
            ("ways found in part", self.part as f32),
            ("no way there", self.nowhere as f32),
        ]
    }
}

/// What half of `values` are within, what 99 in 100 are, and the greatest.
fn spread(mut values: Vec<f64>) -> [f32; 3] {
    values.sort_by(f64::total_cmp);
    let last = values.len().saturating_sub(1);
    [0.5, 0.99, 1.0].map(|share: f64| {
        let at = (last as f64 * share).ceil() as usize;
        values.get(at).map_or(0.0, |value| *value as f32)
    })
}

/// What the ticks came to.
#[derive(Default)]
struct Ticks {
    /// How long each took, in milliseconds.
    took: Vec<f64>,
    /// How long after it asked for it each mind thought, in ticks.
    late: Vec<f64>,
    /// The most minds that were to think in one tick, and the most bodies to be moved.
    minds: usize,
    bodies: usize,
}

impl Ticks {
    fn lines(self) -> Run {
        let [took, took_99, took_most] = spread(self.took);
        let [_, late_99, late_most] = spread(self.late);
        vec![
            ("a tick, half of them within (ms)", took),
            ("a tick, 99 % within (ms)", took_99),
            ("a tick, at most (ms)", took_most),
            ("a mind is late, 99 % within (ticks)", late_99),
            ("a mind is late, at most (ticks)", late_most),
            ("minds to think in a tick, at most", self.minds as f32),
            ("bodies to move in a tick, at most", self.bodies as f32),
        ]
    }
}

/// What lies on the farm, and what was eaten of it.
#[derive(Default)]
struct Eaten {
    lying: Lying,
    all: usize,
    at_once: usize,
}

impl Eaten {
    /// Some of the first thing that those of `kind` eat of the ground, at `feet`; nothing for those that eat none.
    fn lay(&mut self, (number, kind): (u16, &Kind), feet: SubBlockPos) {
        let steps = kind.rules.does.iter().flat_map(|deed| &deed.steps);
        let mut eaten = steps.filter_map(|step| match step {
            Step::EatItem { items } => items.first().copied(),
            _ => None,
        });
        let item = ItemId::new(u64::from(number) + 1);
        let Some((item, food)) = item.zip(eaten.next()) else {
            return;
        };
        let body = LyingBody::still(feet);
        let lies = Lies {
            at: (body.cell().chunk(), number),
            item,
            body,
            kind: Some(food),
            count: PILE,
            until: None,
            taken_from: 0,
            thrower: None,
            source: None,
            within: 0,
            stuck: None,
            improved: false,
            gathered: Gathered::default(),
        };
        self.lying.put(lies, false);
    }

    /// Those that ask have one each, while there is some.
    fn give(&mut self, creatures: &mut Creatures) {
        let mut now = 0;
        for (id, stack, to) in creatures.take_eaters() {
            let count = self.lying.get(stack).map(|lies| lies.count.get());
            if let Some(count) = count {
                self.lying.take(stack, to, count - 1);
                now += 1;
            }
            creatures.is_answered(id, count.is_some());
        }
        self.all += now;
        self.at_once = self.at_once.max(now);
    }

    fn lines(&self) -> Run {
        vec![
            ("eaten in all", self.all as f32),
            ("eaten in a tick, at most", self.at_once as f32),
        ]
    }
}

/// How a fright went round.
#[derive(Default)]
struct Fright {
    /// In how many ticks each heard something that it heeds.
    heard: BTreeMap<CreatureId, u32>,
    last_heard: u64,
    ran_at_once: usize,
    last_ran: u64,
}

impl Fright {
    /// The tick `after` those of the warm-up went by.
    fn goes_on(&mut self, creatures: &Creatures, after: u64) {
        let mut runs = 0;
        for (&id, creature) in &creatures.all {
            if creature.heard == Some(creatures.now) {
                *self.heard.entry(id).or_default() += 1;
                self.last_heard = after;
            }
            if creature.input.buttons & MoveInput::SPRINT != 0 {
                runs += 1;
                self.last_ran = after;
            }
        }
        self.ran_at_once = self.ran_at_once.max(runs);
    }

    fn lines(&self, count: usize) -> Run {
        let heard = self.heard.len();
        let times: u32 = self.heard.values().sum();
        let seconds = |ticks: u64| ticks as f32 / TICK_HZ as f32;
        vec![
            (
                "heard a call they heed (%)",
                100.0 * heard as f32 / count.max(1) as f32,
            ),
            (
                "times each of them heard one",
                times as f32 / heard.max(1) as f32,
            ),
            ("the last heard one after (s)", seconds(self.last_heard)),
            ("ran at once, at most", self.ran_at_once as f32),
            ("the last ran after (s)", seconds(self.last_ran)),
        ]
    }
}

/// One run of `these` that live by themselves.
fn all_live(
    these: &[(KindId, &Kind)],
    (kinds, land): (&Kinds, Land<'_>),
    (day, daylight): (&DayAnchor, Daylight),
    load: &CreatureLoad,
) -> Result<Run, CreatureLabError> {
    let limits = CreatureLimits::default();
    let count = u32::try_from(these.len()).unwrap_or(u32::MAX);
    let (at, comes) = places(load.scene, count);
    let mut creatures = Creatures::default();
    let mut eaten = Eaten::default();
    for (number, ((x, z), &(id, kind))) in (0..).zip(at.into_iter().zip(these)) {
        let no_room = || CreatureLabError::NoRoom(kind.name.as_str().to_owned());
        let feet = floor_near(land, kind, BlockPos::new(x, 0, z)).ok_or_else(no_room)?;
        (creatures.make((id, kind), feet, land, these.len())).map_err(|_| no_room())?;
        if load.scene == Scene::Farm {
            eaten.lay((number, kind), feet);
        }
    }

    // One is always there and looked for, as beside those who play; only who runs in is anything to them.
    let feet = SubBlockPos::from_block(BlockPos::new(comes.0, 0, comes.1));
    let watches = Met {
        who: Other::Player(PlayerId::FIRST),
        kind: None,
        feet,
        eyes: land.bodies.of(None).eyes,
        half: land.bodies.of(None).half_width,
        loud: 0.0,
        works: 0.0,
        sneaks: false,
        is_nothing: true,
        lit: None,
        holds: None,
    };
    let runs_in = Met {
        loud: Loudness::DEFAULT.run,
        is_nothing: false,
        ..watches
    };
    let warm_up = u64::from(WARM_UP * TICK_HZ);
    let fright = warm_up..warm_up + u64::from(FRIGHT * TICK_HZ);
    let lasts = ((load.seconds * TICK_HZ as f32).ceil() as u64).max(1);

    let mut searches = Searches::new(limits);
    let (mut ticks, mut went_round) = (Ticks::default(), Fright::default());
    // Of each that asked for a way: which, and at what tick.
    let mut asked_at: BTreeMap<CreatureId, u64> = BTreeMap::new();
    for tick in 0..warm_up + lasts {
        if tick == warm_up {
            ticks = Ticks::default();
            searches.told = Told::default();
        }
        let now = creatures.now + 1;
        let due = creatures.thinks.range(..=(now, CreatureId(u32::MAX)));
        ticks.minds = ticks.minds.max(due.clone().count());
        let think = due.take(limits.moved_per_tick);
        (ticks.late).extend(think.map(|(at, _)| now.saturating_sub(*at) as f64));
        ticks.bodies = ticks.bodies.max(creatures.moving.len());

        let frightens = load.scene == Scene::Panic && fright.contains(&tick);
        let player = if frightens { runs_in } else { watches };
        let begun = Instant::now();
        if creatures.now.is_multiple_of(NEAR_EVERY) {
            creatures.look_who_lives(&[ChunkPos::new(0, 0, 0)], i32::from(i16::MAX));
        }
        creatures.meet(vec![player], kinds);
        let over = Over {
            lying: Some(&eaten.lying),
            ..Over::under(daylight, day.hour(tick))
        };
        creatures.tick(kinds, land, over, limits.moved_per_tick);
        eaten.give(&mut creatures);
        let mut took = begun.elapsed();

        let new = creatures.asks.range((now, CreatureId(0))..);
        asked_at.extend(new.map(|((at, id), _)| (*id, *at)));
        let begun = Instant::now();
        for answer in searches.answers(now) {
            creatures.found(answer.id, answer.number, answer.found);
        }
        took += begun.elapsed();
        for _ in 0..limits.ways_per_tick {
            if searches.is_full() {
                break;
            }
            let Some((id, body, kind, asked)) = creatures.next_asked(kinds, land.bodies) else {
                break;
            };
            let since = asked_at.get(&id).copied().unwrap_or(now);
            took += searches.begin((now, since), (id, asked), (body, kind), land);
        }
        ticks.took.push(millis(took));

        // Nobody is told.
        creatures.changed.clear();
        creatures.acted.clear();
        creatures.called.clear();
        if load.scene == Scene::Panic && tick >= warm_up {
            went_round.goes_on(&creatures, tick - warm_up);
        }
    }
    let mut lines = ticks.lines();
    lines.extend(searches.told.lines());
    if load.scene == Scene::Panic {
        lines.extend(went_round.lines(these.len()));
    }
    if load.scene == Scene::Farm {
        lines.extend(eaten.lines());
    }
    Ok(lines)
}

/// One run of `these` that ask for a way in the maze, all at the first tick.
fn all_seek(these: &[(KindId, &Kind)], land: Land<'_>) -> Result<Run, CreatureLabError> {
    let cells = SEEKERS * SEEKERS;
    let middle = |cell: i32| {
        let cell = cell.rem_euclid(cells);
        let at = |along: i32| (along - SEEKERS / 2) * CELL + CELL / 2;
        BlockPos::new(at(cell % SEEKERS), 0, at(cell / SEEKERS))
    };
    let shared = middle(cells / 2 + SEEKERS / 2);
    let mut asks = VecDeque::new();
    for (number, &(_, kind)) in (0..).zip(these) {
        let no_room = || CreatureLabError::NoRoom(kind.name.as_str().to_owned());
        let stands = |at: BlockPos| floor_near(land, kind, at).ok_or_else(no_room);
        // Half of them to the one place, the others each to its own, near or far.
        let to = if number % 2 == 0 {
            shared
        } else {
            middle(number * 131 + 57)
        };
        let goal = Goal::Near {
            at: stands(to)?,
            near: game_voxel::SUB_BLOCK_UNITS,
        };
        let from = stands(middle(number))?;
        let asked = Asked {
            number: 0,
            from,
            goal,
        };
        asks.push_back((CreatureId(number.unsigned_abs()), kind, asked));
    }

    let limits = CreatureLimits::default();
    let mut searches = Searches::new(limits);
    let mut took = Vec::new();
    let mut now = 0;
    while !asks.is_empty() || !searches.under_way.is_empty() {
        searches.answers(now);
        let mut kept = Duration::ZERO;
        for _ in 0..limits.ways_per_tick {
            if searches.is_full() {
                break;
            }
            let Some((id, kind, asked)) = asks.pop_front() else {
                break;
            };
            let body = land.bodies.of(Some(&kind.body_in(Default::default())));
            kept += searches.begin((now, 0), (id, asked), (body, kind), land);
        }
        took.push(millis(kept));
        now += 1;
    }
    let [_, _, most] = spread(took);
    let mut lines = vec![
        ("snapshots in a tick, at most (ms)", most),
        ("all have their answer after (ticks)", now as f32),
    ];
    lines.extend(searches.told.lines());
    Ok(lines)
}

/// Walls of `block` around the origin of `world`: every cell has a way to every other, one alone.
fn build_maze(world: &mut VoxelWorld, block: BlockId) {
    let cells =
        (-HALF_MAZE..=HALF_MAZE).flat_map(|x| (-HALF_MAZE..=HALF_MAZE).map(move |z| (x, z)));
    for (x, z) in cells {
        // Each opens on one of the two before it; those past the last ones are the wall around.
        let inside = x < HALF_MAZE && z < HALF_MAZE;
        let drawn = x.wrapping_mul(73_856_093) ^ z.wrapping_mul(19_349_663);
        let to_x = inside && x > -HALF_MAZE && (z == -HALF_MAZE || (drawn >> 5) & 1 == 0);
        let to_z = inside && z > -HALF_MAZE && !to_x;
        for (along, y) in (0..CELL).flat_map(|along| (0..WALLS).map(move |y| (along, y))) {
            // The corner stands in any case.
            if along == 0 || !to_x {
                world.set_block(BlockPos::new(x * CELL, y, z * CELL + along), block);
            }
            if along == 0 || !to_z {
                world.set_block(BlockPos::new(x * CELL + along, y, z * CELL), block);
            }
        }
    }
}

impl LoadLine {
    /// The middle one of the runs.
    #[must_use]
    pub fn median(&self) -> f32 {
        let mut runs = self.runs.clone();
        runs.sort_by(f32::total_cmp);
        runs.get(runs.len() / 2).copied().unwrap_or(0.0)
    }
}

impl CreatureLoadReport {
    /// What was measured: the median of the runs, then each.
    #[must_use]
    pub fn to_text(&self) -> String {
        let limits = CreatureLimits::default();
        let mut text = format!(
            "`{}`: {} creatures on `{}`; {} think and {} move in a tick at most, {} ways begin, of {} places each, \
             on {} thread(s)\n\n",
            self.scene.name(),
            self.count,
            self.floor,
            limits.moved_per_tick,
            limits.moved_per_tick,
            limits.ways_per_tick,
            limits.way_places,
            limits.way_threads,
        );
        // Writing to a `String` never fails.
        let _ = write!(text, "  {:<40}{:>10}", "", "median");
        let runs = self.lines.first().map_or(0, |line| line.runs.len());
        for run in 1..=runs {
            let _ = write!(text, "{:>10}", format!("run {run}"));
        }
        text.push('\n');
        for line in &self.lines {
            let _ = write!(text, "  {:<40}{:>10.2}", line.what, line.median());
            for value in &line.runs {
                let _ = write!(text, "{value:>10.2}");
            }
            text.push('\n');
        }
        text
    }
}

#[cfg(test)]
mod tests;
