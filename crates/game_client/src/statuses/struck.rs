//! The moment a harm strikes a player ([`Struck`]): the server tells which was the last and counts them
//! ([`PlayerHurt`]), so another count is one more.

use bevy::prelude::*;
use game_net::PlayerHurt;
use game_protocol::ContentName;

use crate::net::players::smoothing::OtherPlayer;

/// On a player: the last harm this client saw strike it.
#[derive(Component, Debug)]
pub(crate) struct Struck {
    /// As the server counts them.
    times: u8,
    by: Option<ContentName>,
    /// How many seconds ago.
    ago: f32,
}

impl Struck {
    /// The harm that strikes in this frame.
    pub fn now(&self) -> Option<&str> {
        self.last().and_then(|(by, ago)| (ago <= 0.0).then_some(by))
    }

    /// The last harm, and how many seconds ago it struck.
    pub fn last(&self) -> Option<(&str, f32)> {
        self.by.as_ref().map(|by| (by.as_str(), self.ago))
    }
}

/// Another player is struck when it is drawn so, a little in the past like all it does. What struck one
/// before this client saw it is over.
pub(crate) fn notice(
    time: Res<'_, Time>,
    mut players: Query<
        '_,
        '_,
        (
            Entity,
            &PlayerHurt,
            Option<&OtherPlayer>,
            Option<&mut Struck>,
        ),
    >,
    mut commands: Commands<'_, '_>,
) {
    for (player, hurt, other, struck) in &mut players {
        let Some(hurt) = other.map_or(Some(hurt), OtherPlayer::hurt) else {
            continue;
        };
        let Some(mut struck) = struck else {
            commands.entity(player).try_insert(Struck {
                times: hurt.times,
                by: None,
                ago: 0.0,
            });
            continue;
        };
        if struck.times != hurt.times {
            *struck = Struck {
                times: hurt.times,
                by: hurt.by.clone(),
                ago: 0.0,
            };
        } else if struck.by.is_some() {
            // Never 0 again, whatever the frame took.
            struck.ago += time.delta_secs().max(f32::MIN_POSITIVE);
        }
    }
}
