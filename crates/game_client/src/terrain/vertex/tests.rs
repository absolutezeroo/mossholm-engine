use game_voxel::{
    BlockId,
    appearance::{BlockAppearance, FINE_TURN_COS_SIN},
    mesher::texture_axes,
};

use super::*;

/// Every field the mesher gives a vertex comes back exactly from its 12 bytes: each field at
/// its ends and in between, every face, mixed so a field leaking into another shows.
#[test]
fn a_vertex_round_trips_through_its_three_words() {
    let positions = [0_u16, 1, 255, 256, 511, 512];
    let mut count = 0;
    for (k, face) in Face::ALL.into_iter().enumerate() {
        for &x in &positions {
            for &y in &positions {
                for (n, &z) in positions.iter().enumerate() {
                    let i = k * 36 + n;
                    let vertex = TerrainVertex {
                        sixteenths: [x, y, z],
                        face,
                        ao: (i % 4) as u8,
                        flags: (i % 32) as u8,
                        layer: [0, 1, 0x800, 0xfff][i % 4],
                        tint: [0, 1, 0x800, 0xfff][(i / 4) % 4],
                        light: [(i % 256) as u8, 255, 0, (i * 7 % 256) as u8],
                    };
                    assert_eq!(TerrainVertex::unpack(vertex.pack()), Some(vertex));
                    count += 1;
                }
            }
        }
    }
    assert_eq!(count, 6 * 6 * 6 * 6);
    // A top that runs along a flow, in every direction.
    for direction in 0..16 {
        let vertex = TerrainVertex {
            sixteenths: [16, 14, 512],
            face: Face::PosY,
            ao: 3,
            flags: FaceFlags::TINTED.with_flow(direction).0,
            layer: 2000,
            tint: 7,
            light: [1, 2, 3, 4],
        };
        assert_eq!(TerrainVertex::unpack(vertex.pack()), Some(vertex));
    }
    // A word holding a face past the seven is refused.
    assert_eq!(TerrainVertex::unpack([0, 7, 0]), None);
}

/// A vertex drawn away from its position keeps all of itself, for every face, distance and
/// light level a box can have.
#[test]
fn a_moved_vertex_keeps_its_face_light_and_position() {
    let far = game_voxel::appearance::MAX_OFFSET.cast_signed();
    let mut count = 0;
    for face in Face::ALL {
        for by in (-far..=far).flat_map(|by| [[by, 0, -by], [far, by, -far], [-far, -by, by]]) {
            let level = |k: i8| (by[0] + by[1] + k).rem_euclid(16).cast_unsigned() * 17;
            let vertex = TerrainVertex {
                sixteenths: [0, 512, 77],
                face,
                ao: 3,
                flags: [0, 31, 9][count % 3],
                layer: 0xabc,
                tint: 0xdef,
                light: [level(0), level(5), 0, 255],
            };
            let away = Away::By(by);
            let words = moved(vertex.pack(), away);
            assert_eq!(
                TerrainVertex::unpack_moved(words),
                Some((vertex, Some(away)))
            );
            // Read as an ordinary one, it is refused.
            assert_eq!(TerrainVertex::unpack(words), None);
            assert_eq!(
                TerrainVertex::unpack_moved(vertex.pack()),
                Some((vertex, None))
            );
            count += 1;
        }
    }
    assert_eq!(count, 6 * 17 * 3);
}

/// A vertex of a turned look says which cell it turns in, wherever it is in it: on the side it
/// shares with the next cell too, at both ends of the chunk.
#[test]
fn a_turned_vertex_keeps_its_cell() {
    let mut count = 0;
    for sixteenths in FINE_TURNS {
        for (column, face) in
            [[0, 31], [31, 0], [7, 8]]
                .into_iter()
                .zip([Face::NegX, Face::PosY, Face::PosZ])
        {
            for (x, z) in [(0, 0), (16, 0), (0, 16), (16, 16), (5, 11)] {
                let vertex = TerrainVertex {
                    sixteenths: [
                        u16::from(column[0]) * 16 + x,
                        40,
                        u16::from(column[1]) * 16 + z,
                    ],
                    face,
                    ao: 3,
                    flags: 5,
                    layer: 0xabc,
                    tint: 0xdef,
                    light: [17, 34, 0, 255],
                };
                let away = Away::Turned { column, sixteenths };
                assert_eq!(
                    TerrainVertex::unpack_moved(moved(vertex.pack(), away)),
                    Some((vertex, Some(away)))
                );
                count += 1;
            }
        }
    }
    assert_eq!(count, 4 * 3 * 5);
}

/// The mesher's corners and box sixteenths, and its six axis normals.
#[test]
fn positions_and_normals_are_the_meshers() {
    assert_eq!(sixteenths([0.0, 32.0, 0.5]), [0, 512, 8]);
    assert_eq!(sixteenths([1.0 / 16.0, 31.9375, 7.0]), [1, 511, 112]);
    for face in Face::ALL {
        assert_eq!(face_of(face.offset().map(|c| c as f32)), face);
    }
}

/// The table holds each block's sRGB tint at its number, and white past the last.
#[test]
fn the_tint_table_is_indexed_by_tint_number() {
    let mut looks = vec![BlockAppearance::MISSING; 3];
    looks[2].tint = [10, 20, 30];
    let looks = BlockAppearances::new(looks);
    let table = tint_table(&looks);
    assert_eq!(table.len(), TINT_ENTRIES);
    let number = usize::from(looks.tint_number(BlockId(2)));
    assert_eq!(table[number], u32::from_le_bytes([10, 20, 30, 0]));
    let white = u32::from_le_bytes([255, 255, 255, 0]);
    assert_eq!(table[usize::from(looks.tint_number(BlockId(1)))], white);
    assert_eq!(table[TINT_ENTRIES - 1], white);
}

const SHADER: &str = include_str!("../vertex.wesl");

/// `vertex.wesl` unpacks the words as [`TerrainVertex::pack`] writes them.
#[test]
fn the_shader_reads_the_bits_where_they_are_written() {
    for line in [
        format!("const POSITION_BITS: u32 = {POSITION_BITS}u;"),
        format!("const AO_SHIFT: u32 = {AO_SHIFT}u;"),
        format!("const FLAGS_SHIFT: u32 = {FLAGS_SHIFT}u;"),
        format!("const LAYER_SHIFT: u32 = {LAYER_SHIFT}u;"),
        format!("const TINT_SHIFT: u32 = {TINT_SHIFT}u;"),
        format!("const NUMBER_BITS: u32 = {NUMBER_BITS}u;"),
        "out.flags = (packed.y >> FLAGS_SHIFT) & 31u;".to_owned(),
        "out.layer = (packed.y >> LAYER_SHIFT) & ((1u << NUMBER_BITS) - 1u);".to_owned(),
        "out.light = unpack4x8unorm(packed.z);".to_owned(),
        "let packed_face = packed.y & 7u;".to_owned(),
        format!("const FLOWING_TOP: u32 = {FLOWING_TOP}u;"),
        format!(
            "let still_face = select(packed_face, {}u, flows);",
            Face::PosY as u8
        ),
        format!("const MOVED: u32 = {MOVED}u;"),
        format!("const MOVED_BITS: u32 = {MOVED_BITS}u;"),
        format!("const MOVED_BIAS: f32 = {MOVED_BIAS}.0;"),
        format!("const MOVED_SHIFT: u32 = {MOVED_SHIFT}u;"),
        format!("const MOVED_FACE_SHIFT: u32 = {MOVED_FACE_SHIFT}u;"),
        "let moved_face = ao_bits | ((packed.z >> MOVED_FACE_SHIFT) << 2u);".to_owned(),
        format!("const TURNED: u32 = {TURNED}u;"),
        format!("const TURNED_FAR_X_SHIFT: u32 = {TURNED_FAR_X_SHIFT}u;"),
        format!("const TURNED_FAR_Z_SHIFT: u32 = {TURNED_FAR_Z_SHIFT}u;"),
    ] {
        assert!(SHADER.contains(&line), "vertex.wesl lost `{line}`");
    }
    assert_eq!(TERRAIN_VERTEX_LOCATION, 0);
}

/// The shader turns a look by `game_voxel`'s cosines and sines, in their order, and the way
/// `Away::place` does.
#[test]
fn the_shader_turns_are_the_meshers() {
    let source = SHADER.replace("\r\n", "\n");
    let turns: String = FINE_TURN_COS_SIN
        .iter()
        .map(|[cos, sin]| format!("        vec2<f32>({cos:.7}, {sin:.7}),\n"))
        .collect();
    assert!(source.contains(&turns), "vertex.wesl lost\n{turns}");
    let line = "return vec3<f32>(p.x * by.x + p.z * by.y, p.y, p.z * by.x - p.x * by.y);";
    assert!(source.contains(line), "vertex.wesl lost `{line}`");
}

/// The shader's face table: each face's normal and texture axes, by `Face`'s index, are
/// `game_voxel`'s (`Face::offset`, `texture_axes`): the UVs it derives are the mesher's.
#[test]
fn the_shader_face_table_is_the_meshers() {
    let vector = |face: Face| {
        let [x, y, z] = face.offset();
        format!("({x}, {y}, {z})")
    };
    for (index, face) in Face::ALL.into_iter().enumerate() {
        let (u, v) = texture_axes(face);
        let line = format!(
            "// face {index}: n {}, u {}, v {}",
            vector(face),
            vector(u),
            vector(v)
        );
        assert!(SHADER.contains(&line), "vertex.wesl lost `{line}`");
        let float = |face: Face| {
            let [x, y, z] = face.offset().map(|c| c as f32);
            format!("vec3({x:?}, {y:?}, {z:?})")
        };
        let case = format!("array({}, {}, {})", float(face), float(u), float(v));
        assert!(
            SHADER.contains(&case),
            "vertex.wesl's face {index} is not `{case}`"
        );
    }
}

/// What the fragment finds again of a face instead of being handed it: a point of a still face, from
/// its tiling coordinates and its cell along the normal (`cell_along`, `still_place`), mirrored
/// here. In the face's plane it is the point itself; along the normal, inside the cell the face
/// bounds, also for a face inside its cell.
#[test]
fn a_point_of_a_face_is_found_from_its_tiling_coordinates() {
    let float = |face: Face| face.offset().map(|c| c as f32);
    let dot = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
    let cell = [3.0_f32, 0.0, 31.0];
    for face in Face::ALL {
        let normal = float(face);
        let positive = normal.iter().sum::<f32>() > 0.0;
        let (right, down) = texture_axes(face);
        let (right, down) = (float(right), float(down));
        for inside in [0.0_f32, 0.5] {
            // On the cell's side the face looks to, or half a block inside.
            let depth = if positive { 1.0 - inside } else { inside };
            let position: [f32; 3] = std::array::from_fn(|axis| {
                cell[axis] + if normal[axis] == 0.0 { 0.25 } else { depth }
            });
            let plane = dot(position, normal.map(f32::abs));
            let along = if positive {
                plane.ceil() - 1.0
            } else {
                plane.floor()
            };
            let uv = [dot(position, right), dot(position, down)];
            let found: [f32; 3] = std::array::from_fn(|axis| {
                right[axis] * uv[0] + down[axis] * uv[1] + normal[axis].abs() * (along + 0.5)
            });
            let expected: [f32; 3] = std::array::from_fn(|axis| {
                if normal[axis] == 0.0 {
                    position[axis]
                } else {
                    cell[axis] + 0.5
                }
            });
            assert_eq!(found, expected, "{face:?}");
        }
    }
    for line in [
        "let plane = round(dot(position, abs(normal)) * 16.0) / 16.0;",
        "return select(floor(plane), ceil(plane) - 1.0, dot(normal, vec3<f32>(1.0)) > 0.0);",
        "return axes[1] * uv.x + axes[2] * uv.y + abs(axes[0]) * (along + 0.5);",
    ] {
        assert!(SHADER.contains(line), "vertex.wesl lost `{line}`");
    }
}

/// The words `terrain.wesl` packs what is one for a whole face in: the layer's number, every bit of
/// the flags, then the face.
#[test]
fn what_a_face_hands_on_fits_its_words() {
    let shader = include_str!("../terrain.wesl");
    // The flow's two bits are the highest of the flags.
    let flags = u32::from(FaceFlags::FLOW_FINE_SHIFT) + 2;
    for line in [
        format!("const LOOK_FLAGS_SHIFT: u32 = {NUMBER_BITS}u;"),
        format!("const LOOK_FLAGS_BITS: u32 = {flags}u;"),
        format!("const LOOK_FACE_SHIFT: u32 = {}u;", NUMBER_BITS + flags),
        format!("const TOP: u32 = {}u;", Face::PosY as u32),
    ] {
        assert!(shader.contains(&line), "terrain.wesl lost `{line}`");
    }
}

/// One corner off the grid, a face moved from its place or a flow leaves its whole face out.
#[test]
fn faces_on_the_grid_are_those_of_whole_blocks() {
    let face = |sixteenths: [[u16; 3]; 4], flags: u8| {
        sixteenths.map(|sixteenths| {
            TerrainVertex {
                sixteenths,
                face: Face::PosY,
                ao: 3,
                flags,
                layer: 7,
                tint: 9,
                light: [255; 4],
            }
            .pack()
        })
    };
    let whole = [[0, 512, 0], [0, 512, 32], [16, 512, 32], [16, 512, 0]];
    let mut low = whole;
    low[2][1] = 504;
    let shifted = face(whole, 0).map(|words| moved(words, Away::By([1, 0, 0])));
    assert_eq!(on_the_grid(&face(whole, 0)), 4);
    for other in [face(low, 0), face(whole, FaceFlags::FLOWING.0), shifted] {
        assert_eq!(on_the_grid(&other), 0);
    }
    let all = [face(whole, 0), shifted, face(whole, 0)].concat();
    assert_eq!(on_the_grid(&all), 8);
}
