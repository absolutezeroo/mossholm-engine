//! The Keys page (stage O-10 of `docs/specs/options-menu.md`): a row per action
//! (`input::action`, the packs' under their pack's name), with its first two keys (the file may
//! hold more, which stay), who else uses them, and Reset.
//!
//! A key's button asks for a new one over the whole screen ([`Capture`]): the next key or
//! mouse button is taken, and nothing else sees it. Escape cancels, Delete leaves no key. Two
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
use crate::fields::SettingKey;
use crate::fields::{FieldType as _, Page};
use crate::input::action::{ActionList, ActionMeta};
use crate::input::label::KeyLabels;
use crate::input::trigger::{RESERVED, Trigger};
use crate::input::{KeyBindings, Keymap};
use crate::looks::{self, Facts, Item, MenuScroll, MenuValue, Menus, Parts};
use crate::schedule::ClientSet;
use crate::settings::Save;
use crate::texts::Texts;
use crate::ui::button::UiButton;
use crate::ui::theme::UiTheme;

const BINDINGS: SettingKey = SettingKey::new("keys", "bindings");

#[derive(Component, Clone, Copy, Debug)]
enum KeysAction {
    /// Asks for a key: places in [`ActionList`] and of the key.
    Ask(usize, usize),
    /// Takes the action's keys from the others.
    KeepHere(usize),
    Reset(usize),
    ResetAll,
}

/// A new key is asked for.
#[derive(Resource, Debug)]
struct Capture {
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
            .before(super::super::escape::press_back)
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
    keymap: &'a Keymap,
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

/// What the Keys page shows.
#[derive(Clone, Copy)]
pub(super) struct Keys<'a> {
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
        actions,
        keymap,
        labels,
    } = keys;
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
        button.insert(KeysAction::ResetAll);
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
                ("key-1", format!("key:{name}:0")),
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
                "keep-here" if shared => button.insert(KeysAction::KeepHere(place)),
                "key-1" => button.insert(KeysAction::Ask(place, 0)),
                "key-2" => button.insert(KeysAction::Ask(place, 1)),
                "reset" => {
                    if !changed {
                        button.insert(InteractionDisabled);
                    }
                    button.insert(KeysAction::Reset(place))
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
    if screen.page() == Page::Keys && (keymap.is_changed() || labels.is_changed()) {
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
        .map(|action| format!("key:{action}:0"));
    let mut buttons = world.query::<(Entity, &UiButton)>();
    let mut find = |name: &str| {
        buttons
            .iter(world)
            .find(|(_, button)| button.name == name)
            .map(|(entity, _)| entity)
    };
    let found = find(&name).or_else(|| find(&instead?));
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
        KeysAction::Ask(action, slot) => ask(world, action, slot),
        KeysAction::KeepHere(action) => keep_here(world, action),
        KeysAction::Reset(action) => {
            if let Some(action) = action_at(world, action) {
                let mut bindings = world.resource::<KeyBindings>().clone();
                bindings.bindings.remove(action.name);
                save(world, Some(bindings));
            }
        }
        KeysAction::ResetAll => save(world, None),
    });
}

fn action_at(world: &World, place: usize) -> Option<ActionMeta> {
    world.resource::<ActionList>().0.get(place).copied()
}

fn ask(world: &mut World, action: usize, slot: usize) {
    let Some(meta) = action_at(world, action) else {
        return;
    };
    // Two buttons in one frame: the first asks.
    if world.contains_resource::<Capture>() {
        return;
    }
    world.insert_resource(Capture {
        action,
        slot,
        answer: None,
        refused: false,
    });
    let texts = Texts::of(world);
    let asked = texts.say(
        "mossholm.options.keys.press",
        &[&texts.get(&meta.text_key())],
    );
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

fn settle_capture(
    mut capture: ResMut<'_, Capture>,
    lines: Query<'_, '_, (Entity, &MenuValue)>,
    texts: Res<'_, Texts>,
    mut commands: Commands<'_, '_>,
) {
    if let Some(answer) = capture.answer {
        let (action, slot) = (capture.action, capture.slot);
        commands.queue(move |world: &mut World| {
            stop_asking(world);
            answered(world, action, slot, answer);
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
    let mut screens = world.query_filtered::<Entity, With<CaptureScreen>>();
    let screens: Vec<Entity> = screens.iter(world).collect();
    for screen in screens {
        world.despawn(screen);
    }
}

fn answered(world: &mut World, action: usize, slot: usize, answer: Answer) {
    let Some(action) = action_at(world, action) else {
        return;
    };
    let mut triggers = world.resource::<Keymap>().triggers(action.name).to_vec();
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
    bind(world, &[(action, triggers)]);
}

fn keep_here(world: &mut World, action: usize) {
    let Some(action) = action_at(world, action) else {
        return;
    };
    let keymap = world.resource::<Keymap>();
    let own = keymap.triggers(action.name);
    let actions = world.resource::<ActionList>();
    let changes: Vec<(ActionMeta, Vec<Trigger>)> = sharing(actions, keymap, &action, own)
        .map(|other| {
            let mut left = keymap.triggers(other.name).to_vec();
            left.retain(|trigger| !own.contains(trigger));
            (*other, left)
        })
        .collect();
    bind(world, &changes);
}

fn bind(world: &mut World, changes: &[(ActionMeta, Vec<Trigger>)]) {
    let mut bindings = world.resource::<KeyBindings>().clone();
    for (action, triggers) in changes {
        bindings.set(action, triggers);
    }
    save(world, Some(bindings));
}

fn save(world: &mut World, bindings: Option<KeyBindings>) {
    let value = bindings
        .filter(|bindings| !bindings.bindings.is_empty())
        .map(|bindings| bindings.bindings.to_value());
    if let Err(error) = change(world, BINDINGS, value, Save::Now) {
        warn!("the keys are not changed: {error}");
    }
}

#[cfg(test)]
mod tests;
