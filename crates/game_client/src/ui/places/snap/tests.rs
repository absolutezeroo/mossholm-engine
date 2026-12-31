use super::*;

const WINDOW: Vec2 = Vec2::new(1280.0, 720.0);
const EDGES: (f32, f32) = (12.0, 8.0);

fn at(x: f32, y: f32) -> Rect {
    Rect::from_corners(Vec2::new(x, y), Vec2::new(x + 100.0, y + 40.0))
}

fn snap(place: Rect, others: &[Rect]) -> [f32; 2] {
    snapped(place, WINDOW, EDGES, others).min.into()
}

#[test]
fn a_display_holds_to_what_it_is_near() {
    // The edges and the middle lines.
    assert_eq!(snap(at(15.0, 9.0), &[]), [12.0, 12.0]);
    assert_eq!(snap(at(1165.0, 670.0), &[]), [1168.0, 668.0]);
    assert_eq!(snap(at(586.0, 343.0), &[]), [590.0, 340.0]);
    // Beside another, and along its side.
    let other = at(300.0, 200.0);
    assert_eq!(snap(at(405.0, 203.0), &[other]), [408.0, 200.0]);
    assert_eq!(snap(at(302.0, 250.0), &[other]), [300.0, 248.0]);
}

#[test]
fn a_display_far_from_everything_goes_where_it_is_dropped() {
    let other = at(300.0, 200.0);
    assert_eq!(snap(at(451.0, 93.0), &[other]), [451.0, 93.0]);
    // The nearest of two.
    let (one, two) = (at(700.0, 500.0), at(705.0, 100.0));
    assert_eq!(snap(at(704.0, 300.0), &[one, two])[0], 705.0);
}
