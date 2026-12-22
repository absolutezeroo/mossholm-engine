//! The far view request (ADR 0046): the client asks for `FarViewSettings::chunks` once
//! connected and whenever that setting changes (`ClientIntent::SetFarView`); the server
//! answers with the far view it grants (`FarToClient::FarView`, applied in order with the tiles
//! by `terrain::far::inbox`) into [`GrantedFarView`]. As for the view distance, the client never
//! names a tile (INV-18): it states a radius around the position the server validates, and the
//! server chooses every tile.

use bevy::prelude::*;
use game_net::IntentChannel;
use game_protocol::ClientIntent;
use lightyear::prelude::{Connected, MessageSender};

use crate::terrain::far::FarViewSettings;

pub fn plugin(app: &mut App) {
    app.init_resource::<FarViewSettings>()
        .init_resource::<GrantedFarView>()
        .add_systems(
            Update,
            send_far_view
                .in_set(crate::schedule::ClientSet::Send)
                // One message sender: the requests go in a fixed order.
                .after(super::view_distance::send_view_distance),
        );
    crate::session::reset_on_leave::<GrantedFarView>(app);
}

/// The far view the server last granted this client, in chunks (0: none); `None` until it
/// answers. The fog and the camera's far plane follow it.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct GrantedFarView(pub Option<u8>);

/// Whether to send the far view request: on a new connection (a reconnection starts without a
/// far view on the server's side) and when the radius asked for differs from the one sent.
pub fn should_request(connected_now: bool, sent: Option<u8>, wanted: u8) -> bool {
    connected_now || sent != Some(wanted)
}

/// Sends the request when the connection is established and when the far view asked for
/// changes, never more (the server applies at most one change per cooldown, the latest).
pub(super) fn send_far_view(
    settings: Res<'_, FarViewSettings>,
    mut granted: ResMut<'_, GrantedFarView>,
    mut sent: Local<'_, Option<u8>>,
    mut clients: Query<'_, '_, (&mut MessageSender<ClientIntent>, Ref<'_, Connected>)>,
) {
    let wanted = settings.requested();
    for (mut sender, connected) in &mut clients {
        if connected.is_added() {
            granted.set_if_neq(GrantedFarView(None));
        }
        if should_request(connected.is_added(), *sent, wanted) {
            sender.send::<IntentChannel>(ClientIntent::SetFarView { chunks: wanted });
            *sent = Some(wanted);
            debug!(chunks = wanted, "far view requested");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sent once at the connection, then only when the radius changes; a new connection sends
    /// it again, whatever was sent before.
    #[test]
    fn the_request_goes_at_connection_and_on_change_only() {
        let mut sent = None;
        let mut sends = Vec::new();
        // (connected this frame, the setting's radius) frame by frame.
        let frames = [
            (true, 128),
            (false, 128),
            (false, 128),
            (false, 64),
            (false, 64),
            (true, 64),
            (false, 0),
            (false, 0),
        ];
        for (frame, (connected_now, wanted)) in frames.into_iter().enumerate() {
            if should_request(connected_now, sent, wanted) {
                sent = Some(wanted);
                sends.push((frame, wanted));
            }
        }
        assert_eq!(sends, [(0, 128), (3, 64), (5, 64), (6, 0)]);
    }

    #[test]
    fn the_request_stays_within_the_protocol() {
        let settings = FarViewSettings {
            chunks: u8::MAX,
            ..FarViewSettings::default()
        };
        assert_eq!(settings.requested(), game_protocol::FAR_VIEW_MAX);
        assert_eq!(FarViewSettings::default().requested(), 128);
    }
}
