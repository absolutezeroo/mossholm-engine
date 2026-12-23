//! Corrections eased in (ADR 0070): when the server's state moves the predicted player
//! (lightyear's rollback replays the inputs from it, in `PreUpdate`), the simulation is right
//! at once, and the drawn player catches up from where it was drawn. Presentation only: the
//! simulation, the aim's reach and what is sent read the corrected position.
//!
//! Not lightyear's own visual correction: it blends the component itself, as a float; ours is
//! fixed-point and must hold exactly what the server simulates (ADR 0007).

use bevy::prelude::*;
use game_sim::SimPos;
use game_voxel::SubBlockPos;

use crate::coords::sub_block_to_vec3;
use crate::player::camera::OrbitCameraSettings;
use crate::player::control::LocalPlayer;

/// A drawn offset shorter than this, in blocks, is over.
const NOTHING: f32 = 1e-3;

/// How far from its simulated position the local player is still drawn.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct EasedCorrection {
    /// In blocks, from the simulated position to the drawn one.
    offset: Vec3,
    /// Its position when this frame's ticks were done: nothing but a correction changes it
    /// before the next frame's.
    left_at: Option<SubBlockPos>,
}

impl EasedCorrection {
    pub fn offset(&self) -> Vec3 {
        self.offset
    }

    /// Before a frame's ticks, the player being at `now`: what moved it since [`Self::leave`]
    /// is a correction, eased in unless longer than `most` blocks (a teleport is shown as it
    /// is).
    fn measure(&mut self, now: SubBlockPos, most: f32) {
        let Some(before) = self.left_at.replace(now).filter(|&before| before != now) else {
            return;
        };
        let moved = sub_block_to_vec3(SubBlockPos::new(
            before.x.wrapping_sub(now.x),
            before.y.wrapping_sub(now.y),
            before.z.wrapping_sub(now.z),
        ));
        self.offset = if moved.length() > most {
            Vec3::ZERO
        } else {
            // Several in a row never leave it farther behind than one may.
            (self.offset + moved).clamp_length_max(most)
        };
    }

    /// After a frame's ticks, which left the player at `now`: the offset to draw it with, `dt`
    /// seconds closer to nothing at `rate` per second (0 turns the easing off).
    pub(super) fn leave(&mut self, now: SubBlockPos, dt: f32, rate: f32) -> Vec3 {
        self.left_at = Some(now);
        self.offset *= if rate > 0.0 {
            (-rate * dt.max(0.0)).exp()
        } else {
            0.0
        };
        if self.offset.length() < NOTHING {
            self.offset = Vec3::ZERO;
        }
        self.offset
    }
}

pub(super) fn plugin(app: &mut App) {
    app.add_systems(
        RunFixedMainLoop,
        measure_correction.in_set(RunFixedMainLoopSystems::BeforeFixedMainLoop),
    );
}

fn measure_correction(
    settings: Res<'_, OrbitCameraSettings>,
    mut players: Query<'_, '_, (&SimPos, &mut EasedCorrection), With<LocalPlayer>>,
) {
    for (pos, mut correction) in &mut players {
        correction.measure(pos.0, settings.correction_smoothing_max);
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::SUB_BLOCK_UNITS;

    use super::*;

    const RATE: f32 = 15.0;
    const MOST: f32 = 1.5;
    const DT: f32 = 1.0 / 60.0;

    fn at(x: f32) -> SubBlockPos {
        SubBlockPos::new((x * SUB_BLOCK_UNITS as f32) as i32, 0, 0)
    }

    /// One frame: `corrected` is where the player stands before its ticks, `simulated` after.
    fn frame(correction: &mut EasedCorrection, corrected: f32, simulated: f32) -> f32 {
        correction.measure(at(corrected), MOST);
        simulated + correction.leave(at(simulated), DT, RATE).x
    }

    #[test]
    fn a_correction_is_never_seen_as_a_jump_and_ends_soon() {
        let mut correction = EasedCorrection::default();
        assert_eq!(frame(&mut correction, 0.0, 0.0), 0.0);
        assert_eq!(
            frame(&mut correction, 0.0, 0.25),
            0.25,
            "a move is no correction"
        );
        // Moved back by half a block, then standing still.
        let mut drawn = 0.25;
        for _ in 0..60 {
            let next = frame(&mut correction, -0.25, -0.25);
            assert!(next <= drawn && drawn - next < 0.13, "{drawn} then {next}");
            drawn = next;
        }
        assert_eq!(drawn, -0.25, "a second later, exactly where it is");
    }

    #[test]
    fn a_teleport_is_shown_as_it_is() {
        let mut correction = EasedCorrection::default();
        frame(&mut correction, 0.0, 0.0);
        frame(&mut correction, 0.5, 0.5);
        assert_ne!(correction.offset(), Vec3::ZERO);
        assert_eq!(frame(&mut correction, 40.0, 40.0), 40.0);
    }

    #[test]
    fn corrections_in_a_row_never_leave_it_farther_than_one_may() {
        let mut correction = EasedCorrection::default();
        frame(&mut correction, 0.0, 0.0);
        for step in 1..=20 {
            let x = step as f32;
            frame(&mut correction, x, x);
            assert!(correction.offset().length() <= MOST);
        }
    }

    #[test]
    fn a_rate_of_zero_turns_it_off() {
        let mut correction = EasedCorrection::default();
        correction.leave(at(0.0), DT, 0.0);
        correction.measure(at(1.0), MOST);
        assert_eq!(correction.leave(at(1.0), DT, 0.0), Vec3::ZERO);
    }
}
