//! The themed button: `bevy_ui_widgets::Button` (it triggers `Activate` on a click, or on
//! Enter or Space while focused) with the [`UiTheme`] colours for hover, press and disabled.
//! The widths and heights of the theme are the least a button takes: a longer label widens it.

use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::input_focus::FocusedInput;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, Pressed, Selected};
use bevy::ui_widgets::{Activate, Button};

use super::theme::UiTheme;

/// A themed button and its stable name, which tools and tests use to find and activate it
/// (`play:<world id>` for a button of a list row).
#[derive(Component, Clone, PartialEq, Eq, Debug)]
pub struct UiButton {
    pub name: String,
}

/// A button named `name` showing `label`; observe its `Activate` to act on it.
pub fn button(name: impl Into<String>, label: impl Into<String>, theme: &UiTheme) -> impl Bundle {
    sized_button(name.into(), label.into(), theme, theme.button_width)
}

/// A button narrower by default, for the actions of a list row.
pub fn compact_button(
    name: impl Into<String>,
    label: impl Into<String>,
    theme: &UiTheme,
) -> impl Bundle {
    sized_button(name.into(), label.into(), theme, theme.compact_button_width)
}

/// A button wider by default, for a column of long and short labels.
pub fn wide_button(
    name: impl Into<String>,
    label: impl Into<String>,
    theme: &UiTheme,
) -> impl Bundle {
    sized_button(name.into(), label.into(), theme, theme.wide_button_width)
}

/// A settings row's button.
pub fn row_button(
    name: impl Into<String>,
    label: impl Into<String>,
    theme: &UiTheme,
) -> impl Bundle {
    (
        row_face(name.into(), label.into(), theme, theme.row_button_width),
        Button,
        TabIndex(0),
    )
}

/// A settings row's wider button: a key's name, a few words.
pub fn key_button(
    name: impl Into<String>,
    label: impl Into<String>,
    theme: &UiTheme,
) -> impl Bundle {
    (
        row_face(name.into(), label.into(), theme, theme.compact_button_width),
        Button,
        TabIndex(0),
    )
}

/// The look of a settings row's button without its behaviour: the kit's other pressable
/// widgets (switch, tab, a cycler's arrow) wear it. At least `min_width` wide.
pub(super) fn row_face(
    name: String,
    label: String,
    theme: &UiTheme,
    min_width: f32,
) -> impl Bundle {
    face(
        name,
        label,
        theme,
        min_width,
        theme.row_height,
        theme.row_font_size,
    )
}

fn sized_button(name: String, label: String, theme: &UiTheme, min_width: f32) -> impl Bundle {
    (
        face(
            name,
            label,
            theme,
            min_width,
            theme.button_height,
            theme.button_font_size,
        ),
        Button,
        TabIndex(0),
    )
}

fn face(
    name: String,
    label: String,
    theme: &UiTheme,
    min_width: f32,
    min_height: f32,
    font_size: f32,
) -> impl Bundle {
    (
        Node {
            // As wide as its label, in the room its parent has; past that the label wraps and
            // the button is taller. The bound has to be said: taffy (0.14) makes a row on one
            // line as wide as its content, whatever the room.
            min_width: px(min_width),
            max_width: percent(100),
            min_height: px(min_height),
            flex_shrink: 0.0,
            padding: UiRect::axes(px(theme.button_padding), px(0)),
            border: UiRect::all(px(theme.button_border)),
            // Rounded like the tall buttons, never past a half circle.
            border_radius: BorderRadius::all(px(theme.button_radius.min(min_height / 2.0))),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        UiButton { name },
        Hovered::default(),
        BorderColor::all(theme.button_border_color),
        BackgroundColor(theme.button),
        children![(
            Text::new(label),
            TextFont {
                font_size: FontSize::Px(font_size),
                ..default()
            },
            TextColor(theme.text),
        )],
    )
}

/// Changes the label of a widget wearing a button's look.
pub(super) fn relabel(commands: &mut Commands<'_, '_>, button: Entity, label: String) {
    commands.queue(move |world: &mut World| {
        let child = world
            .get::<Children>(button)
            .and_then(|children| children.first().copied());
        if let Some(mut text) = child.and_then(|child| world.get_mut::<Text>(child)) {
            text.0 = label;
        }
    });
}

pub fn plugin(app: &mut App) {
    app.add_systems(Update, style_buttons.in_set(crate::schedule::ClientSet::Ui))
        .add_observer(activate_on_numpad_enter);
}

/// Bevy's widgets (0.20.1) know Enter and Space only. A tab and a switch answer an `Activate` too.
fn activate_on_numpad_enter(
    mut input: On<'_, '_, FocusedInput<KeyboardInput>>,
    buttons: Query<'_, '_, Has<InteractionDisabled>, With<UiButton>>,
    mut commands: Commands<'_, '_>,
) {
    let entity = input.event_target();
    let key = &input.input;
    if key.key_code != KeyCode::NumpadEnter
        || key.state != ButtonState::Pressed
        || key.repeat
        || buttons.get(entity) != Ok(false)
    {
        return;
    }
    input.propagate(false);
    commands.trigger(Activate { entity });
}

/// The colour of each button from its state (a selected tab stays pressed). A menu holds a few
/// buttons, the options' longest page a hundred or so: all are checked every frame (removals of `Pressed` need no separate detection), and a colour is
/// written only when it changes.
fn style_buttons(
    theme: Res<'_, UiTheme>,
    mut buttons: Query<
        '_,
        '_,
        (
            Has<Pressed>,
            Has<Selected>,
            &Hovered,
            Has<InteractionDisabled>,
            &mut BackgroundColor,
        ),
        With<UiButton>,
    >,
) {
    for (pressed, selected, hovered, disabled, mut colour) in &mut buttons {
        let wanted = if disabled {
            theme.button_disabled
        } else if pressed || selected {
            theme.button_pressed
        } else if hovered.get() {
            theme.button_hovered
        } else {
            theme.button
        };
        colour.set_if_neq(BackgroundColor(wanted));
    }
}

#[cfg(test)]
mod tests;
