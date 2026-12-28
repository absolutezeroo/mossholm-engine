//! What is said beside an element with a `tip`: the pointer rests on it, or the keyboard is on it, for a while. It is
//! drawn as the look `tips` says, which any pack may replace, and placed as what opens over a menu is
//! ([`crate::ui::popup`]).
//!
//! - **It is in no one's way**: a click goes through it, the focus never goes to it, and any key, click or turn of the
//!   wheel takes it away until the pointer or the focus is elsewhere.
//! - **A disabled button has one too**: that is where it says why.
//! - The pointer and the keyboard have one between them: the last of the two that went to another element.

use std::time::Duration;

use bevy::input::mouse::AccumulatedMouseScroll;
use bevy::input_focus::{InputFocus, InputFocusVisible};
use game_content::screens::{Length, TIPS, Tip};

use super::choices::Sources;
use super::*;
use crate::ui::choice::{Chooses, UiChoice};
use crate::ui::popup::{self, Size};

/// How long before it shows.
const WAIT: Duration = Duration::from_millis(500);
/// How wide it is at most where its look says nothing.
const WIDEST: f32 = 320.0;

/// On an element: what is said of it.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Says {
    /// As its menu was built.
    words: String,
    /// The value of its item they are, which may have changed since.
    value: Option<String>,
}

/// The tip shown.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    of: Entity,
    pub words: String,
}

/// `words` are to be shown beside `of`.
#[derive(Event, Clone, Debug)]
struct Show(Shown);

impl Builder<'_> {
    /// Gives `entity` the `tip` of `element`.
    pub(super) fn tip(
        &self,
        entity: &mut EntityCommands<'_>,
        element: &Element,
        item: Option<&Item>,
    ) {
        // Nothing over the game is pointed at.
        let Some(tip) = element.tip.as_ref().filter(|_| !self.over_game) else {
            return;
        };
        let says = match tip {
            Tip::Text(key) => Says {
                words: self.parts.texts.get(key),
                value: None,
            },
            Tip::Value(name) => {
                let mut values = item.into_iter().flat_map(|item| &item.values);
                let found = values.find(|(own, _)| own == name);
                // One of the choices that is not refused: what is said of them all is said there too.
                if found.is_none() && name == "why" {
                    return;
                }
                Says {
                    words: found.map(|(_, words)| words.clone()).unwrap_or_default(),
                    value: Some(name.clone()),
                }
            }
        };
        entity.insert((says, Hovered::default()));
    }
}

/// What the pointer and the keyboard are on, and since when.
#[derive(Default)]
struct Resting {
    pointed: Option<Entity>,
    focused: Option<Entity>,
    /// The keyboard went to another element last.
    by_keys: bool,
    on: Option<Entity>,
    since: Duration,
    /// Something was done since.
    done: bool,
}

impl Resting {
    /// What has its tip shown at `now`, where the pointer is on `pointed` and the keyboard on `focused`; `acts`: a key,
    /// a click or the wheel in this frame.
    fn step(
        &mut self,
        pointed: Option<Entity>,
        focused: Option<Entity>,
        acts: bool,
        now: Duration,
    ) -> Option<Entity> {
        if pointed != self.pointed {
            self.by_keys = false;
        } else if focused != self.focused {
            self.by_keys = focused.is_some();
        }
        (self.pointed, self.focused) = (pointed, focused);
        let on = if self.by_keys { focused } else { pointed };
        if on != self.on {
            // The key that went there is no reason to say nothing of it.
            (self.on, self.since, self.done) = (on, now, false);
        } else if acts {
            self.done = true;
        }
        let waited = now.saturating_sub(self.since) >= WAIT;
        on.filter(|_| waited && !self.done)
    }
}

/// The keys, the clicks and the wheel, where there are any.
#[derive(bevy::ecs::system::SystemParam)]
struct Acts<'w> {
    keys: Option<Res<'w, ButtonInput<KeyCode>>>,
    clicks: Option<Res<'w, ButtonInput<MouseButton>>>,
    wheel: Option<Res<'w, AccumulatedMouseScroll>>,
}

impl Acts<'_> {
    fn any(&self) -> bool {
        let pressed =
            |keys: &Res<'_, ButtonInput<KeyCode>>| keys.get_just_pressed().next().is_some();
        let clicked =
            |clicks: &Res<'_, ButtonInput<MouseButton>>| clicks.get_just_pressed().next().is_some();
        self.keys.as_ref().is_some_and(pressed)
            || self.clicks.as_ref().is_some_and(clicked)
            || (self.wheel.as_ref()).is_some_and(|wheel| wheel.delta != Vec2::ZERO)
    }
}

fn follow(
    elements: Query<'_, '_, (Entity, &Hovered), With<Says>>,
    parents: Query<'_, '_, &ChildOf>,
    shown: Query<'_, '_, (), With<Shown>>,
    focus: Option<Res<'_, InputFocus>>,
    visible: Option<Res<'_, InputFocusVisible>>,
    acts: Acts<'_>,
    time: Res<'_, Time<Real>>,
    mut resting: Local<'_, Resting>,
    mut commands: Commands<'_, '_>,
) {
    // The innermost: what an element is in is under the pointer too.
    let pointed = (elements.iter())
        .filter(|(_, hovered)| hovered.get())
        .map(|(entity, _)| entity)
        .max_by_key(|entity| (parents.iter_ancestors(*entity).count(), *entity));
    let focused = focus
        .filter(|_| visible.is_some_and(|visible| visible.0))
        .and_then(|focus| focus.get())
        .and_then(|focus| {
            std::iter::once(focus)
                .chain(parents.iter_ancestors(focus))
                .find(|entity| elements.contains(*entity))
        });
    let of = resting.step(pointed, focused, acts.any(), time.elapsed());
    if of.is_some() || !shown.is_empty() {
        commands.queue(move |world: &mut World| settle(world, of));
    }
}

/// The words of `of` now. A value of its item may be written anew where it is: then they are those the menu shows, in the
/// same item.
fn words_of(world: &World, of: Entity) -> Option<String> {
    let says = world.get::<Says>(of)?;
    let now = says.value.as_ref().and_then(|name| {
        let mut item = of;
        // Of a choice, what each has is under its own button.
        while world.get::<UiRow>(item).is_none()
            && world.get::<UiChoice>(item).is_none()
            && world.get::<Chooses>(item).is_none()
        {
            item = world.get::<ChildOf>(item)?.parent();
        }
        let mut left = vec![item];
        while let Some(entity) = left.pop() {
            if world
                .get::<MenuValue>(entity)
                .is_some_and(|value| value.0 == *name)
            {
                return Some(world.get::<Text>(entity)?.0.clone());
            }
            if let Some(children) = world.get::<Children>(entity) {
                left.extend(children.iter());
            }
        }
        None
    });
    Some(now.unwrap_or_else(|| says.words.clone())).filter(|words| !words.trim().is_empty())
}

/// Shows the tip of `of` alone, where it is now.
fn settle(world: &mut World, of: Option<Entity>) {
    let wanted = of.and_then(|of| {
        let words = words_of(world, of)?;
        Some(Shown { of, words })
    });
    let mut tips = world.query::<(Entity, &Shown)>();
    let there: Vec<(Entity, bool)> = (tips.iter(world))
        .map(|(tip, shown)| (tip, Some(shown) == wanted.as_ref()))
        .collect();
    let mut kept = None;
    for (tip, right) in there {
        if right && kept.is_none() {
            kept = Some(tip);
        } else {
            world.despawn(tip);
        }
    }
    match (kept, wanted) {
        (Some(tip), Some(shown)) => put(world, tip, shown.of),
        (None, Some(shown)) => world.trigger(Show(shown)),
        _ => {}
    }
}

/// Puts `tip` beside `of`, once how high its words are is known.
fn put(world: &mut World, tip: Entity, of: Entity) {
    let Some(place) = popup::rect(world, tip).filter(|place| !place.is_empty()) else {
        return;
    };
    let size = Size {
        most: f32::INFINITY,
        needs: place.height(),
        widest: widest(world.resource::<Menus>()),
        as_wide: false,
    };
    popup::put_beside(world, tip, of, size);
    if let Some(mut visibility) = world.get_mut::<Visibility>(tip) {
        visibility.set_if_neq(Visibility::Inherited);
    }
}

fn widest(menus: &Menus) -> f32 {
    let root = menus.0.get(TIPS).map(|menu| &menu.look.root);
    match root.and_then(|root| root.layout.width) {
        Some(Length::Px(width)) => f32::from(width),
        _ => WIDEST,
    }
}

fn show(
    show: On<'_, '_, Show>,
    parents: Query<'_, '_, &ChildOf>,
    sources: Sources<'_>,
    mut commands: Commands<'_, '_>,
) {
    let Show(shown) = show.event();
    let parts = sources.parts();
    let (Some(menu), Some(root)) = (
        parts.menus.0.get(TIPS),
        parents.iter_ancestors(shown.of).last(),
    ) else {
        return;
    };
    let value = |name: &str| (name == "tip").then(|| shown.words.clone());
    let mut builder = Builder {
        parts,
        facts: Facts {
            value: &value,
            ..Facts::quiet(Color::NONE)
        },
        look: &menu.look,
        pack: &menu.pack,
        focused: false,
        // A click goes through it.
        over_game: true,
        gauges: None,
        pixels: OF_MENUS,
    };
    let place = Node {
        position_type: PositionType::Absolute,
        flex_direction: FlexDirection::Column,
        align_items: AlignItems::Start,
        left: px(0),
        top: px(0),
        max_width: px(widest(parts.menus)),
        ..default()
    };
    let mut tip = commands.spawn((
        place,
        shown.clone(),
        // Until it is known where it goes.
        Visibility::Hidden,
        // Over what is open over the menu, under the veil it opens with.
        ZIndex(i32::MAX - 1),
        Pickable::IGNORE,
        ChildOf(root),
    ));
    tip.with_children(|tip| {
        for child in &menu.look.root.children {
            builder.element(tip, child, Within::default());
        }
    });
}

pub(crate) fn plugin(app: &mut App) {
    app.add_observer(show).add_systems(
        Update,
        follow
            .run_if(any_with_component::<Says>.or_else(any_with_component::<Shown>))
            .in_set(crate::schedule::ClientSet::Motion),
    );
}

#[cfg(test)]
mod tests;
