//! The buttons a player sees and cannot use well, for `game/menu`: out of the window, cut by what holds them, or
//! under another or under a node that takes its clicks. `cargo xtask menu-check` fails on one.
//!
//! - What a scrolled column hides is right, if going through it shows the button whole: only what it leaves in sight is
//!   judged for the rest.
//! - What clicks go through (`Pickable::IGNORE`) covers nothing.
//! - Two buttons are compared in the same layer alone: a list that opens, a question or a message over a menu
//!   covers its buttons on purpose. A layer begins at a node with a `ZIndex` or a `GlobalZIndex` of its own.
//! - A button is not under one that is in it.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::ui::{ComputedStackIndex, ComputedUiRenderTargetInfo, OverflowAxis, UiGlobalTransform};
use serde::Serialize;

use crate::ui::button::UiButton;
use crate::ui::origin::DrawnFrom;

/// In the window's own pixels: the layout rounds to one.
const TOLERANCE: f32 = 1.0;

/// A button that is not where it should be, and why.
#[derive(Serialize, Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Misplaced {
    pub name: String,
    pub why: String,
}

/// The buttons, and the nodes that hold them.
#[derive(SystemParam)]
pub struct Buttons<'w, 's> {
    buttons: Query<
        'w,
        's,
        (
            Entity,
            &'static UiButton,
            &'static InheritedVisibility,
            &'static ComputedStackIndex,
            &'static ComputedUiRenderTargetInfo,
        ),
    >,
    nodes: Query<
        'w,
        's,
        (
            Entity,
            &'static Node,
            &'static ComputedNode,
            &'static UiGlobalTransform,
            &'static ComputedStackIndex,
            &'static InheritedVisibility,
            Option<&'static Pickable>,
            Option<&'static DrawnFrom>,
        ),
    >,
    layers: Query<'w, 's, (Option<&'static ZIndex>, Option<&'static GlobalZIndex>)>,
    parents: Query<'w, 's, &'static ChildOf>,
}

/// A button in sight.
struct Seen<'a> {
    entity: Entity,
    name: &'a str,
    /// What is in sight of it.
    place: Rect,
    stack: u32,
    layer: Entity,
}

impl Buttons<'_, '_> {
    /// Each button that is not where it should be, by name.
    pub fn misplaced(&self) -> Vec<Misplaced> {
        let mut found = Vec::new();
        let mut tell = |name: &str, why: String| {
            found.push(Misplaced {
                name: name.to_owned(),
                why,
            });
        };
        let mut seen: Vec<Seen<'_>> = Vec::new();
        for (entity, button, visible, stack, target) in &self.buttons {
            if !visible.get() {
                continue;
            }
            let name = button.name.as_str();
            if !self.is_reached(entity) {
                tell(name, "no scrolling shows it whole".to_owned());
            }
            let Some((place, is_cut)) = self.in_sight(entity) else {
                continue;
            };
            if is_cut {
                tell(name, "cut by what holds it".to_owned());
            }
            let window = Rect::from_corners(Vec2::ZERO, target.physical_size().as_vec2());
            let window = window.inflate(TOLERANCE);
            // Without a size, nothing is drawn yet.
            if target.physical_size() != UVec2::ZERO
                && !(window.contains(place.min) && window.contains(place.max))
            {
                tell(name, "out of the window".to_owned());
            }
            seen.push(Seen {
                entity,
                name,
                place,
                stack: stack.0,
                layer: self.layer(entity),
            });
        }
        for under in &seen {
            let over = seen.iter().find(|over| {
                let shared = under.place.intersect(over.place);
                over.stack > under.stack
                    && over.layer == under.layer
                    && shared.width() > TOLERANCE
                    && shared.height() > TOLERANCE
                    && !self.above(over.entity).any(|above| above == under.entity)
            });
            if let Some(over) = over {
                tell(under.name, format!("under `{}`", over.name));
            } else if let Some(over) = self.covering(under) {
                tell(under.name, format!("under {over}"));
            }
        }
        found.sort();
        found
    }

    /// Whether the columns that scroll around `entity` can show it whole.
    fn is_reached(&self, entity: Entity) -> bool {
        let Some(place) = self.place(entity) else {
            return true;
        };
        self.above(entity).all(|above| {
            let (Ok((_, node, laid, ..)), Some(holder)) =
                (self.nodes.get(above), self.place(above))
            else {
                return true;
            };
            // Where it is in all that the column holds, from its beginning.
            let from = place.min - holder.min + laid.scroll_position;
            let to = from + place.size();
            let all = laid.content_size.max(laid.size());
            let along = |axis: OverflowAxis, from: f32, to: f32, shown: f32, all: f32| {
                axis != OverflowAxis::Scroll
                    || to - from <= shown + TOLERANCE && from >= -TOLERANCE && to <= all + TOLERANCE
            };
            let Overflow { x, y } = node.overflow;
            along(x, from.x, to.x, laid.size().x, all.x)
                && along(y, from.y, to.y, laid.size().y, all.y)
        })
    }

    /// What takes the clicks at the middle of `under` that is no button: where it comes from.
    fn covering(&self, under: &Seen<'_>) -> Option<String> {
        let middle = under.place.center();
        self.nodes.iter().find_map(|node| {
            let (entity, _, _, _, stack, visible, picked, from) = node;
            let covers = stack.0 > under.stack
                && visible.get()
                && picked.is_none_or(|picked| picked.should_block_lower)
                && !self.buttons.contains(entity)
                && self.place(entity)?.contains(middle)
                && self.in_sight(entity)?.0.contains(middle)
                && self
                    .above(entity)
                    .all(|above| !self.buttons.contains(above))
                && self.layer(entity) == under.layer;
            let what = from.map_or("a node of the program", |from| from.0.path.as_str());
            covers.then(|| what.to_owned())
        })
    }

    /// What is in sight of the node `entity`, and whether anything but a scrolled column cuts it. `None` for one without a
    /// size, or that a column hides whole.
    fn in_sight(&self, entity: Entity) -> Option<(Rect, bool)> {
        let mut place = self.place(entity)?;
        let mut is_cut = false;
        for above in self.above(entity) {
            let (Ok((_, node, ..)), Some(holder)) = (self.nodes.get(above), self.place(above))
            else {
                continue;
            };
            let Overflow { x, y } = node.overflow;
            let (min, max) = (place.min, place.max);
            if !x.is_visible() {
                place.min.x = min.x.max(holder.min.x);
                place.max.x = max.x.min(holder.max.x);
            }
            if !y.is_visible() {
                place.min.y = min.y.max(holder.min.y);
                place.max.y = max.y.min(holder.max.y);
            }
            let cut_x = (max.x - min.x) - (place.max.x - place.min.x) > TOLERANCE;
            let cut_y = (max.y - min.y) - (place.max.y - place.min.y) > TOLERANCE;
            is_cut |= cut_x && x != OverflowAxis::Scroll || cut_y && y != OverflowAxis::Scroll;
            // Nothing is left of it: what is further up cuts nothing more.
            if place.min.x >= place.max.x || place.min.y >= place.max.y {
                return is_cut.then_some((Rect::from_corners(min, min), true));
            }
        }
        Some((place, is_cut))
    }

    fn place(&self, entity: Entity) -> Option<Rect> {
        let (_, _, node, at, ..) = self.nodes.get(entity).ok()?;
        let place = Rect::from_center_size(at.translation, node.size());
        (!place.is_empty()).then_some(place)
    }

    /// Those `entity` is in, the nearest first.
    fn above(&self, entity: Entity) -> impl Iterator<Item = Entity> {
        let parent = |of: Entity| self.parents.get(of).ok().map(ChildOf::parent);
        std::iter::successors(parent(entity), move |&above| parent(above))
    }

    /// The node the layer of `entity` begins at.
    fn layer(&self, entity: Entity) -> Entity {
        let begins = |node: Entity| {
            self.layers.get(node).is_ok_and(|(local, global)| {
                global.is_some() || local.is_some_and(|index| index.0 != 0)
            })
        };
        let mut last = entity;
        for above in self.above(entity) {
            if begins(last) {
                break;
            }
            last = above;
        }
        last
    }
}

#[cfg(test)]
mod tests;
