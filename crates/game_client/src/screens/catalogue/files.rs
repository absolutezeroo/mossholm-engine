//! The tabs of the packs ([`CatalogueTabs`], ADR 0099): read before the first frame, then on a task when asked (F3+A,
//! [`ReadAgain`]) and when a world is entered, from its packs alone ([`WorldPacks`]). When a file does not hold,
//! everything stays as it was and the log says why; without any tab, all the items are in one.

use std::path::Path;

use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{IoTaskPool, Task};
use game_content::catalogue::Catalogue;

use crate::content::ContentDir;
use crate::content::load_catalogue;
use crate::skies::looks::{ReadAgain, WorldPacks};

#[derive(Resource, Default, Debug)]
pub(crate) struct CatalogueTabs(pub(crate) Catalogue);

/// The files being read again.
#[derive(Resource, Default)]
pub(crate) struct Reading(Option<Task<anyhow::Result<Catalogue>>>);

/// Gives the app the tabs of the packs of `content`, before its first frame.
pub(crate) fn install(app: &mut App, content: &Path) {
    match load_catalogue(content, None) {
        Ok(read) => {
            app.insert_resource(CatalogueTabs(read));
        }
        Err(error) => error!("the catalogue has no tabs: {error:#}"),
    }
}

pub(crate) fn ask_again(
    mut asks: MessageReader<'_, '_, ReadAgain>,
    content: Option<Res<'_, ContentDir>>,
    packs: Option<Res<'_, WorldPacks>>,
    mut reading: ResMut<'_, Reading>,
) {
    let packs_changed = packs.as_ref().is_some_and(DetectChanges::is_changed);
    let packs = packs.and_then(|packs| packs.0.clone());
    let asked = asks.read().count() > 0;
    let Some(content) = content.filter(|_| asked || (packs_changed && packs.is_some())) else {
        return;
    };
    let folder = content.0.clone();
    // What was being read, for the world before perhaps, is dropped.
    reading.0 =
        Some(IoTaskPool::get().spawn(async move { load_catalogue(&folder, packs.as_ref()) }));
}

pub(crate) fn take_again(mut reading: ResMut<'_, Reading>, mut tabs: ResMut<'_, CatalogueTabs>) {
    let Some(read) = reading.0.as_mut().and_then(check_ready) else {
        return;
    };
    reading.0 = None;
    match read {
        Ok(read) => {
            info!("the tabs of the catalogue are read again");
            tabs.0 = read;
        }
        Err(error) => error!(
            "the tabs of the catalogue are not read again, they stay as they were: {error:#}"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::default_content_dir;

    /// Those of the repository hold, and each of their lines names an item.
    #[test]
    fn the_shipped_tabs_are_read() {
        let tabs = load_catalogue(&default_content_dir(), None).unwrap();
        let items = game_content::test_support::shipped().items;
        assert_eq!(tabs.idle(&items), Vec::<&str>::new());
        let shown = tabs.shown(&items);
        assert!(shown.len() > 3, "{}", shown.len());
        // Every shipped item was given a tab, or hidden on purpose.
        let rest: Vec<&str> = (shown.iter().filter(|tab| tab.is_rest()))
            .flat_map(|tab| &tab.items)
            .filter_map(|&item| Some(items.get(item)?.name.as_str()))
            .collect();
        assert_eq!(rest, Vec::<&str>::new());
    }
}
