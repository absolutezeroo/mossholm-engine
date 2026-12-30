//! `players.tell` (ADR 0050): the lines the scripts have for players, sent to each one's link
//! once the scripts have run. And, for those who may run `/scripts`, which scripts are stopped.

use bevy::prelude::*;
use game_net::WorldChannel;
use game_protocol::{BoundedText, MAX_NOTICE_BYTES, WorldToClient};
use lightyear::prelude::{ControlledBy, MessageSender};

use crate::rights::{Rights, ServerRights};
use crate::roles::SCRIPTS;
use crate::streaming::ChunkStream;

/// Lines one player is told in a tick, past which they are refused.
const MOST_A_TICK: usize = 4;

/// How long those who may do something about it are shown that a script is stopped.
const STOPPED_SECONDS: u8 = 20;

/// The lines to send, by player.
#[derive(Resource, Default)]
pub(super) struct Lines {
    told: Vec<(Entity, BoundedText<MAX_NOTICE_BYTES>, u8)>,
    /// Of each script stopped, for who may run `/scripts`: once a script until a reload.
    stopped: Vec<BoundedText<MAX_NOTICE_BYTES>>,
}

impl Lines {
    /// Has those who may run `/scripts` told that `script` is stopped.
    pub(super) fn stopped(&mut self, script: &str) {
        // A name that leaves no room for the rest is in the log.
        let told = BoundedText::new(&format!(
            "The script {script} is stopped. `/scripts profile {script}` says why, `/scripts reload` starts it again."
        ))
        .or_else(|| BoundedText::new("A script is stopped: the server's log says which and why."));
        self.stopped.extend(told);
    }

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
        let told = self.told.iter().filter(|(to, ..)| *to == player).count();
        if told >= MOST_A_TICK {
            return Err("too many lines for this player in this tick");
        }
        self.told.push((player, text, seconds));
        Ok(())
    }
}

/// Sends what the tick's scripts have to say, but to a link cut off.
pub(super) fn send(
    mut lines: ResMut<'_, Lines>,
    players: Query<'_, '_, &ControlledBy>,
    server: Option<Res<'_, ServerRights>>,
    mut links: Query<
        '_,
        '_,
        (
            &mut MessageSender<WorldToClient>,
            Option<&ChunkStream>,
            Option<&Rights>,
        ),
    >,
) {
    let may = server.and_then(|server| server.capabilities.id(SCRIPTS));
    for text in lines.stopped.drain(..) {
        for (mut sender, stream, rights) in &mut links {
            let reloads = rights
                .zip(may)
                .is_some_and(|(rights, may)| rights.capabilities.contains(may));
            // Only those in game: they have a stream.
            if !reloads || stream.is_none_or(ChunkStream::cut_off) {
                continue;
            }
            let (text, seconds) = (text.clone(), STOPPED_SECONDS);
            sender.send::<WorldChannel>(WorldToClient::Notice { text, seconds });
        }
    }
    for (player, text, seconds) in lines.told.drain(..) {
        let Ok(controlled) = players.get(player) else {
            continue;
        };
        let Ok((mut sender, stream, _)) = links.get_mut(controlled.owner) else {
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

    #[test]
    fn a_stopped_script_is_named_when_there_is_room() {
        let mut lines = Lines::default();
        lines.stopped("ns:test");
        lines.stopped(&"x".repeat(MAX_NOTICE_BYTES));
        let [named, unnamed] = lines.stopped.as_slice() else {
            panic!("{:?}", lines.stopped);
        };
        assert!(named.as_str().contains("The script ns:test is stopped"));
        assert!(unnamed.as_str().contains("the server's log"));
    }
}
