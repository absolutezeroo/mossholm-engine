//! The slider headless: its values land on its steps, keys and the pointer end their changes,
//! and a slider that goes away while held lets go of the pointer.

use bevy::camera::NormalizedRenderTarget;
use bevy::picking::backend::HitData;
use bevy::picking::events::Pointer;
use bevy::picking::pointer::{Location, PointerButton};

use super::super::test_support::{focus_on, kit_app, record, tap, theme, told};
use super::*;

fn spawn(app: &mut App, range: UiSlider, value: f64) -> Entity {
    let theme = theme(app);
    app.world_mut()
        .spawn(slider(range, value, None, &theme))
        .id()
}

fn hit(app: &mut App) -> HitData {
    HitData {
        camera: app.world_mut().spawn_empty().id(),
        depth: 0.0,
        position: None,
        normal: None,
        extra: None,
    }
}

/// What Bevy's slider emits for a press on its track or a move of its thumb.
fn hold(app: &mut App, entity: Entity, travel: f32) {
    app.world_mut().trigger(ValueChange {
        source: entity,
        value: travel,
        is_final: false,
    });
    app.update();
}

fn release(app: &mut App, entity: Entity) {
    let pointer = Pointer::new(
        PointerId::Mouse,
        Location {
            target: NormalizedRenderTarget::None {
                width: 0,
                height: 0,
            },
            position: Vec2::ZERO,
        },
    );
    let hit = hit(app);
    app.world_mut().trigger(PointerRelease {
        entity,
        pointer,
        button: PointerButton::Primary,
        hit,
    });
    app.update();
}

#[test]
fn the_step_chosen_is_a_round_hundredth_of_the_range() {
    for (max, step) in [(1.0, 0.01), (100.0, 1.0), (30.0, 0.2), (75.0, 0.5)] {
        let found = UiSlider::round_step(0.0, max);
        assert!((found - step).abs() < 1e-9, "0 to {max}: {found}");
    }
}

#[test]
fn values_land_on_steps_and_stay_in_range() {
    let linear = UiSlider::new(2.0, 32.0, Travel::Linear { step: 1.0 });
    assert_eq!(linear.value_at(7.4), 7.0);
    assert_eq!(linear.value_at(99.0), 32.0);
    let exponential = UiSlider::new(0.0001, 0.1, Travel::Exponential);
    let value = exponential.value_at(exponential.travel_of(0.0034567));
    assert!((value - 0.00346).abs() < 1e-12, "{value}");
    assert!((exponential.value_at(-100.0) - 0.0001).abs() < 1e-12);
}

/// One press always moves an exponential slider: the rounding never brings it back.
#[test]
fn an_arrow_moves_an_exponential_slider_everywhere() {
    let slider = UiSlider::new(0.0001, 0.1, Travel::Exponential);
    let mut value = 0.0001;
    for _ in 0..99 {
        let next = slider.value_at(slider.travel_of(value) + slider.key_step());
        assert!(next > value, "stuck at {value}");
        value = next;
    }
}

#[test]
fn the_arrows_change_the_value_by_a_step() {
    let mut app = kit_app();
    record::<f64>(&mut app);
    let range = UiSlider::new(2.0, 32.0, Travel::Linear { step: 1.0 });
    let slider = spawn(&mut app, range, 8.0);
    focus_on(&mut app, slider);
    tap(&mut app, KeyCode::ArrowRight);
    tap(&mut app, KeyCode::ArrowRight);
    tap(&mut app, KeyCode::ArrowLeft);
    assert_eq!(told::<f64>(&app), [(9.0, true), (10.0, true), (9.0, true)]);
}

/// Bevy emits no final change for a click on the track: the release does, once, and a click
/// that changed nothing tells nothing.
#[test]
fn a_release_ends_a_click_on_the_track() {
    let mut app = kit_app();
    record::<f64>(&mut app);
    let range = UiSlider::new(0.0, 10.0, Travel::Linear { step: 1.0 });
    let slider = spawn(&mut app, range, 5.0);
    release(&mut app, slider);
    assert!(told::<f64>(&app).is_empty());
    hold(&mut app, slider, 7.2);
    release(&mut app, slider);
    release(&mut app, slider);
    assert_eq!(told::<f64>(&app), [(7.0, false), (7.0, true)]);
}

#[test]
fn a_slider_that_goes_away_while_held_frees_the_pointer() {
    let mut app = kit_app();
    let range = UiSlider::new(0.0, 10.0, Travel::Linear { step: 1.0 });
    let slider = spawn(&mut app, range, 5.0);
    let hit = hit(&mut app);
    app.world_mut()
        .resource_mut::<PointerCaptureMap>()
        .capture(PointerId::Mouse, slider, hit);
    app.world_mut().despawn(slider);
    assert!(
        !app.world()
            .resource::<PointerCaptureMap>()
            .is_captured(&PointerId::Mouse)
    );
}

#[test]
fn showing_a_value_moves_the_thumb_and_tells_nothing() {
    let mut app = kit_app();
    record::<f64>(&mut app);
    let range = UiSlider::new(0.0, 10.0, Travel::Linear { step: 1.0 });
    let slider = spawn(&mut app, range, 0.0);
    show_slider(&mut app.world_mut().commands(), slider, 5.0);
    app.update();
    let world = app.world_mut();
    let thumb = world
        .query_filtered::<&Node, With<SliderThumb>>()
        .single(world)
        .unwrap();
    assert_eq!(thumb.left, percent(50.0));
    assert!(told::<f64>(&app).is_empty());
}
