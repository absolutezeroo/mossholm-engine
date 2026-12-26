//! Colours laid one over the other, and the moment a harm strikes.

use std::time::Duration;

use bevy::time::TimeUpdateStrategy;
use game_net::PlayerHurt;
use game_protocol::ContentName;

use super::struck::Struck;
use super::*;

const RED: Rgb = [255, 0, 0];
const BLUE: Rgb = [0, 0, 255];

#[test]
fn the_last_colour_is_over_the_others() {
    let none = Laid::default();
    assert_eq!(none.over(RED, 0.0), none);
    let red = none.over(RED, 0.5);
    assert_eq!((red.color, red.strength), (Vec3::X, 0.5));
    assert_eq!(red.over(BLUE, 1.0).color, Vec3::Z);
    let both = red.over(BLUE, 0.5);
    assert_eq!(both.strength, 0.75);
    // A quarter of red is left under half of blue.
    assert!((both.color - Vec3::new(1.0, 0.0, 2.0) / 3.0).length() < 1e-6);
    assert_eq!(red.over(BLUE, 7.0).strength, 1.0);
}

#[test]
fn a_tint_comes_and_goes_and_a_flash_goes() {
    let tint = |every_s| Tint {
        color: RED,
        strength: 0.8,
        every_s,
    };
    let at = |every_s, seconds| Laid::default().tint(&tint(every_s), seconds).strength;
    assert_eq!(at(None, 3.3), 0.8);
    assert_eq!(at(Some(2.0), 0.0), 0.0);
    assert!((at(Some(2.0), 1.0) - 0.8).abs() < 1e-6);
    assert!(at(Some(2.0), 4.0) < 1e-6);

    let flash = Flash {
        color: RED,
        strength: 0.6,
        for_s: 0.5,
    };
    let at = |ago| Laid::default().flash(&flash, ago).strength;
    assert_eq!(at(0.0), 0.6);
    assert!((at(0.25) - 0.3).abs() < 1e-6);
    assert_eq!((at(0.5), at(1e9)), (0.0, 0.0));
}

#[test]
fn a_harm_strikes_in_one_frame_and_none_that_came_before_does() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )))
        .add_systems(Update, struck::notice);
    let hurt = |name: &str, times| PlayerHurt {
        by: ContentName::new(name),
        times,
    };
    let player = app.world_mut().spawn(hurt("a:fall", 255)).id();
    app.update();
    app.update();
    let last = |app: &App| {
        let struck = app.world().get::<Struck>(player).unwrap();
        let now = struck.now().map(str::to_owned);
        (
            now,
            struck.last().map(|(by, ago)| (by.to_owned(), ago > 0.0)),
        )
    };
    assert_eq!(last(&app), (None, None), "it was struck before it was seen");
    // The count goes round.
    app.world_mut().entity_mut(player).insert(hurt("a:burn", 0));
    app.update();
    let burn = "a:burn".to_owned();
    assert_eq!(
        last(&app),
        (Some(burn.clone()), Some((burn.clone(), false)))
    );
    app.update();
    assert_eq!(last(&app), (None, Some((burn.clone(), true))));
    // The same again is one more.
    app.world_mut().entity_mut(player).insert(hurt("a:burn", 1));
    app.update();
    assert_eq!(last(&app).0, Some(burn));
}
