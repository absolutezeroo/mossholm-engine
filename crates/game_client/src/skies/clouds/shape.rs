//! The mesh of a square of clouds: boxes of one cell a side and 1 high, to be scaled, or one sheet.
//! Faces between two clouds are left out, and those of a row are one.

use bevy::asset::RenderAssetUsages;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;

use super::pattern::{Pattern, SIDE};

#[derive(Default)]
struct Quads {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

impl Quads {
    /// The face from `from` that goes along `right` then `up`. Seen from both sides: its winding says
    /// nothing.
    fn face(&mut self, from: Vec3, right: Vec3, up: Vec3, normal: Vec3) {
        let first = self.positions.len() as u32;
        for corner in [from, from + right, from + right + up, from + up] {
            self.positions.push(corner.to_array());
            self.normals.push(normal.to_array());
        }
        let corners = [0, 1, 2, 0, 2, 3];
        self.indices.extend(corners.map(|corner| first + corner));
    }
}

/// The runs of cells `0..SIDE` that `holds`, each its first and its length.
fn runs(holds: impl Fn(usize) -> bool) -> Vec<(usize, usize)> {
    let mut found: Vec<(usize, usize)> = Vec::new();
    for at in (0..SIDE).filter(|&at| holds(at)) {
        match found.last_mut() {
            Some((first, length)) if *first + *length == at => *length += 1,
            _ => found.push((at, 1)),
        }
    }
    found
}

/// The first `filled` cells of `pattern`; `None` without any.
pub fn mesh(pattern: &Pattern, filled: usize, boxes: bool) -> Option<Mesh> {
    let mut quads = Quads::default();
    for row in 0..SIDE {
        let held = |x: usize, z: usize| pattern.holds(x, z, filled);
        let z = row as f32;
        for (first, length) in runs(|x| held(x, row)) {
            let along = Vec3::X * length as f32;
            let corner = Vec3::new(first as f32, 0.0, z);
            quads.face(corner, along, Vec3::Z, Vec3::NEG_Y);
            if boxes {
                quads.face(corner + Vec3::Y, along, Vec3::Z, Vec3::Y);
            }
        }
        if !boxes {
            continue;
        }
        // `SIDE - 1` further is one before, around.
        let sides = [(SIDE - 1, 0.0, Vec3::NEG_Z), (1, 1.0, Vec3::Z)];
        for (step, across, normal) in sides {
            for (first, length) in runs(|x| held(x, row) && !held(x, row + step)) {
                let corner = Vec3::new(first as f32, 0.0, z + across);
                quads.face(corner, Vec3::X * length as f32, Vec3::Y, normal);
            }
        }
        let sides = [(SIDE - 1, 0.0, Vec3::NEG_X), (1, 1.0, Vec3::X)];
        for (step, across, normal) in sides {
            for x in (0..SIDE).filter(|&x| held(x, row) && !held(x + step, row)) {
                let corner = Vec3::new(x as f32 + across, 0.0, z);
                quads.face(corner, Vec3::Z, Vec3::Y, normal);
            }
        }
    }
    if quads.indices.is_empty() {
        return None;
    }
    let mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, quads.positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, quads.normals)
    .with_inserted_indices(Indices::U32(quads.indices));
    Some(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The area of the faces that look along `normal`.
    fn area(mesh: &Mesh, normal: Vec3) -> f32 {
        let read = |attribute| {
            mesh.attribute(attribute)
                .and_then(|values| values.as_float3())
                .unwrap()
        };
        let (positions, normals) = (read(Mesh::ATTRIBUTE_POSITION), read(Mesh::ATTRIBUTE_NORMAL));
        let faces = positions
            .as_chunks::<4>()
            .0
            .iter()
            .zip(normals.as_chunks::<4>().0);
        faces
            .filter(|(_, normals)| Vec3::from(normals[0]) == normal)
            .map(|(corners, _)| {
                let [a, b, _, d] = [0, 1, 2, 3].map(|corner| Vec3::from(corners[corner]));
                (b - a).cross(d - a).length()
            })
            .sum()
    }

    #[test]
    fn a_square_shows_the_outside_of_its_clouds_alone() {
        let pattern = Pattern::new(3);
        let filled = Pattern::filled(0.3);
        let mesh = mesh(&pattern, filled, true).unwrap();
        assert_eq!(area(&mesh, Vec3::Y), filled as f32);
        assert_eq!(area(&mesh, Vec3::NEG_Y), filled as f32);
        let edges = |dx: usize, dz: usize| {
            let cells = (0..SIDE).flat_map(|x| (0..SIDE).map(move |z| (x, z)));
            let open = cells.filter(|&(x, z)| {
                pattern.holds(x, z, filled) && !pattern.holds(x + dx, z + dz, filled)
            });
            open.count() as f32
        };
        // Across the sides of the square too: it repeats.
        assert_eq!(area(&mesh, Vec3::X), edges(1, 0));
        assert_eq!(area(&mesh, Vec3::NEG_X), edges(SIDE - 1, 0));
        assert_eq!(area(&mesh, Vec3::Z), edges(0, 1));
        assert_eq!(area(&mesh, Vec3::NEG_Z), edges(0, SIDE - 1));
    }

    #[test]
    fn a_whole_cover_has_no_side_and_none_no_mesh() {
        let pattern = Pattern::new(3);
        let all = Pattern::filled(1.0);
        let boxes = mesh(&pattern, all, true).unwrap();
        assert_eq!(area(&boxes, Vec3::X) + area(&boxes, Vec3::Z), 0.0);
        let sheet = mesh(&pattern, all, false).unwrap();
        assert_eq!(area(&sheet, Vec3::NEG_Y), (SIDE * SIDE) as f32);
        assert_eq!(sheet.count_vertices(), SIDE * 4);
        assert!(mesh(&pattern, 0, true).is_none());
    }
}
