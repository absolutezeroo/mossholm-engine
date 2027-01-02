//! What a chunk that arrives is judged with: the world's blocks, and the rules that tell what its
//! cells still owe.

use std::sync::Arc;

use game_persistence::{SkyRow, StoredTimed};
use game_protocol::WorldToClient;
use game_voxel::{
    BlockId, BlockRegistry, Cell, ChunkPos, LocalPos,
    chunk::{ColumnMask, SupportNeeds, SupportScan, scan_supports},
    light::blocker_columns,
};

use super::ChunkCells;
use crate::mechanisms::{ChunkOwes, ContentRules, Layers, TimedArrival};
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
        /// Look at the fluid of a generated chunk too: it may no longer be at rest.
        distrust_fluid: bool,
        /// What the world's blocks do on their own, for what a chunk is owed.
        rules: Arc<ContentRules>,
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
            distrust_fluid: false,
            rules: Arc::default(),
            now: 0,
        }
    }

    /// The world's blocks; `None` where anything goes.
    pub(crate) const fn registry(&self) -> Option<&Arc<BlockRegistry>> {
        match self {
            Self::Any => None,
            Self::Of { registry, .. } => Some(registry),
        }
    }

    /// Whether the interiors of generated chunks are judged ([`Self::judging_generated`]).
    #[cfg(test)]
    pub(crate) fn judges_generated(&self) -> bool {
        matches!(
            self,
            Self::Of {
                judge_generated: true,
                ..
            }
        )
    }

    /// Whether the fluid of generated chunks is looked at ([`Self::distrusting_fluid`]).
    pub(crate) fn distrusts_fluid(&self) -> bool {
        matches!(
            self,
            Self::Of {
                distrust_fluid: true,
                ..
            }
        )
    }

    /// The same, with what the world's blocks do on their own, its chunks coming as the world opens
    /// until [`Self::at`] says when.
    #[must_use]
    pub fn with_rules(mut self, content: Arc<ContentRules>) -> Self {
        if let Self::Of { rules, now, .. } = &mut self {
            *now = content.timed.opened();
            *rules = content;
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

    /// The same, looking at the fluid of generated chunks too when it `may_flow` (ADR 0047): what a
    /// flow reads of the land's blocks changed since the world was made, or its land comes from two
    /// versions of the generator, which laid each its own.
    #[must_use]
    pub fn distrusting_fluid(mut self, may_flow: bool) -> Self {
        if let Self::Of { distrust_fluid, .. } = &mut self {
            *distrust_fluid = may_flow;
        }
        self
    }

    /// The open sky's facts of `cells` in chunk `pos` (ADR 0042): its blocker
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

    /// The support checks `cells` owes (`game_voxel::chunk::scan_supports`; nothing without a
    /// registry). A `generated` chunk's interior is not judged (ADR 0038: a generator writing
    /// an unsupported block is a generator bug, tested in `game_worldgen`), unless the content
    /// changed since the world was made (`judging_generated`). With them, generated or saved, the blocks
    /// that push and are not where they want to be ([`PushRules::scan`](crate::mechanisms::PushRules)).
    pub(crate) fn scan(&self, cells: &ChunkCells, generated: bool) -> SupportScan {
        match self {
            Self::Any => SupportScan::default(),
            Self::Of {
                registry,
                needs,
                judge_generated,
                rules,
                ..
            } => {
                let mut scan = scan_supports(
                    &cells.blocks,
                    cells.parts.as_ref(),
                    needs,
                    registry,
                    !generated || *judge_generated,
                );
                rules
                    .pushes
                    .scan(&cells.blocks, cells.parts.as_ref(), &mut scan);
                scan
            }
        }
    }
}

/// Where a chunk that arrives comes from: what it may have been left with depends on it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ChunkOrigin {
    Generated,
    /// Read from the world database, and `edited` since it was generated or not.
    Saved {
        edited: bool,
    },
}

impl SavedBlocks {
    /// All that the chunk `pos` owes as it comes, `timed` being what time did of it ([`Self::age`]):
    /// what [`BlockUpdates::chunk_arrived`](crate::mechanisms::BlockUpdates) takes.
    pub(crate) fn owes(
        &self,
        pos: ChunkPos,
        cells: &ChunkCells,
        origin: ChunkOrigin,
        timed: TimedArrival,
    ) -> ChunkOwes {
        let (supports, flow, edited) = match origin {
            ChunkOrigin::Generated => {
                // Nothing generated flows, as long as the blocks are those it was laid by.
                let flow = if self.distrusts_fluid() {
                    self.owed_flow(pos, cells)
                } else {
                    Vec::new()
                };
                (self.scan(cells, true), flow, false)
            }
            ChunkOrigin::Saved { edited } => (
                self.owed_checks(cells, edited),
                self.owed_flow(pos, cells),
                edited,
            ),
        };
        ChunkOwes {
            supports,
            flow,
            reverts: self.owed_reverts(cells),
            answers: self.answers(cells),
            bare: self.bare(cells, edited),
            signals: self.signals(pos, cells),
            senses: self.senses(cells),
            cores: self.cores(cells),
            networks: self.networks(cells),
            movers: self.movers(cells),
            reservoirs: self.reservoirs(cells),
            timed,
        }
    }

    /// The checks the saved chunk `cells` owes ([`Self::scan`]), with its blocks that fall and
    /// hang in the air ([`FallRules::scan`](crate::mechanisms::FallRules)) when it was `edited` since it was generated: what
    /// the generator left hanging stays until something near it changes.
    pub(super) fn owed_checks(&self, cells: &ChunkCells, edited: bool) -> SupportScan {
        let mut scan = self.scan(cells, false);
        if edited
            && let Self::Of {
                registry, rules, ..
            } = self
        {
            rules.falls.scan(
                registry,
                &cells.blocks,
                cells.parts.as_ref(),
                cells.fluids.as_ref(),
                &mut scan,
            );
        }
        scan
    }

    /// What time did of the chunk `pos` before it came ([`TimedRules::arrive`](crate::mechanisms::TimedRules)), `stored` being what
    /// was kept of its cells, done: its cells follow, and its `ChunkData` when they are others. With
    /// the columns that stopped the sky before, when they may not be the ones that do now.
    pub(crate) fn age(
        &self,
        pos: ChunkPos,
        cells: &mut ChunkCells,
        message: &mut WorldToClient,
        stored: &StoredTimed,
    ) -> Result<(TimedArrival, Option<ColumnMask>), ChunkPayloadError> {
        let (
            Self::Of {
                registry,
                rules,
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
        let arrival = rules
            .timed
            .arrive(registry, pos, layers, *revision, stored, *now);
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

    /// The cells owed a change back ([`RevertRules::scan`](crate::mechanisms::RevertRules)), generated or saved: one rule.
    pub(crate) fn owed_reverts(&self, cells: &ChunkCells) -> Vec<LocalPos> {
        match self {
            Self::Any => Vec::new(),
            Self::Of { rules, .. } => rules.reverts.scan(&cells.blocks, cells.parts.as_ref()),
        }
    }

    /// The cells that answer their chunk's coming ([`ResponseRules::scan`](crate::mechanisms::ResponseRules)), generated or saved.
    pub(crate) fn answers(&self, cells: &ChunkCells) -> Vec<LocalPos> {
        match self {
            Self::Any => Vec::new(),
            Self::Of { rules, .. } => rules.responds.scan(&cells.blocks, cells.parts.as_ref()),
        }
    }

    /// The cells of the saved chunk `cells` that may wait to be taken ([`SpreadRules::scan`](crate::mechanisms::SpreadRules)) when it
    /// was `edited` since it was generated: what the generator left bare stays so until something near
    /// it changes.
    pub(crate) fn bare(&self, cells: &ChunkCells, edited: bool) -> Vec<LocalPos> {
        match self {
            Self::Of { rules, .. } if edited => rules.spreads.scan(&cells.blocks),
            Self::Any | Self::Of { .. } => Vec::new(),
        }
    }

    /// The cells of the chunk `pos` that carry or read a signal and may be wrong
    /// ([`SignalRules::scan`](crate::mechanisms::SignalRules)), generated or saved.
    pub(crate) fn signals(&self, pos: ChunkPos, cells: &ChunkCells) -> Vec<LocalPos> {
        match self {
            Self::Any => Vec::new(),
            Self::Of { rules, .. } => {
                let parts = cells.parts.as_ref();
                rules.signals.scan(pos, &cells.blocks, parts)
            }
        }
    }

    /// The cells that count what is around them ([`SenseRules::scan`](crate::mechanisms::SenseRules)), generated
    /// or saved.
    pub(crate) fn senses(&self, cells: &ChunkCells) -> Vec<LocalPos> {
        match self {
            Self::Any => Vec::new(),
            Self::Of { rules, .. } => rules.senses.scan(&cells.blocks),
        }
    }

    /// The cores of structures ([`MatchRules::scan`](crate::mechanisms::MatchRules)), generated or saved.
    pub(crate) fn cores(&self, cells: &ChunkCells) -> Vec<LocalPos> {
        match self {
            Self::Any => Vec::new(),
            Self::Of { rules, .. } => rules.matches.scan(&cells.blocks),
        }
    }

    /// The cells that are in a network ([`NetworkRules`](crate::mechanisms::networks::NetworkRules)),
    /// generated or saved.
    pub(crate) fn networks(&self, cells: &ChunkCells) -> Vec<LocalPos> {
        match self {
            Self::Any => Vec::new(),
            Self::Of { rules, .. } => rules.networks.scan(&cells.blocks),
        }
    }

    /// The cells that move stacks by themselves ([`MoverRules::scan`](crate::mechanisms::MoverRules)),
    /// generated or saved.
    pub(crate) fn movers(&self, cells: &ChunkCells) -> Vec<LocalPos> {
        match self {
            Self::Any => Vec::new(),
            Self::Of { rules, .. } => rules.movers.scan(&cells.blocks),
        }
    }

    /// The cells that move a fluid or show what they hold
    /// ([`ReservoirRules::scan`](crate::mechanisms::ReservoirRules)), generated or saved.
    pub(crate) fn reservoirs(&self, cells: &ChunkCells) -> Vec<LocalPos> {
        match self {
            Self::Any => Vec::new(),
            Self::Of { rules, .. } => rules.reservoirs.scan(&cells.blocks),
        }
    }

    /// The fluid cells of a saved chunk that a stop or an unload left with something to do
    /// ([`FlowRules::scan`](crate::mechanisms::FlowRules)); a generated chunk is asked only when its fluid is
    /// distrusted ([`Self::distrusting_fluid`]).
    pub(crate) fn owed_flow(&self, pos: ChunkPos, cells: &ChunkCells) -> Vec<LocalPos> {
        match self {
            Self::Any => Vec::new(),
            Self::Of {
                registry, rules, ..
            } => rules.flow.scan(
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
