//! The Keys page (stage O-10 of `docs/specs/options-menu.md`): a row per action
//! (`input::action`, the packs' under their pack's name), with its first two keys (the file may
//! hold more, which stay), who else uses them, and Reset.
//!
//! The Controller page has the same rows for its buttons, one each, under its settings ([`Device`]).
//!
//! A key's button asks for a new one over the whole screen ([`Capture`]): the next key or
//! mouse button, or button of the controller, is taken, and nothing else sees it. Escape cancels (Start on a
//! controller), Delete leaves no key. Two
//! actions may share a key: the row says so, and "Keep here" takes it from the others.
//!
//! The rows are made again on each change ([`refill`]), the focus kept by its button's name.
//! A row is the options look's "key" template, the question over the screen the look
//! `key_capture` (ADR 0079).

use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use super::{OptionsOpen, OptionsScreen, change, say_line};
use crate::fields::{FieldType as _, Page, SettingKey};
use crate::input::action::{ActionList, ActionMeta};
use crate::input::label::KeyLabels;
use crate::input::pad::{PadAsked, PadReading, PadSettings};
use crate::input::trigger::{PAUSES, RESERVED, StickWay, Trigger};
use crate::input::{Bound, Device, KeyBindings, Keymap};
use crate::looks::{self, Facts, Item, MenuScroll, MenuValue, Menus, Parts};
use crate::schedule::ClientSet;
use crate::settings::Save;
use crate::texts::Texts;
use crate::ui::button::UiButton;
use crate::ui::theme::UiTheme;

const BINDINGS: SettingKey = SettingKey::new("keys", "bindings");
const PADS: SettingKey = SettingKey::new("keys", "pads");

/// The device whose rows `page` has.
pub(super) fn device_of(page: Page) -> Option<Device> {
    match page {
        Page::Keys => Some(Device::Keys),
        Page::Pad => Some(Device::Pad),
        _ => None,
    }
}

#[derive(Component, Clone, Copy, Debug)]
enum KeysAction {
    /// Asks for a key: places in [`ActionList`] and of the key.
    Ask(Device, usize, usize),
    /// Takes the action's keys from the others.
    KeepHere(Device, usize),
    Reset(Device, usize),
    ResetAll(Device),
}

/// A new key is asked for.
#[derive(Resource, Debug)]
struct Capture {
    device: Device,
    action: usize,
    slot: usize,
    answer: Option<Answer>,
    /// A reserved key was pressed.
    refused: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Answer {
    Cancel,
    NoKey,
    Bind(Trigger),
}

/// Covers the screen while a key is asked for, so that a click taken as a key presses nothing.
#[derive(Component)]
struct CaptureScreen;

pub(super) fn plugin(app: &mut App) {
    crate::input::ensure_keymap(app);
    app.add_systems(
        PreUpdate,
        capture_key
            .run_if(resource_exists::<Capture>)
            .after(crate::input::label::learn_labels)
            // They follow every key's press and release: they see them first.
            .after(crate::debug_options::chord::read_chords)
            .after(crate::console::swallow_keys)
            // Which takes none while one is asked for.
            .after(PadReading::Takes)
            .before(crate::ui::escape::press_back)
            .before(super::leave_on_escape)
            .before(super::super::pause::toggle_pause)
            .before(bevy_enhanced_input::EnhancedInputSystems::Prepare)
            .before(bevy::input_focus::InputFocusSystems::Dispatch),
    )
    .add_systems(
        Update,
        (
            // The covering screen goes here, once this frame's click has landed on it.
            settle_capture.run_if(resource_exists::<Capture>),
            follow_keys.run_if(in_state(OptionsOpen)),
        )
            .chain()
            .in_set(ClientSet::Ui),
    )
    .add_observer(on_activate);
}

/// The other actions with one of the keys `own` of `action`.
fn sharing<'a>(
    actions: &'a ActionList,
    keymap: &'a Bound,
    action: &'a ActionMeta,
    own: &'a [Trigger],
) -> impl Iterator<Item = &'a ActionMeta> + 'a {
    actions.0.iter().filter(move |other| {
        other.name != action.name
            && keymap
                .triggers(other.name)
                .iter()
                .any(|trigger| own.contains(trigger))
    })
}

/// What the Keys page shows, or the actions of the Controller page.
#[derive(Clone, Copy)]
pub(super) struct Keys<'a> {
    pub device: Device,
    pub actions: &'a ActionList,
    pub keymap: &'a Keymap,
    pub labels: &'a KeyLabels,
}

pub(super) fn spawn_page(
    commands: &mut Commands<'_, '_>,
    list: Entity,
    keys: Keys<'_>,
    parts: Parts<'_>,
) {
    let Keys {
        device,
        actions,
        keymap,
        labels,
    } = keys;
    let keymap = keymap.on(device);
    let texts = parts.texts;
    let row = |commands: &mut Commands<'_, '_>,
               of: &str,
               item: &Item,
               act: &dyn Fn(&mut EntityCommands<'_>, &str, Option<&Item>) -> bool| {
        let facts = Facts {
            act,
            ..Facts::quiet(parts.theme.backdrop)
        };
        looks::row(commands, list, ("options", of), item, parts, facts);
    };
    let any_changed = actions
        .0
        .iter()
        .any(|action| keymap.is_changed(action.name));
    let reset_all = |button: &mut EntityCommands<'_>, action: &str, _: Option<&Item>| {
        if action != "reset-keys" {
            return false;
        }
        button.insert(KeysAction::ResetAll(device));
        if !any_changed {
            button.insert(InteractionDisabled);
        }
        true
    };
    row(commands, "keys-help", &Item::default(), &reset_all);
    let mut pack = "";
    for (place, action) in actions.0.iter().enumerate() {
        if action.pack != pack {
            pack = action.pack;
            let title = Item {
                values: vec![("section", pack.to_owned())],
                ..Item::default()
            };
            row(commands, "section", &title, &|_, _, _| false);
        }
        let triggers = keymap.triggers(action.name);
        let named = |own: &[Trigger]| {
            sharing(actions, keymap, action, own)
                .map(|other| texts.get(&other.text_key()))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let others = named(triggers);
        let taken = keymap.taken(action.name);
        let label = |slot: usize| {
            triggers
                .get(slot)
                .map_or_else(|| "-".to_owned(), |trigger| labels.of(*trigger, texts))
        };
        let mut values = vec![
            ("label", texts.get(&action.text_key())),
            ("key-1", label(0)),
            ("key-2", label(1)),
        ];
        if !others.is_empty() {
            values.push((
                "shared",
                texts.say("mossholm.options.keys.shared", &[&others]),
            ));
        }
        if !taken.is_empty() {
            let keys: Vec<String> = taken.iter().map(|key| labels.of(*key, texts)).collect();
            values.push((
                "taken",
                texts.say(
                    "mossholm.options.keys.taken",
                    &[&keys.join(", "), &named(taken)],
                ),
            ));
        }
        let name = action.name;
        let item = Item {
            id: name.to_owned(),
            values,
            names: vec![
                ("keep-here", format!("only:{name}")),
                ("key-1", first_name(device, name)),
                ("key-2", format!("key:{name}:1")),
                ("reset", format!("reset-key:{name}")),
            ],
            ..Item::default()
        };
        let changed = keymap.is_changed(name);
        let shared = !others.is_empty();
        let act = |button: &mut EntityCommands<'_>, wanted: &str, _: Option<&Item>| {
            match wanted {
                // Only where another action has one of the keys.
                "keep-here" if shared => button.insert(KeysAction::KeepHere(device, place)),
                "key-1" => button.insert(KeysAction::Ask(device, place, 0)),
                // A controller has few buttons: its actions show one.
                "key-2" if device == Device::Keys => {
                    button.insert(KeysAction::Ask(device, place, 1))
                }
                "reset" => {
                    if !changed {
                        button.insert(InteractionDisabled);
                    }
                    button.insert(KeysAction::Reset(device, place))
                }
                _ => return false,
            };
            true
        };
        row(commands, "key", &item, &act);
    }
}

fn follow_keys(
    screen: Res<'_, OptionsScreen>,
    keymap: Res<'_, Keymap>,
    labels: Res<'_, KeyLabels>,
    mut commands: Commands<'_, '_>,
) {
    if device_of(screen.page()).is_some() && (keymap.is_changed() || labels.is_changed()) {
        commands.queue(refill);
    }
}

fn refill(world: &mut World) {
    let mut lists = world.query_filtered::<Entity, With<MenuScroll>>();
    let Ok(list) = lists.single(world) else {
        return;
    };
    let focused = world
        .get_resource::<InputFocus>()
        .and_then(InputFocus::get)
        .and_then(|focused| world.get::<UiButton>(focused))
        .map(|button| button.name.clone());
    world.entity_mut(list).despawn_children();
    super::run(world, super::fill_rows);
    // A button that is gone ("Keep here" once it is kept) gives the focus to its row's first key.
    let Some(name) = focused else {
        return;
    };
    let instead = name
        .strip_prefix("only:")
        .map(|action| [Device::Keys, Device::Pad].map(|device| first_name(device, action)));
    let mut buttons = world.query::<(Entity, &UiButton)>();
    let mut find = |name: &str| {
        buttons
            .iter(world)
            .find(|(_, button)| button.name == name)
            .map(|(entity, _)| entity)
    };
    let found = find(&name).or_else(|| instead?.iter().find_map(|name| find(name)));
    if let (Some(found), Some(mut focus)) = (found, world.get_resource_mut::<InputFocus>()) {
        focus.set(found, FocusCause::Navigated);
    }
}

fn on_activate(
    activate: On<'_, '_, Activate>,
    buttons: Query<'_, '_, (&KeysAction, Has<InteractionDisabled>)>,
    mut commands: Commands<'_, '_>,
) {
    let Ok((&action, false)) = buttons.get(activate.entity) else {
        return;
    };
    commands.queue(move |world: &mut World| match action {
        KeysAction::Ask(device, action, slot) => ask(world, device, action, slot),
        KeysAction::KeepHere(device, action) => keep_here(world, device, action),
        KeysAction::Reset(device, action) => {
            if let Some(action) = action_at(world, action) {
                let mut bindings = world.resource::<KeyBindings>().clone();
                bindings.on_mut(device).remove(action.name);
                save(world, device, Some(bindings));
            }
        }
        KeysAction::ResetAll(device) => save(world, device, None),
    });
}

fn action_at(world: &World, place: usize) -> Option<ActionMeta> {
    world.resource::<ActionList>().0.get(place).copied()
}

/// The name of the button of the first key of `action`: a page is found again by it once its rows are made again.
fn first_name(device: Device, action: &str) -> String {
    match device {
        Device::Keys => format!("key:{action}:0"),
        Device::Pad => format!("pad:{action}"),
    }
}

fn ask(world: &mut World, device: Device, action: usize, slot: usize) {
    let Some(meta) = action_at(world, action) else {
        return;
    };
    // Two buttons in one frame: the first asks.
    if world.contains_resource::<Capture>() {
        return;
    }
    world.insert_resource(PadAsked(true));
    world.insert_resource(Capture {
        device,
        action,
        slot,
        answer: None,
        refused: false,
    });
    let texts = Texts::of(world);
    let press = match device {
        Device::Keys => "mossholm.options.keys.press",
        Device::Pad => "mossholm.options.keys.press_pad",
    };
    let asked = texts.say(press, &[&texts.get(&meta.text_key())]);
    let (menus, theme) = (
        world.resource::<Menus>().clone(),
        world.resource::<UiTheme>().clone(),
    );
    let server = world.get_resource::<AssetServer>().cloned();
    let parts = Parts {
        menus: &menus,
        theme: &theme,
        texts: &texts,
        server: server.as_ref(),
    };
    let value = |name: &str| match name {
        "asked" => Some(asked.clone()),
        // Nothing is refused until a reserved key is pressed.
        "refused" => Some(String::new()),
        _ => None,
    };
    let facts = Facts {
        value: &value,
        ..Facts::quiet(theme.loading_backdrop.with_alpha(0.92))
    };
    let over = (CaptureScreen, GlobalZIndex(1));
    looks::spawn(&mut world.commands(), "key_capture", over, parts, facts);
    world.flush();
}

/// Takes the next key or mouse button, and hides this frame's keys from everything else: the
/// menus' Escape, the focused button's Enter, Tab.
fn capture_key(
    mut commands: Commands<'_, '_>,
    mut capture: ResMut<'_, Capture>,
    mut presses: ResMut<'_, Messages<KeyboardInput>>,
    mut keys: ResMut<'_, ButtonInput<KeyCode>>,
    mouse: Option<Res<'_, ButtonInput<MouseButton>>>,
    pads: Query<'_, '_, &Gamepad>,
    settings: Res<'_, PadSettings>,
) {
    let mut pressed = None;
    for press in presses.drain() {
        keys.reset(press.key_code);
        // A key held since before (Enter on the button) repeats: not an answer.
        if press.state == ButtonState::Pressed && !press.repeat && pressed.is_none() {
            pressed = Some(press.key_code);
        }
    }
    if capture.answer.is_some() {
        return;
    }
    capture.answer = match pressed {
        Some(KeyCode::Escape) => Some(Answer::Cancel),
        Some(KeyCode::Delete) => Some(Answer::NoKey),
        _ if pads.iter().any(|pad| pad.just_pressed(PAUSES)) => Some(Answer::Cancel),
        // A key is none of a controller's.
        _ if capture.device == Device::Pad => {
            (pads.iter()).find_map(|pad| pad_answer(pad, settings.stick_press))
        }
        Some(key) if RESERVED.contains(&key) => {
            capture.refused = true;
            commands.trigger(crate::ui::Refused);
            None
        }
        // A key Bevy has no name for could not be written in the file.
        Some(KeyCode::Unidentified(_)) => None,
        Some(key) => Some(Answer::Bind(Trigger::Key(key))),
        None => mouse.and_then(|mouse| {
            mouse
                .get_just_pressed()
                .find(|button| !matches!(button, MouseButton::Other(_)))
                .map(|button| Answer::Bind(Trigger::Mouse(*button)))
        }),
    };
}

/// The button of `pad` that just went down, or the way its left stick is pushed.
fn pad_answer(pad: &Gamepad, press: f32) -> Option<Answer> {
    let mut down = pad.get_just_pressed().copied();
    let button = down.find(|button| !matches!(button, GamepadButton::Other(_)));
    let stick = || {
        [
            StickWay::Up,
            StickWay::Down,
            StickWay::Left,
            StickWay::Right,
        ]
        .into_iter()
        .find(|way| {
            let (axis, over) = way.axis();
            let at = pad.get(axis).unwrap_or_default();
            if over { at >= press } else { at <= -press }
        })
        .map(Trigger::Stick)
    };
    match button {
        Some(button) => Some(Answer::Bind(Trigger::Pad(button))),
        None => stick().map(Answer::Bind),
    }
}

fn settle_capture(
    mut capture: ResMut<'_, Capture>,
    lines: Query<'_, '_, (Entity, &MenuValue)>,
    texts: Res<'_, Texts>,
    mut commands: Commands<'_, '_>,
) {
    if let Some(answer) = capture.answer {
        let Capture {
            device,
            action,
            slot,
            ..
        } = *capture;
        commands.queue(move |world: &mut World| {
            stop_asking(world);
            answered(world, (device, action, slot), answer);
        });
    } else if std::mem::take(&mut capture.refused) {
        let refusal = texts.get("mossholm.options.keys.reserved");
        for (line, value) in &lines {
            if value.0 == "refused" {
                say_line(&mut commands, line, refusal.clone());
            }
        }
    }
}

/// Also when the options close.
pub(super) fn stop_asking(world: &mut World) {
    world.remove_resource::<Capture>();
    world.insert_resource(PadAsked(false));
    let mut screens = world.query_filtered::<Entity, With<CaptureScreen>>();
    let screens: Vec<Entity> = screens.iter(world).collect();
    for screen in screens {
        world.despawn(screen);
    }
}

fn answered(world: &mut World, (device, action, slot): (Device, usize, usize), answer: Answer) {
    let Some(action) = action_at(world, action) else {
        return;
    };
    let keymap = world.resource::<Keymap>().on(device);
    let mut triggers = keymap.triggers(action.name).to_vec();
    let new = match answer {
        Answer::Cancel => return,
        Answer::NoKey => None,
        Answer::Bind(trigger) => Some(trigger),
    };
    let slot = slot.min(triggers.len());
    if slot < triggers.len() {
        triggers.remove(slot);
    }
    if let Some(new) = new
        && !triggers.contains(&new)
    {
        triggers.insert(slot, new);
    }
    bind(world, device, &[(action, triggers)]);
}

fn keep_here(world: &mut World, device: Device, action: usize) {
    let Some(action) = action_at(world, action) else {
        return;
    };
    let keymap = world.resource::<Keymap>().on(device);
    let own = keymap.triggers(action.name);
    let actions = world.resource::<ActionList>();
    let changes: Vec<(ActionMeta, Vec<Trigger>)> = sharing(actions, keymap, &action, own)
        .map(|other| {
            let mut left = keymap.triggers(other.name).to_vec();
            left.retain(|trigger| !own.contains(trigger));
            (*other, left)
        })
        .collect();
    bind(world, device, &changes);
}

fn bind(world: &mut World, device: Device, changes: &[(ActionMeta, Vec<Trigger>)]) {
    let mut bindings = world.resource::<KeyBindings>().clone();
    for (action, triggers) in changes {
        bindings.set(device, action, triggers);
    }
    save(world, device, Some(bindings));
}

fn save(world: &mut World, device: Device, bindings: Option<KeyBindings>) {
    let value = bindings
        .filter(|bindings| !bindings.on(device).is_empty())
        .map(|bindings| bindings.on(device).to_value());
    let setting = match device {
        Device::Keys => BINDINGS,
        Device::Pad => PADS,
    };
    if let Err(error) = change(world, setting, value, Save::Now) {
        warn!("the keys are not changed: {error}");
    }
}

#[cfg(test)]
mod tests;
