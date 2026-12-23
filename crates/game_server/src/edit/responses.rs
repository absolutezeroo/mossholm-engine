//! Blocks that answer what happens to them (step K21, ADR 0058): the content's `responds` rules on
//! the world's ids ([`ResponseRules`]), and the pure [`ResponseRules::judge`] of one event: which
//! rule answers it, what its block becomes and who is told what. The frame makes it
//! ([`frame`]), from a queue of events ([`updates`]), the players' steps among them ([`bodies`]).
//!
//! A block of several cells (ADR 0056) is one block: what happens to one of its cells happens to it,
//! its first part answers for all ([`whole`]), and what is beside it is what is beside any of them.
//! Each on its own, the half of a tall block that a switch touches and the one it does not would
//! undo each other for ever.
//!
//! An event is a reason to look, never a promise: it is judged a tick after what made it, on the
//! world as it then is, and the first rule of the file that answers it is the one that runs. Nothing
//! is looked at without an event, so blocks at rest cost nothing (INV-30).

use std::collections::BTreeMap;

use game_content::{
    Condition, LocalFace, Responds, ResponseChange, ResponseEvent, ResponseTest, TypeResponses,
};
use game_sim::VoxelWorld;
use game_voxel::{
    Aabb, BlockId, BlockPos, BlockRegistry, BlockType, Cell, CellTurn, ChunkPos, ChunkStorage,
    Face, LocalPos,
};

use super::falls::draw;
use super::scheduled::ticks;
use crate::world::ServerSky;

mod bodies;
mod frame;
mod updates;

pub(crate) use frame::Answered;
pub use updates::{
    MAX_QUEUED_RESPONSES, MAX_QUEUED_RESPONSES_PER_CHUNK, ResponseLimits, ResponseUpdates,
};

/// Default of `responses_per_tick`.
pub const DEFAULT_RESPONSES_PER_TICK: usize = 256;
/// Code ceiling of `responses_per_tick`.
pub const MAX_RESPONSES_PER_TICK: usize = 4096;
/// Default of `responses_per_chunk_per_tick`.
pub const DEFAULT_RESPONSES_PER_CHUNK_PER_TICK: usize = 64;
/// Default of `max_response_chain`.
pub const DEFAULT_MAX_RESPONSE_CHAIN: u16 = 256;
/// Code ceiling of `max_response_chain`.
pub const MAX_RESPONSE_CHAIN: u16 = 4096;
/// Cells a test may read for the price of one event, or of one cell written: past it, an event takes
/// more of the tick's budget.
const CELLS_AN_EVENT: usize = 64;

/// What happened to a block. Sides are the world's.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Event {
    Pressed,
    Changed,
    /// The fluid of its cell alone changed.
    FluidChanged,
    /// The cell across this side changed.
    Beside(Face),
    /// The block across `from` told it a word, by its number ([`ResponseRules::words`]).
    Told {
        word: u16,
        from: Face,
    },
    /// It has been in this state for as long as that state waits.
    After(BlockId),
    Loaded,
    SteppedOn,
    SteppedOff,
    Entered,
    Left,
}

/// The rules of every block that answers, on a world's ids.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct ResponseRules {
    /// By block id: its type's rules, by index into [`Self::types`], and which state it is. Empty
    /// when no block answers.
    of: Vec<Option<(u16, u16)>>,
    types: Vec<Answers>,
    /// The words some rule listens to: a word no one listens to is told to no one.
    words: Vec<String>,
    /// Whether some rule answers a player's steps.
    steps: bool,
}

/// A type's rules.
#[derive(Clone, PartialEq, Eq, Debug)]
struct Answers {
    turns: Vec<CellTurn>,
    /// Whether each state is the first part of its block, or all of it.
    first: Vec<bool>,
    rules: Vec<Rule>,
    /// Whether one of them answers a player's steps.
    steps: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
struct Rule {
    on: Vec<On>,
    /// Whether it answers in each state.
    states: Vec<bool>,
    test: Option<Test>,
    /// The cells that test reads beyond those beside the block, at most.
    reads: usize,
    /// What each state becomes; empty: the block stays as it is.
    becomes: Vec<BlockId>,
    /// The words it tells, by number, and to which of the block's own sides.
    tells: Vec<(u16, Sides)>,
}

/// An event a rule names, its sides the block's own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum On {
    Beside(Sides),
    Told {
        word: u16,
        from: Sides,
    },
    /// So many ticks in the same state.
    After(u32),
    /// Any of the others.
    Just(Event),
}

/// Some of a block's own sides, by bit ([`Face`]'s order).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Sides(u8);

impl Sides {
    /// `sides`, or every side when none is named.
    fn of(sides: &[LocalFace]) -> Self {
        if sides.is_empty() {
            return Self(0b11_1111);
        }
        let bits = sides.iter().map(|side| 1_u8 << side.face() as u8);
        Self(bits.fold(0, |sides, side| sides | side))
    }

    /// The world's sides they are on a block turned by `turn`.
    fn turned(self, turn: CellTurn) -> impl Iterator<Item = Face> {
        Face::ALL
            .into_iter()
            .filter(move |&side| self.0 & (1 << side as u8) != 0)
            .map(move |side| turn.face(side))
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
enum Test {
    Beside {
        blocks: Types,
        /// The values it must have, as the file names them: one type has them at one place, another
        /// elsewhere.
        when: BTreeMap<String, Condition>,
        sides: Sides,
        at_least: usize,
    },
    Near {
        blocks: Types,
        when: BTreeMap<String, Condition>,
        reach: Reach,
        at_least: usize,
    },
    SkyOpen,
    /// One of these fluids, or any.
    Filled(Option<Types>),
    Occupied,
    Chance {
        /// So many times in a hundred.
        percent: u8,
        /// Which of its type's draws it is: they are drawn apart.
        draw: u32,
    },
    All(Vec<Test>),
    Any(Vec<Test>),
    Not(Box<Test>),
}

/// How far a `near` looks: across, above and below.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Reach {
    within: u8,
    up: u8,
    down: u8,
}

impl Reach {
    /// The cells of the world it holds around `at`, that one left out.
    fn around(self, at: BlockPos) -> impl Iterator<Item = BlockPos> {
        let across = -i32::from(self.within)..=i32::from(self.within);
        let columns = across
            .clone()
            .flat_map(move |z| across.clone().map(move |x| (x, z)));
        (-i32::from(self.down)..=i32::from(self.up))
            .flat_map(move |y| columns.clone().map(move |(x, z)| [x, y, z]))
            .filter_map(move |[x, y, z]| {
                let near = BlockPos::new(
                    at.x.checked_add(x)?,
                    at.y.checked_add(y)?,
                    at.z.checked_add(z)?,
                );
                (near != at && near.is_in_world()).then_some(near)
            })
    }
}

/// What a test reads of the world.
#[derive(Clone, Copy)]
pub(crate) struct Around<'a> {
    pub world: &'a VoxelWorld,
    pub registry: &'a BlockRegistry,
    /// The open sky, as the last tick left it.
    pub sky: &'a ServerSky,
    /// The boxes of the players blocks feel.
    pub bodies: &'a [Aabb],
    pub now: u32,
}

impl Around<'_> {
    /// Whether `at_least` of the cells `cells` hold one of `blocks` whose values are those of
    /// `when`, a fluid being the block it is. A chunk not loaded is named only when what is known
    /// does not settle it.
    fn hold(
        self,
        cells: impl Iterator<Item = BlockPos>,
        blocks: &Types,
        when: &BTreeMap<String, Condition>,
        at_least: usize,
    ) -> Said {
        let registry = self.registry;
        let is_one = |id: BlockId| {
            let Some(block) = registry.block_type(id).filter(|&one| blocks.hold(one)) else {
                return false;
            };
            when.iter().all(|(property, accepted)| {
                registry
                    .property_id(block, property)
                    .and_then(|property| registry.value_name(id, property))
                    .is_some_and(|value| accepted.0.iter().any(|one| one == value))
            })
        };
        let (mut holding, mut unknown) = (0, 0);
        let mut missing = None;
        for at in cells {
            let (Some(cell), Some(fluid)) = (self.world.cell(at), self.world.fluid(at)) else {
                unknown += 1;
                missing = missing.or(Some(at.chunk()));
                continue;
            };
            let second = cell.is_mixed().then_some(cell.second);
            let fluid = Some(fluid).filter(|&fluid| fluid != BlockId::AIR);
            let mut held = [Some(cell.first), second, fluid].into_iter().flatten();
            holding += usize::from(held.any(is_one));
            if holding >= at_least {
                return Ok(true);
            }
        }
        match missing {
            Some(chunk) if holding + unknown >= at_least => Err(chunk),
            _ => Ok(false),
        }
    }
}

/// What answers an event.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Judged {
    /// No rule does, or the block is gone.
    Nothing,
    /// It is known once this chunk is loaded.
    Waits(ChunkPos),
    Runs(Run),
}

/// What a rule does.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Run {
    /// The cell of the block, or of its first part.
    pub at: BlockPos,
    /// What is there, and what it becomes when it changes.
    pub from: BlockId,
    pub to: Option<BlockId>,
    /// The cells told something, and the event it is for each.
    pub tells: Vec<(BlockPos, Event)>,
}

/// The first part of the block whose part `id` stands at `pos`, and its cell: `pos` itself for a block
/// of one cell. Whether it is there is the caller's to look.
fn first_part(registry: &BlockRegistry, id: BlockId, pos: BlockPos) -> (BlockPos, BlockId) {
    match registry.as_part(id, 0) {
        // The parts' order puts the first one first.
        Some(first) if first != registry.canonical(id) => {
            registry.other_parts(id, pos).next().unwrap_or((pos, id))
        }
        _ => (pos, id),
    }
}

/// `event` of the block `id` at `pos`, as its first part has it: a block is told once of what happens
/// to two of its cells. One whose first part is in a chunk not loaded has it where it is, and is
/// judged once that chunk comes.
fn whole(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    id: BlockId,
    pos: BlockPos,
    event: Event,
) -> (BlockPos, Event) {
    let (at, first) = first_part(registry, id, pos);
    if world.cell(at).is_none() {
        return (pos, event);
    }
    match event {
        Event::After(_) => (at, Event::After(first)),
        _ => (at, event),
    }
}

/// What a test says: `Err` when only this chunk, not loaded, would tell.
type Said = Result<bool, ChunkPos>;

/// Some block types, by bit: a tag of many blocks weighs what one block does, however many tests name
/// it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
struct Types(Vec<u64>);

impl Types {
    fn of(blocks: impl Iterator<Item = BlockType>) -> Self {
        let mut all = Self::default();
        for BlockType(block) in blocks {
            let word = usize::from(block) / 64;
            if all.0.len() <= word {
                all.0.resize(word + 1, 0);
            }
            if let Some(word) = all.0.get_mut(word) {
                *word |= 1 << (block % 64);
            }
        }
        all
    }

    /// Those of `other` too.
    fn join(&mut self, other: &Self) {
        if self.0.len() < other.0.len() {
            self.0.resize(other.0.len(), 0);
        }
        for (word, more) in self.0.iter_mut().zip(&other.0) {
            *word |= more;
        }
    }

    fn hold(&self, BlockType(block): BlockType) -> bool {
        let word = self.0.get(usize::from(block) / 64);
        word.is_some_and(|word| word & (1 << (block % 64)) != 0)
    }
}

/// What the names of a test stand for: each tag looked for once.
struct Names<'a> {
    registry: &'a BlockRegistry,
    /// By name, with the `#`.
    tags: BTreeMap<String, Types>,
}

impl<'a> Names<'a> {
    fn new(content: &Responds, registry: &'a BlockRegistry) -> Self {
        let tags = content.tags.names().map(|tag| {
            let name = format!("#{tag}");
            let blocks = content.tags.blocks(&name);
            let types = Types::of(blocks.filter_map(|block| registry.type_of(block)));
            (name, types)
        });
        Self {
            registry,
            tags: tags.collect(),
        }
    }

    /// The types of `names`; one the registry lacks is none.
    fn types(&self, names: &[String]) -> Types {
        let blocks = names.iter().filter_map(|name| self.registry.type_of(name));
        let mut types = Types::of(blocks);
        for tag in names.iter().filter_map(|name| self.tags.get(name)) {
            types.join(tag);
        }
        types
    }
}

/// The number of `word` in `words`, where it is put if it is not there.
fn number(words: &mut Vec<String>, word: &str) -> Option<u16> {
    let at = words.iter().position(|known| known == word);
    let at = at.unwrap_or_else(|| {
        words.push(word.to_owned());
        words.len() - 1
    });
    u16::try_from(at).ok()
}

impl ResponseRules {
    /// The rules of `content` on `registry`'s ids. A type or a state the registry lacks answers
    /// nothing, and nothing is turned into a block it lacks.
    #[must_use]
    pub fn new(content: &Responds, registry: &BlockRegistry) -> Self {
        let mut index: BTreeMap<BlockType, (u16, &TypeResponses)> = BTreeMap::new();
        for (name, responses) in &content.types {
            if let (Some(block), Ok(at)) = (registry.type_of(name), u16::try_from(index.len())) {
                index.insert(block, (at, responses));
            }
        }
        if index.is_empty() {
            return Self::default();
        }
        let mut states: BTreeMap<BlockType, Vec<BlockId>> = BTreeMap::new();
        for id in registry.ids() {
            if let Some(block) = registry.block_type(id) {
                states.entry(block).or_default().push(id);
            }
        }
        let names = Names::new(content, registry);
        // The words listened to first: what no one listens to needs no number.
        let mut words = Vec::new();
        let events = index
            .values()
            .flat_map(|(_, responses)| &responses.rules)
            .flat_map(|rule| &rule.on);
        for event in events {
            if let ResponseEvent::Told { word, .. } = event {
                number(&mut words, word);
            }
        }
        let mut types: Vec<Option<Answers>> = vec![None; index.len()];
        for (&block, &(at, responses)) in &index {
            let own = states.get(&block).map_or(&[][..], Vec::as_slice);
            let mut draws = 0;
            let rules: Vec<Rule> = responses
                .rules
                .iter()
                .map(|rule| Rule::new(rule, own, &names, &mut words, &mut draws))
                .collect();
            let mut first = vec![true; responses.turns.len()];
            for &id in own {
                let part = registry.as_part(id, 0);
                if let Some(state) = registry.state_index(id)
                    && let Some(first) = first.get_mut(usize::from(state))
                {
                    *first = part.is_none_or(|part| part == registry.canonical(id));
                }
            }
            let answers = Answers {
                turns: responses.turns.clone(),
                first,
                steps: rules.iter().any(Rule::answers_steps),
                rules,
            };
            if let Some(slot) = types.get_mut(usize::from(at)) {
                *slot = Some(answers);
            }
        }
        let types: Vec<Answers> = types.into_iter().flatten().collect();
        let of = registry
            .ids()
            .map(|id| {
                let &(at, _) = index.get(&registry.block_type(id)?)?;
                Some((at, registry.state_index(id)?))
            })
            .collect();
        Self {
            of,
            steps: types.iter().any(|answers| answers.steps),
            types,
            words,
        }
    }

    /// Whether no block answers anything.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.types.is_empty()
    }

    /// Whether `block` answers something, in this state or another.
    fn has(&self, block: BlockId) -> bool {
        self.of
            .get(usize::from(block.0))
            .is_some_and(Option::is_some)
    }

    /// Whether some block answers a player's steps.
    fn answers_steps(&self) -> bool {
        self.steps
    }

    /// Whether `cell` holds a block that answers a player's steps, in this state or another: what a
    /// player touches is followed whatever its rules make of it.
    fn feels(&self, cell: Cell) -> bool {
        if cell.is_mixed() {
            return false;
        }
        let of = self.of.get(usize::from(cell.first.0)).copied().flatten();
        of.and_then(|(at, _)| self.types.get(usize::from(at)))
            .is_some_and(|answers| answers.steps)
    }

    /// The rules `block` answers with in its state, in order, and how it is turned.
    fn rules_of(&self, block: BlockId) -> Option<(CellTurn, impl Iterator<Item = &Rule>)> {
        let (at, state) = self.of.get(usize::from(block.0)).copied()??;
        let answers = self.types.get(usize::from(at))?;
        let state = usize::from(state);
        let turn = answers.turns.get(state).copied()?;
        let answering = move |rule: &&Rule| rule.states.get(state).copied().unwrap_or(false);
        Some((turn, answers.rules.iter().filter(answering)))
    }

    /// Whether `cell` holds a block with a rule for `event`, whatever its test says. Two blocks in
    /// one cell answer nothing. A word is heard by a block that listens to it in some state: which
    /// one it is in is known when the word is judged, after what else the tick makes of it.
    pub(crate) fn hears(&self, cell: Cell, event: Event) -> bool {
        if cell.is_mixed() {
            return false;
        }
        if let Event::Told { word, .. } = event {
            let of = self.of.get(usize::from(cell.first.0)).copied().flatten();
            let answers = of.and_then(|(at, _)| self.types.get(usize::from(at)));
            return answers
                .is_some_and(|answers| answers.rules.iter().any(|rule| rule.listens_to(word)));
        }
        self.rules_of(cell.first)
            .is_some_and(|(turn, mut rules)| rules.any(|rule| rule.answers(event, turn)))
    }

    /// What it costs of the tick's budget to judge `event` of `block`, whichever rule runs: the more,
    /// the further its rules look.
    fn cost(&self, block: BlockId, event: Event) -> usize {
        let reads = self.rules_of(block).map_or(0, |(turn, rules)| {
            rules
                .filter(|rule| rule.answers(event, turn))
                .map(|rule| rule.reads)
                .sum()
        });
        1 + reads / CELLS_AN_EVENT
    }

    /// The ticks `block` waits in its state before [`Event::After`]; `None`: it waits for nothing,
    /// or its first part waits for it. Each on its own, two parts that came at different ticks would
    /// tell the time twice.
    #[must_use]
    pub fn waits(&self, block: BlockId) -> Option<u32> {
        let (_, rules) = self.rules_of(block).filter(|_| self.is_first(block))?;
        rules.flat_map(|rule| &rule.on).find_map(|on| match on {
            On::After(ticks) => Some(*ticks),
            _ => None,
        })
    }

    /// Whether `block` is the first part of its block, or all of it.
    fn is_first(&self, block: BlockId) -> bool {
        let of = self.of.get(usize::from(block.0)).copied().flatten();
        of.and_then(|(at, state)| {
            let answers = self.types.get(usize::from(at))?;
            answers.first.get(usize::from(state)).copied()
        })
        .unwrap_or(false)
    }

    /// The cells of a chunk that answer [`Event::Loaded`]: for a block of several, its first. Off the
    /// tick; a chunk whose palette holds no such state costs no cell read. No more than one past what
    /// a chunk may have waiting: enough for the operator to be told.
    #[must_use]
    pub fn scan(&self, blocks: &ChunkStorage, parts: Option<&ChunkStorage>) -> Vec<LocalPos> {
        let hears = |id: BlockId| self.is_first(id) && self.hears(Cell::single(id), Event::Loaded);
        if self.is_empty() || !blocks.may_hold(hears) {
            return Vec::new();
        }
        LocalPos::all()
            .filter(|&at| {
                hears(blocks.get(at)) && parts.is_none_or(|parts| parts.get(at) == BlockId::AIR)
            })
            .take(MAX_QUEUED_RESPONSES_PER_CHUNK + 1)
            .collect()
    }

    /// Which rule answers `event` at `pos`, and what it does: the first whose states, event and
    /// test are met. One whose test needs a chunk not loaded settles nothing before it is there,
    /// since the rules after it would run in its place; nor does a block one of whose parts is in
    /// such a chunk.
    pub(crate) fn judge(&self, around: Around<'_>, pos: BlockPos, event: Event) -> Judged {
        let Around {
            world, registry, ..
        } = around;
        let cell = world.cell(pos).filter(|cell| !cell.is_mixed());
        let Some(here) = cell.map(|cell| cell.first) else {
            return Judged::Nothing;
        };
        let is =
            |one: BlockId, other: BlockId| registry.canonical(one) == registry.canonical(other);
        if matches!(event, Event::After(state) if !is(state, here)) {
            return Judged::Nothing;
        }
        let (at, first) = first_part(registry, here, pos);
        let mut cells = vec![at];
        let mut from = here;
        for (part, state) in std::iter::once((at, first)).chain(registry.other_parts(first, at)) {
            match world.cell(part) {
                None if part.is_in_world() => return Judged::Waits(part.chunk()),
                // A part is missing: the others are on their way out (`updates::support_of`).
                None => return Judged::Nothing,
                Some(cell) if cell.is_mixed() || !is(cell.first, state) => return Judged::Nothing,
                Some(cell) if part == at => from = cell.first,
                Some(_) => cells.push(part),
            }
        }
        let Some((turn, rules)) = self.rules_of(from) else {
            return Judged::Nothing;
        };
        for rule in rules.filter(|rule| rule.answers(event, turn)) {
            let met = rule
                .test
                .as_ref()
                .map_or(Ok(true), |test| test.said(around, &cells, turn));
            match met {
                Ok(false) => {}
                Err(chunk) => return Judged::Waits(chunk),
                Ok(true) => {
                    let state = around.registry.state_index(from).map(usize::from);
                    let to = state.and_then(|state| rule.becomes.get(state)).copied();
                    return Judged::Runs(Run {
                        at,
                        from,
                        to: to.filter(|&to| !is(to, from)),
                        tells: rule.told(&cells, turn),
                    });
                }
            }
        }
        Judged::Nothing
    }
}

impl Rule {
    /// `rule` for a type whose states are `own`; `draws`: those of its type's rules before it.
    fn new(
        rule: &game_content::ResponseRule,
        own: &[BlockId],
        names: &Names<'_>,
        words: &mut Vec<String>,
        draws: &mut u32,
    ) -> Self {
        let registry = names.registry;
        let on = rule.on.iter().filter_map(|event| {
            Some(match event {
                ResponseEvent::Beside { sides } => On::Beside(Sides::of(sides)),
                ResponseEvent::Told { word, from } => On::Told {
                    word: number(words, word)?,
                    from: Sides::of(from),
                },
                ResponseEvent::After { ms } => On::After(ticks(*ms)),
                ResponseEvent::Pressed => On::Just(Event::Pressed),
                ResponseEvent::Changed => On::Just(Event::Changed),
                ResponseEvent::FluidChanged => On::Just(Event::FluidChanged),
                ResponseEvent::Loaded => On::Just(Event::Loaded),
                ResponseEvent::SteppedOn => On::Just(Event::SteppedOn),
                ResponseEvent::SteppedOff => On::Just(Event::SteppedOff),
                ResponseEvent::Entered => On::Just(Event::Entered),
                ResponseEvent::Left => On::Just(Event::Left),
            })
        });
        let on = on.collect();
        // The state of its type with this index; a state it lacks stays as it is.
        let by_index: BTreeMap<usize, BlockId> = own
            .iter()
            .rev()
            .filter_map(|&id| Some((usize::from(registry.state_index(id)?), id)))
            .collect();
        let becomes = match &rule.change {
            ResponseChange::Stays => Vec::new(),
            ResponseChange::State(next) => (0..next.len())
                .zip(next)
                .map(|(state, next)| {
                    let known = by_index.get(next).or_else(|| by_index.get(&state));
                    known.copied().unwrap_or(BlockId::AIR)
                })
                .collect(),
            ResponseChange::Into { block, keeps } => {
                let into = |id: BlockId| {
                    let block = registry.type_of(block)?;
                    if *keeps {
                        registry.like(id, block)
                    } else {
                        registry.default_state(block)
                    }
                };
                (0..rule.states.len())
                    .map(|state| {
                        let own = by_index.get(&state).copied().unwrap_or(BlockId::AIR);
                        into(own).unwrap_or(own)
                    })
                    .collect()
            }
        };
        Self {
            on,
            states: rule.states.clone(),
            test: rule.test.as_ref().map(|test| Test::new(test, names, draws)),
            reads: rule.test.as_ref().map_or(0, ResponseTest::reads),
            becomes,
            tells: rule
                .tells
                .iter()
                .filter_map(|(word, sides)| {
                    let at = words.iter().position(|known| known == word)?;
                    Some((u16::try_from(at).ok()?, Sides::of(sides)))
                })
                .collect(),
        }
    }

    /// Whether it names `word`, whoever says it.
    fn listens_to(&self, word: u16) -> bool {
        let mut on = self.on.iter();
        on.any(|on| matches!(on, On::Told { word: known, .. } if *known == word))
    }

    /// Whether it names something a player's body does.
    fn answers_steps(&self) -> bool {
        self.on.iter().any(|on| {
            matches!(
                on,
                On::Just(Event::SteppedOn | Event::SteppedOff | Event::Entered | Event::Left)
            )
        })
    }

    /// Whether it names `event`, for a block turned by `turn`.
    fn answers(&self, event: Event, turn: CellTurn) -> bool {
        self.on.iter().any(|on| match (*on, event) {
            (On::Beside(sides), Event::Beside(side)) => sides.turned(turn).any(|one| one == side),
            (
                On::Told { word, from },
                Event::Told {
                    word: told,
                    from: side,
                },
            ) => word == told && from.turned(turn).any(|one| one == side),
            (On::After(_), Event::After(_)) => true,
            (On::Just(one), event) => one == event,
            _ => false,
        })
    }

    /// What a block in `cells` tells: the cells of the world across its sides, each from the side it
    /// is told from.
    fn told(&self, cells: &[BlockPos], turn: CellTurn) -> Vec<(BlockPos, Event)> {
        self.tells
            .iter()
            .flat_map(|&(word, sides)| {
                across(cells, sides, turn).map(move |(at, side)| {
                    let from = side.opposite();
                    (at, Event::Told { word, from })
                })
            })
            .collect()
    }
}

/// The cells of the world across `sides` of a block that fills `cells`, turned by `turn`, each with
/// that side: none of its own, and none past the world's edge, where there is no block, not even air.
fn across(
    cells: &[BlockPos],
    sides: Sides,
    turn: CellTurn,
) -> impl Iterator<Item = (BlockPos, Face)> {
    cells
        .iter()
        .flat_map(move |&cell| {
            sides
                .turned(turn)
                .map(move |side| (side.neighbor(cell), side))
        })
        .filter(move |(at, _)| at.is_in_world() && !cells.contains(at))
}

impl Test {
    fn new(test: &ResponseTest, names: &Names<'_>, draws: &mut u32) -> Self {
        let each = |tests: &[ResponseTest], draws: &mut u32| -> Vec<Self> {
            let tests = tests.iter();
            tests.map(|test| Self::new(test, names, draws)).collect()
        };
        match test {
            ResponseTest::Beside {
                blocks,
                when,
                sides,
                at_least,
            } => Self::Beside {
                blocks: names.types(blocks),
                when: when.clone(),
                sides: Sides::of(sides),
                at_least: at_least.unwrap_or(1).into(),
            },
            ResponseTest::Near {
                blocks,
                when,
                within,
                up,
                down,
                at_least,
            } => Self::Near {
                blocks: names.types(blocks),
                when: when.clone(),
                reach: Reach {
                    within: *within,
                    up: *up,
                    down: *down,
                },
                at_least: at_least.unwrap_or(1).into(),
            },
            ResponseTest::SkyOpen => Self::SkyOpen,
            ResponseTest::Filled { by } => Self::Filled((!by.is_empty()).then(|| names.types(by))),
            ResponseTest::Occupied => Self::Occupied,
            ResponseTest::Chance { percent } => {
                let draw = *draws;
                *draws = draws.saturating_add(1);
                Self::Chance {
                    percent: *percent,
                    draw,
                }
            }
            ResponseTest::All(tests) => Self::All(each(tests, draws)),
            ResponseTest::Any(tests) => Self::Any(each(tests, draws)),
            ResponseTest::Not(test) => Self::Not(Box::new(Self::new(test, names, draws))),
        }
    }

    /// What it says for a block that fills `cells`, its first part's before the others, turned by
    /// `turn`. A chunk not loaded is named only when what is known does not settle it.
    fn said(&self, around: Around<'_>, cells: &[BlockPos], turn: CellTurn) -> Said {
        match self {
            Self::Beside {
                blocks,
                when,
                sides,
                at_least,
            } => {
                let touching = across(cells, *sides, turn).map(|(at, _)| at);
                around.hold(touching, blocks, when, *at_least)
            }
            Self::Near {
                blocks,
                when,
                reach,
                at_least,
            } => {
                let at = cells.first().into_iter();
                let near = at.flat_map(|&at| reach.around(at));
                let near = near.filter(|at| !cells.contains(at));
                around.hold(near, blocks, when, *at_least)
            }
            Self::SkyOpen => {
                // What is above the highest of its cells in each column it stands in.
                let mut tops = cells.iter().filter(|&&at| {
                    let over =
                        |&other: &BlockPos| (other.x, other.z) == (at.x, at.z) && other.y > at.y;
                    !cells.iter().any(over)
                });
                // The cells of the block are loaded (`ResponseRules::judge`).
                Ok(tops.all(|&at| {
                    let sees = around.sky.sees(around.world, around.registry, at);
                    sees.unwrap_or(false)
                }))
            }
            Self::Filled(fluids) => {
                // The cells of the block are loaded (`ResponseRules::judge`).
                let mut held = cells.iter().filter_map(|&at| around.world.fluid(at));
                Ok(held.any(|held| {
                    let one = |fluids: &Types| {
                        let block = around.registry.block_type(held);
                        block.is_some_and(|block| fluids.hold(block))
                    };
                    held != BlockId::AIR && fluids.as_ref().is_none_or(one)
                }))
            }
            Self::Occupied => Ok(around.bodies.iter().any(|&body| {
                let mut cells = cells.iter();
                cells.any(|&at| bodies::touches(around.world, around.registry, body, at).any())
            })),
            Self::Chance {
                percent,
                draw: which,
            } => {
                // Thousandths, as a fall's. An odd factor spreads the draws of one tick over all.
                let now = around.now ^ which.wrapping_mul(0x85EB_CA6B);
                let drawn = cells.first().map(|&at| draw(at, now));
                Ok(drawn.is_some_and(|drawn| drawn < u16::from(*percent) * 10))
            }
            // One that says no settles `all`, one that says yes `any`, whatever is not known.
            Self::All(tests) => settle(tests, false, around, cells, turn),
            Self::Any(tests) => settle(tests, true, around, cells, turn),
            Self::Not(test) => test.said(around, cells, turn).map(|said| !said),
        }
    }
}

/// `settling` as soon as one of `tests` says so; else the first chunk one of them needs; else its
/// contrary.
fn settle(
    tests: &[Test],
    settling: bool,
    around: Around<'_>,
    cells: &[BlockPos],
    turn: CellTurn,
) -> Said {
    let mut unknown = None;
    for test in tests {
        match test.said(around, cells, turn) {
            Ok(said) if said == settling => return Ok(settling),
            Ok(_) => {}
            Err(chunk) => unknown = unknown.or(Some(chunk)),
        }
    }
    unknown.map_or(Ok(!settling), Err)
}

#[cfg(test)]
mod tests;
