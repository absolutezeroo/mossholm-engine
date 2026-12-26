//! How a moving part is held at one moment (ADR 0059): its stance, what its clips add, and the
//! matrix that puts its boxes in place. Drawing only: nothing here is simulated, so floats and
//! sines are fine.

use bevy::math::{Affine3A, Mat3, Quat, Vec3};
use game_voxel::{
    appearance::{EaseCurve, MOVING_PHASES, MOVING_UNITS, Pose, PoseClip, Stance},
    shape::CellTurn,
};

/// How a part is held at one moment, or how far it is from being so.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Held {
    /// Degrees about x, y and z.
    pub turn: Vec3,
    /// In blocks.
    pub slide: Vec3,
    pub scale: Vec3,
}

impl Held {
    pub const STILL: Self = Self {
        turn: Vec3::ZERO,
        slide: Vec3::ZERO,
        scale: Vec3::ONE,
    };
    /// No distance at all from another.
    pub const NOTHING: Self = Self {
        scale: Vec3::ZERO,
        ..Self::STILL
    };

    pub fn of(stance: Stance) -> Self {
        let vector = |of: [i32; 3], unit: f32| Vec3::from_array(of.map(|c| c as f32)) / unit;
        Self {
            turn: vector(stance.turn, 1000.0),
            slide: vector(stance.slide, f32::from(MOVING_UNITS)),
            scale: vector(stance.scale, 1000.0),
        }
    }

    /// Held so, and moved as `clip` says.
    pub fn moved(self, clip: Self) -> Self {
        Self {
            turn: self.turn + clip.turn,
            slide: self.slide + clip.slide,
            scale: self.scale * clip.scale,
        }
    }

    /// This far from `self`.
    pub fn plus(self, away: Self) -> Self {
        Self {
            turn: self.turn + away.turn,
            slide: self.slide + away.slide,
            scale: self.scale + away.scale,
        }
    }

    /// How far it is from `other`.
    pub fn minus(self, other: Self) -> Self {
        self.plus(other.times(-1.0))
    }

    pub fn times(self, share: f32) -> Self {
        Self {
            turn: self.turn * share,
            slide: self.slide * share,
            scale: self.scale * share,
        }
    }

    /// The same distance by the shortest turns: a whole one is none.
    pub fn unwound(self) -> Self {
        let shortest = |degrees: f32| (degrees + 180.0).rem_euclid(360.0) - 180.0;
        Self {
            turn: self.turn.map(shortest),
            ..self
        }
    }

    /// Scaled, turned about z, x, then y, and slid, about `pivot`.
    fn matrix(self, pivot: Vec3) -> Affine3A {
        let [x, y, z] = self.turn.to_array().map(f32::to_radians);
        let turn = Quat::from_rotation_y(y) * Quat::from_rotation_x(x) * Quat::from_rotation_z(z);
        // Past its end, a passage may bring a part that vanishes under no size at all.
        let scale = self.scale.max(Vec3::ZERO);
        Affine3A::from_scale_rotation_translation(scale, turn, pivot + self.slide)
            * Affine3A::from_translation(-pivot)
    }
}

/// How much of the way is covered after `share` of its time, both 0 to 1 (a little more under
/// way for [`EaseCurve::Overshoot`]).
pub fn covered(curve: EaseCurve, share: f32) -> f32 {
    let share = share.clamp(0.0, 1.0);
    match curve {
        EaseCurve::Linear => share,
        EaseCurve::EaseIn => share * share,
        EaseCurve::EaseOut => share * (2.0 - share),
        EaseCurve::EaseInOut => 0.5 - 0.5 * (std::f32::consts::PI * share).cos(),
        EaseCurve::Step => f32::from(u8::from(share >= 1.0)),
        // A tenth past the end, at the farthest.
        EaseCurve::Overshoot => {
            const PAST: f32 = 1.701_58;
            let left = share - 1.0;
            1.0 + left * left * ((PAST + 1.0) * left + PAST)
        }
        // Four falls, each lower.
        EaseCurve::Bounce => {
            let fall = |from: f32, height: f32| {
                let since = share - from / 2.75;
                7.5625 * since * since + height
            };
            match share * 2.75 {
                at if at < 1.0 => fall(0.0, 0.0),
                at if at < 2.0 => fall(1.5, 0.75),
                at if at < 2.5 => fall(2.25, 0.9375),
                _ => fall(2.625, 0.984_375),
            }
        }
    }
}

/// What `clip` adds after `ms`, for a block of this `phase`.
fn clip_at(clip: &PoseClip, ms: f64, phase: u8) -> Held {
    let length = f64::from(clip.ms.max(1));
    let ahead = if clip.scattered {
        length * f64::from(phase) / f64::from(MOVING_PHASES)
    } else {
        0.0
    };
    let at = (ms + f64::from(clip.ahead_ms) + ahead).rem_euclid(length);
    // Between two keys, or from the last one round to the first.
    let next = (clip.keys.iter())
        .position(|key| f64::from(key.at) > at)
        .unwrap_or(0);
    let last = clip.keys.len().saturating_sub(1);
    let before = next.checked_sub(1).unwrap_or(last);
    let (Some(from), Some(to)) = (clip.keys.get(before), clip.keys.get(next)) else {
        return Held::STILL;
    };
    let after =
        |later: f64, earlier: f64, round: bool| later - earlier + if round { length } else { 0.0 };
    let (start, end) = (f64::from(from.at), f64::from(to.at));
    let way = after(end, start, before >= next);
    let since = after(at, start, at < start);
    let share = if way > 0.0 { (since / way) as f32 } else { 0.0 };
    let (from_held, to_held) = (Held::of(from.stance), Held::of(to.stance));
    let covered = covered(from.curve, share);
    from_held.plus(to_held.minus(from_held).times(covered))
}

/// What all the clips of `pose` add after `ms`.
pub fn clips_at(pose: &Pose, ms: f64, phase: u8) -> Held {
    let clips = pose.clips.iter();
    clips.fold(Held::STILL, |held, clip| {
        held.moved(clip_at(clip, ms, phase))
    })
}

/// How `pose` is held after `ms`, away from where it carries it.
pub fn held_at(pose: &Pose, ms: f64, phase: u8) -> Held {
    Held::of(pose.stance).moved(clips_at(pose, ms, phase))
}

/// What `held` does to a part of `pose`, in the block's own frame.
pub fn link(pose: &Pose, held: Held) -> Affine3A {
    let pivot = Vec3::from_array(pose.pivot.map(f32::from)) / f32::from(MOVING_UNITS);
    held.matrix(pivot)
}

/// `links`, told in the block's own frame, for boxes turned as the state of `pose` is.
pub fn in_state(pose: &Pose, links: Affine3A) -> Affine3A {
    let turn = about_the_middle(turn_matrix(pose.turn));
    let sixteenths = f32::from(pose.sixteenths) * std::f32::consts::TAU / 16.0;
    let fine = about_the_middle(Mat3::from_rotation_y(sixteenths));
    fine * turn * links * turn.inverse()
}

/// Pose `number` and the ones that carry it, from the innermost, each with its number.
pub fn chain(poses: &[Pose], number: u16) -> impl Iterator<Item = (u16, &Pose)> {
    let at = move |number: u16| Some((number, poses.get(usize::from(number))?));
    // A carrier has a lower number: this ends.
    std::iter::successors(at(number), move |&(number, pose)| {
        at(pose.carried_by.filter(|&on| on < number)?)
    })
}

/// Where pose `number` puts its boxes after `ms`, in a block of this `phase`.
pub fn place(poses: &[Pose], number: u16, ms: f64, phase: u8) -> Affine3A {
    let links = chain(poses, number).fold(Affine3A::IDENTITY, |links, (_, pose)| {
        link(pose, held_at(pose, ms, phase)) * links
    });
    let pose = poses.get(usize::from(number));
    pose.map_or(links, |pose| in_state(pose, links))
}

/// The rows of `matrix`, as the shader reads them.
pub fn rows(matrix: Affine3A) -> [[f32; 4]; 3] {
    let [x, y, z] = [matrix.x_axis, matrix.y_axis, matrix.z_axis].map(|axis| axis.to_array());
    let t = matrix.translation.to_array();
    [0, 1, 2].map(|row| [x[row], y[row], z[row], t[row]])
}

/// `matrix` about the middle of the cell.
fn about_the_middle(matrix: Mat3) -> Affine3A {
    let middle = Vec3::splat(0.5);
    Affine3A::from_mat3_translation(matrix, middle - matrix * middle)
}

fn turn_matrix(turn: CellTurn) -> Mat3 {
    let mut columns = [Vec3::ZERO; 3];
    for (world, (local, mirrored)) in turn.axes().into_iter().enumerate() {
        columns[usize::from(local)][world] = if mirrored { -1.0 } else { 1.0 };
    }
    Mat3::from_cols(columns[0], columns[1], columns[2])
}

#[cfg(test)]
mod tests {
    use game_voxel::appearance::{Ease, PoseKey};

    use super::*;

    fn pose(stance: Stance) -> Pose {
        Pose {
            carried_by: None,
            pivot: [128; 3],
            stance,
            clips: Vec::new(),
            ease: Ease::default(),
            turn: CellTurn::IDENTITY,
            sixteenths: 0,
        }
    }

    fn turned(turn: [i32; 3]) -> Stance {
        Stance {
            turn,
            ..Stance::STILL
        }
    }

    fn at(poses: &[Pose], number: u16, point: [f32; 3]) -> [f32; 3] {
        let placed = place(poses, number, 0.0, 0).transform_point3(Vec3::from_array(point));
        placed.to_array().map(|c| (c * 1000.0).round() / 1000.0)
    }

    /// Counter-clockwise seen from where each axis points to, about z first, then x, then y.
    #[test]
    fn a_part_turns_about_its_pivot() {
        let quarter = |axis: usize| {
            let mut turn = [0; 3];
            turn[axis] = 90_000;
            [pose(turned(turn))]
        };
        assert_eq!(at(&quarter(0), 0, [0.5, 1.0, 0.5]), [0.5, 0.5, 1.0]);
        assert_eq!(at(&quarter(1), 0, [0.5, 0.5, 1.0]), [1.0, 0.5, 0.5]);
        assert_eq!(at(&quarter(2), 0, [1.0, 0.5, 0.5]), [0.5, 1.0, 0.5]);
        // Up by z's turn, then to the back by x's, then to the right by y's.
        let all = [pose(turned([90_000; 3]))];
        assert_eq!(at(&all, 0, [1.0, 0.5, 0.5]), [1.0, 0.5, 0.5]);
        // About a hinge at a corner, then slid, twice as tall.
        let mut hinged = pose(Stance {
            turn: [0, 90_000, 0],
            slide: [0, 64, 0],
            scale: [1000, 2000, 1000],
        });
        hinged.pivot = [256, 0, 0];
        assert_eq!(at(&[hinged], 0, [0.0, 0.5, 0.0]), [1.0, 1.25, 1.0]);
    }

    /// A pose is told in the block's frame: turned with its state, whatever turn that is.
    #[test]
    fn a_turned_state_turns_its_moves() {
        // Up a quarter of a block, to the front half of one.
        let slid = Stance {
            slide: [0, 64, -128],
            ..Stance::STILL
        };
        let mut west = pose(slid);
        west.turn = CellTurn::about_y(1);
        assert_eq!(at(&[west.clone()], 0, [0.5; 3]), [0.0, 0.75, 0.5]);
        // And past it by two sixteenths of a turn: the box as the move turn with it.
        west.sixteenths = 2;
        let diagonal = 0.5 - 0.5 * std::f32::consts::FRAC_1_SQRT_2;
        let [x, y, z] = at(&[west], 0, [0.5; 3]);
        assert!((x - diagonal).abs() < 0.002 && (z - (1.0 - diagonal)).abs() < 0.002);
        assert_eq!(y, 0.75);
        // A state laid on its back: its up is behind it.
        let mut laid = pose(slid);
        laid.turn = CellTurn::FRONT_UP;
        assert_eq!(at(&[laid], 0, [0.5; 3]), [0.5, 1.0, 0.75]);
    }

    /// A carried part goes where its carrier does, its own move on top.
    #[test]
    fn a_carried_part_follows() {
        let arm = pose(turned([0, 0, 90_000]));
        let mut hand = pose(Stance {
            slide: [128, 0, 0],
            ..Stance::STILL
        });
        hand.carried_by = Some(0);
        let poses = [arm, hand];
        assert_eq!(at(&poses, 1, [0.5; 3]), [0.5, 1.0, 0.5]);
        assert_eq!(chain(&poses, 1).count(), 2);
        // Never in circles, whatever the numbers say.
        let mut round = poses[1].clone();
        round.carried_by = Some(0);
        assert_eq!(chain(&[round], 0).count(), 1);
        assert_eq!(place(&poses, 9, 0.0, 0), Affine3A::IDENTITY);
    }

    fn clip(keys: &[(u32, i32)], scattered: bool) -> PoseClip {
        PoseClip {
            ms: 1000,
            keys: keys
                .iter()
                .map(|&(at, degrees)| PoseKey {
                    at,
                    stance: turned([0, degrees * 1000, 0]),
                    curve: EaseCurve::Linear,
                })
                .collect(),
            ahead_ms: 0,
            scattered,
        }
    }

    #[test]
    fn a_clip_goes_from_key_to_key_and_round() {
        let turn = |clip: &PoseClip, ms: f64, phase: u8| clip_at(clip, ms, phase).turn.y;
        let round = clip(&[(0, 0), (1000, 360)], false);
        assert_eq!(turn(&round, 0.0, 7), 0.0);
        assert_eq!(turn(&round, 250.0, 7), 90.0);
        assert_eq!(turn(&round, 1_000_000_750.0, 0), 270.0);
        // From the last key back to the first, over the clip's end.
        let open = clip(&[(250, 10), (750, 60)], false);
        assert_eq!(turn(&open, 500.0, 0), 35.0);
        assert_eq!(turn(&open, 750.0, 0), 60.0);
        assert_eq!(turn(&open, 875.0, 0), 47.5);
        assert_eq!(turn(&open, 1125.0, 0), 22.5);
        // Ahead by its share.
        let mut scattered = clip(&[(0, 0), (1000, 360)], true);
        assert_eq!(turn(&scattered, 0.0, 4), 90.0);
        scattered.ahead_ms = 250;
        assert_eq!(turn(&scattered, 0.0, 4), 180.0);
        assert_eq!(clip_at(&clip(&[], false), 5.0, 0), Held::STILL);
        // Two clips add up.
        let mut both = pose(turned([0, 5000, 0]));
        both.clips = vec![round, open];
        assert_eq!(held_at(&both, 500.0, 0).turn.y, 5.0 + 180.0 + 35.0);
    }

    /// Each curve starts and ends where it should, and none goes farther than a pack is told.
    #[test]
    fn every_curve_covers_the_way() {
        for curve in [
            EaseCurve::Linear,
            EaseCurve::EaseIn,
            EaseCurve::EaseOut,
            EaseCurve::EaseInOut,
            EaseCurve::Step,
            EaseCurve::Overshoot,
            EaseCurve::Bounce,
        ] {
            assert!(covered(curve, 0.0).abs() < 1e-5, "{curve:?}");
            assert!((covered(curve, 1.0) - 1.0).abs() < 1e-5, "{curve:?}");
            let farthest = (0..=100)
                .map(|n| covered(curve, n as f32 / 100.0))
                .fold(0.0, f32::max);
            let most = if curve == EaseCurve::Overshoot {
                1.25
            } else {
                1.0 + 1e-5
            };
            assert!(farthest <= most, "{curve:?} goes to {farthest}");
        }
        assert_eq!(covered(EaseCurve::Step, 0.99), 0.0);
        assert!((covered(EaseCurve::EaseInOut, 0.5) - 0.5).abs() < 1e-6);
        assert!(covered(EaseCurve::EaseIn, 0.5) < 0.5 && covered(EaseCurve::EaseOut, 0.5) > 0.5);
    }

    #[test]
    fn the_shortest_turn_is_taken() {
        let away = |degrees: f32| Held {
            turn: Vec3::new(degrees, 0.0, -degrees),
            ..Held::NOTHING
        };
        assert_eq!(away(270.0).unwound(), away(-90.0));
        assert_eq!(away(360.0).unwound(), away(0.0));
        assert_eq!(away(100.0).unwound(), away(100.0));
    }

    #[test]
    fn a_matrix_is_told_row_by_row() {
        let matrix = Affine3A::from_scale_rotation_translation(
            Vec3::new(1.0, 2.0, 3.0),
            Quat::IDENTITY,
            Vec3::new(4.0, 5.0, 6.0),
        );
        assert_eq!(
            rows(matrix),
            [
                [1.0, 0.0, 0.0, 4.0],
                [0.0, 2.0, 0.0, 5.0],
                [0.0, 0.0, 3.0, 6.0]
            ]
        );
    }
}
