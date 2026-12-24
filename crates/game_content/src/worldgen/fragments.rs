//! Worldgen fragments (forests stage F7, `docs/specs/forests.md`): how a pack other than the
//! game pack adds biomes, feature programs, kinds and placements, and changes the land, its
//! courses and its caves, without editing the game pack's `worldgen.ron`. A pack ships
//! `worldgen/<name>.ron` files ([`WorldgenFragment`]); the server merges them into the game
//! pack's settings in the packs' load order
//! ([`merge_worldgen`]), and a world keeps the fragments it was created with, so a mod
//! installed later never changes its generation.
//!
//! Rules: every name a fragment adds (biome, program library, kind, a new placement's salt, a
//! new grove salt) is in its pack's namespace, so packs cannot collide by accident; a placement with the
//! salt of one already there replaces it, `disable` removes placements by salt, and two
//! fragments touching one salt (replacing or disabling it) are refused, naming both, never
//! settled by load order. Fields and surface rules follow the same rules, by name. What packs do to the terrain's
//! shape is a list of changes (`ShapeChange`), applied together in an order the packs' load order
//! has no part in. The values the land has once, the courses and the caves are written over, added
//! to or taken away (`land`, step M4 of `docs/specs/worldgen.md`), each by one pack. The merged settings are validated whole (`validate_worldgen`): the
//! caps (kinds, placements, biomes, the work per chunk column) bound what every pack adds
//! together.

use std::collections::BTreeMap;

use game_voxel::BlockRegistry;
use serde::Deserialize;

use super::features::{MAX_KINDS, MAX_LIBRARIES, MAX_PLACEMENTS};
use super::fields::{self, FieldNode, MAX_FIELD_NODES, ShapeChange, ShapeRanges};
use super::surface::{MAX_SURFACE_RULES, SurfaceRule};
use super::{
    BiomeSettings, FeatureKind, FeaturePlacement, FloorSettings, MAX_BIOMES, OverhangSettings,
    SeaSettings, WorldgenSettings, validate_worldgen,
};
use crate::{ContentError, LoadError, parse_ron};

mod land;

pub use land::{CaveChanges, CourseChanges, LandPart};

/// At most this many changes to the shape in one fragment.
const MAX_SHAPE_CHANGES: usize = 64;

/// One `worldgen/<name>.ron` file of a pack (forests stage F7). Every list may be left out.
#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldgenFragment {
    /// Biomes added (names in the pack's namespace); a `spread` box keeps them from moving
    /// the others' borders inside it.
    #[serde(default)]
    pub biomes: Vec<BiomeSettings>,
    /// Program libraries added, as `worldgen.ron`'s (`cargo xtask grow` can write them
    /// between its markers in a fragment too).
    #[serde(default)]
    pub programs: BTreeMap<String, Vec<Vec<String>>>,
    /// Feature kinds added.
    #[serde(default)]
    pub kinds: Vec<FeatureKind>,
    /// Placements added; one with the salt of a placement already there replaces it.
    #[serde(default)]
    pub placements: Vec<FeaturePlacement>,
    /// Placements removed, by salt.
    #[serde(default)]
    pub disable: Vec<String>,
    /// Fields added (names in the pack's namespace); one with the name of a field of the game
    /// pack replaces it, everywhere it is read.
    #[serde(default, deserialize_with = "fields::named_fields")]
    pub fields: BTreeMap<String, FieldNode>,
    /// What the pack does to the terrain's shape.
    #[serde(default)]
    pub shape: Vec<ShapeChange>,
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
    #[serde(default)]
    pub sea: Option<SeaSettings>,
    #[serde(default)]
    pub default_block: Option<String>,
    #[serde(default)]
    pub shore_block: Option<String>,
    #[serde(default)]
    pub surface_depth: Option<i32>,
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
    /// What changes in the caves; in a world without, at least a `band` and a term.
    #[serde(default)]
    pub caves: Option<CaveChanges>,
}

/// One fragment's text and where it comes from.
#[derive(Clone, Copy, Debug)]
pub struct FragmentSource<'a> {
    /// The pack it belongs to: its namespace.
    pub pack: &'a str,
    /// The file, as messages name it (`mymod/worldgen/features.ron`).
    pub file: &'a str,
    pub text: &'a str,
}

impl FragmentSource<'_> {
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
}

/// The name of the pack file `name` of its `worldgen/` folder (`<pack>/worldgen/<name>`), or why
/// it is none: `[a-z0-9_]+.ron` directly in the folder, as for blocks (a `.orig` copy is never
/// merged unseen).
pub fn fragment_file(pack: &str, name: &str) -> Result<String, String> {
    let valid = name.strip_suffix(".ron").is_some_and(|stem| {
        !stem.is_empty()
            && stem
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    });
    let file = format!("{pack}/worldgen/{name}");
    if valid {
        Ok(file)
    } else {
        Err(format!(
            "{file}: invalid file name, expected `[a-z0-9_]+.ron` directly in the folder"
        ))
    }
}

/// `base` with `fragments` merged in order (the packs' load order), validated whole against
/// `registry`; every error of every fragment at once.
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
    // The same for each field and each surface rule added or replaced.
    let mut written = Written::default();
    let mut covered = Written::default();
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
            ("disable", parsed.disable.len(), MAX_PLACEMENTS),
            ("fields", parsed.fields.len(), MAX_FIELD_NODES),
            ("shape", parsed.shape.len(), MAX_SHAPE_CHANGES),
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
        names.extend(parsed.biomes.iter().map(|b| ("biome", b.name.as_str())));
        names.extend(
            parsed
                .programs
                .keys()
                .map(|n| ("program library", n.as_str())),
        );
        names.extend(parsed.kinds.iter().map(|k| ("kind", k.name.as_str())));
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
        // (another pack's) and may keep its grove salt.
        let mut salts = std::collections::BTreeSet::new();
        for placement in &parsed.placements {
            if !salts.insert(placement.salt.as_str()) {
                problem(format!(
                    "placement `{}` is given twice in the file",
                    placement.salt
                ));
            }
            let replaced = merged
                .features
                .placements
                .iter()
                .find(|p| p.salt == placement.salt);
            if replaced.is_none() {
                names.push(("placement salt", placement.salt.as_str()));
            }
            if let Some(groves) = &placement.groves {
                let kept = replaced
                    .and_then(|p| p.groves.as_ref())
                    .is_some_and(|g| g.noise.salt == groves.noise.salt);
                if !kept {
                    names.push(("grove salt", groves.noise.salt.as_str()));
                }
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
                "placement `{salt}` is changed by both {first} and {}: one pack must leave it",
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
        for salt in &parsed.disable {
            let before = merged.features.placements.len();
            merged.features.placements.retain(|p| &p.salt != salt);
            if merged.features.placements.len() == before {
                problem(format!("`disable` names `{salt}`, which no placement has"));
            } else {
                claim(salt, &mut problem);
            }
        }
        for name in parsed.fields.keys() {
            if let Err(e) = written.claim("field", name, fragment) {
                problem(e);
            }
        }
        for rule in &parsed.surface {
            if let Err(e) = covered.claim("surface rule", &rule.name, fragment) {
                problem(e);
            }
        }
        for rule in parsed.surface {
            match merged.surface.iter_mut().find(|r| r.name == rule.name) {
                Some(existing) => *existing = rule,
                None => merged.surface.push(rule),
            }
        }
        merged.fields.extend(parsed.fields);
        parsed.ranges.widen(&mut merged.shape);
        for change in parsed.shape {
            if changes.iter().any(|(_, known)| *known == change) {
                problem(format!("the shape is changed twice by `{}`", change.by));
            } else {
                changes.push((fragment.file.to_owned(), change));
            }
        }
        merged.biomes.extend(parsed.biomes);
        for (name, library) in parsed.programs {
            merged.features.programs.entry(name).or_insert(library);
        }
        merged.features.kinds.extend(parsed.kinds);
        for placement in parsed.placements {
            claim(&placement.salt, &mut problem);
            match merged
                .features
                .placements
                .iter_mut()
                .find(|p| p.salt == placement.salt)
            {
                Some(existing) => *existing = placement,
                None => merged.features.placements.push(placement),
            }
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
    fields::apply_changes(
        &mut merged.shape,
        changes.into_iter().map(|(_, change)| change).collect(),
    );
    errors.extend(land.finish(&mut merged));
    errors.extend(validate_worldgen(&merged, registry));
    if errors.is_empty() {
        Ok(merged)
    } else {
        Err(LoadError::Invalid(errors))
    }
}

#[cfg(test)]
mod tests;
