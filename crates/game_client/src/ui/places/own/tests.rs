use super::*;

const WINDOW: Vec2 = Vec2::new(1280.0, 720.0);

fn at(x: f32, y: f32, size: Vec2) -> Rect {
    Rect::from_corners(Vec2::new(x, y), Vec2::new(x, y) + size)
}

/// Dropped anywhere, a display is found there again, and in a larger window as far from what it was near.
#[test]
fn a_display_stays_where_it_was_put() {
    let size = Vec2::new(200.0, 40.0);
    for (place, from) in [
        (at(10.0, 20.0, size), Anchor::TopLeft),
        (at(545.0, 8.0, size), Anchor::Top),
        (at(1070.0, 340.0, size), Anchor::Right),
        (at(540.0, 340.0, size), Anchor::Middle),
        (at(1080.0, 680.0, size), Anchor::BottomRight),
    ] {
        let own = OwnPlace::default().moved(place, WINDOW);
        assert_eq!(own.from, from, "{place:?}");
        assert_eq!(own.rect(WINDOW, size), Some(place));
    }
    let own = OwnPlace::default().moved(at(1070.0, 660.0, size), WINDOW);
    let wide = Vec2::new(2560.0, 1080.0);
    assert_eq!(own.rect(wide, size), Some(at(2350.0, 1020.0, size)));
    // Back in a smaller one, whole.
    let own = OwnPlace {
        from: Anchor::TopLeft,
        x: 1_000,
        y: -50,
        ..OwnPlace::default()
    };
    let small = Vec2::new(640.0, 360.0);
    assert_eq!(own.rect(small, size), Some(at(440.0, 0.0, size)));
    // Larger than the window.
    let huge = Vec2::new(900.0, 40.0);
    assert_eq!(own.rect(small, huge), Some(at(0.0, 0.0, huge)));
    assert_eq!(OwnPlace::default().rect(WINDOW, size), None);
}

#[test]
fn a_size_goes_no_further_than_its_ends() {
    let mut own = OwnPlace::default();
    for _ in 0..30 {
        own = own.sized(true);
    }
    assert_eq!((own.size, own.scale()), (200, 2.0));
    for _ in 0..30 {
        own = own.sized(false);
    }
    assert_eq!(own.size, 50);
}

#[test]
fn a_file_gives_no_place_that_cannot_be() {
    let read = |text: &str| ron::from_str::<BTreeMap<String, OwnPlace>>(text).unwrap();
    let judged = |text: &str| OwnPlaces.check(&read(text));
    judged(r#"{"p:gone": (from: "bottom", x: 0, y: -40, size: 120), "block_bar": (hidden: true)}"#)
        .unwrap();
    for (text, expected) in [
        (r#"{"a": (size: 0)}"#, "a size of 0"),
        (r#"{"a": (size: 10000)}"#, "50 to 200"),
        (r#"{"a": (x: 999999)}"#, "further than"),
        (r#"{"a": (y: -2147483648)}"#, "further than"),
    ] {
        let error = judged(text).expect_err(text);
        assert!(error.contains(expected), "{text}: {error}");
    }
    let many: BTreeMap<String, OwnPlace> = (0..10_000)
        .map(|number| (format!("p:{number}"), OwnPlace::default()))
        .collect();
    assert!(OwnPlaces.check(&many).is_err());
    let long = BTreeMap::from([("n".repeat(200), OwnPlace::default())]);
    assert!(OwnPlaces.check(&long).is_err());
    assert!(ron::from_str::<BTreeMap<String, OwnPlace>>(r#"{"a": (from: "nowhere")}"#).is_err());
}
