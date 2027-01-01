//! The screen of the pause where the player arranges what is over the game (`docs/specs/displays.md`): a frame ([`Handle`])
//! over each display, dragged or moved with the keys, and the look `arrange` with the same as buttons. Displays that show
//! nothing now have a frame too: `ui::places` gives them the room they had last ([`AlsoPlaced`]).
//!
//! A change is one of [`Arrangement`], through `settings::change_setting`: written to `client.ron` once a gesture ends.
//! [`Editing`] keeps what was before each, to undo it.

use std::collections::BTreeMap;

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyCode, KeyboardInput};
use bevy::input_focus::tab_navigation::{TabGroup, TabIndex};
use bevy::input_focus::{AutoFocus, FocusGained, FocusedInput, InputFocus};
use bevy::picking::events::{PointerDrag, PointerDragEnd, PointerDragStart};
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;
use game_content::pack::ENGINE_PACK_ID;
use game_content::screens::{ARRANGED, NEVER_HIDDEN};
use game_sim::GaugeNames;

use crate::fields::{FieldType as _, SettingKey};
use crate::hud;
use crate::looks::{self, DrawAgain, DrawnAgain, Facts, Huds, Item, MenuValue, Menus, Parts};
use crate::net::inventory::ServerScreens;
use crate::player::input_gate::Pause;
use crate::settings::{Save, change_setting};
use crate::texts::Texts;
use crate::ui::escape::EscapePresses;
use crate::ui::places::own::{Arrangement, OwnPlace, SIZES};
use crate::ui::places::snap::snapped;
use crate::ui::places::{self, AlsoPlaced, CROWDED, Standing};
use crate::ui::recall::Step;
use crate::ui::scale::text_size;
use crate::ui::theme::UiTheme;

const PLACES: SettingKey = SettingKey::new("displays", "places");
/// How far a press of an arrow moves a display, in the interface's pixels; 1 with Shift.
const STEP: f32 = 8.0;
/// The most changes that can be undone.
const UNDONE: usize = 64;

/// What the player chose, as the setting holds it.
type Places = BTreeMap<String, OwnPlace>;

/// What the player is doing to the displays, while the screen is open.
#[derive(Resource, Default, Debug)]
struct Editing {
    /// The one the buttons act on: the last whose frame had the focus.
    picked: Option<String>,
    /// What was before each change, the last one last.
    before: Vec<Places>,
    /// The frame dragged, and where it was as it began.
    dragged: Option<(Entity, Rect)>,
}

/// The frame over a display, by its name.
#[derive(Component, Debug)]
struct Handle(String);

#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum ArrangeAction {
    Done,
    Undo,
    Larger,
    Smaller,
    Hide,
    Reset,
    ResetAll,
}

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<Editing>()
        .init_resource::<AlsoPlaced>()
        .init_resource::<Standing>()
        .init_resource::<Arrangement>()
        .init_resource::<Huds>()
        .add_systems(OnEnter(Pause::Arranging), (frame, open).chain())
        .add_systems(OnExit(Pause::Arranging), close)
        .add_systems(DrawAgain, open.run_if(in_state(Pause::Arranging)))
        .add_systems(
            First,
            // With the displays, in the frame they are given their places: no other writes boxes nor texts there.
            (follow_places, follow_picked)
                .chain()
                .run_if(in_state(Pause::Arranging))
                .after(places::place),
        )
        .add_observer(pick)
        .add_observer(on_key)
        .add_observer(on_drag_start)
        .add_observer(on_drag)
        .add_observer(on_drag_end)
        .add_observer(on_activate);
}

/// What the player reads of a display: `my_pack.hud.quest` in the language files, else its name.
fn label(id: &str, texts: &Texts) -> String {
    let (pack, name) = id.split_once(':').unwrap_or((ENGINE_PACK_ID, id));
    texts
        .find(&format!("{pack}.hud.{name}"))
        .unwrap_or_else(|| name.replace('_', " "))
}

/// Puts a frame over each display of this world that is given its place, those that show nothing included.
fn frame(
    (menus, huds): (Res<'_, Menus>, Res<'_, Huds>),
    (gauges, screens): (Option<Res<'_, GaugeNames>>, Option<Res<'_, ServerScreens>>),
    (theme, texts): (Res<'_, UiTheme>, Res<'_, Texts>),
    mut also: ResMut<'_, AlsoPlaced>,
    mut editing: ResMut<'_, Editing>,
    mut commands: Commands<'_, '_>,
) {
    *editing = Editing::default();
    let engines = (ARRANGED.iter())
        .filter(|name| **name != CROWDED)
        .filter_map(|name| menus.0.get(name));
    let world = gauges.as_deref().zip(screens.as_deref());
    let packs = (world.into_iter())
        .flat_map(|(gauges, screens)| hud::of_this_world(&huds, gauges, screens));
    also.0 = engines
        .chain(packs)
        .filter_map(|look| Some((look.id.clone(), look.look.place?)))
        .collect();
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                ..default()
            },
            Pickable::IGNORE,
            // After the buttons, which hold the way out.
            TabGroup::new(1),
            DespawnOnExit(Pause::Arranging),
        ))
        .with_children(|handles| {
            for (id, _) in &also.0 {
                handles.spawn((
                    Handle(id.clone()),
                    // Until it is known where.
                    Visibility::Hidden,
                    Node {
                        position_type: PositionType::Absolute,
                        border: UiRect::all(px(1)),
                        ..default()
                    },
                    BorderColor::all(theme.faint_text),
                    TabIndex(0),
                    children![(
                        Pickable::IGNORE,
                        Node {
                            padding: UiRect::axes(px(4), px(1)),
                            ..default()
                        },
                        BackgroundColor(theme.backdrop),
                        children![(
                            Pickable::IGNORE,
                            Text::new(label(id, &texts)),
                            TextFont {
                                font_size: text_size(theme.small_font_size),
                                ..default()
                            },
                            TextColor(theme.text),
                        )],
                    )],
                ));
            }
        });
}

/// Draws the buttons, over the frames.
fn open(
    mut commands: Commands<'_, '_>,
    menus: Res<'_, Menus>,
    (theme, texts): (Res<'_, UiTheme>, Res<'_, Texts>),
    server: Option<Res<'_, AssetServer>>,
    focus: Option<Res<'_, InputFocus>>,
    handles: Query<'_, '_, (), With<Handle>>,
) {
    // Drawn again as a display changes its size, from its frame: the keys stay there.
    let in_a_frame = (focus.and_then(|focus| focus.get())).is_some_and(|on| handles.contains(on));
    let act = |button: &mut EntityCommands<'_>, action: &str, _: Option<&Item>| {
        let action = match action {
            "arrange-done" => {
                button.insert(EscapePresses::Screen);
                // The others do nothing before a display is chosen.
                if !in_a_frame {
                    button.insert(AutoFocus);
                }
                ArrangeAction::Done
            }
            "arrange-undo" => ArrangeAction::Undo,
            "arrange-larger" => ArrangeAction::Larger,
            "arrange-smaller" => ArrangeAction::Smaller,
            "arrange-hide" => ArrangeAction::Hide,
            "arrange-reset" => ArrangeAction::Reset,
            "arrange-reset-all" => ArrangeAction::ResetAll,
            _ => return false,
        };
        button.insert(action);
        true
    };
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_deref(),
    };
    let facts = Facts {
        act: &act,
        // Written by [`follow_picked`].
        value: &|_| Some(String::new()),
        ..Facts::quiet(Color::NONE)
    };
    let marks = (DespawnOnExit(Pause::Arranging), Step("arrange"), DrawnAgain);
    if let Some(root) = looks::spawn(&mut commands, "arrange", marks, parts, facts) {
        // The frames under it are picked where it has nothing.
        commands
            .entity(root)
            .insert((GlobalZIndex(1), Pickable::IGNORE));
    }
}

fn close(
    mut also: ResMut<'_, AlsoPlaced>,
    mut editing: ResMut<'_, Editing>,
    mut commands: Commands<'_, '_>,
) {
    also.0.clear();
    // In the middle of a drag, by Escape or as the link is lost: what was done until then is kept.
    if std::mem::take(&mut *editing).dragged.is_some() {
        commands.queue(|world: &mut World| {
            let places = world.resource::<Arrangement>().places.clone();
            keep(world, places, Save::Now);
        });
    }
}

/// Keeps each frame over its display.
fn follow_places(
    standing: Res<'_, Standing>,
    (arrangement, editing, theme): (Res<'_, Arrangement>, Res<'_, Editing>, Res<'_, UiTheme>),
    mut handles: Query<
        '_,
        '_,
        (
            &Handle,
            &mut Node,
            &mut Visibility,
            &mut BorderColor,
            &mut BackgroundColor,
        ),
    >,
) {
    for (handle, mut node, mut visibility, mut border, mut background) in &mut handles {
        let Some(place) = standing.rect(&handle.0) else {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        };
        visibility.set_if_neq(Visibility::Inherited);
        let (left, top) = (px(place.min.x), px(place.min.y));
        let (width, height) = (px(place.width()), px(place.height()));
        if (node.left, node.top, node.width, node.height) != (left, top, width, height) {
            (node.left, node.top, node.width, node.height) = (left, top, width, height);
        }
        let picked = editing.picked.as_ref() == Some(&handle.0);
        border.set_if_neq(BorderColor::all(if picked {
            theme.focus
        } else {
            theme.faint_text
        }));
        // What is hidden is only a frame, veiled.
        let veil = if arrangement.of(&handle.0).hidden {
            theme.backdrop
        } else {
            Color::NONE
        };
        background.set_if_neq(BackgroundColor(veil));
    }
}

/// Says which display the buttons act on, and lets press those that do something.
fn follow_picked(
    editing: Res<'_, Editing>,
    (arrangement, texts): (Res<'_, Arrangement>, Res<'_, Texts>),
    mut values: Query<'_, '_, (&MenuValue, &mut Text)>,
    buttons: Query<'_, '_, (Entity, &ArrangeAction, Has<InteractionDisabled>)>,
    mut commands: Commands<'_, '_>,
) {
    let picked = editing.picked.as_deref();
    let own = picked.map_or_else(OwnPlace::default, |id| arrangement.of(id));
    let name = picked.map_or_else(
        || texts.get("mossholm.arrange.nothing"),
        |id| label(id, &texts),
    );
    let size = picked.map_or_else(String::new, |_| {
        texts.say("mossholm.arrange.size", &[&own.size])
    });
    looks::show_value(&mut values, "name", &name);
    looks::show_value(&mut values, "size", &size);
    for (button, action, disabled) in &buttons {
        let does = match action {
            ArrangeAction::Done => true,
            ArrangeAction::Undo => !editing.before.is_empty(),
            ArrangeAction::Larger => picked.is_some() && own.size < *SIZES.end(),
            ArrangeAction::Smaller => picked.is_some() && own.size > *SIZES.start(),
            ArrangeAction::Hide => picked.is_some_and(|id| !NEVER_HIDDEN.contains(&id)),
            ArrangeAction::Reset => own != OwnPlace::default(),
            ArrangeAction::ResetAll => !arrangement.places.is_empty(),
        };
        if does && disabled {
            commands.entity(button).remove::<InteractionDisabled>();
        } else if !does && !disabled {
            commands.entity(button).insert(InteractionDisabled);
        }
    }
}

/// The frame that has the focus is the one the buttons act on, until another has it.
fn pick(
    gained: On<'_, '_, FocusGained>,
    handles: Query<'_, '_, &Handle>,
    mut editing: ResMut<'_, Editing>,
) {
    if let Ok(handle) = handles.get(gained.event_target()) {
        editing.picked = Some(handle.0.clone());
    }
}

/// Remembers how the displays are, for the change that comes to be undone.
fn remember(world: &mut World) {
    let places = world.resource::<Arrangement>().places.clone();
    let mut editing = world.resource_mut::<Editing>();
    if editing.before.len() == UNDONE {
        editing.before.remove(0);
    }
    editing.before.push(places);
}

/// Gives the displays these places, and writes them as `save` says.
fn keep(world: &mut World, places: Places, save: Save) {
    if let Err(error) = change_setting(world, PLACES, Some(places.to_value()), save) {
        // As the options do without a file: it holds until the game closes.
        warn!("the places of the displays are not kept: {error}");
        world.resource_mut::<Arrangement>().places = places;
    }
}

/// Gives the display `id` what `change` makes of its place.
fn change(
    world: &mut World,
    id: &str,
    save: Save,
    change: impl FnOnce(OwnPlace, &Standing) -> OwnPlace,
) {
    let mut places = world.resource::<Arrangement>().places.clone();
    let before = places.get(id).copied().unwrap_or_default();
    let after = change(before, world.resource::<Standing>());
    if after == OwnPlace::default() {
        places.remove(id);
    } else {
        places.insert(id.to_owned(), after);
    }
    keep(world, places, save);
}

/// The one change of a press.
fn change_once(world: &mut World, id: &str, of: impl FnOnce(OwnPlace, &Standing) -> OwnPlace) {
    remember(world);
    change(world, id, Save::Now, of);
}

fn undo(world: &mut World) {
    let before = world.resource_mut::<Editing>().before.pop();
    if let Some(places) = before {
        keep(world, places, Save::Now);
    }
}

/// Hides the display `id`, or shows it again.
fn hide(world: &mut World, id: &str) {
    if NEVER_HIDDEN.contains(&id) {
        return;
    }
    change_once(world, id, |own, _| OwnPlace {
        hidden: !own.hidden,
        ..own
    });
}

fn resize(world: &mut World, id: &str, larger: bool) {
    let own = world.resource::<Arrangement>().of(id);
    if own.sized(larger) != own {
        change_once(world, id, |own, _| own.sized(larger));
    }
}

/// Moves the display `id` by `by`, no further than the edges of the window.
fn shift(world: &mut World, id: &str, by: Vec2) {
    let Some(place) = world.resource::<Standing>().rect(id) else {
        return;
    };
    change_once(world, id, |own, standing| {
        own.moved(within(place, by, standing.window), standing.window)
    });
}

/// `place` moved by `by`, whole in the window if it can be.
fn within(place: Rect, by: Vec2, window: Vec2) -> Rect {
    let min = (place.min + by).min(window - place.size()).max(Vec2::ZERO);
    Rect::from_corners(min, min + place.size())
}

/// The keys of a frame. Those of the buttons are the kit's.
fn on_key(
    mut input: On<'_, '_, FocusedInput<KeyboardInput>>,
    handles: Query<'_, '_, &Handle>,
    keys: Option<Res<'_, ButtonInput<KeyCode>>>,
    state: Option<Res<'_, State<Pause>>>,
    mut commands: Commands<'_, '_>,
) {
    if input.input.state != ButtonState::Pressed
        || input.event_target() != input.focused_entity
        || state.is_none_or(|state| *state.get() != Pause::Arranging)
    {
        return;
    }
    let held = |either: [KeyCode; 2]| keys.as_ref().is_some_and(|keys| keys.any_pressed(either));
    let key = &input.input.logical_key;
    // By the letter it types: on a French keyboard, it is not where it is on an American one.
    if held([KeyCode::ControlLeft, KeyCode::ControlRight])
        && matches!(key, Key::Character(typed) if typed.eq_ignore_ascii_case("z"))
    {
        input.propagate(false);
        commands.queue(undo);
        return;
    }
    let Ok(handle) = handles.get(input.focused_entity) else {
        return;
    };
    let step = if held([KeyCode::ShiftLeft, KeyCode::ShiftRight]) {
        1.0
    } else {
        STEP
    };
    let id = handle.0.clone();
    let by = match key {
        Key::ArrowLeft => Some(Vec2::new(-step, 0.0)),
        Key::ArrowRight => Some(Vec2::new(step, 0.0)),
        Key::ArrowUp => Some(Vec2::new(0.0, -step)),
        Key::ArrowDown => Some(Vec2::new(0.0, step)),
        _ => None,
    };
    if let Some(by) = by {
        commands.queue(move |world: &mut World| shift(world, &id, by));
    } else {
        match key {
            Key::Delete => commands.queue(move |world: &mut World| hide(world, &id)),
            Key::Backspace => commands.queue(move |world: &mut World| {
                change_once(world, &id, |_, _| OwnPlace::default());
            }),
            // `=` is the key of `+` without Shift.
            Key::Character(typed) if matches!(typed.as_str(), "+" | "=") => {
                commands.queue(move |world: &mut World| resize(world, &id, true));
            }
            Key::Character(typed) if typed.as_str() == "-" => {
                commands.queue(move |world: &mut World| resize(world, &id, false));
            }
            _ => return,
        }
    }
    input.propagate(false);
}

fn on_drag_start(
    mut start: On<'_, '_, PointerDragStart>,
    handles: Query<'_, '_, &Handle>,
    standing: Res<'_, Standing>,
    mut editing: ResMut<'_, Editing>,
    mut commands: Commands<'_, '_>,
) {
    let Ok(handle) = handles.get(start.entity) else {
        return;
    };
    start.propagate(false);
    if start.button != PointerButton::Primary {
        return;
    }
    if let Some(place) = standing.rect(&handle.0) {
        editing.dragged = Some((start.entity, place));
        commands.queue(remember);
    }
}

/// Where a frame dragged by `distance` goes, in the window's pixels.
#[derive(bevy::ecs::system::SystemParam)]
struct Dragging<'w, 's> {
    handles: Query<'w, 's, &'static Handle>,
    standing: Res<'w, Standing>,
    editing: ResMut<'w, Editing>,
    theme: Res<'w, UiTheme>,
    scale: Option<Res<'w, UiScale>>,
    keys: Option<Res<'w, ButtonInput<KeyCode>>>,
}

impl Dragging<'_, '_> {
    /// The display and its new place; `None` when another frame, or none, is dragged.
    fn at(&self, entity: Entity, distance: Vec2) -> Option<(String, Rect)> {
        let (dragged, from) = self.editing.dragged?;
        let handle = self.handles.get(entity).ok()?;
        if dragged != entity {
            return None;
        }
        let scale = (self.scale.as_ref()).map_or(1.0, |scale| scale.0.max(f32::EPSILON));
        let window = self.standing.window;
        let place = within(from, distance / scale, window);
        let free = (self.keys.as_ref())
            .is_some_and(|keys| keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]));
        if free {
            return Some((handle.0.clone(), place));
        }
        let others = (self.standing.shown())
            .filter(|(id, _)| *id != handle.0)
            .map(|(_, rect)| rect);
        let others: Vec<Rect> = others.collect();
        let edges = (self.theme.display_margin, self.theme.display_gap);
        let place = within(snapped(place, window, edges, &others), Vec2::ZERO, window);
        Some((handle.0.clone(), place))
    }
}

fn place_at(commands: &mut Commands<'_, '_>, (id, place): (String, Rect), save: Save) {
    commands.queue(move |world: &mut World| {
        change(world, &id, save, |own, standing| {
            own.moved(place, standing.window)
        });
    });
}

fn on_drag(
    mut drag: On<'_, '_, PointerDrag>,
    dragging: Dragging<'_, '_>,
    mut commands: Commands<'_, '_>,
) {
    if let Some(to) = dragging.at(drag.entity, drag.distance) {
        drag.propagate(false);
        place_at(&mut commands, to, Save::Later);
    }
}

fn on_drag_end(
    mut end: On<'_, '_, PointerDragEnd>,
    mut dragging: Dragging<'_, '_>,
    mut commands: Commands<'_, '_>,
) {
    if let Some(to) = dragging.at(end.entity, end.distance) {
        end.propagate(false);
        place_at(&mut commands, to, Save::Now);
        dragging.editing.dragged = None;
    }
}

fn on_activate(
    activate: On<'_, '_, Activate>,
    actions: Query<'_, '_, (&ArrangeAction, Has<InteractionDisabled>)>,
    editing: Res<'_, Editing>,
    pause: Option<Res<'_, State<Pause>>>,
    mut next: ResMut<'_, NextState<Pause>>,
    mut commands: Commands<'_, '_>,
) {
    let Ok((action, disabled)) = actions.get(activate.entity) else {
        return;
    };
    if disabled || pause.is_none_or(|pause| *pause.get() != Pause::Arranging) {
        return;
    }
    match action {
        // One level back, as Escape.
        ArrangeAction::Done => {
            next.set_if_different(Pause::Paused);
            return;
        }
        ArrangeAction::Undo => {
            commands.queue(undo);
            return;
        }
        ArrangeAction::ResetAll => {
            commands.queue(|world: &mut World| {
                remember(world);
                keep(world, Places::new(), Save::Now);
            });
            return;
        }
        ArrangeAction::Larger
        | ArrangeAction::Smaller
        | ArrangeAction::Hide
        | ArrangeAction::Reset => {}
    }
    let Some(id) = editing.picked.clone() else {
        return;
    };
    let action = *action;
    commands.queue(move |world: &mut World| match action {
        ArrangeAction::Larger => resize(world, &id, true),
        ArrangeAction::Smaller => resize(world, &id, false),
        ArrangeAction::Hide => hide(world, &id),
        _ => change_once(world, &id, |_, _| OwnPlace::default()),
    });
}

#[cfg(test)]
mod tests;
