//! What is seen of a picture in nodes of every shape.

use bevy::render::render_resource::Extent3d;

use super::super::look::picture;
use super::super::test_support::add_layout;
use super::*;

const TEXTURE: Vec2 = Vec2::new(960.0, 540.0);

fn covering(x: u8, y: u8) -> Covering {
    Covering::of(ImageFit::Cover, Some(Focus { x, y })).expect("it covers")
}

/// The whole of one side, the shape of the node, and nothing out of the texture.
#[test]
fn a_picture_covers_a_node_of_any_shape_without_being_stretched() {
    for node in [
        Vec2::new(1280.0, 720.0),
        Vec2::new(1024.0, 768.0),
        Vec2::new(3440.0, 1440.0),
        Vec2::new(5120.0, 1440.0),
        Vec2::new(300.0, 900.0),
        Vec2::new(12.0, 7.0),
    ] {
        for (x, y) in [(50, 50), (0, 0), (100, 100), (30, 80)] {
            let part = covering(x, y).part(node, TEXTURE).expect("a part");
            let (seen, wanted) = (part.width() / part.height(), node.x / node.y);
            assert!((seen / wanted - 1.0).abs() < 0.001, "{node}: {part:?}");
            assert!(part.min.cmpge(Vec2::splat(-0.01)).all(), "{node}: {part:?}");
            assert!(part.max.cmple(TEXTURE + 0.01).all(), "{node}: {part:?}");
            let whole = (part.size() - TEXTURE).abs().min_element();
            assert!(whole < 0.01, "{node}: {part:?} could be larger");
        }
    }
}

#[test]
fn the_focus_says_what_is_kept() {
    let square = Vec2::splat(100.0);
    for (x, from) in [(0, 0.0), (50, 210.0), (100, 420.0)] {
        let part = covering(x, 50).part(square, TEXTURE).expect("a part");
        assert!((part.min.x - from).abs() < 0.01, "{x}: {part:?}");
    }
    assert_eq!(
        Covering::of(ImageFit::Cover, None),
        Some(covering(50, 50)),
        "the middle"
    );
    assert_eq!(Covering::of(ImageFit::Stretch, None), None);
}

#[test]
fn nothing_is_cut_of_or_for_what_has_no_size() {
    let square = Vec2::splat(100.0);
    assert_eq!(covering(50, 50).part(Vec2::ZERO, TEXTURE), None);
    assert_eq!(covering(50, 50).part(Vec2::new(100.0, 0.0), TEXTURE), None);
    assert_eq!(covering(50, 50).part(square, Vec2::ZERO), None);
}

/// The cut is of the size the node has in that frame, also after it changed.
#[test]
fn the_cut_follows_the_node() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins).add_plugins(plugin);
    add_layout(&mut app, UVec2::new(1280, 720));
    let mut texture = Image::default();
    texture.resize(Extent3d {
        width: 960,
        height: 540,
        depth_or_array_layers: 1,
    });
    let texture = app.world_mut().resource_mut::<Assets<Image>>().add(texture);
    let sized = |width: f32, height: f32| Node {
        width: px(width),
        height: px(height),
        ..default()
    };
    let entity = app
        .world_mut()
        .spawn((
            sized(100.0, 100.0),
            picture(texture, None, 1.0),
            covering(50, 50),
        ))
        .id();
    for (width, height, seen) in [
        (100.0, 100.0, Vec2::new(540.0, 540.0)),
        (320.0, 90.0, Vec2::new(960.0, 270.0)),
    ] {
        app.world_mut()
            .entity_mut(entity)
            .insert(sized(width, height));
        app.update();
        let drawn = app.world().get::<ImageNode>(entity).unwrap();
        let part = drawn.rect.expect("a cut");
        assert!((part.size() - seen).length() < 0.01, "{part:?}");
    }
}
