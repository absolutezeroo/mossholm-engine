//! The widgets of what a screen asks, and of how the player sees its lists, of which the server is told nothing: what they
//! show follows the screen's state, what the player makes of them changes it. How they behave is the kit's
//! ([`crate::ui::choice`]), how they are drawn is `crate::looks`', from a [`ScreenChoice`].

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::input_focus::tab_navigation::TabIndex;
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::ValueChange;
use game_content::screens::{Element, input_text_key};

use super::ScreenRoot;
use super::state::ScreenState;
use crate::texts::Texts;
use crate::ui::button::UiButton;
use crate::ui::choice::{Chooses, Shown, UiChoice};
use crate::ui::long;

/// Says once that something the player asked for is refused, as a click that does nothing is said: the screen shows why.
pub(super) fn tell_refusals(
    screens: Query<'_, '_, (Entity, &ScreenState), Changed<ScreenState>>,
    mut told: Local<'_, Option<(Entity, u32)>>,
    mut commands: Commands<'_, '_>,
) {
    for (root, state) in &screens {
        let refusals = state.asked.refusals();
        let before = told
            .filter(|(of, _)| *of == root)
            .map_or(0, |(_, told)| told);
        if refusals != before {
            commands.trigger(crate::ui::Refused);
        }
        *told = Some((root, refusals));
    }
}

/// A choice to be drawn on its node, as `element` says or as the menus' are.
#[derive(Component, Clone, Debug)]
pub(crate) struct ScreenChoice {
    pub(crate) element: Arc<Element>,
    /// The pack whose textures a bare name means, and where they are read from.
    pub(crate) pack: String,
    pub(crate) source: String,
    /// One look pixel, in the interface's.
    pub(crate) scale: f32,
    pub(crate) choice: UiChoice,
}

/// What a widget of a screen gives, by its place in the definition.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Gives {
    Input(u8),
    /// The order of a list.
    Order(u8),
    /// What is looked for in a list.
    Search(u8),
}

/// On a widget: what it gives the screen `root`.
#[derive(Component, Clone, Copy, Debug)]
pub(super) struct ScreenInput {
    pub(super) root: Entity,
    pub(super) gives: Gives,
}

/// What a choice of the screen `root` shows now: its options' words, the one made and those refused, each with why.
pub(super) fn choice_of(
    (gives, radio): (Gives, bool),
    root: &ScreenRoot,
    state: &ScreenState,
    texts: &Texts,
) -> Option<UiChoice> {
    let id = root.id.as_str();
    let input = match gives {
        Gives::Input(input) => input,
        Gives::Order(place) => {
            let list = (root.screen.definition.lists).get(usize::from(place))?;
            let words = list.order_words().into_iter();
            return Some(UiChoice {
                name: format!("screen:{}.order", list.name),
                choices: words
                    .map(|word| texts.get(&input_text_key(id, &list.name, &word)))
                    .collect(),
                selected: state.lists.order(place),
                refused: BTreeMap::new(),
                radio,
            });
        }
        Gives::Search(_) => return None,
    };
    let asked = (root.screen.definition.inputs).get(usize::from(input))?;
    let word = |key: &str| texts.get(&input_text_key(id, &asked.name, key));
    let (selected, refused) = state.asked.shown(input)?;
    Some(UiChoice {
        name: format!("screen:{}", asked.name),
        choices: asked.options().iter().map(|key| word(key)).collect(),
        selected: usize::from(selected),
        refused: (refused.into_iter())
            .map(|(option, why)| (usize::from(option), word(why)))
            .collect::<BTreeMap<_, _>>(),
        radio,
    })
}

/// The player made another choice.
pub(super) fn choose(
    change: On<'_, '_, ValueChange<usize>>,
    widgets: Query<'_, '_, &ScreenInput>,
    mut screens: Query<'_, '_, &mut ScreenState>,
) {
    let Ok(widget) = widgets.get(change.source) else {
        return;
    };
    let Ok(mut state) = screens.get_mut(widget.root) else {
        return;
    };
    match widget.gives {
        Gives::Input(input) => {
            if let Ok(option) = u8::try_from(change.value) {
                state.asked.choose(input, option);
            }
        }
        Gives::Order(list) => state.lists.put_in_order(list, change.value),
        Gives::Search(_) => {}
    }
}

/// The player types in the search of a list.
pub(super) fn look_for(
    change: On<'_, '_, ValueChange<String>>,
    widgets: Query<'_, '_, &ScreenInput>,
    mut screens: Query<'_, '_, &mut ScreenState>,
) {
    let Ok(&ScreenInput { root, gives }) = widgets.get(change.source) else {
        return;
    };
    if let Gives::Search(list) = gives
        && let Ok(mut state) = screens.get_mut(root)
    {
        state.lists.search(list, change.value.clone());
    }
}

/// Shows on each widget what its screen's state says, where it differs.
pub(super) fn draw(
    screens: Query<'_, '_, (&ScreenRoot, &ScreenState)>,
    mut widgets: Query<'_, '_, (Entity, &ScreenInput, &mut UiChoice)>,
    texts: Res<'_, Texts>,
    mut commands: Commands<'_, '_>,
) {
    for (entity, widget, mut choice) in &mut widgets {
        let Ok((root, state)) = screens.get(widget.root) else {
            continue;
        };
        // An order is the player's alone: the widget shows it already.
        let Gives::Input(input) = widget.gives else {
            continue;
        };
        let Some(asked) = (root.screen.definition.inputs).get(usize::from(input)) else {
            continue;
        };
        let is_as_said = (state.asked.shown(input)).is_none_or(|(made, refused)| {
            choice.selected == usize::from(made)
                && choice.refused.len() == refused.len()
                && refused.into_iter().all(|(option, why)| {
                    let why = texts.get(&input_text_key(&root.id, &asked.name, why));
                    choice.refused.get(&usize::from(option)) == Some(&why)
                })
        });
        if is_as_said {
            continue;
        }
        let of = (widget.gives, choice.radio);
        if let Some(now) = choice_of(of, root, state, &texts) {
            *choice = now;
            commands.trigger(Shown { entity });
        }
    }
}

/// What Tab stops on in a screen, but for the search of the recipes and of the catalogue.
type Stops = Or<(With<UiButton>, With<ScreenInput>)>;

/// Tab stops on the buttons and the fields in sight of a screen, once on radio buttons. The keyboard
/// on a button of a row that another takes the place of, as the row is chosen, goes to that one.
pub(super) fn reach(
    screens: Query<'_, '_, (), With<ScreenRoot>>,
    mut buttons: Query<
        '_,
        '_,
        (
            Entity,
            &mut TabIndex,
            Option<&Chooses>,
            Has<InteractionDisabled>,
        ),
        Stops,
    >,
    choices: Query<'_, '_, &UiChoice>,
    parents: Query<'_, '_, &ChildOf>,
    nodes: Query<'_, '_, &Node, With<super::view::ViewElement>>,
    mut commands: Commands<'_, '_>,
) {
    if screens.is_empty() {
        return;
    }
    for (entity, mut stop, chooses, disabled) in &mut buttons {
        if !(parents.iter_ancestors(entity)).any(|parent| screens.contains(parent)) {
            continue;
        }
        let of = chooses.and_then(|chooses| Some((choices.get(chooses.of).ok()?, chooses.index)));
        let own = match of {
            // The one made is a stop though it is refused: from it, the arrows go to the others.
            Some((choice, index)) if choice.radio => choice.selected == index,
            Some(_) => true,
            None => !disabled,
        };
        let hidden = std::iter::once(entity)
            .chain(parents.iter_ancestors(entity))
            .any(|at| {
                nodes
                    .get(at)
                    .is_ok_and(|node| node.display == Display::None)
            });
        let wanted = TabIndex(if own && !hidden { 0 } else { -1 });
        if stop.set_if_neq(wanted) && hidden {
            commands.queue(move |world: &mut World| long::elsewhere(world, entity));
        }
    }
}
