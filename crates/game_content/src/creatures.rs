//! The creatures of a set of packs: `creatures/<name>.ron` ([`CreatureFile`]) is the creature `pack:name`, the
//! body it moves with and what it does by itself (ADR 0096, ADR 0097).
//!
//! Read by the server alone, whose creatures think: neither in the content hash nor sent. A client is told
//! the name and the body of each one near it; what it looks like is an entry of `assets/creatures/`
//! ([`crate::creature_looks`]).

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use serde::Deserialize;

use crate::between::Between;
use crate::bodies::PackBodies;
use crate::checks::Checks;
use crate::pack::{PackManifest, is_valid_pack_id, pack_set};
use crate::{ContentError, LoadError, file_stem, parse_ron_with};

/// The most creatures a set of packs may have.
pub const MAX_CREATURES: usize = 1024;
/// The most bytes one creature's file may have, checked before it is parsed.
pub const MAX_CREATURE_FILE_BYTES: usize = 64 * 1024;
/// The most bytes of a creature's name, `pack:name` (`game_protocol::MAX_CONTENT_NAME_BYTES`, checked where
/// both are known).
pub const MAX_CREATURE_NAME_BYTES: usize = 64;
/// The most deeds of a creature.
pub const MAX_DEEDS: usize = 64;
/// How far a step may lead, in blocks.
pub const WITHIN_RANGE: RangeInclusive<f32> = 1.0..=64.0;
/// How long a step, or the rest after a deed, may last, in seconds.
pub const DEED_S_RANGE: RangeInclusive<f32> = 0.0..=3600.0;

/// One pack's `creatures/` folder as the caller read it.
#[derive(Clone, Copy, Debug)]
pub struct CreatureSource<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// Contents of a `creatures/<name>.ron` file.
///
/// ```ron
/// // content/mymod/creatures/walker.ron
/// (
///     body: "walker",
///     does: [
///         (name: "wait", do: stand(s: (2, 8)), weight: 3),
///         (name: "roam", do: wander(within: 10), again_s: (4, 12)),
///     ],
/// )
/// ```
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureFile {
    /// The body it moves with, a file of `bodies/`: `name`, or `pack:name`.
    pub body: String,
    /// What it does by itself, 64 deeds at most. It stands still without any.
    #[serde(default)]
    pub does: Vec<Deed>,
}

/// Something a creature may do. Among those it can begin, those of the highest rank are kept, and one is
/// drawn by their weights.
#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deed {
    /// What it is called, `[a-z0-9_]+`, once in the file.
    pub name: String,
    /// What it does.
    #[serde(rename = "do")]
    pub step: Step,
    /// Those of a higher rank go before it, whatever the weights: -100 to 100.
    #[serde(default)]
    pub rank: i8,
    /// How often it is drawn beside the others of its rank: above 0, to 1000. One of 2 comes twice as
    /// often as one of 1.
    #[serde(default = "one")]
    pub weight: f32,
    /// How long before it may do this again, in seconds: a number, or the least and the most, 0 to 3600.
    #[serde(default)]
    pub again_s: Option<Between>,
}

/// What a deed does with the creature's body.
#[derive(Clone, Copy, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Step {
    /// Goes somewhere near, over what its body steps onto or jumps, and stops before a wall, a fluid or a
    /// drop that would harm it.
    Wander {
        /// How far at most, in blocks: 1 to 64.
        within: f32,
        /// How fast: `walk`, unless it says `run`.
        #[serde(default)]
        pace: Pace,
    },
    /// Stays where it is.
    Stand {
        /// How long, in seconds: a number, or the least and the most, 0 to 3600.
        s: Between,
    },
    /// Stays where it is and turns, now and then.
    LookAround {
        /// How long, in seconds: a number, or the least and the most, 0 to 3600.
        s: Between,
    },
}

/// How fast a creature goes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pace {
    /// At its body's `walk.speed`.
    #[default]
    Walk,
    /// At its body's sprint.
    Run,
}

const fn one() -> f32 {
    1.0
}

/// A creature, checked: the name of its body is whole, and a body has it.
#[derive(Clone, PartialEq, Debug)]
pub struct Creature {
    pub body: String,
    pub does: Vec<Deed>,
}

/// The creatures of a set of packs, by name (`pack:name`).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct PackCreatures(BTreeMap<String, Creature>);

impl PackCreatures {
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Creature> {
        self.0.get(name)
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &Creature)> {
        (self.0.iter()).map(|(name, creature)| (name.as_str(), creature))
    }
}

impl FromIterator<(String, Creature)> for PackCreatures {
    fn from_iter<I: IntoIterator<Item = (String, Creature)>>(creatures: I) -> Self {
        Self(creatures.into_iter().collect())
    }
}

/// Every creature of `packs`, moving with `bodies`, every error collected.
pub fn load_creatures<S: AsRef<str>>(
    packs: &[CreatureSource<'_, S>],
    bodies: &PackBodies,
) -> Result<PackCreatures, LoadError> {
    let manifests: Vec<PackManifest> = packs.iter().map(|pack| pack.manifest.clone()).collect();
    let bodies: BTreeSet<&str> = bodies.iter().map(|(name, _)| name).collect();
    let mut errors = Vec::new();
    let mut creatures = BTreeMap::new();
    for pack in packs {
        let id = pack.manifest.id.as_str();
        let needs = pack_set(&manifests, [id]);
        for (file_name, text) in pack.files {
            let (file_name, text) = (file_name.as_ref(), text.as_ref());
            let file = format!("{}/creatures/{file_name}", pack.dir);
            let Some(stem) = file_stem(file_name, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let written = match parsed(&file, text) {
                Ok(written) => written,
                Err(error) => {
                    errors.push(error);
                    continue;
                }
            };
            let name = format!("{id}:{stem}");
            let mut checks = Checks {
                at: file,
                pack: id,
                needs: &needs,
                errors: &mut errors,
                problem,
            };
            if name.len() > MAX_CREATURE_NAME_BYTES {
                checks.refuse(format!(
                    "the creature's name `{name}` is {} bytes, at most {MAX_CREATURE_NAME_BYTES}",
                    name.len()
                ));
            }
            if let Some(creature) = checks.creature(written, &bodies) {
                creatures.insert(name, creature);
            }
        }
    }
    if creatures.len() > MAX_CREATURES {
        let message = format!("{} creatures, at most {MAX_CREATURES}", creatures.len());
        errors.push(problem("creatures", message));
    }
    if errors.is_empty() {
        Ok(PackCreatures(creatures))
    } else {
        Err(LoadError::Invalid(errors))
    }
}

fn problem(at: &str, message: String) -> ContentError {
    ContentError::Creature {
        at: at.to_owned(),
        message,
    }
}

fn parsed(file: &str, text: &str) -> Result<CreatureFile, ContentError> {
    if text.len() > MAX_CREATURE_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_CREATURE_FILE_BYTES}", text.len());
        return Err(problem(file, message));
    }
    // `implicit_some`: the file writes `again_s: 4`, not `Some(4)`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}

impl Checks<'_> {
    /// `None` when its body is none; what else is wrong is among the errors.
    fn creature(&mut self, file: CreatureFile, bodies: &BTreeSet<&str>) -> Option<Creature> {
        self.count("does", file.does.len(), 0..=MAX_DEEDS);
        let mut names = BTreeSet::new();
        for deed in &file.does {
            self.deed(deed);
            if !names.insert(deed.name.as_str()) {
                self.refuse(format!("`does`: two are named `{}`", deed.name));
            }
        }
        let body = self.name("body", &file.body)?;
        if !bodies.contains(body.as_str()) {
            self.refuse(format!("`body`: no pack has the body `{body}`"));
            return None;
        }
        Some(Creature {
            body,
            does: file.does,
        })
    }

    fn deed(&mut self, deed: &Deed) {
        let name = &deed.name;
        if !is_valid_pack_id(name) || name.len() > MAX_CREATURE_NAME_BYTES {
            self.refuse(format!("`does`: `{name}`, expected a name `[a-z0-9_]+`"));
        }
        if !(-100..=100).contains(&deed.rank) {
            let rank = deed.rank;
            self.refuse(format!("`{name}.rank` is {rank}, expected -100 to 100"));
        }
        // Not `<=`: no number is refused too.
        if !(deed.weight > 0.0 && deed.weight <= 1000.0) {
            let weight = deed.weight;
            self.refuse(format!(
                "`{name}.weight` is {weight}, expected above 0, to 1000"
            ));
        }
        if let Some(again) = deed.again_s {
            self.span(&format!("{name}.again_s"), again, DEED_S_RANGE);
        }
        match deed.step {
            Step::Wander { within, pace: _ } => {
                self.within(&format!("{name}.do.within"), within, WITHIN_RANGE);
            }
            Step::Stand { s } | Step::LookAround { s } => {
                self.span(&format!("{name}.do.s"), s, DEED_S_RANGE);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bodies::{BodySource, load_bodies};
    use crate::pack::parse_manifest;
    use crate::test_support::{
        GAME_BODY_FILES, GAME_CREATURE_FILES, GAME_DIR, GAME_MANIFEST, GAME_PACK_ID,
    };

    const BODIES: [(&str, &str); 1] = [("walker.ron", "()")];

    fn load(files: &[(&str, &str)]) -> Result<PackCreatures, String> {
        let manifest =
            parse_manifest(r#"(id: "mymod", version: "0.1.0", api_version: 1)"#).unwrap();
        let bodies = load_bodies(&[BodySource {
            dir: "content/mymod",
            manifest: &manifest,
            files: &BODIES,
        }])
        .unwrap();
        let source = CreatureSource {
            dir: "content/mymod",
            manifest: &manifest,
            files,
        };
        load_creatures(&[source], &bodies).map_err(|error| error.to_string())
    }

    #[test]
    fn a_file_is_a_creature_with_its_body_and_its_deeds() {
        let creatures = load(&[
            (
                "grazer.ron",
                r#"(body: "walker", does: [
                    (name: "wait", do: stand(s: 3), weight: 2.5),
                    (name: "roam", do: wander(within: 8, pace: run), rank: 1, again_s: (2, 5)),
                    (name: "look", do: look_around(s: (1, 2))),
                ])"#,
            ),
            ("statue.ron", r#"(body: "mymod:walker")"#),
        ])
        .unwrap();
        assert_eq!(creatures.iter().len(), 2);
        let grazer = creatures.get("mymod:grazer").unwrap();
        assert_eq!(grazer.body, "mymod:walker");
        let [wait, roam, look] = &grazer.does[..] else {
            panic!("{grazer:?}");
        };
        assert_eq!(
            wait.step,
            Step::Stand {
                s: Between::one(3.0)
            }
        );
        assert_eq!((wait.rank, wait.weight, wait.again_s), (0, 2.5, None));
        let within = 8.0;
        let pace = Pace::Run;
        assert_eq!(roam.step, Step::Wander { within, pace });
        assert_eq!(roam.again_s, Some(Between::new(2.0, 5.0)));
        assert_eq!((roam.rank, roam.weight), (1, 1.0));
        let s = Between::new(1.0, 2.0);
        assert_eq!(look.step, Step::LookAround { s });
        assert_eq!(creatures.get("mymod:statue").unwrap().does, []);
        assert_eq!(creatures.get("grazer"), None);
    }

    #[test]
    fn each_rule_of_a_file_is_told() {
        let deed = |deed: &str| format!(r#"(body: "walker", does: [{deed}])"#);
        let many = deed(&r#"(name: "a", do: stand(s: 1)),"#.repeat(MAX_DEEDS + 1));
        let long_name = format!("{}.ron", "a".repeat(MAX_CREATURE_NAME_BYTES));
        let long = " ".repeat(MAX_CREATURE_FILE_BYTES) + "()";
        let plain = r#"(body: "walker")"#;
        for (name, text, said) in [
            ("a.ron", "()", "body"),
            (
                "a.ron",
                r#"(body: "ghost")"#,
                "no pack has the body `mymod:ghost`",
            ),
            (
                "a.ron",
                r#"(body: "other:walker")"#,
                "does not depend on `other`",
            ),
            ("a.ron", r#"(body: "walker", legs: 6)"#, "legs"),
            ("a.ron", &deed(r#"(name: "A b", do: stand(s: 1))"#), "`A b`"),
            (
                "a.ron",
                &deed(r#"(name: "a", do: fly_off(s: 1))"#),
                "fly_off",
            ),
            (
                "a.ron",
                &deed(r#"(name: "a", do: stand(s: 1, at: 2))"#),
                "at",
            ),
            (
                "a.ron",
                &deed(r#"(name: "a", do: stand(s: (5, 1)))"#),
                "the least first",
            ),
            (
                "a.ron",
                &deed(r#"(name: "a", do: stand(s: -1))"#),
                "`a.do.s` is -1",
            ),
            (
                "a.ron",
                &deed(r#"(name: "a", do: wander(within: 65))"#),
                "`a.do.within` is 65",
            ),
            (
                "a.ron",
                &deed(r#"(name: "a", do: wander(within: NaN))"#),
                "`a.do.within`",
            ),
            (
                "a.ron",
                &deed(r#"(name: "a", do: stand(s: 1), weight: 0)"#),
                "`a.weight` is 0",
            ),
            (
                "a.ron",
                &deed(r#"(name: "a", do: stand(s: 1), weight: NaN)"#),
                "`a.weight`",
            ),
            (
                "a.ron",
                &deed(r#"(name: "a", do: stand(s: 1), rank: 101)"#),
                "`a.rank` is 101",
            ),
            (
                "a.ron",
                &deed(r#"(name: "a", do: stand(s: 1), again_s: 3601)"#),
                "`a.again_s`",
            ),
            ("a.ron", &many, "65 entries"),
            ("a.ron", &many, "two are named `a`"),
            ("a.ron", &long, "at most 65536"),
            ("A.ron", plain, "A.ron"),
            (&long_name, plain, "at most 64"),
        ] {
            let error = load(&[(name, text)]).unwrap_err();
            assert!(error.contains(said), "{said}: {error}");
            assert!(error.contains("content/mymod/creatures/"), "{error}");
        }
    }

    /// Each shipped creature loads, has a body of its own and something to do.
    #[test]
    fn the_shipped_creatures_load() {
        let manifest = parse_manifest(GAME_MANIFEST).unwrap();
        let bodies = load_bodies(&[BodySource {
            dir: GAME_DIR,
            manifest: &manifest,
            files: &GAME_BODY_FILES[..],
        }])
        .unwrap();
        let source = CreatureSource {
            dir: GAME_DIR,
            manifest: &manifest,
            files: &GAME_CREATURE_FILES[..],
        };
        let creatures = load_creatures(&[source], &bodies).unwrap();
        assert!(creatures.get(&format!("{GAME_PACK_ID}:cow")).is_some());
        for (name, creature) in creatures.iter() {
            assert_eq!(creature.body, name);
            assert!(!creature.does.is_empty(), "{name}");
        }
    }
}
