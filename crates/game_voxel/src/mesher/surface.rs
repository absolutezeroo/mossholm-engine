//! The far view's mesher (ADR 0046): a [`SurfaceTile`] as quads in **sample units**, so the
//! client draws it with the terrain's packed vertex and the tile's 2^level scale in its
//! transform. Each drawn sample is a column: its top face (merged in two dimensions with the
//! samples of the same height and block), and its sides down to a lower neighbour (merged
//! along rows); a side with no drawn neighbour inside the tile goes down to a skirt under the
//! tile's lowest sample, so neighbouring tiles and the full chunks never show a crack. The
//! mesh is cut in vertical **slices** of 32 samples (a tile's span), each slice's positions
//! within `0..=32` like a chunk's: a tall tile is several meshes. Sky light 15, no block
//! light, no AO, no random rotation.

use std::collections::BTreeMap;

use super::{ChunkMesh, FACES, FaceAxes, quad_indices};
use crate::appearance::{BlockAppearances, FaceFlags, FaceTexture};
use crate::chunk::storage::BlockId;
use crate::far::{SurfaceTile, TILE_SAMPLES, TileKey, Top};
use crate::light::MAX_LIGHT_LEVEL;
use crate::spatial::raycast::Face;

/// One vertical slice of a tile's mesh: blocks from `slice × span` to `(slice + 1) × span`
/// (span = the tile's side in blocks), positions in samples from that bottom.
#[derive(Clone, Debug, Default)]
pub struct SurfaceSlice {
    pub slice: i32,
    pub mesh: ChunkMesh,
}

/// Every vertex: open (no AO), under the open sky, no block light.
const OPEN_AO: u8 = 3;
const SKY_ONLY: [u8; 4] = [0, 0, 0, MAX_LIGHT_LEVEL * 17];

/// The tile's mesh, one [`SurfaceSlice`] per vertical slice holding a quad, by slice.
#[must_use]
pub fn mesh_surface_tile(
    tile: &SurfaceTile,
    key: TileKey,
    looks: &BlockAppearances,
) -> Vec<SurfaceSlice> {
    let mut mesher = Mesher {
        cell: key.cell(),
        span: key.span(),
        looks,
        slices: BTreeMap::new(),
    };
    let n = TILE_SAMPLES;
    let drawn = |top: Top| top.block != BlockId::AIR;
    let at = |sx: usize, sz: usize| tile.get(sx, sz);
    let skirt = tile
        .tops()
        .iter()
        .filter(|t| drawn(**t))
        .map(|t| i32::from(t.height))
        .min()
        .map_or(0, |lowest| lowest + 1 - key.cell());

    // Tops, merged in two dimensions on (height, block).
    let mut used = vec![false; n * n];
    for sz in 0..n {
        for sx in 0..n {
            let top = at(sx, sz);
            if used[sx + n * sz] || !drawn(top) {
                continue;
            }
            let same = |x: usize, z: usize, used: &[bool]| !used[x + n * z] && at(x, z) == top;
            let mut w = 1;
            while sx + w < n && same(sx + w, sz, &used) {
                w += 1;
            }
            let mut h = 1;
            while sz + h < n && (sx..sx + w).all(|x| same(x, sz + h, &used)) {
                h += 1;
            }
            for z in sz..sz + h {
                for x in sx..sx + w {
                    used[x + n * z] = true;
                }
            }
            let y = i32::from(top.height) + 1;
            mesher.quad(
                Face::PosY,
                [sx as i32, y, sz as i32],
                [(sx + w) as i32, y, (sz + h) as i32],
                top.block,
            );
        }
    }

    // Sides: for each face direction, each line of samples along the face's run axis, runs of
    // equal (bottom, top, block) merged.
    for face in [Face::NegX, Face::PosX, Face::NegZ, Face::PosZ] {
        let (dx, dz): (isize, isize) = match face {
            Face::NegX => (-1, 0),
            Face::PosX => (1, 0),
            Face::NegZ => (0, -1),
            _ => (0, 1),
        };
        // Along x for ±Z faces, along z for ±X faces.
        let runs_along_x = dx == 0;
        for line in 0..n {
            let mut run: Option<(usize, usize, i32, i32, BlockId)> = None;
            for step in 0..=n {
                let side = (step < n)
                    .then(|| {
                        let (sx, sz) = if runs_along_x {
                            (step, line)
                        } else {
                            (line, step)
                        };
                        let top = at(sx, sz);
                        if !drawn(top) {
                            return None;
                        }
                        let (nx, nz) = (sx as isize + dx, sz as isize + dz);
                        let neighbour =
                            (0..n as isize).contains(&nx) && (0..n as isize).contains(&nz);
                        let below = if neighbour {
                            let other = at(nx as usize, nz as usize);
                            if drawn(other) {
                                i32::from(other.height) + 1
                            } else {
                                skirt
                            }
                        } else {
                            skirt
                        };
                        let up = i32::from(top.height) + 1;
                        (below < up).then_some((below, up, top.block))
                    })
                    .flatten();
                match (run, side) {
                    (Some((start, len, b, u, block)), Some((b2, u2, block2)))
                        if b == b2 && u == u2 && block == block2 =>
                    {
                        run = Some((start, len + 1, b, u, block));
                    }
                    (previous, next) => {
                        if let Some((start, len, b, u, block)) = previous {
                            mesher.side(face, runs_along_x, line, start, len, b, u, block);
                        }
                        run = next.map(|(b, u, block)| (step, 1, b, u, block));
                    }
                }
            }
        }
    }
    mesher
        .slices
        .into_iter()
        .map(|(slice, mesh)| SurfaceSlice { slice, mesh })
        .collect()
}

struct Mesher<'a> {
    cell: i32,
    span: i32,
    looks: &'a BlockAppearances,
    slices: BTreeMap<i32, ChunkMesh>,
}

impl Mesher<'_> {
    /// The side quad of a run of `len` samples from `start` on `line`, from block height
    /// `bottom` to `top`, cut at slice boundaries.
    #[expect(
        clippy::too_many_arguments,
        reason = "one run's geometry, read where it is found"
    )]
    fn side(
        &mut self,
        face: Face,
        runs_along_x: bool,
        line: usize,
        start: usize,
        len: usize,
        bottom: i32,
        top: i32,
        block: BlockId,
    ) {
        let (line, start, end) = (line as i32, start as i32, (start + len) as i32);
        // The face's plane: the sample's far side for a positive face.
        let plane = match face {
            Face::PosX | Face::PosZ => line + 1,
            _ => line,
        };
        let (min, max) = if runs_along_x {
            ([start, bottom, plane], [end, top, plane])
        } else {
            ([plane, bottom, start], [plane, top, end])
        };
        self.quad(face, min, max, block);
    }

    /// The quad of `face` over the box from `min` to `max` (x and z in samples, y in blocks),
    /// flat along the face's normal, cut into the slices it crosses.
    fn quad(&mut self, face: Face, min: [i32; 3], max: [i32; 3], block: BlockId) {
        let Some(axes) = FACES.iter().find(|axes| axes.face == face) else {
            return;
        };
        let first = if face == Face::PosY {
            // A top at block height y belongs to the slice of its block, y - 1.
            (min[1] - 1).div_euclid(self.span)
        } else {
            min[1].div_euclid(self.span)
        };
        let last = if face == Face::PosY {
            first
        } else {
            (max[1] - 1).div_euclid(self.span)
        };
        let texture = self.texture(block, face);
        for slice in first..=last {
            let base = slice * self.span;
            let (lo, hi) = if face == Face::PosY {
                (min[1], max[1])
            } else {
                (min[1].max(base), max[1].min(base + self.span))
            };
            // Heights in samples from the slice's bottom: whole sixteenths while 2^level <= 16.
            let y = |blocks: i32| (blocks - base) as f32 / self.cell as f32;
            let lo_f = [min[0] as f32, y(lo), min[2] as f32];
            let hi_f = [max[0] as f32, y(hi), max[2] as f32];
            let mesh = self.slices.entry(slice).or_default();
            push(mesh, axes, lo_f, hi_f, block, texture);
        }
    }

    /// The block's look on `face`, without random rotation (a sample is many blocks).
    fn texture(&self, block: BlockId, face: Face) -> FaceTexture {
        let mut texture = self.looks.get(block).face(face);
        texture.flags = FaceFlags(texture.flags.0 & !FaceFlags::RANDOM_ROTATION.0);
        self.looks.joined_everywhere(block, texture)
    }
}

/// Appends the quad of `axes.face` on the box `lo..hi` (a plane along the normal), corners
/// counter-clockwise seen from outside as the chunk meshers wind them.
fn push(
    mesh: &mut ChunkMesh,
    axes: &FaceAxes,
    lo: [f32; 3],
    hi: [f32; 3],
    block: BlockId,
    texture: FaceTexture,
) {
    let along =
        |axis: [i32; 3]| -> [f32; 3] { std::array::from_fn(|i| axis[i] as f32 * (hi[i] - lo[i])) };
    let (du, dv) = (along(axes.u), along(axes.v));
    let add = |a: [f32; 3], b: [f32; 3]| [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
    let corners = [lo, add(lo, du), add(add(lo, du), dv), add(lo, dv)];
    let normal = axes.face.offset().map(|c| c as f32);
    let dot = |p: [f32; 3], axis: [i32; 3]| {
        p[0] * axis[0] as f32 + p[1] * axis[1] as f32 + p[2] * axis[2] as f32
    };
    // At most 1,024 samples × 5 quads × 4 vertices × a few slices: far below 2^32.
    let first = mesh.positions.len() as u32;
    for corner in corners {
        mesh.positions.push(corner);
        mesh.normals.push(normal);
        mesh.uvs
            .push([dot(corner, axes.tex_u), dot(corner, axes.tex_v)]);
        mesh.ao.push(OPEN_AO);
        mesh.light.push(SKY_ONLY);
        mesh.blocks.push(block);
        mesh.textures.push(texture);
    }
    mesh.indices
        .extend(quad_indices([OPEN_AO; 4], [SKY_ONLY; 4]).map(|i| first + i));
}
