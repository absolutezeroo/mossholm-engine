//! The bounds of on-demand generation, saving and unloading, from the server configuration
//! (`ServerConfig::world_limits`), and the clamps they are read through.

use bevy::prelude::*;

use super::generation::{
    AUTO_GENERATION_THREADS, DEFAULT_GENERATION_MAX_TASKS, DEFAULT_GENERATION_RESULTS_PER_TICK,
    DEFAULT_GENERATION_TASKS_PER_TICK, DEFAULT_LOAD_RETRY_TICKS, MAX_GENERATION_MAX_TASKS,
    MAX_GENERATION_RESULTS_PER_TICK, MAX_GENERATION_TASKS_PER_TICK, MAX_GENERATION_THREADS,
    MAX_LOAD_RETRY_TICKS, auto_generation_threads,
};
use super::save::{
    DEFAULT_CHECKPOINT_AGE_TICKS, DEFAULT_CHECKPOINT_EDITS, DEFAULT_CHECKPOINTS_PER_TICK,
    DEFAULT_MAX_JOURNAL_ROWS, DEFAULT_MAX_UNLOAD_WAITS, DEFAULT_WORLD_CLOCK_SAVE_INTERVAL_TICKS,
    MAX_CHECKPOINT_AGE_TICKS, MAX_CHECKPOINT_EDITS, MAX_CHECKPOINTS_PER_TICK,
    MAX_JOURNAL_ROWS_TOTAL, MAX_UNLOAD_WAITS, MAX_WORLD_CLOCK_SAVE_INTERVAL_TICKS,
    MIN_JOURNAL_ROWS, MIN_WORLD_CLOCK_SAVE_INTERVAL_TICKS,
};
use super::unload::{
    DEFAULT_MAX_MODIFIED_CHUNKS, DEFAULT_MAX_MODIFIED_CHUNKS_PER_CLIENT,
    DEFAULT_UNLOAD_DELAY_TICKS, MAX_MODIFIED_CHUNKS, MAX_UNLOAD_DELAY_TICKS, ModifiedCaps,
};

/// The bounds of on-demand generation and unloading, from the server configuration
/// (`ServerConfig::world_limits`). Each value is clamped to `1..=` its code ceiling when read.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct WorldLimits {
    /// Generation tasks started per server tick (`generation_tasks_per_tick`).
    pub generation_tasks_per_tick: usize,
    /// Generation tasks running or finished and not integrated yet, at most
    /// (`generation_max_tasks`).
    pub generation_max_tasks: usize,
    /// Finished generation tasks integrated into the world per tick
    /// (`generation_results_per_tick`).
    pub generation_results_per_tick: usize,
    /// Threads of the server's generation pool; [`AUTO_GENERATION_THREADS`] (0) sizes it
    /// from the machine (`generation_threads`).
    pub generation_threads: usize,
    /// Ticks a chunk stays loaded once no player wants it, before it may unload (once
    /// everything about it is on disk, `unload.rs`) (`chunk_unload_delay_ticks`).
    pub unload_delay_ticks: u32,
    /// Modified chunks kept in memory at most; an edit that would modify one more is refused
    /// (`max_modified_chunks`).
    pub max_modified_chunks: usize,
    /// New chunks one connection may modify (`max_modified_chunks_per_client`).
    pub max_modified_chunks_per_client: usize,
    /// Ticks before a chunk whose load failed for a passing reason is tried again
    /// (`chunk_load_retry_ticks`).
    pub load_retry_ticks: u32,
    /// Journal rows after which a chunk's next edit carries a checkpoint
    /// (`chunk_checkpoint_edits`).
    pub checkpoint_edits: usize,
    /// Checkpoints the scheduler adds to a tick, beyond the ones edits make due
    /// (`chunk_checkpoints_per_tick`).
    pub checkpoints_per_tick: usize,
    /// Ticks a chunk's journal may grow, from its first row, before the scheduler gives it a
    /// checkpoint (`chunk_checkpoint_age_ticks`).
    pub checkpoint_age_ticks: u32,
    /// Journal rows of all the loaded chunks past which the longest journals get checkpoints
    /// first (`max_journal_rows`).
    pub max_journal_rows: usize,
    /// Explored chunks held past their unload delay for their first save, at most
    /// (`max_unload_waits`).
    pub max_unload_waits: usize,
    /// Ticks the world's clock goes without being saved while nothing else is
    /// (`world_clock_save_interval_ticks`, ADR 0052).
    pub world_clock_save_interval_ticks: u32,
    /// The world's clock advances while nobody plays (`world_clock_runs_when_empty`, ADR 0052).
    pub world_clock_runs_when_empty: bool,
}

impl Default for WorldLimits {
    fn default() -> Self {
        Self {
            generation_tasks_per_tick: DEFAULT_GENERATION_TASKS_PER_TICK,
            generation_max_tasks: DEFAULT_GENERATION_MAX_TASKS,
            generation_results_per_tick: DEFAULT_GENERATION_RESULTS_PER_TICK,
            generation_threads: AUTO_GENERATION_THREADS,
            unload_delay_ticks: DEFAULT_UNLOAD_DELAY_TICKS,
            max_modified_chunks: DEFAULT_MAX_MODIFIED_CHUNKS,
            max_modified_chunks_per_client: DEFAULT_MAX_MODIFIED_CHUNKS_PER_CLIENT,
            load_retry_ticks: DEFAULT_LOAD_RETRY_TICKS,
            checkpoint_edits: DEFAULT_CHECKPOINT_EDITS,
            checkpoints_per_tick: DEFAULT_CHECKPOINTS_PER_TICK,
            checkpoint_age_ticks: DEFAULT_CHECKPOINT_AGE_TICKS,
            max_journal_rows: DEFAULT_MAX_JOURNAL_ROWS,
            max_unload_waits: DEFAULT_MAX_UNLOAD_WAITS,
            world_clock_save_interval_ticks: DEFAULT_WORLD_CLOCK_SAVE_INTERVAL_TICKS,
            world_clock_runs_when_empty: false,
        }
    }
}

impl WorldLimits {
    pub(super) fn tasks_per_tick(&self) -> usize {
        self.generation_tasks_per_tick
            .clamp(1, MAX_GENERATION_TASKS_PER_TICK)
    }

    pub(super) fn max_tasks(&self) -> usize {
        self.generation_max_tasks.clamp(1, MAX_GENERATION_MAX_TASKS)
    }

    pub(super) fn results_per_tick(&self) -> usize {
        self.generation_results_per_tick
            .clamp(1, MAX_GENERATION_RESULTS_PER_TICK)
    }

    /// The pool size: [`auto_generation_threads`] of this machine's cores when automatic
    /// (the integrated server sets its own, `ServerConfig::integrated_world_limits`),
    /// else the setting, at most [`MAX_GENERATION_THREADS`].
    pub(crate) fn generation_threads(&self) -> usize {
        match self.generation_threads {
            AUTO_GENERATION_THREADS => {
                auto_generation_threads(bevy::tasks::available_parallelism())
            }
            threads => threads.min(MAX_GENERATION_THREADS),
        }
    }

    pub(super) fn unload_delay_ticks(&self) -> u32 {
        self.unload_delay_ticks.clamp(1, MAX_UNLOAD_DELAY_TICKS)
    }

    pub(crate) fn load_retry_ticks(&self) -> u32 {
        self.load_retry_ticks.clamp(1, MAX_LOAD_RETRY_TICKS)
    }

    pub(crate) fn checkpoint_edits(&self) -> usize {
        self.checkpoint_edits.clamp(1, MAX_CHECKPOINT_EDITS)
    }

    pub(crate) fn checkpoints_per_tick(&self) -> usize {
        self.checkpoints_per_tick.clamp(1, MAX_CHECKPOINTS_PER_TICK)
    }

    pub(crate) fn checkpoint_age_ticks(&self) -> u32 {
        self.checkpoint_age_ticks.clamp(1, MAX_CHECKPOINT_AGE_TICKS)
    }

    pub(crate) fn max_journal_rows(&self) -> usize {
        self.max_journal_rows
            .clamp(MIN_JOURNAL_ROWS, MAX_JOURNAL_ROWS_TOTAL)
    }

    pub(crate) fn max_unload_waits(&self) -> usize {
        self.max_unload_waits.clamp(1, MAX_UNLOAD_WAITS)
    }

    pub(super) fn world_clock_save_interval_ticks(&self) -> u32 {
        self.world_clock_save_interval_ticks.clamp(
            MIN_WORLD_CLOCK_SAVE_INTERVAL_TICKS,
            MAX_WORLD_CLOCK_SAVE_INTERVAL_TICKS,
        )
    }

    /// Both caps, clamped to `1..=MAX_MODIFIED_CHUNKS`, the quota at most the global cap.
    pub fn modified_caps(&self) -> ModifiedCaps {
        let global = self.max_modified_chunks.clamp(1, MAX_MODIFIED_CHUNKS);
        ModifiedCaps {
            global,
            per_client: self.max_modified_chunks_per_client.clamp(1, global),
        }
    }
}

#[cfg(test)]
mod tests;
