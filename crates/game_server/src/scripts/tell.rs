//! `players.tell` (ADR 0050): the lines the scripts have for players, sent to each one's link
//! once the scripts have run.

use bevy::prelude::*;
use game_net::WorldChannel;
use game_protocol::{BoundedText, MAX_NOTICE_BYTES, WorldToClient};
use lightyear::prelude::{ControlledBy, MessageSender};

use crate::streaming::ChunkStream;

/// Lines one player is told in a tick, past which they are refused.
const MOST_A_TICK: usize = 4;

/// The lines to send, by player.
#[derive(Resource, Default)]
pub(super) struct Lines(Vec<(Entity, BoundedText<MAX_NOTICE_BYTES>, u8)>);

impl Lines {
    /// Keeps `text` for `player`, shown for `seconds`; why not.
    pub(super) fn tell(
        &mut self,
        player: Entity,
        text: &str,
        seconds: u32,
    ) -> Result<(), &'static str> {
        let text = BoundedText::new(text)
            .filter(|_| !text.is_empty() && !text.chars().any(char::is_control))
            .ok_or("not a line a player may be shown")?;
        let seconds = u8::try_from(seconds)
            .ok()
            .filter(|seconds| (1..=60).contains(seconds))
            .ok_or("a line is shown from 1 to 60 seconds")?;
        let told = self.0.iter().filter(|(to, ..)| *to == player).count();
        if told >= MOST_A_TICK {
            return Err("too many lines for this player in this tick");
        }
        self.0.push((player, text, seconds));
        Ok(())
    }
}

/// Sends what the tick's scripts have to say, but to a link cut off.
pub(super) fn send(
    mut lines: ResMut<'_, Lines>,
    players: Query<'_, '_, &ControlledBy>,
    mut links: Query<'_, '_, (&mut MessageSender<WorldToClient>, Option<&ChunkStream>)>,
) {
    for (player, text, seconds) in lines.0.drain(..) {
        let Ok(controlled) = players.get(player) else {
            continue;
        };
        let Ok((mut sender, stream)) = links.get_mut(controlled.owner) else {
            continue;
        };
        if stream.is_some_and(ChunkStream::cut_off) {
            continue;
        }
        sender.send::<WorldChannel>(WorldToClient::Notice { text, seconds });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_bounded_and_a_player_is_told_so_many_a_tick() {
        let mut lines = Lines::default();
        let player = Entity::PLACEHOLDER;
        for text in ["", "two\nlines", &"x".repeat(MAX_NOTICE_BYTES + 1)] {
            assert!(lines.tell(player, text, 5).is_err(), "{text:?}");
        }
        assert!(lines.tell(player, "hi", 0).is_err());
        assert!(lines.tell(player, "hi", 61).is_err());
        for _ in 0..MOST_A_TICK {
            assert_eq!(lines.tell(player, "hi", 8), Ok(()));
        }
        assert!(lines.tell(player, "hi", 8).is_err());
    }
}
