//! Where a popup goes, from its button and the window alone.

use super::*;

fn button(x: f32, y: f32) -> Rect {
    Rect::new(x, y, x + 200.0, y + 40.0)
}

/// Whether a popup placed so is in the window, however much it holds.
fn is_inside(place: Place, window: Vec2) -> bool {
    let across = place.left.or(place.right).unwrap();
    let along = place.top.or(place.bottom).unwrap();
    across + place.most_width <= window.x
        && along + place.most_height <= window.y
        && place.least_width <= place.most_width
}

#[test]
fn it_opens_under_its_button_or_over_it_where_there_is_more_room() {
    let window = Vec2::new(1280.0, 720.0);
    let high = place(button(100.0, 50.0), window, (340.0, 340.0));
    assert_eq!((high.top, high.bottom), (Some(94.0), None));
    assert_eq!(high.most_height, 340.0);
    let low = place(button(100.0, 600.0), window, (340.0, 340.0));
    assert_eq!((low.top, low.bottom), (None, Some(124.0)));
    // Little to show fits under a low button.
    let little = place(button(100.0, 600.0), window, (340.0, 60.0));
    assert_eq!(little.top, Some(644.0));
}

#[test]
fn it_grows_away_from_the_side_its_button_is_on() {
    let window = Vec2::new(1280.0, 720.0);
    let left = place(button(20.0, 50.0), window, (340.0, 340.0));
    assert_eq!((left.left, left.right), (Some(20.0), None));
    let right = place(button(1060.0, 50.0), window, (340.0, 340.0));
    assert_eq!((right.left, right.right), (None, Some(20.0)));
}

#[test]
fn it_is_never_out_of_the_window() {
    for window in [
        Vec2::new(320.0, 180.0),
        Vec2::new(640.0, 360.0),
        Vec2::new(5120.0, 1440.0),
    ] {
        for x in 0..=10 {
            for y in 0..=10 {
                let at = window * Vec2::new(x as f32, y as f32) / 10.0;
                let shown = place(button(at.x - 100.0, at.y - 20.0), window, (340.0, 2_000.0));
                assert!(is_inside(shown, window), "{at} in {window}: {shown:?}");
            }
        }
    }
}
