//! The size the player chose for what is over the game ([`Arrangement`]), given to its look: each is drawn again with it, so
//! that its words are as sharp as at the size they were made for.

use bevy::prelude::*;

use super::again::draw_again;
use super::{Huds, MenuLook, Menus};
use crate::schedule::ClientSet;
use crate::ui::places::own::Arrangement;

/// Gives each look its size, when the player changes one or the looks are read again.
fn give(
    arrangement: Res<'_, Arrangement>,
    mut menus: ResMut<'_, Menus>,
    mut huds: ResMut<'_, Huds>,
    mut commands: Commands<'_, '_>,
) {
    if !(arrangement.is_changed() || menus.is_changed() || huds.is_changed()) {
        return;
    }
    let scale = |look: &MenuLook| {
        if look.shares_room() {
            arrangement.of(&look.id).scale()
        } else {
            1.0
        }
    };
    // Looked at first: to write one is to have all of them drawn again.
    let of_menus = menus.0.values().any(|look| look.scale != scale(look));
    let of_huds = huds.0.iter().any(|look| look.scale != scale(look));
    if !(of_menus || of_huds) {
        return;
    }
    if of_menus {
        for look in menus.0.values_mut() {
            look.scale = scale(look);
        }
    }
    if of_huds {
        for look in &mut huds.0 {
            look.scale = scale(look);
        }
    }
    commands.queue(draw_again);
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<Arrangement>()
        .init_resource::<Menus>()
        .init_resource::<Huds>()
        .add_systems(Update, give.in_set(ClientSet::Controls));
}

#[cfg(test)]
mod tests;
