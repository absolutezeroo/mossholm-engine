//! The sea (ADR 0047): with a `sea` in the settings, every cell of **terrain
//! air** at or below `sea_level` holds a source of its fluid, in the chunk's fluid layer beside
//! its blocks.
//!
//! **Still by construction.** Nothing generated can flow, so a new world costs its server no
//! flow at all (a test sweeps for it). A source flows into a cell without fluid beside or under
//! it that lets it in. Terrain air at or under the level is all sea: under overhangs and in
//! inland pits too, not only in columns whose top is below the level, or the sea would run under
//! the first overhang. What is left is air the generator carves afterwards: the caves. Each
//! column's caves stop at its [`seal`], below any terrain air of its own or beside it that fluid may
//! fill, and an entrance that would pass a seal is not sited (`caves::entrances`).
//!
//! Everything that asks how high fluid stands asks the block column (`Column::level`): its shore,
//! its features, its caves, its far view, the spawn. It is the sea level, or a course's own.
//!
//! **Courses** (`crate::courses`) hold the sea's fluid, or their own, at their own levels.
//! One of another fluid ends one column before the sea (`column::Held`). Where one
//! steps down, what flows there is written with it, exactly as the server's flow would leave it
//! (`courses::settle`): that too is still.
//!
//! A feature's block standing in the sea shares its cell with the fluid if its type can
//! (`BlockRegistry::fits_fluid`), else it displaces it.

use game_content::worldgen::SeaSettings;
use game_voxel::{
    BlockId, BlockRegistry, CHUNK_SIZE, CHUNK_VOLUME, Cell, ChunkPos, ChunkStorage, LocalPos,
    fluid::{FluidState, MAX_FLUID_LEVEL},
};

use crate::WorldGenError;
use crate::column::COLUMNS;
use crate::courses;

/// A generated chunk: its blocks, and its fluids if a cell holds one (ADR 0047).
#[derive(Clone, PartialEq, Debug)]
pub struct Generated {
    pub blocks: ChunkStorage,
    pub fluids: Option<ChunkStorage>,
}

impl Generated {
    pub(crate) fn dry(blocks: ChunkStorage) -> Self {
        Self {
            blocks,
            fluids: None,
        }
    }
}

/// A fluid the generator lays still: the sea's, or a cave pool's (`caves::pools`).
pub(crate) struct Fluid {
    /// Its source state.
    source: BlockId,
    /// Its flowing states, by level; the source at 0.
    levels: [BlockId; MAX_FLUID_LEVEL as usize + 1],
    /// What stands under the same fluid.
    falling: BlockId,
    /// Whether each block shares its cell with the fluid, by id.
    shares: Box<[bool]>,
}

impl Fluid {
    pub(crate) fn new(name: &str, registry: &BlockRegistry) -> Result<Self, WorldGenError> {
        let source = registry
            .resolve_name(name)
            .and_then(|key| registry.id_of(&key))
            .ok_or_else(|| WorldGenError::MissingBlock(name.to_owned()))?;
        let mut levels = [source; MAX_FLUID_LEVEL as usize + 1];
        let mut falling = source;
        for id in registry.ids() {
            if registry.block_type(id) != registry.block_type(source) {
                continue;
            }
            match registry.fluid(id) {
                Some(FluidState {
                    level,
                    falling: false,
                }) if level > 0 => {
                    if let Some(slot) = levels.get_mut(usize::from(level)) {
                        *slot = registry.canonical(id);
                    }
                }
                // The state the server's flow writes (`mechanisms::flow`).
                Some(FluidState {
                    level: 1,
                    falling: true,
                }) => falling = registry.canonical(id),
                _ => {}
            }
        }
        Ok(Self {
            source,
            levels,
            falling,
            shares: registry
                .ids()
                .map(|id| registry.fits_fluid(Cell::single(id), source))
                .collect(),
        })
    }

    pub(crate) fn id(&self) -> BlockId {
        self.source
    }

    /// Its state at height `y` of a column of a course, `None` over it.
    fn in_course(&self, course: &courses::Wet, y: i32) -> Option<BlockId> {
        match y {
            _ if y > course.top => None,
            _ if y <= course.still => Some(self.source),
            _ if y == course.top => self.levels.get(usize::from(course.flow)).copied(),
            _ => Some(self.falling),
        }
    }

    pub(crate) fn shares(&self, block: BlockId) -> bool {
        self.shares.get(usize::from(block.0)).copied() == Some(true)
    }
}

/// The fluid layer of a chunk of `blocks`, from cells marked for each fluid (bit `y` of entry
/// `x + 32 z`; no cell marked twice): those whose block shares its cell with the fluid; and what
/// flows in `wet`, in cells nothing else is written in. `None` when there is none.
pub(crate) fn layer(
    marked: &[(&Fluid, &[u32])],
    wet: Option<&Wet>,
    blocks: &[BlockId],
) -> Option<ChunkStorage> {
    let flowing = wet.and_then(|wet| wet.flowing.as_deref());
    if flowing.is_none()
        && marked
            .iter()
            .all(|(_, columns)| columns.iter().all(|&bits| bits == 0))
    {
        return None;
    }
    debug_assert_eq!(blocks.len(), CHUNK_VOLUME);
    let layer = ChunkStorage::from_fn(|at| {
        let flow = flowing.and_then(|cells| cells.get(at.index()).copied());
        if let Some(flow) = flow.filter(|&flow| flow != BlockId::AIR) {
            return flow;
        }
        let here = marked.iter().find(|(_, columns)| {
            columns
                .get(at.index() % COLUMNS)
                .is_some_and(|bits| bits >> at.y() & 1 != 0)
        });
        let block = || blocks.get(at.index()).copied().unwrap_or(BlockId::AIR);
        here.filter(|(fluid, _)| fluid.shares(block()))
            .map_or(BlockId::AIR, |(fluid, _)| fluid.id())
    });
    (layer != ChunkStorage::Uniform(BlockId::AIR)).then_some(layer)
}

/// The sea of a generator, resolved.
pub(crate) struct Sea {
    fluid: Fluid,
    /// The highest cell it fills.
    level: i32,
}

/// The terrain air of one chunk at or below its columns' levels, a bit per cell.
pub(crate) struct Wet {
    /// Bit `y` of entry `x + 32 z`.
    columns: Box<[u32]>,
    /// The same for courses that do not hold the sea's fluid.
    own: Option<Box<[u32]>>,
    /// The state of each cell that flows, air elsewhere; indexed like `LocalPos::index`.
    flowing: Option<Box<[BlockId]>>,
}

/// What a block column's neighbours may hold: the lowest cell that may be terrain air in one of
/// its four side neighbours, and their highest level (`Column::level`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Beside {
    pub(crate) open: i32,
    pub(crate) level: i32,
}

impl Beside {
    /// The lowest opening and the highest level of both.
    pub(crate) fn and(self, other: Self) -> Self {
        Self {
            open: self.open.min(other.open),
            level: self.level.max(other.level),
        }
    }
}

/// What fluid leaves of a block column to its caves ([`seal`]).
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Seal {
    /// The highest cell a cave may carve.
    pub(crate) top: i32,
    /// The highest cell fluid may fill in it or just beside it.
    pub(crate) level: i32,
}

impl Wet {
    /// The cells of the sea and of the courses that hold its fluid.
    pub(crate) fn columns(&self) -> &[u32] {
        &self.columns
    }

    /// The cells of the courses that hold a fluid of their own.
    pub(crate) fn own(&self) -> Option<&[u32]> {
        self.own.as_deref()
    }

    /// Marks the terrain air cell `dy` (0 to 31) of block column `i`, at or under its level.
    /// `own`: it is a course's, whose fluid is not the sea's.
    pub(crate) fn set(&mut self, i: usize, dy: i32, own: bool) {
        let columns = if own {
            self.own
                .get_or_insert_with(|| vec![0; COLUMNS].into_boxed_slice())
        } else {
            &mut self.columns
        };
        if let Some(bits) = columns.get_mut(i) {
            *bits |= 1 << dy;
        }
    }

    /// Writes what flows in block column `i` over the still fluid of `course`: the chunk's
    /// lowest layer is `y_min`.
    pub(crate) fn flow(&mut self, i: usize, y_min: i32, course: &courses::Wet, fluid: &Fluid) {
        for y in (course.still + 1).max(y_min)..=course.top.min(y_min + CHUNK_SIZE - 1) {
            let cells = self
                .flowing
                .get_or_insert_with(|| vec![BlockId::AIR; CHUNK_VOLUME].into_boxed_slice());
            let at = i + (y - y_min) as usize * COLUMNS;
            if let (Some(cell), Some(state)) = (cells.get_mut(at), fluid.in_course(course, y)) {
                *cell = state;
            }
        }
    }
}

impl Sea {
    pub(crate) fn new(
        settings: &SeaSettings,
        level: i32,
        registry: &BlockRegistry,
    ) -> Result<Self, WorldGenError> {
        Ok(Self {
            fluid: Fluid::new(&settings.fluid, registry)?,
            level,
        })
    }

    pub(crate) fn fluid(&self) -> &Fluid {
        &self.fluid
    }

    /// The bits of a chunk whose lowest layer is `y_min` at or below the level.
    fn below(&self, y_min: i32) -> u32 {
        match self.level.saturating_sub(y_min).saturating_add(1) {
            ..=0 => 0,
            layers @ 1..CHUNK_SIZE => (1 << layers) - 1,
            _ => u32::MAX,
        }
    }

    /// The sea in chunk `pos` when all of it is terrain air.
    pub(crate) fn over_air(&self, pos: ChunkPos) -> Option<ChunkStorage> {
        match self.below(pos.block(LocalPos::default()).y) {
            0 => None,
            u32::MAX => Some(ChunkStorage::Uniform(self.fluid.id())),
            below => Some(ChunkStorage::from_fn(|at| {
                if below >> at.y() & 1 != 0 {
                    self.fluid.id()
                } else {
                    BlockId::AIR
                }
            })),
        }
    }
}

impl Wet {
    /// An empty mark for the chunk whose lowest layer is `y_min`; `None` above `level`, the
    /// highest of its columns.
    pub(crate) fn new(y_min: i32, level: i32) -> Option<Self> {
        (y_min <= level).then(|| Self {
            columns: vec![0; COLUMNS].into_boxed_slice(),
            own: None,
            flowing: None,
        })
    }
}

/// The highest cell a cave may carve in a block column (`own`: its terrain band's bottom and its
/// level) with those `beside` it: no limit when no terrain air near it can be at or under a
/// level, else under the lowest cell that could be (a band's bottom is the lowest cell that may
/// be air), one lower in its own column (fluid must not lie on it).
pub(crate) fn seal(own: Beside, beside: Beside) -> Seal {
    let level = own.level.max(beside.level);
    let top = if own.open > level && beside.open > level {
        i32::MAX
    } else {
        own.open
            .saturating_sub(1)
            .min(beside.open)
            .saturating_sub(1)
    };
    Seal { top, level }
}

#[cfg(test)]
mod tests;
