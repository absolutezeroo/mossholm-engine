//! What is between a sound and the ear ([`through`]): each block on the line takes the high tones first,
//! then the rest. The clearest of a few lines counts, so that a post hides nothing; a sound the air brings
//! around a wall comes from the last corner in sight, from as far as the way is long.

use bevy::prelude::*;
use game_voxel::BlockPos;

use super::room::Room;
use super::{Wall, between};

/// The tones an open way lets through, in Hz: all of them.
pub const ALL_TONES: f32 = 20_000.0;
/// The lowest a wall ever cuts at: what is left is a rumble.
const LEAST_TONES: f32 = 120.0;
/// How much of the tones, and of the loudness, a block of rock takes: `exp(-it)` is left.
const TONES: f32 = 2.2;
const LOUDNESS: f32 = 0.4;
/// Under it the way is as good as free.
const FREE: f32 = 0.05;
/// How far beside the straight line the others go, in blocks, and what each costs.
const BESIDE: f32 = 0.7;
const COST: f32 = 0.15;
/// What a corner costs.
const CORNER: f32 = 0.35;

/// How a sound gets to the ear.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Through {
    /// Where it seems to come from.
    pub at: Vec3,
    /// How far, along its way.
    pub far: f32,
    /// The tones left, up to this many Hz.
    pub tones: f32,
    /// How much of its loudness is left, the distance aside.
    pub left: f32,
}

impl Through {
    /// Nothing in the way.
    pub fn free(at: Vec3, ear: Vec3) -> Self {
        Self {
            at,
            far: at.distance(ear),
            tones: ALL_TONES,
            left: 1.0,
        }
    }

    /// `taken` of it is, the way being as it is.
    fn less(self, taken: f32) -> Self {
        Self {
            tones: (self.tones * (-taken * TONES).exp()).max(LEAST_TONES),
            left: self.left * (-taken * LOUDNESS).exp(),
            ..self
        }
    }
}

/// The least of what is between `at` and `ear`, along the line and a few beside it.
fn least_between(at: Vec3, ear: Vec3, wall_at: &impl Fn(BlockPos) -> Wall) -> f32 {
    let straight = between(at, ear, wall_at);
    if straight <= FREE {
        return straight;
    }
    let Some(way) = (ear - at).try_normalize() else {
        return straight;
    };
    let (across, up) = way.any_orthonormal_pair();
    let around = [
        across,
        -across,
        up,
        -up,
        across + up,
        across - up,
        up - across,
        -across - up,
    ];
    around.into_iter().fold(straight, |least, side| {
        let side = side * BESIDE;
        // Out to the side, along, and in again: both ends must be free to go there.
        let along = between(at + side, ear + side, wall_at);
        let ends = between(at, at + side, wall_at) + between(ear + side, ear, wall_at);
        let ends = ends + own(at + side, wall_at) + own(ear + side, wall_at);
        least.min(along + ends + COST)
    })
}

/// What the cell a point is in takes.
fn own(at: Vec3, wall_at: &impl Fn(BlockPos) -> Wall) -> f32 {
    let wall = wall_at(crate::coords::block_at(at));
    wall.along(Vec3::splat(1.0 / 3_f32.sqrt()))
}

/// How a sound at `at` gets to `ear`; `muffled`: how much walls take of this one.
pub fn through(
    at: Vec3,
    ear: Vec3,
    muffled: f32,
    room: &Room,
    wall_at: &impl Fn(BlockPos) -> Wall,
) -> Through {
    let free = Through::free(at, ear);
    if muffled <= 0.0 {
        return free;
    }
    let taken = least_between(at, ear, wall_at);
    let straight = free.less(taken * muffled);
    if taken <= CORNER {
        return straight;
    }
    let Some((corner, long)) = room.way_around(at, ear, wall_at) else {
        return straight;
    };
    let around = Through {
        at: ear + (corner - ear).normalize_or_zero() * long,
        far: long,
        ..free
    }
    .less(CORNER * muffled);
    // Louder by its opening, unless that is a long way about.
    let loud = |way: &Through| way.left / (1.0 + way.far);
    if loud(&around) > loud(&straight) {
        around
    } else {
        straight
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::rock;
    use super::*;

    const AT: Vec3 = Vec3::new(0.5, 0.5, 0.5);
    const EAR: Vec3 = Vec3::new(8.5, 0.5, 0.5);

    fn heard(muffled: f32, wall: impl Fn(BlockPos) -> bool) -> Through {
        let wall_at = |pos| if wall(pos) { rock() } else { Wall::OPEN };
        through(AT, EAR, muffled, &Room::default(), &wall_at)
    }

    #[test]
    fn walls_take_the_high_tones_first() {
        let free = heard(1.0, |_| false);
        assert_eq!(free, Through::free(AT, EAR));
        let one = heard(1.0, |pos| pos.x == 4);
        assert!((1500.0..3500.0).contains(&one.tones), "{one:?}");
        assert!((0.6..0.8).contains(&one.left), "{one:?}");
        let three = heard(1.0, |pos| (3..6).contains(&pos.x));
        assert!(three.tones < 200.0 && three.left < 0.35, "{three:?}");
        assert_eq!(three.at, AT, "no air goes around");
        assert_eq!(heard(0.0, |_| true), Through::free(AT, EAR));
    }

    /// A post in the middle of the way, or a wall with a window: heard as if it were not there, nearly.
    #[test]
    fn a_post_hides_nothing() {
        let post = heard(1.0, |pos| (pos.x, pos.z) == (4, 0));
        assert!(post.tones > 10_000.0, "{post:?}");
        let window = heard(1.0, |pos| pos.x == 4 && (pos.y, pos.z) != (1, 0));
        assert!(window.tones > 10_000.0, "{window:?}");
    }
}
