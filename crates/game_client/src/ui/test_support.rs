//! The kit headless: Bevy's widgets fed with real key messages, a window that ends the bubbling
//! of events, what the widgets tell recorded, and, when asked ([`add_layout`]), where they stand.

use bevy::camera::{ComputedCameraValues, RenderTargetInfo};
use bevy::image::TextureAtlasPlugin;
use bevy::input::keyboard::{Key, KeyCode, KeyboardInput, NativeKey};
use bevy::input::{ButtonState, InputPlugin};
use bevy::input_focus::{FocusCause, InputDispatchPlugin, InputFocus, InputFocusPlugin};
use bevy::picking::DefaultPickingPlugins;
use bevy::picking::hover::PointerCaptureMap;
use bevy::prelude::*;
use bevy::text::TextPlugin;
use bevy::ui::{UiGlobalTransform, UiPlugin};
use bevy::ui_widgets::{
    ButtonPlugin, CheckboxPlugin, ScrollAreaPlugin, SliderPlugin, TabPlugin, ValueChange,
};
use bevy::window::{ExitCondition, PrimaryWindow};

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
        KeyCode::Enter | KeyCode::NumpadEnter => Key::Enter,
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

/// Adds Bevy's real layout, texts included, on a screen of `size` pixels, without a window nor a
/// renderer: after an update, [`bounds`] says where each widget stands. Before the app has any
/// text field.
pub(crate) fn add_layout(app: &mut App, size: UVec2) {
    if !app.is_plugin_added::<InputPlugin>() {
        app.add_plugins(InputPlugin);
    }
    app.add_plugins((
        // Its messages only.
        WindowPlugin {
            primary_window: None,
            exit_condition: ExitCondition::DontExit,
            ..default()
        },
        AssetPlugin::default(),
        ImagePlugin::default(),
        TextureAtlasPlugin,
        TextPlugin,
        DefaultPickingPlugins,
        UiPlugin,
    ));
    // What `camera_system`, the renderer's, would write.
    app.world_mut().spawn((
        Camera2d,
        Camera {
            computed: ComputedCameraValues {
                target_info: Some(RenderTargetInfo {
                    physical_size: size,
                    scale_factor: 1.0,
                }),
                ..default()
            },
            ..default()
        },
    ));
}

/// Gives the screen of [`add_layout`] another size, as a window the player resizes.
pub(crate) fn resize(app: &mut App, size: UVec2) {
    let world = app.world_mut();
    let mut camera = world
        .query_filtered::<&mut Camera, With<Camera2d>>()
        .single_mut(world)
        .unwrap();
    camera.computed.target_info = Some(RenderTargetInfo {
        physical_size: size,
        scale_factor: 1.0,
    });
}

/// The rectangle of the node `entity`, in pixels from the screen's top left corner.
pub(crate) fn bounds(app: &App, entity: Entity) -> Rect {
    let node = app.world().get::<ComputedNode>(entity).unwrap();
    let at = app.world().get::<UiGlobalTransform>(entity).unwrap();
    Rect::from_center_size(at.translation, node.size())
}
