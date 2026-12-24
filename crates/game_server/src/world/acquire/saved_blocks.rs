//! What a chunk that arrives is judged with: the world's blocks, and the rules that tell what its
//! cells still owe.

use std::sync::Arc;

use game_persistence::{SkyRow, StoredTimed};
use game_protocol::WorldToClient;
use game_voxel::{
    BlockId, BlockRegistry, Cell, ChunkPos, ColumnMask, LocalPos, SupportNeeds, SupportScan,
    blocker_columns, scan_supports,
};

use super::ChunkCells;
use crate::edit::{
    FallRules, FlowRules, Layers, PushRules, ResponseRules, RevertRules, SpreadRules, TimedArrival,
    TimedRules,
};
use crate::world::sky::{SkyFacts, predicted_layers};
use crate::world::{ChunkGenerator, ChunkPayloadError, chunk_data_at};

/// What a saved chunk may hold (the file is untrusted): the world's block ids and the cells
/// its registry allows, or anything (no registry: tests); with the registry, the faces its
/// blocks need a support across (ADR 0038: the checks an acquired chunk owes).
#[derive(Clone, Debug)]
pub enum SavedBlocks {
    Any,
    Of {
        registry: Arc<BlockRegistry>,
        needs: Arc<SupportNeeds>,
        /// Judge a generated chunk's interior too: the content changed since the world was
        /// made (a pack may have narrowed a rule the generator's blocks follow), so its
        /// blocks are no longer the generator's promise alone. Without a defect it costs no
        /// save.
        judge_generated: bool,
        /// How the world's fluids flow (ADR 0047), for the turns a saved chunk is owed.
        flow: Arc<FlowRules>,
        /// The states owed a change back (ADR 0041), for what a chunk is owed.
        reverts: Arc<RevertRules>,
        /// The blocks that come down when nothing is under them (ADR 0045), for those a saved
        /// chunk still holds in the air.
        falls: Arc<FallRules>,
        /// The blocks that push (ADR 0057), for those a chunk holds that are not where they want
        /// to be.
        pushes: Arc<PushRules>,
        /// What blocks answer to what happens to them (ADR 0058), for those that answer their
        /// chunk's coming.
        responds: Arc<ResponseRules>,
        /// The blocks that change as time passes (ADR 0053), for what it did of a chunk before it
        /// came.
        timed: Arc<TimedRules>,
        /// The blocks that take the cells around them (ADR 0060), for those of a saved chunk that
        /// waited to be taken.
        spreads: Arc<SpreadRules>,
        /// The tick of the world's clock its chunks come at.
        now: u64,
    },
}

impl SavedBlocks {
    /// The world's registry, with its support needs computed once.
    #[must_use]
    pub fn of(registry: Arc<BlockRegistry>) -> Self {
        let needs = Arc::new(SupportNeeds::of(&registry));
        Self::Of {
            registry,
            needs,
            judge_generated: false,
            flow: Arc::default(),
            reverts: Arc::default(),
            falls: Arc::default(),
            pushes: Arc::default(),
            responds: Arc::default(),
            timed: Arc::default(),
            spreads: Arc::default(),
            now: 0,
        }
    }

    /// Whether the content changed since the world was made ([`Self::judging_generated`]).
    pub(crate) fn judges_generated(&self) -> bool {
        matches!(
            self,
            Self::Of {
                judge_generated: true,
                ..
            }
        )
    }

    /// The same, with the world's fluids.
    #[must_use]
    pub fn flowing(mut self, rules: Arc<FlowRules>) -> Self {
        if let Self::Of { flow, .. } = &mut self {
            *flow = rules;
        }
        self
    }

    /// The same, with the states owed a change back (ADR 0041).
    #[must_use]
    pub fn reverting(mut self, rules: Arc<RevertRules>) -> Self {
        if let Self::Of { reverts, .. } = &mut self {
            *reverts = rules;
        }
        self
    }

    /// The same, with the blocks that come down (ADR 0045).
    #[must_use]
    pub fn falling(mut self, rules: Arc<FallRules>) -> Self {
        if let Self::Of { falls, .. } = &mut self {
            *falls = rules;
        }
        self
    }

    /// The same, with the blocks that push (ADR 0057).
    #[must_use]
    pub fn pushing(mut self, rules: Arc<PushRules>) -> Self {
        if let Self::Of { pushes, .. } = &mut self {
            *pushes = rules;
        }
        self
    }

    /// The same, with what blocks answer (ADR 0058).
    #[must_use]
    pub fn answering(mut self, rules: Arc<ResponseRules>) -> Self {
        if let Self::Of { responds, .. } = &mut self {
            *responds = rules;
        }
        self
    }

    /// The same, with the blocks that change as time passes (ADR 0053), its chunks coming as the
    /// world opens until [`Self::at`] says when.
    #[must_use]
    pub fn aging(mut self, rules: Arc<TimedRules>) -> Self {
        if let Self::Of { timed, now, .. } = &mut self {
            *now = rules.opened();
            *timed = rules;
        }
        self
    }

    /// The same, with the blocks that spread (ADR 0060).
    #[must_use]
    pub fn spreading(mut self, rules: Arc<SpreadRules>) -> Self {
        if let Self::Of { spreads, .. } = &mut self {
            *spreads = rules;
        }
        self
    }

    /// The same, for chunks that come at the tick `clock` of the world's clock.
    pub(crate) fn at(mut self, clock: u64) -> Self {
        if let Self::Of { now, .. } = &mut self {
            *now = clock;
        }
        self
    }

    /// The same, judging generated chunks' interiors too when `content_changed` (ADR 0038:
    /// the world's content hash is not the one it was made with).
    #[must_use]
    pub fn judging_generated(mut self, content_changed: bool) -> Self {
        if let Self::Of {
            judge_generated, ..
        } = &mut self
        {
            *judge_generated = content_changed;
        }
        self
    }

    /// The open sky's facts of `cells` in chunk `pos` (ADR 0042 step L5): its blocker
    /// columns (only with a registry: without one, computed on the tick), those it had before
    /// time changed its cells (`was`), its chunk column's predicted layers from `generator`'s
    /// tops, and the stored `rows` of its column.
    pub(crate) fn sky(
        &self,
        cells: &ChunkCells,
        was: Option<ColumnMask>,
        pos: ChunkPos,
        generator: &ChunkGenerator,
        rows: Vec<(ChunkPos, SkyRow)>,
    ) -> SkyFacts {
        SkyFacts {
            blockers: match self {
                Self::Any => None,
                Self::Of { registry, .. } => Some(blocker_columns(
                    &cells.blocks,
                    cells.parts.as_ref(),
                    registry,
                )),
            },
            was,
            predicted: generator
                .tops(pos.x, pos.z)
                .map(|tops| predicted_layers(&tops)),
            rows,
        }
    }

    pub(super) fn known(&self, block: BlockId) -> bool {
        match self {
            Self::Any => true,
            Self::Of { registry, .. } => registry.contains(block),
        }
    }

    pub(super) fn is_cell(&self, cell: Cell) -> bool {
        match self {
            Self::Any => true,
            Self::Of { registry, .. } => registry.is_normal_cell(cell),
        }
    }

    /// The support checks `cells` owes (`game_voxel::scan_supports`; nothing without a
    /// registry). A `generated` chunk's interior is not judged (ADR 0038: a generator writing
    /// an unsupported block is a generator bug, tested in `game_worldgen`), unless the content
    /// changed since the world was made (`judging_generated`). With them, generated or saved, the blocks
    /// that push and are not where they want to be ([`PushRules::scan`]).
    pub(crate) fn scan(&self, cells: &ChunkCells, generated: bool) -> SupportScan {
        match self {
            Self::Any => SupportScan::default(),
            Self::Of {
                registry,
                needs,
                judge_generated,
                pushes,
                ..
            } => {
                let mut scan = scan_supports(
                    &cells.blocks,
                    cells.parts.as_ref(),
                    needs,
                    registry,
                    !generated || *judge_generated,
                );
                pushes.scan(&cells.blocks, cells.parts.as_ref(), &mut scan);
                scan
            }
        }
    }
}

impl SavedBlocks {
    /// The checks the saved chunk `cells` owes ([`Self::scan`]), with its blocks that fall and
    /// hang in the air ([`FallRules::scan`]) when it was `edited` since it was generated: what
    /// the generator left hanging stays until something near it changes.
    pub(super) fn owed_checks(&self, cells: &ChunkCells, edited: bool) -> SupportScan {
        let mut scan = self.scan(cells, false);
        if edited
            && let Self::Of {
                registry, falls, ..
            } = self
        {
            falls.scan(
                registry,
                &cells.blocks,
                cells.parts.as_ref(),
                cells.fluids.as_ref(),
                &mut scan,
            );
        }
        scan
    }

    /// What time did of the chunk `pos` before it came ([`TimedRules::arrive`]), `stored` being what
    /// was kept of its cells, done: its cells follow, and its `ChunkData` when they are others. With
    /// the columns that stopped the sky before, when they may not be the ones that do now.
    pub(super) fn age(
        &self,
        pos: ChunkPos,
        cells: &mut ChunkCells,
        message: &mut WorldToClient,
        stored: &StoredTimed,
    ) -> Result<(TimedArrival, Option<ColumnMask>), ChunkPayloadError> {
        let (
            Self::Of {
                registry,
                timed,
                now,
                ..
            },
            WorldToClient::ChunkData { revision, .. },
        ) = (self, &*message)
        else {
            return Ok(Default::default());
        };
        let layers = Layers {
            blocks: &cells.blocks,
            parts: cells.parts.as_ref(),
            fluids: cells.fluids.as_ref(),
        };
        let arrival = timed.arrive(registry, pos, layers, *revision, stored, *now);
        let Some(last) = arrival.edits.last() else {
            return Ok((arrival, None));
        };
        let was = arrival
            .turns_sky
            .then(|| blocker_columns(&cells.blocks, cells.parts.as_ref(), registry));
        cells.write(&arrival.edits);
        *message = chunk_data_at(pos, cells, last.revision)?;
        Ok((arrival, was))
    }

    /// The cells owed a change back ([`RevertRules::scan`]), generated or saved: one rule.
    pub(crate) fn owed_reverts(&self, cells: &ChunkCells) -> Vec<LocalPos> {
        match self {
            Self::Any => Vec::new(),
            Self::Of { reverts, .. } => reverts.scan(&cells.blocks, cells.parts.as_ref()),
        }
    }

    /// The cells that answer their chunk's coming ([`ResponseRules::scan`]), generated or saved.
    pub(crate) fn answers(&self, cells: &ChunkCells) -> Vec<LocalPos> {
        match self {
            Self::Any => Vec::new(),
            Self::Of { responds, .. } => responds.scan(&cells.blocks, cells.parts.as_ref()),
        }
    }

    /// The cells of the saved chunk `cells` that may wait to be taken ([`SpreadRules::scan`]) when it
    /// was `edited` since it was generated: what the generator left bare stays so until something near
    /// it changes.
    pub(crate) fn bare(&self, cells: &ChunkCells, edited: bool) -> Vec<LocalPos> {
        match self {
            Self::Of { spreads, .. } if edited => spreads.scan(&cells.blocks),
            Self::Any | Self::Of { .. } => Vec::new(),
        }
    }

    /// The fluid cells of a saved chunk that a stop or an unload left with something to do
    /// ([`FlowRules::scan`]; nothing generated flows, so a generated chunk is never asked).
    pub(crate) fn owed_flow(&self, pos: ChunkPos, cells: &ChunkCells) -> Vec<LocalPos> {
        match self {
            Self::Any => Vec::new(),
            Self::Of { registry, flow, .. } => flow.scan(
                registry,
                pos,
                Layers {
                    blocks: &cells.blocks,
                    parts: cells.parts.as_ref(),
                    fluids: cells.fluids.as_ref(),
                },
            ),
        }
    }
}
