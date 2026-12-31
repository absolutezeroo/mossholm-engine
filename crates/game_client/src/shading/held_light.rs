//! The local held light (ADR 0042; the owner's choice of 2026-12-20: purely visual,
//! the local player first): what the block bar holds lights the terrain and the
//! characters around the player's eyes with the light its item's look says (`light` in
//! `assets/items/`), else the emission of the block it places, one level less per block of
//! distance, in each channel, as a block light would. Nothing is computed per block nor
//! meshed again: the shaders read [`HeldLight`] from the buffer of what the frame shares
//! ([`frame_light`](super::frame_light)), written in place when the light moves. It ignores
//! walls (a light through a thin wall is the price of no light engine per frame). The light the
//! other players hold is not drawn.

use bevy::prelude::*;
use game_voxel::light::{Emission, MAX_LIGHT_LEVEL};

/// `HeldLight` in `frame_light.wesl`: `color`'s red, green and blue are the held block's levels
/// over 15 (0 to 1; all 0 when it emits nothing), `origin`'s xyz where it shines from (the
/// local player's eyes, world blocks). The `w`s are unused.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct HeldLight {
    pub color: Vec4,
    pub origin: Vec4,
}

impl HeldLight {
    /// The light of a block emitting `emission` held at `eyes`; none without either.
    #[must_use]
    pub fn of(emission: Option<Emission>, eyes: Option<Vec3>) -> Self {
        match (emission.filter(|emission| !emission.is_none()), eyes) {
            (Some(emission), Some(eyes)) => {
                let level = |channel: u8| f32::from(channel) / f32::from(MAX_LIGHT_LEVEL);
                let [red, green, blue] = emission.channels();
                Self {
                    color: Vec4::new(level(red), level(green), level(blue), 0.0),
                    origin: eyes.extend(0.0),
                }
            }
            _ => Self::default(),
        }
    }

    /// Its part of the buffer.
    pub(crate) fn data(self) -> [[f32; 4]; 2] {
        [self.color.to_array(), self.origin.to_array()]
    }
}

/// Writes [`HeldLight`] from what the player holds and where it is this frame (`scene_light::held_light`).
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FollowsHand;

#[cfg(test)]
mod tests {
    use super::*;

    /// A lamp held lights at its levels over 15 from the eyes; nothing held, a block that
    /// emits nothing or no player gives no light.
    #[test]
    fn the_held_light_is_the_blocks_emission_at_the_eyes() {
        let amber = Emission::new(15, 12, 7);
        let eyes = Vec3::new(1.0, 2.0, 3.0);
        let light = HeldLight::of(amber, Some(eyes));
        assert_eq!(light.color, Vec4::new(1.0, 12.0 / 15.0, 7.0 / 15.0, 0.0));
        assert_eq!(light.origin, Vec4::new(1.0, 2.0, 3.0, 0.0));
        for none in [
            HeldLight::of(None, Some(eyes)),
            HeldLight::of(Some(Emission::NONE), Some(eyes)),
            HeldLight::of(amber, None),
        ] {
            assert_eq!(none, HeldLight::default());
        }
    }
}
