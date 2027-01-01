//! Where what is drawn over the game stands (`docs/specs/displays.md`): each look with a `place` ([`OverGame`]) is built with
//! its two forms ([`Form`]), and [`place`] says which is shown and where, from their sizes, the window and what the player
//! chose ([`Arrangement`]). [`arrange`](arrange::arrange) decides.
//!
//! The sizes are those of the last layout, read at the start of the next frame as `ui::responsive` does. So a display that
//! has just come is not seen for a frame, rather than seen where it does not belong.

use std::collections::BTreeMap;

use bevy::ecs::message::MessageUpdateSystems;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use game_content::screens::{DisplayPlace, NEVER_HIDDEN, NEVER_LEFT_OUT};

pub(crate) mod arrange;
pub(crate) mod own;
pub(crate) mod snap;

use self::arrange::{Given, Room, Wants, arrange, beside};
use self::own::{Arrangement, OwnPlace};
use super::theme::UiTheme;

/// The look that says how many displays there is no room for.
pub(crate) const CROWDED: &str = "crowded";

/// On the root of a display: which it is.
#[derive(Component, Clone, PartialEq, Debug)]
pub(crate) struct OverGame {
    /// `pack:name`, or the name alone of one of the engine's.
    pub id: String,
    /// `None`: it covers the window and says itself where it is; the player can only hide it.
    pub place: Option<DisplayPlace>,
}

/// On the one or two forms of a display, under its root.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Form {
    pub short: bool,
}

/// Where each display is, for who arranges them.
#[derive(Resource, Default, Debug)]
pub(crate) struct Standing {
    /// Where each stands, and whether something of it is seen there.
    places: BTreeMap<String, (Rect, bool)>,
    /// The last size each had, whole.
    sizes: BTreeMap<String, Vec2>,
    /// The window, in the interface's pixels.
    pub window: Vec2,
}

impl Standing {
    pub(crate) fn rect(&self, id: &str) -> Option<Rect> {
        self.places.get(id).map(|(place, _)| *place)
    }

    /// Those that are seen.
    pub(crate) fn shown(&self) -> impl Iterator<Item = (&str, Rect)> {
        (self.places.iter())
            .filter(|(_, (_, seen))| *seen)
            .map(|(id, (place, _))| (id.as_str(), *place))
    }
}

/// While the player arranges the displays, all of them: those that show nothing now, that are hidden or that have no room
/// are given a place too. Empty the rest of the time.
#[derive(Resource, Default, Debug)]
pub(crate) struct AlsoPlaced(pub Vec<(String, DisplayPlace)>);

/// The size of a display that was never seen, for who arranges them.
const NEVER_SEEN: Vec2 = Vec2::new(160.0, 32.0);

/// How many displays there is no room for.
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct LeftOut(pub usize);

/// A display as it was last placed: nothing is done while all are the same.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Seen {
    display: Entity,
    whole: Vec2,
    short: Option<Vec2>,
}

/// The size `laid` out, in the interface's pixels; none for what is not shown.
fn size(laid: &ComputedNode) -> Vec2 {
    let size = laid.unrounded_size() * laid.inverse_scale_factor();
    if size.is_finite() && size.min_element() > 0.0 {
        size
    } else {
        Vec2::ZERO
    }
}

/// Shows each display in the form and at the place it is given.
pub(crate) fn place(
    windows: Query<'_, '_, &Window, With<PrimaryWindow>>,
    scale: Option<Res<'_, UiScale>>,
    (theme, arrangement, also): (Res<'_, UiTheme>, Res<'_, Arrangement>, Res<'_, AlsoPlaced>),
    displays: Query<'_, '_, (Entity, &OverGame, &Children)>,
    mut roots: Query<'_, '_, &mut Visibility, (With<OverGame>, Without<Form>)>,
    mut forms: Query<'_, '_, (&Form, &ComputedNode, &mut Node, &mut Visibility), Without<OverGame>>,
    (mut standing, mut left_out): (ResMut<'_, Standing>, ResMut<'_, LeftOut>),
    mut before: Local<'_, (Room, Vec<Seen>)>,
) {
    let Ok(window) = windows.single() else {
        return;
    };
    let scale = scale.map_or(1.0, |scale| scale.0).max(f32::EPSILON);
    let room = Room {
        window: window.size() / scale,
        margin: theme.display_margin,
        gap: theme.display_gap,
        clear: theme.display_clear,
    };
    let mut now = Vec::new();
    for (display, _, children) in &displays {
        let mut seen = Seen {
            display,
            whole: Vec2::ZERO,
            short: None,
        };
        for &child in children {
            let Ok((form, laid, ..)) = forms.get(child) else {
                continue;
            };
            let size = size(laid);
            if !form.short {
                seen.whole = size;
            } else if size != Vec2::ZERO {
                seen.short = Some(size);
            }
        }
        now.push(seen);
    }
    if before.0 == room && before.1 == now && !(arrangement.is_changed() || also.is_changed()) {
        return;
    }
    let arranging = !also.0.is_empty();
    // Each with its entity, if it shows something, and whether the player hid it.
    let mut shown: Vec<(Option<Entity>, bool, Wants<'_>)> = Vec::new();
    let mut crowded = None;
    for seen in &now {
        let Ok((_, display, _)) = displays.get(seen.display) else {
            continue;
        };
        let id = display.id.as_str();
        let hidden = arrangement.of(id).hidden && !NEVER_HIDDEN.contains(&id);
        let Some(place) = display.place else {
            if let Ok(mut visibility) = roots.get_mut(seen.display) {
                visibility.set_if_neq(seen_if(!hidden));
            }
            continue;
        };
        if seen.whole == Vec2::ZERO {
            continue;
        }
        let wants = Wants {
            id,
            place,
            whole: seen.whole,
            short: seen.short,
            stays: NEVER_LEFT_OUT.contains(&id),
            own: OwnPlace {
                hidden: hidden && !arranging,
                ..arrangement.of(id)
            },
        };
        if id == CROWDED {
            crowded = Some((Some(seen.display), hidden, wants));
        } else {
            shown.push((Some(seen.display), hidden, wants));
        }
    }
    for (id, place) in &also.0 {
        if shown.iter().any(|(_, _, wants)| wants.id == id) {
            continue;
        }
        let own = arrangement.of(id);
        let wants = Wants {
            id,
            place: *place,
            whole: (standing.sizes.get(id)).map_or(NEVER_SEEN * own.scale(), |size| *size),
            short: None,
            stays: NEVER_LEFT_OUT.contains(&id.as_str()),
            own: OwnPlace {
                hidden: false,
                ..own
            },
        };
        shown.push((None, own.hidden, wants));
    }
    let wants: Vec<Wants<'_>> = shown.iter().map(|(_, _, wants)| *wants).collect();
    let mut given = arrange(room, &wants);
    let without_room = (shown.iter().zip(&given))
        .filter(|((display, hidden, _), given)| {
            display.is_some() && !hidden && **given == Given::NoRoom
        })
        .count();
    left_out.set_if_neq(LeftOut(without_room));
    // Said last, in what is left: it takes the room of nothing it would then have to count.
    if let Some((display, hidden, wants)) = crowded {
        given.push(beside(room, &wants, &given));
        shown.push((display, hidden, wants));
    }
    let mut places = BTreeMap::new();
    let mut sizes = Vec::new();
    for ((display, hidden, wants), given) in shown.iter().zip(&given) {
        let stands = match given {
            Given::Whole(place) | Given::Short(place) => {
                Some((*place, display.is_some() && !hidden))
            }
            // Its frame is at the edge it asks for, over what took its room.
            Given::NoRoom if arranging => OwnPlace::at_edge(wants.place.at)
                .rect(room.window, wants.whole)
                .map(|place| (place, false)),
            Given::NoRoom | Given::Hidden => None,
        };
        if let Some(stands) = stands {
            places.insert(wants.id.to_owned(), stands);
        }
        if display.is_some() {
            sizes.push((wants.id.to_owned(), wants.whole));
        }
    }
    for (display, _, children) in &displays {
        let index =
            (shown.iter()).position(|(shown, hidden, _)| *shown == Some(display) && !hidden);
        let given = index.and_then(|index| given.get(index)).copied();
        for &child in children {
            let Ok((form, _, mut node, mut visibility)) = forms.get_mut(child) else {
                continue;
            };
            let place = match given {
                Some(Given::Whole(place)) if !form.short => Some(place),
                Some(Given::Short(place)) if form.short => Some(place),
                _ => None,
            };
            visibility.set_if_neq(seen_if(place.is_some()));
            let Some(place) = place else { continue };
            let (left, top) = (px(place.min.x), px(place.min.y));
            if node.left != left || node.top != top {
                node.left = left;
                node.top = top;
            }
        }
    }
    standing.window = room.window;
    standing.places = places;
    standing.sizes.extend(sizes);
    *before = (room, now);
}

fn seen_if(shown: bool) -> Visibility {
    if shown {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<Arrangement>()
        .init_resource::<Standing>()
        .init_resource::<LeftOut>()
        .init_resource::<AlsoPlaced>()
        // As `responsive`, once it has answered: a form may hold what it changed.
        .add_systems(
            First,
            place
                .after(MessageUpdateSystems)
                .after(super::responsive::answer),
        );
}

#[cfg(test)]
mod tests;
