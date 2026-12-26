//! What a place gives back of a sound ([`echo`]): lines leave it every way and come back from what they
//! hit, each time with less, as the blocks say. How long they went and how many end near the ear say how
//! much goes to a short, a middle and a long echo. In the open nothing comes back.

use std::f32::consts::TAU;

use bevy::prelude::*;
use game_voxel::BlockPos;

use super::{Wall, between, march};

/// How far a line goes before nothing comes back, in blocks.
const FAR: f32 = 48.0;
/// How long the way of a short echo is at most, and from where one is long, in blocks.
const SHORT: f32 = 14.0;
const LONG: f32 = 48.0;
/// What is left of what comes back from a corner the ear is not in sight of.
const HIDDEN: f32 = 0.35;

/// How many echoes there are: a short one, a middle one and a long one.
pub const ECHOES: usize = 3;

/// How much goes to each echo, 0 to 1.
pub type Echo = [f32; ECHOES];

/// How well it is worked out.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Quality {
    pub lines: u16,
    pub turns: u16,
}

/// How much of a way that long goes to each echo: 1 in all.
fn shared(way: f32) -> Echo {
    let middle = (SHORT * LONG).sqrt();
    if way <= SHORT {
        [1.0, 0.0, 0.0]
    } else if way <= middle {
        let share = (way - SHORT) / (middle - SHORT);
        [1.0 - share, share, 0.0]
    } else if way <= LONG {
        let share = (way - middle) / (LONG - middle);
        [0.0, 1.0 - share, share]
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// `count` ways spread evenly.
fn ways(count: u16) -> impl Iterator<Item = Vec3> {
    let count = f32::from(count.max(1));
    (0..count as u16).map(move |place| {
        // The golden angle, down from the top.
        let place = f32::from(place) + 0.5;
        let y = 1.0 - 2.0 * place / count;
        let turn = TAU * 0.618_034 * place;
        let flat = (1.0 - y * y).max(0.0).sqrt();
        Vec3::new(turn.cos() * flat, y, turn.sin() * flat)
    })
}

/// What comes back to `ear` of a sound at `at`.
pub fn echo(at: Vec3, ear: Vec3, quality: Quality, wall_at: &impl Fn(BlockPos) -> Wall) -> Echo {
    let mut heard = [0.0; ECHOES];
    for way in ways(quality.lines) {
        let (mut from, mut way, mut gone, mut left) = (at, way, 0.0, 1.0);
        for _ in 0..quality.turns {
            let mut hit = None;
            march(from, way, FAR, |step| {
                let Some((axis, _)) = step.came else {
                    return true;
                };
                let wall = wall_at(step.pos);
                if wall.turns(axis) {
                    hit = Some((axis, step.begins, wall.echoes));
                }
                hit.is_none()
            });
            let Some((axis, far, echoes)) = hit else {
                break;
            };
            gone += far;
            left *= echoes;
            // Just before the wall.
            from += way * (far - 0.01).max(0.0);
            way[axis] = -way[axis];
            let seen = between(from, ear, wall_at) < 0.5;
            let near = left * if seen { 1.0 } else { HIDDEN };
            for (heard, share) in heard.iter_mut().zip(shared(gone + from.distance(ear))) {
                *heard += near * share;
            }
        }
    }
    let all = f32::from(quality.lines.max(1)) * f32::from(quality.turns.max(1));
    heard.map(|heard| (heard / all).clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::super::tests::rock;
    use super::*;

    const FULL: Quality = Quality {
        lines: 24,
        turns: 4,
    };

    /// A hollow of `half` blocks each way in rock.
    fn hollow(half: i32) -> Echo {
        let wall = |pos: BlockPos| {
            let out = [pos.x, pos.y, pos.z].iter().any(|part| part.abs() > half);
            if out { rock() } else { Wall::OPEN }
        };
        echo(Vec3::splat(0.5), Vec3::new(1.5, 0.5, 0.5), FULL, &wall)
    }

    #[test]
    fn a_large_hollow_rings_longer_than_a_small_one() {
        let (small, large) = (hollow(2), hollow(16));
        assert!(small[0] > 0.5 && small[2] == 0.0, "{small:?}");
        assert!(large[2] > 0.3 && large[0] < 0.1, "{large:?}");
        assert!(large.iter().sum::<f32>() <= 1.0);
    }

    #[test]
    fn nothing_comes_back_in_the_open() {
        let ground = |pos: BlockPos| if pos.y < 0 { rock() } else { Wall::OPEN };
        let open = echo(Vec3::splat(0.5), Vec3::splat(1.5), FULL, &ground);
        assert!(open.iter().sum::<f32>() < 0.15, "{open:?}");
        let none = echo(Vec3::splat(0.5), Vec3::splat(1.5), FULL, &|_| Wall::OPEN);
        assert_eq!(none, [0.0; ECHOES]);
    }

    #[test]
    fn every_way_goes_somewhere_and_they_are_even() {
        let sum = ways(24).fold(Vec3::ZERO, |sum, way| {
            assert!((way.length() - 1.0).abs() < 1e-4);
            sum + way
        });
        assert!(sum.length() < 1.0, "{sum}");
        for way in [0.0, 14.0, 20.0, 40.0, 48.0, 400.0] {
            assert!((shared(way).iter().sum::<f32>() - 1.0).abs() < 1e-5);
        }
    }
}
