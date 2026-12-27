//! What creatures look like (ADR 0095): `assets/creatures/<name>.ron` ([`CreatureLookFile`]) is the look of the
//! pack's creature of that name, a model and the clips it plays as it moves.
//!
//! Read by the client alone, checked by [`load_creature_looks`]: neither in the content hash nor sent. A
//! creature without a look, or whose model does not load, is drawn as a box of its body's size.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Deserialize;

use crate::animations::BodySlot;
use crate::checks::Checks;
use crate::pack::{PackManifest, pack_set};
use crate::skins::PartClip;
use crate::{ContentError, LoadError, file_stem, is_pack_path, parse_ron_with};

/// The most bytes one look may have, checked before it is parsed.
pub const MAX_CREATURE_LOOK_BYTES: usize = 16 * 1024;
/// The most looks of creatures a set of packs has.
pub const MAX_CREATURE_LOOKS: usize = 1024;

/// One pack's `assets/creatures/` folder as the caller read it.
#[derive(Clone, Copy, Debug)]
pub struct CreatureLookPack<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// Contents of an `assets/creatures/<name>.ron` file: the look of the creature `<name>` of this pack.
///
/// ```ron
/// // content/mymod/assets/creatures/walker.ron
/// (
///     model: "models/walker.glb",
///     plays: {
///         idle: (clip: "stand"),
///         walk: (clip: "walk", stride: 1.2),
///         run: (clip: "gallop", stride: 2.4),
///     },
/// )
/// ```
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureLookFile {
    /// The creature of another pack this is the look of, in place of its own: `pack:name`. Without it, that
    /// of this pack with the file's name.
    #[serde(default)]
    pub replaces: Option<String>,
    /// Its model, a `.glb` file from the pack's folder: a block is one unit, its feet at the origin, its
    /// front towards −Z.
    pub model: String,
    /// The clip of the model for each movement: `idle`, `walk`, `run`, `jump_start`, `fall`, `land`,
    /// `swim`, `tread`, `fly`... A movement left out plays the nearest that is there.
    #[serde(default)]
    pub plays: BTreeMap<BodySlot, PartClip>,
}

/// The look of a creature, checked.
#[derive(Clone, PartialEq, Debug)]
pub struct CreatureLook {
    /// The pack whose file it is: its model is in that pack's folder.
    pub pack: String,
    pub model: String,
    pub plays: BTreeMap<BodySlot, PartClip>,
}

/// The looks of a set of packs, by the name of the creature they show (`pack:name`).
pub type CreatureLooks = BTreeMap<String, Arc<CreatureLook>>;

/// The looks of the creatures of `packs`, every error collected. That a model is there and has the clips
/// named is seen as it loads.
pub fn load_creature_looks<S: AsRef<str>>(
    packs: &[CreatureLookPack<'_, S>],
) -> Result<CreatureLooks, LoadError> {
    let manifests: Vec<PackManifest> = packs.iter().map(|pack| pack.manifest.clone()).collect();
    let mut errors = Vec::new();
    let mut looks = BTreeMap::new();
    // Those that take the place of one of another pack, each with its file.
    let mut instead: BTreeMap<String, (String, CreatureLook)> = BTreeMap::new();
    for pack in packs {
        let id = pack.manifest.id.as_str();
        let needs = pack_set(&manifests, [id]);
        for (file_name, text) in pack.files {
            let file_name = file_name.as_ref();
            let file = format!("{}/assets/creatures/{file_name}", pack.dir);
            let Some(stem) = file_stem(file_name, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let written = match parsed(&file, text.as_ref()) {
                Ok(written) => written,
                Err(error) => {
                    errors.push(error);
                    continue;
                }
            };
            let mut checks = Checks {
                at: file.clone(),
                pack: id,
                needs: &needs,
                errors: &mut errors,
                problem,
            };
            checks.creature_look(&written);
            let replaces = written.replaces.map(|other| checks.replaces(&other));
            let look = CreatureLook {
                pack: id.to_owned(),
                model: written.model,
                plays: written.plays,
            };
            match replaces {
                None => {
                    looks.insert(format!("{id}:{stem}"), look);
                }
                // Refused, and said.
                Some(None) => {}
                Some(Some(other)) => {
                    let at = format!("{file}: replaces `{other}`");
                    if let Some((before, _)) = instead.insert(other, (file, look)) {
                        let message = format!("{before} replaces it too: only one may");
                        errors.push(problem(&at, message));
                    }
                }
            }
        }
    }
    looks.extend((instead.into_iter()).map(|(name, (_, look))| (name, look)));
    if looks.len() > MAX_CREATURE_LOOKS {
        let message = format!("{} looks, at most {MAX_CREATURE_LOOKS}", looks.len());
        errors.push(problem("assets/creatures", message));
    }
    if errors.is_empty() {
        Ok((looks.into_iter())
            .map(|(name, look)| (name, Arc::new(look)))
            .collect())
    } else {
        Err(LoadError::Invalid(errors))
    }
}

fn problem(at: &str, message: String) -> ContentError {
    ContentError::CreatureLook {
        at: at.to_owned(),
        message,
    }
}

fn parsed(file: &str, text: &str) -> Result<CreatureLookFile, ContentError> {
    if text.len() > MAX_CREATURE_LOOK_BYTES {
        let message = format!("{} bytes, at most {MAX_CREATURE_LOOK_BYTES}", text.len());
        return Err(problem(file, message));
    }
    // `implicit_some`: a file writes `stride: 1.2`, not `Some(1.2)`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}

impl Checks<'_> {
    fn creature_look(&mut self, file: &CreatureLookFile) {
        if !is_pack_path(&file.model, "glb") {
            self.refuse(format!(
                "`model` is `{}`, expected a `.glb` file from the pack's folder",
                file.model
            ));
        }
        for (slot, played) in &file.plays {
            for expected in played.problems(*slot) {
                self.refuse(format!("`plays.{}`: expected {expected}", slot.name()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::parse_manifest;
    use crate::test_support::{
        GAME_CREATURE_FILES, GAME_CREATURE_LOOK_FILES, GAME_DIR, GAME_MANIFEST,
    };

    type Files<'a> = &'a [(&'a str, &'a str)];

    /// The looks of a pack `a`, then of a pack `b` that depends on it.
    fn load(a: Files<'_>, b: Files<'_>) -> Result<CreatureLooks, String> {
        let manifest = |id: &str, depends: &str| {
            let text =
                format!(r#"(id: "{id}", version: "0.1.0", api_version: 1, depends: [{depends}])"#);
            parse_manifest(&text).unwrap()
        };
        let first = manifest("a", "");
        let second = manifest("b", r#"(id: "a", version: "*")"#);
        load_creature_looks(&[
            CreatureLookPack {
                dir: "a",
                manifest: &first,
                files: a,
            },
            CreatureLookPack {
                dir: "b",
                manifest: &second,
                files: b,
            },
        ])
        .map_err(|error| error.to_string())
    }

    const PLAIN: &str = r#"(model: "models/walker.glb")"#;

    #[test]
    fn a_look_is_that_of_the_creature_of_its_name() {
        let text = r#"(model: "models/walker.glb", plays: {
            idle: (clip: "stand"), walk: (clip: "walk", stride: 1.2, fade_ms: 100),
        })"#;
        let looks = load(&[("walker.ron", text)], &[]).unwrap();
        let look = &looks["a:walker"];
        assert_eq!((&*look.pack, &*look.model), ("a", "models/walker.glb"));
        assert_eq!(look.plays[&BodySlot::Walk].stride, Some(1.2));
        assert_eq!(look.plays.len(), 2);
    }

    #[test]
    fn a_pack_gives_the_creature_of_another_its_look() {
        let other = r#"(replaces: "a:walker", model: "models/other.glb")"#;
        let looks = load(&[("walker.ron", PLAIN)], &[("mine.ron", other)]).unwrap();
        assert_eq!(looks.len(), 1);
        let look = &looks["a:walker"];
        assert_eq!((&*look.pack, &*look.model), ("b", "models/other.glb"));
        let twice = load(&[], &[("mine.ron", other), ("too.ron", other)]).unwrap_err();
        assert!(twice.contains("only one may"), "{twice}");
        let own = load(&[("x.ron", r#"(replaces: "a:y", model: "m.glb")"#)], &[]).unwrap_err();
        assert!(own.contains("one of this pack itself"), "{own}");
    }

    #[test]
    fn what_cannot_be_is_refused() {
        let long = " ".repeat(MAX_CREATURE_LOOK_BYTES + 1);
        for (name, text, said) in [
            ("a.ron", "()", "model"),
            ("a.ron", r#"(model: "../up.glb")"#, "`../up.glb`"),
            ("a.ron", r#"(model: "m.gltf")"#, "`m.gltf`"),
            ("a.ron", r#"(model: "m.glb", size: 2)"#, "size"),
            (
                "a.ron",
                r#"(model: "m.glb", plays: {idle: (clip: "")})"#,
                "`plays.idle`",
            ),
            (
                "a.ron",
                r#"(model: "m.glb", plays: {fall: (clip: "f", stride: 1)})"#,
                "`stride`",
            ),
            ("a.ron", &long, "bytes"),
            ("A.ron", PLAIN, "A.ron"),
        ] {
            let error = load(&[(name, text)], &[]).unwrap_err();
            assert!(error.contains(said), "{said}: {error}");
        }
    }

    /// Each shipped creature has its look, and each look its creature and its model.
    #[test]
    fn the_shipped_looks_are_those_of_the_shipped_creatures() {
        let manifest = parse_manifest(GAME_MANIFEST).unwrap();
        let looks = load_creature_looks(&[CreatureLookPack {
            dir: GAME_DIR,
            manifest: &manifest,
            files: &GAME_CREATURE_LOOK_FILES[..],
        }])
        .unwrap();
        let names = |files: &[(&'static str, &'static str)]| -> Vec<&'static str> {
            files.iter().map(|(name, _)| *name).collect()
        };
        assert_eq!(
            names(&GAME_CREATURE_FILES[..]),
            names(&GAME_CREATURE_LOOK_FILES[..])
        );
        let content = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
        for (name, look) in &looks {
            let model = content.join(&look.pack).join(&look.model);
            assert!(model.is_file(), "{name}: {}", model.display());
            assert!(look.plays.contains_key(&BodySlot::Idle), "{name}");
        }
    }
}
