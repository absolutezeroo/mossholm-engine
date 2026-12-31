//! What a display dragged over the game holds to ([`snapped`]): the edges, the middle lines, the sides of the others.

use bevy::math::{Rect, Vec2};

/// How near it has to come, in the interface's pixels.
const NEAR: f32 = 6.0;

/// `place` in `window`, moved to what it is nearest to on each axis, if that is near. `margin` is kept from the edges and `gap` from
/// the others.
pub(crate) fn snapped(
    place: Rect,
    window: Vec2,
    (margin, gap): (f32, f32),
    others: &[Rect],
) -> Rect {
    let along = |axis: usize| {
        let (low, high) = (place.min[axis], place.max[axis]);
        let middle = (low + high) / 2.0;
        // By how much it would move to be there.
        let mut ways = vec![
            margin - low,
            window[axis] - margin - high,
            window[axis] / 2.0 - middle,
        ];
        for other in others {
            let (from, to) = (other.min[axis], other.max[axis]);
            // Its sides on theirs, or beside them.
            ways.extend([from - low, to - high, to + gap - low, from - gap - high]);
        }
        ways.into_iter()
            .filter(|way| way.abs() <= NEAR)
            .min_by(|a, b| a.abs().total_cmp(&b.abs()))
            .unwrap_or_default()
    };
    let by = Vec2::new(along(0), along(1));
    Rect::from_corners(place.min + by, place.max + by)
}

#[cfg(test)]
mod tests;
