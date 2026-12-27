//! What the tests of a block read of the world around it: those of its `responds` rules (ADR 0058)
//! and of its `timed` (ADR 0053), on the world's ids. A test is pure and its cost
//! is known when the pack loads; one that needs a chunk not loaded names it instead of guessing
//! ([`Said`]).

use std::collections::BTreeMap;

use game_content::blocks::{Condition, LocalFace, NamedTags, ResponseTest};
use game_sim::VoxelWorld;
use game_voxel::{
    Aabb, BlockId, BlockPos, BlockRegistry, ChunkPos, Face, registry::BlockType, shape::CellTurn,
};

use super::falls::draw;
use super::responses::touches;

/// The chunks of the cells from `low` to `high`.
pub(crate) fn chunks_of((low, high): (BlockPos, BlockPos)) -> impl Iterator<Item = ChunkPos> {
    let (low, high) = (low.chunk(), high.chunk());
    (low.x..=high.x).flat_map(move |x| {
        (low.y..=high.y).flat_map(move |y| (low.z..=high.z).map(move |z| ChunkPos::new(x, y, z)))
    })
}

/// Whether the sky is open over a cell: what the world knows of the chunks above, loaded or not.
pub(crate) trait OpenSky {
    /// Whether nothing above `pos`, in its chunk of `world` or in those above, stops the sky's fall.
    /// `None`: its chunk is not loaded.
    fn sees(&self, world: &VoxelWorld, registry: &BlockRegistry, pos: BlockPos) -> Option<bool>;
}

/// What a test reads of the world.
#[derive(Clone, Copy)]
pub(crate) struct Around<'a> {
    pub world: &'a VoxelWorld,
    pub registry: &'a BlockRegistry,
    /// The open sky, as the last tick left it.
    pub sky: &'a dyn OpenSky,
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

/// What a test says: `Err` when only this chunk, not loaded, would tell.
pub(crate) type Said = Result<bool, ChunkPos>;

/// A test of the content's (`responds`, `timed`) on the world's ids.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Test {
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

/// What some tests read of the world: a change of anything else changes nothing of what they say.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Looks {
    /// How far from the first cell of their block they read cells, at most, along any axis. `None`:
    /// they read none.
    pub around: Option<u8>,
    /// The blocks and the fluids they look for there. One that asks for any fluid names none.
    pub blocks: Types,
    /// Whether they look at the open sky, and then how far from the first cell of their block the one
    /// they look from may be, along any axis.
    pub up: Option<u8>,
}

/// Some of a block's own sides, by bit ([`Face`]'s order).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Sides(u8);

impl Sides {
    /// `sides`, or every side when none is named.
    pub(crate) fn of(sides: &[LocalFace]) -> Self {
        if sides.is_empty() {
            return Self(0b11_1111);
        }
        let bits = sides.iter().map(|side| 1_u8 << side.face() as u8);
        Self(bits.fold(0, |sides, side| sides | side))
    }

    /// The world's sides they are on a block turned by `turn`.
    pub(crate) fn turned(self, turn: CellTurn) -> impl Iterator<Item = Face> {
        Face::ALL
            .into_iter()
            .filter(move |&side| self.0 & (1 << side as u8) != 0)
            .map(move |side| turn.face(side))
    }
}

/// How far a `near` looks: across, above and below.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Reach {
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

/// Some block types, by bit: a tag of many blocks weighs what one block does, however many tests name
/// it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Types(Vec<u64>);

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
    pub(crate) fn join(&mut self, other: &Self) {
        if self.0.len() < other.0.len() {
            self.0.resize(other.0.len(), 0);
        }
        for (word, more) in self.0.iter_mut().zip(&other.0) {
            *word |= more;
        }
    }

    pub(crate) fn hold(&self, BlockType(block): BlockType) -> bool {
        let word = self.0.get(usize::from(block) / 64);
        word.is_some_and(|word| word & (1 << (block % 64)) != 0)
    }
}

/// What the names of a test stand for: each tag looked for once.
pub(crate) struct Names<'a> {
    pub(crate) registry: &'a BlockRegistry,
    /// By name, with the `#`.
    tags: BTreeMap<String, Types>,
}

impl<'a> Names<'a> {
    pub(crate) fn new(tags: &NamedTags, registry: &'a BlockRegistry) -> Self {
        let tags = tags.names().map(|tag| {
            let name = format!("#{tag}");
            let blocks = tags.blocks(&name);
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

/// The first part of the block whose part `id` stands at `pos`, and its cell: `pos` itself for a block
/// of one cell. Whether it is there is the caller's to look.
pub(crate) fn first_part(
    registry: &BlockRegistry,
    id: BlockId,
    pos: BlockPos,
) -> (BlockPos, BlockId) {
    match registry.as_part(id, 0) {
        // The parts' order puts the first one first.
        Some(first) if first != registry.canonical(id) => {
            registry.other_parts(id, pos).next().unwrap_or((pos, id))
        }
        _ => (pos, id),
    }
}

/// A block that stands whole.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Standing {
    /// The cell of the block, or of its first part, and what is there.
    pub at: BlockPos,
    pub state: BlockId,
    /// Its cells, that one first.
    pub cells: Vec<BlockPos>,
}

/// The block whose part `here` stands at `pos`. `None`: a part of it is missing, so the others are on
/// their way out (`updates::support_of`). `Err`: a part is in this chunk, not loaded.
pub(crate) fn standing(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    here: BlockId,
    pos: BlockPos,
) -> Result<Option<Standing>, ChunkPos> {
    let (at, first) = first_part(registry, here, pos);
    let mut block = Standing {
        at,
        state: first,
        cells: Vec::new(),
    };
    for (part, state) in std::iter::once((at, first)).chain(registry.other_parts(first, at)) {
        match world.cell(part) {
            None if part.is_in_world() => return Err(part.chunk()),
            Some(cell)
                if !cell.is_mixed()
                    && registry.canonical(cell.first) == registry.canonical(state) =>
            {
                if part == at {
                    block.state = cell.first;
                }
                block.cells.push(part);
            }
            _ => return Ok(None),
        }
    }
    Ok(Some(block))
}

/// The cells of the world across `sides` of a block that fills `cells`, turned by `turn`, each with
/// that side: none of its own, and none past the world's edge, where there is no block, not even air.
pub(crate) fn across(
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
    pub(crate) fn new(test: &ResponseTest, names: &Names<'_>, draws: &mut u32) -> Self {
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

    /// Adds what it reads to `looks`, for a block none of whose cells is more than `spread` cells from
    /// the first. What tells of a body or a draw is no change of the world.
    pub(crate) fn looks(&self, spread: u8, looks: &mut Looks) {
        let far = match self {
            Self::Beside { blocks, .. } => {
                looks.blocks.join(blocks);
                spread.saturating_add(1)
            }
            Self::Near { blocks, reach, .. } => {
                looks.blocks.join(blocks);
                reach.within.max(reach.up).max(reach.down)
            }
            Self::Filled(fluids) => {
                if let Some(fluids) = fluids {
                    looks.blocks.join(fluids);
                }
                spread
            }
            Self::SkyOpen => {
                looks.up = looks.up.max(Some(spread));
                return;
            }
            Self::Occupied | Self::Chance { .. } => return,
            Self::All(tests) | Self::Any(tests) => {
                for test in tests {
                    test.looks(spread, looks);
                }
                return;
            }
            Self::Not(test) => return test.looks(spread, looks),
        };
        looks.around = looks.around.max(Some(far));
    }

    /// What it says for a block that fills `cells`, its first part's before the others, turned by
    /// `turn`. A chunk not loaded is named only when what is known does not settle it.
    pub(crate) fn said(&self, around: Around<'_>, cells: &[BlockPos], turn: CellTurn) -> Said {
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
                // The cells of the block are loaded ([`standing`]).
                Ok(tops.all(|&at| {
                    let sees = around.sky.sees(around.world, around.registry, at);
                    sees.unwrap_or(false)
                }))
            }
            Self::Filled(fluids) => {
                // The cells of the block are loaded ([`standing`]).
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
                cells.any(|&at| touches(around.world, around.registry, body, at).any())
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
pub(crate) fn settle(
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
