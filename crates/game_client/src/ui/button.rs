//! The themed button: `bevy_ui_widgets::Button` (it triggers `Activate` on a click, or on
//! Enter or Space while focused) with the [`UiTheme`] colours for hover, press and disabled.

use bevy::input_focus::tab_navigation::TabIndex;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, Pressed};
use bevy::ui_widgets::Button;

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

/// A narrower button, for the actions of a list row.
pub fn compact_button(
    name: impl Into<String>,
    label: impl Into<String>,
    theme: &UiTheme,
) -> impl Bundle {
    sized_button(name.into(), label.into(), theme, theme.compact_button_width)
}

/// A wider button, for a long label.
pub fn wide_button(
    name: impl Into<String>,
    label: impl Into<String>,
    theme: &UiTheme,
) -> impl Bundle {
    sized_button(name.into(), label.into(), theme, theme.wide_button_width)
}

fn sized_button(name: String, label: String, theme: &UiTheme, width: f32) -> impl Bundle {
    (
        Node {
            width: px(width),
            height: px(theme.button_height),
            border: UiRect::all(px(theme.button_border)),
            border_radius: BorderRadius::all(px(theme.button_radius)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
        UiButton { name },
        Button,
        Hovered::default(),
        TabIndex(0),
        BorderColor::all(theme.button_border_color),
        BackgroundColor(theme.button),
        children![(
            Text::new(label),
            TextFont {
                font_size: FontSize::Px(theme.button_font_size),
                ..default()
            },
            TextColor(theme.text),
        )],
    )
}

pub fn plugin(app: &mut App) {
    app.add_systems(Update, style_buttons.in_set(crate::schedule::ClientSet::Ui));
}

/// The colour of each button from its state. A menu holds a handful of buttons: all are
/// checked every frame (removals of `Pressed` need no separate detection), and a colour is
/// written only when it changes.
fn style_buttons(
    theme: Res<'_, UiTheme>,
    mut buttons: Query<
        '_,
        '_,
        (
            Has<Pressed>,
            &Hovered,
            Has<InteractionDisabled>,
            &mut BackgroundColor,
        ),
        With<UiButton>,
    >,
) {
    for (pressed, hovered, disabled, mut colour) in &mut buttons {
        let wanted = if disabled {
            theme.button_disabled
        } else if pressed {
            theme.button_pressed
        } else if hovered.get() {
            theme.button_hovered
        } else {
            theme.button
        };
        colour.set_if_neq(BackgroundColor(wanted));
    }
}
