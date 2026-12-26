//! The colours laid over characters (ADR 0086): what a status or a harm tints a body with. At most
//! [`TINTS`] at once, in the frame's buffer after what every lit material reads
//! ([`frame_light`](super::frame_light)); a character's meshes name theirs by its row, in their
//! `MeshTag`. Characters with the same colour share a row, so many who burn take one.

use bevy::prelude::*;

/// How many colours there may be at once; row 0 is none.
pub const TINTS: usize = 32;

/// How finely a colour is kept, a channel: what fades goes by so many steps.
const STEPS: f32 = 255.0;

/// A colour laid over a character: linear red, green and blue, then how much of it, each in 255ths.
/// Nothing of it is no colour, whichever it is.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Tinted([u8; 4]);

impl Tinted {
    /// `strength` of `color`, a linear colour, each from 0 to 1.
    #[must_use]
    pub fn new(color: Vec3, strength: f32) -> Self {
        let step = |value: f32| (super::finite_clamp(value, 0.0, 1.0) * STEPS).round() as u8;
        match step(strength) {
            0 => Self::default(),
            strength => Self([step(color.x), step(color.y), step(color.z), strength]),
        }
    }

    pub fn is_none(self) -> bool {
        self == Self::default()
    }

    fn data(self) -> [f32; 4] {
        self.0.map(|step| f32::from(step) / STEPS)
    }
}

/// The colours laid over the characters of this frame, by row.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct Tints([Tinted; TINTS]);

impl Default for Tints {
    fn default() -> Self {
        Self([Tinted::default(); TINTS])
    }
}

impl Tints {
    /// Makes room for `wanted`, all those of this frame: a colour that is still wanted keeps its row,
    /// another takes that of one that no longer is. The last ones have none when there are too many.
    pub fn hold(&mut self, wanted: &[Tinted]) {
        let Self(rows) = self;
        for &tint in wanted {
            if tint.is_none() || rows.contains(&tint) {
                continue;
            }
            // Row 0 stays none.
            let free = (rows.iter_mut().skip(1)).find(|row| row.is_none() || !wanted.contains(row));
            let Some(row) = free else {
                return;
            };
            *row = tint;
        }
    }

    /// The row of `tint`: 0, none, for one that has no room.
    #[must_use]
    pub fn row(&self, tint: Tinted) -> u8 {
        let at = self.0.iter().position(|row| *row == tint);
        at.and_then(|at| u8::try_from(at).ok()).unwrap_or(0)
    }

    /// The end of the frame's buffer.
    #[must_use]
    pub fn data(&self) -> [[f32; 4]; TINTS] {
        self.0.map(Tinted::data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn red(strength: f32) -> Tinted {
        Tinted::new(Vec3::X, strength)
    }

    #[test]
    fn a_colour_is_always_safe_and_nothing_of_it_is_none() {
        let odd = Tinted::new(Vec3::new(f32::NAN, 9.0, -1.0), 2.0);
        assert_eq!(odd.data(), [0.0, 1.0, 0.0, 1.0]);
        assert!(red(0.0).is_none() && red(f32::NAN).is_none() && red(0.001).is_none());
        assert!(!red(1.0).is_none());
    }

    #[test]
    fn a_colour_keeps_its_row_while_it_is_wanted() {
        let mut tints = Tints::default();
        let green = Tinted::new(Vec3::Y, 0.5);
        tints.hold(&[red(1.0), green, red(1.0), Tinted::default()]);
        assert_eq!((tints.row(red(1.0)), tints.row(green)), (1, 2));
        assert_eq!(tints.row(Tinted::default()), 0);
        // The first fades: what it was gives its row to what it is, and the other stays.
        tints.hold(&[green, red(0.5)]);
        assert_eq!((tints.row(red(0.5)), tints.row(green)), (1, 2));
        assert_eq!(tints.row(red(1.0)), 0, "no longer there");
        assert_eq!(tints.data()[2], [0.0, 1.0, 0.0, 128.0 / 255.0]);
        assert_eq!(tints.data()[0], [0.0; 4]);
    }

    #[test]
    fn past_the_last_row_there_is_no_colour() {
        let mut tints = Tints::default();
        let all: Vec<Tinted> = (1..=40).map(|step| red(step as f32 / 40.0)).collect();
        tints.hold(&all);
        let rows: Vec<u8> = all.iter().map(|tint| tints.row(*tint)).collect();
        assert_eq!(rows[..31], (1..=31).collect::<Vec<u8>>());
        assert_eq!(rows[31..], [0; 9]);
    }
}
