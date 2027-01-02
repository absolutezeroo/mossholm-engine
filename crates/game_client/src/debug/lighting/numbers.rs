//! The levels of light written on the ground: where one can stand around a place, and the lines of the numbers.

use std::f32::consts::FRAC_PI_2;

use bevy::prelude::*;
use game_sim::{VoxelWorld, collision_in};
use game_voxel::light::{Light, SKY};
use game_voxel::shape::GRID;
use game_voxel::{BlockPos, BlockRegistry};

use crate::debug_options::{LightColors, LightRead};
use crate::terrain::light::TerrainLight;

/// Over the ground, in blocks.
const ABOVE: f32 = 0.02;

/// A level of light, and where it is written, in blocks from the center.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Number {
    pub at: Vec3,
    pub level: u8,
}

/// The level of `light` that is read.
pub fn level(read: LightRead, light: Light) -> u8 {
    let blocks = light.iter().take(SKY).copied().max().unwrap_or(0);
    match read {
        LightRead::Blocks => blocks,
        LightRead::Sky => light[SKY],
        LightRead::Brightest => blocks.max(light[SKY]),
    }
}

/// How high what stands in the cell `at` holds one up, in sixteenths from its bottom; `None`: one goes through it.
fn top((world, registry): (&VoxelWorld, &BlockRegistry), at: BlockPos) -> Option<u8> {
    let cell = world.cell(at)?;
    let highest = |id| {
        let shape = collision_in(world, registry, id, at);
        shape.boxes().iter().map(|one| one.max[1]).max()
    };
    highest(cell.first).max(highest(cell.second))
}

/// The light at each place where one can stand, as far as `radius` from `center` on each axis.
pub fn around(
    (center, radius): (BlockPos, u32),
    read: LightRead,
    land: (&VoxelWorld, &BlockRegistry),
    light: &TerrainLight,
) -> Vec<Number> {
    // A setting of a few tens of blocks.
    let radius = i32::try_from(radius).unwrap_or(0);
    let mut numbers = Vec::new();
    for x in -radius..=radius {
        for z in -radius..=radius {
            let ground = |y: i32| BlockPos::new(center.x + x, center.y + y, center.z + z);
            for y in -radius..=radius {
                let Some(high) = top(land, ground(y)) else {
                    continue;
                };
                // On a whole block or a taller one, in the cell over it, which must be free; else in its own.
                let is_whole = high >= GRID;
                if is_whole && top(land, ground(y + 1)).is_some() {
                    continue;
                }
                let stands = ground(if is_whole { y + 1 } else { y });
                let Some(there) = light.light(stands) else {
                    continue;
                };
                let high = y as f32 + f32::from(high) / f32::from(GRID) + ABOVE;
                numbers.push(Number {
                    at: Vec3::new(x as f32 + 0.5, high, z as f32 + 0.5),
                    level: level(read, there),
                });
            }
        }
    }
    numbers
}

/// The lines of `numbers`, `size` blocks tall, flat on the ground, their top the way that the camera looks: `quarter`
/// turns to the left from the north.
pub fn lines(numbers: &[Number], quarter: i32, size: f32, colors: &LightColors) -> GizmoAsset {
    let mut lines = GizmoAsset::default();
    let turned = Quat::from_rotation_y(quarter as f32 * FRAC_PI_2);
    // A text is written upright, seen from the south.
    let lying = turned * Quat::from_rotation_x(-FRAC_PI_2);
    for number in numbers {
        lines.text(
            Isometry3d::new(number.at, lying),
            &number.level.to_string(),
            size,
            Vec2::ZERO,
            colors.of(number.level),
        );
    }
    lines
}
