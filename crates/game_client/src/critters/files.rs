//! What the packs say of critters ([`Kinds`], ADR 0103): read before the first frame, then on a task when asked
//! (F3+R, [`ReadAgain`]) and when a world is entered, from its packs alone ([`WorldPacks`]). When a file does not
//! hold, everything stays as it was and the log says why.

use std::path::Path;

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};
use game_content::critters::CritterKinds;

use crate::content::{ContentDir, load_critters};
use crate::skies::looks::{ReadAgain, WorldPacks};

/// The kinds, by name.
#[derive(Resource, Default)]
pub(crate) struct Kinds(pub CritterKinds);

/// The files being read again.
#[derive(Resource, Default)]
pub(crate) struct Reading(Option<Task<anyhow::Result<CritterKinds>>>);

/// Gives the app the critters of the packs of `content`, before its first frame.
pub(crate) fn install(app: &mut App, content: &Path) {
    match load_critters(content, None) {
        Ok(read) => {
            app.insert_resource(Kinds(read));
        }
        Err(error) => error!("there are no critters: {error:#}"),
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
        Some(IoTaskPool::get().spawn(async move { load_critters(&folder, packs.as_ref()) }));
}

pub(super) fn take_again(mut reading: ResMut<'_, Reading>, mut kinds: ResMut<'_, Kinds>) {
    let Some(read) = reading.0.as_mut().and_then(check_ready) else {
        return;
    };
    reading.0 = None;
    match read {
        Ok(read) => {
            info!("the critters are read again");
            kinds.0 = read;
        }
        Err(error) => {
            error!("the critters are not read again, they stay as they were: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{default_content_dir, load_creature_looks};

    /// Those of the repository hold, and what each plays is in its look.
    #[test]
    fn the_shipped_ones_are_read() {
        use game_content::animations::BodySlot;
        let content = default_content_dir();
        let kinds = load_critters(&content, None).unwrap();
        let looks = load_creature_looks(&content, None).unwrap();
        assert!(!kinds.is_empty());
        for (name, kind) in &kinds {
            let look = &looks[&kind.look];
            assert!(look.plays.contains_key(&BodySlot::Idle), "{name}");
            let flies = look.plays.contains_key(&BodySlot::Fly);
            assert_eq!(kind.flies.is_some(), flies, "{name}");
            let crawls = look.acts.contains_key(game_content::critters::CRAWL);
            assert_eq!(kind.crawls.is_some(), crawls, "{name}");
        }
    }
}
