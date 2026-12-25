//! The look this player declares (ADR 0043 amendment of 2026-12-21): sent by names as
//! `ClientIntent::SetAppearance` when its player appears (every connection: nothing is stored on
//! the server) and whenever it changes. The server resolves it against its own content and
//! replicates the result to everyone as `game_net::PlayerAppearance`, which
//! `character::looks` draws. The client decides nothing: the declaration is a wish the server
//! may resolve to its defaults, and it applies at most one change per cooldown, the latest.

use bevy::prelude::*;
use game_net::IntentChannel;
use game_protocol::{Appearance, ClientIntent};
use lightyear::prelude::{Connected, MessageSender};

use crate::player::control::LocalPlayer;

pub fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        send_appearance
            .in_set(crate::schedule::ClientSet::Send)
            .after(super::far_view::send_far_view),
    );
}

/// The look this client declares: the game's defaults with the player's `appearance`
/// settings over them (`character::looks` keeps it; a test client inserts one itself). Today's
/// stand-in for an account's profile: the account service will be the source later.
#[derive(Resource, Clone, PartialEq, Eq, Debug)]
pub struct DeclaredAppearance(pub Appearance);

/// Sends the declared look when the local player appears (the server keeps nothing between
/// connections) and when it changes while the player exists. One message per change.
pub(super) fn send_appearance(
    declared: Option<Res<'_, DeclaredAppearance>>,
    appeared: Query<'_, '_, (), Added<LocalPlayer>>,
    players: Query<'_, '_, (), With<LocalPlayer>>,
    mut clients: Query<'_, '_, &mut MessageSender<ClientIntent>, With<Connected>>,
) {
    let Some(declared) = declared else {
        return;
    };
    if players.is_empty() || (appeared.is_empty() && !declared.is_changed()) {
        return;
    }
    for mut sender in &mut clients {
        sender.send::<IntentChannel>(ClientIntent::SetAppearance(declared.0.clone()));
        debug!("look declared");
    }
}
