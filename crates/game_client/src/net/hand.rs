//! What this client's player holds, said to the server for the others to see (`ClientIntent::Hold`,
//! ADR 0074): when the player appears, and when it changes. The server believes it for the looks
//! alone, until the inventory rules the hand.

use bevy::prelude::*;
use game_net::IntentChannel;
use game_protocol::ClientIntent;
use lightyear::prelude::{Connected, MessageSender};

use crate::player::control::{LocalHand, LocalPlayer};

pub fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        send_hand
            .in_set(crate::schedule::ClientSet::Send)
            .after(super::appearance::send_appearance)
            // One message sender: what is held is told after the actions that may change it.
            .after(super::inventory::send_screen_requests),
    );
}

/// Once for each item: placing a block changes [`LocalHand`] too.
pub(super) fn send_hand(
    hand: Option<Res<'_, LocalHand>>,
    appeared: Query<'_, '_, (), Added<LocalPlayer>>,
    players: Query<'_, '_, (), With<LocalPlayer>>,
    mut clients: Query<'_, '_, &mut MessageSender<ClientIntent>, With<Connected>>,
    mut said: Local<'_, Option<game_voxel::ItemTypeId>>,
) {
    let Some(hand) = hand.filter(|_| !players.is_empty()) else {
        return;
    };
    // The server knows a player that just appeared holds nothing.
    if !appeared.is_empty() {
        *said = None;
    }
    if *said == hand.item {
        return;
    }
    for mut sender in &mut clients {
        sender.send::<IntentChannel>(ClientIntent::Hold { item: hand.item });
        *said = hand.item;
    }
}
