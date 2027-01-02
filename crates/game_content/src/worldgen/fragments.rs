//! Worldgen fragments (`docs/specs/forests.md`): how a pack other than the
//! game pack adds biomes, feature programs, kinds and placements, and changes the land, its
//! courses and its caves, without editing the game pack's `worldgen.ron`. A pack ships
//! `world/worldgen/<name>.ron` files ([`WorldgenFragment`]); the server merges them into the game
//! pack's settings in the packs' load order
//! ([`merge_worldgen`]), and a world keeps the fragments it was created with, so a mod
//! installed later never changes its generation.
//!
//! Rules: every name a fragment adds (biome, program library, kind, the salt of a new placement,
//! scatter or grove) is in its pack's namespace, so packs cannot collide by accident; a placement
//! or a scatter with the salt of one already there replaces it, `disable` removes either by salt,
//! and two fragments touching one salt (replacing or disabling it) are refused, naming both,
//! never settled by load order. Biomes, kinds and surface rules follow the same rules, by name;
//! fields too, but none is removed. What still names a biome or a kind taken away is refused: a
//! pack that removes one also changes or removes what was made of it. A program library is never
//! overwritten: a kind is replaced by one that names another. What packs do to the terrain's
//! shape is a list of changes (`ShapeChange`), applied together in an order the packs' load order
//! has no part in. Kinds of veins are added, replaced and disabled by salt, as scatters. The values
//! the land has once, the courses and the caves are written over, added to or taken away (`land`,
//! `docs/specs/worldgen.md`), each by one pack. The merged settings are validated whole
//! (`validate_worldgen`): the caps (kinds, placements, biomes, the work per chunk column) bound
//! what every pack adds together.

use std::collections::BTreeMap;

use game_voxel::BlockRegistry;
use serde::Deserialize;

use super::features::{MAX_KINDS, MAX_LIBRARIES, MAX_PLACEMENTS, MAX_SCATTERS};
use super::fields::{self, FieldNode, MAX_FIELD_NODES, ShapeChange, ShapeRanges};
use super::surface::{MAX_SURFACE_RULES, SurfaceRule};
use super::veins::{MAX_VEINS, VeinSettings};
use super::{
    BiomeSettings, FeatureKind, FeaturePlacement, FeatureScatter, FloorSettings, Groves,
    MAX_BIOMES, OverhangSettings, SeaSettings, WorldgenSettings, validate_worldgen,
};
use crate::{ContentError, LoadError, parse_ron};

mod land;

pub use land::{CaveChanges, CourseChanges, GeologyChanges, LandPart};

/// What names the land every world has, where a file names realms: no file of `world/realms/` is called so.
pub const MAIN_REALM: &str = "main";

/// At most this many changes to the shape in one fragment.
const MAX_SHAPE_CHANGES: usize = 64;

/// One `world/worldgen/<name>.ron` file of a pack. Every list may be left out.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldgenFragment {
    /// The realms whose land it changes, 64 at most: `name` of this pack or `pack:name`, files of `world/realms/` whose
    /// `generation` is a `land`, and `main` for the land every world has. Without it, `main` alone. A realm keeps the land it
    /// was made with, as a world does: what changes it since is for the worlds where it was never opened.
    #[serde(default)]
    pub realms: Vec<String>,
    /// Biomes added (names in the pack's namespace); a `spread` box keeps them from moving
    /// the others' borders inside it. One with the name of a biome already there replaces it,
    /// whole.
    #[serde(default)]
    pub biomes: Vec<BiomeSettings>,
    /// Program libraries added, as `worldgen.ron`'s (`cargo xtask grow` can write them
    /// between its markers in a fragment too).
    #[serde(default)]
    pub programs: BTreeMap<String, Vec<Vec<String>>>,
    /// Feature kinds added; one with the name of a kind already there replaces it, whole, in
    /// every placement that names it.
    #[serde(default)]
    pub kinds: Vec<FeatureKind>,
    /// Placements added; one with the salt of a placement already there replaces it.
    #[serde(default)]
    pub placements: Vec<FeaturePlacement>,
    /// Scatters added, after those already there; one with the salt of a scatter already there
    /// replaces it.
    #[serde(default)]
    pub scatters: Vec<FeatureScatter>,
    /// Kinds of veins added, after those already there; one with the salt of a kind already there
    /// replaces it, in its place.
    #[serde(default)]
    pub veins: Vec<VeinSettings>,
    /// Placements, scatters and veins removed, by salt; biomes, kinds and surface rules, by name.
    /// Everything of that name goes.
    #[serde(default)]
    pub disable: Vec<String>,
    /// Fields added (names in the pack's namespace); one with the name of a field of the game
    /// pack replaces it, everywhere it is read.
    #[serde(default, deserialize_with = "fields::named_fields")]
    pub fields: BTreeMap<String, FieldNode>,
    /// What the pack does to the terrain's shape.
    #[serde(default)]
    pub shape: Vec<ShapeChange>,
    /// What the pack does to it once the courses are found, by fields that may read them: added to what is
    /// there. To undo one of another pack's, its field is written over.
    #[serde(default)]
    pub course_relief: Vec<ShapeChange>,
    /// Wider ranges for the shape's slots: a land higher or deeper than the game pack's.
    #[serde(default)]
    pub ranges: ShapeRanges,
    /// Surface rules added; one with the name of a rule already there replaces it.
    #[serde(default)]
    pub surface: Vec<SurfaceRule>,
    /// Values of the land written over, as in `worldgen.ron` but each a `Some(..)`: every column
    /// has them, so one pack at most writes each.
    #[serde(default)]
    pub sea_level: Option<i32>,
    /// The sea's fluid.
    #[serde(default)]
    pub sea: Option<SeaSettings>,
    /// The solid block below the surface layers, by name.
    #[serde(default)]
    pub default_block: Option<String>,
    /// The top and filler of the columns at the sea's level or below, by name.
    #[serde(default)]
    pub shore_block: Option<String>,
    /// How many solid blocks the surface layers take, the top one included.
    #[serde(default)]
    pub surface_depth: Option<i32>,
    /// The layers at the bottom of the world.
    #[serde(default)]
    pub floor: Option<FloorSettings>,
    /// The `overhang` of `worldgen.ron`'s `shape`.
    #[serde(default)]
    pub overhang: Option<OverhangSettings>,
    /// Parts of the land taken away.
    #[serde(default)]
    pub without: Vec<LandPart>,
    /// What changes in the courses; in a world without, what packs write must be whole.
    #[serde(default)]
    pub courses: Option<CourseChanges>,
    /// What changes in the rocks under the land; in a world without, at least `axes` and a province.
    #[serde(default)]
    pub geology: Option<GeologyChanges>,
    /// What changes in the caves; in a world without, at least a `band` and a term.
    #[serde(default)]
    pub caves: Option<CaveChanges>,
}

/// One fragment's text and where it comes from.
#[derive(Clone, Copy, Debug)]
pub struct FragmentSource<'a> {
    /// The pack it belongs to: its namespace.
    pub pack: &'a str,
    /// The file, as messages name it (`mymod/world/worldgen/features.ron`).
    pub file: &'a str,
    pub text: &'a str,
}

impl FragmentSource<'_> {
    /// The realms whose land it changes, by their whole names. One that cannot be read is taken to be the main one's, whose
    /// merge says what is wrong with it.
    #[must_use]
    pub fn realms(&self) -> Vec<String> {
        let read = parse_ron::<WorldgenFragment>(self.text);
        let named = read.map(|read| read.realms).unwrap_or_default();
        if named.is_empty() {
            return vec![MAIN_REALM.to_owned()];
        }
        let whole = |name: String| {
            if name == MAIN_REALM || name.contains(':') {
                name
            } else {
                format!("{}:{name}", self.pack)
            }
        };
        named.into_iter().map(whole).collect()
    }

    /// Whether it changes the land of `realm`, a whole name or [`MAIN_REALM`].
    #[must_use]
    pub fn changes(&self, realm: &str) -> bool {
        self.realms().iter().any(|name| name == realm)
    }

    /// Refuses a name outside the pack's namespace.
    fn own(&self, what: &str, name: &str) -> Result<(), String> {
        if name.split_once(':').is_some_and(|(ns, _)| ns == self.pack) {
            return Ok(());
        }
        Err(format!(
            "the {what} `{name}` is not in the pack's namespace `{}:`",
            self.pack
        ))
    }
}

/// The pack and the file that wrote each name: a name is written once.
#[derive(Default)]
struct Written(BTreeMap<String, (String, String)>);

impl Written {
    fn claim(
        &mut self,
        what: &str,
        name: &str,
        fragment: &FragmentSource<'_>,
    ) -> Result<(), String> {
        match self.0.get(name) {
            Some((pack, first)) if pack == fragment.pack => {
                Err(format!("{what} `{name}` is already written in {first}"))
            }
            Some((_, first)) => Err(format!(
                "{what} `{name}` is written by both {first} and {}: one pack must leave it",
                fragment.file
            )),
            None => {
                self.0.insert(
                    name.to_owned(),
                    (fragment.pack.to_owned(), fragment.file.to_owned()),
                );
                Ok(())
            }
        }
    }

    /// Claims the removal of `name`, if there is one to remove (`taken`) or a pack loaded before
    /// wrote or removed it. Whether there was.
    fn claim_removal(
        &mut self,
        what: &str,
        name: &str,
        taken: bool,
        fragment: &FragmentSource<'_>,
    ) -> Result<bool, String> {
        if taken || self.0.contains_key(name) {
            self.claim(what, name, fragment).map(|()| true)
        } else {
            Ok(false)
        }
    }
}

/// Puts `new` in `known`: in the place of the one with its key, else at the end.
fn put<T>(known: &mut Vec<T>, new: T, key: fn(&T) -> &str) {
    match known.iter_mut().find(|old| key(old) == key(&new)) {
        Some(old) => *old = new,
        None => known.push(new),
    }
}

/// Takes what has the key `name` out of `known`. Whether there was any.
fn take_out<T>(known: &mut Vec<T>, name: &str, key: fn(&T) -> &str) -> bool {
    let before = known.len();
    known.retain(|old| key(old) != name);
    known.len() < before
}

fn placement_key(placement: &FeaturePlacement) -> &str {
    &placement.salt
}

fn scatter_key(scatter: &FeatureScatter) -> &str {
    &scatter.salt
}

fn vein_key(vein: &VeinSettings) -> &str {
    &vein.salt
}

fn biome_key(biome: &BiomeSettings) -> &str {
    &biome.name
}

fn kind_key(kind: &FeatureKind) -> &str {
    &kind.name
}

fn rule_key(rule: &SurfaceRule) -> &str {
    &rule.name
}

/// The name of the pack file `name` of its `world/worldgen/` folder (`<pack>/world/worldgen/<name>`), or why
/// it is none: `[a-z0-9_]+.ron` directly in the folder, as for blocks (a `.orig` copy is never
/// merged unseen).
pub fn fragment_file(pack: &str, name: &str) -> Result<String, String> {
    let valid = name.strip_suffix(".ron").is_some_and(|stem| {
        !stem.is_empty()
            && stem
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    });
    let file = format!("{pack}/world/worldgen/{name}");
    if valid {
        Ok(file)
    } else {
        Err(format!(
            "{file}: invalid file name, expected `[a-z0-9_]+.ron` directly in the folder"
        ))
    }
}

/// `base` with `fragments` merged in order (the packs' load order), validated whole against
/// `registry`; every error of every fragment at once. Those of its realm alone are to be given ([`FragmentSource::changes`]).
pub fn merge_worldgen(
    base: &WorldgenSettings,
    fragments: &[FragmentSource<'_>],
    registry: &BlockRegistry,
) -> Result<WorldgenSettings, LoadError> {
    let mut merged = base.clone();
    let mut errors = Vec::new();
    // The pack (and file) that added, replaced or disabled each salt: another pack changing it
    // is a conflict, naming both files, whatever their load order.
    let mut touched: BTreeMap<String, (String, String)> = BTreeMap::new();
    // The same for each field, and each surface rule, biome and kind.
    let mut written = Written::default();
    let mut covered = Written::default();
    let mut lived = Written::default();
    let mut grown = Written::default();
    let mut changes: Vec<(String, ShapeChange)> = Vec::new();
    let mut land = land::LandChanges::default();
    for fragment in fragments {
        let mut parsed: WorldgenFragment = match parse_ron(fragment.text) {
            Ok(parsed) => parsed,
            Err(error) => {
                errors.push(ContentError::WorldgenFragment {
                    file: fragment.file.to_owned(),
                    message: error.to_string(),
                });
                continue;
            }
        };
        let mut problem = |message: String| {
            errors.push(ContentError::WorldgenFragment {
                file: fragment.file.to_owned(),
                message,
            });
        };
        // Each list within its cap before any merge work (a hostile pack's long lists cost
        // nothing more): the merged whole is checked again by `validate_worldgen`.
        let caps = [
            ("biomes", parsed.biomes.len(), MAX_BIOMES),
            ("programs", parsed.programs.len(), MAX_LIBRARIES),
            ("kinds", parsed.kinds.len(), MAX_KINDS),
            ("placements", parsed.placements.len(), MAX_PLACEMENTS),
            ("scatters", parsed.scatters.len(), MAX_SCATTERS),
            ("veins", parsed.veins.len(), MAX_VEINS),
            (
                "disable",
                parsed.disable.len(),
                MAX_PLACEMENTS + MAX_SCATTERS + MAX_VEINS,
            ),
            ("fields", parsed.fields.len(), MAX_FIELD_NODES),
            ("shape", parsed.shape.len(), MAX_SHAPE_CHANGES),
            (
                "course_relief",
                parsed.course_relief.len(),
                MAX_SHAPE_CHANGES,
            ),
            ("surface", parsed.surface.len(), MAX_SURFACE_RULES),
        ];
        let mut caps = caps.into_iter().chain(land::caps(&parsed));
        if let Some((what, len, cap)) = caps.find(|&(_, len, cap)| len > cap) {
            problem(format!("`{what}` holds {len} entries, past {cap}"));
            continue;
        }
        for message in land.collect(&mut parsed, fragment, base, &mut merged) {
            problem(message);
        }
        let mut names: Vec<(&str, &str)> = Vec::new();
        let known = &merged.biomes;
        let new = |b: &&BiomeSettings| !known.iter().any(|old| old.name == b.name);
        let added = parsed.biomes.iter().filter(new);
        names.extend(added.map(|b| ("biome", b.name.as_str())));
        names.extend(
            parsed
                .programs
                .keys()
                .map(|n| ("program library", n.as_str())),
        );
        let known = &merged.features.kinds;
        let new = |k: &&FeatureKind| !known.iter().any(|old| old.name == k.name);
        let added = parsed.kinds.iter().filter(new);
        names.extend(added.map(|k| ("kind", k.name.as_str())));
        // A new field's salts are the pack's; a replacement may keep those of the field it
        // replaces.
        let mut kept_salts: Vec<(String, &String)> = Vec::new();
        let mut field_salts: Vec<(String, &String)> = Vec::new();
        for (name, node) in &parsed.fields {
            match merged.fields.get(name) {
                None => names.push(("field (that no pack loaded before has to replace)", name)),
                Some(replaced) => {
                    fields::written_salts(replaced, "", &mut kept_salts);
                    // The salt of a noise that leaves it out.
                    kept_salts.push((String::new(), name));
                }
            }
            fields::written_salts(node, "", &mut field_salts);
        }
        for rule in &parsed.surface {
            if !merged.surface.iter().any(|known| known.name == rule.name) {
                names.push((
                    "surface rule (that no pack loaded before has to replace)",
                    &rule.name,
                ));
            }
        }
        for (_, salt) in field_salts {
            if !kept_salts.iter().any(|&(_, kept)| kept == salt) {
                names.push(("noise salt", salt));
            }
        }
        // A new placement's salts are the pack's; a replacement keeps the salt it replaces
        // (another pack's) and may keep its grove salt. A scatter's and a vein's likewise.
        let mut salts = std::collections::BTreeSet::new();
        let features = &merged.features;
        let known: Vec<Sown<'_>> =
            sown_in(&features.placements, &features.scatters, &merged.veins).collect();
        for (what, salt, noise) in sown_in(&parsed.placements, &parsed.scatters, &parsed.veins) {
            if !salts.insert(salt) {
                problem(format!("{what} `{salt}` is given twice in the file"));
            }
            let replaced = known
                .iter()
                .find(|&&(known, held, _)| (known, held) == (what, salt));
            let (own, its_noise) = match what {
                "scatter" => ("scatter salt", "grove salt"),
                "vein" => ("vein salt", "vein region salt"),
                _ => ("placement salt", "grove salt"),
            };
            if replaced.is_none() {
                names.push((own, salt));
            }
            if let Some(noise) = noise
                && replaced.and_then(|&(.., held)| held) != Some(noise)
            {
                names.push((its_noise, noise));
            }
        }
        for (what, name) in names {
            if let Err(e) = fragment.own(what, name) {
                problem(e);
            }
        }
        // New names only: a library already there is never overwritten.
        for name in parsed.programs.keys() {
            if merged.features.programs.contains_key(name) {
                problem(format!("program library `{name}` is already defined"));
            }
        }
        // A pack may change its own placements in any of its files.
        let mut claim = |salt: &str, problem: &mut dyn FnMut(String)| match touched.get(salt) {
            Some((pack, first)) if pack != fragment.pack => problem(format!(
                "`{salt}` is changed by both {first} and {}: one pack must leave it",
                fragment.file
            )),
            Some(_) => {}
            None => {
                touched.insert(
                    salt.to_owned(),
                    (fragment.pack.to_owned(), fragment.file.to_owned()),
                );
            }
        };
        for name in &parsed.disable {
            let features = &mut merged.features;
            let sown = [
                take_out(&mut features.placements, name, placement_key),
                take_out(&mut features.scatters, name, scatter_key),
                take_out(&mut merged.veins, name, vein_key),
            ]
            .contains(&true);
            if sown {
                claim(name, &mut problem);
            }
            let kind = take_out(&mut features.kinds, name, kind_key);
            let biome = take_out(&mut merged.biomes, name, biome_key);
            let rule = take_out(&mut merged.surface, name, rule_key);
            let mut there = sown;
            for (what, taken, by) in [
                ("biome", biome, &mut lived),
                ("kind", kind, &mut grown),
                ("surface rule", rule, &mut covered),
            ] {
                match by.claim_removal(what, name, taken, fragment) {
                    Ok(removed) => there |= removed,
                    Err(e) => {
                        there = true;
                        problem(e);
                    }
                }
            }
            if !there {
                problem(format!(
                    "`disable` names `{name}`, which no placement, scatter, vein, biome, kind or \
                     surface rule has"
                ));
            }
        }
        for name in parsed.fields.keys() {
            if let Err(e) = written.claim("field", name, fragment) {
                problem(e);
            }
        }
        for rule in parsed.surface {
            if let Err(e) = covered.claim("surface rule", &rule.name, fragment) {
                problem(e);
            }
            put(&mut merged.surface, rule, rule_key);
        }
        for biome in parsed.biomes {
            if let Err(e) = lived.claim("biome", &biome.name, fragment) {
                problem(e);
            }
            put(&mut merged.biomes, biome, biome_key);
        }
        for kind in parsed.kinds {
            if let Err(e) = grown.claim("kind", &kind.name, fragment) {
                problem(e);
            }
            put(&mut merged.features.kinds, kind, kind_key);
        }
        merged.fields.extend(parsed.fields);
        parsed.ranges.widen(&mut merged.shape);
        for change in parsed.course_relief {
            if merged.course_relief.contains(&change) {
                problem(format!(
                    "`course_relief` is changed twice by `{}`",
                    change.by
                ));
            } else {
                merged.course_relief.push(change);
            }
        }
        for change in parsed.shape {
            if changes.iter().any(|(_, known)| *known == change) {
                problem(format!("the shape is changed twice by `{}`", change.by));
            } else {
                changes.push((fragment.file.to_owned(), change));
            }
        }
        for (name, library) in parsed.programs {
            merged.features.programs.entry(name).or_insert(library);
        }
        for placement in parsed.placements {
            claim(&placement.salt, &mut problem);
            put(&mut merged.features.placements, placement, placement_key);
        }
        for scatter in parsed.scatters {
            claim(&scatter.salt, &mut problem);
            put(&mut merged.features.scatters, scatter, scatter_key);
        }
        for vein in parsed.veins {
            claim(&vein.salt, &mut problem);
            put(&mut merged.veins, vein, vein_key);
        }
    }
    for (file, change) in &changes {
        for name in std::iter::once(&change.by).chain(&change.mask) {
            if !merged.fields.contains_key(name) {
                errors.push(ContentError::WorldgenFragment {
                    file: file.clone(),
                    message: format!("`shape` names the field `{name}`, which no pack has"),
                });
            }
        }
    }
    let changes: Vec<ShapeChange> = changes.into_iter().map(|(_, change)| change).collect();
    fields::apply_changes(&mut merged.shape, &changes);
    errors.extend(land.finish(&mut merged));
    errors.extend(validate_worldgen(&merged, registry));
    if errors.is_empty() {
        Ok(merged)
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// What each placement, scatter and kind of vein has of its own: which it is, its salt, the salt of
/// the noise of its groves or regions.
type Sown<'a> = (&'static str, &'a str, Option<&'a str>);

fn sown_in<'a>(
    placements: &'a [FeaturePlacement],
    scatters: &'a [FeatureScatter],
    veins: &'a [VeinSettings],
) -> impl Iterator<Item = Sown<'a>> {
    let grove = |groves: &'a Option<Groves>| groves.as_ref().map(|g| g.noise.salt.as_str());
    let placements = placements
        .iter()
        .map(move |p| ("placement", p.salt.as_str(), grove(&p.groves)));
    let scatters = scatters
        .iter()
        .map(move |s| ("scatter", s.salt.as_str(), grove(&s.groves)));
    let veins = veins.iter().map(|v| {
        let region = v.region.as_ref().map(|r| r.noise.salt.as_str());
        ("vein", v.salt.as_str(), region)
    });
    placements.chain(scatters).chain(veins)
}

#[cfg(test)]
mod tests;
