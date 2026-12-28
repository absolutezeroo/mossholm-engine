//! The colour over the slot of a screen that is under the pointer (`SlotLook::hover`): a slot of the player's or of a
//! container, of a grid, what a grid makes, a recipe, an item of the catalogue, a tab, empty or not.
//!
//! It is a node of its own, there only while the pointer is on the slot: over the picture of what the slot holds and under
//! its count (over all of a recipe, which may be veiled), inside the border, which keeps saying what is picked. The pointer goes through it. Bevy writes [`Hovered`]
//! anew only as the pointer comes or goes, and this answers that alone: a slot that stays as it is costs nothing.

use bevy::picking::hover::Hovered;
use bevy::prelude::*;

use super::book::RecipeNode;
use super::view::{SlotStyle, covering};
use crate::ui::look::colour;

/// Over the picture of a stack (`slots::PICTURE`), under its count and its bar, whichever is drawn last.
const HOVER: ZIndex = ZIndex(-1);
/// Over all that a recipe shows: the veil of one that lacks something, which covers its count too, would hide the colour.
const OVER_VEIL: ZIndex = ZIndex(1);

/// The colour over a slot.
#[derive(Component, Debug)]
pub(super) struct Highlight;

pub(super) fn highlight(
    hovered: On<'_, '_, Insert<Hovered>>,
    slots: Query<'_, '_, (&Hovered, &SlotStyle, Has<RecipeNode>, Option<&Children>)>,
    drawn: Query<'_, '_, (), With<Highlight>>,
    mut commands: Commands<'_, '_>,
) {
    let Ok((over, SlotStyle(style), is_recipe, children)) = slots.get(hovered.entity) else {
        return;
    };
    let Some(hover) = style.hover.as_deref() else {
        return;
    };
    let mut inside = children.into_iter().flatten().copied();
    let there = inside.find(|&child| drawn.contains(child));
    match (over.get(), there) {
        (true, None) => {
            commands.entity(hovered.entity).with_child((
                Highlight,
                Pickable::IGNORE,
                covering(),
                if is_recipe { OVER_VEIL } else { HOVER },
                BackgroundColor(colour(Some(hover), Color::NONE)),
            ));
        }
        (false, Some(there)) => commands.entity(there).try_despawn(),
        _ => {}
    }
}

#[cfg(test)]
mod tests;
