//! Where the clouds are: by the clock alone, all around the camera, and gone when they are not seen.

use game_content::skies::looks::ByHour;

use super::*;
use crate::shading::sky::SkyNow;

fn look() -> CloudLook {
    CloudLook {
        height: 192,
        thickness: 4.0,
        cell: 16,
        cover: 0.3,
        opacity: 1.0,
        speed: 0.8,
        toward_degrees: 270.0,
        seed: 7,
        color: ByHour::default(),
        underside: 0.8,
    }
}

fn at(clock: u64) -> Moment {
    Moment {
        hour: 12.0,
        lived: 12.0,
        first: 0.0,
        clock,
        between: 0.0,
    }
}

fn layer(look: &CloudLook, clock: u64) -> CloudLayer {
    CloudLayer::at(look, look.cover, &at(clock), Clouds::Boxes).unwrap()
}

#[test]
fn clouds_go_where_they_are_said_to_at_their_speed() {
    let second = u64::from(TICK_HZ);
    let mut look = look();
    let drift = |look: &CloudLook| layer(look, 10 * second).drift;
    assert!(drift(&look).abs_diff_eq(Vec2::new(8.0, 0.0), 1e-3), "east");
    look.toward_degrees = 180.0;
    assert!(drift(&look).abs_diff_eq(Vec2::new(0.0, 8.0), 1e-3), "south");
    // Going back, a square less what it went.
    look.toward_degrees = 90.0;
    assert!((drift(&look).x - (2048.0 - 8.0)).abs() < 1e-3, "west");
    let half = Moment {
        between: 0.5,
        ..at(0)
    };
    look.toward_degrees = 270.0;
    let between = CloudLayer::at(&look, 0.3, &half, Clouds::Boxes).unwrap();
    assert!((between.drift.x - 0.4 / TICK_HZ as f32).abs() < 1e-5);
}

/// A year on, a tick still moves them by as much, and nothing jumps when the square begins again.
#[test]
fn clouds_keep_their_place_after_a_year() {
    let look = CloudLook {
        speed: 20.0,
        ..look()
    };
    let side = 2048.0;
    let step = 20.0 / TICK_HZ as f32;
    let year = 365 * 24 * 3600 * u64::from(TICK_HZ);
    // As long as a whole square takes.
    for clock in year..year + 4_000 {
        let (now, next) = (layer(&look, clock).drift.x, layer(&look, clock + 1).drift.x);
        let moved = (next - now).rem_euclid(side);
        assert!((moved - step).abs() < 1e-2, "{clock}: {moved}");
    }
}

/// Wherever the camera is, the squares cover all it sees, with those there are.
#[test]
fn the_squares_are_all_around() {
    let reach = SkySettings::MAX_CLOUD_DISTANCE;
    // Primes, so that every place in a square is tried.
    for index in 0..2_000_u32 {
        let (x, z) = (index as f32 * 97.3 - 9.7e4, 8.9e4 - index as f32 * 88.7);
        let cell = 8 + (index % 57) as u8;
        let look = CloudLook { cell, ..look() };
        let layer = layer(&look, u64::from(index) * 7_919);
        let places = layer.squares(Vec3::new(x, 70.0, z), reach);
        assert!((1..=SQUARES).contains(&places.len()));
        let side = f32::from(cell) * SIDE as f32;
        for (dx, dz) in [
            (-1.0, -1.0),
            (-1.0, 1.0),
            (1.0, -1.0),
            (1.0, 1.0),
            (0.0, 0.0),
        ] {
            // A hair less: the sides are at the precision of a float.
            let seen = Vec2::new(x, z) + Vec2::new(dx, dz) * (reach - 1.0);
            let held = places.iter().any(|place| {
                let inside = seen - Vec2::new(place.x, place.z);
                (0.0..=side).contains(&inside.x) && (0.0..=side).contains(&inside.y)
            });
            assert!(held, "{seen} in none of {places:?}");
        }
    }
}

#[test]
fn a_sheet_and_no_clouds_are_the_players_choice() {
    let of = |drawn| CloudLayer::at(&look(), 0.3, &at(0), drawn);
    assert_eq!(of(Clouds::Off), None);
    assert_eq!(of(Clouds::Flat).unwrap().thickness, 0.0);
    assert_eq!(of(Clouds::Boxes).unwrap().thickness, 4.0);
}

fn shown(app: &mut App) -> usize {
    app.update();
    let world = app.world_mut();
    let mut squares = world.query_filtered::<&Visibility, With<CloudSquare>>();
    let shown = squares.iter(world);
    shown.filter(|&&seen| seen != Visibility::Hidden).count()
}

#[test]
fn the_squares_are_made_once_and_hidden_when_nothing_is_to_be_seen() {
    let mut app = App::new();
    app.add_plugins(plugin)
        .init_resource::<Assets<Mesh>>()
        .init_resource::<DrawnSky>()
        .insert_resource(CloudsMaterial(Handle::default()));
    app.world_mut().spawn((
        DistanceFog::default(),
        Transform::from_xyz(30.0, 70.0, 30.0),
    ));
    assert_eq!(shown(&mut app), 0, "no clouds in this sky");
    app.insert_resource(CloudsNow(Some(layer(&look(), 0))));
    app.update();
    // The camera is in a square and sees into the one before, on each side.
    assert_eq!(shown(&mut app), 4);
    let meshes = |app: &App| app.world().resource::<Assets<Mesh>>().len();
    let before = meshes(&app);
    app.insert_resource(CloudsNow(Some(layer(&look(), 300))));
    assert_eq!(shown(&mut app), 4);
    assert_eq!(meshes(&app), before, "moved, not built again");

    // An eye in a fluid.
    app.insert_resource(DrawnSky(SkyNow::default().all_around(Color::BLACK)));
    assert_eq!(shown(&mut app), 0);
    app.insert_resource(DrawnSky::default());
    assert_eq!(shown(&mut app), 4);
    app.insert_resource(CloudsNow(None));
    assert_eq!(shown(&mut app), 0);
    let clear = CloudLook {
        cover: 0.0,
        ..look()
    };
    app.insert_resource(CloudsNow(Some(layer(&clear, 0))));
    assert_eq!(shown(&mut app), 0);
}
