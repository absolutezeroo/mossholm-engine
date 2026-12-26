//! The biome of each column of a chunk ([`ChunkBiomes`], ADR 0019), by numbers: what the look of the
//! sky follows from place to place. Read by a client from a server it does not trust, so a map that
//! is not a whole one never decodes.

use game_voxel::CHUNK_SIZE;
use serde::{Deserialize, Serialize};

use crate::command::BoundedList;

/// The columns of a chunk.
pub const BIOME_COLUMNS: usize = (CHUNK_SIZE * CHUNK_SIZE) as usize;

/// The biome of each column of a chunk. A biome is its place, from 1, among those the rules of the
/// world's sky list (`game_content::skies::SkyRules::biomes`), 0 for any other: decoding does not
/// check it, and a client takes one past the list for one that is not in it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum ChunkBiomes {
    /// Every column has the same: most chunks.
    Uniform(u8),
    /// Runs of columns, row by row (`x + 32 z`).
    Runs(BiomeRuns),
}

impl Default for ChunkBiomes {
    /// No column has a biome the sky lists.
    fn default() -> Self {
        Self::Uniform(0)
    }
}

/// Columns one after the other with the same biome.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct BiomeRun {
    pub biome: u8,
    pub columns: u16,
}

type RunList = BoundedList<BiomeRun, BIOME_COLUMNS>;

/// Runs that name each of the [`BIOME_COLUMNS`] columns once: checked when decoded.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(try_from = "RunList")]
pub struct BiomeRuns(RunList);

impl BiomeRuns {
    #[must_use]
    pub fn as_slice(&self) -> &[BiomeRun] {
        self.0.as_slice()
    }
}

/// Runs that are not those of a chunk.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("runs of biomes that do not name each of the {BIOME_COLUMNS} columns once")]
pub struct NotAChunk;

impl TryFrom<RunList> for BiomeRuns {
    type Error = NotAChunk;

    fn try_from(runs: RunList) -> Result<Self, Self::Error> {
        let runs_of = runs.as_slice().iter().map(|run| usize::from(run.columns));
        // At most 1,024 runs of 65,535: no sum overflows.
        let whole = runs_of.clone().sum::<usize>() == BIOME_COLUMNS;
        let empty = runs_of.clone().any(|columns| columns == 0);
        if whole && !empty {
            Ok(Self(runs))
        } else {
            Err(NotAChunk)
        }
    }
}

impl ChunkBiomes {
    /// The biomes of a chunk's columns, row by row (`x + 32 z`).
    #[must_use]
    pub fn of(columns: &[u8; BIOME_COLUMNS]) -> Self {
        let mut runs: Vec<BiomeRun> = Vec::new();
        for &biome in columns {
            match runs.last_mut() {
                Some(run) if run.biome == biome => run.columns += 1,
                _ => runs.push(BiomeRun { biome, columns: 1 }),
            }
        }
        if let [run] = runs.as_slice() {
            return Self::Uniform(run.biome);
        }
        // Never more runs than columns.
        BoundedList::new(runs).map_or_else(Self::default, |runs| Self::Runs(BiomeRuns(runs)))
    }

    /// The biome of each column, row by row: [`BIOME_COLUMNS`] of them.
    #[must_use]
    pub fn columns(&self) -> Vec<u8> {
        match self {
            Self::Uniform(biome) => vec![*biome; BIOME_COLUMNS],
            Self::Runs(runs) => (runs.as_slice().iter())
                .flat_map(|run| std::iter::repeat_n(run.biome, run.columns.into()))
                .collect(),
        }
    }

    /// The memory it points to.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        match self {
            Self::Uniform(_) => 0,
            Self::Runs(runs) => size_of_val(runs.as_slice()),
        }
    }
}
