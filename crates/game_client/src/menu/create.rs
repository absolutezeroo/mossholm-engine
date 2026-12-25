//! The world creation form (`MenuScreen::CreateWorld`, step M0-6): a name (any text, checked
//! again by the binary), an optional seed (digits only, `EditableTextFilter`; empty =
//! random), "Allow cheats" (a toggle, off by default: chosen for good, ADR 0031, step D5-5a), the
//! game and its packs when there is something to choose ([`packs`]),
//! Create (or Enter in a field) and Cancel. Create asks the binary
//! ([`SoloRequest::Create`]) and returns to the world list, which shows the new world, or why
//! it could not be made.

mod packs;

use std::collections::BTreeSet;

use bevy::input::ButtonState;
use bevy::input::keyboard::{KeyCode, KeyboardInput};
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{AutoFocus, FocusedInput};
use bevy::prelude::*;
use bevy::text::{EditableText, EditableTextFilter, TextCursorStyle};
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, TextInput};

use super::MenuScreen;
use super::escape::EscapePresses;
use super::solo::SoloRequest;
use super::title::{screen_root, text};
use crate::texts::{Said, Texts};
use crate::ui::button::{button, wide_button};
use crate::ui::theme::UiTheme;

pub use packs::{AddOnChoice, GameChoice, InstalledGames};

/// Longest world name typed, in characters (the store's own limit, `MAX_DISPLAY_NAME_CHARS`).
pub const NAME_CHARS: usize = 32;
/// Longest seed typed: `u64::MAX` has 20 digits.
const SEED_DIGITS: usize = 20;

/// A form field, by name: tools fill it (`game/menu`'s `fill`) and the form reads it.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct UiField {
    pub name: &'static str,
}

/// Whether this visit of the form already sent it: written at once (the screen changes the
/// next frame), so Enter and a click in one frame create one world, not two.
#[derive(Resource, Default)]
struct Submitted(bool);

/// What was chosen for the world being made, beside the fields: anew on every visit.
#[derive(Resource, Default)]
struct Choices {
    /// Whether it will allow cheats.
    cheats: bool,
    /// Its game pack; `None` when the binary named none ([`InstalledGames`]).
    game: Option<String>,
    /// The packs added to it, by id.
    packs: BTreeSet<String>,
}

/// The cheats toggle's label.
fn cheats_label(allowed: bool, texts: &Texts) -> String {
    texts.get(if allowed {
        "mossholm.create.cheats_on"
    } else {
        "mossholm.create.cheats_off"
    })
}

/// The line under the fields saying why the form was not sent.
#[derive(Component)]
struct FormError;

/// What a form button does.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
enum CreateAction {
    ToggleCheats,
    Create,
    Cancel,
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Submitted>()
        .init_resource::<Choices>()
        .add_plugins(packs::plugin)
        .add_systems(OnEnter(MenuScreen::CreateWorld), open_form)
        .add_observer(on_activate)
        .add_observer(submit_on_enter);
}

/// A labelled text field.
fn field(
    parent: &mut ChildSpawnerCommands<'_>,
    theme: &UiTheme,
    label: String,
    name: &'static str,
    initial: &str,
    max: usize,
) -> Entity {
    parent.spawn(text(label, theme.notice_font_size, theme.text));
    parent
        .spawn((
            Node {
                width: px(theme.button_width * 1.6),
                border: UiRect::all(px(theme.button_border)),
                padding: UiRect::all(px(theme.gap * 0.6)),
                border_radius: BorderRadius::all(px(theme.button_radius * 0.5)),
                ..default()
            },
            UiField { name },
            TextInput,
            // Clickable into: `PointerFocusPlugin` gives a click's focus only to a `TabIndex`
            // entity, else the click clears the focus (Bevy 0.20.1).
            TabIndex(0),
            EditableText {
                max_characters: Some(max),
                ..EditableText::new(initial)
            },
            TextCursorStyle::default(),
            TextFont {
                font_size: FontSize::Px(theme.button_font_size),
                ..default()
            },
            TextColor(theme.text),
            BackgroundColor(theme.field),
            BorderColor::all(theme.button_border_color),
        ))
        .id()
}

fn open_form(
    mut commands: Commands<'_, '_>,
    mut submitted: ResMut<'_, Submitted>,
    mut choices: ResMut<'_, Choices>,
    installed: Res<'_, InstalledGames>,
    theme: Res<'_, UiTheme>,
    texts: Res<'_, Texts>,
) {
    submitted.0 = false;
    *choices = Choices {
        game: installed.0.first().map(|game| game.id.clone()),
        ..Choices::default()
    };
    let theme = theme.clone();
    commands
        .spawn(screen_root(&theme, MenuScreen::CreateWorld))
        .with_children(|screen| {
            screen.spawn(text(
                texts.get("mossholm.solo.new_world"),
                theme.title_font_size * 0.6,
                theme.text,
            ));
            let name = field(
                screen,
                &theme,
                texts.get("mossholm.create.name"),
                "world-name",
                &texts.get("mossholm.create.default_name"),
                NAME_CHARS,
            );
            screen.commands().entity(name).insert(AutoFocus);
            let seed = field(
                screen,
                &theme,
                texts.get("mossholm.create.seed"),
                "seed",
                "",
                SEED_DIGITS,
            );
            screen
                .commands()
                .entity(seed)
                .insert(EditableTextFilter::new(|c| c.is_ascii_digit()));
            screen.spawn((
                wide_button("allow-cheats", cheats_label(false, &texts), &theme),
                CreateAction::ToggleCheats,
            ));
            screen.spawn(text(
                texts.get("mossholm.create.cheats_note"),
                theme.notice_font_size * 0.8,
                theme.text,
            ));
            packs::spawn_choosers(screen, &installed, &texts, &theme);
            screen.spawn((
                text("", theme.notice_font_size, theme.notice_text),
                FormError,
            ));
            screen.spawn((
                button("create", texts.get("mossholm.create.create"), &theme),
                CreateAction::Create,
            ));
            screen.spawn((
                button("cancel", texts.get("mossholm.menu.cancel"), &theme),
                CreateAction::Cancel,
                EscapePresses::Screen,
            ));
        });
}

/// The form's values, checked: the name trimmed and not empty (the binary checks the rest),
/// the seed empty or a `u64`.
pub fn read_form(name: &str, seed: &str) -> Result<(String, Option<u64>), Said> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Said::text("mossholm.create.no_name"));
    }
    let seed = seed.trim();
    let seed = if seed.is_empty() {
        None
    } else {
        Some(
            seed.parse::<u64>()
                .map_err(|_| Said::with("mossholm.create.bad_seed", &[&u64::MAX]))?,
        )
    };
    Ok((name.to_owned(), seed))
}

/// Sends the form, or says why not.
fn submit(
    submitted: &mut Submitted,
    choices: &Choices,
    fields: &Query<'_, '_, (&UiField, &EditableText)>,
    errors: &mut Query<'_, '_, &mut Text, With<FormError>>,
    next: &mut NextState<MenuScreen>,
    texts: &Texts,
    commands: &mut Commands<'_, '_>,
) {
    let value = |name: &str| {
        fields
            .iter()
            .find(|(field, _)| field.name == name)
            .map(|(_, text)| text.value().to_string())
            .unwrap_or_default()
    };
    if submitted.0 {
        return;
    }
    match read_form(&value("world-name"), &value("seed")) {
        Ok((name, seed)) => {
            submitted.0 = true;
            commands.trigger(SoloRequest::Create {
                name,
                seed,
                allow_cheats: choices.cheats,
                game: choices.game.clone(),
                packs: choices.packs.iter().cloned().collect(),
            });
            next.set_if_different(MenuScreen::Solo);
        }
        Err(reason) => {
            let words = reason.word(texts);
            for mut error in errors {
                error.0.clone_from(&words);
            }
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy observer: each argument is a query or a resource it reads"
)]
fn on_activate(
    activate: On<'_, '_, Activate>,
    actions: Query<'_, '_, (&CreateAction, Has<InteractionDisabled>, Option<&Children>)>,
    screen: Option<Res<'_, State<MenuScreen>>>,
    fields: Query<'_, '_, (&UiField, &EditableText)>,
    mut labels: Query<'_, '_, &mut Text, Without<FormError>>,
    mut errors: Query<'_, '_, &mut Text, With<FormError>>,
    mut choices: ResMut<'_, Choices>,
    mut submitted: ResMut<'_, Submitted>,
    mut next: ResMut<'_, NextState<MenuScreen>>,
    texts: Res<'_, Texts>,
    mut commands: Commands<'_, '_>,
) {
    let Ok((action, disabled, children)) = actions.get(activate.entity) else {
        return;
    };
    if disabled || screen.is_none_or(|screen| *screen.get() != MenuScreen::CreateWorld) {
        return;
    }
    match action {
        CreateAction::ToggleCheats => {
            choices.cheats = !choices.cheats;
            for child in children.into_iter().flatten() {
                if let Ok(mut label) = labels.get_mut(*child) {
                    label.0 = cheats_label(choices.cheats, &texts);
                }
            }
        }
        CreateAction::Create => submit(
            &mut submitted,
            &choices,
            &fields,
            &mut errors,
            &mut next,
            &texts,
            &mut commands,
        ),
        CreateAction::Cancel => next.set_if_different(MenuScreen::Solo),
    }
}

/// Enter in a field sends the form (a one-line `TextInput` lets Enter through).
fn submit_on_enter(
    input: On<'_, '_, FocusedInput<KeyboardInput>>,
    screen: Option<Res<'_, State<MenuScreen>>>,
    fields: Query<'_, '_, (&UiField, &EditableText)>,
    mut errors: Query<'_, '_, &mut Text, With<FormError>>,
    choices: Res<'_, Choices>,
    mut submitted: ResMut<'_, Submitted>,
    mut next: ResMut<'_, NextState<MenuScreen>>,
    texts: Res<'_, Texts>,
    mut commands: Commands<'_, '_>,
) {
    let key = &input.input;
    // Once, at the field itself (the event then bubbles up its parents).
    if input.event_target() != input.focused_entity
        || !fields.contains(input.focused_entity)
        || !matches!(key.key_code, KeyCode::Enter | KeyCode::NumpadEnter)
        || key.state != ButtonState::Pressed
        || key.repeat
        || screen.is_none_or(|screen| *screen.get() != MenuScreen::CreateWorld)
    {
        return;
    }
    submit(
        &mut submitted,
        &choices,
        &fields,
        &mut errors,
        &mut next,
        &texts,
        &mut commands,
    );
}

#[cfg(test)]
mod tests;
