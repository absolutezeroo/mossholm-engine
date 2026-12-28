use bevy::camera::NormalizedRenderTarget;
use bevy::picking::events::Pointer;
use bevy::picking::pointer::{Location, PointerId};

use super::*;

fn drag_by(world: &mut World, entity: Entity, across: f32, button: PointerButton) {
    let target = NormalizedRenderTarget::None {
        width: 1,
        height: 1,
    };
    let place = Location {
        target,
        position: Vec2::ZERO,
    };
    let delta = Vec2::new(across, 7.0);
    world.trigger(PointerDrag {
        entity,
        pointer: Pointer::new(PointerId::Mouse, place),
        button,
        distance: delta,
        delta,
    });
    world.flush();
}

/// It follows the pointer sideways, from where its look turned it, and only while the primary button drags it.
#[test]
fn a_drag_turns_it() {
    let mut world = World::new();
    world.add_observer(drag);
    let figure = world.spawn(Figure::turned(90)).id();
    let degrees = |world: &World| world.get::<Figure>(figure).unwrap().turn.to_degrees();
    drag_by(&mut world, figure, 60.0, PointerButton::Primary);
    assert!((degrees(&world) - 120.0).abs() < 0.01);
    drag_by(&mut world, figure, 60.0, PointerButton::Secondary);
    assert!((degrees(&world) - 120.0).abs() < 0.01);
    // Past a whole turn, it begins again.
    drag_by(&mut world, figure, -300.0, PointerButton::Primary);
    assert!((degrees(&world) - 330.0).abs() < 0.01);
}
