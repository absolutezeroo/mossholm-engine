//! The cycler: one choice among a few, with an arrow on each side. Left and Right while it is
//! focused, or a click on an arrow, take the previous or next choice, round the ends; each
//! change emits `ValueChange<usize>`, the choice's index.

use bevy::input::ButtonState;
use bevy::input::keyboard::{KeyCode, KeyboardInput};
use bevy::input_focus::FocusedInput;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::prelude::*;
use bevy::ui_widgets::{Activate, Button, ValueChange};

use super::button::row_face;
use super::choice::{self, UiChoice};
use super::scale::text_size;
use super::theme::UiTheme;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct UiCycler {
    choices: Vec<String>,
    selected: usize,
}

/// One of a cycler's arrows. Not focusable: a click on it focuses the cycler.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum Arrow {
    Previous,
    Next,
}

#[derive(Component)]
struct Choice;

/// A cycler over `choices`, showing the one at `selected`. Its arrows are the buttons
/// `<name>:previous` and `<name>:next`.
pub fn cycler(name: &str, choices: Vec<String>, selected: usize, theme: &UiTheme) -> impl Bundle {
    let shown = choices.get(selected).cloned().unwrap_or_default();
    let arrow = |arrow: Arrow, side: &str, label: &str| {
        (
            row_face(
                format!("{name}:{side}"),
                label.to_owned(),
                theme,
                theme.row_height,
            ),
            Button,
            arrow,
        )
    };
    (
        Node {
            // The arrows stay under the pointer whatever the choice: a long one (a pack's) wraps
            // between them, and the row is taller.
            width: px(theme.row_widget_width),
            min_height: px(theme.row_height),
            flex_shrink: 0.0,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::SpaceBetween,
            ..default()
        },
        UiCycler { choices, selected },
        TabIndex(0),
        children![
            arrow(Arrow::Previous, "previous", "<"),
            (
                Text::new(shown),
                TextFont {
                    font_size: text_size(theme.row_font_size),
                    ..default()
                },
                TextColor(theme.text),
                TextLayout::justify(Justify::Center),
                Choice,
            ),
            arrow(Arrow::Next, "next", ">"),
        ],
    )
}

/// Shows the choice at `selected`, of a cycler or of a [`UiChoice`]; it tells nothing.
pub fn show_choice(commands: &mut Commands<'_, '_>, entity: Entity, selected: usize) {
    commands.queue(move |world: &mut World| {
        if world.get::<UiChoice>(entity).is_some() {
            choice::show(world, entity, selected);
            return;
        }
        let Some(mut cycler) = world.get_mut::<UiCycler>(entity) else {
            return;
        };
        cycler.selected = selected;
        let shown = cycler.choices.get(selected).cloned().unwrap_or_default();
        let children: Vec<Entity> = world
            .get::<Children>(entity)
            .map(|children| children.to_vec())
            .unwrap_or_default();
        for child in children {
            if world.get::<Choice>(child).is_some()
                && let Some(mut label) = world.get_mut::<Text>(child)
            {
                label.0.clone_from(&shown);
            }
        }
    });
}

fn turn(
    entity: Entity,
    arrow: Arrow,
    cyclers: &mut Query<'_, '_, (&mut UiCycler, &Children)>,
    labels: &mut Query<'_, '_, &mut Text, With<Choice>>,
    commands: &mut Commands<'_, '_>,
) {
    let Ok((mut cycler, children)) = cyclers.get_mut(entity) else {
        return;
    };
    let count = cycler.choices.len();
    if count == 0 {
        return;
    }
    let step = match arrow {
        Arrow::Previous => count - 1,
        Arrow::Next => 1,
    };
    cycler.selected = (cycler.selected + step) % count;
    let shown = cycler.choices.get(cycler.selected);
    for child in children {
        if let Ok(mut label) = labels.get_mut(*child) {
            label.0 = shown.cloned().unwrap_or_default();
        }
    }
    commands.trigger(ValueChange {
        source: entity,
        value: cycler.selected,
        is_final: true,
    });
}

fn turn_on_arrow(
    activate: On<'_, '_, Activate>,
    arrows: Query<'_, '_, (&Arrow, &ChildOf)>,
    mut cyclers: Query<'_, '_, (&mut UiCycler, &Children)>,
    mut labels: Query<'_, '_, &mut Text, With<Choice>>,
    mut commands: Commands<'_, '_>,
) {
    if let Ok((arrow, parent)) = arrows.get(activate.entity) {
        turn(
            parent.parent(),
            *arrow,
            &mut cyclers,
            &mut labels,
            &mut commands,
        );
    }
}

fn turn_on_key(
    mut input: On<'_, '_, FocusedInput<KeyboardInput>>,
    mut cyclers: Query<'_, '_, (&mut UiCycler, &Children)>,
    mut labels: Query<'_, '_, &mut Text, With<Choice>>,
    mut commands: Commands<'_, '_>,
) {
    let entity = input.event_target();
    if input.input.state != ButtonState::Pressed || !cyclers.contains(entity) {
        return;
    }
    let arrow = match input.input.key_code {
        KeyCode::ArrowLeft => Arrow::Previous,
        KeyCode::ArrowRight => Arrow::Next,
        _ => return,
    };
    input.propagate(false);
    turn(entity, arrow, &mut cyclers, &mut labels, &mut commands);
}

pub fn plugin(app: &mut App) {
    app.add_observer(turn_on_arrow).add_observer(turn_on_key);
}

#[cfg(test)]
mod tests;
