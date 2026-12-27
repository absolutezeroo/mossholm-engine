use game_voxel::Face;
use game_voxel::appearance::{Away, FaceFlags};

use super::*;
use crate::terrain::vertex::{TerrainVertex, moved};

fn vertex(face: Face, layer: u16, sky: u8) -> TerrainVertex {
    TerrainVertex {
        sixteenths: [8, 512, 31],
        face,
        ao: 2,
        flags: 0,
        layer,
        tint: 9,
        light: [0, 0, 0, sky],
    }
}

/// One lamp, one vertex the shader moves, and the whole mesh keeps its 12 bytes; a flow and a corner
/// off the grid of the blocks fit.
#[test]
fn a_mesh_is_of_one_kind() {
    let numbers = LookNumbers::default();
    let plain = vertex(Face::PosX, 7, 200).pack();
    assert!(numbers.lighten(&[plain; 4]).is_some());
    for channel in 0..3 {
        let mut lit = vertex(Face::PosX, 7, 200);
        lit.light[channel] = 1;
        assert_eq!(numbers.lighten(&[plain, plain, plain, lit.pack()]), None);
    }
    let shifted = moved(plain, Away::By([0, 0, 1]));
    assert_eq!(numbers.lighten(&[plain, plain, plain, shifted]), None);
    let flowing = TerrainVertex {
        flags: FaceFlags::FLOWING.0,
        ..vertex(Face::PosY, 7, 0)
    };
    assert!(numbers.lighten(&[plain, flowing.pack()]).is_some());
}

/// A mesh with a look too many keeps its 12 bytes and takes no number from the others; one whose
/// looks are all known is still lighter.
#[test]
fn a_full_table_gives_no_number() {
    let numbers = LookNumbers::with_room(2);
    let of = |layers: &[u16]| -> Vec<[u32; 3]> {
        let vertices = layers.iter().map(|&layer| vertex(Face::NegZ, layer, 0));
        vertices.map(TerrainVertex::pack).collect()
    };
    assert!(numbers.lighten(&of(&[1])).is_some());
    assert_eq!(numbers.lighten(&of(&[1, 2, 3])), None);
    assert_eq!(numbers.count(), 1);
    assert!(numbers.lighten(&of(&[2, 1, 2])).is_some());
    assert_eq!(numbers.lighten(&of(&[3])), None);
    assert!(numbers.lighten(&of(&[1, 2])).is_some());
    assert_eq!(numbers.count(), 2);
}

/// Only what is new is written, at its number's place, and the table is never outrun.
#[test]
fn the_table_gets_the_new_looks() {
    let numbers = LookNumbers::default();
    let (one, two) = (
        vertex(Face::PosY, 1, 0).pack(),
        vertex(Face::PosY, 2, 0).pack(),
    );
    let mut table = [0_u32; 3];
    assert_eq!(numbers.write_since(0, &mut table), 0);
    let _ = numbers.lighten(&[one]);
    assert_eq!(numbers.write_since(0, &mut table), 1);
    assert_eq!(table, [one[1], 0, 0]);
    table[0] = 5;
    let _ = numbers.lighten(&[two, one]);
    assert_eq!(numbers.write_since(1, &mut table), 2);
    assert_eq!(table, [5, two[1], 0]);
    assert_eq!(numbers.write_since(0, &mut []), 2);
}

/// The threads that mesh at once agree: a look has one number, a number one look.
#[test]
fn threads_share_the_numbers() {
    let numbers = LookNumbers::default();
    std::thread::scope(|scope| {
        for start in 0..4 {
            let numbers = numbers.clone();
            scope.spawn(move || {
                for layer in start * 50..start * 50 + 200 {
                    let vertices = [vertex(Face::PosX, layer, 3).pack()];
                    let lighter = numbers.lighten(&vertices).expect("lighter");
                    assert_eq!(numbers.full(lighter[0]), Some(vertices[0]));
                }
            });
        }
    });
    assert_eq!(numbers.count(), 350);
}

/// The shader finds the looks where they are written, with the same bits.
#[test]
fn the_shader_reads_what_is_written() {
    let (terrain, vertex) = (
        include_str!("../../terrain.wesl").replace("\r\n", "\n"),
        include_str!("../../vertex.wesl").replace("\r\n", "\n"),
    );
    for line in [
        format!("const LOOK_BITS: u32 = {LOOK_BITS}u;"),
        format!("const LIGHT_SKY_SHIFT: u32 = {LIGHT_SKY_SHIFT}u;"),
        format!("const FULL_SKY_SHIFT: u32 = {FULL_SKY_SHIFT}u;"),
        "return light.y & ((1u << LOOK_BITS) - 1u);".to_owned(),
        "let sky = (light.y >> LIGHT_SKY_SHIFT) & 0xffu;".to_owned(),
        "return vec3<u32>(light.x, look, sky << FULL_SKY_SHIFT);".to_owned(),
    ] {
        assert!(vertex.contains(&line), "vertex.wesl lost `{line}`");
    }
    for line in [
        format!("const LOOKS_FIRST: u32 = {LOOKS_FIRST}u;"),
        "@if(LIGHT_VERTEX)\n    @location(0) light: vec2<u32>,".to_owned(),
        "full_words(vertex.light, tints[LOOKS_FIRST + look_number(vertex.light)])".to_owned(),
    ] {
        assert!(terrain.contains(&line), "terrain.wesl lost `{line}`");
    }
}

/// Every mesh that fits is given back whole: each field at its ends and in between, mixed so that one
/// leaking into another shows.
#[test]
fn a_lighter_mesh_says_as_much() {
    let mut vertices = Vec::new();
    for (k, face) in Face::ALL.into_iter().enumerate() {
        for i in 0..512_usize {
            let position = |step: usize| [0_u16, 1, 255, 256, 511, 512][(i / step + k) % 6];
            let vertex = TerrainVertex {
                sixteenths: [position(1), position(6), position(36)],
                face,
                ao: (i % 4) as u8,
                flags: (i % 32) as u8,
                layer: [0, 1, 0x800, 0xfff][i % 4],
                tint: [0, 1, 0x800, 0xfff][(i / 4) % 4],
                light: [0, 0, 0, (i % 256) as u8],
            };
            vertices.push(vertex.pack());
        }
    }
    let numbers = LookNumbers::default();
    let lighter = numbers.lighten(&vertices).expect("no lamp");
    let full: Option<Vec<_>> = lighter
        .into_iter()
        .map(|words| numbers.full(words))
        .collect();
    assert_eq!(full, Some(vertices));
    assert_eq!(numbers.lighten(&[]), Some(Vec::new()));
}
