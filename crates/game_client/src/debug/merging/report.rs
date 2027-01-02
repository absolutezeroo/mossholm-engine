//! What is told of merged faces: of a whole chunk ([`ChunkMerging`]), and of one face ([`FaceMerging`]). Written by
//! the panel, and sent by `game/merging`.

use game_voxel::mesher::{MergedFaces, Side, Stop};
use game_voxel::{BlockPos, BlockRegistry, CHUNK_SIZE, ChunkPos, Face};
use serde::{Serialize, Serializer};

use crate::debug::overlay::lines::face_name;

/// What stops a face, in a few words.
pub fn words(stop: Stop) -> &'static str {
    match stop {
        Stop::Nothing => "nothing past it",
        Stop::Chunk => "edge of the chunk",
        Stop::Look => "another picture",
        Stop::Tint => "another tint",
        Stop::Occlusion => "corner shade",
        Stop::Light => "light",
        Stop::Shading => "shade and light",
        Stop::Cut => "alike, no rectangle",
    }
}

fn say_stop<S: Serializer>(stop: &Stop, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(words(*stop))
}

fn say_face<S: Serializer>(face: &Face, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(face_name(*face))
}

/// How many blocks of side a thing stops.
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stopped {
    #[serde(serialize_with = "say_stop")]
    pub by: Stop,
    pub blocks: u64,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct ChunkMerging {
    pub chunk: [i32; 3],
    /// The faces of full cubes that are seen, and the quads they are drawn with.
    pub faces: u64,
    pub quads: u64,
    /// The quads of the shapes and of the fluids, which are not explained.
    pub others: usize,
    /// In the order of [`Stop::ALL`], a side between two faces counted once.
    pub stopped: Vec<Stopped>,
}

impl ChunkMerging {
    pub fn of(chunk: ChunkPos, faces: &MergedFaces) -> Self {
        let stopped = faces.stops().map(|(by, blocks)| Stopped { by, blocks });
        Self {
            chunk: [chunk.x, chunk.y, chunk.z],
            faces: faces.cubes.iter().map(|one| u64::from(one.cells())).sum(),
            quads: faces.cubes.len() as u64,
            others: faces.others.len(),
            stopped: stopped.to_vec(),
        }
    }
}

/// A part of a side, and the block past it.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct SidePart {
    #[serde(serialize_with = "say_face")]
    pub toward: Face,
    #[serde(serialize_with = "say_stop")]
    pub stopped_by: Stop,
    pub blocks: u32,
    pub beyond: Option<String>,
}

/// A merged face: where it begins in the world, how far it goes, and what stops it all around.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct FaceMerging {
    #[serde(serialize_with = "say_face")]
    pub face: Face,
    pub from: [i32; 3],
    /// Blocks along x, y and z.
    pub span: [i32; 3],
    /// The name of its first block: others that look alike may be in it.
    pub block: String,
    pub sides: Vec<SidePart>,
}

impl FaceMerging {
    /// Those the faces of the cube at `block` are in, among `faces`, which are those of its chunk.
    pub fn at(block: BlockPos, faces: &MergedFaces, registry: Option<&BlockRegistry>) -> Vec<Self> {
        let (chunk, local) = block.split();
        let cell = [local.x(), local.y(), local.z()].map(i32::from);
        let corner = [chunk.x, chunk.y, chunk.z].map(|along| along * CHUNK_SIZE);
        let name = |id| {
            let name = registry.and_then(|registry| registry.name(id));
            name.unwrap_or("?").to_owned()
        };
        let part = |side: &Side| SidePart {
            toward: side.toward,
            stopped_by: side.stop,
            blocks: side.length(),
            beyond: side.beyond.map(name),
        };
        let of_it = faces.cubes.iter().filter(|face| face.covers(cell));
        of_it
            .map(|face| Self {
                face: face.face,
                from: [0, 1, 2].map(|axis| corner[axis] + face.cell[axis]),
                span: face.span,
                block: name(face.block),
                sides: face.sides.iter().map(part).collect(),
            })
            .collect()
    }
}
