//! A picture of the land from above, from the 2D noises alone: no chunk is generated, so a map
//! of the whole world takes a moment. The `worldmap` example's height layer, and what a player
//! sees of a world before creating it.
//!
//! Its floats are free of the generator's determinism rules: the picture is not the world. It
//! shows land, sea and courses, never what is underground.

use game_voxel::WORLD_HALF_EXTENT;

use crate::WorldGenerator;

/// A square of the world to draw: `side × side` pixels of `scale × scale` blocks, `center` in
/// the middle.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Overview {
    pub center: (i32, i32),
    pub side: u32,
    pub scale: u32,
}

/// The first land beside the sea.
const COAST: [u8; 3] = [20, 40, 90];
/// A course over the sea level.
const COURSE: [u8; 3] = [90, 160, 220];

impl Overview {
    /// Longest side drawn: more is refused, so a caller cannot ask for unbounded work.
    pub const MAX_SIDE: u32 = 2048;

    /// The whole world on `side × side` pixels.
    pub fn whole_world(side: u32) -> Self {
        Self {
            center: (0, 0),
            side,
            scale: (2 * WORLD_HALF_EXTENT.unsigned_abs()).div_ceil(side.max(1)),
        }
    }

    /// World coordinate of pixel `p` along an axis centred on `c`, saturating.
    pub fn world(&self, c: i32, p: u32) -> i32 {
        let offset = (i64::from(p) - i64::from(self.side / 2)) * i64::from(self.scale);
        (i64::from(c) + offset).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }

    /// The picture's RGB pixels, row by row from the north-west; empty when the side is over
    /// [`Self::MAX_SIDE`]. A pixel is the block column at its middle, so land narrower than
    /// `scale` may be missed; a course wide enough to matter shows, a pixel wide at least.
    pub fn draw(&self, generator: &WorldGenerator) -> Vec<[u8; 3]> {
        if self.side > Self::MAX_SIDE {
            return Vec::new();
        }
        let sea_level = generator.sea_level;
        let (heights, courses): (Vec<i32>, Vec<bool>) = (0..self.side)
            .flat_map(|pz| (0..self.side).map(move |px| (px, pz)))
            .map(|(px, pz)| {
                let (x, z) = (self.world(self.center.0, px), self.world(self.center.1, pz));
                let land = generator
                    .sampler
                    .estimate_shown(x, z, 0.5 * self.scale as f32);
                (
                    land.surface - sea_level,
                    land.course_level > Some(sea_level),
                )
            })
            .unzip();
        let mut pixels = shade(&heights, self.side as usize, self.scale);
        for (pixel, course) in pixels.iter_mut().zip(courses) {
            if course {
                *pixel = COURSE;
            }
        }
        pixels
    }
}

/// The picture of `heights` (above the sea level, `side` per row) at `scale` blocks a pixel.
pub fn shade(heights: &[i32], side: usize, scale: u32) -> Vec<[u8; 3]> {
    // Neighbours clamped at the picture's border.
    let at = |x: usize, z: usize| {
        heights
            .get(z.min(side.saturating_sub(1)) * side + x.min(side.saturating_sub(1)))
            .copied()
            .unwrap_or(0)
    };
    let pixels = (0..side).flat_map(|z| (0..side).map(move |x| (x, z)));
    pixels
        .map(|(x, z)| {
            let height = at(x, z);
            let (west, east) = (at(x.saturating_sub(1), z), at(x + 1, z));
            let (north, south) = (at(x, z.saturating_sub(1)), at(x, z + 1));
            if height > 0 && [west, east, north, south].iter().any(|&h| h <= 0) {
                return COAST;
            }
            // Central differences, in blocks per block.
            let slope = |low: i32, high: i32| (high - low) as f32 / (2.0 * scale.max(1) as f32);
            scale_color(
                height_color(height),
                hillshade(slope(west, east), slope(north, south)),
            )
        })
        .collect()
}

/// Elevation ramp over the height above sea level: deep blue to light blue under it, then
/// green, ochre, grey and white.
fn height_color(h: i32) -> [u8; 3] {
    const STOPS: [(f32, [u8; 3]); 7] = [
        (-150.0, [10, 30, 80]),
        (0.0, [90, 160, 220]),
        (1.0, [90, 160, 70]),
        (40.0, [170, 170, 90]),
        (80.0, [150, 110, 80]),
        (110.0, [140, 140, 140]),
        (150.0, [250, 250, 250]),
    ];
    let h = h as f32;
    let mut color = STOPS[0].1;
    for w in STOPS.windows(2) {
        let ((x0, c0), (x1, c1)) = (w[0], w[1]);
        if h >= x1 {
            color = c1;
        } else if h > x0 {
            color = mix(c0, c1, (h - x0) / (x1 - x0));
        }
    }
    color
}

/// Lambert shading of a surface with slopes `dx`, `dz`, lit from the north-west (top left).
fn hillshade(dx: f32, dz: f32) -> f32 {
    let normal = [-dx, 1.0, -dz];
    let light = [-1.0, 1.5, -1.0];
    let dot: f32 = normal.iter().zip(light).map(|(n, l)| n * l).sum();
    let len = |v: [f32; 3]| v.iter().map(|c| c * c).sum::<f32>().sqrt();
    0.35 + 0.65 * (dot / (len(normal) * len(light))).max(0.0)
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    [0, 1, 2].map(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round() as u8)
}

fn scale_color(c: [u8; 3], k: f32) -> [u8; 3] {
    c.map(|v| (f32::from(v) * k).round().clamp(0.0, 255.0) as u8)
}

#[cfg(test)]
mod tests;
