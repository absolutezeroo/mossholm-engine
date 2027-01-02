//! `game/merging`: how the faces of a chunk merge and what stops them, worked out when it is asked, whatever F3 shows.
//!
//! - `{"chunk": [x, y, z]}`, in chunks: how many faces and quads, and how many blocks of side each thing stops;
//! - `{"block": [x, y, z]}`: the same of its chunk, and `faces`, each merged face that one of the block's is in: where it
//!   begins, how far it goes, and what stops it on each side, with the block past it.
//!
//! A side between two faces is counted once in the chunk, and told of each face. Only full cubes are explained. The
//! chunk is meshed once more, on the main thread: a few milliseconds, so never during a measure of frame times.

use bevy::prelude::*;
use bevy_remote::{BrpError, BrpResult};
use game_sim::Blocks;
use game_voxel::mesher::merged_faces;
use game_voxel::{BlockPos, ChunkPos};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{add_method, invalid_params, parse_params, to_result};
use crate::debug::merging::report::{ChunkMerging, FaceMerging};
use crate::terrain::chunks::ChunkCounter;

pub const METHOD: &str = "game/merging";

pub fn plugin(app: &mut App) {
    add_method(app, METHOD, merging);
}

#[derive(Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(deny_unknown_fields)]
struct Params {
    chunk: Option<[i32; 3]>,
    block: Option<[i32; 3]>,
}

#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
enum MergingError {
    #[error("give either `chunk`, in chunks, or `block`")]
    Place,
    #[error("out of the world")]
    Outside,
    #[error("chunk {0} {1} {2} or one of its neighbours is not loaded")]
    NotLoaded(i32, i32, i32),
}

impl From<MergingError> for BrpError {
    fn from(error: MergingError) -> Self {
        invalid_params(error)
    }
}

impl Params {
    fn place(&self) -> Result<(ChunkPos, Option<BlockPos>), MergingError> {
        let (chunk, block) = match (self.chunk, self.block) {
            (Some([x, y, z]), None) => (ChunkPos::new(x, y, z), None),
            (None, Some([x, y, z])) => {
                let block = BlockPos::new(x, y, z);
                (block.chunk(), Some(block))
            }
            _ => return Err(MergingError::Place),
        };
        if !chunk.is_in_world() {
            return Err(MergingError::Outside);
        }
        Ok((chunk, block))
    }
}

#[derive(Serialize, Debug)]
struct Answer {
    chunk: ChunkMerging,
    /// Of the block asked about; empty for one that is no full cube, or of which nothing is seen.
    #[serde(skip_serializing_if = "Option::is_none")]
    faces: Option<Vec<FaceMerging>>,
}

fn merging(
    In(params): In<Option<Value>>,
    mut counter: ChunkCounter<'_, '_>,
    blocks: Option<Res<'_, Blocks>>,
) -> BrpResult {
    let params: Params = parse_params(params)?;
    let (chunk, block) = params.place()?;
    let not_loaded = MergingError::NotLoaded(chunk.x, chunk.y, chunk.z);
    let work = counter.work(chunk, merged_faces).ok_or(not_loaded)?;
    let faces = work();
    let registry = blocks.as_ref().map(|blocks| &blocks.0);
    to_result(&Answer {
        chunk: ChunkMerging::of(chunk, &faces),
        faces: block.map(|block| FaceMerging::at(block, &faces, registry)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_place_is_asked_for_and_it_is_in_the_world() {
        let place = |params: &str| {
            let params: Params = serde_json::from_str(params).unwrap();
            params.place()
        };
        let chunk = ChunkPos::new(0, -1, 2);
        assert_eq!(place(r#"{"chunk": [0, -1, 2]}"#), Ok((chunk, None)));
        let block = BlockPos::new(3, -1, 64);
        assert_eq!(place(r#"{"block": [3, -1, 64]}"#), Ok((chunk, Some(block))));
        for wrong in ["{}", r#"{"chunk": [0, 0, 0], "block": [0, 0, 0]}"#] {
            assert_eq!(place(wrong), Err(MergingError::Place), "{wrong}");
        }
        let far = format!(r#"{{"block": [{}, 0, 0]}}"#, i32::MAX);
        assert_eq!(place(&far), Err(MergingError::Outside));
    }
}
