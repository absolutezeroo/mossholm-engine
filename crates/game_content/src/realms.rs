//! Realms (ADR 0109): the lands a world has beside its main one. `world/realms/<name>.ron` ([`RealmFile`]) says what makes
//! one, where players come in it, and which rules of the world it changes. What it does not say is the world's. Only the
//! server reads it.
//!
//! Its land may be a whole generation, as the game's own: a file of `world/realm_lands/`, written as `world/worldgen.ron`.
//! It is kept with the files that name it ([`Generation::Land`]), and one that none names is refused. Or rooms drawn block by block, a
//! file of `world/realm_plans/` ([`PlanFile`]), by the same rules.
//!
//! An entry is accepted from the day something applies it: a file never says what nothing does.

mod plans;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use game_voxel::registry::StateKey;
use game_voxel::{
    BlockFlags, BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, LandEdge, WORLD_MAX_Y, WORLD_MIN_Y,
};
use serde::{Deserialize, Serialize};

use crate::dangers::PackDangers;
use crate::gauges::may_name;
use crate::items::MAX_GIVEN;
use crate::modes::{MAX_MODE_NAME_BYTES, ModeTable, RuleSet, is_mode_name};
use crate::named::one_named;
use crate::pack::{OnDeath, PackManifest};
use crate::skies::PackSkies;
use crate::statuses::{PackStatuses, StatusRules};
use crate::worldgen::{
    FragmentSource, WorldgenSettings, fragment_file, load_worldgen, merge_worldgen,
};
use crate::{ContentError, LoadError, file_stem, parse_ron_with};

pub use crate::named::{MAIN_REALM, WAY_BACK};
pub use plans::{LayFile, PlanFile, PlanRoom, RealmPlan};

/// The most realms of a set of packs.
pub const MAX_REALMS: usize = 64;
/// The most bytes of one file of `world/realms/`.
pub const MAX_REALM_FILE_BYTES: usize = 16 * 1024;
/// The most bytes of a land, and of the name of a realm with its pack's: what a world has room to keep.
pub const MAX_REALM_LAND_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_REALM_NAME_BYTES: usize = 64;
/// The most packs that guard a realm.
pub const MAX_GUARDS: usize = 8;
/// The most layers of a flat land.
pub const MAX_FLAT_LAYERS: usize = 32;
/// How long a realm made on demand stays once it is left, in seconds: without `ends_after_s`, and at most (a week).
pub const DEFAULT_ENDS_AFTER_S: u32 = 300;
pub const MAX_ENDS_AFTER_S: u32 = 7 * 24 * 60 * 60;
/// The most days that what players brought in a realm is held for them.
pub const MAX_HELD_DAYS: u16 = 365;

/// Contents of a `world/realms/<name>.ron` file: a land that a world has beside its main one. There is one of it in each
/// world, made the first time it opens, and it stays as it was made: its land is kept with the world. What the file does not
/// say is as the world has it, then and later. With `kept: false` there is one for each key that scripts open it with, and each
/// ends.
///
/// ```ron
/// // content/mymod/world/realms/depths.ron
/// (generation: land("depths"), hour: 0, danger: "mymod:grim")
/// ```
///
/// ```ron
/// // content/mymod/world/realms/trial.ron
/// (generation: land("trial"), kept: false, ends_after_s: 600, on_end: way_back(days: 7))
/// ```
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RealmFile {
    /// What makes its land.
    pub generation: GenerationFile,
    /// How many blocks it goes from its origin, north, south, east and west: a multiple of 32, up to 32,736. There is nothing beyond, and
    /// nobody goes there: a wall, as at the edge of the world. Kept with its land. Without it, as far as the world.
    #[serde(default)]
    pub extent: Option<i32>,
    /// The cell where players come in it, `(x, y, z)`: they stand there, or above what was built in it since. Without it, on
    /// the ground nearest the middle of the land. One that is `empty` or a `plan` must say it.
    #[serde(default)]
    pub arrival: Option<(i32, i32, i32)>,
    /// The sky over it, `pack:name`: a file of `world/skies/` of this pack or of one it depends on. Without it, the sky
    /// of the world. The hours of a day are those of the world's sky, whatever this one says of them.
    #[serde(default)]
    pub sky: Option<String>,
    /// The hour it is there, always: 0 to 24, 12 being noon. Without it, that of the world as it goes by.
    #[serde(default)]
    pub hour: Option<f64>,
    /// How dangerous it is, `pack:name`: a file of `rules/dangers/`. Without it, as dangerous as the world.
    #[serde(default)]
    pub danger: Option<String>,
    /// Whether players may harm one another there. Without it, as in the world.
    #[serde(default)]
    pub players_harm: Option<bool>,
    /// What becomes of the stacks of a player who dies there, `Keep` or `Drop`. Without it, as in the world.
    #[serde(default)]
    pub on_death: Option<OnDeath>,
    /// Where a player who died there comes back: `main`, where one comes in the main realm; `arrival`, where one comes in this
    /// one; `way_back`, where they were before they came. Without it, `main`.
    #[serde(default)]
    pub comes_back: ComesBack,
    /// The mode players are in there, `pack:name`: a file of `rules/modes/` of this pack or of one it depends on. Their own
    /// stays theirs, and they are in it again once they leave. Without it, they keep their own. `realm_modes_never` of
    /// `server.ron` may refuse what it lets them do.
    #[serde(default)]
    pub mode: Option<String>,
    /// The set of slots they hold there, `pack:name`, whatever their mode: what they held is put aside until they leave, and
    /// what they held there waits for them. Realms and modes that write the same one share it. Without it, that of
    /// their mode. A `mode` that gives things for nothing (`free_blocks`, `free_items`, `catalogue`) needs one, here or its own.
    #[serde(default)]
    pub inventory: Option<String>,
    /// The statuses they have there, `pack:name`, up to 8, each a file of `rules/statuses/` without `lasts_s`, moving no gauge at
    /// `once`. They go as soon as the player leaves. Realms and items alone give such a status: nothing else does.
    #[serde(default)]
    pub statuses: Vec<String>,
    /// The packs it does not open without, up to 8, this one or those it depends on: each says `realms: true` and has a script, and
    /// while one of its scripts is stopped nobody goes there. For what must hold in it, such as locks.
    #[serde(default)]
    pub guards: Vec<String>,
    /// `false` for one made on demand: a script opens it by a key of its own (`realms.open`), one for each key, and each ends, with
    /// all that was built there. Without it, `true`: there is one, for ever.
    #[serde(default = "kept")]
    pub kept: bool,
    /// What becomes, as it ends, of the items that players brought there and that are in its containers or on its ground. One that is
    /// not `kept` must say it, and only `destroy` where players hold other slots than their own (`inventory`, or that of its `mode`).
    /// What nobody brought goes with it.
    #[serde(default)]
    pub on_end: Option<OnEnd>,
    /// How many seconds one that is not `kept` stays once nobody is in it, 0 to 604,800 (a week): who comes back before finds it as
    /// it was. Without it, 300. Counted while the world runs.
    #[serde(default)]
    pub ends_after_s: Option<u32>,
}

const fn kept() -> bool {
    true
}

/// What becomes of what players brought in a realm that ends. Each is owed as many items of a type as they left there, less those
/// they took, or a part of what is left when others took some; a stack like no other (a name, a wear, something inside) goes to
/// who brought that very one.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum OnEnd {
    /// It goes with the realm.
    Destroy,
    /// It waits for each of them, who take it when they like (`/held`, or a screen of a pack).
    Hold {
        /// For how many days of 24 hours, 1 to 365, counted while the world runs.
        days: u16,
    },
    /// Likewise, and it comes back to them by itself, as far as they have room.
    WayBack {
        /// For how many days of 24 hours, 1 to 365, counted while the world runs.
        days: u16,
    },
}

/// How a realm made on demand ends.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RealmEnd {
    /// How many seconds after it was left.
    pub after_s: u32,
    pub brought: OnEnd,
}

/// Where a player who died in a realm comes back.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComesBack {
    #[default]
    Main,
    Arrival,
    WayBack,
}

/// What makes the land of a realm.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum GenerationFile {
    /// A land as the game's own: `world/realm_lands/<name>.ron` of this pack, written as `world/worldgen.ron`.
    Land(String),
    /// The same layers everywhere, and air over them.
    Flat {
        /// The height of the highest block of the first layer.
        #[serde(default)]
        top: i32,
        /// From the highest down, 1 to 32. Under the last there is nothing.
        layers: Vec<FlatLayer>,
    },
    /// Rooms laid block by block, and air around them: `world/realm_plans/<name>.ron` of this pack.
    Plan(String),
    /// Nothing at all.
    Empty,
}

/// A layer of a flat land.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlatLayer {
    /// The block it is made of: `pack:name`, with what differs between brackets from the state it is placed in (`[axis=x]`). No fluid,
    /// which would flow, nor a block that needs a support or takes several cells.
    pub block: String,
    /// How many blocks thick it is.
    pub thick: u16,
}

/// What makes the land of a realm, its files read.
#[derive(Clone, PartialEq, Debug)]
pub enum Generation {
    Land(RealmLand),
    /// From the highest down, the first ending at `top`.
    Flat {
        top: i32,
        layers: Vec<FlatLayer>,
    },
    Plan(RealmPlan),
    Empty,
}

/// How [`Generation::to_kept`] writes. It is kept beside what is written: another way to write is another number.
pub const KEPT_GENERATION_FORMAT: u8 = 1;

/// A generation as a world keeps it: whole, whatever becomes of the files it was read from. Each name in it is written in
/// every world that has a realm.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum KeptGeneration<'a> {
    Land {
        /// The text of a file of `world/realm_lands/`.
        text: Cow<'a, str>,
        /// Of files of `world/worldgen/`.
        changes: Cow<'a, [LandChange]>,
    },
    Flat {
        top: i32,
        layers: Cow<'a, [FlatLayer]>,
    },
    Plan {
        /// The text of a file of `world/realm_plans/`.
        text: Cow<'a, str>,
    },
    Empty,
    /// One of the others, that ends before the world does.
    Within {
        /// As [`LandEdge::chunks`].
        chunks: u16,
        land: Box<KeptGeneration<'a>>,
    },
}

impl Generation {
    /// What a world keeps of it, up to `edge`: [`Self::of_kept`] reads it back.
    pub fn to_kept(&self, edge: LandEdge) -> Result<String, ContentError> {
        let land = match self {
            Self::Land(land) => KeptGeneration::Land {
                text: Cow::Borrowed(&*land.text),
                changes: Cow::Borrowed(&*land.changes),
            },
            Self::Flat { top, layers } => KeptGeneration::Flat {
                top: *top,
                layers: Cow::Borrowed(layers),
            },
            Self::Plan(plan) => KeptGeneration::Plan {
                text: Cow::Borrowed(&*plan.text),
            },
            Self::Empty => KeptGeneration::Empty,
        };
        let kept = match edge.chunks() {
            Some(chunks) => KeptGeneration::Within {
                chunks,
                land: Box::new(land),
            },
            None => land,
        };
        ron::to_string(&kept).map_err(|error| problem(KEPT, error.to_string()))
    }

    /// The generation that a world kept as `text`, in [`KEPT_GENERATION_FORMAT`], and where it ends, by the blocks of `registry`: the
    /// packs may have changed since, so it is judged as a file is.
    pub fn of_kept(text: &str, registry: &BlockRegistry) -> Result<(Self, LandEdge), LoadError> {
        let wrong = |why: Vec<String>| {
            LoadError::Invalid(why.into_iter().map(|why| problem(KEPT, why)).collect())
        };
        let kept = parse_ron_with(&ron::Options::default(), text)
            .map_err(|error| wrong(vec![error.to_string()]))?;
        let (kept, edge) = match kept {
            KeptGeneration::Within { chunks, land } => {
                let edge = LandEdge::at(chunks);
                let edge =
                    edge.ok_or_else(|| wrong(vec![format!("an edge at {chunks} chunks")]))?;
                (*land, edge)
            }
            land => (land, LandEdge::WORLD),
        };
        let generation = match kept {
            KeptGeneration::Land { text, changes } => {
                let land = read_land(&text, registry).map_err(wrong)?;
                land.changed(changes.into_owned(), registry).map(Self::Land)
            }
            KeptGeneration::Flat { top, layers } => {
                let layers = layers.into_owned();
                let why = wrong_layers(top, &layers, registry);
                if why.is_empty() {
                    Ok(Self::Flat { top, layers })
                } else {
                    Err(wrong(why))
                }
            }
            KeptGeneration::Plan { text } => {
                (RealmPlan::read(&text, registry).map(Self::Plan)).map_err(wrong)
            }
            KeptGeneration::Empty => Ok(Self::Empty),
            // One in another was never written.
            KeptGeneration::Within { .. } => Err(wrong(vec!["an edge in another".to_owned()])),
        }?;
        Ok((generation, edge))
    }
}

/// Where messages say that what a world keeps is wrong.
const KEPT: &str = "the land the world keeps";

/// The seed of the realm `name` (`pack:name`) of a world of seed `world`, `key` telling those of one file apart: each has
/// its own land, and the same world made again has the same ones.
#[must_use]
pub fn realm_seed(world: u64, name: &str, key: &str) -> u64 {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&world.to_le_bytes());
    hasher.update(name.as_bytes());
    // No name has it: a name and a key are never taken for others that are as long together.
    hasher.update(&[0]);
    hasher.update(key.as_bytes());
    let mut seed = [0; 8];
    hasher.finalize_xof().fill(&mut seed);
    u64::from_le_bytes(seed)
}

/// A file of `world/realm_lands/`, with what packs change of it for a realm. Cheap to clone: several realms may have the same.
#[derive(Clone, PartialEq, Debug)]
pub struct RealmLand {
    /// Its text as the pack has it: what a world keeps, with the changes.
    pub text: Arc<str>,
    /// In the order they are made.
    pub changes: Arc<[LandChange]>,
    /// The land, changed.
    pub settings: Arc<WorldgenSettings>,
}

/// A file of `world/worldgen/` that changes the land of a realm.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LandChange {
    /// Its pack, the namespace of what it adds.
    pub pack: String,
    /// As messages show it.
    pub file: String,
    pub text: String,
}

impl RealmLand {
    /// This land, that nothing changes yet, with `changes`; or all that is wrong with them.
    fn changed(
        self,
        changes: Vec<LandChange>,
        registry: &BlockRegistry,
    ) -> Result<Self, LoadError> {
        if changes.is_empty() {
            return Ok(self);
        }
        let whole = changes
            .iter()
            .map(|change| change.text.len())
            .sum::<usize>();
        if whole.saturating_add(self.text.len()) > MAX_REALM_LAND_BYTES {
            let message = format!("more than {MAX_REALM_LAND_BYTES} bytes with what changes it");
            return Err(LoadError::Invalid(vec![problem(KEPT, message)]));
        }
        let sources: Vec<_> = (changes.iter())
            .map(|LandChange { pack, file, text }| FragmentSource { pack, file, text })
            .collect();
        let settings = merge_worldgen(&self.settings, &sources, registry)?;
        Ok(Self {
            changes: changes.into(),
            settings: Arc::new(settings),
            ..self
        })
    }
}

/// A realm a pack describes, all it names found.
#[derive(Clone, PartialEq, Debug)]
pub struct RealmDef {
    pub generation: Generation,
    pub edge: LandEdge,
    pub arrival: Option<BlockPos>,
    /// A sky of the packs.
    pub sky: Option<String>,
    /// In thousandths of an hour, under 24,000.
    pub hour: Option<u16>,
    /// A danger of the packs.
    pub danger: Option<String>,
    pub players_harm: Option<bool>,
    pub on_death: Option<OnDeath>,
    pub comes_back: ComesBack,
    /// A mode of the packs.
    pub mode: Option<String>,
    /// A set of slots.
    pub inventory: Option<String>,
    /// Whether the slots players hold there are not their own: those of its `inventory`, or of its mode.
    pub lends_slots: bool,
    /// Statuses of the packs.
    pub statuses: Vec<String>,
    /// What its mode and its statuses change of what a player may do.
    pub changes: RuleSet,
    /// The packs all of whose scripts run while somebody goes there.
    pub guards: Vec<String>,
    /// `None` for one that is kept, and opens without a key.
    pub ends: Option<RealmEnd>,
}

impl RealmDef {
    /// Its land, if it is generated as the game's own.
    #[must_use]
    pub fn land(&self) -> Option<&WorldgenSettings> {
        match &self.generation {
            Generation::Land(land) => Some(&*land.settings),
            Generation::Flat { .. } | Generation::Plan(_) | Generation::Empty => None,
        }
    }
}

/// The realms of a set of packs, by name (`pack:name`).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct PackRealms(BTreeMap<String, RealmDef>);

impl PackRealms {
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&RealmDef> {
        self.0.get(name)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Every one, by name.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &RealmDef)> {
        self.0.iter().map(|(name, def)| (name.as_str(), def))
    }

    /// The one `name` names: its whole name, or the part after the pack when one alone has it.
    #[must_use]
    pub fn named(&self, name: &str) -> Option<&str> {
        one_named(self.0.keys(), name)
    }

    /// The lands of those that are generated as the game's own.
    pub fn lands(&self) -> impl Iterator<Item = &WorldgenSettings> {
        self.0.values().filter_map(RealmDef::land)
    }
}

/// One pack's folders as the caller read them.
#[derive(Clone, Copy, Debug)]
pub struct RealmSource<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)` of `world/realms/`.
    pub files: &'a [(S, S)],
    /// Those of `world/realm_lands/`.
    pub lands: &'a [(S, S)],
    /// Those of `world/realm_plans/`.
    pub plans: &'a [(S, S)],
    /// Those of `world/worldgen/`, which may be of the main land alone.
    pub changes: &'a [(S, S)],
}

/// What realms may name, of all the packs.
#[derive(Clone, Copy, Debug)]
pub struct RealmNames<'a> {
    pub registry: &'a BlockRegistry,
    pub skies: &'a PackSkies,
    pub dangers: &'a PackDangers,
    pub modes: &'a ModeTable,
    pub statuses: &'a PackStatuses,
    pub scripts: &'a RealmScripts,
}

/// What the scripts of the packs know of realms.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct RealmScripts {
    /// The packs with a script that say `realms: true`: those that may guard a realm.
    pub packs: BTreeSet<String>,
    /// The blocks whose script is of a pack that does not: there is none in any realm but the main one.
    pub lone: BTreeSet<String>,
}

/// Every realm of `packs`, every error collected.
pub fn load_realms<S: AsRef<str>>(
    packs: &[RealmSource<'_, S>],
    names: RealmNames<'_>,
) -> Result<PackRealms, LoadError> {
    let mut errors = Vec::new();
    let mut all = BTreeMap::new();
    for pack in packs {
        let folder = |folder| (pack.dir, folder);
        let registry = names.registry;
        let mut lands = Lands {
            generated: Named::of(folder("realm_lands"), pack.lands, &mut errors, |text| {
                read_land(text, registry)
            }),
            plans: Named::of(folder("realm_plans"), pack.plans, &mut errors, |text| {
                RealmPlan::read(text, registry)
            }),
        };
        for (path, text) in pack.files {
            let (path, text) = (path.as_ref(), text.as_ref());
            let file = format!("{}/world/realms/{path}", pack.dir);
            let Some(stem) = file_stem(path, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            if stem == MAIN_REALM {
                let message = format!("`{MAIN_REALM}` is the land every world has already");
                errors.push(problem(&file, message));
            }
            let name = format!("{}:{stem}", pack.manifest.id);
            if name.len() > MAX_REALM_NAME_BYTES {
                let message = format!("the name `{name}`: at most {MAX_REALM_NAME_BYTES} bytes");
                errors.push(problem(&file, message));
            }
            let read = read(&file, text).map_err(|error| vec![error]);
            match read.and_then(|realm| judge((pack.manifest, &file), realm, &mut lands, names)) {
                Ok(realm) => {
                    all.insert(name, realm);
                }
                Err(wrong) => errors.extend(wrong),
            }
        }
        errors.extend(lands.generated.unnamed());
        errors.extend(lands.plans.unnamed());
    }
    // One that is refused is told once.
    if errors.is_empty() {
        change_lands(packs, &mut all, names.registry, &mut errors);
    }
    if all.len() > MAX_REALMS {
        let message = format!("{} files, at most {MAX_REALMS}", all.len());
        errors.push(problem("world/realms", message));
    }
    if errors.is_empty() {
        Ok(PackRealms(all))
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// Makes of the lands of `all` what the files of `world/worldgen/` that name their realms say, in the order of `packs`.
fn change_lands<S: AsRef<str>>(
    packs: &[RealmSource<'_, S>],
    all: &mut BTreeMap<String, RealmDef>,
    registry: &BlockRegistry,
    errors: &mut Vec<ContentError>,
) {
    let mut of_realms: BTreeMap<String, Vec<LandChange>> = BTreeMap::new();
    for pack in packs {
        let id = &pack.manifest.id;
        for (name, text) in pack.changes {
            // One of another name is told where the main land is read.
            let Ok(file) = fragment_file(id, name.as_ref()) else {
                continue;
            };
            let text = text.as_ref();
            let source = FragmentSource {
                pack: id,
                file: &file,
                text,
            };
            let named = source.realms();
            if named.len() > MAX_REALMS {
                errors.push(problem(&file, format!("`realms`: at most {MAX_REALMS}")));
                continue;
            }
            for realm in named.into_iter().filter(|name| name != MAIN_REALM) {
                let there = || match all.get(&realm).map(|def| &def.generation) {
                    None => Err(format!("no pack has the realm `{realm}`")),
                    Some(Generation::Land(_)) => Ok(()),
                    Some(Generation::Flat { .. } | Generation::Plan(_) | Generation::Empty) => {
                        Err(format!(
                            "`{realm}` is not generated as the game's own land: it is flat, a plan or empty"
                        ))
                    }
                };
                let named = may_name(pack.manifest, "realm", &realm);
                if let Err(wrong) = named.and_then(|()| there()) {
                    errors.push(problem(&file, format!("`realms`: {wrong}")));
                    continue;
                }
                let changes = of_realms.entry(realm).or_default();
                // Named twice, it changes it once.
                if changes.last().is_none_or(|last| last.file != file) {
                    changes.push(LandChange {
                        pack: id.clone(),
                        file: file.clone(),
                        text: text.to_owned(),
                    });
                }
            }
        }
    }
    for (realm, changes) in of_realms {
        let Some(Generation::Land(land)) = all.get_mut(&realm).map(|def| &mut def.generation)
        else {
            continue;
        };
        match land.clone().changed(changes, registry) {
            Ok(changed) => *land = changed,
            Err(LoadError::Invalid(wrong)) => errors.extend(wrong),
            Err(error) => errors.push(problem(&realm, error.to_string())),
        }
    }
}

/// What the realms of a pack name to make their land.
struct Lands<'a> {
    generated: Named<'a, RealmLand>,
    plans: Named<'a, RealmPlan>,
}

/// The files of a folder of a pack, and those its realms named so far.
struct Named<'a, T> {
    /// The pack's, as messages show it, and the one in its `world/`.
    dir: (&'a str, &'static str),
    /// By name; `None` for one that is refused already, which a realm that names it need not be told again.
    all: BTreeMap<&'a str, Option<T>>,
    named: BTreeSet<&'a str>,
}

impl<'a, T: Clone> Named<'a, T> {
    fn of<S: AsRef<str>>(
        dir: (&'a str, &'static str),
        files: &'a [(S, S)],
        errors: &mut Vec<ContentError>,
        read: impl Fn(&str) -> Result<T, Vec<String>>,
    ) -> Self {
        let mut all = BTreeMap::new();
        for (path, text) in files {
            let (path, text) = (path.as_ref(), text.as_ref());
            let file = format!("{}/world/{}/{path}", dir.0, dir.1);
            let Some(stem) = file_stem(path, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let read = read(text);
            if let Err(wrong) = &read {
                errors.extend(wrong.iter().map(|why| problem(&file, why.clone())));
            }
            all.insert(stem, read.ok());
        }
        Self {
            dir,
            all,
            named: BTreeSet::new(),
        }
    }

    /// The one that the `generation` of a realm names, `None` if it is refused; or that there is none, a `what`.
    fn take(&mut self, name: &str, what: &str) -> Result<Option<T>, String> {
        let Some((&name, found)) = self.all.get_key_value(name) else {
            let folder = self.dir.1;
            return Err(format!(
                "`generation`: no {what} `{name}`, a file of `world/{folder}/`"
            ));
        };
        self.named.insert(name);
        Ok(found.clone())
    }

    /// Those that no realm names.
    fn unnamed(&self) -> impl Iterator<Item = ContentError> {
        let unnamed = self.all.keys().filter(|name| !self.named.contains(*name));
        unnamed.map(|name| {
            let file = format!("{}/world/{}/{name}.ron", self.dir.0, self.dir.1);
            problem(&file, "no realm of this pack names it".to_owned())
        })
    }
}

/// A land of `text`, or all that is wrong with it. The same rules as for the land of the world.
pub(crate) fn read_land(text: &str, registry: &BlockRegistry) -> Result<RealmLand, Vec<String>> {
    if text.len() > MAX_REALM_LAND_BYTES {
        return Err(vec![format!(
            "a file of more than {MAX_REALM_LAND_BYTES} bytes"
        )]);
    }
    match load_worldgen(text, registry) {
        Ok(settings) => Ok(RealmLand {
            text: text.into(),
            changes: Arc::default(),
            settings: Arc::new(settings),
        }),
        Err(LoadError::Invalid(errors)) => Err(errors.iter().map(ToString::to_string).collect()),
        Err(error) => Err(vec![error.to_string()]),
    }
}

fn read(file: &str, text: &str) -> Result<RealmFile, ContentError> {
    if text.len() > MAX_REALM_FILE_BYTES {
        let message = format!("a file of more than {MAX_REALM_FILE_BYTES} bytes");
        return Err(problem(file, message));
    }
    // `implicit_some`: a file writes `hour: 12`, not `Some(12)`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}

/// The realm that `file` of `pack` says, or all that is wrong with it.
fn judge<'a>(
    (pack, file): (&PackManifest, &str),
    realm: RealmFile,
    lands: &mut Lands<'a>,
    names: RealmNames<'_>,
) -> Result<RealmDef, Vec<ContentError>> {
    let RealmFile {
        generation,
        extent,
        arrival,
        sky,
        hour,
        danger,
        players_harm,
        on_death,
        comes_back,
        mode,
        inventory,
        statuses,
        guards,
        kept,
        on_end,
        ends_after_s,
    } = realm;
    let mut wrong = Vec::new();
    let ends = match ends_of(kept, on_end, ends_after_s) {
        Ok(ends) => ends,
        Err(why) => {
            wrong.push(why);
            None
        }
    };
    if arrival.is_none() {
        let why = match &generation {
            GenerationFile::Empty => Some("an `empty` realm has no ground to come on"),
            GenerationFile::Plan(_) => {
                Some("a `plan` does not say which of its rooms one comes in")
            }
            GenerationFile::Land(_) | GenerationFile::Flat { .. } => None,
        };
        wrong.extend(why.map(|why| format!("`arrival`: {why}, say the cell")));
    }
    // A block of a file of this pack, as it is written.
    let own_block = |block: &str| {
        let (name, _) = block.split_once('[').unwrap_or((block, ""));
        let deaf = names.scripts.lone.contains(name).then(|| {
            format!("`{name}`: its script would hear nothing there, its pack does not say `realms: true`")
        });
        may_name(pack, "block", name).err().into_iter().chain(deaf)
    };
    let generation = match generation {
        GenerationFile::Land(name) => match lands.generated.take(&name, "land") {
            Ok(land) => land.map(Generation::Land),
            Err(why) => {
                wrong.push(why);
                None
            }
        },
        GenerationFile::Plan(name) => match lands.plans.take(&name, "plan") {
            Ok(plan) => {
                let blocks = plan.iter().flat_map(|plan| plan.names.iter());
                wrong.extend(blocks.flat_map(|block| own_block(block)));
                plan.map(Generation::Plan)
            }
            Err(why) => {
                wrong.push(why);
                None
            }
        },
        GenerationFile::Flat { top, layers } => {
            wrong.extend(layers.iter().flat_map(|layer| own_block(&layer.block)));
            wrong.extend(wrong_layers(top, &layers, names.registry));
            Some(Generation::Flat { top, layers })
        }
        GenerationFile::Empty => Some(Generation::Empty),
    };
    let arrival = arrival.map(|(x, y, z)| BlockPos::new(x, y, z));
    let edge = extent.map_or(Some(LandEdge::WORLD), edge_at);
    if edge.is_none() {
        let most = i32::from(LandEdge::MOST) * CHUNK_SIZE;
        wrong.push(format!(
            "`extent`: a multiple of {CHUNK_SIZE} blocks, {CHUNK_SIZE} to {most}"
        ));
    }
    let edge = edge.unwrap_or_default();
    if let Some(Generation::Plan(plan)) = &generation {
        wrong.extend(plan.within(edge).err().into_iter().flatten());
    }
    if let Some(cell) = arrival.filter(|cell| !edge.holds(*cell)) {
        let of = if cell.is_in_world() { "realm" } else { "world" };
        wrong.push(format!("`arrival`: the cell is past the edge of the {of}"));
    }
    let has_sky = |name: &str| names.skies.iter().any(|(sky, _)| sky == name);
    if let Some(sky) = &sky {
        wrong.extend(unknown(pack, "sky", sky, has_sky));
    }
    let has_danger = |name: &str| names.dangers.get(name).is_some();
    if let Some(danger) = &danger {
        wrong.extend(unknown(pack, "danger", danger, has_danger));
    }
    if hour.is_some_and(|hour| !(0.0..=24.0).contains(&hour)) {
        wrong.push("`hour`: expected 0 to 24".to_owned());
    }
    wrong.extend(wrong_guards(pack, &guards, names.scripts));
    let lent = (mode.as_deref(), inventory.as_deref(), &*statuses);
    let changes = match changes_of(pack, lent, names) {
        Ok(changes) => changes,
        Err(why) => {
            wrong.extend(why);
            RuleSet::default()
        }
    };
    let of_mode = (mode.as_deref())
        .and_then(|mode| names.modes.get(names.modes.number(mode)?))
        .is_some_and(|(_, rules)| rules.inventory.is_some());
    let lends_slots = inventory.is_some() || of_mode;
    if lends_slots && ends.is_some_and(|ends| ends.brought != OnEnd::Destroy) {
        // It would come out of there, whatever was given for nothing in those slots.
        wrong.push(
            "`on_end`: players hold slots of that realm in it (`inventory`, or that of its `mode`), and leave nothing of their own \
             there: say `destroy`"
                .to_owned(),
        );
    }
    match generation {
        Some(generation) if wrong.is_empty() => Ok(RealmDef {
            generation,
            edge,
            arrival,
            sky,
            hour: hour.map(thousandths),
            danger,
            players_harm,
            on_death,
            comes_back,
            mode,
            inventory,
            lends_slots,
            statuses,
            changes,
            guards,
            ends,
        }),
        // Nothing to add when it is its land that is refused.
        _ => Err(wrong.into_iter().map(|why| problem(file, why)).collect()),
    }
}

/// How a realm ends, if it does, or what is wrong with what its file says of it.
fn ends_of(
    kept: bool,
    on_end: Option<OnEnd>,
    after_s: Option<u32>,
) -> Result<Option<RealmEnd>, String> {
    if kept {
        let says = (on_end.map(|_| "on_end")).or(after_s.map(|_| "ends_after_s"));
        return says.map_or(Ok(None), |entry| {
            Err(format!(
                "`{entry}`: one that is kept never ends, say `kept: false`"
            ))
        });
    }
    let brought = on_end.ok_or(
        "`on_end`: a realm that is not kept says what becomes of what players brought there: `destroy`, \
         `hold(days: 7)` or `way_back(days: 7)`",
    )?;
    if let OnEnd::Hold { days } | OnEnd::WayBack { days } = brought
        && !(1..=MAX_HELD_DAYS).contains(&days)
    {
        return Err(format!("`on_end`: `days`, 1 to {MAX_HELD_DAYS}"));
    }
    let after_s = after_s.unwrap_or(DEFAULT_ENDS_AFTER_S);
    if after_s > MAX_ENDS_AFTER_S {
        return Err(format!("`ends_after_s`: 0 to {MAX_ENDS_AFTER_S}"));
    }
    Ok(Some(RealmEnd { after_s, brought }))
}

/// What is wrong with the `guards` of a realm of `pack`.
fn wrong_guards(pack: &PackManifest, guards: &[String], scripts: &RealmScripts) -> Vec<String> {
    let mut wrong = Vec::new();
    if guards.len() > MAX_GUARDS {
        wrong.push(format!("`guards`: at most {MAX_GUARDS}"));
    }
    for (place, guard) in guards.iter().enumerate() {
        if *guard != pack.id && !pack.depends.iter().any(|dep| dep.id == *guard) {
            let id = &pack.id;
            wrong.push(format!(
                "`guards`: pack `{id}` does not depend on `{guard}`"
            ));
        } else if !scripts.packs.contains(guard) {
            wrong.push(format!(
                "`guards`: `{guard}` has no script, or does not say `realms: true`"
            ));
        }
        if guards.iter().take(place).any(|other| other == guard) {
            wrong.push(format!("`guards`: `{guard}` twice"));
        }
    }
    wrong
}

/// What a realm of `pack` changes for whoever is in it, by what it lends: a mode, a set of slots and statuses. Or all that is
/// wrong with them.
fn changes_of(
    pack: &PackManifest,
    (mode, inventory, statuses): (Option<&str>, Option<&str>, &[String]),
    names: RealmNames<'_>,
) -> Result<RuleSet, Vec<String>> {
    let mut wrong = Vec::new();
    let modes = names.modes;
    let rules = mode.and_then(|mode| modes.get(modes.number(mode)?));
    if let Some(mode) = mode {
        wrong.extend(unknown(pack, "mode", mode, |_| rules.is_some()));
        // Whoever leaves is in a mode again.
        if modes.first().is_none() {
            wrong.push("`mode`: no pack says the mode players start in (`first_mode`)".to_owned());
        }
    }
    // What is had for nothing there would be had outside too.
    if let Some((name, rules)) = rules
        && inventory.is_none()
        && rules.inventory.is_none()
        && (rules.free_blocks || rules.free_items || rules.catalogue)
    {
        wrong.push(format!(
            "`mode`: `{name}` gives things for nothing, say the `inventory` they stay in"
        ));
    }
    if let Some(slots) = inventory {
        if is_mode_name(slots) {
            let named = may_name(pack, "set of slots", slots).err();
            wrong.extend(named.map(|why| format!("`inventory`: {why}")));
        } else {
            wrong.push(format!(
                "`inventory`: `{slots}` is no `pack:name` of at most {MAX_MODE_NAME_BYTES} bytes"
            ));
        }
    }
    if statuses.len() > MAX_GIVEN {
        wrong.push(format!("`statuses`: at most {MAX_GIVEN}"));
    }
    let mut given = Vec::new();
    for (place, status) in statuses.iter().enumerate() {
        let found = names.statuses.0.get(status);
        let named = (may_name(pack, "status", status))
            .and_then(|()| found.ok_or_else(|| format!("no status `{status}`")));
        match named {
            Ok(rules) => {
                given.push(rules);
            }
            Err(why) => wrong.push(format!("`statuses`: {why}")),
        }
        if statuses.iter().take(place).any(|other| other == status) {
            wrong.push(format!("`statuses`: `{status}` twice"));
        }
    }
    if wrong.is_empty() {
        let of_mode = rules.map_or(RuleSet::NONE, |(_, rules)| RuleSet::changed_by(rules));
        let all = rules_of(&given).fold(of_mode, |all, name| all.and(name).unwrap_or(all));
        Ok(all)
    } else {
        Err(wrong)
    }
}

/// The rules of a mode that `statuses`, had together, change as well as one: what they allow, hands that reach further, and a
/// harm that they take away whole. What they do by degrees, to gauges or to a body, no rule of a mode says.
fn rules_of(statuses: &[&StatusRules]) -> impl Iterator<Item = &'static str> {
    let mut resisted = BTreeMap::new();
    for (harm, &part) in statuses.iter().flat_map(|status| &status.resists) {
        *resisted.entry(harm).or_insert(0) += u32::from(part);
    }
    let unharmed = resisted.values().any(|&part| part >= 100);
    let reach: i32 = statuses.iter().map(|status| status.hands.reach).sum();
    let allowed = (statuses.iter()).flat_map(|status| &status.allows);
    (allowed.map(|allowed| allowed.name()))
        .chain((reach > 0).then_some("more_reach"))
        .chain(unharmed.then_some("harmed"))
        .collect::<Vec<_>>()
        .into_iter()
}

/// Why a file of `pack` may not name `name`, a `what`, in the field of that name.
fn unknown(
    pack: &PackManifest,
    what: &str,
    name: &str,
    is_there: impl Fn(&str) -> bool,
) -> Option<String> {
    let found = || is_there(name).then_some(());
    (may_name(pack, what, name))
        .and_then(|()| found().ok_or_else(|| format!("no {what} `{name}`")))
        .err()
        .map(|why| format!("`{what}`: {why}"))
}

/// Where a land of `extent` blocks each way ends, if it is a whole number of chunks there may be.
fn edge_at(extent: i32) -> Option<LandEdge> {
    let chunks = (extent % CHUNK_SIZE == 0).then_some(extent / CHUNK_SIZE)?;
    LandEdge::at(u16::try_from(chunks).ok()?)
}

/// An hour from 0 to 24 in thousandths, 24 being 0.
fn thousandths(hour: f64) -> u16 {
    // From 0 to 24,000: checked before.
    (hour * 1_000.0).round() as u16 % 24_000
}

/// The block state `name` names, which is the one its block is placed in but for the properties it says; or what keeps it from being
/// one. A block that no pack has any more is none.
pub fn block_named(registry: &BlockRegistry, name: &str) -> Result<BlockId, String> {
    let none = || format!("no block `{name}`");
    let key = StateKey::parse(name).map_err(|why| format!("no block `{name}`: {why}"))?;
    let block = registry.type_of(key.block()).ok_or_else(none)?;
    let usual = registry.default_state(block).ok_or_else(none)?;
    if registry.is(usual, BlockFlags::UNKNOWN) {
        return Err(none());
    }
    (key.properties().iter()).try_fold(usual, |id, (property, value)| {
        let number = (registry.property_id(block, property))
            .ok_or_else(|| format!("`{name}`: no property `{property}`"))?;
        let def = registry.properties(block).get(usize::from(number.0));
        (def.and_then(|def| def.values.iter().position(|one| one == value)))
            .and_then(|value| u16::try_from(value).ok())
            .and_then(|value| registry.with_property(id, number, value))
            .ok_or_else(|| format!("`{name}`: `{property}` has no value `{value}`"))
    })
}

/// What is wrong with the layers of a flat land whose highest block is at `top`.
fn wrong_layers(top: i32, layers: &[FlatLayer], registry: &BlockRegistry) -> Vec<String> {
    let mut wrong = Vec::new();
    if layers.is_empty() || layers.len() > MAX_FLAT_LAYERS {
        wrong.push(format!("`layers`: expected 1 to {MAX_FLAT_LAYERS}"));
    }
    for FlatLayer { block, thick } in layers {
        if *thick == 0 {
            wrong.push(format!("`layers`: `{block}` is 0 blocks thick"));
        }
        match block_named(registry, block) {
            Err(why) => wrong.push(format!("`layers`: {why}")),
            Ok(id) if id != BlockId::AIR && registry.fluid(id).is_some() => {
                wrong.push(format!("`layers`: `{block}` is a fluid"));
            }
            // Its cells are written without asking what is beside them: it would break once something looks.
            Ok(id) if registry.required_support(id).is_some() || registry.is_part(id) => {
                wrong.push(format!("`layers`: `{block}` does not hold by itself"));
            }
            Ok(_) => {}
        }
    }
    let thick: i32 = (layers.iter().take(MAX_FLAT_LAYERS))
        .map(|layer| i32::from(layer.thick))
        .sum();
    // Two cells of air over it, for a player to stand.
    let fits = (WORLD_MIN_Y..WORLD_MAX_Y - 2).contains(&top) && top - thick + 1 >= WORLD_MIN_Y;
    if !fits {
        wrong.push(format!(
            "`layers`: from {top} down {thick} blocks, past the world: its blocks are from {WORLD_MIN_Y} to {}",
            WORLD_MAX_Y - 1
        ));
    }
    wrong
}

fn problem(at: &str, message: String) -> ContentError {
    ContentError::Realm {
        at: at.to_owned(),
        message,
    }
}

#[cfg(test)]
mod tests;
