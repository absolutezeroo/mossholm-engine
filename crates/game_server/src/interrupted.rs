//! What a player is at, and that ends at once when it is put in another mode or in another realm: what it mines, consumes
//! or draws, what the others see it do, the screen it has open. What lay in a grid is not of it: whoever has the
//! inventories gives it back first (`inventory::GridsBack`).

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_net::{Act, PlayerAction};
use lightyear::prelude::ControlledBy;

use crate::consuming::Consuming;
use crate::drawing::Drawing;
use crate::edit::EditLimiter;
use crate::screens::ScreenSession;

/// What a player may be at.
type At = (
    Option<&'static mut Consuming>,
    Option<&'static mut Drawing>,
    Option<&'static mut PlayerAction>,
    Option<&'static ControlledBy>,
);

/// Ends what players are at.
#[derive(SystemParam)]
pub(crate) struct Interrupts<'w, 's> {
    players: Query<'w, 's, At>,
    limiters: Query<'w, 's, &'static mut EditLimiter>,
}

impl Interrupts<'_, '_> {
    /// `player`, whose open `screen` this is, is at nothing any more: a system that holds the screens lends it.
    pub(crate) fn interrupt(&mut self, player: Entity, screen: Option<Mut<'_, ScreenSession>>) {
        if let Some(mut screen) = screen {
            screen.dismiss();
            screen.set_opening(None);
        }
        let Ok((consuming, drawing, action, owner)) = self.players.get_mut(player) else {
            return;
        };
        if let Some(mut consuming) = consuming {
            consuming.cut_short();
        }
        if let Some(mut drawing) = drawing {
            drawing.cut_short();
        }
        // Mining, consuming or drawing: all are over.
        if let Some(mut action) = action
            && action.act != Act::Nothing
        {
            action.act = Act::Nothing;
        }
        if let Some(owner) = owner
            && let Ok(mut limiter) = self.limiters.get_mut(owner.owner)
        {
            limiter.stop_mining();
        }
    }
}
