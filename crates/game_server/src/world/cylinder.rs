//! The chunks around another, in a cylinder: those made ready around the spawn point (`spawn.rs`), and those a
//! benchmark has made beforehand (`prefill.rs`).

use game_voxel::ChunkPos;

/// Largest radius accepted by [`cylinder`] (and so `prefill_world`), in chunks: bounds the
/// work and the arithmetic (a cylinder of radius 64 and half-height 32 is about 840,000
/// chunks).
pub const MAX_PREFILL_RADIUS: i32 = 64;
/// Largest half-height accepted by [`cylinder`] (and so `prefill_world`), in chunks.
pub const MAX_PREFILL_HALF_HEIGHT: i32 = 32;

/// The chunks of the cylinder of `radius` chunks and `half_height` around `centre`
/// (`dx² + dz² <= radius²`, `|dy| <= half_height`) that are in the world, in a fixed order.
/// Both are clamped to `0..=`[`MAX_PREFILL_RADIUS`] and `0..=`[`MAX_PREFILL_HALF_HEIGHT`].
/// The prefilled area, and the spawn area (`spawn_area`, sorted).
pub fn cylinder(centre: ChunkPos, radius: i32, half_height: i32) -> Vec<ChunkPos> {
    let radius = radius.clamp(0, MAX_PREFILL_RADIUS);
    let half_height = half_height.clamp(0, MAX_PREFILL_HALF_HEIGHT);
    let mut chunks = Vec::new();
    for dy in -half_height..=half_height {
        for dz in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dz * dz > radius * radius {
                    continue;
                }
                let pos = ChunkPos::new(
                    centre.x.saturating_add(dx),
                    centre.y.saturating_add(dy),
                    centre.z.saturating_add(dz),
                );
                if pos.is_in_world() {
                    chunks.push(pos);
                }
            }
        }
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cylinder_is_round_and_bounded() {
        let centre = ChunkPos::new(0, 0, 0);
        // Radius 2: the 13 columns within 2 (5 × 5 minus the 4 corners and the 8 at distance √5).
        let flat = cylinder(centre, 2, 0);
        assert_eq!(flat.len(), 13);
        assert!(flat.contains(&ChunkPos::new(2, 0, 0)));
        assert!(!flat.contains(&ChunkPos::new(2, 0, 1)));
        assert_eq!(cylinder(centre, 2, 1).len(), 39);
        // Out of the world: dropped. Chunks reach y = 15 (`WORLD_MAX_Y` 512 blocks): around
        // y = 15, only the layers 14 and 15 stay.
        let top = cylinder(ChunkPos::new(0, 15, 0), 2, 1);
        assert_eq!(top.len(), 26);
        assert!(top.iter().all(|pos| pos.is_in_world() && pos.y <= 15));
        // Absurd sizes are clamped, never an overflow.
        assert!(cylinder(centre, i32::MAX, i32::MAX).len() <= 2 * 64 * 64 * 4 * 65);
    }
}
