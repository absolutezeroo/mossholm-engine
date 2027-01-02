//! What is read of a set of packs once their blocks, items and screens are loaded
//! ([`load_packs`](crate::blocks::load_packs)): what harms, lasts, is worn, made, given, lives and runs. Each may
//! name what any pack brings, so all of it is judged with the packs together, in one order ([`settle`]).
//! The readers of what goes into the [`LoadedPacks`] itself are here, above the blocks that name it: `harms`,
//! `statuses`, `structures` and `items` only say what one is.
//!
//! The server plays with the result; the content report asks the same of the same files, so that no pack
//! passes the one to be refused by the other.

mod harms;
mod holders;
mod improved;
mod item_tags;
mod leads;
mod renamed;
mod statuses;
mod structures;
mod thrown;

pub use harms::{HarmSource, load_harms};
pub use holders::load_holders;
pub use improved::settle_improvements;
pub use item_tags::{ItemTagSource, load_item_tags};
pub use renamed::load_renames;
pub use statuses::{StatusSource, load_statuses};
pub use structures::{StructureSource, load_structures};
pub use thrown::settle_thrown;

use crate::blocks::{LoadedPacks, load_moved, load_reservoirs, load_sensed};
use crate::creatures::{self, CreatureSource, PackCreatures, load_creatures};
use crate::dangers::{DangerSource, load_dangers};
use crate::emotes::{EmoteSource, PackEmotes, load_emotes};
use crate::improvements::{ImprovementSource, read_improvements};
use crate::loot::{self, LootSource, PackLoot, load_loot};
use crate::pack::PackManifest;
use crate::realms::{PackRealms, RealmNames, RealmScripts, RealmSource, load_realms};
use crate::recipes::{RecipeSource, RecipeTable, load_recipes};
use crate::renamed::Renames;
use crate::scripts::{PackScript, ScriptSource, load_scripts};
use crate::skies::PackSkies;
use crate::slot_rules::load_slot_rules;
use crate::worldgen::WorldgenSettings;
use crate::worn::{self, WornSlotSource, load_worn_slots};
use crate::{ContentError, LoadError};

/// The files of a folder: `(file name, contents)`, sorted, a subfolder as `name/`.
type Files = Vec<(String, String)>;

/// The files of one pack that [`settle`] judges, a field a folder, empty for a folder that is not there.
#[derive(Clone, Debug)]
pub struct PackRules {
    /// The pack's id: files of one that is not loaded are passed over.
    pub id: String,
    /// The pack's folder as messages show it.
    pub dir: String,
    pub worn_slots: Files,
    pub harms: Files,
    pub statuses: Files,
    pub status_changes: Files,
    pub dangers: Files,
    pub improvements: Files,
    pub structures: Files,
    pub realms: Files,
    pub realm_lands: Files,
    pub realm_plans: Files,
    /// What changes the lands, the main one's among them.
    pub land_changes: Files,
    pub emotes: Files,
    pub item_tags: Files,
    pub creatures: Files,
    pub creature_changes: Files,
    pub creature_tags: Files,
    pub spawns: Files,
    pub recipes: Files,
    pub recipe_kinds: Files,
    pub loot: Files,
    pub loot_tags: Files,
    pub scripts: Files,
}

impl PackRules {
    /// Those of the pack `id`, whose folder is shown as `dir`: `read` gives the files of each folder of the pack,
    /// named from the pack's own.
    pub fn read<E>(
        id: &str,
        dir: &str,
        mut read: impl FnMut(&'static str) -> Result<Files, E>,
    ) -> Result<Self, E> {
        Ok(Self {
            id: id.to_owned(),
            dir: dir.to_owned(),
            worn_slots: read("player/worn_slots")?,
            harms: read("rules/harms")?,
            statuses: read("rules/statuses")?,
            status_changes: read("rules/status_changes")?,
            dangers: read("rules/dangers")?,
            improvements: read("rules/improvements")?,
            structures: read("world/structures")?,
            realms: read("world/realms")?,
            realm_lands: read("world/realm_lands")?,
            realm_plans: read("world/realm_plans")?,
            land_changes: read("world/worldgen")?,
            emotes: read("player/emotes")?,
            item_tags: read("tags/items")?,
            creatures: read("creatures")?,
            creature_changes: read("creature_changes")?,
            creature_tags: read("tags/creatures")?,
            spawns: read("world/spawns")?,
            recipes: read("crafting/recipes")?,
            recipe_kinds: read("crafting/recipe_kinds")?,
            loot: read("crafting/loot")?,
            loot_tags: read("tags/loot")?,
            scripts: read("scripts")?,
        })
    }
}

/// What [`settle`] reads beside the rules it gives the [`LoadedPacks`].
#[derive(Clone, Debug)]
pub struct Settled {
    pub emotes: PackEmotes,
    pub creatures: PackCreatures,
    pub recipes: RecipeTable,
    /// What the blocks give when they go, with the tables.
    pub loot: PackLoot,
    /// The lands beside the main one.
    pub realms: PackRealms,
    /// In load order.
    pub scripts: Vec<PackScript>,
    /// The names that were others, for the worlds there are.
    pub renames: Renames,
}

/// Why packs that load are refused all the same: what was being read, then what is wrong.
#[derive(PartialEq, Eq, Debug, thiserror::Error)]
#[error("{doing}")]
pub struct NotSettled {
    pub doing: &'static str,
    #[source]
    pub error: LoadError,
}

/// Says what was being read when it went wrong.
fn doing(doing: &'static str) -> impl FnOnce(LoadError) -> NotSettled {
    move |error| NotSettled { doing, error }
}

/// Each of `packs` that is loaded, with its manifest.
fn named<'a>(
    packs: &'a [PackRules],
    loaded: &'a LoadedPacks,
) -> impl Iterator<Item = (&'a PackRules, &'a PackManifest)> {
    (packs.iter()).filter_map(move |pack| Some((pack, loaded.manifest(&pack.id)?)))
}

/// Reads the files of `packs`, whose blocks, items and screens are `loaded`, and gives `loaded` the rules they make: a
/// loaded set of packs is what a server plays with once this is done. Each step reads what the steps before it
/// gave, hence the order. What a land has is asked after ([`Settled::unknown_biomes`]).
pub fn settle(loaded: &mut LoadedPacks, packs: &[PackRules]) -> Result<Settled, NotSettled> {
    let sources: Vec<_> = named(packs, loaded)
        .map(|(pack, manifest)| WornSlotSource {
            dir: &pack.dir,
            manifest,
            files: &pack.worn_slots,
        })
        .collect();
    let worn_slots =
        load_worn_slots(&sources).map_err(doing("loading the packs' slots to wear in"))?;
    worn::settle(loaded, &worn_slots).map_err(doing("loading where the packs' items are worn"))?;

    let sources: Vec<_> = named(packs, loaded)
        .map(|(pack, manifest)| HarmSource {
            dir: &pack.dir,
            manifest,
            files: &pack.harms,
        })
        .collect();
    loaded.rules.harms = load_harms(&sources, loaded).map_err(doing("loading the packs' harms"))?;
    let sources: Vec<_> = named(packs, loaded)
        .map(|(pack, manifest)| DangerSource {
            dir: &pack.dir,
            manifest,
            files: &pack.dangers,
        })
        .collect();
    loaded.rules.dangers = load_dangers(&sources).map_err(doing("loading the packs' dangers"))?;
    // Before the statuses, which are held to what gives them.
    let sources: Vec<_> = named(packs, loaded)
        .map(|(pack, manifest)| ImprovementSource {
            dir: &pack.dir,
            manifest,
            files: &pack.improvements,
        })
        .collect();
    loaded.rules.improvements =
        read_improvements(&sources).map_err(doing("loading the packs' improvements"))?;
    let sources: Vec<_> = named(packs, loaded)
        .map(|(pack, manifest)| StatusSource {
            dir: &pack.dir,
            manifest,
            files: &pack.statuses,
            changes: &pack.status_changes,
        })
        .collect();
    loaded.rules.statuses = load_statuses(&sources, loaded, &loaded.rules.harms)
        .map_err(doing("loading the packs' statuses"))?;

    let sources: Vec<_> = named(packs, loaded)
        .map(|(pack, manifest)| StructureSource {
            dir: &pack.dir,
            manifest,
            files: &pack.structures,
        })
        .collect();
    loaded.rules.structures =
        load_structures(&sources, loaded).map_err(doing("loading the packs' structures"))?;

    let realms = realms_of(packs, loaded).map_err(doing("loading the packs' realms"))?;
    none_of(statuses::given_by_realms(&realms, loaded))
        .map_err(doing("loading the statuses that the packs' realms give"))?;
    none_of(leads::unknown_leads(loaded, &realms))
        .map_err(doing("loading where the packs' blocks lead"))?;

    let sources: Vec<_> = named(packs, loaded)
        .map(|(pack, manifest)| EmoteSource {
            dir: &pack.dir,
            manifest,
            files: &pack.emotes,
        })
        .collect();
    let emotes = load_emotes(&sources).map_err(doing("loading the packs' emotes"))?;

    let sources: Vec<_> = named(packs, loaded)
        .map(|(pack, manifest)| ItemTagSource {
            dir: &pack.dir,
            manifest,
            files: &pack.item_tags,
        })
        .collect();
    let tags =
        load_item_tags(&sources, loaded).map_err(doing("loading the packs' tags of items"))?;
    settle_thrown(loaded, &tags).map_err(doing("loading what the packs' items throw"))?;
    settle_improvements(loaded, &tags)
        .map_err(doing("loading what the packs' improvements are on"))?;

    let sources: Vec<_> = named(packs, loaded)
        .map(|(pack, manifest)| CreatureSource {
            dir: &pack.dir,
            manifest,
            files: &pack.creatures,
            changes: &pack.creature_changes,
            tags: &pack.creature_tags,
            spawns: &pack.spawns,
        })
        .collect();
    let creatures =
        load_creatures(&sources, loaded, &tags).map_err(doing("loading the packs' creatures"))?;
    none_of(creatures::unknown_harms(&creatures, &loaded.rules.harms))
        .map_err(doing("loading how the packs' creatures strike"))?;
    none_of(creatures::unknown_statuses(
        &creatures,
        &loaded.rules.statuses,
    ))
    .map_err(doing("loading the statuses of the packs' creatures"))?;
    none_of(creatures::unknown_projectiles(
        &creatures,
        loaded.items.flights(),
    ))
    .map_err(doing("loading what the packs' creatures throw"))?;

    none_of(creatures::unknown_realms(&creatures, &realms))
        .map_err(doing("loading where the packs' creatures come from"))?;
    let renames = load_renames(loaded, &creatures, &realms)
        .map_err(doing("loading the names the packs' things had before"))?;

    loaded.rules.holders = load_holders(loaded, &tags).map_err(doing(
        "loading what goes into the packs' items that hold stacks",
    ))?;
    loaded.rules.senses =
        load_sensed(loaded, &tags).map_err(doing("loading what the packs' blocks count"))?;
    loaded.rules.movers = load_moved(loaded, &tags)
        .map_err(doing("loading what the packs' blocks gather and throw"))?;
    loaded.rules.reservoirs =
        load_reservoirs(loaded).map_err(doing("loading the fluids that the packs' blocks keep"))?;

    let sources: Vec<_> = named(packs, loaded)
        .map(|(pack, manifest)| RecipeSource {
            dir: &pack.dir,
            manifest,
            recipes: &pack.recipes,
            kinds: &pack.recipe_kinds,
        })
        .collect();
    let recipes =
        load_recipes(&sources, loaded, &tags).map_err(doing("loading the packs' recipes"))?;
    loaded.rules.slots = load_slot_rules(loaded, &tags, &recipes)
        .map_err(doing("loading what the slots of the containers accept"))?;

    let sources: Vec<_> = named(packs, loaded)
        .map(|(pack, manifest)| LootSource {
            dir: &pack.dir,
            manifest,
            files: &pack.loot,
            tags: &pack.loot_tags,
        })
        .collect();
    let loot =
        load_loot(&sources, loaded, tags).map_err(doing("loading what the packs' blocks give"))?;
    none_of(creatures::unknown_tables(&creatures, &loot))
        .map_err(doing("loading what the packs' creatures give"))?;

    // In the order the packs are loaded in, which the scripts run in.
    let sources: Vec<_> = (loaded.manifests.iter())
        .filter_map(|manifest| {
            let pack = packs.iter().find(|pack| pack.id == manifest.id)?;
            Some(ScriptSource {
                dir: &pack.dir,
                manifest,
                files: &pack.scripts,
            })
        })
        .collect();
    let scripts = load_scripts(&sources).map_err(doing("loading the packs' scripts"))?;
    Ok(Settled {
        emotes,
        creatures,
        recipes,
        loot,
        realms,
        scripts,
        renames,
    })
}

/// The lands beside the main one, which name the packs' blocks, skies and dangers.
fn realms_of(packs: &[PackRules], loaded: &LoadedPacks) -> Result<PackRealms, LoadError> {
    let sources: Vec<_> = named(packs, loaded)
        .map(|(pack, manifest)| RealmSource {
            dir: &pack.dir,
            manifest,
            files: &pack.realms,
            lands: &pack.realm_lands,
            plans: &pack.realm_plans,
            changes: &pack.land_changes,
        })
        .collect();
    let scripts = realm_scripts(packs, loaded);
    let names = RealmNames {
        registry: &loaded.registry,
        skies: &loaded.skies,
        dangers: &loaded.rules.dangers,
        modes: &loaded.modes,
        statuses: &loaded.rules.statuses,
        scripts: &scripts,
    };
    load_realms(&sources, names)
}

/// What the scripts of `packs` know of other realms than the main one.
fn realm_scripts(packs: &[PackRules], loaded: &LoadedPacks) -> RealmScripts {
    let knows = |id: &str| loaded.manifest(id).is_some_and(|manifest| manifest.realms);
    let with_scripts = packs.iter().filter(|pack| !pack.scripts.is_empty());
    let lone = loaded.rules.scripted.iter().filter(|(_, block)| {
        let pack = block.script.split(':').next().unwrap_or_default();
        loaded.manifest(pack).is_some() && !knows(pack)
    });
    RealmScripts {
        packs: with_scripts
            .map(|pack| pack.id.clone())
            .filter(|id| knows(id))
            .collect(),
        lone: lone.map(|(name, _)| name.clone()).collect(),
    }
}

impl Settled {
    /// Refuses a biome that a sky, a list of what is given or where creatures come from names and that none of
    /// `lands` has, nor that of a realm: the game's own land and what the packs make of it.
    pub fn unknown_biomes(
        &self,
        skies: &PackSkies,
        lands: &[&WorldgenSettings],
    ) -> Result<(), LoadError> {
        let all: Vec<_> = lands.iter().copied().chain(self.realms.lands()).collect();
        let mut errors = unknown_sky_biomes(skies, &all);
        errors.extend(loot::unknown_biomes(&self.loot, &all));
        errors.extend(creatures::unknown_biomes(
            &self.creatures,
            lands,
            &self.realms,
        ));
        none_of(errors)
    }
}

/// The biomes that `skies` name and that none of `lands` has: `lands` are the generation of the game
/// and what the packs make of it, since a pack may take a biome out.
pub fn unknown_sky_biomes(skies: &PackSkies, lands: &[&WorldgenSettings]) -> Vec<ContentError> {
    let known = |name: &str| {
        let mut biomes = lands.iter().flat_map(|land| &land.biomes);
        biomes.any(|biome| biome.name == name)
    };
    let named = (skies.iter())
        .flat_map(|(sky, rules)| rules.biomes.iter().map(move |(biome, _)| (sky, biome)));
    named
        .filter(|(_, biome)| !known(biome))
        .map(|(sky, biome)| {
            let message = format!("biome `{biome}`: the land has none of this name");
            ContentError::Sky {
                at: format!("sky `{sky}`"),
                message,
            }
        })
        .collect()
}

fn none_of(errors: Vec<ContentError>) -> Result<(), LoadError> {
    if errors.is_empty() {
        Ok(())
    } else {
        Err(LoadError::Invalid(errors))
    }
}
