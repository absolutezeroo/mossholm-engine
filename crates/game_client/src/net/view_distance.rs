//! The view distance request (ADR 0014, amendment of 2026-12-10): the client asks for the
//! radius of [`ViewDistance`] once connected and whenever the setting changes
//! (`ClientIntent::SetViewDistance`); the server answers with the radius it grants
//! (`WorldToClient::ViewDistance`, read by `world_sync`), at most its own cap. The client
//! never names a chunk (INV-18): it only states a radius around the position the server
//! validates.

use bevy::prelude::*;
use game_net::IntentChannel;
use game_protocol::{ClientIntent, VIEW_DISTANCE_MAX, VIEW_DISTANCE_MIN};
use lightyear::prelude::{Connected, MessageSender};

use crate::settings::ViewDistance;

pub fn plugin(app: &mut App) {
    app.init_resource::<ViewDistance>()
        .init_resource::<GrantedViewDistance>()
        .add_systems(
            Update,
            send_view_distance.in_set(crate::schedule::ClientSet::Send),
        );
}

/// The view distance the server last granted this client, in chunks; `None` until it answers.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct GrantedViewDistance(pub Option<u8>);

/// The radius the client can count on now: the server's answer, or the request until the
/// answer arrives (the server never grants more than asked), within the protocol's range.
pub fn effective_view_distance(requested: ViewDistance, granted: GrantedViewDistance) -> u8 {
    granted
        .0
        .unwrap_or(requested.clamped())
        .clamp(VIEW_DISTANCE_MIN, VIEW_DISTANCE_MAX)
}

/// Sends the request when the connection is established (each time: a reconnection starts
/// with the server's default, so the previous session's answer is forgotten until the new
/// one arrives) and when [`ViewDistance`] changes. One message per change: the server
/// applies at most one per cooldown, the latest one, so a player stepping through the
/// setting is never refused.
pub(super) fn send_view_distance(
    view: Res<'_, ViewDistance>,
    mut granted: ResMut<'_, GrantedViewDistance>,
    mut clients: Query<'_, '_, (&mut MessageSender<ClientIntent>, Ref<'_, Connected>)>,
) {
    for (mut sender, connected) in &mut clients {
        if connected.is_added() {
            granted.set_if_neq(GrantedViewDistance(None));
        }
        if connected.is_added() || view.is_changed() {
            sender.send::<IntentChannel>(ClientIntent::SetViewDistance {
                chunks: view.clamped(),
            });
            debug!(chunks = view.clamped(), "view distance requested");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_wins_over_the_request_once_it_arrives() {
        let asked = ViewDistance::from_clamped(24);
        assert_eq!(
            effective_view_distance(asked, GrantedViewDistance(None)),
            24
        );
        assert_eq!(
            effective_view_distance(asked, GrantedViewDistance(Some(12))),
            12
        );
        // Out of range either way (a broken server or setting): within the protocol's range.
        assert_eq!(
            effective_view_distance(ViewDistance::from_clamped(99), GrantedViewDistance(None)),
            VIEW_DISTANCE_MAX
        );
        assert_eq!(
            effective_view_distance(asked, GrantedViewDistance(Some(0))),
            VIEW_DISTANCE_MIN
        );
    }
}
