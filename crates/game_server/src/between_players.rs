//! Whether players may harm one another in this world (ADR 0101): no, unless an operator said so (`/pvp`). Kept by
//! the world's database beside its clock, not by `world.ron`, which is written once: it may change any day. Each
//! client is told, since a press of its break button depends on it: where players harm nobody, one that stands in the
//! way is mined through.

use bevy::prelude::*;
use game_net::WorldChannel;
use game_persistence::{MetaKey, RealmId};
use game_protocol::WorldToClient;
use lightyear::prelude::MessageSender;

use crate::realm::{InRealm, Realms, begins_as_main, follow};
use crate::schedule::{ServerSet, Step};
use crate::streaming::ChunkStream;
use crate::world::ChunkSaves;

/// Whether a player's blows strike the others. Said for good by `/pvp` alone, which saves it.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct PlayersHarmPlayers(pub bool);

const YES: &str = "yes";
const NO: &str = "no";

impl PlayersHarmPlayers {
    /// What the world `stored`, and why that could not be read: then they do not, as in a world nobody asked it of.
    pub(crate) fn opened(stored: Option<&str>) -> (Self, Option<String>) {
        match stored {
            Some(YES) => (Self(true), None),
            None | Some(NO) => (Self(false), None),
            Some(other) => {
                let start: String = other.chars().take(32).collect();
                (Self(false), Some(format!("neither yes nor no: {start:?}")))
            }
        }
    }

    /// So it is in `realm`, whose this is, from now on, saved with this tick. Nothing changes (`false`) while the world cannot be
    /// saved.
    #[must_use]
    pub(crate) fn change(&mut self, harm: bool, realm: RealmId, saves: &mut ChunkSaves) -> bool {
        let text = if harm { YES } else { NO };
        let kept = saves.record_meta(realm, MetaKey::PlayersHarmPlayers, text.to_owned());
        if kept {
            self.0 = harm;
        }
        kept
    }
}

/// What this link was last told, of whatever realm; one without it takes it that they do not.
#[derive(Component)]
pub(crate) struct Told(bool);

pub(crate) fn plugin(app: &mut App) {
    begins_as_main::<PlayersHarmPlayers>(app.world_mut());
    app.add_systems(
        Update,
        // One after the other with the senders of this channel.
        (
            follow::<PlayersHarmPlayers>,
            tell.in_set(Step::TellPlayersHarm).after(Step::TellWeather),
        )
            .chain()
            .in_set(ServerSet::Send)
            .run_if(crate::schedule::running),
    );
}

/// Tells each link in game (it has a chunk stream) that knows otherwise of the realm it is shown, but one cut off
/// ([`ChunkStream::cut_off`]).
pub(crate) fn tell(
    rules: Realms<'_, '_, &'static PlayersHarmPlayers>,
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &ChunkStream,
            &mut MessageSender<WorldToClient>,
            Option<&Told>,
            &InRealm,
        ),
    >,
    mut commands: Commands<'_, '_>,
) {
    for (link, stream, mut sender, told, shown) in &mut links {
        let Some(harm) = rules.get(shown.0) else {
            continue;
        };
        if told.is_some_and(|told| told.0) == harm.0 || stream.cut_off() {
            continue;
        }
        sender.send::<WorldChannel>(WorldToClient::PlayersHarmPlayers(harm.0));
        commands.entity(link).insert(Told(harm.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_world_keeps_what_was_said_and_says_no_by_itself() {
        assert_eq!(
            PlayersHarmPlayers::opened(None),
            (PlayersHarmPlayers(false), None)
        );
        let mut saves = ChunkSaves::default();
        for harm in [true, false] {
            let mut rule = PlayersHarmPlayers(!harm);
            assert!(rule.change(harm, RealmId::MAIN, &mut saves));
            assert_eq!(rule.0, harm);
            let text = if harm { YES } else { NO };
            assert_eq!(PlayersHarmPlayers::opened(Some(text)), (rule, None));
        }
        let (rule, why) = PlayersHarmPlayers::opened(Some("true"));
        assert!(!rule.0 && why.is_some());
    }

    #[test]
    fn nothing_changes_in_a_world_that_cannot_be_saved() {
        let mut saves = ChunkSaves::default();
        saves.halt("a test");
        let mut rule = PlayersHarmPlayers::default();
        assert!(!rule.change(true, RealmId::MAIN, &mut saves));
        assert!(!rule.0);
    }
}
