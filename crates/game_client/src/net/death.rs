//! Tells the server that a dead player wants to come back ([`AskComeBack`], from the death screen).

use bevy::prelude::*;
use game_net::IntentChannel;
use game_protocol::ClientIntent;
use lightyear::prelude::{Connected, MessageSender};

/// Asks the server to put the player, dead, back in the world.
#[derive(Message, Clone, Copy, PartialEq, Eq, Debug)]
pub struct AskComeBack;

pub fn plugin(app: &mut App) {
    app.add_message::<AskComeBack>().add_systems(
        Update,
        ask_come_back
            .in_set(crate::schedule::ClientSet::Send)
            .after(super::emotes::send_emotes),
    );
}

/// Once a frame at most.
fn ask_come_back(
    mut asks: MessageReader<'_, '_, AskComeBack>,
    mut clients: Query<'_, '_, &mut MessageSender<ClientIntent>, With<Connected>>,
) {
    if asks.is_empty() {
        return;
    }
    asks.clear();
    for mut sender in &mut clients {
        sender.send::<IntentChannel>(ClientIntent::ComeBack);
    }
}
