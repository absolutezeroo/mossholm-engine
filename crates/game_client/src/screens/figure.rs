//! Where a look draws the player's own character (`Figure`): what way it is turned, and the drag that turns
//! it. `character::portrait` draws it: this module knows nothing of characters.

use bevy::picking::events::PointerDrag;
use bevy::picking::pointer::PointerButton;
use bevy::prelude::*;

/// How far a drag turns it, in radians for each of the window's pixels: half a turn in 360.
const TURN: f32 = std::f32::consts::PI / 360.0;

/// A node the player's character is drawn in.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub(crate) struct Figure {
    /// In radians: 0 faces the player, more turns it to the right of the screen.
    pub turn: f32,
}

impl Figure {
    /// `degrees` as a look says.
    pub(super) fn turned(degrees: i16) -> Self {
        Self {
            turn: f32::from(degrees).to_radians(),
        }
    }
}

/// A drag with the primary button turns the character with the pointer.
pub(super) fn drag(dragged: On<'_, '_, PointerDrag>, mut figures: Query<'_, '_, &mut Figure>) {
    if dragged.button != PointerButton::Primary {
        return;
    }
    if let Ok(mut figure) = figures.get_mut(dragged.entity) {
        let turn = figure.turn + dragged.delta.x * TURN;
        figure.turn = turn.rem_euclid(std::f32::consts::TAU);
    }
}

#[cfg(test)]
mod tests;
