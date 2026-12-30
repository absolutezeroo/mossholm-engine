//! The packs this player has: what a world can be made of, for the menu, and the content of each
//! set of packs a world plays with (ADR 0072), loaded when a world first needs it and kept.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use game_client::{AddOnChoice, GameChoice, InstalledGames, ModeChoice};
use game_content::{blocks::PackChoice, modes::ModeRules, pack::PackManifest};
use game_server::PackWorldgen;
use game_voxel::BlockRegistry;

/// The content's registry and the packs' rules and generator settings
/// ([`game_server::load_content`]).
pub type Content = (BlockRegistry, PackWorldgen);

type Loaded = BTreeMap<PackChoice, Arc<Content>>;

/// The content folder, each set of packs read from it once: a pack changed while the game runs
/// is read at its next start, as its looks are, but for its bodies ([`Contents::to_play`]). A set
/// with a pack that is not installed is read each time: the pack may be put back at any moment, as
/// the player is told to. Cloning shares what was loaded.
#[derive(Clone)]
pub struct Contents {
    dir: Arc<PathBuf>,
    loaded: Arc<Mutex<Loaded>>,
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
        self.load(&mut loaded, choice)
    }

    /// [`Self::of`], read now whatever was kept: what blocks are removed for good by is what the
    /// folder holds when the player agrees, not when their world was listed.
    pub fn read_now(&self, choice: &PackChoice) -> anyhow::Result<Arc<Content>> {
        let mut loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        self.load(&mut loaded, choice)
    }

    /// [`Self::of`] for a world about to be played, with its packs' bodies, emotes, creatures, modes, recipes and
    /// what its blocks give as their files are now: an author tries a value without starting the game again
    /// (ADR 0055, ADR 0074, ADR 0092). These alone: nothing the client read at its start depends on them, while it drew the blocks' looks
    /// for the blocks there were then.
    pub fn to_play(&self, choice: &PackChoice) -> anyhow::Result<Arc<Content>> {
        let mut loaded = self.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(kept) = loaded.get(choice).cloned() else {
            return self.load(&mut loaded, choice);
        };
        let (_, fresh) = game_server::load_content(&self.dir, choice)?;
        // A pack taken away since: its blocks are still known here, so is the rest of it.
        let (now, had) = (fresh.content, &kept.1.content);
        // Recipes name items by their numbers: theirs, or none of them.
        let recipes = now.items == had.items;
        // Modes name screens.
        let modes = now.screens == had.screens;
        let same = now.bodies == had.bodies
            && (!recipes || now.recipes == had.recipes)
            && now.emotes == had.emotes
            && now.creatures == had.creatures
            && now.loot == had.loot
            && (!modes || now.modes == had.modes);
        if !fresh.packs.absent.is_empty() || same {
            return Ok(kept);
        }
        let (registry, mut worldgen) = Content::clone(&kept);
        let plays = &mut worldgen.content;
        plays.bodies = now.bodies;
        plays.emotes = now.emotes;
        plays.creatures = now.creatures;
        plays.loot = now.loot;
        if recipes {
            plays.recipes = now.recipes;
        }
        if modes {
            plays.modes = now.modes;
        }
        let content = Arc::new((registry, worldgen));
        loaded.insert(choice.clone(), Arc::clone(&content));
        Ok(content)
    }

    fn load(&self, loaded: &mut Loaded, choice: &PackChoice) -> anyhow::Result<Arc<Content>> {
        loaded.remove(choice);
        let content = Arc::new(game_server::load_content(&self.dir, choice)?);
        if content.1.packs.absent.is_empty() {
            loaded.insert(choice.clone(), Arc::clone(&content));
        }
        Ok(content)
    }
}

/// The games of `manifests` with the packs each can be given, for the New world form: `first`
/// (the game the settings ask for), then the others by title. `modes`: those each pack has
/// ([`game_server::installed_modes`]).
pub fn installed_games(
    manifests: &[PackManifest],
    modes: &BTreeMap<String, Vec<(String, ModeRules)>>,
    first: Option<&str>,
) -> InstalledGames {
    // Those of a pack, and of what is loaded with it.
    let modes_with = |pack: &str| -> Vec<ModeChoice> {
        (game_content::pack::pack_set(manifests, [pack]).iter())
            .filter_map(|pack| modes.get(pack))
            .flatten()
            .map(|(name, rules)| ModeChoice {
                id: name.clone(),
                proposes_cheats: rules.proposes_cheats,
            })
            .collect()
    };
    let mut games: Vec<GameChoice> = manifests
        .iter()
        .filter(|manifest| manifest.game)
        .map(|game| GameChoice {
            id: game.id.clone(),
            title: game.display_name(),
            on_death: game.on_death.unwrap_or_default(),
            modes: modes_with(&game.id),
            first_mode: (game.first_mode.as_ref()).map(|mode| format!("{}:{mode}", game.id)),
            add_ons: game_content::blocks::add_ons_of(manifests, &game.id)
                .into_iter()
                .map(|pack| AddOnChoice {
                    id: pack.id.clone(),
                    title: pack.display_name(),
                    modes: modes_with(&pack.id),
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
        reachable.extend(game_content::pack::pack_set(manifests, [game.id.as_str()]));
        let add_ons = game_content::blocks::add_ons_of(manifests, &game.id);
        reachable.extend(add_ons.into_iter().map(|pack| pack.id.clone()));
    }
    games.first().map_or_else(Vec::new, |game| {
        game_content::blocks::packs_left_out(manifests, &game.id, &reachable)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(id: &str, game: bool, depends: &[&str]) -> PackManifest {
        let depends: String = std::iter::once(&game_content::pack::ENGINE_PACK_ID)
            .chain(depends)
            .map(|dep| format!(r#"(id: "{dep}", version: "*"), "#))
            .collect();
        game_content::pack::parse_manifest(&format!(
            r#"(id: "{id}", version: "1.0.0", api_version: 1, game: {game}, depends: [{depends}])"#
        ))
        .unwrap()
    }

    fn folder() -> [PackManifest; 6] {
        [
            game_content::pack::parse_manifest(
                r#"(id: "mossholm", version: "1.0.0", api_version: 1)"#,
            )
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
            installed_games(&folder(), &BTreeMap::new(), first)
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

    /// A mode comes with the game or with the pack that has it, and a file that cannot be read with neither.
    #[test]
    fn each_pack_is_offered_with_its_modes() {
        let of = |pack: &str, files: &[(&str, &str)]| {
            (pack.to_owned(), game_content::modes::modes_of(pack, files))
        };
        let modes = BTreeMap::from([
            of(
                "survival",
                &[("hard.ron", "()"), ("wrong.ron", "(free: true)")],
            ),
            of("lamps", &[("lit.ron", "(proposes_cheats: true)")]),
        ]);
        let games = installed_games(&folder(), &modes, Some("survival")).0;
        let choice = |id: &str, proposes_cheats| ModeChoice {
            id: id.to_owned(),
            proposes_cheats,
        };
        assert_eq!(games[0].modes, [choice("survival:hard", false)]);
        // With those of the game it is for, which it depends on: the form shows each once.
        assert_eq!(
            games[0].add_ons[0].modes,
            [choice("lamps:lit", true), choice("survival:hard", false)]
        );
        assert!(games[1].modes.is_empty());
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
        // Read again when asked, and kept from then on.
        let now = contents.read_now(&PackChoice::default()).unwrap();
        assert!(!Arc::ptr_eq(&first, &now));
        assert!(Arc::ptr_eq(
            &now,
            &contents.of(&PackChoice::default()).unwrap()
        ));
    }

    /// Review of ADR 0072: content read without a pack that is not installed is not kept, so the
    /// pack put back is found. Failed before: the world missed its blocks until the game was
    /// started again.
    #[test]
    fn a_pack_put_back_is_found() {
        let shipped = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
        let contents = Contents::new(shipped);
        let choice = PackChoice {
            game: None,
            add_ons: BTreeSet::from(["gone".to_owned()]),
        };
        let first = contents.of(&choice).unwrap();
        assert!(first.1.packs.absent.contains("gone"));
        assert!(!Arc::ptr_eq(&first, &contents.of(&choice).unwrap()));
    }
}
