//! Test oracle for the meshers: a mesh as the sorted list of the unit block faces it draws,
//! with everything the terrain shader sees on each. Two meshes with the same list draw the
//! same pixels, whatever their quads: same surface (an overlap shows up as a duplicate),
//! texture layer, flags, tint, interpolated AO and light (ADR 0042), triangulation where it
//! matters, and texture orientation inside each block cell.

use super::{ChunkMesh, add, dot, scale};
use crate::appearance::{Away, BlockAppearances};

type Point = [i32; 3];

/// One unit face of a mesh.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct UnitFace {
    /// Chunk-local block the face belongs to (behind the face).
    pub cell: Point,
    /// Outward normal.
    pub normal: Point,
    pub layer: u16,
    pub flags: u8,
    /// What the client takes from the vertex's block: its appearance's tint.
    pub tint: [u8; 3],
    /// Per corner, sorted by lattice position: the AO and the light interpolated there, and
    /// the UV minus the cell's smallest UV (each component 0 or 1): the texture's orientation
    /// in the cell, what `fract(uv)` gives the shader inside it.
    pub corners: [(Point, u8, [u8; 4], [i32; 2]); 4],
    /// The triangulation diagonal (its two corners, sorted), only where it changes the
    /// shading: when the corner AO or a light channel is not affine (`a0 + a2 != a1 + a3`).
    pub diagonal: Option<[Point; 2]>,
    /// A quad off the block lattice (a box face of a block drawn as boxes, step B3-4; a fluid's
    /// surface or a side cut at it, ADR 0047), one cell of it ([`fragments`]): the exact bits
    /// of its positions, UVs, AO and light, its indices relative to its first vertex. The other
    /// fields are zero but `normal`, `layer`, `flags` and `tint`. A quad drawn away from its
    /// positions ([`ChunkMesh::moved`]) is one too, with how far.
    pub fragment: Option<Vec<u32>>,
}

/// How a quad is drawn away from its positions, as numbers to compare and sort by.
fn away_words(away: Away) -> [u32; 4] {
    match away {
        Away::By([x, y, z]) => [0, x.into(), y.into(), z.into()],
        Away::Turned {
            column: [x, z],
            sixteenths,
        } => [1, x.into(), z.into(), sixteenths.into()],
    }
    .map(|word: i32| word.cast_unsigned())
}

/// Whether every coordinate of the quad's positions and UVs lies on the integer lattice.
fn on_lattice(mesh: &ChunkMesh, first: usize) -> bool {
    (first..first + 4).all(|i| {
        mesh.positions[i].iter().all(|c| c.fract() == 0.0)
            && mesh.uvs[i].iter().all(|c| c.fract() == 0.0)
    })
}

/// Quad `q` cut into cells along each edge that is a whole number of blocks long (a merged
/// fluid surface; an edge that is not is one cell's), each as its vertices' bits, with the UVs
/// taken from their cell's own.
fn fragments(mesh: &ChunkMesh, q: usize) -> Vec<Vec<u32>> {
    let first = 4 * q;
    let corner = |i: usize| -> [f32; 10] {
        let (p, uv, light) = (
            mesh.positions[first + i],
            mesh.uvs[first + i],
            mesh.light[first + i],
        );
        let [r, g, b, sky] = light.map(f32::from);
        [
            p[0],
            p[1],
            p[2],
            uv[0],
            uv[1],
            f32::from(mesh.ao[first + i]),
            r,
            g,
            b,
            sky,
        ]
    };
    let corners = [corner(0), corner(1), corner(2), corner(3)];
    let cells = |to: usize| {
        let length: f32 = (0..3).map(|k| (corners[to][k] - corners[0][k]).abs()).sum();
        if length.fract() == 0.0 && length > 0.0 {
            length as usize
        } else {
            1
        }
    };
    let (w, h) = (cells(1), cells(3));
    // Bilinear, exact on what a correct mesher merges (sixteenths, whole light levels).
    let at = |s: usize, t: usize| -> [f32; 10] {
        std::array::from_fn(|k| {
            let sum = (w - s) as f32 * (h - t) as f32 * corners[0][k]
                + s as f32 * (h - t) as f32 * corners[1][k]
                + s as f32 * t as f32 * corners[2][k]
                + (w - s) as f32 * t as f32 * corners[3][k];
            sum / (w * h) as f32
        })
    };
    let mut pieces = Vec::new();
    for t in 0..h {
        for s in 0..w {
            let mut piece = [at(s, t), at(s + 1, t), at(s + 1, t + 1), at(s, t + 1)];
            for k in [3, 4] {
                let cell = piece.iter().map(|v| v[k]).fold(f32::MAX, f32::min).floor();
                for vertex in &mut piece {
                    vertex[k] -= cell;
                }
            }
            // `+ 0.0`: no negative zero.
            let mut bits: Vec<u32> = piece
                .iter()
                .flatten()
                .map(|v| (v + 0.0).to_bits())
                .collect();
            bits.extend(
                mesh.indices[6 * q..6 * q + 6]
                    .iter()
                    .map(|&i| i.wrapping_sub(first as u32)),
            );
            pieces.push(bits);
        }
    }
    pieces
}

fn int(c: f32) -> i32 {
    assert_eq!(c.fract(), 0.0, "{c} is not on the block lattice");
    c as i32
}

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Length of an edge along one axis, and its unit direction.
fn axis_edge(edge: Point) -> (i32, Point) {
    let length: i32 = edge.iter().map(|c| c.abs()).sum();
    assert!(length > 0, "degenerate quad edge {edge:?}");
    assert_eq!(
        edge.iter().filter(|&&c| c != 0).count(),
        1,
        "quad edge {edge:?} is not along an axis"
    );
    (length, edge.map(|c| c / length))
}

/// Splits every quad of `mesh` into its unit faces, sorted.
///
/// Panics (with the quad number) on what no correct mesher emits: vertex arrays of different
/// lengths, a quad that is not 4 vertices and 6 indices in a row, a non-rectangle or a
/// rectangle off the integer lattice, per-quad data (normal, layer, flags, block) varying
/// between its vertices, a triangle not wound counter-clockwise seen from outside, or AO that
/// the triangles of a quad larger than one cell would not interpolate exactly (not affine).
pub(super) fn unit_faces(mesh: &ChunkMesh, appearances: &BlockAppearances) -> Vec<UnitFace> {
    let vertices = mesh.positions.len();
    let quads = vertices / 4;
    assert_eq!(vertices, quads * 4, "vertices come in fours");
    assert_eq!(mesh.indices.len(), quads * 6, "six indices per quad");
    for len in [
        mesh.normals.len(),
        mesh.uvs.len(),
        mesh.ao.len(),
        mesh.light.len(),
        mesh.blocks.len(),
        mesh.textures.len(),
    ] {
        assert_eq!(len, vertices, "one value per vertex");
    }

    let mut faces = Vec::new();
    for q in 0..quads {
        let first = 4 * q;
        let vertex = |i: usize| first + i;
        let moved = mesh.moved.iter().find(|(quad, _)| *quad as usize == q);
        if moved.is_some() || !on_lattice(mesh, first) {
            let texture = mesh.textures[first];
            for i in first..first + 4 {
                assert_eq!(mesh.textures[i], texture, "quad {q}");
                assert_eq!(mesh.blocks[i], mesh.blocks[first], "quad {q}");
                assert_eq!(mesh.normals[i], mesh.normals[first], "quad {q}");
            }
            for mut piece in fragments(mesh, q) {
                piece.extend(moved.into_iter().flat_map(|&(_, away)| away_words(away)));
                faces.push(UnitFace {
                    cell: [0; 3],
                    normal: mesh.normals[first].map(int),
                    layer: texture.layer,
                    flags: texture.flags.0,
                    tint: appearances.get(mesh.blocks[first]).tint,
                    corners: [([0; 3], 0, [0; 4], [0; 2]); 4],
                    diagonal: None,
                    fragment: Some(piece),
                });
            }
            continue;
        }
        let p: [Point; 4] = std::array::from_fn(|i| mesh.positions[vertex(i)].map(int));
        let uv: [[i32; 2]; 4] = std::array::from_fn(|i| mesh.uvs[vertex(i)].map(int));
        let ao: [i32; 4] = std::array::from_fn(|i| i32::from(mesh.ao[vertex(i)]));
        let light: [[i32; 4]; 4] = std::array::from_fn(|channel| {
            std::array::from_fn(|i| i32::from(mesh.light[vertex(i)][channel]))
        });
        let normal = mesh.normals[first].map(int);
        for i in 0..4 {
            assert_eq!(mesh.normals[vertex(i)], mesh.normals[first], "quad {q}");
            assert_eq!(mesh.textures[vertex(i)], mesh.textures[first], "quad {q}");
            assert_eq!(mesh.blocks[vertex(i)], mesh.blocks[first], "quad {q}");
        }
        let (normal_length, _) = axis_edge(normal);
        assert_eq!(normal_length, 1, "quad {q}: normal {normal:?}");

        // A rectangle in the face plane: p0 + s·a + t·b for s in 0..=w, t in 0..=h.
        let (w, a) = axis_edge(sub(p[1], p[0]));
        let (h, b) = axis_edge(sub(p[3], p[0]));
        assert_eq!(
            p[2],
            add(p[1], sub(p[3], p[0])),
            "quad {q} is not a rectangle"
        );
        assert_eq!(dot(a, normal), 0, "quad {q} is not in its face plane");
        assert_eq!(dot(b, normal), 0, "quad {q} is not in its face plane");

        // Two counter-clockwise triangles over the four vertices, sharing one diagonal.
        let tris = &mesh.indices[6 * q..6 * q + 6];
        let local: Vec<usize> = tris
            .iter()
            .map(|&i| {
                let i = i as usize;
                assert!((first..first + 4).contains(&i), "quad {q}: index {i}");
                i - first
            })
            .collect();
        for tri in local.chunks(3) {
            let n = cross(sub(p[tri[1]], p[tri[0]]), sub(p[tri[2]], p[tri[0]]));
            // `n` = k · normal with k > 0.
            assert_eq!(cross(n, normal), [0; 3], "quad {q}: triangle {tri:?}");
            assert!(
                dot(n, normal) > 0,
                "quad {q}: triangle {tri:?} winds clockwise"
            );
        }
        let shared: Vec<usize> = (0..4)
            .filter(|i| local[..3].contains(i) && local[3..].contains(i))
            .collect();
        assert_eq!(shared.len(), 2, "quad {q}: triangles {local:?}");
        let affine = std::iter::once(ao)
            .chain(light)
            .all(|values| values[0] + values[2] == values[1] + values[3]);
        assert!(
            affine || (w == 1 && h == 1),
            "quad {q}: AO {ao:?} or light {light:?} over {w} × {h} cells is not interpolated exactly"
        );
        let diagonal = (!affine).then(|| {
            let mut d = [p[shared[0]], p[shared[1]]];
            d.sort();
            d
        });

        // Bilinear interpolation at lattice point (s, t): exact for affine values, and the
        // corner values themselves on a unit quad.
        let at = |values: [i32; 4], s: i32, t: i32| {
            let sum = (w - s) * (h - t) * values[0]
                + s * (h - t) * values[1]
                + s * t * values[2]
                + (w - s) * t * values[3];
            assert_eq!(sum % (w * h), 0, "quad {q}: {values:?} at ({s}, {t})");
            sum / (w * h)
        };
        let texture = mesh.textures[first];
        let tint = appearances.get(mesh.blocks[first]).tint;
        for t in 0..h {
            for s in 0..w {
                let mut corners = [(s, t), (s + 1, t), (s + 1, t + 1), (s, t + 1)].map(|(s, t)| {
                    let point = add(add(p[0], scale(a, s)), scale(b, t));
                    let ao = u8::try_from(at(ao, s, t)).unwrap();
                    let light = light.map(|channel| u8::try_from(at(channel, s, t)).unwrap());
                    let uv = [at(uv.map(|c| c[0]), s, t), at(uv.map(|c| c[1]), s, t)];
                    (point, ao, light, uv)
                });
                let min_uv = [0, 1].map(|k| corners.iter().map(|c| c.3[k]).min().unwrap());
                for corner in &mut corners {
                    corner.3 = [corner.3[0] - min_uv[0], corner.3[1] - min_uv[1]];
                    assert!(
                        corner.3.iter().all(|c| (0..=1).contains(c)),
                        "quad {q}: UVs {uv:?} do not step by one per cell"
                    );
                }
                corners.sort();
                // The block behind the face: its minimum corner minus the normal's outward
                // part, as `mesh_naive`'s `base = p + max(normal, 0)`.
                let min_corner: Point =
                    std::array::from_fn(|k| corners.iter().map(|c| c.0[k]).min().unwrap());
                faces.push(UnitFace {
                    cell: sub(min_corner, normal.map(|c| c.max(0))),
                    normal,
                    layer: texture.layer,
                    flags: texture.flags.0,
                    tint,
                    corners,
                    diagonal,
                    fragment: None,
                });
            }
        }
    }
    faces.sort();
    faces
}
