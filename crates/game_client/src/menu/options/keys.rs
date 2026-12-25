//! The Keys page (stage O-10 of `docs/specs/options-menu.md`): a row per action
//! (`input::action`, the packs' under their pack's name), with its first two keys, who else uses
//! them, and Reset.
//!
//! A key's button asks for a new one over the whole screen ([`Capture`]): the next key or
//! mouse button is taken, and nothing else sees it. Escape cancels, Delete leaves no key. Two
//! actions may share a key: the row says so, and "Keep here" takes it from the others.
//!
//! The rows are made again on each change ([`refill`]), the focus kept by its button's name.

use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::input_focus::{FocusCause, InputFocus};
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::Activate;

use super::super::title::text;
use super::{OptionsOpen, OptionsScreen, RowList, change, line_node};
use crate::input::action::{ActionList, ActionMeta};
use crate::input::label::KeyLabels;
use crate::input::trigger::{RESERVED, Trigger};
use crate::input::{KeyBindings, Keymap};
use crate::schedule::ClientSet;
use crate::settings::fields::{FieldType as _, Page};
use crate::settings::{Save, SettingKey};
use crate::texts::Texts;
use crate::ui::button::{UiButton, key_button, row_button};
use crate::ui::focus::UiRow;
use crate::ui::theme::UiTheme;

const BINDINGS: SettingKey = SettingKey::new("keys", "bindings");

/// Keys shown per action; the file may hold more, which stay.
const SLOTS: usize = 2;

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

#[derive(Component)]
struct RefusedLine;

pub(super) fn plugin(app: &mut App) {
    crate::input::ensure_keymap(app);
    app.add_systems(
        PreUpdate,
        capture_key
            .run_if(resource_exists::<Capture>)
            .after(crate::input::label::learn_labels)
            // They follow every key's press and release: they see them first.
            .after(crate::debug::chord::read_chords)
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

pub(super) fn spawn_page(
    list: &mut ChildSpawnerCommands<'_>,
    actions: &ActionList,
    keymap: &Keymap,
    labels: &KeyLabels,
    texts: &Texts,
    theme: &UiTheme,
) {
    let row = || {
        (
            Node {
                flex_shrink: 0.0,
                align_items: AlignItems::Center,
                column_gap: px(theme.gap),
                ..default()
            },
            UiRow,
        )
    };
    let words = || Node {
        flex_direction: FlexDirection::Column,
        flex_grow: 1.0,
        flex_basis: px(0),
        min_width: px(0),
        ..default()
    };
    list.spawn(row()).with_children(|row| {
        row.spawn(words()).with_child(text(
            texts.get("mossholm.options.keys.help"),
            theme.small_font_size,
            theme.faint_text,
        ));
        let mut reset = row.spawn((
            key_button(
                "reset-keys",
                texts.get("mossholm.options.keys.reset_all"),
                theme,
            ),
            KeysAction::ResetAll,
        ));
        if !actions
            .0
            .iter()
            .any(|action| keymap.is_changed(action.name))
        {
            reset.insert(InteractionDisabled);
        }
    });
    let mut pack = "";
    for (place, action) in actions.0.iter().enumerate() {
        if action.pack != pack {
            pack = action.pack;
            list.spawn(text(pack, theme.button_font_size, theme.text));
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
        list.spawn(row()).with_children(|row| {
            row.spawn(words()).with_children(|words| {
                words.spawn(text(
                    texts.get(&action.text_key()),
                    theme.row_font_size,
                    theme.text,
                ));
                if !others.is_empty() {
                    words.spawn(text(
                        texts.say("mossholm.options.keys.shared", &[&others]),
                        theme.small_font_size,
                        theme.notice_text,
                    ));
                }
                if !taken.is_empty() {
                    let keys: Vec<String> =
                        taken.iter().map(|key| labels.of(*key, texts)).collect();
                    words.spawn(text(
                        texts.say(
                            "mossholm.options.keys.taken",
                            &[&keys.join(", "), &named(taken)],
                        ),
                        theme.small_font_size,
                        theme.notice_text,
                    ));
                }
            });
            if !others.is_empty() {
                row.spawn((
                    key_button(
                        format!("only:{}", action.name),
                        texts.get("mossholm.options.keys.keep_here"),
                        theme,
                    ),
                    KeysAction::KeepHere(place),
                ));
            }
            for slot in 0..SLOTS {
                let label = triggers
                    .get(slot)
                    .map_or_else(|| "-".to_owned(), |trigger| labels.of(*trigger, texts));
                row.spawn((
                    key_button(format!("key:{}:{slot}", action.name), label, theme),
                    KeysAction::Ask(place, slot),
                ));
            }
            let mut reset = row.spawn((
                row_button(
                    format!("reset-key:{}", action.name),
                    texts.get("mossholm.options.reset"),
                    theme,
                ),
                KeysAction::Reset(place),
            ));
            if !keymap.is_changed(action.name) {
                reset.insert(InteractionDisabled);
            }
        });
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
    let mut lists = world.query_filtered::<Entity, With<RowList>>();
    let Ok(list) = lists.single(world) else {
        return;
    };
    let focused = world
        .get_resource::<InputFocus>()
        .and_then(InputFocus::get)
        .and_then(|focused| world.get::<UiButton>(focused))
        .map(|button| button.name.clone());
    let texts = Texts::of(world);
    let (actions, keymap, labels, theme) = (
        world.resource::<ActionList>().clone(),
        world.resource::<Keymap>().clone(),
        world.resource::<KeyLabels>().clone(),
        world.resource::<UiTheme>().clone(),
    );
    world.entity_mut(list).despawn_children();
    world
        .commands()
        .entity(list)
        .with_children(|list| spawn_page(list, &actions, &keymap, &labels, &texts, &theme));
    world.flush();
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
    let theme = world.resource::<UiTheme>().clone();
    let texts = Texts::of(world);
    let asked = texts.get(&meta.text_key());
    world
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                row_gap: px(theme.gap),
                ..default()
            },
            BackgroundColor(theme.loading_backdrop.with_alpha(0.92)),
            GlobalZIndex(1),
            CaptureScreen,
        ))
        .with_children(|screen| {
            screen.spawn(text(
                texts.say("mossholm.options.keys.press", &[&asked]),
                theme.button_font_size,
                theme.text,
            ));
            screen.spawn(text(
                texts.get("mossholm.options.keys.press_help"),
                theme.row_font_size,
                theme.faint_text,
            ));
            screen.spawn((
                text("", theme.row_font_size, theme.notice_text),
                line_node(""),
                RefusedLine,
            ));
        });
}

/// Takes the next key or mouse button, and hides this frame's keys from everything else: the
/// menus' Escape, the focused button's Enter, Tab.
fn capture_key(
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
    lines: Query<'_, '_, Entity, With<RefusedLine>>,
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
        for line in &lines {
            commands
                .entity(line)
                .insert((Text::new(refusal.clone()), line_node(&refusal)));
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
