//! The wind's clock: how far each wind noise has scrolled, advanced every frame.
//!
//! The grass shader moves grass tips by two value noises sampled at the root in a frame
//! turned with the wind (`grass.wesl`, `wind_bend`): a slow, large **gust** and a fast,
//! small **flutter**, each scrolled along the wind by its phase here, plus rolling **waves**
//! (a sine across the wind, sharpened into crests, step G5) scrolled by theirs. A phase is a
//! distance in noise cells (in wavelengths for the waves), kept within [`WIND_PERIOD_CELLS`];
//! the shader wraps the noise lattice along the wind with the same period, and the sine
//! repeats every wavelength, so a wrapped phase shows exactly the same field: the wind never
//! jumps, however long the session. Bevy's `globals.time` would jump once an hour
//! (it wraps every 3600 s, `bevy_time` `DEFAULT_WRAP_PERIOD`), and an unwrapped `f32` time
//! loses its precision after hours. The phases are pure functions of the elapsed time and
//! the settings; the wind on a card depends only on its position and these phases (no RNG).

use bevy::prelude::*;

use super::GrassSettings;
use super::material::MIN_NOISE_SCALE;

/// Period of the wind noises along the wind, in noise cells: `WIND_PERIOD_CELLS` in
/// `grass.wesl` (checked by a test). A power of two (the shader masks the lattice index).
/// With the default gust cell of 24 blocks, the gust field repeats every 6144 blocks.
pub const WIND_PERIOD_CELLS: u32 = 256;

/// How far each wind noise has scrolled along the wind, in noise cells, and the waves, in
/// wavelengths, in `0..WIND_PERIOD_CELLS`.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct WindPhases {
    pub gust: f32,
    pub flutter: f32,
    pub wave: f32,
}

impl WindPhases {
    /// The phases `seconds` later, with the scroll speeds and cell sizes of `settings`.
    pub fn advanced(self, seconds: f32, settings: &GrassSettings) -> Self {
        Self {
            gust: advance(self.gust, seconds, settings.gust_speed, settings.gust_scale),
            flutter: advance(
                self.flutter,
                seconds,
                settings.flutter_speed,
                settings.flutter_scale,
            ),
            wave: advance(
                self.wave,
                seconds,
                settings.wave_speed,
                settings.wave_length,
            ),
        }
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<WindPhases>()
        .add_systems(Update, advance_wind);
}

/// Advances the phases by the frame's time (virtual time: the wind stops when the game is
/// paused). They keep going while grass is hidden, so it comes back where it would be.
fn advance_wind(
    time: Res<'_, Time>,
    settings: Res<'_, GrassSettings>,
    mut phases: ResMut<'_, WindPhases>,
) {
    let next = phases.advanced(time.delta_secs(), &settings);
    // No change detection while the wind is still.
    phases.set_if_neq(next);
}

/// `phase` moved by `seconds × speed` blocks, in cells of `scale` blocks, wrapped into
/// `0..WIND_PERIOD_CELLS`. A non-finite step (NaN or infinite setting) leaves it unchanged.
fn advance(phase: f32, seconds: f32, speed: f32, scale: f32) -> f32 {
    // Not `max`, which keeps a NaN.
    let scale = if scale > MIN_NOISE_SCALE {
        scale
    } else {
        MIN_NOISE_SCALE
    };
    let step = seconds * speed / scale;
    if !step.is_finite() {
        return phase;
    }
    let period = WIND_PERIOD_CELLS as f32;
    let wrapped = (phase + step).rem_euclid(period);
    // `rem_euclid` can round up to the period itself for a tiny negative value.
    if wrapped < period { wrapped } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phases_advance_by_speed_over_scale_and_wrap() {
        let period = WIND_PERIOD_CELLS as f32;
        // 5 blocks per second in 24-block cells: 0.5 s is 5 / 48 of a cell.
        assert!((advance(1.0, 0.5, 5.0, 24.0) - (1.0 + 5.0 / 48.0)).abs() < 1e-6);
        // Past the period: wrapped, the same point of the (periodic) noise.
        assert!((advance(period - 0.25, 1.0, 1.0, 1.0) - 0.75).abs() < 1e-4);
        // Backwards (a negative speed) wraps too.
        assert!((advance(0.25, 1.0, -1.0, 1.0) - (period - 0.75)).abs() < 1e-4);
        assert!((0.0..period).contains(&advance(0.0, 1.0, -1e-30, 1.0)));
        // A long session: still in range, still precise.
        let mut phase = 0.0;
        for _ in 0..100_000 {
            phase = advance(phase, 1.0 / 60.0, 4.5, 3.0);
            assert!((0.0..period).contains(&phase));
        }
    }

    #[test]
    fn bad_settings_never_break_the_phase() {
        assert_eq!(advance(3.0, 1.0, f32::NAN, 24.0), 3.0);
        assert_eq!(advance(3.0, 1.0, f32::INFINITY, 24.0), 3.0);
        assert_eq!(advance(3.0, 0.0, 5.0, 24.0), 3.0);
        // A zero or NaN cell size uses the smallest cell, never a division by zero.
        let small = advance(0.0, 1.0, 1.0, MIN_NOISE_SCALE);
        assert_eq!(advance(0.0, 1.0, 1.0, 0.0), small);
        assert_eq!(advance(0.0, 1.0, 1.0, f32::NAN), small);
    }

    #[test]
    fn the_wind_stands_still_without_speed() {
        let still = GrassSettings {
            gust_speed: 0.0,
            flutter_speed: 0.0,
            wave_speed: 0.0,
            ..GrassSettings::default()
        };
        let phases = WindPhases {
            gust: 7.0,
            flutter: 2.0,
            wave: 5.0,
        };
        assert_eq!(phases.advanced(10.0, &still), phases);
        let moving = phases.advanced(0.1, &GrassSettings::default());
        assert!(moving.gust > phases.gust && moving.flutter > phases.flutter);
        // 6 blocks per second, 20 blocks between crests: 0.1 s is 0.03 wavelength.
        assert!((moving.wave - 5.03).abs() < 1e-5);
    }
}
