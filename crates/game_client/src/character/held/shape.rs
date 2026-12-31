//! The meshes of the items made here: a picture given thickness, and a block as small as a hand
//! holds it. Pure: pixels and boxes in, a mesh and its texture out. The picture of a block for a slot is
//! drawn from the same faces ([`icon`]).

mod icon;

use std::f32::consts::{FRAC_1_SQRT_2, SQRT_2};

use bevy::asset::RenderAssetUsages;
use bevy::image::ImageSampler;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use game_content::item_looks::IconPlace;
use game_voxel::{
    BlockFlags, BlockId, BlockRegistry, Face,
    appearance::{
        BlockAppearances, FaceFlags, FaceTexture, MODEL_UNITS, ModelQuad, Moved, texture_axes,
    },
    registry::Links,
};

use crate::block_textures::{BlockPixels, TEXTURE_SIZE};
use crate::content::ItemPicture;
use crate::shading::ShadingLook;

/// The alpha from which a pixel is there.
const SOLID: u8 = 128;
/// Where the grip of an item is in its picture, from the lower left, as a share of its side.
const GRIP: Vec2 = Vec2::splat(0.23);
/// The middle of a picture once drawn as [`of_picture`] does: up its diagonal from the grip.
pub const PICTURE_MIDDLE: Vec3 = Vec3::new(0.0, (0.5 - GRIP.x) * SQRT_2, 0.0);
/// How thick a picture is made, as a share of its side.
const THICKNESS: f32 = 1.0 / 16.0;
/// How far inside a pixel the corners of a face read its texture, in pixels: on the line between two
/// images, either could be read.
const INSET: f32 = 0.02;

/// A mesh and what it is drawn with.
pub struct Shape {
    pub mesh: Mesh,
    pub image: Image,
    pub alpha: AlphaMode,
}

/// A block's faces and the image they read, not given to the renderer yet.
struct Built {
    faces: Faces,
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    alpha: AlphaMode,
}

/// Flat faces, each of four vertices of its own.
#[derive(Default)]
struct Faces {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

impl Faces {
    /// The face of `corners` in order round it, seen from where `normal` points, whichever way round
    /// they are given.
    fn push(&mut self, corners: [Vec3; 4], uvs: [Vec2; 4], normal: Vec3) {
        // Bounded by the shapes: a picture of 64 pixels a side has at most 16,386 faces.
        let first = self.positions.len() as u32;
        self.positions.extend(corners.map(|at| at.to_array()));
        self.uvs.extend(uvs.map(|at| at.to_array()));
        self.normals.extend([normal.to_array(); 4]);
        let [a, b, c, d] = corners;
        // Of its diagonals: right where two corners are one.
        let facing = (c - a).cross(d - b).dot(normal) > 0.0;
        let halves = if facing {
            [[0, 1, 2], [0, 2, 3]]
        } else {
            [[0, 2, 1], [0, 3, 2]]
        };
        // Where two corners are one, one of the halves is a line.
        let is_seen = |half: &[u32; 3]| {
            let [a, b, c] = half.map(|corner| corners[corner as usize]);
            (b - a).cross(c - a) != Vec3::ZERO
        };
        let halves = halves.into_iter().filter(is_seen).flatten();
        self.indices.extend(halves.map(|corner| first + corner));
    }

    fn mesh(self) -> Mesh {
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs)
        .with_inserted_indices(Indices::U32(self.indices))
    }
}

pub fn image(width: u32, height: u32, rgba: Vec<u8>) -> Image {
    let size = Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let mut image = Image::new(
        size,
        TextureDimension::D2,
        rgba,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::nearest();
    image
}

/// `picture` a block a side and [`THICKNESS`] thick, its diagonal up: what it shows at the upper
/// right is its head (+Y), at the upper left its edge (-Z), and the origin is at [`GRIP`].
pub fn of_picture(picture: &ItemPicture) -> Shape {
    let side = picture.side as i32;
    let solid = |x: i32, y: i32| {
        (0..side).contains(&x)
            && (0..side).contains(&y)
            && (picture.rgba.get(((y * side + x) * 4 + 3) as usize)).is_some_and(|&a| a >= SOLID)
    };
    // A direction across the picture: right, up, and out of it.
    let turned = |v: Vec3| {
        Vec3::new(
            v.z,
            (v.x + v.y) * FRAC_1_SQRT_2,
            (v.x - v.y) * FRAC_1_SQRT_2,
        )
    };
    // Pixels from the upper left, and which side of the picture (-1 or 1).
    let place = |x: i32, y: i32, out: f32| {
        let across = Vec2::new(x as f32, (side - y) as f32) / side as f32 - GRIP;
        turned(across.extend(out * THICKNESS / 2.0))
    };
    let uv = |x: f32, y: f32| Vec2::new(x, y) / side as f32;
    let mut faces = Faces::default();
    let whole = [(0, 0), (side, 0), (side, side), (0, side)];
    for out in [-1.0, 1.0] {
        faces.push(
            whole.map(|(x, y)| place(x, y, out)),
            whole.map(|(x, y)| uv(x as f32, y as f32)),
            turned(Vec3::Z * out),
        );
    }
    // The rim: each pixel beside a hole has a face there, one for each run of them.
    for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
        for line in 0..side {
            let at = |along: i32| {
                if dx == 0 {
                    (along, line)
                } else {
                    (line, along)
                }
            };
            let edge = |along: i32| {
                let (x, y) = at(along);
                solid(x, y) && !solid(x + dx, y + dy)
            };
            let mut along = 0;
            while along < side {
                let start = along;
                while edge(along) {
                    along += 1;
                }
                if along == start {
                    along += 1;
                    continue;
                }
                // The side of the pixels the hole is on.
                let border = line + (dx + dy).max(0);
                let middle = line as f32 + 0.5;
                let (from, to) = (start as f32 + INSET, along as f32 - INSET);
                let (ends, read) = if dx == 0 {
                    (
                        [(start, border), (along, border)],
                        [uv(from, middle), uv(to, middle)],
                    )
                } else {
                    (
                        [(border, start), (border, along)],
                        [uv(middle, from), uv(middle, to)],
                    )
                };
                let [a, b] = ends;
                faces.push(
                    [
                        place(a.0, a.1, -1.0),
                        place(b.0, b.1, -1.0),
                        place(b.0, b.1, 1.0),
                        place(a.0, a.1, 1.0),
                    ],
                    [read[0], read[1], read[1], read[0]],
                    turned(Vec3::new(dx as f32, -dy as f32, 0.0)),
                );
            }
        }
    }
    Shape {
        mesh: faces.mesh(),
        image: image(picture.side, picture.side, picture.rgba.clone()),
        alpha: AlphaMode::Mask(f32::from(SOLID) / 255.0),
    }
}

/// `block` as large as in the world, its middle at the origin; `None` for one of no shape. It is its
/// free model, and the boxes the crosshair takes unless the model is all there is to see; its images
/// are those of its default look, still and without glow; a wire is the one that stands alone.
pub fn of_block(
    blocks: &BlockRegistry,
    looks: &BlockAppearances,
    pixels: &BlockPixels,
    block: BlockId,
) -> Option<Shape> {
    let built = build(blocks, looks, pixels, block)?;
    Some(Shape {
        mesh: built.faces.mesh(),
        image: image(built.width, built.height, built.rgba),
        alpha: built.alpha,
    })
}

/// The picture of `block` for a slot, as [`icon::draw`] says; its side towards +Z where that draws nothing.
pub fn block_icon(
    blocks: &BlockRegistry,
    looks: &BlockAppearances,
    pixels: &BlockPixels,
    block: BlockId,
    place: IconPlace,
    look: &ShadingLook,
) -> Option<Image> {
    let built = build(blocks, looks, pixels, block);
    built
        .and_then(|built| icon::draw(&built, place, look))
        .or_else(|| face_image(blocks, looks, pixels, block))
}

fn build(
    blocks: &BlockRegistry,
    looks: &BlockAppearances,
    pixels: &BlockPixels,
    block: BlockId,
) -> Option<Built> {
    let shapes = blocks.state_shapes(block)?;
    let models = looks.models();
    let boxes = if models.is_alone(block) {
        &[][..]
    } else {
        shapes.selection.boxes()
    };
    let model: Vec<(&ModelQuad, FaceTexture, bool)> = models
        .faces(block, Moved::default(), 0, Links::CROSS)
        .filter_map(|face| {
            let quad = models.quads().get(usize::from(face.quad))?;
            Some((quad, face.texture, face.both_sides))
        })
        .collect();
    let corner = |vertex: [u8; 3]| Vec3::from(vertex.map(f32::from)) / 16.0;
    let place = |at: [i16; 3]| Vec3::from(at.map(f32::from)) / f32::from(MODEL_UNITS);
    let ends = || {
        let of_boxes = boxes
            .iter()
            .flat_map(|one| [corner(one.min), corner(one.max)]);
        let of_model = model.iter().flat_map(|(quad, ..)| quad.corners);
        of_boxes.chain(of_model.map(|corner| place(corner.at)))
    };
    let (low, high) = (ends().reduce(Vec3::min)?, ends().reduce(Vec3::max)?);
    let middle = (low + high) / 2.0;

    // As the terrain draws a free model.
    let cutout = blocks.is(block, BlockFlags::CUTOUT) || !model.is_empty();
    let alpha = if looks.is_translucent(block) {
        AlphaMode::Blend
    } else if cutout {
        AlphaMode::Mask(f32::from(SOLID) / 255.0)
    } else {
        AlphaMode::Opaque
    };
    let look = looks.get(block);
    // The images side by side: the six faces', then those the model shows, each once.
    let mut images: Vec<FaceTexture> = Face::ALL.map(|face| look.face(face)).to_vec();
    let model: Vec<(&ModelQuad, usize, bool)> = model
        .into_iter()
        .map(|(quad, texture, both_sides)| {
            let known = images.iter().position(|&one| one == texture);
            let number = known.unwrap_or_else(|| {
                images.push(texture);
                images.len() - 1
            });
            (quad, number, both_sides)
        })
        .collect();
    // Where `at`, a place in the image `number`, is in the whole: a little inside its own.
    let read = |number: usize, at: Vec2| {
        let inset = 0.5 - INSET / TEXTURE_SIZE as f32;
        let at = (at - 0.5).clamp(Vec2::splat(-inset), Vec2::splat(inset)) + 0.5;
        Vec2::new((at.x + number as f32) / images.len() as f32, at.y)
    };
    let side = TEXTURE_SIZE as usize;
    let mut rgba = vec![0; side * images.len() * side * 4];
    for (number, &texture) in images.iter().enumerate() {
        let baked = bake(texture, look.tint, pixels, alpha == AlphaMode::Opaque);
        for (y, row) in baked.chunks_exact(side * 4).enumerate() {
            let start = (y * images.len() + number) * side * 4;
            if let Some(to) = rgba.get_mut(start..start + row.len()) {
                to.copy_from_slice(row);
            }
        }
    }

    let mut faces = Faces::default();
    for one in boxes {
        let (min, max) = (corner(one.min), corner(one.max));
        for face in Face::ALL {
            let normal = direction(face);
            let (right, down) = texture_axes(face);
            let (right, down) = (direction(right), direction(down));
            let centre = (min + max) / 2.0;
            let half = (max - min) / 2.0;
            let out = centre + normal * half;
            let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                .map(|(u, v)| out + (right * u + down * v) * half);
            let turns = look.face(face).flags.quarter_turns();
            let uvs = corners.map(|corner| {
                // From the middle of the cell, as the terrain's shader reads it.
                let from_middle = corner - 0.5;
                let mut at = Vec2::new(from_middle.dot(right), from_middle.dot(down));
                for _ in 0..turns {
                    at = Vec2::new(at.y, -at.x);
                }
                read(face as usize, at + 0.5)
            });
            faces.push(corners.map(|corner| corner - middle), uvs, normal);
        }
    }
    for (quad, number, both_sides) in model {
        let corners = quad.corners.map(|corner| place(corner.at) - middle);
        let uvs = quad.corners.map(|corner| {
            let at = Vec2::from(corner.uv.map(f32::from));
            read(number, at / f32::from(MODEL_UNITS))
        });
        let normal = Vec3::from(quad.across().map(|along| along as f32)).normalize_or_zero();
        faces.push(corners, uvs, normal);
        if both_sides {
            faces.push(corners, uvs, -normal);
        }
    }
    Some(Built {
        faces,
        width: TEXTURE_SIZE * images.len() as u32,
        height: TEXTURE_SIZE,
        rgba,
        alpha,
    })
}

/// The side of `block` towards +Z, flat.
fn face_image(
    blocks: &BlockRegistry,
    looks: &BlockAppearances,
    pixels: &BlockPixels,
    block: BlockId,
) -> Option<Image> {
    let opaque = !looks.is_translucent(block) && !blocks.is(block, BlockFlags::CUTOUT);
    let look = looks.get(block);
    let baked = bake(look.face(Face::PosZ), look.tint, pixels, opaque);
    let side = TEXTURE_SIZE as usize;
    let rgba = baked.get(..side * side * 4)?.to_vec();
    Some(image(TEXTURE_SIZE, TEXTURE_SIZE, rgba))
}

fn direction(face: Face) -> Vec3 {
    Vec3::from(face.offset().map(|axis| axis as f32))
}

/// The image of a face with the block's tint in it, as the terrain's shader mixes them: over the
/// whole of a tinted face, over what an overlay covers of one that has one.
fn bake(texture: FaceTexture, tint: [u8; 3], pixels: &BlockPixels, opaque: bool) -> Vec<u8> {
    let mut rgba = pixels.layer(texture.layer).unwrap_or_default().to_vec();
    let [r, g, b] = tint;
    let tint = LinearRgba::from(Srgba::rgb_u8(r, g, b));
    let overlay = texture.flags.contains(FaceFlags::OVERLAY);
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let [r, g, b, a] = *pixel;
        let covered = if overlay {
            f32::from(a) / 255.0
        } else {
            f32::from(u8::from(texture.flags.contains(FaceFlags::TINTED)))
        };
        let LinearRgba {
            red, green, blue, ..
        } = LinearRgba::WHITE.mix(&tint, covered);
        let own = LinearRgba::from(Srgba::rgb_u8(r, g, b));
        let mixed = LinearRgba::rgb(own.red * red, own.green * green, own.blue * blue);
        let [r, g, b, _] = Srgba::from(mixed).to_u8_array();
        *pixel = [r, g, b, if opaque || overlay { 255 } else { a }];
    }
    rgba
}

#[cfg(test)]
mod tests;
