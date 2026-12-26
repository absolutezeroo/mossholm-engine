//! The far view's mesher (ADR 0046): a [`SurfaceTile`] as quads in **sample units**, so the
//! client draws it with the terrain's packed vertex and the tile's 2^level scale in its
//! transform. Each drawn sample is a column of ground: its top face (merged in two dimensions with
//! the samples of the same height and block), and its sides down to a lower neighbour (merged
//! along rows). Where its top hangs over the ground (`Under::hanging`), that is an overhang above the
//! column: its top, and its sides less what the neighbour's column and overhang hide; its underside
//! is not drawn, no eye far away being under it. A tile is meshed alone, so what stands beyond its border is not known: there a
//! side goes down to a skirt a sample under the tile's lowest one, then one wall goes on at
//! least `SKIRT_DEPTH` deep. The full chunks may also end inside a tile, along a chunk's
//! border, and their ground there is not the samples': on such a line both sides go down to the
//! skirt. The mesh is cut in vertical **slices** of 32 samples (a tile's span), each slice's
//! positions within `0..=32` like a chunk's: a tall tile is several meshes. Sky light 15, no
//! block light, no AO, no random rotation.
//!
//! A fluid's top lies as low in its cell as a source's does near ([`fluid_drop`]), and a top drawn
//! blended near is marked [`FaceFlags::SEEN_THROUGH`]: its light, always the open sky's, gives way
//! to what is seen through it ([`SeenBottom`]). Where a full chunk may end, a fluid's side is seen
//! through that chunk's own fluid, where its bottom would be: marked too, it stands for the bottom
//! alone, and goes down as deep as the tile's border does. Any other side is drawn as an opaque face.

use std::collections::BTreeMap;

use super::mesh::quad_indices;
use super::{ChunkMesh, FACES, FaceAxes};
use crate::appearance::{BlockAppearances, FaceFlags, FaceTexture};
use crate::chunk::storage::BlockId;
use crate::far::{SurfaceTile, TILE_SAMPLES, TileKey, Top, Under};
use crate::fluid::FluidState;
use crate::light::MAX_LIGHT_LEVEL;
use crate::spatial::coords::CHUNK_SIZE;
use crate::spatial::raycast::Face;

/// How far under its lowest sample a tile's border goes down at least, in blocks. The steepest
/// ground of the shipped generator falls about 10 blocks under a neighbour tile's lowest sample
/// (estimated), more where a fine tile holds only the tops of tall features. The wall goes on to
/// the bottom of the slice it ends in, which costs nothing; a larger depth gives more tiles one
/// more slice, so one more entity. A pit dug deeper along a border may still show a gap.
const SKIRT_DEPTH: i32 = 32;
/// The coarsest level of a tile the full chunks may end inside: they reach 32 columns, and the
/// server sends levels 1 and 2 within 48 (`game_server`'s `far::rings`).
const CHUNK_EDGE_LEVEL: u8 = 2;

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

/// What is seen through a face marked [`FaceFlags::SEEN_THROUGH`], in the four bytes of its
/// vertices' light (little endian); all zero: not known. Mirrored by the client's terrain shader.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SeenBottom {
    /// The texture's layer number, on 12 bits.
    pub layer: u16,
    /// Its tint in sRGB, white without one; 5 bits a channel are kept.
    pub tint: [u8; 3],
    /// The sky light it gets, 0 to 15.
    pub sky_light: u8,
}

impl SeenBottom {
    pub const TINT_SHIFT: u32 = 12;
    pub const TINT_BITS: u32 = 5;
    pub const SKY_SHIFT: u32 = 27;
    /// Set in every bottom: none is all zero.
    pub const KNOWN: u32 = 1 << 31;

    #[must_use]
    pub fn pack(self) -> [u8; 4] {
        let [red, green, blue] = self.tint.map(|c| u32::from(c) >> (8 - Self::TINT_BITS));
        let tint = red | green << Self::TINT_BITS | blue << (2 * Self::TINT_BITS);
        let bits = Self::KNOWN
            | u32::from(self.layer) & ((1 << Self::TINT_SHIFT) - 1)
            | tint << Self::TINT_SHIFT
            | u32::from(self.sky_light.min(MAX_LIGHT_LEVEL)) << Self::SKY_SHIFT;
        bits.to_le_bytes()
    }
}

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
    // The ground column of a sample: its top, or what that hangs over.
    let at = |sx: usize, sz: usize| {
        let top = tile.get(sx, sz);
        tile.under(sx, sz)
            .ground(top)
            .map_or(top, |(_, ground)| ground)
    };
    // The block heights a sample's overhang goes between, if its top hangs.
    let overhang = |sx: usize, sz: usize| {
        let top = tile.get(sx, sz);
        let (lowest, _) = tile.under(sx, sz).ground(top)?;
        Some((lowest, i32::from(top.height) + 1))
    };
    // What is seen through a sample's ground: nothing is told under an overhang's.
    let bottom = |sx: usize, sz: usize| match overhang(sx, sz) {
        None => tile.under(sx, sz),
        Some(_) => Under::NOTHING,
    };
    let lowest = (0..n * n)
        .map(|i| (at(i % n, i / n), bottom(i % n, i / n)))
        .filter(|(top, _)| drawn(*top))
        .min_by_key(|(top, _)| top.height);
    let ground = lowest.map_or(0, |(lowest, _)| i32::from(lowest.height) + 1);
    let skirt = ground - key.cell();
    let foot = (ground - SKIRT_DEPTH).div_euclid(key.span()) * key.span();

    mesher.tops(|sx, sz| {
        let top = at(sx, sz);
        drawn(top).then_some((top, bottom(sx, sz)))
    });
    mesher.tops(|sx, sz| overhang(sx, sz).map(|_| (tile.get(sx, sz), Under::NOTHING)));

    // Sides: for each face direction, each line of samples along the face's run axis, runs of
    // equal (bottom, top, block, what is seen through it) merged.
    let open_every = if key.level() <= CHUNK_EDGE_LEVEL {
        (CHUNK_SIZE / key.cell()) as usize
    } else {
        n
    };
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
            // Whether these faces look at another tile, or maybe at a full chunk.
            let open = (line + usize::from(dx + dz > 0)).is_multiple_of(open_every);
            let mut run: Option<(usize, usize, Side)> = None;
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
                        let seen =
                            (open && looks.is_fluid(top.block)).then(|| bottom(sx, sz).block());
                        let below = if seen.is_some() {
                            // The tile's border has a wall of its own under the skirt.
                            if (1..n).contains(&(line + usize::from(dx + dz > 0))) {
                                foot
                            } else {
                                skirt
                            }
                        } else if open {
                            skirt
                        } else {
                            // The tile's own border is open: this is inside it.
                            let (nx, nz) = (sx as isize + dx, sz as isize + dz);
                            let other = at(nx as usize, nz as usize);
                            if drawn(other) {
                                // Down to a fluid's lowered surface: a whole block, hidden under
                                // it. A fluid as high is lowered as much.
                                let lowered = fluid_drop(looks, other.block, key.cell()) > 0.0
                                    && (!looks.is_fluid(top.block) || other.height < top.height);
                                i32::from(other.height) + i32::from(!lowered)
                            } else {
                                skirt
                            }
                        };
                        let up = i32::from(top.height) + 1;
                        (below < up).then_some(Side {
                            low: below,
                            high: up,
                            block: top.block,
                            seen,
                        })
                    })
                    .flatten();
                match (run, side) {
                    (Some((start, len, side)), Some(next)) if side == next => {
                        run = Some((start, len + 1, side));
                    }
                    (previous, next) => {
                        if let Some((start, len, side)) = previous {
                            let drop = fluid_drop(looks, side.block, key.cell());
                            mesher.side(face, line, start, len, side, drop);
                        }
                        run = next.map(|side| (step, 1, side));
                    }
                }
            }
        }
    }
    // The overhangs' sides: what neither the column nor the overhang beside hides, all of it where
    // a full chunk may be. Two pieces at most, over and under the overhang beside; runs of equal
    // ones merged.
    for face in [Face::NegX, Face::PosX, Face::NegZ, Face::PosZ] {
        let [dx, _, dz] = face.offset();
        let runs_along_x = dx == 0;
        for line in 0..n {
            let open = (line + usize::from(dx + dz > 0)).is_multiple_of(open_every);
            let pieces = |step: usize| -> [Option<Side>; 2] {
                let (sx, sz) = if runs_along_x {
                    (step, line)
                } else {
                    (line, step)
                };
                if step >= n {
                    return [None; 2];
                }
                let Some((low, high)) = overhang(sx, sz) else {
                    return [None; 2];
                };
                let block = tile.get(sx, sz).block;
                let piece = |low: i32, high: i32| {
                    (low < high).then_some(Side {
                        low,
                        high,
                        block,
                        seen: None,
                    })
                };
                // An open line is the tile's own border, or inside it: past this, inside.
                let beside = sx
                    .checked_add_signed(dx as isize)
                    .zip(sz.checked_add_signed(dz as isize))
                    .filter(|_| !open);
                let Some((bx, bz)) = beside else {
                    return [piece(low, high), None];
                };
                let ground = at(bx, bz);
                let low = if drawn(ground) {
                    let lowered = fluid_drop(looks, ground.block, key.cell()) > 0.0;
                    low.max(i32::from(ground.height) + i32::from(!lowered))
                } else {
                    low
                };
                match overhang(bx, bz) {
                    Some((under, over)) => {
                        [piece(low.max(over), high), piece(low, high.min(under))]
                    }
                    None => [piece(low, high), None],
                }
            };
            for which in 0..2 {
                let mut start = 0;
                while start < n {
                    let piece = pieces(start)[which];
                    let mut end = start + 1;
                    while end < n && pieces(end)[which] == piece {
                        end += 1;
                    }
                    if let Some(side) = piece {
                        mesher.side(face, line, start, end - start, side, 0.0);
                    }
                    start = end;
                }
            }
        }
    }
    // The walls under the skirts of the tile's border, of the lowest sample's block: one quad a
    // side in each slice, whatever the samples above.
    if let Some((ground, under)) = lowest {
        let wall = Side {
            low: foot,
            high: skirt,
            block: ground.block,
            seen: looks.is_fluid(ground.block).then(|| under.block()),
        };
        for (face, line) in [
            (Face::NegX, 0),
            (Face::PosX, n - 1),
            (Face::NegZ, 0),
            (Face::PosZ, n - 1),
        ] {
            let runs_along_x = matches!(face, Face::NegZ | Face::PosZ);
            let stands = |step: usize| {
                drawn(if runs_along_x {
                    at(step, line)
                } else {
                    at(line, step)
                })
            };
            let mut step = 0;
            while step < n {
                let start = step;
                while step < n && stands(step) {
                    step += 1;
                }
                if step > start {
                    // It begins where the sides end, not at a surface.
                    mesher.side(face, line, start, step - start, wall, 0.0);
                }
                step += 1;
            }
        }
    }
    mesher
        .slices
        .into_iter()
        .map(|(slice, mesh)| SurfaceSlice { slice, mesh })
        .collect()
}

/// The side of a sample: the block heights it goes between.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Side {
    low: i32,
    high: i32,
    block: BlockId,
    /// Of a fluid where a full chunk may end: its bottom, which it stands for (air: not known).
    seen: Option<BlockId>,
}

struct Mesher<'a> {
    cell: i32,
    span: i32,
    looks: &'a BlockAppearances,
    slices: BTreeMap<i32, ChunkMesh>,
}

impl Mesher<'_> {
    /// The top faces of the samples `top` gives, each with what is under it, merged in two
    /// dimensions where both are the same.
    fn tops(&mut self, top: impl Fn(usize, usize) -> Option<(Top, Under)>) {
        let n = TILE_SAMPLES;
        let mut used = vec![false; n * n];
        for sz in 0..n {
            for sx in 0..n {
                let sample = top(sx, sz);
                let Some((own, under)) = sample.filter(|_| !used[sx + n * sz]) else {
                    continue;
                };
                let same =
                    |x: usize, z: usize, used: &[bool]| !used[x + n * z] && top(x, z) == sample;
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
                let y = i32::from(own.height) + 1;
                self.quad(
                    Face::PosY,
                    [sx as i32, y, sz as i32],
                    [(sx + w) as i32, y, (sz + h) as i32],
                    own.block,
                    fluid_drop(self.looks, own.block, self.cell),
                    Some(under.block()),
                );
            }
        }
    }

    /// The quad of `side` over a run of `len` samples from `start` on `line`, its top `drop` samples
    /// lower, cut at slice boundaries.
    fn side(&mut self, face: Face, line: usize, start: usize, len: usize, side: Side, drop: f32) {
        let runs_along_x = matches!(face, Face::NegZ | Face::PosZ);
        let (bottom, top) = (side.low, side.high);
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
        self.quad(face, min, max, side.block, drop, side.seen);
    }

    /// The quad of `face` over the box from `min` to `max` (x and z in samples, y in blocks),
    /// flat along the face's normal, its top `drop` samples lower, cut into the slices it crosses.
    /// `seen` is what is seen through it if it lets anything (air: not known), `None` where it is
    /// drawn as an opaque face.
    fn quad(
        &mut self,
        face: Face,
        min: [i32; 3],
        max: [i32; 3],
        block: BlockId,
        drop: f32,
        seen: Option<BlockId>,
    ) {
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
        let mut texture = self.texture(block, face);
        let lets = self.looks.is_translucent(block) || self.looks.fluid(block).translucent;
        let light = match seen.filter(|_| lets) {
            Some(bottom) => {
                texture.flags = texture.flags.union(FaceFlags::SEEN_THROUGH);
                self.bottom(bottom, block)
            }
            None => SKY_ONLY,
        };
        for slice in first..=last {
            let base = slice * self.span;
            let (lo, hi) = if face == Face::PosY {
                (min[1], max[1])
            } else {
                (min[1].max(base), max[1].min(base + self.span))
            };
            // Heights in samples from the slice's bottom: whole sixteenths while 2^level <= 16.
            let y = |blocks: i32| (blocks - base) as f32 / self.cell as f32;
            let hi_y = if hi == max[1] { y(hi) - drop } else { y(hi) };
            let lo_y = if face == Face::PosY { hi_y } else { y(lo) };
            let lo_f = [min[0] as f32, lo_y, min[2] as f32];
            let hi_f = [max[0] as f32, hi_y, max[2] as f32];
            let mesh = self.slices.entry(slice).or_default();
            push(mesh, axes, lo_f, hi_f, block, texture, light);
        }
    }

    /// The block's look on `face`, without random rotation (a sample is many blocks).
    fn texture(&self, block: BlockId, face: Face) -> FaceTexture {
        let mut texture = self.looks.get(block).face(face);
        texture.flags = FaceFlags(texture.flags.0 & !FaceFlags::RANDOM_ROTATION.0);
        self.looks.joined_everywhere(block, texture)
    }

    /// `bottom`, seen through `over`, in place of a light.
    fn bottom(&self, bottom: BlockId, over: BlockId) -> [u8; 4] {
        if bottom == BlockId::AIR {
            return [0; 4];
        }
        let texture = self.texture(bottom, Face::PosY);
        SeenBottom {
            layer: texture.layer,
            tint: if texture.flags.contains(FaceFlags::TINTED) {
                self.looks.get(bottom).tint
            } else {
                [u8::MAX; 3]
            },
            sky_light: self.looks.fluid(over).sky_light,
        }
        .pack()
    }
}

/// How far under the top of its cell the surface of `block` lies, in samples of `cell` blocks: a
/// fluid's as a source's near, to the packed vertex's sixteenth of a sample below (nothing from
/// level 2 on, too far for it to show); 0 for any other block.
fn fluid_drop(looks: &BlockAppearances, block: BlockId, cell: i32) -> f32 {
    if !looks.is_fluid(block) {
        return 0.0;
    }
    let source = FluidState {
        level: 0,
        falling: false,
    };
    let sixteenths = 16 - i32::from(source.surface());
    (sixteenths / cell) as f32 / 16.0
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
    light: [u8; 4],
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
    // At most 1,024 samples × 14 quads × 4 vertices × a few slices: far below 2^32.
    let first = mesh.positions.len() as u32;
    for corner in corners {
        mesh.positions.push(corner);
        mesh.normals.push(normal);
        mesh.uvs
            .push([dot(corner, axes.tex_u), dot(corner, axes.tex_v)]);
        mesh.ao.push(OPEN_AO);
        mesh.light.push(light);
        mesh.blocks.push(block);
        mesh.textures.push(texture);
    }
    mesh.indices
        .extend(quad_indices([OPEN_AO; 4], [light; 4]).map(|i| first + i));
}
