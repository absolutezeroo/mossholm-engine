//! One choice among several, drawn by a look: in a list that opens (a `Dropdown`), or all in sight (a `Radio`). It tells
//! a change as the cycler does, Bevy's `ValueChange<usize>` from the widget itself, so that whoever reads one reads
//! the three. What it looks like is `crate::looks`' affair, which draws it again on [`Shown`].
//!
//! - **A dropdown**: its button opens it. Up, Down, Home, End, Page Up and Page Down go through the choices, a letter to
//!   the next that begins with it; Enter or a click makes it; Tab and Escape close it.
//! - **Radio buttons**: Tab stops once, on the choice made; Left and Right, Home and End make another. Up and Down
//!   too, but on a page where they go from row to row.

use std::collections::BTreeMap;

use bevy::input::ButtonState;
use bevy::input::keyboard::{Key, KeyboardInput};
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{FocusCause, FocusedInput, InputFocus, InputFocusVisible};
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, ValueChange};

use super::focus::RowNavigation;
use super::long::LongList;
use super::popup::{self, Over};
use crate::search::folded;

/// How far Page Up and Page Down go.
const PAGE: usize = 8;

/// A choice drawn by a look, on its own node.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(crate) struct UiChoice {
    /// What its buttons are named by, for tools and tests: its opener so, its choices `<name>:<number>`.
    pub name: String,
    pub choices: Vec<String>,
    pub selected: usize,
    /// Those that cannot be made now, each with why. The one made may be among them.
    pub refused: BTreeMap<usize, String>,
    /// All in sight.
    pub radio: bool,
}

/// On the button that opens the choice.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct Opens(pub Entity);

/// On the button of one of the choices.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Chooses {
    pub of: Entity,
    pub index: usize,
}

/// Another choice of `entity` is made, or may be: it is to be drawn so.
#[derive(EntityEvent, Clone, Copy, Debug)]
pub(crate) struct Shown {
    pub entity: Entity,
}

/// Shows the choice at `selected`; it tells nothing.
pub(crate) fn show(world: &mut World, of: Entity, selected: usize) {
    let Some(mut choice) = world.get_mut::<UiChoice>(of) else {
        return;
    };
    if choice.selected != selected {
        choice.selected = selected;
        world.trigger(Shown { entity: of });
    }
}

/// Makes the choice `index`, and tells it if it is another. One that is refused stays in sight.
fn choose(world: &mut World, Chooses { of, index }: Chooses) {
    let known = world.get::<UiChoice>(of);
    if known.is_some_and(|choice| choice.refused.contains_key(&index)) {
        return;
    }
    popup::close_all(world);
    let known = world.get::<UiChoice>(of);
    if world.get::<InteractionDisabled>(of).is_some()
        || known.is_none_or(|choice| choice.selected == index || index >= choice.choices.len())
    {
        return;
    }
    show(world, of, index);
    world.trigger(ValueChange {
        source: of,
        value: index,
        is_final: true,
    });
}

/// The buttons of the choices under `root`, in their order.
pub(crate) fn buttons(world: &World, root: Entity) -> Vec<(usize, Entity)> {
    let mut found = Vec::new();
    let mut left = vec![root];
    while let Some(entity) = left.pop() {
        if let Some(chooses) = world.get::<Chooses>(entity) {
            found.push((chooses.index, entity));
        }
        if let Some(children) = world.get::<Children>(entity) {
            left.extend(children.iter());
        }
    }
    found.sort_unstable();
    found
}

/// What has the keyboard for the widget `entity`: itself, or the button in it that Tab stops on.
pub(crate) fn takes_keyboard(world: &World, entity: Entity) -> Entity {
    let Some(choice) = world.get::<UiChoice>(entity) else {
        return entity;
    };
    if choice.radio {
        let mut buttons = buttons(world, entity).into_iter();
        let made = buttons.find(|(index, _)| *index == choice.selected);
        return made.map_or(entity, |(_, button)| button);
    }
    let mut left = vec![entity];
    while let Some(at) = left.pop() {
        if world.get::<Opens>(at).is_some() {
            return at;
        }
        if let Some(children) = world.get::<Children>(at) {
            left.extend(children.iter());
        }
    }
    entity
}

/// Tab stops once on radio buttons: on the choice made, else on the first.
pub(crate) fn rove(world: &mut World, of: Entity) {
    let Some(selected) = world.get::<UiChoice>(of).map(|choice| choice.selected) else {
        return;
    };
    let buttons = buttons(world, of);
    let made = buttons.iter().any(|(index, _)| *index == selected);
    for (at, (index, button)) in buttons.into_iter().enumerate() {
        let stops = if made { index == selected } else { at == 0 };
        let stop = TabIndex(if stops { 0 } else { -1 });
        world.entity_mut(button).insert(stop);
    }
}

pub(crate) fn focus(world: &mut World, entity: Entity, by_key: bool) {
    // Before the focus: whoever is told of it reads this.
    if by_key && let Some(mut visible) = world.get_resource_mut::<InputFocusVisible>() {
        visible.0 = true;
    }
    if let Some(mut focus) = world.get_resource_mut::<InputFocus>() {
        focus.set(entity, FocusCause::Navigated);
    }
}

fn on_activate(
    activate: On<'_, '_, Activate>,
    buttons: Query<'_, '_, &Chooses, Without<InteractionDisabled>>,
    mut commands: Commands<'_, '_>,
) {
    if let Ok(&chooses) = buttons.get(activate.entity) {
        commands.queue(move |world: &mut World| choose(world, chooses));
    }
}

/// The choice a key goes to from `now`, among `words`; `None` for a key that goes to none.
pub(crate) fn goes_to(key: &KeyboardInput, now: usize, words: &[String]) -> Option<usize> {
    let last = words.len().checked_sub(1)?;
    Some(match key.key_code {
        KeyCode::ArrowUp => now.saturating_sub(1),
        KeyCode::ArrowDown => (now + 1).min(last),
        KeyCode::PageUp => now.saturating_sub(PAGE),
        KeyCode::PageDown => (now + PAGE).min(last),
        KeyCode::Home => 0,
        KeyCode::End => last,
        _ => {
            let Key::Character(letter) = &key.logical_key else {
                return None;
            };
            let letter = folded(letter.as_str());
            if letter.trim().is_empty() {
                return None;
            }
            // From the next one, round the end.
            (1..=words.len())
                .map(|step| (now + step) % words.len())
                .find(|at| {
                    words
                        .get(*at)
                        .is_some_and(|word| folded(word).starts_with(&letter))
                })?
        }
    })
}

fn on_key(
    mut input: On<'_, '_, FocusedInput<KeyboardInput>>,
    buttons: Query<'_, '_, &Chooses>,
    choices: Query<'_, '_, &UiChoice>,
    parents: Query<'_, '_, &ChildOf>,
    popups: Query<'_, '_, (), With<Over>>,
    rows: Query<'_, '_, (), Or<(With<RowNavigation>, With<LongList>)>>,
    mut commands: Commands<'_, '_>,
) {
    let entity = input.event_target();
    let Ok(&chooses) = buttons.get(entity) else {
        return;
    };
    let Ok(choice) = choices.get(chooses.of) else {
        return;
    };
    if input.input.state != ButtonState::Pressed || entity != input.focused_entity {
        return;
    }
    let is_in = |such: &dyn Fn(Entity) -> bool| parents.iter_ancestors(entity).any(such);
    if is_in(&|parent| popups.contains(parent)) {
        if input.input.key_code == KeyCode::Tab {
            input.propagate(false);
            commands.queue(popup::close_all);
        } else if let Some(to) = goes_to(&input.input, chooses.index, &choice.choices) {
            input.propagate(false);
            commands.queue(move |world: &mut World| {
                let root = popup::root_of(world, entity);
                let others = buttons_of(world, root, chooses.of);
                if let Some((_, button)) = others.into_iter().find(|(index, _)| *index == to) {
                    focus(world, button, true);
                }
            });
        }
        return;
    }
    if !choice.radio {
        return;
    }
    let Some(last) = choice.choices.len().checked_sub(1) else {
        return;
    };
    let by_rows = is_in(&|parent| rows.contains(parent));
    // Over those that are refused; none left on that side, it stays.
    let allowed = |index: &usize| !choice.refused.contains_key(index);
    let before = || (0..chooses.index).rev().find(allowed);
    let after = || (chooses.index + 1..=last).find(allowed);
    let to = match input.input.key_code {
        KeyCode::ArrowLeft => before(),
        KeyCode::ArrowRight => after(),
        KeyCode::ArrowUp if !by_rows => before(),
        KeyCode::ArrowDown if !by_rows => after(),
        KeyCode::Home if !by_rows => (0..=last).find(allowed),
        KeyCode::End if !by_rows => (0..=last).rev().find(allowed),
        _ => return,
    };
    let to = to.unwrap_or(chooses.index);
    input.propagate(false);
    let made = Chooses {
        of: chooses.of,
        index: to,
    };
    commands.queue(move |world: &mut World| choose(world, made));
}

/// The buttons under `root` of the choice `of`.
fn buttons_of(world: &World, root: Entity, of: Entity) -> Vec<(usize, Entity)> {
    let mut found = buttons(world, root);
    found.retain(|(_, button)| {
        world
            .get::<Chooses>(*button)
            .is_some_and(|own| own.of == of)
    });
    found
}

pub(crate) fn plugin(app: &mut App) {
    app.add_observer(on_activate).add_observer(on_key);
}

#[cfg(test)]
mod tests;
