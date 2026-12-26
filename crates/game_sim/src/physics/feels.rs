//! How much of what blocks do to a body it feels (ADR 0055, `feels` and `climb`): the values read
//! from the world, brought towards those of a block that does nothing, before the body moves by
//! them. A body that feels everything takes them as they are.

use game_voxel::{
    motion::{Drag, Lift},
    surface::{Climb, Surface},
};

use crate::physics::body::{ClimbMotion, Feels};
use crate::physics::motion::Moving;
use crate::physics::player::share_of;

/// `value` brought towards `none` until `share` thousandths of the difference are left.
fn left(value: u16, none: u16, share: u16) -> u16 {
    let (value, none, share) = (i64::from(value), i64::from(none), i64::from(share));
    // Between the two: both fit.
    u16::try_from(none + (value - none) * share / 1000).unwrap_or(u16::MAX)
}

impl Feels {
    /// The surface it walks, jumps and bounces on.
    pub(crate) fn surface(&self, surface: Surface) -> Surface {
        if *self == Self::ALL {
            return surface;
        }
        let none = Surface::DEFAULT;
        let bounce = |value: u8| u8::try_from(left(u16::from(value), 0, self.bounce)).unwrap_or(0);
        Surface {
            slip: left(surface.slip, none.slip, self.slip),
            bounce: bounce(surface.bounce),
            sneak_bounce: bounce(surface.sneak_bounce),
            ..surface
        }
    }

    /// What moves it.
    pub(crate) fn moving(&self, moving: Moving) -> Moving {
        if *self == Self::ALL {
            return moving;
        }
        let none = Drag::NONE;
        Moving {
            // At 0 not even its switches: it may sprint through.
            drag: moving.drag.filter(|_| self.drag > 0).map(|drag| Drag {
                speed: left(drag.speed, none.speed, self.drag),
                fall: left(drag.fall, none.fall, self.drag),
                rise: left(drag.rise, none.rise, self.drag),
                jump: left(drag.jump, none.jump, self.drag),
                ..drag
            }),
            carry: moving.carry.filter(|_| self.carries > 0).map(|carry| {
                game_voxel::motion::Carry {
                    speed: share_of(carry.speed, self.carries),
                    ..carry
                }
            }),
            lifts: moving.lifts.map(|lift| {
                lift.filter(|_| self.lift > 0).map(|lift| Lift {
                    speed: share_of(lift.speed, self.lift),
                    ..lift
                })
            }),
        }
    }
}

impl ClimbMotion {
    /// How it climbs what is climbed as `climb`.
    pub(crate) fn of(&self, climb: Climb) -> Climb {
        Climb {
            up: share_of(climb.up, self.up),
            down: share_of(climb.down, self.down),
            sideways: share_of(climb.sideways, self.sideways),
            sneak_down: share_of(climb.sneak_down, self.sneak_down),
            ..climb
        }
    }
}
