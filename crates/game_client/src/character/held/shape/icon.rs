//! A block drawn for a slot as it is in the world, seen from above one of its corners. On the CPU: a
//! picture is made once per item, and a view of its own would cost the card a pass each.
//! Pure: faces and pixels in, an image out.

use bevy::image::ImageSampler;
use bevy::prelude::*;
use game_content::item_looks::IconPlace;

use super::{Built, Faces, SOLID, image};
use crate::shading::ShadingLook;

/// The side of the image, in pixels: slots are drawn at about this size on a large screen.
const SIDE: usize = 96;
/// How many points a pixel is the mean of, along each axis: edges at a slant are smooth.
const POINTS: usize = 2;
const ACROSS: usize = SIDE * POINTS;
/// How a block is turned when its file does not say: seen from above, its side towards +Z on the left and
/// the one towards +X on the right.
const TURN: [f32; 3] = [30.0, -45.0, 0.0];
/// How much larger than a whole block a small one is drawn at most, to fill its slot.
const LARGEST: f32 = 1.5;
/// How much nearer a face must be to hide another: those of two boxes that touch are in one plane.
const NEARER: f32 = 1e-4;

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
    let points = points(block, turn, place.size.unwrap_or(1.0), look)?;
    let mut drawn = image(SIDE as u32, SIDE as u32, pixels(&points));
    drawn.sampler = ImageSampler::linear();
    Some(drawn)
}

/// As `face_brightness` in `lighting.wesl`.
fn brightness(normal: Vec3, look: &ShadingLook) -> f32 {
    let weight = normal * normal;
    let up = if normal.y >= 0.0 {
        look.top
    } else {
        look.bottom
    };
    weight.x * look.east_west + weight.y * up + weight.z * look.north_south
}

/// The points of the image, their colours in linear light times their opacity.
fn points(block: &Built, turn: Quat, size: f32, look: &ShadingLook) -> Option<Vec<Vec4>> {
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

    let mut points = vec![Vec4::ZERO; ACROSS * ACROSS];
    let mut nearest = vec![f32::NEG_INFINITY; ACROSS * ACROSS];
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
        let at = [a.0, b.0, c.0].map(on_image);
        let area = cross(at[0], at[1], at[2].truncate());
        if area.abs() < f32::EPSILON {
            continue;
        }
        let ends = |along: fn(&Vec3) -> f32| {
            let along = at.each_ref().map(along);
            let least = along.iter().copied().fold(f32::INFINITY, f32::min);
            let most = along.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            // The float casts stop at 0 and at the largest number.
            (least as usize)..(most.ceil() as usize).min(ACROSS)
        };
        for y in ends(|at| at.y) {
            for x in ends(|at| at.x) {
                let point = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let share = Vec3::new(
                    cross(at[1], at[2], point),
                    cross(at[2], at[0], point),
                    cross(at[0], at[1], point),
                ) / area;
                // Two halves of a face leave no point of their common edge to neither.
                if share.min_element() < -1e-5 {
                    continue;
                }
                let depth = share.dot(Vec3::new(at[0].z, at[1].z, at[2].z));
                let place = y * ACROSS + x;
                let (Some(drawn), Some(nearest)) = (points.get_mut(place), nearest.get_mut(place))
                else {
                    continue;
                };
                if !blended && depth <= *nearest + NEARER {
                    continue;
                }
                let read = a.1 * share.x + b.1 * share.y + c.1 * share.z;
                let Some([r, g, b, alpha]) = texel(block, read) else {
                    continue;
                };
                let opacity = match block.alpha {
                    AlphaMode::Opaque => 1.0,
                    AlphaMode::Blend => f32::from(alpha) / 255.0,
                    _ if alpha >= SOLID => 1.0,
                    _ => continue,
                };
                let colour = LinearRgba::from(Srgba::rgb_u8(r, g, b));
                let colour = Vec3::new(colour.red, colour.green, colour.blue) * light;
                let colour = colour.min(Vec3::ONE);
                *nearest = depth;
                *drawn = (colour * opacity).extend(opacity) + *drawn * (1.0 - opacity);
            }
        }
    }
    Some(points)
}

/// Twice the area of `a`, `b` and `c` on the image, its sign the way round they are.
fn cross(a: Vec3, b: Vec3, c: Vec2) -> f32 {
    (b.truncate() - a.truncate()).perp_dot(c - a.truncate())
}

fn texel(block: &Built, at: Vec2) -> Option<[u8; 4]> {
    let place = |share: f32, side: u32| ((share * side as f32) as usize).min(side as usize - 1);
    let (x, y) = (place(at.x, block.width), place(at.y, block.height));
    let start = (y * block.width as usize + x) * 4;
    block.rgba.get(start..start + 4)?.try_into().ok()
}

/// The mean of the points of each pixel, in sRGB. A pixel with nothing in it has the colour of those
/// around it: the image is read between its pixels, and its rim would be dark.
fn pixels(points: &[Vec4]) -> Vec<u8> {
    let means: Vec<Vec4> = (0..SIDE * SIDE)
        .map(|pixel| {
            let (x, y) = (pixel % SIDE * POINTS, pixel / SIDE * POINTS);
            let rows = points.as_chunks::<ACROSS>().0.iter().skip(y).take(POINTS);
            let of_pixel = rows.flat_map(|row| row.iter().skip(x).take(POINTS));
            of_pixel.sum::<Vec4>() / (POINTS * POINTS) as f32
        })
        .collect();
    let around = |pixel: usize| -> Vec4 {
        let (x, y) = (pixel % SIDE, pixel / SIDE);
        let near = |at: usize| at.saturating_sub(1)..=(at + 1).min(SIDE - 1);
        near(y)
            .flat_map(|y| near(x).map(move |x| y * SIDE + x))
            .filter_map(|at| means.get(at))
            .sum()
    };
    let mut rgba = Vec::with_capacity(means.len() * 4);
    for (pixel, mean) in means.iter().enumerate() {
        let seen = if mean.w > 0.0 { *mean } else { around(pixel) };
        let colour = seen.truncate() / seen.w.max(f32::EPSILON);
        let [r, g, b, _] = Srgba::from(LinearRgba::rgb(colour.x, colour.y, colour.z)).to_u8_array();
        rgba.extend([r, g, b, (mean.w * 255.0).round() as u8]);
    }
    rgba
}

#[cfg(test)]
mod tests;
