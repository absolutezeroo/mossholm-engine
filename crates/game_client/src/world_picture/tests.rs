//! One picture at a time for a world, left for that world alone, and cut to its shape. That the
//! interface is not in it is seen in the real game (`cargo xtask menu-check --offscreen`).

use super::*;

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
        .init_asset::<Image>()
        .add_plugins(plugin)
        .init_resource::<WorldPicture>();
    app
}

/// Asks for a picture; the entity it comes on, if it is taken.
fn ask(app: &mut App) -> Option<Entity> {
    let before = on_their_way(app);
    app.world_mut().trigger(TakePicture);
    app.world_mut().flush();
    let after = on_their_way(app);
    after.into_iter().find(|entity| !before.contains(entity))
}

fn on_their_way(app: &mut App) -> Vec<Entity> {
    let world = app.world_mut();
    let mut coming = world.query_filtered::<Entity, With<Coming>>();
    coming.iter(world).collect()
}

/// What the card gives back: every pixel of `colour`, each row followed by what rounds its length.
fn read(colour: [u8; 4]) -> Vec<u8> {
    let mut row = colour.repeat(WIDTH as usize);
    row.resize(row.len().next_multiple_of(256), 7);
    row.repeat(HEIGHT as usize)
}

fn arrive(app: &mut App, entity: Entity, data: Vec<u8>) {
    app.world_mut().trigger(ReadbackComplete { entity, data });
    app.world_mut().flush();
}

/// The picture left for `world`, once the task that makes it is done.
fn left(world: &WorldPicture) -> Option<Vec<u8>> {
    let limit = std::time::Instant::now() + Duration::from_secs(30);
    while world.0.coming.load(Ordering::Acquire) {
        assert!(std::time::Instant::now() < limit, "never made");
        std::thread::sleep(Duration::from_millis(1));
    }
    world.take()
}

#[test]
fn a_picture_is_drawn_on_one_frame_and_left_for_its_world() {
    let mut app = app();
    let world = app.world().resource::<WorldPicture>().clone();
    let picture = ask(&mut app).expect("taken");
    assert!(app.world().resource::<DrawnInto>().0.is_some());
    assert_eq!(ask(&mut app), None, "one is on its way");
    app.update();
    assert!(app.world().resource::<DrawnInto>().0.is_none());
    assert_eq!(world.take(), None, "nobody waits for it");

    arrive(&mut app, picture, read([10, 20, 30, 255]));
    let png = left(&world).expect("left");
    let seen = ::image::load_from_memory(&png).unwrap().into_rgb8();
    assert_eq!(seen.dimensions(), (WIDTH, HEIGHT));
    assert!(seen.pixels().all(|pixel| pixel.0 == [10, 20, 30]));
    crate::previews::decode(&png).expect("the world list takes it");
    assert_eq!(world.take(), None, "taken once");
    assert!(ask(&mut app).is_some(), "another may be taken");
}

/// Left for another world at once: each picture goes to its own, whichever comes first.
#[test]
fn a_late_picture_is_never_that_of_the_next_world() {
    let mut app = app();
    let first = app.world().resource::<WorldPicture>().clone();
    let late = ask(&mut app).expect("taken");
    let second = WorldPicture::default();
    app.insert_resource(second.clone());
    let next = ask(&mut app).expect("the other world waits for nobody");
    arrive(&mut app, next, read([2, 2, 2, 255]));
    let of_second = left(&second).expect("left");
    arrive(&mut app, late, read([1, 1, 1, 255]));
    let of_first = left(&first).expect("left");
    assert_eq!(second.take(), None);
    let colour = |png: &[u8]| {
        let seen = ::image::load_from_memory(png).unwrap().into_rgb8();
        seen.get_pixel(0, 0).0
    };
    assert_eq!((colour(&of_first), colour(&of_second)), ([1; 3], [2; 3]));
}

#[test]
fn nothing_is_taken_of_a_servers_world() {
    let mut app = app();
    app.world_mut().remove_resource::<WorldPicture>();
    assert_eq!(ask(&mut app), None);
    assert!(app.world().resource::<DrawnInto>().0.is_none());
}

/// A window put away draws nothing, a lost card never answers: no picture, and the next may be taken.
#[test]
fn what_never_comes_or_comes_empty_leaves_nothing() {
    let mut app = app();
    let world = app.world().resource::<WorldPicture>().clone();
    let picture = ask(&mut app).expect("taken");
    arrive(&mut app, picture, read([0; 4]));
    assert_eq!(left(&world), None);

    let lost = ask(&mut app).expect("taken");
    app.world_mut().get_mut::<Coming>(lost).unwrap().given_up_at = Duration::ZERO;
    app.update();
    assert!(on_their_way(&mut app).is_empty());
    assert!(ask(&mut app).is_some());
    encode(&[]).expect_err("no row");
    encode(&[255; 1_000]).expect_err("too short");
}

/// The shape of the picture in a window of any shape, whole on one side, at the middle.
#[test]
fn a_window_of_any_shape_is_cut_never_stretched() {
    let shape = WIDTH as f32 / HEIGHT as f32;
    for view in [
        Vec2::new(1920.0, 1080.0),
        Vec2::new(3440.0, 1440.0),
        Vec2::new(5120.0, 1440.0),
        Vec2::new(1024.0, 768.0),
        Vec2::new(600.0, 1200.0),
    ] {
        let part = cut(view);
        let (corner, size) = (Vec2::new(part.x, part.y), Vec2::new(part.z, part.w));
        let pixels = size * view;
        assert!((pixels.x / pixels.y / shape - 1.0).abs() < 0.001, "{view}");
        assert!((size.max_element() - 1.0).abs() < 0.001, "{view}: {part}");
        let middle = corner + size / 2.0;
        assert!((middle - 0.5).abs().max_element() < 0.001, "{view}: {part}");
    }
    assert!(cut(Vec2::ZERO).is_finite());
}
