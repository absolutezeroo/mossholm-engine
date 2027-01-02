//! The distance to a straight line between two places, for whatever of the courses is laid along one.
//! Two others measure their own: a bend, whose pieces keep their inverse lengths since every column near
//! it asks them (`channel`), and a cave's leg, in three dimensions.

/// Of the line `by` from its start, the place nearest to the one `to` from that start: how far along it
/// is, 0 to 1, and the square of how far away.
pub(super) fn nearest(to: (f32, f32), by: (f32, f32)) -> (f32, f32) {
    // A line of no length is its start: 0 over the smallest number.
    let length2 = (by.0 * by.0 + by.1 * by.1).max(f32::MIN_POSITIVE);
    let along = ((to.0 * by.0 + to.1 * by.1) / length2).clamp(0.0, 1.0);
    let away = (to.0 - by.0 * along, to.1 - by.1 * along);
    (along, away.0 * away.0 + away.1 * away.1)
}

/// From a place to the straight line between two others, in blocks.
pub(super) fn away((x, z): (i32, i32), from: (i32, i32), end: (i32, i32)) -> f32 {
    let to = ((x - from.0) as f32, (z - from.1) as f32);
    let by = ((end.0 - from.0) as f32, (end.1 - from.1) as f32);
    let (_, away2) = nearest(to, by);
    away2.sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_place_is_on_the_line() {
        let by = (10.0, 0.0);
        assert_eq!(nearest((4.0, 3.0), by), (0.4, 9.0));
        assert_eq!(nearest((-3.0, 4.0), by), (0.0, 25.0));
        assert_eq!(nearest((13.0, 4.0), by), (1.0, 25.0));
        // No length: a place.
        assert_eq!(nearest((3.0, 4.0), (0.0, 0.0)), (0.0, 25.0));
        assert_eq!(away((3, 4), (0, 0), (0, 0)), 5.0);
        assert_eq!(away((7, 9), (1, 2), (11, 2)), 7.0);
    }
}
