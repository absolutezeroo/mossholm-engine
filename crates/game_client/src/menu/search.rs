//! The search of a menu's list: a field of its look, typed in while the list below changes. For any menu:
//! [`field`] marks the look's field and [`clears`] a button, and the menu is told each change of what is typed
//! ([`ValueChange<String>`](ValueChange), from the field). What is found is its own affair (`crate::search`).
//!
//! The keys: Ctrl+F goes to the field; Enter or Down, from it, to the first thing that can be used in the
//! list, which is not used; Escape empties the field before it leaves the menu, and after it answered a
//! question ([`EscapePresses`]).

use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{FocusCause, FocusedInput, InputFocus, InputFocusVisible};
use bevy::prelude::*;
use bevy::text::EditableText;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, ScrollArea, ValueChange};

use super::escape::EscapePresses;
use crate::looks::Widget;
use crate::search::MAX_SEARCH_CHARS;
use crate::ui::recall::Arranges;
use crate::ui::text_field::replace;

/// The field of a search.
#[derive(Component)]
pub(super) struct SearchField {
    /// What the menu was told last.
    known: String,
    /// It takes the focus back: Bevy's field lets go of it on Escape, a click on another button too.
    back: bool,
}

/// A button that empties the search; disabled while there is nothing to empty.
#[derive(Component)]
pub(super) struct ClearsSearch;

/// Makes `entity`, a field of a look, a search where `typed` is typed already.
pub(super) fn field(entity: &mut EntityCommands<'_>, typed: &str) -> Widget {
    entity.insert(SearchField {
        known: typed.to_owned(),
        back: false,
    });
    if !typed.is_empty() {
        entity.insert(EscapePresses::Search);
    }
    Widget::TextField {
        initial: typed.to_owned(),
        max: MAX_SEARCH_CHARS,
    }
}

/// Makes `button` empty the search, where `typed` is typed already.
pub(super) fn clears(button: &mut EntityCommands<'_>, typed: &str) {
    button.insert((ClearsSearch, Arranges));
    if typed.is_empty() {
        button.insert(InteractionDisabled);
    }
}

fn focus(world: &mut World, entity: Entity) {
    if let Some(mut focus) = world.get_resource_mut::<InputFocus>() {
        focus.set(entity, FocusCause::Navigated);
    }
}

/// Tells the menu what is typed, once the keys of the frame are in the text. Before whoever fills the list.
pub(super) fn tell(
    mut fields: Query<'_, '_, (Entity, &mut SearchField, &EditableText)>,
    buttons: Query<'_, '_, Entity, With<ClearsSearch>>,
    mut commands: Commands<'_, '_>,
) {
    for (entity, mut field, text) in &mut fields {
        if field.back {
            field.back = false;
            commands.queue(move |world: &mut World| focus(world, entity));
        }
        if !text.pending_edits.is_empty() {
            continue;
        }
        let now = text.value().to_string();
        if now == field.known {
            continue;
        }
        if now.is_empty() {
            commands.entity(entity).remove::<EscapePresses>();
        } else {
            commands.entity(entity).insert(EscapePresses::Search);
        }
        for button in &buttons {
            let mut button = commands.entity(button);
            if now.is_empty() {
                button.insert(InteractionDisabled);
            } else {
                button.remove::<InteractionDisabled>();
            }
        }
        field.known.clone_from(&now);
        commands.trigger(ValueChange {
            source: entity,
            value: now,
            is_final: false,
        });
    }
}

/// Empties the search, by its button or by Escape, which presses the field itself.
fn empty(
    activate: On<'_, '_, Activate>,
    buttons: Query<'_, '_, (), With<ClearsSearch>>,
    mut fields: Query<'_, '_, (Entity, &mut SearchField, &mut EditableText)>,
    focus: Option<Res<'_, InputFocus>>,
) {
    let by_button = buttons.contains(activate.entity);
    let focused = focus.and_then(|focus| focus.get());
    for (entity, mut field, mut text) in &mut fields {
        if by_button || entity == activate.entity {
            // Escape leaves the focus on a row found: its world stays in sight.
            field.back = by_button || focused == Some(entity);
            replace(&mut text, "");
        }
    }
}

/// Ctrl+F, or Command+F.
fn go_to_the_search(
    keys: Res<'_, ButtonInput<KeyCode>>,
    fields: Query<'_, '_, Entity, With<SearchField>>,
    mut commands: Commands<'_, '_>,
) {
    let with = [
        KeyCode::ControlLeft,
        KeyCode::ControlRight,
        KeyCode::SuperLeft,
        KeyCode::SuperRight,
    ];
    if !keys.just_pressed(KeyCode::KeyF) || !keys.any_pressed(with) {
        return;
    }
    if let Some(field) = fields.iter().next() {
        commands.queue(move |world: &mut World| {
            // Before the focus: whoever is told of it reads this.
            if let Some(mut visible) = world.get_resource_mut::<InputFocusVisible>() {
                visible.0 = true;
            }
            focus(world, field);
        });
    }
}

fn go_to_the_list(
    input: On<'_, '_, FocusedInput<KeyboardInput>>,
    fields: Query<'_, '_, (), With<SearchField>>,
    areas: Query<'_, '_, Entity, With<ScrollArea>>,
    parents: Query<'_, '_, &ChildOf>,
    children: Query<'_, '_, &Children>,
    widgets: Query<'_, '_, &TabIndex, Without<InteractionDisabled>>,
    mut commands: Commands<'_, '_>,
) {
    let field = input.event_target();
    let goes = matches!(
        input.input.key_code,
        KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::ArrowDown
    );
    if !goes || input.input.state != ButtonState::Pressed || !fields.contains(field) {
        return;
    }
    let root = |entity: Entity| parents.iter_ancestors(entity).last();
    let first = (areas.iter())
        .filter(|area| root(*area) == root(field))
        .flat_map(|area| children.iter_descendants_depth_first(area))
        .find(|widget| widgets.get(*widget).is_ok_and(|index| index.0 >= 0));
    if let Some(first) = first {
        // Once this key was given to all it is for: it does not press what it goes to.
        commands.queue(move |world: &mut World| focus(world, first));
    }
}

pub(super) fn plugin(app: &mut App) {
    app.add_observer(empty)
        .add_observer(go_to_the_list)
        .add_systems(
            Update,
            (go_to_the_search, tell)
                .chain()
                .run_if(any_with_component::<SearchField>)
                .in_set(crate::schedule::ClientSet::Ui),
        );
}
