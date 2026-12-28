//! The inspector of the interface (F3+I): the element under the pointer has a border, and a panel says what it is,
//! which file and which component it is of, who said each property it is drawn with, its place and its state. For
//! whoever writes looks.
//!
//! It only shows: its nodes take no click and no focus. Off, there is none. It looks at the nodes that carry
//! [`DrawnFrom`], by itself: the picking of Bevy does not see what clicks go through.

use std::sync::Arc;

use bevy::input_focus::InputFocus;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{
    CalculatedClip, ComputedStackIndex, InteractionDisabled, Pressed, UiGlobalTransform,
};
use bevy::window::PrimaryWindow;
use game_content::screens::ElementOrigin;

use super::{DebugAction, DebugSettings};
use crate::schedule::ClientSet;
use crate::ui::origin::DrawnFrom;

/// How many of the elements under the one seen are named.
const UNDER: usize = 8;
const BORDER: Color = Color::srgb(1.0, 0.35, 0.85);

/// What the panel tells of an element.
#[derive(Clone, PartialEq, Debug)]
struct Seen {
    origin: Arc<ElementOrigin>,
    /// In the interface's pixels.
    place: Rect,
    state: Vec<&'static str>,
    /// Those behind it, the nearest first.
    under: Vec<String>,
}

/// Whether the inspector is on, and what it shows.
#[derive(Resource, Default)]
struct Inspector {
    on: bool,
    shown: Option<(Seen, bool)>,
}

/// A node of the inspector.
#[derive(Component)]
struct Mark;

pub(super) fn plugin(app: &mut App) {
    app.init_resource::<Inspector>()
        .add_message::<DebugAction>()
        .add_systems(Update, inspect.in_set(ClientSet::Debug));
}

/// A node of a look, where it is and how it is used.
type Drawn<'a> = (
    Entity,
    &'a DrawnFrom,
    &'a ComputedNode,
    &'a UiGlobalTransform,
    &'a ComputedStackIndex,
    &'a InheritedVisibility,
    Option<&'a CalculatedClip>,
    Option<&'a Hovered>,
    Has<Pressed>,
    Has<InteractionDisabled>,
);

fn inspect(
    mut actions: MessageReader<'_, '_, DebugAction>,
    mut inspector: ResMut<'_, Inspector>,
    windows: Query<'_, '_, &Window, With<PrimaryWindow>>,
    drawn: Query<'_, '_, Drawn<'_>>,
    marks: Query<'_, '_, Entity, With<Mark>>,
    (focus, settings): (Option<Res<'_, InputFocus>>, Res<'_, DebugSettings>),
    mut commands: Commands<'_, '_>,
) {
    let presses = (actions.read()).filter(|&&action| action == DebugAction::Interface);
    if presses.count() % 2 == 1 {
        inspector.on = !inspector.on;
    }
    if !inspector.on && inspector.shown.is_none() {
        return;
    }
    let pointed = windows.single().ok().filter(|_| inspector.on);
    let pointed = pointed.and_then(|window| {
        let pointer = window.physical_cursor_position()?;
        let size = window.physical_size().as_vec2();
        let focused = focus.as_ref().and_then(|focus| focus.get());
        let seen = seen(&drawn, pointer, size, focused)?;
        // On the side where the pointer is not.
        Some((seen, pointer.x > size.x / 2.0))
    });
    if inspector.shown == pointed {
        return;
    }
    for mark in &marks {
        commands.entity(mark).despawn();
    }
    if let Some((seen, on_the_left)) = &pointed {
        show(&mut commands, seen, *on_the_left, &settings);
    }
    inspector.shown = pointed;
}

/// The element in front at `pointer`, in a window of `size`, both in its own pixels.
fn seen(
    drawn: &Query<'_, '_, Drawn<'_>>,
    pointer: Vec2,
    size: Vec2,
    focused: Option<Entity>,
) -> Option<Seen> {
    let mut there: Vec<_> = (drawn.iter())
        .filter(|(_, _, node, place, _, visible, clip, ..)| {
            visible.get()
                && node.contains_point(**place, pointer)
                && clip.is_none_or(|clip| clip.contains_point(pointer))
        })
        .collect();
    there.sort_by_key(|(_, _, _, _, stack, ..)| std::cmp::Reverse(stack.0));
    let (entity, from, node, place, _, _, clip, hovered, pressed, disabled) = *there.first()?;
    let whole = Rect::from_center_size(place.translation, node.size());
    // Just inside: a node as large as what holds it is not cut.
    let within = whole.inflate(-0.5);
    let corners = [
        within.min,
        within.max,
        Vec2::new(within.min.x, within.max.y),
        Vec2::new(within.max.x, within.min.y),
    ];
    let window = Rect::from_corners(Vec2::ZERO, size);
    let told = [
        (hovered.is_some_and(|hovered| hovered.get()), "hovered"),
        (pressed, "pressed"),
        (disabled, "disabled"),
        (focused == Some(entity), "has the focus"),
        (
            clip.is_some_and(|clip| corners.iter().any(|&corner| !clip.contains_point(corner))),
            "cut by what holds it",
        ),
        (
            corners.iter().any(|&corner| !window.contains(corner)),
            "out of the window",
        ),
    ];
    let scale = node.inverse_scale_factor();
    Some(Seen {
        origin: Arc::clone(&from.0),
        place: Rect::from_corners(whole.min * scale, whole.max * scale),
        state: (told.into_iter())
            .filter_map(|(holds, words)| holds.then_some(words))
            .collect(),
        under: (there.iter().skip(1).take(UNDER))
            .map(|(_, from, ..)| from.0.path.clone())
            .collect(),
    })
}

fn show(commands: &mut Commands<'_, '_>, seen: &Seen, on_the_left: bool, settings: &DebugSettings) {
    let place = seen.place;
    commands.spawn((
        Mark,
        Pickable::IGNORE,
        // Over every menu, question and message.
        GlobalZIndex(i32::MAX - 1),
        Node {
            position_type: PositionType::Absolute,
            left: px(place.min.x),
            top: px(place.min.y),
            width: px(place.width()),
            height: px(place.height()),
            border: UiRect::all(px(2)),
            ..default()
        },
        BorderColor::all(BORDER),
    ));
    let (left, right) = if on_the_left {
        (px(4), Val::Auto)
    } else {
        (Val::Auto, px(4))
    };
    commands.spawn((
        Mark,
        Pickable::IGNORE,
        GlobalZIndex(i32::MAX),
        // The default font (`ui::font`) is monospace.
        Text::new(lines(seen).join("\n")),
        TextFont {
            font_size: FontSize::Px(settings.graph_font_size),
            ..default()
        },
        TextColor(Color::WHITE),
        BackgroundColor(Color::BLACK.with_alpha(0.85)),
        Node {
            position_type: PositionType::Absolute,
            top: px(4),
            left,
            right,
            max_width: percent(48),
            padding: UiRect::all(px(6)),
            ..default()
        },
    ));
}

/// The words of the panel.
fn lines(seen: &Seen) -> Vec<String> {
    let ElementOrigin {
        file,
        component,
        kind,
        name,
        path,
        style,
        drawn,
        follows,
        visible_if,
        enabled_if,
    } = &*seen.origin;
    let mut lines = vec![match name {
        Some(name) => format!("{kind} `{name}`"),
        None => kind.clone(),
    }];
    let mut say = |what: &str, words: Option<&str>| {
        if let Some(words) = words {
            lines.push(format!("{what:<11}{words}"));
        }
    };
    say("file", Some(file));
    say("component", component.as_deref());
    say("path", Some(path));
    let (at, size) = (seen.place.min, seen.place.size());
    let place = format!("{:.0} x {:.0} at {:.0}, {:.0}", size.x, size.y, at.x, at.y);
    say("place", Some(&place));
    let state = seen.state.join(", ");
    say("state", (!state.is_empty()).then_some(state.as_str()));
    say("follows", follows.as_deref());
    say("visible if", visible_if.as_deref());
    say("enabled if", enabled_if.as_deref());
    say("style", style.as_deref());
    for said in drawn {
        let value = if said.value.is_empty() {
            String::new()
        } else {
            format!(" {}", said.value)
        };
        lines.push(format!("  {}:{value} ({})", said.property, said.by));
    }
    if !seen.under.is_empty() {
        lines.push("under it".to_owned());
        lines.extend(seen.under.iter().map(|path| format!("  {path}")));
    }
    lines
}

#[cfg(test)]
mod tests;
