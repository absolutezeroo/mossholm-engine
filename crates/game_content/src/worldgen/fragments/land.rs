//! What a fragment writes over in the land, its courses and its caves (step M4 of
//! `docs/specs/worldgen.md`): the values `worldgen.ron` has once (`sea_level`, `sea`,
//! `default_block`...), the parts a pack takes away (`without`), and the lists of the courses
//! and the caves, added to, replaced or disabled by name.
//!
//! Rules: each value and each name is written by one pack, else refused naming both files. A
//! part taken away is changed by nobody else. A list keeps the order of the game pack's file,
//! then what packs add in the order of its names: the packs' load order has no part in it. The
//! changes are collected fragment by fragment ([`LandChanges::collect`]) and the lists put
//! together once all are read ([`LandChanges::finish`]), so that several packs may together
//! write the courses or the caves of a world that has none.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::{FragmentSource, WorldgenFragment, Written};
use crate::ContentError;
use crate::worldgen::caves::{
    CaveBand, CaveBiome, CaveEntrances, CavePools, CaveRegion, CaveSettings, CaveTerm,
    MAX_CAVE_BIOMES, MAX_CAVE_POOLS, MAX_CAVE_TERMS,
};
use crate::worldgen::courses::{
    self, CourseFluid, CourseHead, CourseMeander, CourseMouth, CoursePool, CourseSettings,
    CourseShore, MAX_COURSE_HEADS, MAX_COURSE_MOUTHS, MAX_COURSE_POOLS,
};
use crate::worldgen::geology::{
    GeologySettings, MAX_PROVINCES, MAX_ROCKS, ProvinceSettings, RockSettings,
};
use crate::worldgen::{SplinePoint, WorldgenSettings};

/// A part of the land a pack may take away (`without`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LandPart {
    /// The fluid up to `sea_level`; the level stays, with its shores.
    Sea,
    Floor,
    Courses,
    Caves,
    /// The caves are then everywhere in their band.
    CaveRegion,
    /// The caves are then sealed.
    CaveEntrances,
    /// The `default_block` alone is then under the land.
    Geology,
}

impl LandPart {
    const ALL: [Self; 7] = [
        Self::Sea,
        Self::Floor,
        Self::Courses,
        Self::Caves,
        Self::CaveRegion,
        Self::CaveEntrances,
        Self::Geology,
    ];

    /// Its path in `worldgen.ron`.
    fn path(self) -> &'static str {
        match self {
            Self::Sea => "sea",
            Self::Floor => "floor",
            Self::Courses => "courses",
            Self::Caves => "caves",
            Self::CaveRegion => "caves.region",
            Self::CaveEntrances => "caves.entrances",
            Self::Geology => "geology",
        }
    }

    /// Whether the value at `path` is this part or inside it.
    fn covers(self, path: &str) -> bool {
        path.strip_prefix(self.path())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    }

    fn is_in(self, land: &WorldgenSettings) -> bool {
        let caves = land.caves.as_ref();
        match self {
            Self::Sea => land.sea.is_some(),
            Self::Floor => land.floor.is_some(),
            Self::Courses => land.courses.is_some(),
            Self::Caves => caves.is_some(),
            Self::CaveRegion => caves.is_some_and(|caves| caves.region.is_some()),
            Self::CaveEntrances => caves.is_some_and(|caves| caves.entrances.is_some()),
            Self::Geology => land.geology.is_some(),
        }
    }

    fn take_from(self, land: &mut WorldgenSettings) {
        match self {
            Self::Sea => land.sea = None,
            Self::Floor => land.floor = None,
            Self::Courses => land.courses = None,
            Self::Caves => land.caves = None,
            Self::CaveRegion => {
                if let Some(caves) = &mut land.caves {
                    caves.region = None;
                }
            }
            Self::CaveEntrances => {
                if let Some(caves) = &mut land.caves {
                    caves.entrances = None;
                }
            }
            Self::Geology => land.geology = None,
        }
    }
}

/// Declares [`CourseChanges`] from the fields of [`CourseSettings`] a pack writes over: a macro,
/// for each of them to be listed once. `write_over` takes `CourseSettings` apart field by field,
/// so a field added there and not listed here does not compile.
macro_rules! course_changes {
    ($($field:ident: $type:ty,)*) => {
        /// What a pack changes in the courses: any field of [`CourseSettings`], as `Some(..)`.
        /// `shore` is written whole: what it leaves out has its default, not the value it had.
        #[derive(Clone, PartialEq, Debug, Default, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct CourseChanges {
            $(pub $field: Option<$type>,)*
            /// As in `worldgen.ron`. To feed every place alike, a field that is 1 everywhere.
            pub supply: Option<String>,
            /// Kinds of pools added, each with a name in the pack's namespace; one with the name
            /// of a kind already there replaces it.
            pub heads: Vec<CourseHead>,
            /// The same of those that no course springs from.
            pub pools: Vec<CoursePool>,
            /// The same of the kinds of mouths.
            pub mouths: Vec<CourseMouth>,
            /// Kinds of pools and of mouths removed from these lists, by name.
            pub disable: Vec<String>,
        }

        impl CourseChanges {
            /// The names of the fields it writes, its lists of pools left out.
            fn written(&self) -> Vec<&'static str> {
                [
                    ("supply", self.supply.is_some()),
                    $((stringify!($field), self.$field.is_some()),)*
                ]
                .into_iter()
                .filter_map(|(name, written)| written.then_some(name))
                .collect()
            }

            /// Writes them, its lists of pools left out.
            fn write_over(self, courses: &mut CourseSettings) {
                let CourseSettings { supply, heads: _, pools: _, mouths: _, $($field,)* } = courses;
                if self.supply.is_some() {
                    *supply = self.supply;
                }
                $(if let Some(value) = self.$field {
                    *$field = value;
                })*
            }
        }
    };
}

course_changes! {
    salt: String,
    grid: u32,
    scatter: f32,
    fluid: CourseFluid,
    order: String,
    level: String,
    outlet_area: f32,
    wander: f32,
    max_cut: f32,
    catchment: f32,
    min_length: u32,
    width: Vec<SplinePoint>,
    depth: Vec<SplinePoint>,
    bed: Vec<SplinePoint>,
    bank: f32,
    blend: f32,
    banks: Vec<SplinePoint>,
    ramp: u32,
    fall_from: u32,
    shown_from: f32,
    meander: CourseMeander,
    near: u32,
    shore: CourseShore,
}

/// The fields of [`CourseSettings`] without a default: what packs give at least, together, to a
/// world without courses.
const REQUIRED: [&str; 10] = [
    "salt",
    "order",
    "level",
    "outlet_area",
    "wander",
    "max_cut",
    "catchment",
    "min_length",
    "width",
    "depth",
];

/// Courses with every default, and nothing yet in the fields of [`REQUIRED`].
fn blank_courses() -> CourseSettings {
    CourseSettings {
        salt: String::new(),
        grid: courses::default_grid(),
        scatter: courses::default_scatter(),
        fluid: CourseFluid::default(),
        order: String::new(),
        level: String::new(),
        supply: None,
        outlet_area: 0.0,
        wander: 0.0,
        max_cut: 0.0,
        catchment: 0.0,
        min_length: 0,
        width: Vec::new(),
        depth: Vec::new(),
        bed: Vec::new(),
        bank: courses::default_bank(),
        blend: courses::default_blend(),
        banks: Vec::new(),
        ramp: courses::default_ramp(),
        fall_from: courses::default_fall_from(),
        shown_from: courses::default_shown_from(),
        meander: CourseMeander::default(),
        near: courses::default_near(),
        shore: CourseShore::default(),
        heads: Vec::new(),
        pools: Vec::new(),
        mouths: Vec::new(),
    }
}

/// What a pack changes in the caves. Its lists are added to those already there; an entry with
/// the key of one already there replaces it. The key of a term is the salt of its first noise,
/// that of a biome its `name`, that of a family of pools the salt of its noise; one key names one
/// thing.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CaveChanges {
    /// The heights caves may reach, in place of those already there.
    pub band: Option<CaveBand>,
    /// The noise that says where caves are, in place of the one already there.
    pub region: Option<CaveRegion>,
    /// Written whole.
    pub entrances: Option<CaveEntrances>,
    /// What carves the caves, or keeps rock in them.
    pub terms: Vec<CaveTerm>,
    /// Cave biomes.
    pub biomes: Vec<CaveBiome>,
    /// Families of pools.
    pub pools: Vec<CavePools>,
    /// Terms, biomes and families of pools removed, by key.
    pub disable: Vec<String>,
}

fn empty_caves(band: CaveBand) -> CaveSettings {
    CaveSettings {
        band,
        region: None,
        terms: Vec::new(),
        biomes: Vec::new(),
        entrances: None,
        pools: Vec::new(),
    }
}

/// What a pack changes in the rocks. Its lists are added to those already there: a province with the name of one
/// already there replaces it, whole; what a rock says of veins is added to what was said of it, one block at a time.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GeologyChanges {
    /// In the place of those already there. To change what they are worth, write their fields over.
    pub axes: Option<(String, String)>,
    /// The same.
    pub fold: Option<String>,
    /// Rocks, and the veins in them.
    pub rocks: Vec<RockSettings>,
    /// Provinces. One whose place is free of the others takes the land that is nearest to it from them.
    pub provinces: Vec<ProvinceSettings>,
    /// Provinces removed, by name.
    pub disable: Vec<String>,
}

fn province_key(province: &ProvinceSettings) -> &str {
    &province.name
}

fn head_key(head: &CourseHead) -> &str {
    &head.name
}

fn pool_key(pool: &CoursePool) -> &str {
    &pool.name
}

fn mouth_key(mouth: &CourseMouth) -> &str {
    &mouth.name
}

fn term_key(term: &CaveTerm) -> &str {
    let first = term.noises().into_iter().next();
    first.map_or("", |(_, noise)| noise.salt.as_str())
}

fn biome_key(biome: &CaveBiome) -> &str {
    &biome.name
}

fn pools_key(pools: &CavePools) -> &str {
    &pools.noise.salt
}

/// Each list of `parsed`: its path, its length and the most it may hold.
pub(super) fn caps(parsed: &WorldgenFragment) -> Vec<(&'static str, usize, usize)> {
    let mut caps = vec![("without", parsed.without.len(), LandPart::ALL.len())];
    if let Some(courses) = &parsed.courses {
        caps.extend([
            ("courses.heads", courses.heads.len(), MAX_COURSE_HEADS),
            ("courses.pools", courses.pools.len(), MAX_COURSE_POOLS),
            ("courses.mouths", courses.mouths.len(), MAX_COURSE_MOUTHS),
            (
                "courses.disable",
                courses.disable.len(),
                MAX_COURSE_HEADS + MAX_COURSE_POOLS + MAX_COURSE_MOUTHS,
            ),
        ]);
    }
    if let Some(geology) = &parsed.geology {
        caps.extend([
            ("geology.rocks", geology.rocks.len(), MAX_ROCKS),
            ("geology.provinces", geology.provinces.len(), MAX_PROVINCES),
            ("geology.disable", geology.disable.len(), MAX_PROVINCES),
        ]);
    }
    if let Some(caves) = &parsed.caves {
        caps.extend([
            ("caves.terms", caves.terms.len(), MAX_CAVE_TERMS),
            ("caves.biomes", caves.biomes.len(), MAX_CAVE_BIOMES),
            ("caves.pools", caves.pools.len(), MAX_CAVE_POOLS),
            (
                "caves.disable",
                caves.disable.len(),
                MAX_CAVE_TERMS + MAX_CAVE_BIOMES + MAX_CAVE_POOLS,
            ),
        ]);
    }
    caps
}

/// What the fragments read so far do to the land.
#[derive(Default)]
pub(super) struct LandChanges {
    /// Who wrote each value, by its path (`courses.width`), and each entry of a list, by its key
    /// (`courses.ns:kind`, `caves.ns:salt`).
    written: Written,
    /// Who took each part away, by its path.
    taken: Written,
    /// With their files.
    courses: Vec<(String, CourseChanges)>,
    caves: Vec<(String, CaveChanges)>,
    geology: Vec<(String, GeologyChanges)>,
}

impl LandChanges {
    /// Takes what `parsed` does to the land out of it: its values are written in `merged`, the
    /// rest waits for [`Self::finish`]. `base` is the game pack's file: what is new is judged
    /// against it, never against the packs loaded before. Returns what is refused.
    pub(super) fn collect(
        &mut self,
        parsed: &mut WorldgenFragment,
        fragment: &FragmentSource<'_>,
        base: &WorldgenSettings,
        merged: &mut WorldgenSettings,
    ) -> Vec<String> {
        let mut refused = Vec::new();
        if let Some(floor) = &parsed.floor {
            let kept = base.floor.as_ref().map(|floor| floor.salt.as_str());
            refused.extend(foreign_salt("floor.salt", &floor.salt, kept, fragment));
        }
        if let Some(overhang) = &parsed.overhang {
            let kept = Some(base.shape.overhang.noise.salt.as_str());
            let salt = &overhang.noise.salt;
            refused.extend(foreign_salt("overhang.noise.salt", salt, kept, fragment));
        }
        // One statement a value: its path, what the pack writes, where it goes.
        let mut write = Write {
            written: &mut self.written,
            fragment,
            refused: &mut refused,
        };
        write.over("sea_level", parsed.sea_level.take(), &mut merged.sea_level);
        write.over("sea", parsed.sea.take().map(Some), &mut merged.sea);
        write.over(
            "default_block",
            parsed.default_block.take(),
            &mut merged.default_block,
        );
        write.over(
            "shore_block",
            parsed.shore_block.take(),
            &mut merged.shore_block,
        );
        write.over(
            "surface_depth",
            parsed.surface_depth.take(),
            &mut merged.surface_depth,
        );
        write.over("floor", parsed.floor.take().map(Some), &mut merged.floor);
        write.over(
            "overhang",
            parsed.overhang.take(),
            &mut merged.shape.overhang,
        );
        for part in std::mem::take(&mut parsed.without) {
            let claimed = self.taken.claim("the removal of", part.path(), fragment);
            refused.extend(claimed.err());
        }
        if let Some(changes) = parsed.courses.take() {
            refused.extend(self.claim_courses(&changes, fragment, base.courses.as_ref()));
            self.courses.push((fragment.file.to_owned(), changes));
        }
        if let Some(changes) = parsed.caves.take() {
            refused.extend(self.claim_caves(&changes, fragment, base.caves.as_ref()));
            self.caves.push((fragment.file.to_owned(), changes));
        }
        if let Some(changes) = parsed.geology.take() {
            refused.extend(self.claim_geology(&changes, fragment, base.geology.as_ref()));
            self.geology.push((fragment.file.to_owned(), changes));
        }
        refused
    }

    /// Claims what `changes` writes for its pack; returns what is refused.
    fn claim_courses(
        &mut self,
        changes: &CourseChanges,
        fragment: &FragmentSource<'_>,
        base: Option<&CourseSettings>,
    ) -> Vec<String> {
        let mut refused = Vec::new();
        if let Some(salt) = &changes.salt {
            let kept = base.map(|courses| courses.salt.as_str());
            refused.extend(foreign_salt("courses.salt", salt, kept, fragment));
        }
        for (i, head) in changes.heads.iter().enumerate() {
            let known =
                base.is_some_and(|courses| courses.heads.iter().any(|old| old.name == head.name));
            if head.name.is_empty() {
                refused.push(format!("`courses.heads[{i}]` has no `name`"));
            } else if !known {
                refused.extend(fragment.own("kind of course head", &head.name).err());
            }
        }
        for (i, pool) in changes.pools.iter().enumerate() {
            let known =
                base.is_some_and(|courses| courses.pools.iter().any(|old| old.name == pool.name));
            if pool.name.is_empty() {
                refused.push(format!("`courses.pools[{i}]` has no `name`"));
            } else if !known {
                refused.extend(fragment.own("kind of pool", &pool.name).err());
            }
        }
        for (i, mouth) in changes.mouths.iter().enumerate() {
            let known =
                base.is_some_and(|courses| courses.mouths.iter().any(|old| old.name == mouth.name));
            if mouth.name.is_empty() {
                refused.push(format!("`courses.mouths[{i}]` has no `name`"));
            } else if !known {
                refused.extend(fragment.own("kind of mouth", &mouth.name).err());
            }
        }
        let heads = changes.heads.iter().map(head_key);
        let names = heads.chain(changes.pools.iter().map(pool_key));
        let names = names.chain(changes.mouths.iter().map(mouth_key));
        let names = names.chain(changes.disable.iter().map(String::as_str));
        for name in changes.written().into_iter().chain(names) {
            // Without a name, refused above or in `finish`.
            if !name.is_empty() {
                let path = format!("courses.{name}");
                refused.extend(self.written.claim("value", &path, fragment).err());
            }
        }
        refused
    }

    /// Claims what `changes` writes for its pack; returns what is refused.
    fn claim_geology(
        &mut self,
        changes: &GeologyChanges,
        fragment: &FragmentSource<'_>,
        base: Option<&GeologySettings>,
    ) -> Vec<String> {
        let mut refused = Vec::new();
        for province in &changes.provinces {
            let mut known = base.into_iter().flat_map(|geology| &geology.provinces);
            if !known.any(|old| old.name == province.name) {
                refused.extend(fragment.own("province", &province.name).err());
            }
        }
        let values = [
            ("axes", changes.axes.is_some()),
            ("fold", changes.fold.is_some()),
        ];
        let values = values.into_iter().filter(|&(_, written)| written);
        let mut written: Vec<String> = values.map(|(name, _)| name.to_owned()).collect();
        let provinces = changes.provinces.iter().map(province_key);
        let provinces = provinces.chain(changes.disable.iter().map(String::as_str));
        written.extend(provinces.map(str::to_owned));
        // What one block becomes in one rock is one pack's.
        for rock in &changes.rocks {
            written.extend(
                rock.veins
                    .keys()
                    .map(|vein| format!("{}/{vein}", rock.block)),
            );
        }
        for name in written {
            let path = format!("geology.{name}");
            refused.extend(self.written.claim("value", &path, fragment).err());
        }
        refused
    }

    /// Claims what `changes` writes for its pack; returns what is refused.
    fn claim_caves(
        &mut self,
        changes: &CaveChanges,
        fragment: &FragmentSource<'_>,
        base: Option<&CaveSettings>,
    ) -> Vec<String> {
        let mut refused = Vec::new();
        for biome in &changes.biomes {
            let known =
                base.is_some_and(|caves| caves.biomes.iter().any(|old| old.name == biome.name));
            if !known {
                refused.extend(fragment.own("cave biome", &biome.name).err());
            }
        }
        // Every salt of what it writes, and of what that replaces: these it may keep.
        let new = CaveSettings {
            region: changes.region.clone(),
            terms: changes.terms.clone(),
            biomes: changes.biomes.clone(),
            entrances: changes.entrances.clone(),
            pools: changes.pools.clone(),
            ..empty_caves(CaveBand {
                bottom: 0,
                clearance: 1,
            })
        };
        let replaced = base.map(|base| CaveSettings {
            region: base.region.clone().filter(|_| changes.region.is_some()),
            terms: those_replaced(&base.terms, &changes.terms, term_key),
            biomes: those_replaced(&base.biomes, &changes.biomes, biome_key),
            entrances: base
                .entrances
                .clone()
                .filter(|_| changes.entrances.is_some()),
            pools: those_replaced(&base.pools, &changes.pools, pools_key),
            ..empty_caves(base.band)
        });
        let kept = replaced
            .as_ref()
            .map(CaveSettings::salts)
            .unwrap_or_default();
        for (at, salt) in new.salts() {
            if !kept.iter().any(|&(_, kept)| kept == salt) {
                refused.extend(fragment.own(&at, salt).err());
            }
        }

        let values = [
            ("band", changes.band.is_some()),
            ("region", changes.region.is_some()),
            ("entrances", changes.entrances.is_some()),
        ];
        let values = values
            .into_iter()
            .filter_map(|(name, written)| written.then_some(name));
        let terms = changes.terms.iter().map(term_key);
        let keys = terms
            .chain(changes.biomes.iter().map(biome_key))
            .chain(changes.pools.iter().map(pools_key))
            .chain(changes.disable.iter().map(String::as_str));
        for name in values.chain(keys) {
            let path = format!("caves.{name}");
            refused.extend(self.written.claim("value", &path, fragment).err());
        }
        refused
    }

    /// Puts the courses and the caves together in `merged` and takes the parts away, once every
    /// fragment is read.
    pub(super) fn finish(self, merged: &mut WorldgenSettings) -> Vec<ContentError> {
        let mut errors = Vec::new();
        merged.courses = merge_courses(merged.courses.take(), self.courses, &mut errors);
        merged.caves = merge_caves(merged.caves.take(), self.caves, &mut errors);
        merged.geology = merge_geology(merged.geology.take(), self.geology, &mut errors);
        for part in LandPart::ALL {
            let path = part.path();
            let Some((_, file)) = self.taken.0.get(path) else {
                continue;
            };
            // By file, for each to be named once.
            let written = self.written.0.iter();
            let taken = self.taken.0.iter().filter(|(other, _)| *other != path);
            let changed: BTreeMap<&String, &String> = written
                .chain(taken)
                .filter(|(other, _)| part.covers(other))
                .map(|(other, (_, by))| (by, other))
                .collect();
            for (by, other) in &changed {
                errors.push(refusal(
                    file,
                    format!(
                        "`{path}` is taken away by {file} and `{other}` changed by {by}: one of the two must go"
                    ),
                ));
            }
            if changed.is_empty() && !part.is_in(merged) {
                errors.push(refusal(
                    file,
                    format!("`without` takes `{path}` away, which is not there"),
                ));
            }
        }
        // Once each was judged: one may lie inside another.
        for part in LandPart::ALL {
            if self.taken.0.contains_key(part.path()) {
                part.take_from(merged);
            }
        }
        errors
    }
}

/// Writes values of the land over, each claimed for the pack of `fragment`.
struct Write<'a> {
    written: &'a mut Written,
    fragment: &'a FragmentSource<'a>,
    refused: &'a mut Vec<String>,
}

impl Write<'_> {
    fn over<T>(&mut self, path: &str, value: Option<T>, slot: &mut T) {
        if let Some(value) = value {
            let claimed = self.written.claim("value", path, self.fragment);
            self.refused.extend(claimed.err());
            *slot = value;
        }
    }
}

fn refusal(file: &str, message: String) -> ContentError {
    ContentError::WorldgenFragment {
        file: file.to_owned(),
        message,
    }
}

/// Why `salt`, at the path `at`, is refused: it is neither the one it replaces, `kept`, nor in
/// the pack's namespace.
fn foreign_salt(
    at: &str,
    salt: &str,
    kept: Option<&str>,
    fragment: &FragmentSource<'_>,
) -> Option<String> {
    if kept == Some(salt) {
        return None;
    }
    fragment.own(at, salt).err()
}

/// Those of `known` that one of `changed` replaces.
fn those_replaced<T: Clone>(known: &[T], changed: &[T], key: fn(&T) -> &str) -> Vec<T> {
    known
        .iter()
        .filter(|old| changed.iter().any(|new| key(new) == key(old)))
        .cloned()
        .collect()
}

/// `known` with `changed`: an entry with the key of one already there takes its place, the others
/// come after, in the order of their keys.
fn merge_list<T>(known: &mut Vec<T>, changed: Vec<T>, key: fn(&T) -> &str) {
    let mut added = Vec::new();
    for new in changed {
        match known.iter_mut().find(|old| key(old) == key(&new)) {
            Some(old) => *old = new,
            None => added.push(new),
        }
    }
    added.sort_by(|a, b| key(a).cmp(key(b)));
    known.extend(added);
}

/// Takes what is called `name` out of `known`. Whether there was any, or is any in `changed`:
/// two files then write the same name, which is refused already.
fn take_out<T>(known: &mut Vec<T>, changed: &[T], name: &str, key: fn(&T) -> &str) -> bool {
    let before = known.len();
    known.retain(|old| key(old) != name);
    known.len() < before || changed.iter().any(|new| key(new) == name)
}

/// The packs that change a part no pack has yet left `missing` out.
fn incomplete<T>(part: &str, changes: &[(String, T)], missing: &[&str]) -> ContentError {
    let files: Vec<&str> = changes.iter().map(|(file, _)| file.as_str()).collect();
    refusal(
        &files.join(" and "),
        format!(
            "no pack has {part} yet, so `{part}` must also give `{}`",
            missing.join("`, `")
        ),
    )
}

fn merge_courses(
    known: Option<CourseSettings>,
    changes: Vec<(String, CourseChanges)>,
    errors: &mut Vec<ContentError>,
) -> Option<CourseSettings> {
    if changes.is_empty() {
        return known;
    }
    let mut courses = match known {
        Some(courses) => courses,
        None => {
            let given: Vec<&str> = changes
                .iter()
                .flat_map(|(_, change)| change.written())
                .collect();
            let missing: Vec<&str> = REQUIRED
                .into_iter()
                .filter(|field| !given.contains(field))
                .collect();
            if !missing.is_empty() {
                errors.push(incomplete("courses", &changes, &missing));
                return None;
            }
            blank_courses()
        }
    };
    let (mut heads, mut pools, mut mouths) = (Vec::new(), Vec::new(), Vec::new());
    let mut disabled = Vec::new();
    for (file, mut change) in changes {
        heads.append(&mut change.heads);
        pools.append(&mut change.pools);
        mouths.append(&mut change.mouths);
        disabled.extend(change.disable.drain(..).map(|name| (file.clone(), name)));
        change.write_over(&mut courses);
    }
    for (file, name) in disabled {
        // A kind without a name stays as it is.
        let there = !name.is_empty()
            && [
                take_out(&mut courses.heads, &heads, &name, head_key),
                take_out(&mut courses.pools, &pools, &name, pool_key),
                take_out(&mut courses.mouths, &mouths, &name, mouth_key),
            ]
            .contains(&true);
        if !there {
            errors.push(refusal(
                &file,
                format!("`courses.disable` names `{name}`, which no kind of pool nor of mouth has"),
            ));
        }
    }
    merge_list(&mut courses.heads, heads, head_key);
    merge_list(&mut courses.pools, pools, pool_key);
    merge_list(&mut courses.mouths, mouths, mouth_key);
    Some(courses)
}

fn merge_caves(
    known: Option<CaveSettings>,
    changes: Vec<(String, CaveChanges)>,
    errors: &mut Vec<ContentError>,
) -> Option<CaveSettings> {
    if changes.is_empty() {
        return known;
    }
    let mut caves = match known {
        Some(caves) => caves,
        None => {
            let band = changes.iter().find_map(|(_, change)| change.band);
            let carved = changes.iter().any(|(_, change)| !change.terms.is_empty());
            match (band, carved) {
                (Some(band), true) => empty_caves(band),
                (band, _) => {
                    let missing: Vec<&str> = [("band", band.is_some()), ("terms", carved)]
                        .into_iter()
                        .filter_map(|(name, given)| (!given).then_some(name))
                        .collect();
                    errors.push(incomplete("caves", &changes, &missing));
                    return None;
                }
            }
        }
    };
    let (mut terms, mut biomes, mut pools) = (Vec::new(), Vec::new(), Vec::new());
    let mut disabled = Vec::new();
    for (file, change) in changes {
        caves.band = change.band.unwrap_or(caves.band);
        caves.region = change.region.or(caves.region);
        caves.entrances = change.entrances.or(caves.entrances);
        terms.extend(change.terms);
        biomes.extend(change.biomes);
        pools.extend(change.pools);
        disabled.extend(change.disable.into_iter().map(|key| (file.clone(), key)));
    }
    for (file, key) in disabled {
        // Each list is asked: `any` would stop at the first.
        let there = [
            take_out(&mut caves.terms, &terms, &key, term_key),
            take_out(&mut caves.biomes, &biomes, &key, biome_key),
            take_out(&mut caves.pools, &pools, &key, pools_key),
        ];
        if !there.contains(&true) {
            errors.push(refusal(
                &file,
                format!("`caves.disable` names `{key}`, which nothing in the caves has"),
            ));
        }
    }
    merge_list(&mut caves.terms, terms, term_key);
    merge_list(&mut caves.biomes, biomes, biome_key);
    merge_list(&mut caves.pools, pools, pools_key);
    Some(caves)
}

fn merge_geology(
    known: Option<GeologySettings>,
    changes: Vec<(String, GeologyChanges)>,
    errors: &mut Vec<ContentError>,
) -> Option<GeologySettings> {
    if changes.is_empty() {
        return known;
    }
    let mut geology = match known {
        Some(geology) => geology,
        None => {
            let axes = changes.iter().find_map(|(_, change)| change.axes.clone());
            let laid = changes
                .iter()
                .any(|(_, change)| !change.provinces.is_empty());
            let (Some(axes), true) = (axes.clone(), laid) else {
                let missing: Vec<&str> = [("axes", axes.is_some()), ("provinces", laid)]
                    .into_iter()
                    .filter_map(|(name, given)| (!given).then_some(name))
                    .collect();
                errors.push(incomplete("geology", &changes, &missing));
                return None;
            };
            GeologySettings {
                axes,
                fold: None,
                rocks: Vec::new(),
                provinces: Vec::new(),
            }
        }
    };
    let (mut provinces, mut rocks, mut disabled) = (Vec::new(), Vec::new(), Vec::new());
    for (file, change) in changes {
        geology.axes = change.axes.unwrap_or(geology.axes);
        geology.fold = change.fold.or(geology.fold);
        provinces.extend(change.provinces);
        rocks.extend(change.rocks);
        disabled.extend(change.disable.into_iter().map(|name| (file.clone(), name)));
    }
    for (file, name) in disabled {
        if !take_out(&mut geology.provinces, &provinces, &name, province_key) {
            errors.push(refusal(
                &file,
                format!("`geology.disable` names `{name}`, which no province has"),
            ));
        }
    }
    merge_list(&mut geology.provinces, provinces, province_key);
    // Whatever the packs' order: a rock nobody had yet comes after the others, by name.
    rocks.sort_by(|a, b| a.block.cmp(&b.block));
    for rock in rocks {
        let mut there = geology.rocks.iter_mut();
        match there.find(|old| old.block == rock.block) {
            Some(old) => old.veins.extend(rock.veins),
            None => geology.rocks.push(rock),
        }
    }
    Some(geology)
}

#[cfg(test)]
mod tests;
