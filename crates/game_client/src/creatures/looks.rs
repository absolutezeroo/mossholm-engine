//! What the packs say of how creatures look ([`Looks`], ADR 0096): read before the first frame,
//! then on a task when asked (F3+A, [`ReadAgain`]) and when a world is entered, from its packs alone
//! ([`WorldPacks`]). When a file does not hold, everything stays as it was and the log says why.

use std::path::Path;

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};
use game_content::creature_looks::{CreatureLook, CreatureLooks};

use crate::content::ContentDir;
use crate::content::load_creature_looks;
use crate::creatures::Creature;
use crate::skies::looks::{ReadAgain, WorldPacks};

/// The looks, by the name of the creature.
#[derive(Resource, Default)]
pub(crate) struct Looks(pub CreatureLooks);

impl Looks {
    /// The look that `creature` is drawn by: that of what is seen of it, where the look of its kind names one, else that of
    /// its kind.
    pub fn of(&self, creature: &Creature) -> Option<&CreatureLook> {
        self.0.get(self.name_of(creature)).map(|look| &**look)
    }

    /// The name of the same: the kind's own when it has none.
    pub fn name_of<'a>(&'a self, creature: &'a Creature) -> &'a str {
        let kind = creature.kind.as_str();
        let own = self.0.get(kind).zip(creature.shows.as_ref());
        let shown = own.and_then(|(look, what)| look.shown.get(what.as_str()));
        shown
            .filter(|name| self.0.contains_key(*name))
            .map_or(kind, String::as_str)
    }
}

/// The files being read again.
#[derive(Resource, Default)]
pub(crate) struct Reading(Option<Task<anyhow::Result<CreatureLooks>>>);

/// Gives the app the looks of the packs of `content`, before its first frame.
pub(crate) fn install(app: &mut App, content: &Path) {
    match load_creature_looks(content, None) {
        Ok(read) => {
            app.insert_resource(Looks(read));
        }
        Err(error) => error!("creatures have no look: {error:#}"),
    }
}

pub(crate) fn ask_again(
    mut asks: MessageReader<'_, '_, ReadAgain>,
    content: Option<Res<'_, ContentDir>>,
    packs: Res<'_, WorldPacks>,
    mut reading: ResMut<'_, Reading>,
) {
    let entered = packs.is_changed() && packs.0.is_some();
    let asked = asks.read().count() > 0;
    let Some(content) = content.filter(|_| asked || entered) else {
        return;
    };
    let (folder, packs) = (content.0.clone(), packs.0.clone());
    // What was being read, for the world before perhaps, is dropped.
    reading.0 =
        Some(IoTaskPool::get().spawn(async move { load_creature_looks(&folder, packs.as_ref()) }));
}

pub(super) fn take_again(mut reading: ResMut<'_, Reading>, mut looks: ResMut<'_, Looks>) {
    let Some(read) = reading.0.as_mut().and_then(check_ready) else {
        return;
    };
    reading.0 = None;
    match read {
        Ok(read) => {
            info!("the looks of creatures are read again");
            looks.0 = read;
        }
        Err(error) => {
            error!("the looks of creatures are not read again, they stay as they were: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::default_content_dir;

    /// Those of the repository hold, their models with them, and each creature of its packs has one.
    #[test]
    fn the_shipped_looks_are_read() {
        let looks = load_creature_looks(&default_content_dir(), None).unwrap();
        for (file, _) in game_content::test_support::GAME_CREATURE_FILES.iter() {
            let name = format!("mossholm_survival:{}", file.trim_end_matches(".ron"));
            assert!(looks.contains_key(&name), "{name}");
        }
    }
    /// The repository's own pack of creatures gives one of the game's what it does more a clip and a sound, the clip from a
    /// model of its own; without that pack, the look is as the game has it.
    #[test]
    fn the_example_pack_changes_the_look_of_a_creature_of_the_game() {
        let read = |packs: &[&str]| {
            let packs = packs.iter().map(|pack| (*pack).to_owned()).collect();
            load_creature_looks(&default_content_dir(), Some(&packs)).unwrap()
        };
        let plain = read(&["mossholm", "mossholm_survival"]);
        let changed = read(&["mossholm", "mossholm_survival", "examples_creatures"]);
        let model = "examples_creatures/assets/models/creatures/pack_donkey.glb";
        for name in ["mossholm_survival:donkey", "mossholm_survival:donkey_foal"] {
            let (was, is) = (&plain[name], &changed[name]);
            assert!(!was.acts.contains_key("wonder") && !was.calls.contains_key("greet"));
            assert_eq!(is.acts["wonder"].model.as_deref(), Some(model), "{name}");
            assert!(!was.fidgets.contains_key("looks_back"), "{name}");
            assert_eq!(
                is.fidgets["looks_back"].model.as_deref(),
                Some(model),
                "{name}"
            );
            assert_eq!(is.fidgets.len(), was.fidgets.len() + 1, "{name}");
            assert_eq!(is.calls["greet"].len(), 1, "{name}");
            assert_eq!((&was.model, &was.coats), (&is.model, &is.coats), "{name}");
            assert!(is.acts.contains_key("clod"), "{name}");
            assert_eq!(is.acts.len(), was.acts.len() + 2, "{name}");
        }
        let cow = "mossholm_survival:cow";
        assert_eq!(plain[cow], changed[cow]);
    }
}
