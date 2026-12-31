//! The keyboard on the slots of a screen (`docs/specs/keys-and-pads.md`): the keys move a pointer. The slot that has the
//! focus is under the mouse for all that asks ([`lend`]), and a key pressed on it is a click there ([`press`]): what a slot
//! does, and what is shown of it, is written once.
//!
//! An arrow goes to the nearest slot or button that way ([`toward`]). Tab stops once in rows of slots ([`OneStop`]).

use bevy::camera::NormalizedRenderTarget;
use bevy::ecs::entity::EntityHashMap;
use bevy::ecs::system::SystemParam;
use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::input_focus::tab_navigation::TabIndex;
use bevy::input_focus::{FocusCause, FocusGained, FocusedInput, InputFocus, InputFocusVisible};
use bevy::picking::backend::HitData;
use bevy::picking::events::{Pointer, PointerClick};
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::{Location, PointerButton, PointerId};
use bevy::prelude::*;
use bevy::ui::{CalculatedClip, UiGlobalTransform};

use super::ScreenRoot;
use super::book::{Book, RecipeNode};
use super::catalogue::{CatalogueTab, ItemNode, Listing};
use super::view::SlotStyle;
use crate::ui::button::UiButton;
use crate::ui::choice::{Chooses, UiChoice};
use crate::ui::focus::UiRow;
use crate::ui::popup::Over;

/// Sorts, or takes a whole stack: the middle button. The others are those of every interface.
const MIDDLE: KeyCode = KeyCode::KeyR;

/// Whether the keys have the pointer.
#[derive(Resource, Default, Debug)]
pub(super) struct Keys {
    pointing: bool,
    /// The middle of the column gone through, and the slot it was last seen from: a short row does not lose it.
    column: Option<(Entity, f32)>,
    lent: Option<Lent>,
}

#[cfg(test)]
impl Keys {
    pub(super) fn pointing() -> Self {
        Self {
            pointing: true,
            ..default()
        }
    }
}

/// What was under the mouse, while the keys have the pointer.
#[derive(Debug)]
struct Lent(Option<EntityHashMap<HitData>>);

/// On rows of slots, or on a slot alone: the slot that Tab stops on.
#[derive(Component, Debug)]
pub(super) struct OneStop(pub(super) Entity);

/// The slot under the keys' pointer.
#[derive(SystemParam)]
pub(super) struct KeyPointer<'w, 's> {
    keys: Option<Res<'w, Keys>>,
    focus: Option<Res<'w, InputFocus>>,
    slots: Query<'w, 's, (&'static ComputedNode, &'static UiGlobalTransform), With<SlotStyle>>,
}

impl KeyPointer<'_, '_> {
    /// Its middle and its size, in the interface's pixels; none while the mouse has the pointer.
    pub(super) fn slot(&self) -> Option<Rect> {
        self.keys.as_ref().filter(|keys| keys.pointing)?;
        let (node, at) = self.slots.get(self.focus.as_ref()?.get()?).ok()?;
        let to_interface = node.inverse_scale_factor();
        Some(Rect::from_center_size(
            at.translation * to_interface,
            node.size() * to_interface,
        ))
    }
}

/// Where an arrow goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Way {
    Up,
    Down,
    Left,
    Right,
}

impl Way {
    fn of(key: KeyCode) -> Option<Self> {
        Some(match key {
            KeyCode::ArrowUp => Self::Up,
            KeyCode::ArrowDown => Self::Down,
            KeyCode::ArrowLeft => Self::Left,
            KeyCode::ArrowRight => Self::Right,
            _ => return None,
        })
    }

    fn is_across(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    /// `rect` as if this way were down: its near and far sides, then its first and last beside.
    fn turned(self, rect: Rect) -> ([f32; 2], [f32; 2]) {
        let (x, y) = ([rect.min.x, rect.max.x], [rect.min.y, rect.max.y]);
        match self {
            Self::Down => (y, x),
            Self::Up => ([-y[1], -y[0]], x),
            Self::Right => (x, y),
            Self::Left => ([-x[1], -x[0]], y),
        }
    }
}

/// The nearest of `others` that way from `from`. `column` is the middle of the column that Up and Down keep to.
fn toward(
    way: Way,
    from: Rect,
    column: Option<f32>,
    others: impl Iterator<Item = (Entity, Rect)>,
) -> Option<Entity> {
    let (along, beside) = way.turned(from);
    let middle = |[first, last]: [f32; 2]| f32::midpoint(first, last);
    let kept = column.filter(|_| !way.is_across());
    let at = kept.unwrap_or(middle(beside));
    let mut best: Option<([f32; 2], Entity)> = None;
    for (entity, rect) in others {
        let (its_along, its_beside) = way.turned(rect);
        // What begins before the end of this one is beside it, not that way.
        if middle(its_along) <= along[1] {
            continue;
        }
        let gap = (its_along[0] - along[1]).max(0.0);
        let off = (its_beside[0] - at).max(at - its_beside[1]).max(0.0);
        // Further aside than ahead is another way.
        let ahead = middle(its_along) - middle(along);
        if off > ahead * 2.0 {
            continue;
        }
        // The next row first, though what it has is a little aside: nothing is gone past unseen.
        let far = [gap + off / 2.0, (middle(its_beside) - at).abs()];
        if best.is_none_or(|(least, _)| far < least) {
            best = Some((far, entity));
        }
    }
    best.map(|(_, entity)| entity)
}

/// What the keyboard may go to.
type Reached<'a> = (
    Entity,
    &'a ComputedNode,
    &'a UiGlobalTransform,
    Option<&'a CalculatedClip>,
    &'a TabIndex,
    Has<SlotStyle>,
);

/// Whether the player sees the point `at` of a node cut by `clip`.
fn in_sight(clip: Option<&CalculatedClip>, at: Vec2) -> bool {
    match clip {
        None => true,
        Some(CalculatedClip::FullyClipped) => false,
        Some(CalculatedClip::Rects(rects)) => rects
            .iter()
            .all(|clip| (clip.rect).contains(clip.world_to_clip_local.transform_point2(at))),
    }
}

/// The rows that a slot goes through beyond those shown.
#[derive(SystemParam)]
pub(super) struct Shelves<'w, 's> {
    recipes: Query<'w, 's, (), With<RecipeNode>>,
    items: Query<'w, 's, (), With<ItemNode>>,
    tabs: Query<'w, 's, (), With<CatalogueTab>>,
    book: Option<ResMut<'w, Book>>,
    listing: Option<ResMut<'w, Listing>>,
}

impl Shelves<'_, '_> {
    /// Shows one row more, `down` or up, of what `slot` is a place of: whether there was one.
    fn turn(&mut self, slot: Entity, down: bool) -> bool {
        if self.recipes.contains(slot) {
            return (self.book.as_mut()).is_some_and(|book| book.turn(down));
        }
        let tabs = self.tabs.contains(slot);
        if !tabs && !self.items.contains(slot) {
            return false;
        }
        (self.listing.as_mut()).is_some_and(|listing| listing.turn(tabs, down))
    }
}

/// What an arrow does not leave: these have keys of their own.
type KeepsArrows = Or<(With<UiChoice>, With<Chooses>)>;

/// An arrow goes to the nearest slot or button that way; to the first of the screen from nothing.
pub(super) fn roam(
    mut input: On<'_, '_, FocusedInput<KeyboardInput>>,
    screens: Query<'_, '_, Entity, With<ScreenRoot>>,
    reached: Query<'_, '_, Reached<'_>>,
    buttons: Query<'_, '_, (), (With<UiButton>, Without<UiChoice>, Without<Chooses>)>,
    own: Query<'_, '_, (), KeepsArrows>,
    rows: Query<'_, '_, (), With<UiRow>>,
    popups: Query<'_, '_, (), With<Over>>,
    parents: Query<'_, '_, &ChildOf>,
    mut shelves: Shelves<'_, '_>,
    mut keys: ResMut<'_, Keys>,
    (mut focus, mut visible): (ResMut<'_, InputFocus>, ResMut<'_, InputFocusVisible>),
) {
    let Some(way) = Way::of(input.input.key_code) else {
        return;
    };
    if input.input.state != ButtonState::Pressed
        || input.event_target() != input.original_event_target()
    {
        return;
    }
    let (Ok(screen), true) = (screens.single(), popups.is_empty()) else {
        return;
    };
    let place = |node: &ComputedNode, at: &UiGlobalTransform| {
        Rect::from_center_size(at.translation, node.size())
    };
    let from = focus.get().and_then(|focused| {
        let (_, node, at, _, _, is_slot) = reached.get(focused).ok()?;
        // Not laid out: hidden, or gone from the screen.
        (node.size().min_element() > 0.0).then(|| (focused, place(node, at), is_slot))
    });
    if let Some((focused, _, is_slot)) = from {
        // Another menu's, over this screen.
        if !parents.iter_ancestors(focused).any(|at| at == screen) {
            return;
        }
        let in_row = std::iter::once(focused)
            .chain(parents.iter_ancestors(focused))
            .any(|at| rows.contains(at));
        // A row of a list goes up and down by itself.
        let leaves = !own.contains(focused) && (!in_row || way.is_across());
        if !is_slot && !(buttons.contains(focused) && leaves) {
            return;
        }
    }
    let others = reached
        .iter()
        .filter_map(|(entity, node, at, clip, stop, is_slot)| {
            let seen = node.size().min_element() > 0.0 && in_sight(clip, at.translation);
            let there = seen
                && (is_slot || stop.0 >= 0)
                && from.is_none_or(|(focused, ..)| focused != entity)
                && parents.iter_ancestors(entity).any(|at| at == screen);
            there.then(|| (entity, place(node, at)))
        });
    let column = keys.column.take();
    let to = match from {
        Some((focused, rect, _)) => {
            let column = column.filter(|(slot, _)| *slot == focused);
            let column = column.map_or(rect.center().x, |(_, x)| x);
            let to = toward(way, rect, Some(column), others);
            // Out of the rows shown, the next one comes first.
            let parent = |of: Entity| parents.get(of).ok().map(ChildOf::parent);
            let leaves = to.is_none_or(|to| parent(to) != parent(focused));
            let to = if !way.is_across() && leaves && shelves.turn(focused, way == Way::Down) {
                Some(focused)
            } else {
                to
            };
            if !way.is_across() {
                keys.column = Some((to.unwrap_or(focused), column));
            }
            to
        }
        None => {
            // The highest, then the first of them.
            let mut first: Option<(Vec2, Entity)> = None;
            for (entity, rect) in others {
                let at = rect.min.round();
                if first.is_none_or(|(least, _)| (at.y, at.x) < (least.y, least.x)) {
                    first = Some((at, entity));
                }
            }
            first.map(|(_, entity)| entity)
        }
    };
    input.propagate(false);
    if let Some(to) = to {
        keys.pointing = true;
        visible.0 = true;
        if focus.get() != Some(to) {
            focus.set(to, FocusCause::Navigated);
        }
    }
}

/// A key on a slot is a click on it; Delete, one around the window, which throws what is in hand.
pub(super) fn press(
    mut input: On<'_, '_, FocusedInput<KeyboardInput>>,
    slots: Query<'_, '_, (), With<SlotStyle>>,
    screens: Query<'_, '_, Entity, With<ScreenRoot>>,
    held: Option<Res<'_, ButtonInput<KeyCode>>>,
    mut keys: ResMut<'_, Keys>,
    mut visible: ResMut<'_, InputFocusVisible>,
    mut commands: Commands<'_, '_>,
) {
    let (slot, key) = (input.event_target(), &input.input);
    if key.state != ButtonState::Pressed || !slots.contains(slot) {
        return;
    }
    let with = |either: [KeyCode; 2]| held.as_ref().is_some_and(|held| held.any_pressed(either));
    let (mut on, mut count) = (slot, 1);
    let button = match key.key_code {
        KeyCode::Enter | KeyCode::NumpadEnter => {
            if with([KeyCode::ControlLeft, KeyCode::ControlRight]) {
                count = 2;
            }
            PointerButton::Primary
        }
        KeyCode::Space => PointerButton::Secondary,
        MIDDLE => PointerButton::Middle,
        KeyCode::Delete => {
            let Ok(screen) = screens.single() else {
                return;
            };
            on = screen;
            if with([KeyCode::ShiftLeft, KeyCode::ShiftRight]) {
                PointerButton::Primary
            } else {
                PointerButton::Secondary
            }
        }
        _ => return,
    };
    let repeats = key.repeat;
    input.propagate(false);
    // A key held does one thing.
    if repeats {
        return;
    }
    keys.pointing = true;
    visible.0 = true;
    commands.trigger(click(on, button, count));
}

fn click(entity: Entity, button: PointerButton, count: u8) -> PointerClick {
    let nowhere = Location {
        target: NormalizedRenderTarget::None {
            width: 0,
            height: 0,
        },
        position: Vec2::ZERO,
    };
    PointerClick {
        entity,
        pointer: Pointer::new(PointerId::Mouse, nowhere),
        button,
        hit: hit(),
        duration: std::time::Duration::ZERO,
        count,
    }
}

fn hit() -> HitData {
    HitData::new(Entity::PLACEHOLDER, 0.0, None, None)
}

/// Tab comes back to the slot the keyboard was on in its rows, whoever put it there.
pub(super) fn stop_here(
    gained: On<'_, '_, FocusGained>,
    slots: Query<'_, '_, &ChildOf, With<SlotStyle>>,
    visible: Res<'_, InputFocusVisible>,
    mut rows: Query<'_, '_, &mut OneStop>,
    mut stops: Query<'_, '_, &mut TabIndex>,
    mut keys: ResMut<'_, Keys>,
) {
    let slot = gained.event_target();
    let Ok(of) = slots.get(slot) else {
        return;
    };
    // A click gives the focus too: the mouse is there then.
    keys.pointing = visible.0;
    if let Ok(mut rows) = rows.get_mut(of.parent()) {
        let before = std::mem::replace(&mut rows.0, slot);
        if before != slot
            && let Ok(mut before) = stops.get_mut(before)
        {
            *before = TabIndex(-1);
        }
    }
}

/// Tab stops in the rows of slots that are there.
pub(super) fn keep_stops(
    rows: Query<'_, '_, &OneStop>,
    nodes: Query<'_, '_, &Node>,
    parents: Query<'_, '_, &ChildOf>,
    mut stops: Query<'_, '_, &mut TabIndex, With<SlotStyle>>,
) {
    for OneStop(slot) in &rows {
        let hidden = std::iter::once(*slot)
            .chain(parents.iter_ancestors(*slot))
            .any(|at| (nodes.get(at)).is_ok_and(|node| node.display == Display::None));
        if let Ok(mut stop) = stops.get_mut(*slot) {
            stop.set_if_neq(TabIndex(if hidden { -1 } else { 0 }));
        }
    }
}

/// Puts the slot that has the keyboard under the mouse, for what asks what is there, until [`give_back`]; nothing, while
/// it is on something else: what the mouse was left on is not pointed at. The mouse has it again as it moves, turns its
/// wheel or a button of it goes down.
pub(super) fn lend(
    map: Option<ResMut<'_, HoverMap>>,
    slots: Query<'_, '_, (), With<SlotStyle>>,
    focus: Option<Res<'_, InputFocus>>,
    (moved, wheel): (
        Option<Res<'_, AccumulatedMouseMotion>>,
        Option<Res<'_, AccumulatedMouseScroll>>,
    ),
    buttons: Option<Res<'_, ButtonInput<MouseButton>>>,
    mut keys: ResMut<'_, Keys>,
) {
    if !keys.pointing {
        return;
    }
    let moves = moved.is_some_and(|moved| moved.delta != Vec2::ZERO)
        || wheel.is_some_and(|wheel| wheel.delta != Vec2::ZERO);
    if moves || buttons.is_some_and(|buttons| buttons.get_just_pressed().next().is_some()) {
        keys.pointing = false;
        return;
    }
    let focused = focus.and_then(|focus| focus.get());
    let (Some(mut map), Some(focused)) = (map, focused) else {
        return;
    };
    let mut there = EntityHashMap::default();
    if slots.contains(focused) {
        there.insert(focused, hit());
    }
    let before = map.insert(PointerId::Mouse, there);
    keys.lent = Some(Lent(before));
}

/// What is under the mouse is so again: Bevy tells its own events by it.
pub(super) fn give_back(map: Option<ResMut<'_, HoverMap>>, mut keys: ResMut<'_, Keys>) {
    if keys.lent.is_none() {
        return;
    }
    let lent = keys.lent.take();
    let (Some(mut map), Some(Lent(before))) = (map, lent) else {
        return;
    };
    match before {
        Some(before) => {
            map.insert(PointerId::Mouse, before);
        }
        None => {
            map.remove(&PointerId::Mouse);
        }
    }
}

#[cfg(test)]
mod tests;
