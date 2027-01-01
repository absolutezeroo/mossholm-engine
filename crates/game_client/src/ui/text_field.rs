//! The value field: a one-line text edited freely and told once, with `ValueChange<String>`,
//! on Enter or when the focus leaves it. Escape gives the edit up. The app answers with
//! [`show_text`], whether it took the text or not.
//!
//! What is typed reaches the text in `PostUpdate` (Bevy 0.20.1 queues the edits): the text is
//! read once none is queued, so an Enter in the frame of the last digit keeps that digit.

use bevy::input::ButtonState;
use bevy::input::keyboard::{KeyCode, KeyboardInput};
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{FocusLost, FocusedInput};
use bevy::prelude::*;
use bevy::text::{EditableText, TextCursorStyle, TextReadWriteMode};
use bevy::ui_widgets::{TextInput, ValueChange};

use super::scale::text_size;
use super::theme::UiTheme;
use crate::schedule::ClientSet;

/// Longest value typed, in characters: a map's text is the longest.
const MAX_CHARACTERS: usize = 1024;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct UiTextField {
    /// The text the app gave, or was told last.
    known: String,
    /// The edit ended: to tell once the queued keys are in the text.
    ended: bool,
}

/// A field holding `value`; `read_only` still lets it be selected and copied.
pub fn text_field(value: String, read_only: bool, theme: &UiTheme) -> impl Bundle {
    (
        Node {
            width: px(theme.row_widget_width),
            height: px(theme.row_height),
            flex_shrink: 0.0,
            border: UiRect::all(px(theme.button_border)),
            padding: UiRect::axes(px(theme.field_padding_x), px(theme.field_padding_y)),
            border_radius: BorderRadius::all(px(theme.field_radius)),
            ..default()
        },
        TextInput,
        TabIndex(0),
        EditableText {
            max_characters: Some(MAX_CHARACTERS),
            ..EditableText::new(&value)
        },
        UiTextField {
            known: value,
            ended: false,
        },
        if read_only {
            TextReadWriteMode::ReadOnly
        } else {
            TextReadWriteMode::Editable
        },
        TextCursorStyle::default(),
        TextFont {
            font_size: text_size(theme.row_font_size),
            ..default()
        },
        TextColor(theme.text),
        BackgroundColor(theme.field),
        BorderColor::all(theme.button_border_color),
    )
}

/// Replaces the text of the field `entity`; it tells nothing.
pub fn show_text(commands: &mut Commands<'_, '_>, entity: Entity, text: String) {
    commands.queue(move |world: &mut World| {
        if let Ok(mut entity) = world.get_entity_mut(entity)
            && let Some(mut editable) = entity.get_mut::<EditableText>()
        {
            replace(&mut editable, &text);
            if let Some(mut field) = entity.get_mut::<UiTextField>() {
                field.known = text;
                field.ended = false;
            }
        }
    });
}

/// Puts `text` in the place of what is typed.
pub(crate) fn replace(editable: &mut EditableText, text: &str) {
    editable.pending_edits.clear();
    editable.editor.set_text(text);
}

/// The words shown in the empty field it names, over it.
#[derive(Component)]
pub(crate) struct FieldHint(pub Entity);

/// Shows the words of the fields where nothing is typed.
fn show_hints(
    mut hints: Query<'_, '_, (&FieldHint, &mut Node)>,
    fields: Query<'_, '_, &EditableText>,
) {
    for (hint, mut node) in &mut hints {
        let empty = (fields.get(hint.0)).is_ok_and(|text| text.value().to_string().is_empty());
        let display = if empty { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
}

/// The edits not told yet, taken from every field: before a screen goes away.
pub fn take_edits(world: &mut World) -> Vec<(Entity, String)> {
    let mut fields = world.query::<(Entity, &mut UiTextField, &EditableText)>();
    fields
        .iter_mut(world)
        .filter_map(|(entity, mut field, editable)| {
            take_edit(&mut field, editable).map(|text| (entity, text))
        })
        .collect()
}

fn take_edit(field: &mut UiTextField, editable: &EditableText) -> Option<String> {
    let text = editable.value().to_string();
    (text != field.known).then(|| {
        field.known.clone_from(&text);
        text
    })
}

fn end_on_key(
    input: On<'_, '_, FocusedInput<KeyboardInput>>,
    mut fields: Query<'_, '_, (&mut UiTextField, &mut EditableText)>,
) {
    let key = &input.input;
    if key.state != ButtonState::Pressed || key.repeat {
        return;
    }
    let Ok((mut field, mut editable)) = fields.get_mut(input.event_target()) else {
        return;
    };
    match key.key_code {
        KeyCode::Enter | KeyCode::NumpadEnter => field.ended = true,
        // `TextInput` lets go of the focus itself.
        KeyCode::Escape => replace(&mut editable, &field.known),
        _ => {}
    }
}

fn end_on_focus_lost(lost: On<'_, '_, FocusLost>, mut fields: Query<'_, '_, &mut UiTextField>) {
    if let Ok(mut field) = fields.get_mut(lost.event_target()) {
        field.ended = true;
    }
}

fn tell_edits(
    mut fields: Query<'_, '_, (Entity, &mut UiTextField, &EditableText)>,
    mut commands: Commands<'_, '_>,
) {
    for (entity, mut field, editable) in &mut fields {
        if !field.ended || !editable.pending_edits.is_empty() {
            continue;
        }
        field.ended = false;
        if let Some(value) = take_edit(&mut field, editable) {
            commands.trigger(ValueChange {
                source: entity,
                value,
                is_final: true,
            });
        }
    }
}

pub fn plugin(app: &mut App) {
    app.add_observer(end_on_key)
        .add_observer(end_on_focus_lost)
        .add_systems(
            Update,
            (
                tell_edits.in_set(ClientSet::Ui),
                // Once the fields of the frame are made.
                show_hints.in_set(ClientSet::Motion),
            ),
        );
}

#[cfg(test)]
mod tests;
