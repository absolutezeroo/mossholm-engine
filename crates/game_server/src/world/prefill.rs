//! Prefilling a world (step S4b-5e of `reports/Chunk existence index.md`): writes the
//! generated cylinder around the spawn chunk into the world database as checkpoints, so a
//! benchmark (`cargo xtask fly-bench --seed N`) fills from a saved world, every acquire a
//! hit, without first flying over it (the server saves explored chunks itself since S4b-6).
//! A benchmark fixture for `examples/prefill_world.rs`, never called by the server.
//!
//! It never overwrites a saved chunk (that would replace players' edits with fresh terrain):
//! every chunk is looked up first and skipped when the database has it. Generation runs on
//! `threads` threads; one thread commits checkpoint-only ticks of [`BATCH`] chunks through
//! `call_blocking` (start-up style: no server app runs).

use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::Context;
use game_persistence::{Checkpoint, ChunkBlob, ChunkKey, Request, TickBatch};
use game_protocol::WorldToClient;
use game_voxel::{ChunkPos, ChunkRevision};
use game_worldgen::WorldGenerator;

use super::generation::generate;
use super::{ChunkGenerator, LoadedWorld, spawn_feet};

/// Checkpoints per committed tick.
pub const BATCH: usize = 64;
/// Largest radius and half-height accepted, in chunks: bounds the work and the arithmetic
/// (a cylinder of radius 64 and half-height 32 is about 840,000 chunks).
pub const MAX_RADIUS: i32 = 64;
pub const MAX_HALF_HEIGHT: i32 = 32;

/// What [`prefill_world`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefilled {
    /// The chunk the cylinder is centred on (the spawn point's).
    pub centre: ChunkPos,
    /// Chunks of the cylinder within the world.
    pub chunks: usize,
    /// Of those, the ones written now.
    pub written: usize,
    /// Of those, the ones the database already held (left untouched).
    pub kept: usize,
    pub elapsed: Duration,
}

/// The chunks of the cylinder of `radius` chunks and `half_height` around `centre`
/// (`dx² + dz² <= radius²`, `|dy| <= half_height`) that are in the world, in a fixed order.
/// Both are clamped to `0..=`[`MAX_RADIUS`] and `0..=`[`MAX_HALF_HEIGHT`].
pub fn cylinder(centre: ChunkPos, radius: i32, half_height: i32) -> Vec<ChunkPos> {
    let radius = radius.clamp(0, MAX_RADIUS);
    let half_height = half_height.clamp(0, MAX_HALF_HEIGHT);
    let mut chunks = Vec::new();
    for dy in -half_height..=half_height {
        for dz in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dz * dz > radius * radius {
                    continue;
                }
                let pos = ChunkPos::new(
                    centre.x.saturating_add(dx),
                    centre.y.saturating_add(dy),
                    centre.z.saturating_add(dz),
                );
                if pos.is_in_world() {
                    chunks.push(pos);
                }
            }
        }
    }
    chunks
}

/// Generates the cylinder of `radius` chunks and `half_height` around the spawn chunk of
/// `world` with `generator` (the world's own: its seed, settings and block ids) and writes
/// every chunk the database does not hold yet as a checkpoint at revision 0, generation on
/// `threads` threads. Start-up only: it blocks.
pub fn prefill_world(
    world: &mut LoadedWorld,
    generator: WorldGenerator,
    radius: i32,
    half_height: i32,
    threads: usize,
) -> anyhow::Result<Prefilled> {
    let started = Instant::now();
    let centre = spawn_feet(&generator).block().chunk();
    let wanted = cylinder(centre, radius, half_height);
    // Never overwrite a saved chunk: look every one up first (start-up, blocking).
    let mut missing = Vec::new();
    for &pos in &wanted {
        let key = ChunkKey::of(pos).context("a cylinder chunk outside the world")?;
        let saved = world
            .loads
            .0
            .load_blocking(key)
            .with_context(|| format!("looking up chunk {pos:?}"))?;
        if saved.is_none() {
            missing.push(pos);
        }
    }
    let kept = wanted.len() - missing.len();
    let generator = ChunkGenerator::new(Arc::new(generator));
    let threads = threads.max(1);
    let (sender, receiver) = mpsc::sync_channel::<anyhow::Result<Checkpoint>>(BATCH * 4);
    let written = std::thread::scope(|scope| -> anyhow::Result<usize> {
        for stripe in 0..threads {
            let sender = sender.clone();
            let (generator, missing) = (&generator, &missing);
            scope.spawn(move || {
                for &pos in missing.iter().skip(stripe).step_by(threads) {
                    // The receiver gone (an error stopped the writing): stop too.
                    if sender.send(checkpoint(generator, pos)).is_err() {
                        return;
                    }
                }
            });
        }
        drop(sender);
        let mut written = 0;
        let mut batch = Vec::with_capacity(BATCH);
        for checkpoint in receiver {
            batch.push(checkpoint?);
            if batch.len() == BATCH {
                written += commit(world, std::mem::take(&mut batch))?;
            }
        }
        written += commit(world, batch)?;
        Ok(written)
    })?;
    Ok(Prefilled {
        centre,
        chunks: wanted.len(),
        written,
        kept,
        elapsed: started.elapsed(),
    })
}

/// Chunk `pos` generated and encoded like the server does, as a checkpoint at revision 0.
fn checkpoint(generator: &ChunkGenerator, pos: ChunkPos) -> anyhow::Result<Checkpoint> {
    let (_, message) = generate(generator, pos).with_context(|| format!("generating {pos:?}"))?;
    let WorldToClient::ChunkData { payload, .. } = message else {
        anyhow::bail!("generating {pos:?} gave no chunk data");
    };
    Ok(Checkpoint {
        chunk: ChunkKey::of(pos).context("a cylinder chunk outside the world")?,
        revision: ChunkRevision(0),
        blob: ChunkBlob::from_payload(&payload)
            .with_context(|| format!("chunk {pos:?} too large for the database"))?,
    })
}

/// Commits `checkpoints` as one checkpoint-only tick; returns how many.
fn commit(world: &mut LoadedWorld, checkpoints: Vec<Checkpoint>) -> anyhow::Result<usize> {
    if checkpoints.is_empty() {
        return Ok(0);
    }
    let count = checkpoints.len();
    world
        .database
        .0
        .call_blocking(Request::CommitTick(TickBatch {
            edits: Vec::new(),
            checkpoints,
            ..Default::default()
        }))
        .context("committing prefilled chunks")?;
    Ok(count)
}

#[cfg(test)]
mod tests;
