//! How a creature is drawn that holds on to a block (`game_sim`'s `cling`, ADR 0097): lying along its side with its feet on
//! it, its nose the way it goes, or upside down under it. It comes into that and out of it over a moment, as it turns.

use std::f32::consts::TAU;

use bevy::prelude::*;
use game_sim::{BodyMotion, PlayerState, faced_side};

use crate::units::to_blocks_f32;

/// Under this speed one keeps the way it is turned, in units per tick.
const STILL: f32 = 20.0;
/// How little of it is left when it is out of it.
const OUT: f32 = 0.01;

/// How one is drawn as it holds on, last.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Hold {
    /// How far into it, from 0 to 1.
    into: f32,
    /// The way its nose goes along the side it holds.
    way: Vec3,
    turned: Quat,
    /// From its feet to where its model stands on the block.
    off: Vec3,
}

impl Default for Hold {
    fn default() -> Self {
        Self {
            into: 0.0,
            way: Vec3::Y,
            turned: Quat::IDENTITY,
            off: Vec3::ZERO,
        }
    }
}

impl Hold {
    /// Goes on by `share` of the way to how a `body` in `state` is drawn, which looks by `yaw`.
    pub(super) fn go_on(&mut self, state: &PlayerState, body: &BodyMotion, yaw: u16, share: f32) {
        if !state.movement.clinging() {
            self.into -= self.into * share;
            if self.into < OUT {
                *self = Self::default();
            }
            return;
        }
        let (turned, off) = if state.movement.under() {
            let heads = Quat::from_rotation_y(f32::from(yaw) / 65_536.0 * TAU);
            let under = standing(heads * Vec3::NEG_Z, Vec3::NEG_Y);
            (under, Vec3::Y * to_blocks_f32(body.height))
        } else {
            let (x, z) = faced_side(yaw);
            let toward = Vec3::new(x as f32, 0.0, z as f32);
            let vel = Vec3::new(state.vel.x as f32, state.vel.y as f32, state.vel.z as f32);
            if vel.length() > STILL {
                self.way = vel;
            }
            // Along the side alone: the way it went before it took hold of it may be into it.
            let along = self.way.reject_from_normalized(toward);
            self.way = along.try_normalize().unwrap_or(Vec3::Y);
            let middle = Vec3::Y * (to_blocks_f32(body.height) / 2.0);
            let off = middle + toward * to_blocks_f32(body.half_width);
            (standing(self.way, -toward), off)
        };
        if self.into == 0.0 {
            (self.turned, self.off) = (turned, off);
        } else {
            self.turned = self.turned.slerp(turned, share);
            self.off = self.off.lerp(off, share);
        }
        self.into += (1.0 - self.into) * share;
    }

    /// Where its model is, its feet at `feet`, which stands so when it holds on to nothing.
    pub(super) fn over(&self, feet: Vec3, stands: Transform) -> Transform {
        if self.into == 0.0 {
            return stands;
        }
        Transform {
            translation: (stands.translation).lerp(feet + self.off, self.into),
            rotation: stands.rotation.slerp(self.turned, self.into),
            ..stands
        }
    }
}

/// A model, whose front is -Z, turned `ahead` with its head toward `up`, at right angles to it.
fn standing(ahead: Vec3, up: Vec3) -> Quat {
    Quat::from_mat3(&Mat3::from_cols(ahead.cross(up), up, -ahead))
}

#[cfg(test)]
mod tests {
    use game_protocol::MoveInput;
    use game_sim::MoveState;
    use game_voxel::SubBlockPos;

    use super::*;

    fn holds(vel: SubBlockPos, bits: u8) -> PlayerState {
        PlayerState {
            vel,
            movement: MoveState {
                prev_modes: MoveInput::CLING | bits,
                ..MoveState::default()
            },
            ..PlayerState::default()
        }
    }

    fn is_near(one: Vec3, other: Vec3) {
        assert!(one.distance(other) < 1e-4, "{one} {other}");
    }

    /// Up a side to the north: nose up, back to the south, its feet on the side.
    #[test]
    fn one_on_a_side_lies_along_it_the_way_it_goes() {
        let body = BodyMotion::DEFAULT;
        let half = to_blocks_f32(body.half_width);
        let middle = to_blocks_f32(body.height) / 2.0;
        for (vel, nose) in [
            (SubBlockPos::new(0, 300, 0), Vec3::Y),
            (SubBlockPos::new(0, -300, 0), Vec3::NEG_Y),
            (SubBlockPos::new(300, 0, 0), Vec3::X),
        ] {
            let mut hold = Hold::default();
            hold.go_on(&holds(vel, 0), &body, 0, 1.0);
            let place = hold.over(Vec3::ONE, Transform::IDENTITY);
            is_near(place.rotation * Vec3::NEG_Z, nose);
            is_near(place.rotation * Vec3::Y, Vec3::Z);
            is_near(place.translation, Vec3::ONE + Vec3::new(0.0, middle, -half));
            // At rest it stays turned as it was.
            hold.go_on(&holds(SubBlockPos::default(), 0), &body, 0, 1.0);
            let place = hold.over(Vec3::ONE, Transform::IDENTITY);
            is_near(place.rotation * Vec3::NEG_Z, nose);
        }
    }

    #[test]
    fn one_under_a_block_hangs_from_it_upside_down() {
        let body = BodyMotion::DEFAULT;
        let mut hold = Hold::default();
        let state = holds(SubBlockPos::default(), MoveState::UNDER);
        // A quarter turn faces -X.
        hold.go_on(&state, &body, 1 << 14, 1.0);
        let place = hold.over(Vec3::ZERO, Transform::IDENTITY);
        is_near(place.rotation * Vec3::NEG_Z, Vec3::NEG_X);
        is_near(place.rotation * Vec3::Y, Vec3::NEG_Y);
        is_near(place.translation, Vec3::Y * to_blocks_f32(body.height));
    }

    /// Once it let go, it comes to stand as any, and is then exactly so.
    #[test]
    fn one_that_lets_go_stands_again() {
        let body = BodyMotion::DEFAULT;
        let stands = Transform::from_xyz(1.0, 2.0, 3.0);
        let mut hold = Hold::default();
        assert_eq!(hold.over(Vec3::ONE, stands), stands);
        hold.go_on(&holds(SubBlockPos::new(0, 300, 0), 0), &body, 0, 0.5);
        assert_ne!(hold.over(Vec3::ONE, stands), stands);
        for _ in 0..20 {
            hold.go_on(&PlayerState::default(), &body, 0, 0.5);
        }
        assert_eq!(hold.over(Vec3::ONE, stands), stands);
    }
}
