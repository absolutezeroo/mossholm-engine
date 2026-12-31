//! The kit headless: Bevy's widgets fed with real key messages, a window that ends the bubbling
//! of events, what the widgets tell recorded, and, when asked ([`add_layout`]), where they stand.

use bevy::camera::{ComputedCameraValues, RenderTargetInfo};
use bevy::image::TextureAtlasPlugin;
use bevy::input::keyboard::{Key, KeyCode, KeyboardInput, NativeKey};
use bevy::input::{ButtonState, InputPlugin};
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{FocusCause, InputDispatchPlugin, InputFocus, InputFocusPlugin};
use bevy::picking::DefaultPickingPlugins;
use bevy::picking::hover::PointerCaptureMap;
use bevy::prelude::*;
use bevy::text::TextPlugin;
use bevy::ui::{UiGlobalTransform, UiPlugin};
use bevy::ui_widgets::{
    ButtonPlugin, CheckboxPlugin, ScrollArea, ScrollAreaPlugin, SliderPlugin, TabPlugin,
    ValueChange,
};
use bevy::window::{ExitCondition, PrimaryWindow, WindowResolution};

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

/// The windows of the design review, and the narrow, low and wide ones menus are tried in.
pub(crate) const WINDOWS: [UVec2; 8] = [
    UVec2::new(640, 360),
    UVec2::new(960, 540),
    UVec2::new(1024, 768),
    UVec2::new(1280, 720),
    UVec2::new(1280, 360),
    UVec2::new(800, 900),
    UVec2::new(2560, 1080),
    UVec2::new(5120, 1440),
];

/// Gives the app the menus and the theme of the content folder, for the menus opened from here on.
pub(crate) fn wear_shipped(app: &mut App) {
    // Not the default one: a release build, which measures, knows nothing of the sources.
    let content = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    let (menus, _, errors) = crate::looks::load(&content);
    assert_eq!(errors, Vec::<String>::new());
    app.insert_resource(menus);
    super::theme::install(app, &content);
    // Measured where they end.
    app.init_resource::<crate::texts::InterfaceSettings>();
    app.world_mut()
        .resource_mut::<crate::texts::InterfaceSettings>()
        .less_motion = true;
}

/// Puts Delete back in the row of each world, in the place of what opens it: the engine's look as it was before a world had
/// `Actions`, which a pack may still have.
pub(crate) fn delete_in_the_rows(menus: &mut crate::looks::Menus) {
    use game_content::screens::{Click, Element, ElementKind};
    fn delete(element: &Element) -> Option<&Element> {
        let deletes = |click: &Click| matches!(click, Click::Do(action) if action == "delete");
        match &element.kind {
            ElementKind::Button { on_click, .. } if on_click.iter().any(deletes) => Some(element),
            _ => element.children.iter().find_map(delete),
        }
    }
    fn put(element: &mut Element) -> usize {
        if element.kind == ElementKind::Actions {
            let button = delete(element).cloned();
            *element = button.expect("a Delete among the actions");
            return 1;
        }
        element.children.iter_mut().map(put).sum()
    }
    let solo = menus.0.get_mut("solo").expect("Solo");
    assert_eq!(put(&mut std::sync::Arc::make_mut(&mut solo.look).root), 1);
}

/// The parts of the kit that lay a menu out, for an app without the whole kit.
pub(crate) fn add_layout_of_menus(app: &mut App) {
    app.add_plugins((
        super::scroll::plugin,
        super::responsive::plugin,
        super::scale::plugin,
        ScrollAreaPlugin,
    ));
}

/// The player asks for the largest words, or no longer does.
pub(crate) fn with_largest_words(app: &mut App, largest: bool) {
    app.world_mut()
        .resource_mut::<crate::texts::InterfaceSettings>()
        .text_scale = if largest { 1.5 } else { 1.0 };
}

/// Shows the app in a window of `size`, to a player who chose the interface `factor` as large, and
/// lets the menu settle: as many frames as its rules are deep, and more.
pub(crate) fn show_in(app: &mut App, size: UVec2, factor: f32) {
    resize(app, size);
    let resolution = WindowResolution::new(size.x, size.y);
    let world = app.world_mut();
    let mut windows = world.query_filtered::<&mut Window, With<PrimaryWindow>>();
    if let Ok(mut window) = windows.single_mut(world) {
        window.resolution = resolution;
    } else {
        let window = Window {
            resolution,
            ..default()
        };
        world.spawn((window, PrimaryWindow));
    }
    // Changed only when it is: what follows the settings is not to run for nothing.
    let mut settings = world.resource_mut::<crate::texts::InterfaceSettings>();
    if settings.scale != factor {
        settings.scale = factor;
    }
    for _ in 0..8 {
        app.update();
    }
}

/// Everything the keyboard or the mouse can use is where it can be reached: whole in the window and over
/// nothing else, or in a scrolled column, whole across it and no higher than it.
pub(crate) fn assert_reachable(app: &mut App, case: &str) {
    let world = app.world_mut();
    let size = world
        .query::<&Camera>()
        .iter(world)
        .find_map(|camera| camera.computed.target_info.as_ref())
        .map(|target| target.physical_size.as_vec2())
        .unwrap();
    let app: &App = app;
    let world = app.world();
    // To the pixel the layout rounds to.
    let window = Rect::from_corners(Vec2::ZERO, size).inflate(1.0);
    let label = |entity: Entity| {
        world
            .get::<UiButton>(entity)
            .map_or_else(|| format!("{entity}"), |button| button.name.clone())
    };
    let up = |entity: Entity| {
        std::iter::successors(world.get::<ChildOf>(entity), |parent| {
            world.get::<ChildOf>(parent.parent())
        })
        .map(ChildOf::parent)
    };
    let mut widgets = world
        .try_query_filtered::<Entity, With<TabIndex>>()
        .unwrap();
    let mut fixed: Vec<(String, Rect)> = Vec::new();
    let mut areas: Vec<(Entity, Rect)> = Vec::new();
    let mut found = 0;
    for entity in widgets.iter(world) {
        let place = bounds(app, entity);
        // Not on the screen shown.
        if place.is_empty() {
            continue;
        }
        found += 1;
        let name = label(entity);
        let area = up(entity).find(|parent| world.get::<ScrollArea>(*parent).is_some());
        let Some(area) = area else {
            assert!(
                window.contains(place.min) && window.contains(place.max),
                "{case}: `{name}` {place:?} is out of the window"
            );
            fixed.push((name, place));
            continue;
        };
        let column = bounds(app, area);
        assert!(
            place.min.x >= column.min.x - 1.0 && place.max.x <= column.max.x + 1.0,
            "{case}: `{name}` {place:?} is cut by its column {column:?}"
        );
        assert!(
            place.height() <= column.height() + 1.0,
            "{case}: `{name}` {place:?} never shows whole in {column:?}"
        );
        if !areas.iter().any(|(known, _)| *known == area) {
            areas.push((area, column));
        }
    }
    assert!(found > 0, "{case}: nothing to use");
    for (_, column) in &areas {
        assert!(
            window.contains(column.min) && window.contains(column.max),
            "{case}: a column {column:?} is out of the window"
        );
    }
    for (index, (name, place)) in fixed.iter().enumerate() {
        let others = fixed[index + 1..]
            .iter()
            .map(|(other, at)| (other.as_str(), *at));
        let columns = areas.iter().map(|(_, column)| ("a column", *column));
        for (other, at) in others.chain(columns) {
            let shared = place.intersect(at);
            assert!(
                shared.width() <= 1.0 || shared.height() <= 1.0,
                "{case}: `{name}` {place:?} is over `{other}` {at:?}"
            );
        }
    }
}
