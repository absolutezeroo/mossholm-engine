//! The simulation's units for display and animation: `game_sim` counts lengths in fixed point
//! (1/4096 of a block, `SUB_BLOCK_UNITS`) and velocities per tick (`TICK_HZ`); the client shows
//! and animates blocks and blocks per second. Floats here never feed the simulation (INV-05).

use game_sim::TICK_HZ;
use game_voxel::SUB_BLOCK_UNITS;

/// Fixed-point length (1/4096 block) to blocks.
pub fn to_blocks(units: i32) -> f64 {
    f64::from(units) / f64::from(SUB_BLOCK_UNITS)
}

/// Fixed-point length to blocks as an `f32` (rendering), usable in a constant.
pub const fn to_blocks_f32(units: i32) -> f32 {
    units as f32 / SUB_BLOCK_UNITS as f32
}

/// Velocity in 1/4096 block per tick to blocks per second.
pub fn blocks_per_second(units_per_tick: i32) -> f64 {
    to_blocks(units_per_tick) * f64::from(TICK_HZ)
}

/// One unit per tick, in blocks per second (`f32`, for animation).
pub const BLOCKS_PER_SECOND_PER_UNIT: f32 = TICK_HZ as f32 / SUB_BLOCK_UNITS as f32;

/// Horizontal top speed, in blocks per second, of an acceleration `accel` (units per tick
/// per tick; fractional once scaled by a fly speed factor) under the drag `momentum` (the
/// 65,536ths of the speed kept each tick): where the drag cancels the acceleration,
/// `accel / (1 − momentum)`. Display and animation only: the simulation's integer steps land
/// a few units below it.
pub const fn top_speed(accel: f64, momentum: i32) -> f64 {
    accel / (1.0 - momentum as f64 / 65_536.0) / SUB_BLOCK_UNITS as f64 * TICK_HZ as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_point_to_blocks_handles_negatives() {
        assert_eq!(to_blocks(4096), 1.0);
        assert_eq!(to_blocks(-2048), -0.5);
        assert_eq!(to_blocks(-1), -1.0 / 4096.0);
        assert_eq!(to_blocks_f32(-2048), -0.5);
    }

    #[test]
    fn velocity_is_converted_to_blocks_per_second() {
        // 4096/30 units per tick = 1 block per second at 30 Hz.
        assert_eq!(blocks_per_second(4096), 30.0);
        assert_eq!(blocks_per_second(-2048), -15.0);
        assert_eq!(BLOCKS_PER_SECOND_PER_UNIT * 4096.0, 30.0);
    }

    /// No drag: the acceleration itself is the top speed (one block per tick = 30 blocks/s);
    /// half the speed kept each tick doubles it.
    #[test]
    fn top_speed_is_the_acceleration_over_the_drag() {
        assert_eq!(top_speed(4096.0, 0), 30.0);
        assert_eq!(top_speed(4096.0, 32_768), 60.0);
    }
}
