//! Merges the faces of the blocks drawn as boxes: a straight stem of six cells is four long faces
//! and its ends, not twenty-four; a floor of half cells is one top.
//!
//! [`push_boxes`](crate::mesher::boxes::push_boxes) writes each box's faces as if it were alone.
//! Such a face has no occlusion and one light over all of it, its cell's (ADR 0042), so two of them
//! in one plane, with the same look and the same light, that share a whole edge draw the same
//! pixels as the rectangle they make: its texture runs on, being laid by position. They are joined
//! along one direction of the plane, then along the other, whichever cells they are of: also a
//! branch's core with its arm, inside one.
//!
//! A face drawn away from its place ([`ChunkMesh::moved`]) says so by its number, and stays alone.

use super::axis_of;
use crate::appearance::BlockAppearances;
use crate::mesher::mesh::{ChunkMesh, quad_indices};
use crate::mesher::{FACES, FaceAxes};
use crate::registry::{BlockFlags, BlockRegistry};

/// Sixteenths in a block: what the corners of boxes are on.
const SIXTEENTHS: f32 = 16.0;

/// A face of a box, or several joined.
#[derive(Clone, Copy)]
struct BoxFace {
    /// All that two faces must share but their light: the image and its flags, the tint, the
    /// bucket, the direction and the plane.
    look: u64,
    light: u32,
    /// Its lowest and its highest corner along the face's `u` and `v`, in sixteenths.
    from: [u16; 2],
    to: [u16; 2],
    /// The quad it began as: that of its lowest corner.
    quad: u32,
}

impl BoxFace {
    /// The number in [`FACES`] of the direction it looks in.
    const fn direction(&self) -> usize {
        (self.look >> 50 & 0b111) as usize
    }

    /// Whether it is a face like `other`, as wide the other way, that begins at `start` along `u`
    /// (0) or `v` (1).
    fn starts_as(&self, other: &Self, along: usize, start: u16) -> bool {
        let across = 1 - along;
        self.from[along] == start
            && self.from[across] == other.from[across]
            && self.to[across] == other.to[across]
            && self.look == other.look
            && self.light == other.light
    }

    /// Where a table looks for the faces like it that begin at `start` along `u` (0) or `v` (1).
    const fn place(&self, along: usize, start: u16) -> usize {
        /// Odd, its bits spread: 2^64 over the golden ratio.
        const SPREAD: u64 = 0x9e37_79b9_7f4a_7c15;
        let across = 1 - along;
        let strip = (self.light as u64) << 32
            | (start as u64) << 20
            | (self.from[across] as u64) << 10
            | self.to[across] as u64;
        let mixed = (self.look ^ self.look >> 32)
            .wrapping_mul(SPREAD)
            .wrapping_add(strip)
            .wrapping_mul(SPREAD);
        (mixed >> 32) as usize
    }
}

/// The value of `mesh`'s quad `quad`, the same at its four vertices.
fn of_quad<T: Copy + Default>(values: &[T], quad: usize) -> T {
    values.get(4 * quad).copied().unwrap_or_default()
}

/// Adds `single` to `mesh`, its faces joined: all of boxes, each as [`push_boxes`] wrote it.
///
/// [`push_boxes`]: crate::mesher::boxes::push_boxes
pub(super) fn merge(
    mesh: &mut ChunkMesh,
    single: &ChunkMesh,
    registry: &BlockRegistry,
    appearances: &BlockAppearances,
) {
    let count = single.positions.len() / 4;
    if count == 0 {
        return;
    }
    let mut alone = Vec::new();
    let mut faces = Vec::with_capacity(count);
    // In the order of the quads.
    let mut moved = single.moved.iter().map(|&(quad, _)| quad).peekable();
    for quad in 0..count {
        if moved.next_if_eq(&(quad as u32)).is_some() {
            alone.push(quad);
        } else {
            faces.push(box_face(single, quad, registry, appearances));
        }
    }
    let mut chains = Chains::new(faces.len());
    for along in [0, 1] {
        chains.join(&mut faces, along);
    }
    mesh.reserve(alone.len() + faces.len());
    if !alone.is_empty() {
        mesh.append(single.take_quads(&alone));
    }
    for face in &faces {
        push(mesh, single, face);
    }
}

/// Quad `quad` of `mesh`, a whole face of a box.
fn box_face(
    mesh: &ChunkMesh,
    quad: usize,
    registry: &BlockRegistry,
    appearances: &BlockAppearances,
) -> BoxFace {
    let normal = of_quad(&mesh.normals, quad).map(|c| c as i32);
    let direction = FACES
        .iter()
        .position(|axes| axes.face.offset() == normal)
        .unwrap_or(0);
    let axes = &FACES[direction];
    // Exact: a box's corners are whole sixteenths, 0 to 512 in a chunk.
    let corner = |i: usize, axis: [i32; 3]| {
        let at = mesh.positions.get(4 * quad + i).copied();
        (at.unwrap_or_default()[axis_of(axis)] * SIXTEENTHS) as u16
    };
    let texture = of_quad(&mesh.textures, quad);
    let block = of_quad(&mesh.blocks, quad);
    let [r, g, b] = appearances.get(block).tint.map(u64::from);
    let bucket = u64::from(registry.is(block, BlockFlags::CUTOUT))
        | u64::from(appearances.is_translucent(block)) << 1;
    BoxFace {
        look: u64::from(texture.layer)
            | u64::from(texture.flags.0) << 16
            | r << 24
            | g << 32
            | b << 40
            | bucket << 48
            | (direction as u64) << 50
            | u64::from(corner(0, normal)) << 53,
        light: u32::from_le_bytes(of_quad(&mesh.light, quad)),
        from: [corner(0, axes.u), corner(0, axes.v)],
        to: [corner(2, axes.u), corner(2, axes.v)],
        quad: quad as u32,
    }
}

/// No face.
const NONE: u32 = u32::MAX;

/// Finds which face each one runs on into, and joins those that follow one another.
struct Chains {
    /// The faces by where they begin, at the place [`BoxFace::place`] gives or the first free one
    /// after it. Only looked up, never walked: the faces' order alone decides what is drawn.
    starts: Vec<u32>,
    /// By face: the one it runs on into.
    next: Vec<u32>,
    /// By face: whether another runs on into it.
    follows: Vec<bool>,
}

impl Chains {
    /// For `count` faces at most.
    fn new(count: usize) -> Self {
        Self {
            starts: vec![NONE; (2 * count).next_power_of_two()],
            next: Vec::with_capacity(count),
            follows: Vec::with_capacity(count),
        }
    }

    /// Joins the faces that follow one another along `u` (0) or `v` (1), as wide as each other the
    /// other way.
    fn join(&mut self, faces: &mut Vec<BoxFace>, along: usize) {
        self.starts.fill(NONE);
        self.next.clear();
        self.follows.clear();
        self.follows.resize(faces.len(), false);
        let last = self.starts.len() - 1;
        for (i, face) in faces.iter().enumerate() {
            let mut at = face.place(along, face.from[along]) & last;
            // Never full: twice as many places as faces.
            while let Some(other) = faces.get(self.starts[at] as usize) {
                if other.starts_as(face, along, face.from[along]) {
                    break;
                }
                at = (at + 1) & last;
            }
            // Of two drawn over each other, the first.
            if self.starts[at] == NONE {
                self.starts[at] = i as u32;
            }
        }
        for face in faces.iter() {
            let mut at = face.place(along, face.to[along]) & last;
            let mut next = NONE;
            while let Some(other) = faces.get(self.starts[at] as usize) {
                if other.starts_as(face, along, face.to[along]) {
                    let follows = &mut self.follows[self.starts[at] as usize];
                    if !std::mem::replace(follows, true) {
                        next = self.starts[at];
                    }
                    break;
                }
                at = (at + 1) & last;
            }
            self.next.push(next);
        }
        for i in 0..faces.len() {
            if self.follows[i] {
                continue;
            }
            let (mut end, mut at) = (faces[i].to[along], self.next[i]);
            while let Some(face) = faces.get(at as usize) {
                end = face.to[along];
                at = self.next[at as usize];
            }
            faces[i].to[along] = end;
        }
        let mut follows = self.follows.iter();
        faces.retain(|_| !follows.next().copied().unwrap_or(false));
    }
}

/// Appends `face` to `mesh`, with what `from` gave the quad it began as.
fn push(mesh: &mut ChunkMesh, from: &ChunkMesh, face: &BoxFace) {
    let quad = face.quad as usize;
    let axes: &FaceAxes = &FACES[face.direction()];
    let base = of_quad(&from.positions, quad);
    let (ua, va) = (axis_of(axes.u), axis_of(axes.v));
    let size = [0, 1].map(|k| f32::from(face.to[k] - face.from[k]) / SIXTEENTHS);
    let normal = of_quad(&from.normals, quad);
    let light = of_quad(&from.light, quad);
    let (block, texture) = (of_quad(&from.blocks, quad), of_quad(&from.textures, quad));
    // Corners c0..c3 = base, base+u, base+u+v, base+v, as `push_boxes` winds them.
    let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]].map(|[u, v]| {
        let mut corner = base;
        corner[ua] += u * size[0];
        corner[va] += v * size[1];
        corner
    });
    // The texture runs on from its first corner, then starts within the first cell of the face.
    let start = of_quad(&from.uvs, quad);
    let mut uvs = corners.map(|corner| {
        let mut uv = start;
        for (coordinate, axis) in uv.iter_mut().zip([axes.tex_u, axes.tex_v]) {
            for k in 0..3 {
                *coordinate += (corner[k] - base[k]) * axis[k] as f32;
            }
        }
        uv
    });
    for k in [0, 1] {
        let lowest = uvs.iter().map(|uv| uv[k]).fold(f32::MAX, f32::min).floor();
        for uv in &mut uvs {
            uv[k] -= lowest;
        }
    }
    // Fewer than 2^32 vertices per chunk (as `push_boxes`).
    let first = mesh.positions.len() as u32;
    mesh.positions.extend(corners);
    mesh.uvs.extend(uvs);
    mesh.normals.extend([normal; 4]);
    mesh.ao.extend([3; 4]);
    mesh.light.extend([light; 4]);
    mesh.blocks.extend([block; 4]);
    mesh.textures.extend([texture; 4]);
    mesh.indices
        .extend(quad_indices([3; 4], [light; 4]).map(|i| first + i));
}
