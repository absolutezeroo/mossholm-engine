//! The kit headless: Bevy's widgets fed with real key messages, a window that ends the bubbling
//! of events, and what the widgets tell recorded.

use bevy::input::keyboard::{Key, KeyCode, KeyboardInput, NativeKey};
use bevy::input::{ButtonState, InputPlugin};
use bevy::input_focus::{FocusCause, InputDispatchPlugin, InputFocus, InputFocusPlugin};
use bevy::picking::hover::PointerCaptureMap;
use bevy::prelude::*;
use bevy::ui_widgets::{
    ButtonPlugin, CheckboxPlugin, ScrollAreaPlugin, SliderPlugin, TabPlugin, ValueChange,
};
use bevy::window::PrimaryWindow;

use super::button::UiButton;

/// The `ValueChange<T>`s emitted so far: value and `is_final`.
#[derive(Resource)]
pub(crate) struct Told<T: Send + Sync + 'static>(pub Vec<(T, bool)>);

/// Records every `ValueChange<T>` from here on.
pub(crate) fn record<T: Clone + Send + Sync + 'static>(app: &mut App) {
    app.insert_resource(Told::<T>(Vec::new())).add_observer(
        |change: On<'_, '_, ValueChange<T>>, mut told: ResMut<'_, Told<T>>| {
            told.0.push((change.value.clone(), change.is_final));
        },
    );
}

pub(crate) fn told<T: Clone + Send + Sync + 'static>(app: &App) -> Vec<(T, bool)> {
    app.world().resource::<Told<T>>().0.clone()
}

/// Bevy's input, focus and widgets, with a primary window.
pub(crate) fn add_widgets(app: &mut App) {
    app.add_plugins((InputPlugin, InputFocusPlugin, InputDispatchPlugin))
        .add_plugins((
            ButtonPlugin,
            CheckboxPlugin,
            SliderPlugin,
            TabPlugin,
            ScrollAreaPlugin,
        ))
        .init_resource::<PointerCaptureMap>()
        .add_plugins((crate::schedule::plugin, super::plugin))
        .add_systems(PostUpdate, show_all);
    app.world_mut().spawn((Window::default(), PrimaryWindow));
}

/// Bevy's visibility propagation needs the renderer's plugins; Tab skips what is not visible.
fn show_all(mut visibilities: Query<'_, '_, &mut InheritedVisibility>) {
    for mut visibility in &mut visibilities {
        visibility.set_if_neq(InheritedVisibility::VISIBLE);
    }
}

/// The kit alone.
pub(crate) fn kit_app() -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    add_widgets(&mut app);
    app.update();
    app
}

pub(crate) fn theme(app: &App) -> super::theme::UiTheme {
    app.world().resource::<super::theme::UiTheme>().clone()
}

pub(crate) fn focus_on(app: &mut App, entity: Entity) {
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(entity, FocusCause::Navigated);
    app.update();
}

pub(crate) fn focused(app: &App) -> Option<Entity> {
    app.world().resource::<InputFocus>().get()
}

/// Presses and releases `key` as the keyboard would, over one frame.
pub(crate) fn tap(app: &mut App, key: KeyCode) {
    let window = app
        .world_mut()
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(app.world())
        .unwrap();
    let logical_key = match key {
        KeyCode::Enter => Key::Enter,
        KeyCode::Escape => Key::Escape,
        KeyCode::Space => Key::Space,
        KeyCode::Tab => Key::Tab,
        KeyCode::ArrowLeft => Key::ArrowLeft,
        KeyCode::ArrowRight => Key::ArrowRight,
        KeyCode::ArrowUp => Key::ArrowUp,
        KeyCode::ArrowDown => Key::ArrowDown,
        _ => Key::Unidentified(NativeKey::Unidentified),
    };
    for state in [ButtonState::Pressed, ButtonState::Released] {
        app.world_mut().write_message(KeyboardInput {
            key_code: key,
            logical_key: logical_key.clone(),
            state,
            text: None,
            repeat: false,
            window,
        });
    }
    app.update();
}

pub(crate) fn named(app: &mut App, name: &str) -> Entity {
    let world = app.world_mut();
    world
        .query::<(Entity, &UiButton)>()
        .iter(world)
        .find(|(_, button)| button.name == name)
        .map(|(entity, _)| entity)
        .unwrap_or_else(|| panic!("no button `{name}`"))
}

/// The text of the first child of `entity`: a button's label.
pub(crate) fn label(app: &App, entity: Entity) -> String {
    let children = app.world().get::<Children>(entity).unwrap();
    app.world().get::<Text>(children[0]).unwrap().0.clone()
}
