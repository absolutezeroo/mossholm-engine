//! `characters/<name>.ron`: a modular character (skeleton, regions, tint slots, key colours,
//! palettes, interchangeable parts) as plain data. The client assembles it; this module only
//! parses and validates it. Format rationale: reports "Optimized modular voxel characters" and
//! "Professional voxel character craft", skill `voxel-character-art`.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::{ContentError, LoadError, ParseError, parse_hex_color, parse_ron};

/// At most this many colours per palette: a palette choice is a `u8` index.
pub const MAX_PALETTE_COLORS: usize = 256;
// The validation message spells it out ("at most 256 colours", `&'static str`).
const _: () = assert!(MAX_PALETTE_COLORS == 256);

/// Contents of a character file. Shortened example (`content/mossholm_survival/characters/humanoid.ron`
/// has every field):
///
/// ```ron
/// (
///     skeleton: "models/humanoid/body.glb",
///     bones: ["root", "body", "head"],
///     secondary_bones: ["hair_tail"],
///     attach_points: ["head_slot"],
///     regions: {"face": "head", "torso": "body", "hair_tail": "hair_tail"},
///     tint_slots: ["skin"],
///     key_colors: {"#dba884": (slot: "skin", shade: (1.0, 1.0, 1.0))},
///     palettes: {"skin": ["#dba884", "#7d4f32"]},
///     parts: {
///         "face/default": (category: "face", model: "models/humanoid/face/default.glb", hides: []),
///         "shirt/tunic": (category: "shirt", model: "models/humanoid/shirt/tunic.glb", hides: ["torso"]),
///     },
///     defaults: (parts: {"face": "face/default"}, colors: {"skin": 0}),
/// )
/// ```
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterDef {
    /// glb holding the skeleton, the bare body and the clips, relative to the pack directory.
    pub skeleton: String,
    /// Bones driven by the animation clips. Names are an API contract: clips address them by
    /// name path.
    pub bones: Vec<String>,
    /// Bones the client drives itself (springs), never the clips.
    pub secondary_bones: Vec<String>,
    /// Empty nodes where equipment attaches.
    pub attach_points: Vec<String>,
    /// Region -> the bone (or secondary bone, or attach point) carrying it. A mesh is named
    /// after its region.
    pub regions: BTreeMap<String, String>,
    pub tint_slots: Vec<String>,
    /// Texel colour (`#rrggbb`, lowercase) -> the tint slot it marks and its shade.
    pub key_colors: BTreeMap<String, KeyColor>,
    /// Tint slot -> the closed list of colours a player may pick from.
    pub palettes: BTreeMap<String, Vec<String>>,
    /// Part id -> part.
    pub parts: BTreeMap<String, PartDef>,
    pub defaults: CharacterDefaults,
}

/// A reserved texel colour: final colour = palette colour × `shade`, per RGB channel.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyColor {
    pub slot: String,
    pub shade: (f32, f32, f32),
}

/// An interchangeable part: a glb whose meshes are named after the regions they fill.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartDef {
    /// At most one part per category is worn.
    pub category: String,
    /// glb relative to the pack directory.
    pub model: String,
    /// Body regions this part replaces: hidden while it is worn.
    pub hides: Vec<String>,
}

/// The look of a new character.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterDefaults {
    /// Category -> part id.
    pub parts: BTreeMap<String, String>,
    /// Tint slot -> index into its palette.
    pub colors: BTreeMap<String, u8>,
}

impl CharacterDef {
    /// The parts of the default look, in category order. Unknown ids are skipped (validation
    /// reports them).
    pub fn default_parts(&self) -> impl Iterator<Item = &PartDef> + '_ {
        self.defaults
            .parts
            .values()
            .filter_map(|id| self.parts.get(id))
    }

    /// Body regions hidden by wearing `parts`: the union of their `hides`.
    pub fn hidden_regions<'a>(
        &self,
        parts: impl IntoIterator<Item = &'a PartDef>,
    ) -> BTreeSet<&'a str> {
        parts
            .into_iter()
            .flat_map(|part| part.hides.iter().map(String::as_str))
            .collect()
    }
}

/// Parses a character file (syntax, types, unknown fields). Rules: [`validate_character`].
pub fn parse_character(src: &str) -> Result<CharacterDef, ParseError> {
    parse_ron(src)
}

/// Parses and validates the character file `file` (its path as shown to the user, named by a
/// parse error), whose text is `src`.
pub fn load_character(file: &str, src: &str) -> Result<CharacterDef, LoadError> {
    let def = parse_character(src).map_err(|error| LoadError::Character {
        file: file.to_owned(),
        error,
    })?;
    let errors = validate_character(&def);
    if errors.is_empty() {
        Ok(def)
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// Checks what serde cannot and returns **every** violation (empty = valid): model paths,
/// unique node names, regions on known nodes, key colours and palettes in `#rrggbb` on known
/// slots, `hides` naming known regions, defaults naming existing parts of the right category
/// and palette indices in range, a palette and a default colour for every slot.
#[must_use]
pub fn validate_character(def: &CharacterDef) -> Vec<ContentError> {
    let mut errors = Vec::new();
    let unknown = |errors: &mut Vec<ContentError>, at: String, kind: &'static str, name: &str| {
        errors.push(ContentError::UnknownName {
            at,
            kind,
            name: name.to_owned(),
        });
    };

    check_path(&mut errors, "skeleton".into(), &def.skeleton);

    if def.bones.is_empty() {
        errors.push(ContentError::EmptyTable("bones".into()));
    }
    let mut nodes = BTreeSet::new();
    for (field, names) in [
        ("bones", &def.bones),
        ("secondary_bones", &def.secondary_bones),
        ("attach_points", &def.attach_points),
    ] {
        for name in names {
            if !nodes.insert(name.as_str()) {
                errors.push(ContentError::DuplicateId {
                    at: field.into(),
                    name: name.clone(),
                });
            }
        }
    }
    for (region, bone) in &def.regions {
        if !nodes.contains(bone.as_str()) {
            unknown(&mut errors, format!("regions.{region}"), "bone", bone);
        }
    }

    let mut slots = BTreeSet::new();
    for slot in &def.tint_slots {
        if !slots.insert(slot.as_str()) {
            errors.push(ContentError::DuplicateId {
                at: "tint_slots".into(),
                name: slot.clone(),
            });
        }
    }
    for (color, key) in &def.key_colors {
        if !is_hex_color(color) {
            errors.push(ContentError::InvalidColor {
                at: "key_colors".into(),
                value: color.clone(),
            });
        }
        if !slots.contains(key.slot.as_str()) {
            unknown(
                &mut errors,
                format!("key_colors.{color}.slot"),
                "tint slot",
                &key.slot,
            );
        }
        let (r, g, b) = key.shade;
        if ![r, g, b].iter().all(|v| v.is_finite() && *v >= 0.0) {
            errors.push(ContentError::OutOfRange {
                at: format!("key_colors.{color}.shade"),
                expected: "finite numbers >= 0",
            });
        }
    }
    for (slot, colors) in &def.palettes {
        let at = format!("palettes.{slot}");
        if !slots.contains(slot.as_str()) {
            unknown(&mut errors, at.clone(), "tint slot", slot);
        }
        if colors.is_empty() {
            errors.push(ContentError::EmptyTable(at.clone()));
        }
        if colors.len() > MAX_PALETTE_COLORS {
            errors.push(ContentError::OutOfRange {
                at: at.clone(),
                expected: "at most 256 colours",
            });
        }
        for (i, color) in colors.iter().enumerate() {
            if !is_hex_color(color) {
                errors.push(ContentError::InvalidColor {
                    at: format!("{at}[{i}]"),
                    value: color.clone(),
                });
            }
        }
    }

    for (id, part) in &def.parts {
        check_path(&mut errors, format!("parts.{id}.model"), &part.model);
        for region in &part.hides {
            if !def.regions.contains_key(region) {
                unknown(&mut errors, format!("parts.{id}.hides"), "region", region);
            }
        }
    }

    for (category, id) in &def.defaults.parts {
        let at = format!("defaults.parts.{category}");
        match def.parts.get(id) {
            None => unknown(&mut errors, at, "part", id),
            Some(part) if part.category != *category => {
                errors.push(ContentError::OutOfRange {
                    at,
                    expected: "a part of this category",
                });
            }
            Some(_) => {}
        }
    }
    for (slot, &index) in &def.defaults.colors {
        let at = format!("defaults.colors.{slot}");
        if !slots.contains(slot.as_str()) {
            unknown(&mut errors, at, "tint slot", slot);
        } else if def
            .palettes
            .get(slot)
            .is_some_and(|colors| usize::from(index) >= colors.len())
        {
            errors.push(ContentError::OutOfRange {
                at,
                expected: "an index into the slot's palette",
            });
        }
    }
    for slot in &def.tint_slots {
        for (table, map_has) in [
            ("palettes", def.palettes.contains_key(slot)),
            ("defaults.colors", def.defaults.colors.contains_key(slot)),
        ] {
            if !map_has {
                errors.push(ContentError::MissingEntry {
                    at: table.into(),
                    name: slot.clone(),
                });
            }
        }
    }
    errors
}

/// `#rrggbb`, lowercase: key colours are map keys, so one colour has one spelling.
fn is_hex_color(s: &str) -> bool {
    parse_hex_color(s).is_some()
}

/// A model path is handed to the client's asset loader: relative, `/`-separated
/// `[a-z0-9_.-]` components, no `.` or `..` component (nothing outside the pack), no asset
/// source (`x://`) or label (`#`), ending in `.glb`.
fn check_path(errors: &mut Vec<ContentError>, at: String, path: &str) {
    let valid = path.ends_with(".glb")
        && path.split('/').all(|part| {
            !matches!(part, "" | "." | "..")
                && part
                    .bytes()
                    .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-'))
        });
    if !valid {
        errors.push(ContentError::InvalidPath {
            at,
            path: path.to_owned(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HUMANOID: &str =
        include_str!("../../../content/mossholm_survival/characters/humanoid.ron");

    fn humanoid() -> CharacterDef {
        load_character("humanoid.ron", HUMANOID).unwrap()
    }

    #[test]
    fn shipped_humanoid_loads() {
        let def = humanoid();
        assert_eq!(def.skeleton, "models/humanoid/body.glb");
        assert_eq!(def.bones.len(), 11);
        assert_eq!(def.regions["hair_tail"], "hair_tail");
        assert_eq!(def.key_colors["#dba884"].slot, "skin");
        assert_eq!(def.defaults.parts["face"], "face/default");
        assert_eq!(def.default_parts().count(), def.defaults.parts.len());
    }

    #[test]
    fn default_outfit_hides_the_bare_body_under_clothes() {
        let def = humanoid();
        let hidden: Vec<_> = def
            .hidden_regions(def.default_parts())
            .into_iter()
            .collect();
        assert_eq!(
            hidden,
            [
                "calf_l",
                "calf_r",
                "foot_l",
                "foot_r",
                "hips",
                "thigh_l",
                "thigh_r",
                "torso",
                "upper_arm_l",
                "upper_arm_r"
            ]
        );
    }

    #[test]
    fn face_and_hair_hide_nothing() {
        let def = humanoid();
        let parts = ["face/default", "hair/ponytail"].map(|id| &def.parts[id]);
        assert!(def.hidden_regions(parts).is_empty());
        assert!(def.hidden_regions([]).is_empty());
    }

    #[test]
    fn unknown_field_is_rejected_with_position() {
        let src = HUMANOID.replacen("tint_slots:", "tint_slot:", 1);
        let err = parse_character(&src).unwrap_err();
        assert!(err.message.contains("tint_slot"), "{err}");
        let line = HUMANOID
            .lines()
            .position(|l| l.contains("tint_slots:"))
            .unwrap();
        assert_eq!(err.line, line + 1, "{err}");
    }

    #[test]
    fn reports_every_error_at_once() {
        let mut def = humanoid();
        def.skeleton = "../secrets/body.glb".into();
        def.secondary_bones.push("head".into());
        def.regions.insert("tail".into(), "tail_bone".into());
        def.key_colors.insert(
            "#ABCDEF".into(),
            KeyColor {
                slot: "fur".into(),
                shade: (1.0, f32::NAN, 1.0),
            },
        );
        def.palettes.get_mut("hair").unwrap()[1] = "brown".into();
        def.palettes.remove("eyes");
        def.parts
            .get_mut("shirt/tunic")
            .unwrap()
            .hides
            .push("wings".into());
        def.parts.get_mut("boots/ankle").unwrap().model = "core://boots.glb".into();
        def.defaults
            .parts
            .insert("pants".into(), "pants/kilt".into());
        def.defaults
            .parts
            .insert("hair".into(), "face/clean".into());
        def.defaults.colors.insert("skin".into(), 6);
        def.defaults.colors.remove("boots");

        let errors: Vec<String> = validate_character(&def)
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            errors,
            [
                "skeleton: invalid model path `../secrets/body.glb`",
                "secondary_bones: `head` is already used",
                "regions.tail: unknown bone `tail_bone`",
                "key_colors: invalid colour `#ABCDEF`, expected `#rrggbb` (lowercase)",
                "key_colors.#ABCDEF.slot: unknown tint slot `fur`",
                "key_colors.#ABCDEF.shade: expected finite numbers >= 0",
                "palettes.hair[1]: invalid colour `brown`, expected `#rrggbb` (lowercase)",
                "parts.boots/ankle.model: invalid model path `core://boots.glb`",
                "parts.shirt/tunic.hides: unknown region `wings`",
                "defaults.parts.hair: expected a part of this category",
                "defaults.parts.pants: unknown part `pants/kilt`",
                "defaults.colors.skin: expected an index into the slot's palette",
                "palettes: missing entry for `eyes`",
                "defaults.colors: missing entry for `boots`",
            ]
        );
    }

    #[test]
    fn model_paths_stay_inside_the_pack() {
        let check = |path: &str| {
            let mut errors = Vec::new();
            check_path(&mut errors, String::new(), path);
            errors.is_empty()
        };
        assert!(check("models/humanoid/face/default.glb"));
        for bad in [
            "",
            "/models/a.glb",
            "models//a.glb",
            "models/../a.glb",
            "./a.glb",
            "models\\a.glb",
            "C:/a.glb",
            "a.glb#Scene0",
            "models/a.gltf",
            "Models/A.glb",
        ] {
            assert!(!check(bad), "{bad}");
        }
    }

    /// A character file that does not parse is reported with its file name, like every
    /// content file.
    #[test]
    fn a_character_parse_error_names_its_file() {
        let error = load_character(
            "content/mossholm_survival/characters/broken.ron",
            "(nodes: [",
        )
        .unwrap_err();
        assert!(matches!(error, LoadError::Character { .. }), "{error:?}");
        assert!(
            error
                .to_string()
                .starts_with("content/mossholm_survival/characters/broken.ron:"),
            "{error}"
        );
    }
}
