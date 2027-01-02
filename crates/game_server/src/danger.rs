//! How dangerous this world is (ADR 0108): one of the files of `rules/dangers/` of its packs, which an operator changes (`/danger`).
//! Kept by name in the world's database, not in `world.ron`, which is written once. What it changes is asked where it
//! happens: how often what is dangerous comes (`crate::creatures`), and how hard creatures strike players.

use bevy::prelude::*;
use game_content::dangers::{DangerRules, PackDangers};
use game_persistence::{MetaKey, RealmId};

use crate::realm::{begins_as_main, follow};
use crate::schedule::ServerSet;
use crate::world::ChunkSaves;

/// How dangerous the world is, and how it may be.
#[derive(Component, Clone, PartialEq, Eq, Debug, Default)]
pub struct WorldDanger {
    dangers: PackDangers,
    /// What somebody chose, which no pack may have any more.
    chosen: Option<String>,
}

impl WorldDanger {
    /// That of a world that `stored` a name, or none, with these `dangers`.
    pub(crate) fn opened(dangers: PackDangers, stored: Option<String>) -> Self {
        Self {
            dangers,
            chosen: stored,
        }
    }

    /// What somebody chose and no pack has any more, if so: the world is as one in which nobody chose, until its pack is back.
    pub(crate) fn gone(&self) -> Option<&str> {
        let chosen = self.chosen.as_deref();
        chosen.filter(|name| self.dangers.get(name).is_none())
    }

    /// Its name, when a pack has one.
    pub(crate) fn name(&self) -> Option<&str> {
        let chosen = self.chosen.as_deref();
        (chosen.filter(|name| self.dangers.get(name).is_some())).or_else(|| self.dangers.first())
    }

    pub(crate) fn rules(&self) -> DangerRules {
        let named = self.name().and_then(|name| self.dangers.get(name));
        named.copied().unwrap_or(DangerRules::PLAIN)
    }

    pub(crate) fn all(&self) -> &PackDangers {
        &self.dangers
    }

    /// The same but `name`, one of [`Self::all`], for a realm that says so.
    pub(crate) fn named(&self, name: String) -> Self {
        Self::opened(self.dangers.clone(), Some(name))
    }

    /// It is `name`, one of [`Self::all`], in `realm`, whose this is, from now on, saved with this tick. Nothing changes (`false`)
    /// while the world cannot be saved.
    #[must_use]
    pub(crate) fn change(&mut self, name: &str, realm: RealmId, saves: &mut ChunkSaves) -> bool {
        let kept = saves.record_meta(realm, MetaKey::Danger, name.to_owned());
        if kept {
            self.chosen = Some(name.to_owned());
        }
        kept
    }
}

pub(crate) fn plugin(app: &mut App) {
    begins_as_main::<WorldDanger>(app.world_mut());
    app.add_systems(
        Update,
        // After the commands of the tick.
        follow::<WorldDanger>
            .in_set(ServerSet::Send)
            .run_if(crate::schedule::running),
    );
}

/// `amount` thousandths, at `percent` of it.
pub(crate) fn part(amount: i32, percent: u16) -> i32 {
    let part = i64::from(amount) * i64::from(percent) / 100;
    i32::try_from(part).unwrap_or(i32::MAX)
}

#[cfg(test)]
pub(crate) mod tests {
    use game_content::dangers::{DangerSource, load_dangers};
    use game_content::test_support::{GAME_DANGER_FILES, GAME_DIR, GAME_PACK_ID, shipped};

    use super::*;

    /// Those of the game.
    pub(crate) fn dangers() -> PackDangers {
        let loaded = shipped();
        let source = DangerSource {
            dir: GAME_DIR,
            manifest: loaded.manifest(GAME_PACK_ID).unwrap(),
            files: &GAME_DANGER_FILES,
        };
        load_dangers(&[source]).unwrap()
    }

    /// A name that no pack has any more changes nothing, and is not forgotten.
    #[test]
    fn a_danger_that_is_gone_is_as_none_chosen() {
        let chosen = |name: Option<&str>| WorldDanger::opened(dangers(), name.map(str::to_owned));
        let usual = chosen(None);
        assert_eq!(usual.name(), Some("mossholm_survival:normal"));
        assert_eq!(usual.gone(), None);
        let calm = chosen(Some("mossholm_survival:calm"));
        assert_eq!((calm.rules().comes, calm.gone()), (0, None));
        let gone = chosen(Some("some_mod:grim"));
        assert_eq!(gone.gone(), Some("some_mod:grim"));
        assert_eq!((gone.name(), gone.rules()), (usual.name(), usual.rules()));
        // A world whose packs have none.
        let none = WorldDanger::default();
        assert_eq!((none.name(), none.rules()), (None, DangerRules::PLAIN));
    }

    #[test]
    fn a_part_is_of_what_it_was() {
        assert_eq!(
            [0, 50, 100, 400].map(|percent| part(3000, percent)),
            [0, 1500, 3000, 12_000]
        );
        assert_eq!(part(i32::MAX, 400), i32::MAX);
    }
}
