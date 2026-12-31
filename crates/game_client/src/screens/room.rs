//! The room a mod's screen has: how many of the window's pixels one of its look takes, how many of those the window then
//! holds, and what the rules of the look (`game_content`'s `ResponsiveRule`) make of its elements in it.
//!
//! The canvas always fits, so a look needs no rule. In most windows there is more: a rule says what is shown together
//! there. Nodes are changed where they are: the stack in hand, what is typed, the focus and the scroll stay.

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use game_content::screens::{Element, ElementKind, Layout, SCREEN_CANVAS};

use super::ScreenRoot;
use super::state::ScreenState;
use super::view::{Skin, ViewElement};
use crate::texts::Texts;
use crate::ui::theme::UiTheme;

/// The least room of a screen, and that of one in no window.
pub(super) const CANVAS: Vec2 = Vec2::new(SCREEN_CANVAS.0 as f32, SCREEN_CANVAS.1 as f32);

/// How many of the interface's pixels a look pixel takes, where one of those takes `interface`
/// window pixels (`ui::scale`): a whole number of window pixels, the largest with the whole canvas
/// in the window, or less for a player who has the interface smaller; at least 1.
pub(super) fn scale_for(window: Vec2, interface: f32) -> f32 {
    let (width, height) = SCREEN_CANVAS;
    let largest = (window.x / f32::from(width))
        .min(window.y / f32::from(height))
        .floor();
    (largest * interface.min(1.0)).floor().max(1.0) / interface
}

/// [`scale_for`] the game's window, the interface being drawn `actual` times its size.
fn scale_now(window: &Window, actual: f32) -> f32 {
    // The integer canvas already adapts to the window. Only apply the
    // player's relative reduction, then compensate for Bevy's global scale.
    let base = crate::ui::scale::automatic(window.size());
    if base <= 0.0 || actual <= 0.0 {
        return 1.0;
    }
    let relative = actual / base;
    scale_for(window.size(), relative) * relative / actual
}

/// How many of the interface's pixels a look pixel takes in `window`, and the window in look pixels.
pub(super) fn now(window: &Window, interface: f32) -> (f32, Vec2) {
    let scale = scale_now(window, interface);
    let pixel = scale * interface;
    if pixel <= 0.0 {
        return (scale, CANVAS);
    }
    (scale, window.size() / pixel)
}

/// On an element with rules: what its node is made of again in another room.
#[derive(Component, Debug)]
pub(super) struct Adapts {
    kind: ElementKind,
    layout: Layout,
}

impl Adapts {
    /// `None` where it has no rule.
    pub(super) fn of(element: &Element) -> Option<Self> {
        (!element.layout.responsive.is_empty()).then(|| Self {
            kind: element.kind.clone(),
            layout: element.layout.clone(),
        })
    }
}

/// Whether the room leaves an element out.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(super) struct Aside {
    hidden: bool,
    /// The element it gives way to.
    to: Option<String>,
}

impl Aside {
    pub(super) fn of(layout: &Layout, room: Vec2) -> Self {
        if layout.responsive.is_empty() {
            return Self::default();
        }
        Self {
            hidden: layout.in_room(room.x, room.y).1,
            to: layout.gives_way_to(room.x, room.y).map(str::to_owned),
        }
    }

    pub(super) fn holds(&self, state: &ScreenState) -> bool {
        let given = self.to.as_deref().and_then(|name| state.shown(name));
        self.hidden || given == Some(true)
    }
}

/// Gives the elements of the open screen that have rules what they say in the room there is now. A window that changes
/// the scale has its nodes built again (`view::rescale`), in their room already.
pub(super) fn follow(
    mut roots: Query<'_, '_, (Entity, &mut ScreenRoot, &ScreenState)>,
    mut elements: Query<'_, '_, (&Adapts, &mut ViewElement, &mut Node)>,
    windows: Query<'_, '_, &Window, With<PrimaryWindow>>,
    (theme, texts): (Res<'_, UiTheme>, Res<'_, Texts>),
    interface: Option<Res<'_, UiScale>>,
) {
    let Ok(window) = windows.single() else {
        return;
    };
    let (_, room) = now(window, interface.map_or(1.0, |scale| scale.0));
    for (root, mut open, state) in &mut roots {
        if open.room == room {
            continue;
        }
        open.room = room;
        let open: &ScreenRoot = &open;
        let skin = Skin::new((root, open, state), &theme, &texts, None);
        for (adapts, mut element, mut node) in &mut elements {
            if !element.is_of(root) {
                continue;
            }
            let wanted = Node {
                // Whether it is shown is the state's to say too; the border is the frame's.
                display: node.display,
                border: node.border,
                border_radius: node.border_radius,
                ..skin.laid(&adapts.kind, &adapts.layout)
            };
            node.set_if_neq(wanted);
            element.put_aside(Aside::of(&adapts.layout, room));
        }
    }
}

#[cfg(test)]
mod tests;
