//! The `pad` section of `client.ron`: how a controller is read, in the game and in the interface (`player::pad`).

use bevy::prelude::*;

#[derive(Resource, Clone, Debug, PartialEq)]
pub struct PadSettings {
    /// How fast the right stick, pushed whole, looks: as so many counts of a mouse in a second.
    pub look_speed: f32,
    pub invert_y: bool,
    /// How far from its middle the right stick begins to look, 0 to 1.
    pub dead_zone: f32,
    /// How far a stick is pushed to count as a key, 0 to 1.
    pub stick_press: f32,
    /// How long a way is held in a menu before it repeats, then between two.
    pub repeat_after_ms: u64,
    pub repeat_every_ms: u64,
}

impl Default for PadSettings {
    fn default() -> Self {
        Self {
            look_speed: 900.0,
            invert_y: false,
            dead_zone: 0.12,
            stick_press: 0.4,
            repeat_after_ms: 400,
            repeat_every_ms: 110,
        }
    }
}

impl PadSettings {
    /// How the right `stick` turns the view in a second, as counts of a mouse: from nothing at the edge of the dead zone,
    /// and slower near it, to aim.
    pub(crate) fn look(&self, stick: Vec2) -> Vec2 {
        let pushed = stick.length();
        if !pushed.is_finite() || pushed <= self.dead_zone {
            return Vec2::ZERO;
        }
        let part = ((pushed - self.dead_zone) / (1.0 - self.dead_zone).max(f32::EPSILON)).min(1.0);
        let turn = stick / pushed * part * part * self.look_speed;
        // A mouse counts down what a stick counts up.
        Vec2::new(turn.x, if self.invert_y { turn.y } else { -turn.y })
    }
}

/// When `player::pad` reads the controllers for the interface, in `PreUpdate`: a set, for what reads or writes the same.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum PadReading {
    /// The keys are written, before the keyboard's own system reads them.
    Types,
    /// The buttons that are the interface's are taken away, before the actions read them.
    Takes,
}

/// A button is asked for, for an action: no other is pressed by it.
#[derive(Resource, Default, Debug)]
pub(crate) struct PadAsked(pub bool);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stick_looks_from_the_edge_of_its_dead_zone() {
        let settings = PadSettings {
            look_speed: 100.0,
            dead_zone: 0.2,
            ..default()
        };
        assert_eq!(settings.look(Vec2::new(0.2, 0.0)), Vec2::ZERO);
        assert_eq!(settings.look(Vec2::splat(f32::NAN)), Vec2::ZERO);
        assert!(
            settings
                .look(Vec2::X)
                .abs_diff_eq(Vec2::new(100.0, 0.0), 1e-3)
        );
        // Up looks up; further than whole is whole.
        assert!(
            settings
                .look(Vec2::Y * 1.4)
                .abs_diff_eq(Vec2::new(0.0, -100.0), 1e-3)
        );
        let half = settings.look(Vec2::X * 0.6).x;
        assert!((half - 25.0).abs() < 1e-3, "{half}");
        let settings = PadSettings {
            invert_y: true,
            ..settings
        };
        assert!(settings.look(Vec2::Y).y > 0.0);
    }
}
