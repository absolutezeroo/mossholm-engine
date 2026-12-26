//! Which packs of a content folder a world plays with (ADR 0072): the engine pack, one game pack,
//! the add-on packs the world chose, and everything those depend on. The folder's other packs
//! are never loaded with it. Pure: the caller reads the manifests, and stores the choice.

use std::collections::{BTreeMap, BTreeSet};

use super::load_order;
use crate::{
    ContentError, LoadError,
    pack::{ENGINE_PACK_ID, PackManifest},
};

/// What a world, or whoever makes one, asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct PackChoice {
    /// The game pack; `None` takes the only one installed.
    pub game: Option<String>,
    /// The add-on packs, by id. Their order means nothing: packs load in the order of their
    /// dependencies ([`load_order`]).
    pub add_ons: BTreeSet<String>,
}

/// A [`PackChoice`] settled against the packs installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChosenPacks {
    pub game: String,
    /// The add-on packs asked for, installed or not, by the ids they have today.
    pub add_ons: BTreeSet<String>,
    /// Those of `add_ons` that are not installed: a new world is refused, a world made before
    /// opens without them, its blocks of theirs missing (ADR 0037).
    pub absent: BTreeSet<String>,
    /// The ids of the packs to load, dependencies included. One no pack has (a dependency not
    /// installed) is there too: [`load_packs`](super::load_packs) then names who needs it.
    pub load: BTreeSet<String>,
}

/// The pack `id` means among `manifests`: the one installed under it, else the one that had it
/// before (`former_ids`). `None` when there is neither; several that had it are an error naming
/// them.
fn pack_named<'a>(
    manifests: &'a [PackManifest],
    id: &str,
) -> Result<Option<&'a PackManifest>, ContentError> {
    if let Some(pack) = manifests.iter().find(|manifest| manifest.id == id) {
        return Ok(Some(pack));
    }
    let had_it: Vec<&PackManifest> = manifests
        .iter()
        .filter(|manifest| manifest.former_ids.iter().any(|former| former == id))
        .collect();
    match had_it.as_slice() {
        [] => Ok(None),
        &[pack] => Ok(Some(pack)),
        several => {
            let mut packs: Vec<String> = several.iter().map(|pack| pack.id.clone()).collect();
            packs.sort();
            Err(ContentError::SharedPackId {
                id: id.to_owned(),
                packs,
            })
        }
    }
}

/// The ids installed packs had before, with the one each has today: a world made before a pack was
/// renamed still names it by the old one. An id that is installed, or that several packs had, is
/// not among them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormerIds(BTreeMap<String, String>);

impl FormerIds {
    #[must_use]
    pub fn of(manifests: &[PackManifest]) -> Self {
        let formers = manifests.iter().flat_map(|manifest| &manifest.former_ids);
        Self(
            formers
                .filter_map(|former| {
                    let pack = pack_named(manifests, former).ok()??;
                    (pack.id != *former).then(|| (former.clone(), pack.id.clone()))
                })
                .collect(),
        )
    }

    /// The id the pack `id` has today: itself unless its pack was renamed.
    #[must_use]
    pub fn today<'a>(&'a self, id: &'a str) -> &'a str {
        self.0.get(id).map_or(id, String::as_str)
    }
}

/// The one manifest of `manifests` that says `game: true` (ADR 0039 amendment); none or several
/// is an error naming them.
pub fn game_pack_of(manifests: &[PackManifest]) -> Result<&PackManifest, ContentError> {
    let mut games = manifests.iter().filter(|manifest| manifest.game);
    match (games.next(), games.next()) {
        (Some(game), None) => Ok(game),
        (None, _) => Err(ContentError::NoGamePack),
        (Some(_), Some(_)) => {
            let mut ids: Vec<String> = manifests
                .iter()
                .filter(|manifest| manifest.game)
                .map(|manifest| manifest.id.clone())
                .collect();
            ids.sort();
            Err(ContentError::SeveralGamePacks(ids))
        }
    }
}

/// The game pack a world takes among `manifests`: `requested` (a world's `game_pack`, or the
/// server's setting) when given, which must be a game pack there, by its id or one it had before,
/// else the only game pack.
pub fn choose_game<'a>(
    manifests: &'a [PackManifest],
    requested: Option<&str>,
) -> Result<&'a PackManifest, ContentError> {
    let Some(id) = requested else {
        return game_pack_of(manifests);
    };
    match pack_named(manifests, id)? {
        Some(manifest) if manifest.game => Ok(manifest),
        Some(manifest) => Err(ContentError::NotAGamePack(manifest.id.clone())),
        None => Err(ContentError::GamePackAbsent(id.to_owned())),
    }
}

/// The packs a world of `choice` loads among `manifests`. An add-on that is itself a game, or
/// that needs another game than the world's, is refused, and so is an id that is not installed and
/// that several packs had before; every such mistake is reported at once.
pub fn choose_packs(
    manifests: &[PackManifest],
    choice: &PackChoice,
) -> Result<ChosenPacks, LoadError> {
    let game = choose_game(manifests, choice.game.as_deref())
        .map_err(|error| LoadError::Invalid(vec![error]))?;
    let mut errors = Vec::new();
    let (mut add_ons, mut absent) = (BTreeSet::new(), BTreeSet::new());
    for id in &choice.add_ons {
        match pack_named(manifests, id) {
            Ok(Some(pack)) => {
                if add_ons.insert(pack.id.clone()) {
                    errors.extend(foreign_game(manifests, &game.id, pack));
                }
            }
            Ok(None) => {
                add_ons.insert(id.clone());
                absent.insert(id.clone());
            }
            Err(error) => errors.push(error),
        }
    }
    if !errors.is_empty() {
        return Err(LoadError::Invalid(errors));
    }
    let installed = add_ons.difference(&absent).map(String::as_str);
    let load = pack_set(
        manifests,
        std::iter::once(game.id.as_str()).chain(installed),
    );
    Ok(ChosenPacks {
        game: game.id.clone(),
        load,
        add_ons,
        absent,
    })
}

/// The ids of the engine pack, of `roots` and of every pack they depend on, directly or not. A
/// dependency absent from `manifests` is in it: [`load_packs`](super::load_packs) reports it.
#[must_use]
pub fn pack_set<'a>(
    manifests: &[PackManifest],
    roots: impl IntoIterator<Item = &'a str>,
) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let mut todo = vec![ENGINE_PACK_ID.to_owned()];
    todo.extend(roots.into_iter().map(str::to_owned));
    while let Some(id) = todo.pop() {
        if let Some(manifest) = manifests.iter().find(|manifest| manifest.id == id)
            && !set.contains(&id)
        {
            todo.extend(manifest.depends.iter().map(|dep| dep.id.clone()));
        }
        set.insert(id);
    }
    set
}

/// Why `pack` cannot be added to a world of `game`: it is another game, or needs one.
fn foreign_game(
    manifests: &[PackManifest],
    game: &str,
    pack: &PackManifest,
) -> Option<ContentError> {
    let own = pack_set(manifests, [game]);
    if own.contains(&pack.id) {
        return None;
    }
    if pack.game {
        return Some(ContentError::AddOnIsAGame(pack.id.clone()));
    }
    let needed = pack_set(manifests, [pack.id.as_str()]);
    manifests
        .iter()
        .find(|other| other.game && needed.contains(&other.id) && !own.contains(&other.id))
        .map(|other| ContentError::AddOnOfAnotherGame {
            pack: pack.id.clone(),
            game: other.id.clone(),
            world: game.to_owned(),
        })
}

/// Why a world of `game` could not load `pack` as an add-on, going by the manifests alone.
fn cannot_be_added(
    manifests: &[PackManifest],
    game: &str,
    pack: &PackManifest,
) -> Option<Vec<ContentError>> {
    if let Some(error) = foreign_game(manifests, game, pack) {
        return Some(vec![error]);
    }
    let wanted = pack_set(manifests, [game, pack.id.as_str()]);
    let together: Vec<PackManifest> = manifests
        .iter()
        .filter(|manifest| wanted.contains(&manifest.id))
        .cloned()
        .collect();
    load_order(&together).err()
}

/// The add-on packs of `manifests` a world of `game` can choose, in id order: neither a game, nor
/// a pack the game loads anyway, nor one whose dependencies are not all there.
#[must_use]
pub fn add_ons_of<'a>(manifests: &'a [PackManifest], game: &str) -> Vec<&'a PackManifest> {
    let own = pack_set(manifests, [game]);
    let mut fitting: Vec<&PackManifest> = manifests
        .iter()
        .filter(|pack| !own.contains(&pack.id))
        .filter(|pack| cannot_be_added(manifests, game, pack).is_none())
        .collect();
    fitting.sort_by(|a, b| a.id.cmp(&b.id));
    fitting
}

/// Every pack of `manifests` that is not made for another game than `game`, whatever else is
/// wrong with it: what a check of the whole folder loads, so that a mistake is an error there.
#[must_use]
pub fn packs_made_for(manifests: &[PackManifest], game: &str) -> BTreeSet<String> {
    manifests
        .iter()
        .filter(|pack| foreign_game(manifests, game, pack).is_none())
        .map(|pack| pack.id.clone())
        .collect()
}

/// The packs of `manifests` a world of `game` loading `load` leaves out, in id order, each with
/// why, in words for whoever put it in the folder: an author's first pack would else do nothing
/// without a word.
#[must_use]
pub fn packs_left_out(
    manifests: &[PackManifest],
    game: &str,
    load: &BTreeSet<String>,
) -> Vec<(String, String)> {
    let mut left: Vec<(String, String)> = manifests
        .iter()
        .filter(|manifest| !load.contains(&manifest.id))
        .map(|manifest| {
            let why = if manifest.game {
                format!("it is another game than `{game}`")
            } else if let Some(errors) = cannot_be_added(manifests, game, manifest) {
                let list: Vec<String> = errors.iter().map(ToString::to_string).collect();
                list.join("; ")
            } else {
                format!(
                    "neither the game pack `{game}` nor a pack it needs depends on it, and this \
                     world does not choose it (`packs`: in `server.ron` for a new world, in the \
                     `world.ron` of a world already made)"
                )
            };
            (manifest.id.clone(), why)
        })
        .collect();
    left.sort();
    left
}
