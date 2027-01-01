//! Triangles drawn on the CPU into a small picture for the interface: a block in its slot
//! (`held::shape::icon`), a character in a screen (`portrait`). No camera and no pass of the card: such a
//! picture is made once and kept. Pure: corners and colours in, pixels out.

use std::ops::Range;

use bevy::prelude::*;

use crate::shading::ShadingLook;

/// How many points a pixel is the mean of, along each axis: edges at a slant are smooth.
pub const POINTS: usize = 2;
/// How much nearer a face must be to hide another: those of two boxes that touch are in one plane.
const NEARER: f32 = 1e-4;

/// How bright a face turned to `normal` is, as `face_brightness` in `lighting.wesl`.
pub fn brightness(normal: Vec3, look: &ShadingLook) -> f32 {
    let weight = normal * normal;
    let up = if normal.y >= 0.0 {
        look.top
    } else {
        look.bottom
    };
    weight.x * look.east_west + weight.y * up + weight.z * look.north_south
}

/// A corner of a triangle: where it is on the canvas, in points from its upper left, with how near it is
/// (the larger, the nearer), and where it reads its texture.
pub type Corner = (Vec3, Vec2);

/// A picture being drawn, or some rows of one, [`POINTS`] points a pixel along each axis.
pub struct Canvas {
    /// In pixels.
    width: usize,
    height: usize,
    /// The row of the picture its first one is.
    top: usize,
    /// The colours in linear light times their opacity.
    points: Vec<Vec4>,
    nearest: Vec<f32>,
}

impl Canvas {
    pub fn new(width: usize, height: usize) -> Self {
        Self::band(width, 0..height)
    }

    /// The `rows` alone of a picture, in pixels. The corners drawn in it are still places of the whole picture: what
    /// several bands show is what one canvas would.
    pub fn band(width: usize, rows: Range<usize>) -> Self {
        let height = rows.len();
        let points = width * POINTS * height * POINTS;
        Self {
            width,
            height,
            top: rows.start,
            points: vec![Vec4::ZERO; points],
            nearest: vec![f32::NEG_INFINITY; points],
        }
    }

    /// Draws a triangle, whichever way round it is. `colour` gives the colour in linear light, its opacity
    /// last, of a place of the texture; `None` where there is nothing. `hidden`: what is nearer hides it.
    pub fn triangle(
        &mut self,
        corners: [Corner; 3],
        hidden: bool,
        colour: impl Fn(Vec2) -> Option<Vec4>,
    ) {
        let [a, b, c] = corners;
        let at = [a.0, b.0, c.0];
        let area = cross(at[0], at[1], at[2].truncate());
        if area.abs() < f32::EPSILON {
            return;
        }
        let across = self.width * POINTS;
        let first = self.top * POINTS;
        let ends = |along: fn(&Vec3) -> f32, held: Range<usize>| {
            let along = at.each_ref().map(along);
            let least = along.iter().copied().fold(f32::INFINITY, f32::min);
            let most = along.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            // The float casts stop at 0 and at the largest number.
            (least as usize).max(held.start)..(most.ceil() as usize).min(held.end)
        };
        for y in ends(|at| at.y, first..first + self.height * POINTS) {
            for x in ends(|at| at.x, 0..across) {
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
                let place = (y - first) * across + x;
                let (Some(drawn), Some(nearest)) =
                    (self.points.get_mut(place), self.nearest.get_mut(place))
                else {
                    continue;
                };
                if hidden && depth <= *nearest + NEARER {
                    continue;
                }
                let read = a.1 * share.x + b.1 * share.y + c.1 * share.z;
                let Some(colour) = colour(read) else {
                    continue;
                };
                let opacity = colour.w;
                *nearest = depth;
                *drawn = (colour.truncate() * opacity).extend(opacity) + *drawn * (1.0 - opacity);
            }
        }
    }

    /// The mean of the points of each pixel, in sRGB. A pixel with nothing in it has the colour of those
    /// around it: the image is read between its pixels, and its rim would be dark.
    pub fn pixels(&self) -> Vec<u8> {
        let (width, height) = (self.width, self.height);
        let means: Vec<Vec4> = (0..width * height)
            .map(|pixel| {
                let (x, y) = (pixel % width * POINTS, pixel / width * POINTS);
                let rows = self.points.chunks(width * POINTS).skip(y).take(POINTS);
                let of_pixel = rows.flat_map(|row| row.iter().skip(x).take(POINTS));
                of_pixel.sum::<Vec4>() / (POINTS * POINTS) as f32
            })
            .collect();
        let near = |at: usize, side: usize| at.saturating_sub(1)..=(at + 1).min(side - 1);
        let around = |pixel: usize| -> Vec4 {
            let (x, y) = (pixel % width, pixel / width);
            near(y, height)
                .flat_map(|y| near(x, width).map(move |x| y * width + x))
                .filter_map(|at| means.get(at))
                .sum()
        };
        let mut rgba = Vec::with_capacity(means.len() * 4);
        for (pixel, mean) in means.iter().enumerate() {
            let seen = if mean.w > 0.0 { *mean } else { around(pixel) };
            let colour = seen.truncate() / seen.w.max(f32::EPSILON);
            let colour = LinearRgba::rgb(colour.x, colour.y, colour.z);
            let [r, g, b, _] = Srgba::from(colour).to_u8_array();
            rgba.extend([r, g, b, (mean.w * 255.0).round() as u8]);
        }
        rgba
    }
}

/// Twice the area of `a`, `b` and `c` on the image, its sign the way round they are.
fn cross(a: Vec3, b: Vec3, c: Vec2) -> f32 {
    (b.truncate() - a.truncate()).perp_dot(c - a.truncate())
}
