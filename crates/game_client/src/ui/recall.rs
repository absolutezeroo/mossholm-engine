//! Where the keyboard is when a menu comes back, is asked something, or is filled again.
//!
//! - **Back on the way**: the menus the player goes through ([`Step`]) are remembered in order, each with
//!   the button that opened the next one. A menu come back to gives the focus to that button, and its
//!   list is where it was. One opened anew starts as it says itself.
//! - **A question holds the keyboard** ([`Holds`]): Tab stays among its answers, and the focus starts on the
//!   one that changes nothing ([`SafeAnswer`]), where it returns when a click takes it away. The mouse
//!   may still use the rest of the menu. Once answered, the focus is back where it was.
//! - **A list filled again** keeps the focus on the same button, by its name. When its row is gone, the same
//!   button of the next row takes it, or of the one before; then the first button of the menu.
//!
//! Widgets are known by their [`UiButton`] names, which are of what they act on (`delete:<id>`), so a list in
//! another order changes nothing. All is done as menus are built and buttons used: nothing runs each frame.

use bevy::input_focus::tab_navigation::{TabGroup, TabIndex};
use bevy::input_focus::{FocusCause, FocusGained, FocusLost, InputFocus};
use bevy::prelude::*;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, ScrollArea};

use super::button::UiButton;
use super::long;
use super::popup;

/// The root of a menu the player goes through, and comes back to, by its name.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct Step(pub &'static str);

/// The answer of a question that leaves everything as it was.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct SafeAnswer;

/// A button that only changes how a list is shown: never the one the focus falls back to when its row is gone.
#[derive(Component, Clone, Copy, Debug)]
pub(crate) struct Arranges;

/// What asks something: the keyboard stays in it.
#[derive(Component, Clone, Copy, Debug, Default)]
pub(crate) struct Holds {
    /// What had the focus, for a question over a menu that stays as it is.
    before: Option<Entity>,
}

#[derive(Resource, Default, Debug)]
pub(crate) struct Recall {
    /// The menus gone through, the one shown last.
    way: Vec<Stop>,
    /// The focused button of the list being filled again.
    focused: Option<Left>,
    /// What had the focus when the list gave way to a question.
    asked_from: Option<Left>,
}

#[derive(Debug)]
struct Stop {
    menu: &'static str,
    /// The button used last, and how far the list was scrolled then.
    used: Option<(String, Vec2)>,
}

/// A button about to go.
#[derive(Clone, Debug)]
struct Left {
    name: String,
    /// The buttons that do the same in the other rows: those after it, then those before, nearest first.
    others: Vec<String>,
    scroll: Vec2,
}

impl Recall {
    /// No menu is come back to from here on.
    pub(crate) fn forget(&mut self) {
        *self = Self::default();
    }
}

/// `root` and everything inside it, in the order it is drawn.
fn inside(world: &World, root: Entity) -> Vec<Entity> {
    let mut found = Vec::new();
    let mut left = vec![root];
    while let Some(entity) = left.pop() {
        found.push(entity);
        if let Some(children) = world.get::<Children>(entity) {
            let children: &[Entity] = children;
            left.extend(children.iter().rev().copied());
        }
    }
    found
}

fn is_inside(world: &World, entity: Entity, root: Entity) -> bool {
    let mut at = Some(entity);
    while let Some(entity) = at {
        if entity == root {
            return true;
        }
        at = world.get::<ChildOf>(entity).map(ChildOf::parent);
    }
    false
}

fn name_of(world: &World, entity: Entity) -> Option<&str> {
    let button = world.get::<UiButton>(entity)?;
    Some(button.name.as_str())
}

fn named(world: &World, among: &[Entity], name: &str) -> Option<Entity> {
    let mut among = among.iter().copied();
    among.find(|entity| name_of(world, *entity) == Some(name))
}

fn is_enabled(world: &World, entity: Entity) -> bool {
    world.get::<InteractionDisabled>(entity).is_none()
}

pub(crate) fn focused(world: &World) -> Option<Entity> {
    world.get_resource::<InputFocus>()?.get()
}

pub(crate) fn focus(world: &mut World, entity: Entity) {
    if let Some(mut focus) = world.get_resource_mut::<InputFocus>()
        && focus.get() != Some(entity)
    {
        focus.set(entity, FocusCause::Navigated);
    }
}

fn scroll_to(world: &mut World, area: Entity, to: Vec2) {
    if let Some(mut scroll) = world.get_mut::<ScrollPosition>(area) {
        scroll.0 = to;
    }
}

/// What was shown before a menu that was just built.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Before {
    /// No menu the player goes through.
    Nothing,
    /// The same one, built again.
    Itself,
    /// The menu of this name.
    Menu(&'static str),
}

/// The menu `root` was just built, all of it: what it comes after. Nothing is given back to one that is no
/// [`Step`].
pub(crate) fn arrived(world: &mut World, root: Entity) -> Before {
    let Some(Step(menu)) = world.get::<Step>(root).copied() else {
        return Before::Nothing;
    };
    let Some(mut recall) = world.get_resource_mut::<Recall>() else {
        return Before::Nothing;
    };
    let way = &mut recall.way;
    let before = match way.last() {
        None => Before::Nothing,
        Some(last) if last.menu == menu => Before::Itself,
        Some(last) => Before::Menu(last.menu),
    };
    let Some(at) = way.iter().position(|stop| stop.menu == menu) else {
        way.push(Stop { menu, used: None });
        return before;
    };
    // The one shown, built again: whoever does it knows what has the focus.
    if at + 1 == way.len() {
        return before;
    }
    way.truncate(at + 1);
    let Some((name, scroll)) = way.last_mut().and_then(|stop| stop.used.take()) else {
        return before;
    };
    settle(world, root, Some(name), scroll);
    before
}

/// The first scrolled area among `all`.
fn area_of(world: &World, all: &[Entity]) -> Option<Entity> {
    let mut all = all.iter().copied();
    all.find(|entity| world.get::<ScrollArea>(*entity).is_some())
}

/// Scrolls the menu `root` as far as `scroll`, the focus on its button `name`.
fn settle(world: &mut World, root: Entity, name: Option<String>, scroll: Vec2) {
    let all = inside(world, root);
    let area = area_of(world, &all);
    if let Some(area) = area {
        scroll_to(world, area, scroll);
    }
    let Some(name) = name else {
        return;
    };
    if let Some(button) = named(world, &all, &name) {
        focus(world, button);
    } else if let Some(area) = area.filter(|area| long::is_unfilled(world, *area)) {
        // Its row is not built yet.
        world.entity_mut(area).insert(long::Filling);
        if let Some(mut recall) = world.get_resource_mut::<Recall>() {
            recall.focused = Some(Left {
                name,
                others: Vec::new(),
                scroll,
            });
        }
    }
}

/// Where the player was in a menu that goes, to be built again whole.
#[derive(Debug)]
pub(crate) struct Leaving {
    menu: &'static str,
    /// The button with the focus.
    name: Option<String>,
    scroll: Vec2,
    /// Its list gave way to a question.
    asks: bool,
}

/// Where the player is in the menu `root`; `None` for one that is no [`Step`].
pub(crate) fn leave(world: &World, root: Entity) -> Option<Leaving> {
    let Step(menu) = *world.get::<Step>(root)?;
    let all = inside(world, root);
    let area = area_of(world, &all);
    let scroll = area.and_then(|area| world.get::<ScrollPosition>(area));
    let name = focused(world)
        .filter(|entity| all.contains(entity))
        .and_then(|entity| name_of(world, entity));
    Some(Leaving {
        menu,
        name: name.map(str::to_owned),
        scroll: scroll.map_or(Vec2::ZERO, |scroll| scroll.0),
        asks: area.is_some_and(|area| world.get::<Holds>(area).is_some()),
    })
}

/// The menu left was built again: the player is where they were.
pub(crate) fn come_back(world: &mut World, left: &Leaving) {
    let mut roots = world.query::<(Entity, &Step)>();
    let root = (roots.iter(world)).find(|(_, step)| step.0 == left.menu);
    if let Some((root, _)) = root {
        let area = area_of(world, &inside(world, root)).filter(|_| left.asks);
        if let Some(area) = area {
            // As [`after_filling`] left it: the answer gives the focus back to what asked.
            world
                .entity_mut(area)
                .insert((Holds::default(), TabGroup::modal()));
        }
        settle(world, root, left.name.clone(), left.scroll);
    }
}

/// The button that takes the focus once a list is filled.
pub(super) struct Awaited {
    /// Its name, then those of the buttons that would do, nearest first.
    pub names: Vec<String>,
    /// Where the list is scrolled then, if not where it is.
    pub scrolled: Option<f32>,
}

/// What [`after_filling`] is to look for in `column`.
pub(super) fn awaited(world: &World, column: Entity) -> Option<Awaited> {
    let recall = world.get_resource::<Recall>()?;
    let answered = world.get::<Holds>(column).is_some();
    let left = if answered {
        recall.asked_from.as_ref()
    } else {
        recall.focused.as_ref()
    }?;
    let others = left.others.iter().cloned();
    Some(Awaited {
        names: std::iter::once(left.name.clone()).chain(others).collect(),
        scrolled: answered.then_some(left.scroll.y),
    })
}

/// Notes the button used in the menu shown: it may open another.
fn note_used(
    activate: On<'_, '_, Activate>,
    buttons: Query<'_, '_, &UiButton>,
    parents: Query<'_, '_, &ChildOf>,
    steps: Query<'_, '_, &Step>,
    areas: Query<'_, '_, (Entity, &ScrollPosition), With<ScrollArea>>,
    mut recall: ResMut<'_, Recall>,
) {
    let Ok(button) = buttons.get(activate.entity) else {
        return;
    };
    let root = parents
        .iter_ancestors(activate.entity)
        .find_map(|parent| steps.get(parent).ok().map(|step| (parent, step.0)));
    let Some((root, menu)) = root else {
        return;
    };
    let scroll = areas
        .iter()
        .find(|(area, _)| parents.iter_ancestors(*area).any(|parent| parent == root))
        .map_or(Vec2::ZERO, |(_, scroll)| scroll.0);
    if let Some(stop) = recall.way.last_mut().filter(|stop| stop.menu == menu) {
        stop.used = Some((button.name.clone(), scroll));
    }
}

/// The list `column` is about to be emptied.
pub(crate) fn before_filling(world: &mut World, column: Entity) {
    // What is open over it goes, the focus back in the column.
    popup::close_all(world);
    let left = focused(world)
        .filter(|entity| is_inside(world, *entity, column))
        .and_then(|entity| name_of(world, entity))
        .map(|name| {
            let scroll = world.get::<ScrollPosition>(column);
            Left {
                name: name.to_owned(),
                others: others(world, column, name),
                scroll: scroll.map_or(Vec2::ZERO, |scroll| scroll.0),
            }
        });
    let held = world.get::<Holds>(column).is_some();
    let unfilled = world.get::<long::Filling>(column).is_some();
    let Some(mut recall) = world.get_resource_mut::<Recall>() else {
        return;
    };
    // Filled twice before it had a row: the button awaited still is.
    let left = left.or_else(|| recall.focused.take().filter(|_| unfilled));
    if !held {
        recall.asked_from.clone_from(&left);
    }
    recall.focused = left;
}

/// The buttons of `column` that do what `name` does, in the other rows: [`Left::others`].
fn others(world: &World, column: Entity, name: &str) -> Vec<String> {
    let Some((action, _)) = name.split_once(':') else {
        return Vec::new();
    };
    let same: Vec<String> = inside(world, column)
        .into_iter()
        .filter_map(|entity| name_of(world, entity))
        .filter(|other| {
            other
                .split_once(':')
                .is_some_and(|(does, _)| does == action)
        })
        .map(str::to_owned)
        .collect();
    let at = same.iter().position(|other| other == name);
    let (before, after) = same.split_at(at.unwrap_or_default());
    let after = after.iter().skip(1);
    after.chain(before.iter().rev()).cloned().collect()
}

/// The list `column` was just filled again.
pub(crate) fn after_filling(world: &mut World, column: Entity) {
    let all = inside(world, column);
    let asks = all
        .iter()
        .any(|entity| world.get::<SafeAnswer>(*entity).is_some());
    let held = world.get::<Holds>(column).is_some();
    let Some(mut recall) = world.get_resource_mut::<Recall>() else {
        return;
    };
    let answered = held && !asks;
    let left = if answered {
        recall.asked_from.take()
    } else {
        recall.focused.take()
    };
    if asks != held {
        let mut column = world.entity_mut(column);
        if asks {
            column.insert((Holds::default(), TabGroup::modal()));
        } else {
            column.remove::<(Holds, TabGroup)>();
        }
    }
    if let Some(left) = left {
        if answered {
            scroll_to(world, column, left.scroll);
        }
        // Even one that waits: it is the same row, and it may not wait for long.
        let same = named(world, &all, &left.name);
        let found = same.or_else(|| {
            let mut others = left.others.iter();
            others.find_map(|name| {
                named(world, &all, name).filter(|entity| is_enabled(world, *entity))
            })
        });
        let found = found.or_else(|| (!asks).then(|| first_of_the_menu(world, column)).flatten());
        if let Some(found) = found {
            focus(world, found);
        }
    }
    if asks {
        hold(world);
    }
}

/// The first button that can be used in the menu `column` is in.
fn first_of_the_menu(world: &World, column: Entity) -> Option<Entity> {
    let mut root = column;
    while let Some(parent) = world.get::<ChildOf>(root) {
        root = parent.parent();
    }
    inside(world, root).into_iter().find(|entity| {
        world.get::<UiButton>(*entity).is_some()
            && world.get::<Arranges>(*entity).is_none()
            && world
                .get::<TabIndex>(*entity)
                .is_some_and(|index| index.0 >= 0)
            && is_enabled(world, *entity)
    })
}

/// `question` was just built over a menu that stays under it.
pub(crate) fn ask_over(world: &mut World, question: Entity) {
    popup::close_all(world);
    let before = focused(world);
    if let Ok(mut question) = world.get_entity_mut(question) {
        question.insert((Holds { before }, TabGroup::modal()));
        hold(world);
    }
}

/// Puts the focus on the safe answer of the question in front, unless it is in that question already.
fn hold(world: &mut World) {
    let mut holders = world.query_filtered::<(Entity, Option<&GlobalZIndex>), With<Holds>>();
    let front = holders
        .iter(world)
        .max_by_key(|(_, z)| z.map_or(0, |z| z.0))
        .map(|(entity, _)| entity);
    let Some(front) = front else {
        return;
    };
    if focused(world).is_some_and(|entity| is_inside(world, entity, front)) {
        return;
    }
    let safe = inside(world, front)
        .into_iter()
        .find(|entity| world.get::<SafeAnswer>(*entity).is_some());
    if let Some(safe) = safe {
        focus(world, safe);
    }
}

/// The focus went somewhere else.
fn hold_on_gained(
    gained: On<'_, '_, FocusGained>,
    holders: Query<'_, '_, (), With<Holds>>,
    mut commands: Commands<'_, '_>,
) {
    // Once: the event then bubbles up the parents.
    if gained.event_target() == gained.original_event_target() && !holders.is_empty() {
        commands.queue(hold);
    }
}

/// The focus went nowhere: a click beside the buttons.
fn hold_on_lost(
    lost: On<'_, '_, FocusLost>,
    holders: Query<'_, '_, (), With<Holds>>,
    mut commands: Commands<'_, '_>,
) {
    if lost.event_target() == lost.original_event_target() && !holders.is_empty() {
        commands.queue(hold);
    }
}

/// A question over a menu goes: the focus is back where it was, if that is still there.
fn give_back(
    gone: On<'_, '_, Remove<Holds>>,
    holders: Query<'_, '_, &Holds>,
    mut commands: Commands<'_, '_>,
) {
    if let Ok(Holds {
        before: Some(before),
    }) = holders.get(gone.entity)
    {
        let before = *before;
        commands.queue(move |world: &mut World| {
            if world.get_entity(before).is_ok() {
                focus(world, before);
            }
        });
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Recall>()
        .add_observer(note_used)
        .add_observer(hold_on_gained)
        .add_observer(hold_on_lost)
        .add_observer(give_back);
}
