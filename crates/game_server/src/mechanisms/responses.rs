//! Blocks that answer what happens to them (ADR 0058): the content's `responds` rules on
//! the world's ids ([`ResponseRules`]), and the pure [`ResponseRules::judge`] of one event: which
//! rule answers it, what its block becomes and who is told what. The frame makes it
//! (`edit::frame`), from a queue of events ([`updates`]), the players' steps among them ([`bodies`]).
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
use std::sync::Arc;

use bevy::prelude::Resource;
use game_content::blocks::{
    BodyDeed, Responds, ResponseBodies, ResponseChange, ResponseEvent, ResponseTest, TypeResponses,
};
use game_protocol::{EffectName, PlayerId, SoundName};
use game_sim::VoxelWorld;
use game_voxel::{
    Aabb, BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, ChunkStorage, Face, LocalPos,
    SUB_BLOCK_UNITS, SubBlockPos, registry::BlockType, shape::CellTurn,
};

use super::around::{Around, Names, Sides, Standing, Test, across, first_part, standing};
use super::scheduled::ticks;

pub(crate) mod bodies;
pub(crate) mod updates;

pub(crate) use bodies::touches;
pub use updates::{MAX_QUEUED_RESPONSES_PER_CHUNK, ResponseLimits, ResponseUpdates};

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
/// The most things the blocks' rules do to players between two ticks of their gauges: past them, the
/// next ones are not done.
const MAX_STRUCK: usize = 4096;

/// What the blocks' rules did to players, in order, until their gauges and statuses take it.
#[derive(Resource, Default, Debug)]
pub(crate) struct BodiesStruck(Vec<(PlayerId, BodyDeed)>);

impl BodiesStruck {
    pub fn add(&mut self, player: PlayerId, does: BodyDeed) {
        if self.0.len() < MAX_STRUCK {
            self.0.push((player, does));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn take(&mut self) -> Vec<(PlayerId, BodyDeed)> {
        std::mem::take(&mut self.0)
    }
}

/// What happened to a block. Sides are the world's.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Event {
    Pressed,
    Changed,
    /// The fluid of its cell alone changed.
    FluidChanged,
    /// The cell across this side changed.
    Beside(Face),
    /// How strong a signal the cell across this side carries changed.
    SignalBeside(Face),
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
    /// A signal it reads this way came or went ([`super::signals`]).
    Signal(u8),
    /// One came, which it answers this way even if it went since.
    Pulse(u8),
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
    /// Whether some rule answers how strong a signal is beside it.
    strengths: bool,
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
    /// The effects of particles it starts, and the sounds.
    particles: Vec<EffectName>,
    sounds: Vec<SoundName>,
    /// What it has the block give, each a table of the packs or, without one, what its file says.
    drops: Vec<Option<Arc<str>>>,
    /// What it does to the players near.
    bodies: Vec<ResponseBodies>,
}

/// An event a rule names, its sides the block's own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum On {
    Beside(Sides),
    SignalBeside(Sides),
    Told {
        word: u16,
        from: Sides,
    },
    /// So many ticks in the same state.
    After(u32),
    /// Any of the others.
    Just(Event),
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
    /// The effects of particles that start in the block, and the sounds.
    pub particles: Vec<EffectName>,
    pub sounds: Vec<SoundName>,
    /// What the block gives, each a table of the packs or, without one, what its file says.
    pub drops: Vec<Option<Arc<str>>>,
    /// What is done to the bodies felt ([`Around::bodies`]), each by its place there.
    pub struck: Vec<(usize, BodyDeed)>,
}

/// `event` of the block `id` at `pos`, as its first part has it: a block is told once of what happens
/// to two of its cells. One whose first part is in a chunk not loaded has it where it is, and is
/// judged once that chunk comes.
pub(crate) fn whole(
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

/// The cell `at` and all that is up to `within` blocks from its sides.
fn reach(at: BlockPos, within: u8) -> Aabb {
    let Aabb { min, max } = Aabb::block(at);
    let far = i32::from(within) * SUB_BLOCK_UNITS;
    Aabb {
        min: SubBlockPos::new(
            min.x.saturating_sub(far),
            min.y.saturating_sub(far),
            min.z.saturating_sub(far),
        ),
        max: SubBlockPos::new(
            max.x.saturating_add(far),
            max.y.saturating_add(far),
            max.z.saturating_add(far),
        ),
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
        let names = Names::new(&content.tags, registry);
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
            strengths: (types.iter().flat_map(|answers| &answers.rules))
                .any(Rule::answers_strengths),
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
    pub(crate) fn has(&self, block: BlockId) -> bool {
        self.of
            .get(usize::from(block.0))
            .is_some_and(Option::is_some)
    }

    /// Whether some block answers a player's steps.
    pub(crate) fn answers_steps(&self) -> bool {
        self.steps
    }

    /// Whether some block answers how strong a signal is beside it.
    pub(crate) fn answers_strengths(&self) -> bool {
        self.strengths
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
    pub(crate) fn cost(&self, block: BlockId, event: Event) -> usize {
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
        let block = match standing(world, registry, here, pos) {
            Err(chunk) => return Judged::Waits(chunk),
            Ok(None) => return Judged::Nothing,
            Ok(Some(block)) => block,
        };
        let Standing {
            at,
            state: from,
            cells,
        } = block;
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
                        particles: rule.particles.clone(),
                        sounds: rule.sounds.clone(),
                        drops: rule.drops.clone(),
                        struck: rule.struck(around, &cells),
                    });
                }
            }
        }
        Judged::Nothing
    }
}

/// What the rules of a block make of an event, for whoever asks why.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Explained {
    /// The place in the file of the rule that answers, from 0.
    pub answers: Option<u16>,
    /// Those before it that name the event and answer in this state, but whose test is not met.
    pub unmet: Vec<u16>,
}

impl ResponseRules {
    /// Which rule [`Self::judge`] has answer `event` at `pos`, and which did not before it. As dear as
    /// judging it: only for a block somebody watches.
    pub(crate) fn explain(&self, around: Around<'_>, pos: BlockPos, event: Event) -> Explained {
        let mut explained = Explained::default();
        let here = around.world.cell(pos).filter(|cell| !cell.is_mixed());
        // As in `judge`: it left the state whose time is over.
        let canonical = |id| around.registry.canonical(id);
        if let (Event::After(state), Some(here)) = (event, here)
            && canonical(state) != canonical(here.first)
        {
            return explained;
        }
        let block = here.map(|here| standing(around.world, around.registry, here.first, pos));
        let Some(Ok(Some(block))) = block else {
            return explained;
        };
        let of = self.of.get(usize::from(block.state.0)).copied().flatten();
        let Some((answers, state)) =
            of.and_then(|(at, state)| Some((self.types.get(usize::from(at))?, usize::from(state))))
        else {
            return explained;
        };
        let Some(&turn) = answers.turns.get(state) else {
            return explained;
        };
        for (place, rule) in (0..).zip(&answers.rules) {
            let named = rule.states.get(state).copied().unwrap_or(false);
            if !named || !rule.answers(event, turn) {
                continue;
            }
            let said = rule.test.as_ref();
            match said.map_or(Ok(true), |test| test.said(around, &block.cells, turn)) {
                Ok(true) => {
                    explained.answers = Some(place);
                    break;
                }
                Ok(false) => explained.unmet.push(place),
                // The chunk it waits for would tell.
                Err(_) => break,
            }
        }
        explained
    }

    /// The word of this number.
    pub(crate) fn word(&self, word: u16) -> Option<&str> {
        self.words.get(usize::from(word)).map(String::as_str)
    }
}

impl Rule {
    /// `rule` for a type whose states are `own`; `draws`: those of its type's rules before it.
    fn new(
        rule: &game_content::blocks::ResponseRule,
        own: &[BlockId],
        names: &Names<'_>,
        words: &mut Vec<String>,
        draws: &mut u32,
    ) -> Self {
        let registry = names.registry;
        let on = rule.on.iter().filter_map(|event| {
            Some(match event {
                ResponseEvent::Beside { sides } => On::Beside(Sides::of(sides)),
                ResponseEvent::SignalBeside { sides } => On::SignalBeside(Sides::of(sides)),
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
            // Their form was checked with the pack.
            particles: (rule.particles.iter())
                .filter_map(|effect| EffectName::new(effect))
                .collect(),
            sounds: (rule.sounds.iter())
                .filter_map(|sound| SoundName::new(sound))
                .collect(),
            drops: (rule.drops.iter())
                .map(|table| table.as_deref().map(Arc::from))
                .collect(),
            bodies: rule.bodies.clone(),
        }
    }

    /// What it does to each of the bodies felt, for a block in `cells`.
    fn struck(&self, around: Around<'_>, cells: &[BlockPos]) -> Vec<(usize, BodyDeed)> {
        let mut struck = Vec::new();
        if self.bodies.is_empty() {
            return struck;
        }
        for (number, &body) in around.bodies.iter().enumerate() {
            for ResponseBodies { within, does } in &self.bodies {
                let reaches = cells.iter().any(|&at| match within {
                    0 => touches(around.world, around.registry, body, at).any(),
                    _ => reach(at, *within).overlaps(body),
                });
                if reaches {
                    struck.push((number, does.clone()));
                }
            }
        }
        struck
    }

    /// Whether it names `word`, whoever says it.
    fn listens_to(&self, word: u16) -> bool {
        let mut on = self.on.iter();
        on.any(|on| matches!(on, On::Told { word: known, .. } if *known == word))
    }

    /// Whether it names how strong a signal is beside its block.
    fn answers_strengths(&self) -> bool {
        self.on.iter().any(|on| matches!(on, On::SignalBeside(_)))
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
            (On::Beside(sides), Event::Beside(side))
            | (On::SignalBeside(sides), Event::SignalBeside(side)) => {
                sides.turned(turn).any(|one| one == side)
            }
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

#[cfg(test)]
mod tests;
