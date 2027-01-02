//! The `view` layer: the generated blocks themselves, features and what is strewn between them
//! included, seen from above and from the south. A block is two pixels wide and high, one deep;
//! `scale` is not read. Fluids are clear, darker with the depth.

use std::collections::BTreeMap;

use game_voxel::{BlockId, BlockPos, BlockRegistry, ChunkPos};
use game_worldgen::{Generated, WorldGenerator};
use image::{Rgb, RgbImage};

use super::View;
use super::cells::{MISSING, SKY, WATER};
use super::drawing::mix;

/// The blocks drawn, from the sea level: lower ones and higher ones are left out.
const LOWEST: i32 = -150;
const HIGHEST: i32 = 120;

pub(super) fn oblique(
    generator: &WorldGenerator,
    registry: &BlockRegistry,
    sea_level: i32,
    view: View,
) -> RgbImage {
    let side = view.size as i32;
    let mut image = RgbImage::from_pixel(view.size, view.size, Rgb(SKY));
    let mut put = |x: i32, y: i32, color: [u8; 3]| {
        if (0..side).contains(&x) && (0..side).contains(&y) {
            image.put_pixel(x as u32, y as u32, Rgb(color));
        }
    };
    let (west, middle) = (view.center.0 - side / 4, view.center.1);
    // What the sea level's rows show, and what rises or sinks into them.
    let (north, south) = (
        middle - side / 2 + 2 * LOWEST,
        middle + side / 2 + 2 * HIGHEST,
    );
    let mut row: BTreeMap<ChunkPos, Generated> = BTreeMap::new();
    // From the back to the front: what is nearer is drawn over the rest.
    for z in north..=south {
        if z.rem_euclid(32) == 0 {
            row.clear();
        }
        let mut cell = |x: i32, y: i32, z: i32| {
            let (chunk, local) = BlockPos::new(x, y, z).split();
            let chunk = row
                .entry(chunk)
                .or_insert_with(|| generator.generate(chunk));
            let fluid = chunk.fluids.as_ref().map(|fluids| fluids.get(local));
            (chunk.blocks.get(local), fluid.unwrap_or(BlockId::AIR))
        };
        for y in sea_level + LOWEST..=sea_level + HIGHEST {
            // The row of its top on the image.
            let top = side / 2 + (z - middle) - 2 * (y - sea_level);
            if !(-2..side).contains(&top) {
                continue;
            }
            for x in west..west + side / 2 {
                let (block, _) = cell(x, y, z);
                if block == BlockId::AIR {
                    continue;
                }
                let above = cell(x, y + 1, z);
                let hidden = registry.collision(above.0).is_full() && above.0 != BlockId::AIR;
                let color = registry.color(block).unwrap_or(MISSING);
                let deep = (sea_level - y) as f32 / 90.0;
                let seen = |light: f32| {
                    let lit = mix([0; 3], color, light);
                    if above.1 == BlockId::AIR && y >= sea_level {
                        lit
                    } else {
                        mix(lit, WATER, 0.12 + 0.75 * deep)
                    }
                };
                let px = 2 * (x - west);
                for dx in 0..2 {
                    if !hidden {
                        put(px + dx, top, seen(1.0));
                    }
                    put(px + dx, top + 1, seen(0.72));
                    put(px + dx, top + 2, seen(0.66));
                }
            }
        }
    }
    image
}
