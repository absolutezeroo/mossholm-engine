//! The rules this client's player lives by (ADR 0099): those of the mode the server says it is in, and what its
//! statuses change of its hands (ADR 0086), which the client predicts by and shows.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::modes::ModeRules;
use game_sim::{HandsChange, PlayModes, PlayerMode, Statuses, Tick, hands_of};

use super::consuming::{self, Consuming};
use super::editing::{self, Senders};
use super::mining::Mining;
use super::striking::Striking;
use crate::local_player::LocalPlayer;

/// Reads the rules of this client's player; those of no mode while it has no player.
#[derive(SystemParam)]
pub(crate) struct OwnMode<'w, 's> {
    modes: PlayModes<'w>,
    players: Query<'w, 's, &'static PlayerMode, With<LocalPlayer>>,
    statuses: Query<'w, 's, &'static Statuses, With<LocalPlayer>>,
}

impl OwnMode<'_, '_> {
    pub fn rules(&self) -> &ModeRules {
        self.modes.rules(self.players.single().ok())
    }

    /// What its statuses change of its hands in the tick `now`.
    pub fn hands(&self, now: Tick) -> HandsChange {
        hands_of(self.statuses.single().ok(), now)
    }
}

/// Leaves off what the player was at when its mode changes, as the server does: its next blow, or bite, begins by
/// the new rules.
pub(super) fn begin_again(
    players: Query<'_, '_, &PlayerMode, With<LocalPlayer>>,
    tick: Res<'_, Tick>,
    mut mining: ResMut<'_, Mining>,
    mut consuming: ResMut<'_, Consuming>,
    mut striking: ResMut<'_, Striking>,
    mut senders: Senders<'_, '_>,
    mut last: Local<'_, Option<PlayerMode>>,
) {
    let now = players.single().ok().copied();
    // Compared, not `Changed`: a rollback writes the same mode again.
    if *last == now {
        return;
    }
    *last = now;
    editing::stop_mining(&mut mining, *tick, &mut senders);
    consuming::stop(&mut consuming, *tick, &mut senders);
    striking.let_go();
}
