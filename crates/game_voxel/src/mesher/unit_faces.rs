//! Test oracle for the meshers: a mesh as the sorted list of the unit block faces it draws,
//! with everything the terrain shader sees on each. Two meshes with the same list draw the
//! same pixels, whatever their quads: same surface (an overlap shows up as a duplicate),
//! texture layer, flags, tint, interpolated AO and light (ADR 0042), triangulation where it
//! matters, and texture orientation inside each block cell.

use super::{ChunkMesh, add, dot, scale};
use crate::appearance::BlockAppearances;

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
    /// A quad off the block lattice (a box face of a block drawn as boxes, step B3-4) is kept
    /// whole: the exact bits of its positions, UVs and AO, its indices relative to its first
    /// vertex. Both meshers draw such faces with one function, so they compare exactly; the
    /// other fields are zero but `normal`, `layer`, `flags` and `tint`.
    pub fragment: Option<Vec<u32>>,
}

/// Whether every coordinate of the quad's positions and UVs lies on the integer lattice.
fn on_lattice(mesh: &ChunkMesh, first: usize) -> bool {
    (first..first + 4).all(|i| {
        mesh.positions[i].iter().all(|c| c.fract() == 0.0)
            && mesh.uvs[i].iter().all(|c| c.fract() == 0.0)
    })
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
        if !on_lattice(mesh, first) {
            let texture = mesh.textures[first];
            let mut bits = Vec::new();
            for i in first..first + 4 {
                bits.extend(mesh.positions[i].map(f32::to_bits));
                bits.extend(mesh.uvs[i].map(f32::to_bits));
                bits.push(u32::from(mesh.ao[i]));
                bits.push(u32::from_le_bytes(mesh.light[i]));
                assert_eq!(mesh.textures[i], texture, "quad {q}");
                assert_eq!(mesh.blocks[i], mesh.blocks[first], "quad {q}");
                assert_eq!(mesh.normals[i], mesh.normals[first], "quad {q}");
            }
            bits.extend(
                mesh.indices[6 * q..6 * q + 6]
                    .iter()
                    .map(|&i| i.wrapping_sub(first as u32)),
            );
            faces.push(UnitFace {
                cell: [0; 3],
                normal: mesh.normals[first].map(int),
                layer: texture.layer,
                flags: texture.flags.0,
                tint: appearances.get(mesh.blocks[first]).tint,
                corners: [([0; 3], 0, [0; 4], [0; 2]); 4],
                diagonal: None,
                fragment: Some(bits),
            });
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
