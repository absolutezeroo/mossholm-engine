//! Sends the emotes this client's player asks for ([`AskEmote`], from the wheel) to the server,
//! and holds those a mod offers it ([`OfferedEmotes`]).

use bevy::prelude::*;
use game_net::IntentChannel;
use game_protocol::{ClientIntent, EmoteName};
use game_sim::Tick;
use lightyear::prelude::{Connected, MessageSender};

/// Asks the server to play an emote, or to play none any more.
#[derive(Message, Clone, PartialEq, Eq, Debug)]
pub struct AskEmote(pub Option<EmoteName>);

/// The emotes a mod offers this player (`WorldToClient::EmotesOffered`); every one without it.
#[derive(Resource, Default)]
pub(crate) struct OfferedEmotes(pub(crate) Option<Vec<EmoteName>>);

pub fn plugin(app: &mut App) {
    app.add_message::<AskEmote>().add_systems(
        Update,
        send_emotes
            .in_set(crate::schedule::ClientSet::Send)
            .after(super::hand::send_hand),
    );
}

/// The last one asked in a frame alone, at the last tick simulated: the server answers one a tick.
pub(super) fn send_emotes(
    mut asks: MessageReader<'_, '_, AskEmote>,
    tick: Option<Res<'_, Tick>>,
    mut clients: Query<'_, '_, &mut MessageSender<ClientIntent>, With<Connected>>,
) {
    let (Some(AskEmote(emote)), Some(tick)) = (asks.read().last(), tick) else {
        return;
    };
    for mut sender in &mut clients {
        sender.send::<IntentChannel>(ClientIntent::Emote {
            tick: tick.0,
            emote: emote.clone(),
        });
    }
}
