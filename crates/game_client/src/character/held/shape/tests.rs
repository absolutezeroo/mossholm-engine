use bevy::mesh::VertexAttributeValues;

use super::*;
use crate::content::{default_content_dir, load_block_textures, load_player_characters};

fn positions(mesh: &Mesh) -> Vec<Vec3> {
    let Some(VertexAttributeValues::Float32x3(positions)) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!("no positions");
    };
    positions.iter().map(|&at| Vec3::from(at)).collect()
}

fn normals(mesh: &Mesh) -> Vec<Vec3> {
    let Some(VertexAttributeValues::Float32x3(normals)) = mesh.attribute(Mesh::ATTRIBUTE_NORMAL)
    else {
        panic!("no normals");
    };
    normals.iter().map(|&at| Vec3::from(at)).collect()
}

fn uvs(mesh: &Mesh) -> Vec<Vec2> {
    let Some(VertexAttributeValues::Float32x2(uvs)) = mesh.attribute(Mesh::ATTRIBUTE_UV_0) else {
        panic!("no uvs");
    };
    uvs.iter().map(|&at| Vec2::from(at)).collect()
}

/// Every triangle is seen from where its normal points.
fn assert_wound(mesh: &Mesh) {
    let (positions, normals) = (positions(mesh), normals(mesh));
    let indices: Vec<_> = mesh.indices().unwrap().iter().collect();
    for corners in indices.as_chunks::<3>().0 {
        let [a, b, c] = corners.map(|corner| positions[corner]);
        let facing = (b - a).cross(c - a).dot(normals[corners[0]]);
        assert!(facing > 0.0, "{a} {b} {c}");
    }
}

/// A picture of `side` pixels, those `solid` says there.
fn picture(side: u32, solid: impl Fn(u32, u32) -> bool) -> ItemPicture {
    let pixels = (0..side).flat_map(|y| (0..side).map(move |x| (x, y)));
    ItemPicture {
        side,
        rgba: pixels
            .flat_map(|(x, y)| [200, 100, 50, if solid(x, y) { 255 } else { 0 }])
            .collect(),
    }
}

#[test]
fn a_picture_gets_two_sides_and_a_rim_in_runs() {
    let faces = |picture: &ItemPicture| {
        let shape = of_picture(picture);
        assert_wound(&shape.mesh);
        positions(&shape.mesh).len() / 4
    };
    assert_eq!(faces(&picture(16, |_, _| true)), 2 + 4);
    assert_eq!(faces(&picture(16, |_, _| false)), 2);
    // A hole of one pixel has four sides.
    assert_eq!(faces(&picture(16, |x, y| (x, y) != (5, 5))), 2 + 4 + 4);
    // The most a picture can have.
    let side = game_content::item_looks::MAX_ITEM_PICTURE_SIDE;
    let board = faces(&picture(side, |x, y| (x + y) % 2 == 0));
    assert_eq!(board, 2 + (side * side * 2) as usize);
}

/// The head of an item is up and its edge forward, whichever way its picture is drawn.
#[test]
fn a_picture_stands_on_its_grip() {
    // Where the rim of one pixel is: the two sides are always the whole picture.
    let at = |x: u32, y: u32| {
        let shape = of_picture(&picture(32, |a, b| (a, b) == (x, y)));
        let rim = &positions(&shape.mesh)[8..];
        rim.iter().sum::<Vec3>() / rim.len() as f32
    };
    let grip = at(7, 24);
    assert!(grip.length() < 0.05, "{grip}");
    let head = at(31, 0);
    assert!(head.y > 1.0 && head.z.abs() < 0.05, "{head}");
    let edge = at(10, 5);
    assert!(edge.z < -0.3, "{edge}");
}

/// The rim reads the pixel it is the side of, never the hole beside it.
#[test]
fn the_rim_has_the_colour_of_its_pixels() {
    let shipped = load_player_characters(&default_content_dir())
        .unwrap()
        .items;
    assert!(!shipped.pictures.is_empty());
    for (name, picture) in &shipped.pictures {
        let shape = of_picture(picture);
        assert_wound(&shape.mesh);
        for uv in &uvs(&shape.mesh)[8..] {
            let at = (*uv * picture.side as f32).as_uvec2();
            let alpha = picture.rgba[((at.y * picture.side + at.x) * 4 + 3) as usize];
            assert!(alpha >= SOLID, "{name}: {at}");
        }
    }
}

/// Every block a player can place is drawn, its middle in the hand: its shape no larger than a cell,
/// a free model than two (what lies flat leaves its cell on every side).
#[test]
fn every_placeable_block_is_drawn_around_the_hand() {
    let textures = load_block_textures(&default_content_dir()).unwrap();
    let blocks = game_content::test_support::shipped().registry;
    let looks = textures.pack.resolve(&blocks);
    let looks = looks.blocks;
    let pixels = textures.pixels();
    let placeable = crate::player::control::placeable_blocks(&blocks);
    for block in placeable {
        let name = blocks.name(block).unwrap();
        let shape =
            of_block(&blocks, &looks, &pixels, block).unwrap_or_else(|| panic!("{name}: no shape"));
        assert_wound(&shape.mesh);
        let positions = positions(&shape.mesh);
        let low = positions.iter().copied().reduce(Vec3::min).unwrap();
        let high = positions.iter().copied().reduce(Vec3::max).unwrap();
        assert!((low + high).length() < 1e-5, "{name}");
        let most = if looks.models().has(block) { 2.0 } else { 1.51 };
        assert!((high - low).max_element() <= most, "{name}");
        assert!(
            uvs(&shape.mesh)
                .iter()
                .all(|uv| uv.min_element() > 0.0 && uv.max_element() < 1.0),
            "{name}"
        );
        // The six faces' images, then the model's.
        let bytes = shape.image.data.as_ref().map_or(0, Vec::len);
        assert!(
            bytes >= 6 * 32 * 32 * 4 && bytes.is_multiple_of(32 * 32 * 4),
            "{name}"
        );
    }
}

/// Every one has a picture for its slot, with something in it.
#[test]
fn every_placeable_block_has_a_picture() {
    let textures = load_block_textures(&default_content_dir()).unwrap();
    let blocks = game_content::test_support::shipped().registry;
    let looks = textures.pack.resolve(&blocks).blocks;
    let pixels = textures.pixels();
    for block in crate::player::control::placeable_blocks(&blocks) {
        let name = blocks.name(block).unwrap();
        let look = ShadingLook::default();
        let icon = block_icon(&blocks, &looks, &pixels, block, IconPlace::default(), &look);
        let data = icon.and_then(|icon| icon.data).unwrap_or_default();
        let seen = data.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0);
        assert!(seen, "{name}");
    }
}

/// A block that is only its free model is held as its sheets, never as the box the crosshair takes.
#[test]
fn a_block_that_is_a_model_is_held_as_it() {
    let textures = load_block_textures(&default_content_dir()).unwrap();
    let blocks = game_content::test_support::shipped().registry;
    let looks = textures.pack.resolve(&blocks).blocks;
    let alone: Vec<BlockId> = blocks
        .ids()
        .filter(|&id| looks.models().is_alone(id))
        .collect();
    assert!(!alone.is_empty());
    for block in alone {
        let name = blocks.name(block).unwrap();
        let shape = of_block(&blocks, &looks, &textures.pixels(), block).unwrap();
        let faces = looks
            .models()
            .faces(block, Moved::default(), 0, blocks.links_alone(block));
        let quads: usize = faces.map(|face| 1 + usize::from(face.both_sides)).sum();
        assert_eq!(positions(&shape.mesh).len(), 4 * quads, "{name}");
    }
}

/// The image of each face is read the way up the terrain draws it: the corner at image left and
/// image top is where the face's own axes say.
#[test]
fn a_face_shows_its_image_the_way_up_the_terrain_does() {
    let textures = load_block_textures(&default_content_dir()).unwrap();
    let blocks = game_content::test_support::shipped().registry;
    let looks = BlockAppearances::default();
    let block = blocks
        .ids()
        .find(|&id| {
            blocks
                .state_shapes(id)
                .is_some_and(|shapes| shapes.selection.is_full())
        })
        .unwrap();
    let shape = of_block(&blocks, &looks, &textures.pixels(), block).unwrap();
    let (positions, uvs) = (positions(&shape.mesh), uvs(&shape.mesh));
    let normals = normals(&shape.mesh);
    for face in Face::ALL {
        let (right, down) = texture_axes(face);
        let column = f32::from(face as u8) / 6.0;
        let near = |at: Vec2| {
            let nearest = positions
                .iter()
                .zip(uvs.iter().zip(&normals))
                .filter(|(_, (_, normal))| **normal == direction(face))
                .find(|(_, (uv, _))| uv.distance(at) < 0.01)
                .map(|(position, _)| *position);
            nearest.unwrap_or_else(|| panic!("{face:?}: no corner at {at}"))
        };
        let expected =
            |u: f32, v: f32| (direction(face) + direction(right) * u + direction(down) * v) / 2.0;
        let top_left = near(Vec2::new(column, 0.0));
        assert!(top_left.distance(expected(-1.0, -1.0)) < 1e-5, "{face:?}");
        let bottom_right = near(Vec2::new(column + 1.0 / 6.0, 1.0));
        assert!(bottom_right.distance(expected(1.0, 1.0)) < 1e-5, "{face:?}");
    }
}

/// A tint colours the whole of a face, or only what the overlay covers, which leaves no hole.
#[test]
fn a_tint_is_in_the_image() {
    let mut image = vec![[255_u8, 255, 255, 255]; 1024];
    image[1] = [255, 255, 255, 0];
    let pixels = BlockPixels::of(vec![image.concat()]);
    let baked = |flags: FaceFlags| {
        let baked = bake(FaceTexture { layer: 0, flags }, [0, 255, 0], &pixels, false);
        [0, 4].map(|at| <[u8; 4]>::try_from(&baked[at..at + 4]).unwrap())
    };
    let (white, green) = ([255; 4], [0, 255, 0, 255]);
    assert_eq!(baked(FaceFlags(0)), [white, [255, 255, 255, 0]]);
    assert_eq!(baked(FaceFlags::TINTED), [green, [0, 255, 0, 0]]);
    let overlay = FaceFlags::TINTED.union(FaceFlags::OVERLAY);
    assert_eq!(baked(overlay), [green, white]);
}
