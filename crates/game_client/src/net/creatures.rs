//! What the server tells of the creatures near the player (ADR 0095), kept until the frame's `Scene` stage,
//! where `crate::creatures` takes it.

use bevy::prelude::*;
use game_protocol::{CreatureEvent, CreaturesToClient};
use lightyear::prelude::MessageReceiver;

/// The most events that wait: far above what one frame brings.
const MOST_WAITING: usize = 64 * 1024;

/// What happened to creatures since the last frame, in order.
#[derive(Resource, Default, Debug)]
pub struct CreaturesTold(pub Vec<CreatureEvent>);

pub(super) fn plugin(app: &mut App) {
    // Every frame: lightyear drops unread messages in `Last`.
    app.init_resource::<CreaturesTold>()
        .add_systems(Update, receive.in_set(crate::schedule::ClientSet::Receive));
    crate::session::reset_on_leave::<CreaturesTold>(app);
}

fn receive(
    mut links: Query<'_, '_, &mut MessageReceiver<CreaturesToClient>>,
    mut told: ResMut<'_, CreaturesTold>,
) {
    for mut receiver in &mut links {
        for message in receiver.receive() {
            let CreaturesToClient::Events { events } = message;
            // A client that draws nothing takes none of them.
            if told.0.len() < MOST_WAITING {
                told.0.extend_from_slice(events.as_slice());
            }
        }
    }
}
