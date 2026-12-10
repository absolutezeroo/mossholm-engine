//! `assets/blocks/<name>.ron`: how each block looks (ADR 0022), client-side data kept apart
//! from the gameplay definition in `blocks/<name>.ron`. Resolved here, without I/O, into the
//! texture array's layer list and a [`BlockAppearances`] table for the mesher.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{
    BlockAppearance, BlockAppearances, BlockFlags, BlockId, BlockRegistry, Face, FaceFlags,
    FaceTexture,
};
use serde::Deserialize;

use crate::{
    CORE_PACK_ID, ContentError, LoadError, file_stem, line_of, parse_hex_color, parse_ron_with,
};

/// Most layers of the block texture array, the missing-texture layer included: the minimum
/// `max_texture_array_layers` every wgpu backend guarantees (WebGPU, downlevel, WebGL2), so a
/// pack that loads on one machine loads on all of them.
pub const MAX_TEXTURE_LAYERS: usize = 256;
// The validation message spells it out ("at most 255 textures", `&'static str`).
const _: () = assert!(MAX_TEXTURE_LAYERS == 256);

/// One block's appearance, the contents of `assets/blocks/<name>.ron`:
///
/// ```ron
/// // content/core/assets/blocks/grass.ron: the look of `core:grass`
/// (
///     textures: top_bottom_side(top: "grass_top", bottom: "dirt", side: "dirt"),
///     tint: (faces: [up], color: "#9aa82e"),
///     random_rotation: [up, down],
/// )
/// ```
///
/// As for gameplay files, the block comes from the path (`core:` + file stem). A texture name
/// is the stem of a PNG in the pack's `assets/textures/blocks/` (`"stone"` is `stone.png`).
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppearanceEntry {
    pub textures: Textures,
    /// The faces multiplied by a tint colour (greyscale textures such as the grass top).
    #[serde(default)]
    pub tint: Option<Tint>,
    /// `random_rotation: [up, down]`: faces turned by a random multiple of 90° chosen from the
    /// block's position (ADR 0022 stage C), so a large flat surface does not show a grid.
    /// Only for textures without an up direction: side faces with baked light from above or
    /// a vertical pattern (log bark, grass side) must stay upright. Rotations only, no
    /// mirroring, as Minecraft's random `y` rotations: a mirror would flip baked lighting.
    #[serde(default)]
    pub random_rotation: Option<Vec<FaceName>>,
}

/// Which texture goes on which face. Compass names follow Minecraft: north is -Z, south +Z,
/// east +X, west -X, up +Y, down -Y.
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Textures {
    /// `all("stone")`: the same texture on the six faces.
    All(String),
    /// `top_bottom_side(top: .., bottom: .., side: ..)`: logs, grass.
    TopBottomSide {
        top: String,
        bottom: String,
        side: String,
    },
    /// `faces(north: .., south: .., east: .., west: .., up: .., down: ..)`.
    Faces {
        north: String,
        south: String,
        east: String,
        west: String,
        up: String,
        down: String,
    },
}

/// `tint: (faces: [up], color: "#9aa82e")`: the faces multiplied by `color`, the block's
/// default tint until biome tint replaces it (ADR 0019).
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tint {
    pub faces: Vec<FaceName>,
    /// sRGB `#rrggbb`, lowercase.
    pub color: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaceName {
    North,
    South,
    East,
    West,
    Up,
    Down,
}

impl FaceName {
    pub fn face(self) -> Face {
        match self {
            Self::North => Face::NegZ,
            Self::South => Face::PosZ,
            Self::East => Face::PosX,
            Self::West => Face::NegX,
            Self::Up => Face::PosY,
            Self::Down => Face::NegY,
        }
    }
}

const SIDES: [Face; 4] = [Face::NegX, Face::PosX, Face::NegZ, Face::PosZ];
const ALL_FACES: [Face; 6] = [
    Face::NegX,
    Face::PosX,
    Face::NegY,
    Face::PosY,
    Face::NegZ,
    Face::PosZ,
];

impl Textures {
    /// `(field path, texture name, faces it covers)`, one entry per name written in the file.
    fn slots(&self) -> Vec<(&'static str, &str, &'static [Face])> {
        match self {
            Self::All(name) => vec![("textures", name, &ALL_FACES)],
            Self::TopBottomSide { top, bottom, side } => vec![
                ("textures.top", top, &[Face::PosY]),
                ("textures.bottom", bottom, &[Face::NegY]),
                ("textures.side", side, &SIDES),
            ],
            Self::Faces {
                north,
                south,
                east,
                west,
                up,
                down,
            } => vec![
                ("textures.north", north, &[Face::NegZ]),
                ("textures.south", south, &[Face::PosZ]),
                ("textures.east", east, &[Face::PosX]),
                ("textures.west", west, &[Face::NegX]),
                ("textures.up", up, &[Face::PosY]),
                ("textures.down", down, &[Face::NegY]),
            ],
        }
    }
}

/// The appearance of every block of a registry, ready for the client.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ResolvedAppearances {
    /// Texture names in layer order, starting at layer 1: layer 0 is the engine's missing
    /// texture ([`game_voxel::MISSING_TEXTURE_LAYER`]). Only textures some block uses, sorted
    /// by name, so the same pack always gives the same layers.
    pub textures: Vec<String>,
    /// Indexed by `BlockId`, like the registry it was resolved against.
    pub blocks: BlockAppearances,
}

/// Parses, validates and resolves the `core` pack's appearance files against `registry`. No
/// I/O: the caller reads the disk, as for [`load_core_pack`](crate::load_core_pack).
///
/// - `pack_dir` is only used in messages (`content/core`).
/// - `appearance_files`: `(file name, contents)` of `assets/blocks/`, listed like `blocks/`
///   (every entry but dotfiles, a subfolder as `name/`, sorted).
/// - `texture_files`: the file names in `assets/textures/blocks/`, listed the same way. Their
///   pixels are the client's business (size checks, mipmaps); here they are only names.
///
/// Every block but `core:air` needs an appearance, except a world's placeholders (flag
/// `UNKNOWN`, a block no pack defines anymore, ADR 0009), which get the missing texture and
/// may not have one. All errors are reported at once, each
/// naming its file, with the line of the offending value for unknown names.
pub fn load_core_appearances<S: AsRef<str>>(
    pack_dir: &str,
    registry: &BlockRegistry,
    appearance_files: &[(S, S)],
    texture_files: &[S],
) -> Result<ResolvedAppearances, LoadError> {
    let mut errors = Vec::new();
    let textures = texture_names(pack_dir, texture_files, &mut errors);

    // implicit_some: the file writes `tint: (..)`, not `tint: Some((..))`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    let mut entries: BTreeMap<BlockId, AppearanceEntry> = BTreeMap::new();
    let mut files_of = BTreeSet::new();
    for (path, src) in appearance_files {
        let (path, src) = (path.as_ref(), src.as_ref());
        let file = format!("{pack_dir}/assets/blocks/{path}");
        let Some(stem) = file_stem(path, "ron") else {
            errors.push(ContentError::InvalidFileName {
                file,
                extension: "ron",
            });
            continue;
        };
        let name = format!("{CORE_PACK_ID}:{stem}");
        let id = match registry.id_of(&name) {
            Some(BlockId::AIR) => {
                errors.push(ContentError::OutOfRange {
                    at: file,
                    expected: "no appearance for `core:air`, which is never drawn",
                });
                continue;
            }
            // A world's placeholder for a block no pack defines (ADR 0009) is not a block of
            // this pack either.
            Some(id) if !registry.is(id, BlockFlags::UNKNOWN) => id,
            Some(_) | None => {
                errors.push(ContentError::UnknownBlock { at: file, name });
                continue;
            }
        };
        // A file that does not parse is reported once, not also as a missing appearance.
        files_of.insert(id);
        match parse_ron_with::<AppearanceEntry>(&options, src) {
            Ok(entry) => {
                check_entry(&file, src, &entry, &textures, &mut errors);
                entries.insert(id, entry);
            }
            Err(error) => errors.push(ContentError::Parse { file, error }),
        }
    }
    for index in 1..registry.len() {
        let Ok(id) = u16::try_from(index).map(BlockId) else {
            break;
        };
        // A placeholder has no file: it is drawn with the missing texture.
        if !files_of.contains(&id) && !registry.is(id, BlockFlags::UNKNOWN) {
            errors.push(ContentError::MissingEntry {
                at: format!("{pack_dir}/assets/blocks"),
                name: registry.name(id).unwrap_or_default().to_owned(),
            });
        }
    }

    // Only the textures blocks use become layers (the core pack ships some for later stages).
    let used: BTreeSet<&str> = entries
        .values()
        .flat_map(|entry| entry.textures.slots())
        .map(|(_, name, _)| name)
        .filter(|name| textures.contains(name))
        .collect();
    if used.len() >= MAX_TEXTURE_LAYERS {
        errors.push(ContentError::OutOfRange {
            at: format!("{pack_dir}/assets/textures/blocks"),
            expected: "at most 255 textures used by blocks (256 array layers with the missing \
                       texture, the WebGPU minimum)",
        });
    }
    if !errors.is_empty() {
        return Err(LoadError::Invalid(errors));
    }

    let layer_of: BTreeMap<&str, u16> = used
        .iter()
        .enumerate()
        // At most 255 entries (checked above): `i + 1` fits in u16.
        .map(|(i, &name)| (name, u16::try_from(i + 1).unwrap_or(u16::MAX)))
        .collect();
    let blocks = (0..registry.len())
        .map(|index| {
            let entry = u16::try_from(index)
                .ok()
                .and_then(|id| entries.get(&BlockId(id)));
            entry.map_or(BlockAppearance::MISSING, |entry| resolve(entry, &layer_of))
        })
        .collect();
    Ok(ResolvedAppearances {
        textures: used.into_iter().map(str::to_owned).collect(),
        blocks: BlockAppearances::new(blocks),
    })
}

/// The stems of the valid texture file names; an error for each other entry.
fn texture_names<'a, S: AsRef<str>>(
    pack_dir: &str,
    texture_files: &'a [S],
    errors: &mut Vec<ContentError>,
) -> BTreeSet<&'a str> {
    let mut names = BTreeSet::new();
    for file in texture_files {
        let file = file.as_ref();
        match file_stem(file, "png") {
            Some(stem) => {
                names.insert(stem);
            }
            None => errors.push(ContentError::InvalidFileName {
                file: format!("{pack_dir}/assets/textures/blocks/{file}"),
                extension: "png",
            }),
        }
    }
    names
}

/// The rules serde cannot check: known texture names, a non-empty tint with a valid colour, a
/// non-empty rotation list.
fn check_entry(
    file: &str,
    src: &str,
    entry: &AppearanceEntry,
    textures: &BTreeSet<&str>,
    errors: &mut Vec<ContentError>,
) {
    // `file:line: field`, or `file: field` if the value cannot be found in the text.
    let at = |needle: &str, field: &str| match line_of(src, needle) {
        Some(line) => format!("{file}:{line}: {field}"),
        None => format!("{file}: {field}"),
    };
    for (field, name, _) in entry.textures.slots() {
        if !textures.contains(name) {
            errors.push(ContentError::UnknownName {
                at: at(&format!("\"{name}\""), field),
                kind: "texture",
                name: name.to_owned(),
            });
        }
    }
    if let Some(tint) = &entry.tint {
        if tint.faces.is_empty() {
            errors.push(ContentError::EmptyTable(at("tint:", "tint.faces")));
        }
        if parse_hex_color(&tint.color).is_none() {
            errors.push(ContentError::InvalidColor {
                at: at(&format!("\"{}\"", tint.color), "tint.color"),
                value: tint.color.clone(),
            });
        }
    }
    if entry.random_rotation.as_ref().is_some_and(Vec::is_empty) {
        errors.push(ContentError::EmptyTable(at(
            "random_rotation:",
            "random_rotation",
        )));
    }
}

/// A checked entry as mesher data.
fn resolve(entry: &AppearanceEntry, layer_of: &BTreeMap<&str, u16>) -> BlockAppearance {
    let mut appearance = BlockAppearance::MISSING;
    for (_, name, faces) in entry.textures.slots() {
        let layer = layer_of.get(name).copied().unwrap_or_default();
        for &face in faces {
            appearance.faces[face as usize] = FaceTexture {
                layer,
                flags: FaceFlags::default(),
            };
        }
    }
    if let Some(tint) = &entry.tint {
        for face in &tint.faces {
            let flags = &mut appearance.faces[face.face() as usize].flags;
            *flags = flags.union(FaceFlags::TINTED);
        }
        appearance.tint = parse_hex_color(&tint.color).unwrap_or([255; 3]);
    }
    for face in entry.random_rotation.iter().flatten() {
        appearance.random_rotation[face.face() as usize] = true;
    }
    appearance
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{
        CORE_APPEARANCE_FILES, CORE_BLOCK_FILES, CORE_DIR, CORE_MANIFEST, CORE_TEXTURE_FILES,
    };
    use game_voxel::MISSING_TEXTURE_LAYER;

    fn core_registry() -> BlockRegistry {
        crate::load_core_pack(CORE_DIR, CORE_MANIFEST, CORE_BLOCK_FILES).unwrap()
    }

    /// A registry of air, `core:a` and `core:b`.
    fn small_registry() -> BlockRegistry {
        let files = [
            ("a.ron", "(color: (1, 2, 3))"),
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            ("b.ron", "(color: (1, 2, 3))"),
        ];
        crate::load_core_pack(CORE_DIR, CORE_MANIFEST, &files).unwrap()
    }

    const TEXTURES: &[&str] = &["dirt.png", "grass_top.png", "stone.png"];

    fn load(files: &[(&str, &str)]) -> Result<ResolvedAppearances, LoadError> {
        load_core_appearances(CORE_DIR, &small_registry(), files, TEXTURES)
    }

    fn errors(files: &[(&str, &str)]) -> Vec<ContentError> {
        match load(files) {
            Err(LoadError::Invalid(errors)) => errors,
            other => panic!("expected content errors, got {other:?}"),
        }
    }

    const B_STONE: (&str, &str) = ("b.ron", r#"(textures: all("stone"))"#);

    #[test]
    fn shipped_core_appearances_load() {
        let registry = core_registry();
        let resolved = load_core_appearances(
            CORE_DIR,
            &registry,
            CORE_APPEARANCE_FILES,
            CORE_TEXTURE_FILES,
        )
        .unwrap();
        // Water, leaves and short grass wait for the cutout and translucent buckets.
        for unused in ["water", "oak_leaves", "short_grass"] {
            assert!(!resolved.textures.iter().any(|t| t == unused), "{unused}");
        }
        let layer = |name: &str| {
            let i = resolved.textures.iter().position(|t| t == name).unwrap();
            u16::try_from(i + 1).unwrap()
        };
        let grass = resolved.blocks.get(registry.id_of("core:grass").unwrap());
        assert_eq!(grass.face(Face::PosY).layer, layer("grass_top"));
        assert!(grass.face(Face::PosY).flags.contains(FaceFlags::TINTED));
        for face in [Face::NegY, Face::PosX, Face::NegZ] {
            assert_eq!(grass.face(face).layer, layer("dirt"), "{face:?}");
            assert_eq!(grass.face(face).flags, FaceFlags::default(), "{face:?}");
        }
        assert_eq!(grass.tint, [0x9a, 0xa8, 0x2e]);
        // Grass sides stay upright (dirt now, a grass overlay later).
        assert_eq!(grass.random_rotation, rotating(&[Face::PosY, Face::NegY]));
        let log = resolved.blocks.get(registry.id_of("core:oak_log").unwrap());
        assert_eq!(log.face(Face::PosY).layer, layer("oak_log_top"));
        assert_eq!(log.face(Face::NegY).layer, layer("oak_log_top"));
        assert_eq!(log.face(Face::PosZ).layer, layer("oak_log_side"));
        assert_eq!(log.random_rotation, [false; 6], "bark has a vertical grain");
        let rotation_of = |name: &str| {
            resolved
                .blocks
                .get(registry.id_of(name).unwrap())
                .random_rotation
        };
        assert_eq!(rotation_of("core:dirt"), [true; 6]);
        assert_eq!(
            rotation_of("core:stone"),
            rotating(&[Face::PosY, Face::NegY]),
            "baked light from above: sides stay upright"
        );
        // Every block but air is textured from the pack.
        for i in 1..registry.len() {
            let appearance = resolved.blocks.get(BlockId(u16::try_from(i).unwrap()));
            assert!(
                appearance
                    .faces
                    .iter()
                    .all(|f| f.layer != MISSING_TEXTURE_LAYER),
                "{:?}",
                registry.name(BlockId(u16::try_from(i).unwrap()))
            );
        }
    }

    /// A world that still holds `core:gone`, a block its pack no longer defines (ADR 0009):
    /// the placeholder needs no appearance file, gets the missing texture, and a leftover
    /// file for it is still an unknown block.
    #[test]
    fn a_world_placeholder_needs_no_appearance() {
        let table: Vec<_> = ["core:air", "core:gone", "core:a", "core:b"]
            .iter()
            .enumerate()
            .map(|(i, name)| game_voxel::BlockNameRow {
                id: BlockId(u16::try_from(i).unwrap()),
                name: (*name).to_owned(),
            })
            .collect();
        let world = crate::assign_block_ids(&small_registry(), &table).unwrap();
        assert_eq!(world.placeholders, ["core:gone"]);
        let a = ("a.ron", r#"(textures: all("dirt"))"#);
        let resolved =
            load_core_appearances(CORE_DIR, &world.registry, &[a, B_STONE], TEXTURES).unwrap();
        assert_eq!(resolved.blocks.get(BlockId(1)), BlockAppearance::MISSING);
        assert_ne!(resolved.blocks.get(BlockId(2)), BlockAppearance::MISSING);
        let leftover = ("gone.ron", r#"(textures: all("dirt"))"#);
        match load_core_appearances(CORE_DIR, &world.registry, &[a, B_STONE, leftover], TEXTURES) {
            Err(LoadError::Invalid(errors)) => assert!(
                matches!(&errors[..], [ContentError::UnknownBlock { name, .. }] if name == "core:gone"),
                "{errors:?}"
            ),
            other => panic!("expected an unknown block, got {other:?}"),
        }
    }

    #[test]
    fn layers_are_the_used_textures_sorted_after_the_missing_one() {
        let resolved = load(&[
            (
                "a.ron",
                r#"(textures: top_bottom_side(top: "stone", bottom: "dirt", side: "dirt"))"#,
            ),
            B_STONE,
        ])
        .unwrap();
        // `grass_top.png` exists but no block uses it.
        assert_eq!(resolved.textures, ["dirt", "stone"]);
        let a = resolved.blocks.get(BlockId(1));
        assert_eq!(a.face(Face::PosY).layer, 2);
        assert_eq!(a.face(Face::NegY).layer, 1);
        assert_eq!(a.face(Face::PosX).layer, 1);
        assert_eq!(a.tint, [255; 3], "untinted blocks are white");
        assert_eq!(resolved.blocks.get(BlockId::AIR), BlockAppearance::MISSING);
    }

    #[test]
    fn per_face_textures_follow_the_compass() {
        let resolved = load(&[
            (
                "a.ron",
                r#"(textures: faces(north: "dirt", south: "stone", east: "grass_top",
                    west: "dirt", up: "stone", down: "grass_top"))"#,
            ),
            B_STONE,
        ])
        .unwrap();
        // Layers: dirt 1, grass_top 2, stone 3.
        let a = resolved.blocks.get(BlockId(1));
        let layers = [
            (Face::NegZ, 1),
            (Face::PosZ, 3),
            (Face::PosX, 2),
            (Face::NegX, 1),
            (Face::PosY, 3),
            (Face::NegY, 2),
        ];
        for (face, layer) in layers {
            assert_eq!(a.face(face).layer, layer, "{face:?}");
        }
    }

    #[test]
    fn tint_flags_only_the_listed_faces() {
        let resolved = load(&[
            (
                "a.ron",
                r##"(textures: all("grass_top"), tint: (faces: [up, north], color: "#78bc60"))"##,
            ),
            B_STONE,
        ])
        .unwrap();
        let a = resolved.blocks.get(BlockId(1));
        for face in ALL_FACES {
            let tinted = matches!(face, Face::PosY | Face::NegZ);
            assert_eq!(
                a.face(face).flags.contains(FaceFlags::TINTED),
                tinted,
                "{face:?}"
            );
        }
        assert_eq!(a.tint, [0x78, 0xbc, 0x60]);
    }

    /// `random_rotation` as resolved: `true` on the given faces.
    fn rotating(faces: &[Face]) -> [bool; 6] {
        let mut rotation = [false; 6];
        for &face in faces {
            rotation[face as usize] = true;
        }
        rotation
    }

    #[test]
    fn random_rotation_marks_only_the_listed_faces() {
        let resolved = load(&[
            (
                "a.ron",
                r#"(textures: all("stone"), random_rotation: [up, north, down])"#,
            ),
            B_STONE,
        ])
        .unwrap();
        let a = resolved.blocks.get(BlockId(1));
        assert_eq!(
            a.random_rotation,
            rotating(&[Face::PosY, Face::NegZ, Face::NegY])
        );
        // Default: nothing rotates, and rotation never touches layers or flags.
        let b = resolved.blocks.get(BlockId(2));
        assert_eq!(b.random_rotation, [false; 6]);
        assert_eq!(a.faces, b.faces);
    }

    #[test]
    fn bad_random_rotations_are_reported_with_their_line() {
        let found = errors(&[
            (
                "a.ron",
                "(
    textures: all(\"stone\"),
    random_rotation: [],
)",
            ),
            (
                "b.ron",
                "(
    textures: all(\"stone\"),
    random_rotation: [up, top],
)",
            ),
        ]);
        let shown: Vec<String> = found.iter().map(ToString::to_string).collect();
        assert_eq!(shown.len(), 2, "{shown:#?}");
        assert_eq!(
            shown[0],
            "content/core/assets/blocks/a.ron:3: random_rotation: must not be empty"
        );
        assert!(
            shown[1].starts_with("content/core/assets/blocks/b.ron:3:") && shown[1].contains("top"),
            "{}",
            shown[1]
        );
    }

    #[test]
    fn unknown_textures_name_their_file_line_and_field() {
        let found = errors(&[
            (
                "a.ron",
                "(\n    textures: top_bottom_side(\n        top: \"stone\",\n        bottom: \"dirt\",\n        side: \"cobble\",\n    ),\n)",
            ),
            // The comment line naming it is skipped.
            ("b.ron", "// \"granite\" soon\n(textures: all(\"granite\"))"),
        ]);
        assert_eq!(
            found,
            [
                ContentError::UnknownName {
                    at: "content/core/assets/blocks/a.ron:5: textures.side".into(),
                    kind: "texture",
                    name: "cobble".into(),
                },
                ContentError::UnknownName {
                    at: "content/core/assets/blocks/b.ron:2: textures".into(),
                    kind: "texture",
                    name: "granite".into(),
                },
            ]
        );
        assert_eq!(
            found[0].to_string(),
            "content/core/assets/blocks/a.ron:5: textures.side: unknown texture `cobble`"
        );
    }

    #[test]
    fn every_block_but_air_needs_an_appearance_and_air_has_none() {
        let found = errors(&[("air.ron", r#"(textures: all("stone"))"#), B_STONE]);
        assert_eq!(
            found,
            [
                ContentError::OutOfRange {
                    at: "content/core/assets/blocks/air.ron".into(),
                    expected: "no appearance for `core:air`, which is never drawn",
                },
                ContentError::MissingEntry {
                    at: "content/core/assets/blocks".into(),
                    name: "core:a".into(),
                },
            ]
        );
    }

    #[test]
    fn appearance_of_an_unknown_block_is_reported() {
        let found = errors(&[
            ("a.ron", r#"(textures: all("stone"))"#),
            B_STONE,
            ("c.ron", r#"(textures: all("stone"))"#),
        ]);
        assert_eq!(
            found,
            [ContentError::UnknownBlock {
                at: "content/core/assets/blocks/c.ron".into(),
                name: "core:c".into(),
            }]
        );
    }

    #[test]
    fn bad_tints_parse_errors_and_file_names_are_all_reported() {
        let found = errors(&[
            (
                "a.ron",
                "(\n    textures: all(\"stone\"),\n    tint: (faces: [], color: \"#9AA82E\"),\n)",
            ),
            ("b.ron", r#"(textures: all("stone"), color: (1, 2, 3))"#),
            ("B.ron", r#"(textures: all("stone"))"#),
        ]);
        let shown: Vec<String> = found.iter().map(ToString::to_string).collect();
        assert_eq!(shown.len(), 4, "{shown:#?}");
        assert_eq!(
            shown[0],
            "content/core/assets/blocks/a.ron:3: tint.faces: must not be empty"
        );
        assert_eq!(
            shown[1],
            "content/core/assets/blocks/a.ron:3: tint.color: invalid colour `#9AA82E`, expected \
             `#rrggbb` (lowercase)"
        );
        assert!(
            shown[2].starts_with("content/core/assets/blocks/b.ron:1:")
                && shown[2].contains("Unexpected field named `color`"),
            "{}",
            shown[2]
        );
        assert_eq!(
            shown[3],
            "content/core/assets/blocks/B.ron: invalid file name, expected `[a-z0-9_]+.ron` \
             directly in the folder"
        );
    }

    #[test]
    fn bad_texture_file_names_are_reported() {
        let found = match load_core_appearances(
            CORE_DIR,
            &small_registry(),
            &[("a.ron", r#"(textures: all("stone"))"#), B_STONE],
            &[
                "stone.png",
                "Stone.png",
                "stone.png.bak",
                "stone.jpg",
                "old/",
            ],
        ) {
            Err(LoadError::Invalid(errors)) => errors,
            other => panic!("{other:?}"),
        };
        let files: Vec<_> = found
            .iter()
            .map(|e| match e {
                ContentError::InvalidFileName { file, extension } => {
                    assert_eq!(*extension, "png");
                    file.as_str()
                }
                other => panic!("{other}"),
            })
            .collect();
        assert_eq!(
            files,
            [
                "content/core/assets/textures/blocks/Stone.png",
                "content/core/assets/textures/blocks/stone.png.bak",
                "content/core/assets/textures/blocks/stone.jpg",
                "content/core/assets/textures/blocks/old/",
            ]
        );
    }

    #[test]
    fn more_textures_than_array_layers_are_refused() {
        // 255 used textures + the missing one = 256 layers: accepted; one more is not.
        let names: Vec<String> = (0..256).map(|i| format!("t{i}")).collect();
        let pngs: Vec<String> = names.iter().map(|n| format!("{n}.png")).collect();
        let faces = |n: &[String]| {
            format!(
                r#"(textures: faces(north: "{}", south: "{}", east: "{}", west: "{}", up: "{}", down: "{}"))"#,
                n[0], n[1], n[2], n[3], n[4], n[5]
            )
        };
        let mut blocks = vec![(
            "air.ron".to_owned(),
            "(solid: false, color: (0, 0, 0))".to_owned(),
        )];
        let mut appearances = Vec::new();
        for (i, chunk) in names.chunks(6).enumerate() {
            let mut six = chunk.to_vec();
            six.resize(6, chunk[0].clone());
            blocks.push((format!("b{i:02}.ron"), "(color: (1, 2, 3))".to_owned()));
            appearances.push((format!("b{i:02}.ron"), faces(&six)));
        }
        let registry = crate::load_core_pack(CORE_DIR, CORE_MANIFEST, &blocks).unwrap();
        let too_many = load_core_appearances(CORE_DIR, &registry, &appearances, &pngs);
        assert!(
            matches!(&too_many, Err(LoadError::Invalid(e)) if matches!(e[..], [ContentError::OutOfRange { .. }])),
            "{too_many:?}"
        );
        // Drop `t255` (the last block's only texture) for a `t0` face: 255 textures fit.
        if let Some(last) = appearances.last_mut() {
            last.1 = last.1.replace("t255", "t0");
        }
        let fits = load_core_appearances(CORE_DIR, &registry, &appearances, &pngs).unwrap();
        assert_eq!(fits.textures.len() + 1, MAX_TEXTURE_LAYERS);
    }
}
