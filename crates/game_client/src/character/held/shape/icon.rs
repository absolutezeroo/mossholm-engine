//! A block drawn for a slot as it is in the world, seen from above one of its corners. On the CPU: a
//! picture is made once per item, and a view of its own would cost the card a pass each.
//! Pure: faces and pixels in, an image out.

use bevy::image::ImageSampler;
use bevy::prelude::*;
use game_content::item_looks::IconPlace;

use super::{Built, Faces, SOLID, image};
use crate::character::raster::{Canvas, POINTS, brightness};
use crate::shading::ShadingLook;

/// The side of the image, in pixels: slots are drawn at about this size on a large screen.
const SIDE: usize = 96;
const ACROSS: usize = SIDE * POINTS;
/// How a block is turned when its file does not say: seen from above, its side towards +Z on the left and
/// the one towards +X on the right.
const TURN: [f32; 3] = [30.0, -45.0, 0.0];
/// How much larger than a whole block a small one is drawn at most, to fill its slot.
const LARGEST: f32 = 1.5;

/// The image of `block`, turned as `place` says, its sides as bright as `look` has them. `None` for one
/// with no side along the axes (crossed sheets), which is nothing to see from a corner, or drawn flat
/// by its file.
pub fn draw(block: &Built, place: IconPlace, look: &ShadingLook) -> Option<Image> {
    let along_an_axis = |normal: &[f32; 3]| normal.iter().any(|along| along.abs() > 0.999);
    if place.flat || !block.faces.normals.iter().any(along_an_axis) {
        return None;
    }
    let [x, y, z] = place.turn.unwrap_or(TURN).map(f32::to_radians);
    let turn = Quat::from_rotation_z(z) * Quat::from_rotation_x(x) * Quat::from_rotation_y(y);
    let canvas = canvas(block, turn, place.size.unwrap_or(1.0), look)?;
    let mut drawn = image(SIDE as u32, SIDE as u32, canvas.pixels());
    drawn.sampler = ImageSampler::linear();
    Some(drawn)
}

/// `block` drawn, turned so.
fn canvas(block: &Built, turn: Quat, size: f32, look: &ShadingLook) -> Option<Canvas> {
    let faces: &Faces = &block.faces;
    let turned: Vec<Vec3> = (faces.positions.iter())
        .map(|&at| turn * Vec3::from(at))
        .collect();
    let low = turned.iter().copied().reduce(Vec3::min)?;
    let high = turned.iter().copied().reduce(Vec3::max)?;
    let extent = |of: Vec3| of.x.max(of.y);
    // What a whole block takes, turned so.
    let cube = Mat3::from_quat(turn);
    let whole = extent(cube.x_axis.abs() + cube.y_axis.abs() + cube.z_axis.abs());
    let fits = extent(high - low).max(whole / LARGEST).recip();
    let scale = fits * size * ACROSS as f32;
    let middle = (low + high) / 2.0;
    let on_image = |at: Vec3| {
        let from_middle = (at - middle) * scale;
        let half = ACROSS as f32 / 2.0;
        Vec3::new(half + from_middle.x, half - from_middle.y, at.z)
    };

    // What is seen through is drawn over what is behind it, the farthest first.
    let blended = block.alpha == AlphaMode::Blend;
    let mut order: Vec<&[u32; 3]> = faces.indices.as_chunks::<3>().0.iter().collect();
    if blended {
        let depth = |corners: &[u32; 3]| -> f32 {
            let depths = corners.map(|corner| turned.get(corner as usize).map_or(0.0, |at| at.z));
            depths.iter().sum()
        };
        order.sort_by(|a, b| depth(a).total_cmp(&depth(b)));
    }

    let mut canvas = Canvas::new(SIDE, SIDE);
    for corners in order {
        let corner = |of: u32| {
            let of = of as usize;
            Some((*turned.get(of)?, Vec2::from(*faces.uvs.get(of)?)))
        };
        let [first, second, third] = *corners;
        let (Some(a), Some(b), Some(c)) = (corner(first), corner(second), corner(third)) else {
            continue;
        };
        let normal = Vec3::from(*faces.normals.get(first as usize)?);
        if (turn * normal).z <= 1e-4 {
            // Its back, or its edge.
            continue;
        }
        let light = brightness(normal, look);
        let corners = [a, b, c].map(|(at, uv)| (on_image(at), uv));
        // What is seen through hides nothing: it is drawn from the farthest.
        canvas.triangle(corners, !blended, |read| {
            let [r, g, b, alpha] = texel(block, read)?;
            let opacity = match block.alpha {
                AlphaMode::Opaque => 1.0,
                AlphaMode::Blend => f32::from(alpha) / 255.0,
                _ if alpha >= SOLID => 1.0,
                _ => return None,
            };
            let colour = LinearRgba::from(Srgba::rgb_u8(r, g, b));
            let colour = Vec3::new(colour.red, colour.green, colour.blue) * light;
            Some(colour.min(Vec3::ONE).extend(opacity))
        });
    }
    Some(canvas)
}

fn texel(block: &Built, at: Vec2) -> Option<[u8; 4]> {
    let place = |share: f32, side: u32| ((share * side as f32) as usize).min(side as usize - 1);
    let (x, y) = (place(at.x, block.width), place(at.y, block.height));
    let start = (y * block.width as usize + x) * 4;
    block.rgba.get(start..start + 4)?.try_into().ok()
}

#[cfg(test)]
mod tests;
