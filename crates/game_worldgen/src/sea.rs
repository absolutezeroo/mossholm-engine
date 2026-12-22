//! The sea (ADR 0047, step W4): with a `sea` in the settings, every cell of **terrain
//! air** at or below `sea_level` holds a source of its fluid, in the chunk's fluid layer beside
//! its blocks.
//!
//! **Still by construction.** Nothing generated can flow, so a new world costs its server no
//! flow at all (a test sweeps for it). A source flows into a cell without fluid beside or under
//! it that lets it in. Terrain air at or under the level is all sea: under overhangs and in
//! inland pits too, not only in columns whose top is below the level, or the sea would run under
//! the first overhang. What is left is air the generator carves afterwards: the caves. Each
//! column's caves stop at its [`seal`], below any terrain air of its own or beside it, and an
//! entrance that would pass a seal is not sited (`caves::entrances`).
//!
//! A feature's block standing in the sea shares its cell with the fluid if its type can
//! (`BlockRegistry::fits_fluid`), else it displaces it.

use game_content::SeaSettings;
use game_voxel::{
    BlockId, BlockRegistry, CHUNK_SIZE, CHUNK_VOLUME, Cell, ChunkPos, ChunkStorage, LocalPos,
};

use crate::WorldGenError;
use crate::column::COLUMNS;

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

/// The sea of a generator, resolved.
pub(crate) struct Sea {
    /// The source state of the settings' fluid.
    fluid: BlockId,
    /// The highest cell it fills.
    level: i32,
    /// Whether each block shares its cell with the fluid, by id.
    shares: Box<[bool]>,
}

/// The terrain air of one chunk at or below the sea's level, a bit per cell.
pub(crate) struct Wet {
    /// Bit `y` of entry `x + 32 z`.
    columns: Box<[u32]>,
    /// The bits at or below the level.
    below: u32,
}

impl Wet {
    /// Marks the terrain air cell `dy` (0 to 31) of block column `i`, if under the level.
    pub(crate) fn set(&mut self, i: usize, dy: i32) {
        if let Some(bits) = self.columns.get_mut(i) {
            *bits |= (1 << dy) & self.below;
        }
    }
}

impl Sea {
    pub(crate) fn new(
        settings: &SeaSettings,
        level: i32,
        registry: &BlockRegistry,
    ) -> Result<Self, WorldGenError> {
        let missing = || WorldGenError::MissingBlock(settings.fluid.clone());
        let fluid = registry
            .resolve_name(&settings.fluid)
            .and_then(|key| registry.id_of(&key))
            .ok_or_else(missing)?;
        Ok(Self {
            fluid,
            level,
            shares: registry
                .ids()
                .map(|id| registry.fits_fluid(Cell::single(id), fluid))
                .collect(),
        })
    }

    pub(crate) fn level(&self) -> i32 {
        self.level
    }

    pub(crate) fn fluid(&self) -> BlockId {
        self.fluid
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
            u32::MAX => Some(ChunkStorage::Uniform(self.fluid)),
            below => Some(ChunkStorage::from_fn(|at| {
                if below >> at.y() & 1 != 0 {
                    self.fluid
                } else {
                    BlockId::AIR
                }
            })),
        }
    }

    /// An empty mark for the chunk whose lowest layer is `y_min`; `None` above the sea.
    pub(crate) fn mark(&self, y_min: i32) -> Option<Wet> {
        let below = self.below(y_min);
        (below != 0).then(|| Wet {
            columns: vec![0; COLUMNS].into_boxed_slice(),
            below,
        })
    }

    /// The fluid layer of a chunk: the marked cells whose block shares its cell with the fluid.
    pub(crate) fn fill(&self, wet: &Wet, blocks: &[BlockId]) -> Option<ChunkStorage> {
        if wet.columns.iter().all(|&bits| bits == 0) {
            return None;
        }
        debug_assert_eq!(blocks.len(), CHUNK_VOLUME);
        let layer = ChunkStorage::from_fn(|at| {
            let marked = wet
                .columns
                .get(at.index() % COLUMNS)
                .is_some_and(|bits| bits >> at.y() & 1 != 0);
            let shares = || {
                let block = blocks.get(at.index()).copied().unwrap_or(BlockId::AIR);
                self.shares.get(usize::from(block.0)).copied() == Some(true)
            };
            if marked && shares() {
                self.fluid
            } else {
                BlockId::AIR
            }
        });
        (layer != ChunkStorage::Uniform(BlockId::AIR)).then_some(layer)
    }
}

/// The highest cell a cave may carve in a block column whose terrain band starts at `own`, its
/// side neighbours' at `beside`, under a sea at `level`: no limit when no terrain air near it can
/// be at or under the level, else under the lowest cell that could be (a band's bottom is the
/// lowest cell that may be air), one lower in its own column (the sea must not lie on it).
pub(crate) fn seal(own: i32, beside: [i32; 4], level: i32) -> i32 {
    let beside = beside.into_iter().min().unwrap_or(own);
    if own > level && beside > level {
        return i32::MAX;
    }
    own.saturating_sub(1).min(beside).saturating_sub(1)
}

#[cfg(test)]
mod tests;
