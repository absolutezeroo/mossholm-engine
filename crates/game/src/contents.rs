//! The packs this player has: what a world can be made of, for the menu, and the content of each
//! set of packs a world plays with (ADR 0072), loaded when a world first needs it and kept.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use game_client::{AddOnChoice, GameChoice, InstalledGames};
use game_content::{PackChoice, PackManifest};
use game_server::PackWorldgen;
use game_voxel::BlockRegistry;

/// The content's registry and the packs' rules and generator settings
/// ([`game_server::load_content`]).
pub type Content = (BlockRegistry, PackWorldgen);

/// The content folder, each set of packs read from it once: a pack changed while the game runs
/// is read at its next start, as its looks are. Cloning shares what was loaded.
#[derive(Clone)]
pub struct Contents {
    dir: Arc<PathBuf>,
    loaded: Arc<Mutex<BTreeMap<PackChoice, Arc<Content>>>>,
}

impl Contents {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir: Arc::new(dir),
            loaded: Arc::default(),
        }
    }

    /// The content of `choice`. Reads files the first time: never on the client's main thread
    /// once its window is open. A failure is not kept: the next call tries again.
    pub fn of(&self, choice: &PackChoice) -> anyhow::Result<Arc<Content>> {
        // Held while loading: whoever asks for the same packs meanwhile gets them loaded once.
        let mut loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(content) = loaded.get(choice) {
            return Ok(Arc::clone(content));
        }
        let content = Arc::new(game_server::load_content(&self.dir, choice)?);
        loaded.insert(choice.clone(), Arc::clone(&content));
        Ok(content)
    }
}

/// The games of `manifests` with the packs each can be given, for the New world form: `first`
/// (the game the settings ask for), then the others by title.
pub fn installed_games(manifests: &[PackManifest], first: Option<&str>) -> InstalledGames {
    let mut games: Vec<GameChoice> = manifests
        .iter()
        .filter(|manifest| manifest.game)
        .map(|game| GameChoice {
            id: game.id.clone(),
            title: game.display_name(),
            add_ons: game_content::add_ons_of(manifests, &game.id)
                .into_iter()
                .map(|pack| AddOnChoice {
                    id: pack.id.clone(),
                    title: pack.display_name(),
                })
                .collect(),
        })
        .collect();
    games.sort_by_key(|game| (Some(game.id.as_str()) != first, game.title.clone()));
    InstalledGames(games)
}

/// The packs of `manifests` no world can have, each with why: no game loads them and the form
/// never offers them. Said once in the log, or their author would look for them in vain.
pub fn never_offered(manifests: &[PackManifest]) -> Vec<(String, String)> {
    let games: Vec<&PackManifest> = manifests.iter().filter(|pack| pack.game).collect();
    let mut reachable = BTreeSet::new();
    for game in &games {
        reachable.extend(game_content::pack_set(manifests, [game.id.as_str()]));
        let add_ons = game_content::add_ons_of(manifests, &game.id);
        reachable.extend(add_ons.into_iter().map(|pack| pack.id.clone()));
    }
    games.first().map_or_else(Vec::new, |game| {
        game_content::packs_left_out(manifests, &game.id, &reachable)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(id: &str, game: bool, depends: &[&str]) -> PackManifest {
        let depends: String = std::iter::once(&game_content::ENGINE_PACK_ID)
            .chain(depends)
            .map(|dep| format!(r#"(id: "{dep}", version: "*"), "#))
            .collect();
        game_content::parse_manifest(&format!(
            r#"(id: "{id}", version: "1.0.0", api_version: 1, game: {game}, depends: [{depends}])"#
        ))
        .unwrap()
    }

    fn folder() -> [PackManifest; 6] {
        [
            game_content::parse_manifest(r#"(id: "mossholm", version: "1.0.0", api_version: 1)"#)
                .unwrap(),
            pack("survival", true, &[]),
            pack("creative", true, &[]),
            pack("lamps", false, &["survival"]),
            pack("easel_set", false, &["creative"]),
            pack("broken", false, &["nowhere"]),
        ]
    }

    #[test]
    fn each_game_is_offered_with_the_packs_that_fit_it() {
        let offered = |first| -> Vec<(String, Vec<String>)> {
            installed_games(&folder(), first)
                .0
                .into_iter()
                .map(|game| {
                    let titles = game.add_ons.into_iter().map(|pack| pack.title).collect();
                    (game.title, titles)
                })
                .collect()
        };
        let creative = ("Creative".to_owned(), vec!["Easel set".to_owned()]);
        let survival = ("Survival".to_owned(), vec!["Lamps".to_owned()]);
        assert_eq!(offered(None), [creative.clone(), survival.clone()]);
        assert_eq!(offered(Some("survival")), [survival, creative]);
    }

    #[test]
    fn a_pack_no_world_can_have_is_named_with_why() {
        let told = never_offered(&folder());
        assert_eq!(told.len(), 1, "{told:?}");
        assert_eq!(told[0].0, "broken");
        assert!(told[0].1.contains("nowhere"), "{told:?}");
    }

    /// Each set of packs is read once; one that does not load is tried again.
    #[test]
    fn a_set_of_packs_is_loaded_once() {
        let contents = Contents::new(PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../content"
        )));
        let first = contents.of(&PackChoice::default()).unwrap();
        let again = contents.of(&PackChoice::default()).unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        let absent = PackChoice {
            game: Some("absent".to_owned()),
            ..PackChoice::default()
        };
        assert!(contents.of(&absent).is_err());
        assert!(contents.of(&absent).is_err());
    }
}
