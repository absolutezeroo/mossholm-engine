//! How dangerous a world is (ADR 0108): `rules/dangers/<name>.ron` ([`DangerRules`]) is one way it may be, which a world keeps by name
//! and an operator changes any day. Only the server reads it.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::{ContentError, LoadError, file_stem, pack::PackManifest, parse_ron_with};

/// The most dangers of a set of packs.
pub const MAX_DANGERS: usize = 64;
/// The most bytes of one file.
pub const MAX_DANGER_FILE_BYTES: usize = 4 * 1024;
/// The most that `comes` and `strikes` say, in percent.
pub const MAX_DANGER_PERCENT: u16 = 400;

/// Contents of a `rules/dangers/<name>.ron` file: how dangerous a world is that is played with it.
///
/// ```ron
/// // content/mymod/rules/dangers/grim.ron: more of them, and they strike harder
/// (order: 3, comes: 200, strikes: 150)
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DangerRules {
    /// Its place among the others where they are listed, from the calmest: 0 to 255.
    #[serde(default)]
    pub order: u8,
    /// `true`: that of a world in which nobody chose another. One file at most of the packs of a world says it; without any,
    /// both numbers below are 100 until somebody chooses.
    #[serde(default)]
    pub first: bool,
    /// How often those come over time whose file in `world/spawns/` is `dangerous`, in percent of what it says: 0 to 400. At 0 none
    /// does, and those that are there and are not kept with the world go.
    #[serde(default = "as_it_says")]
    pub comes: u16,
    /// How much the blows of creatures take from players, in percent of what their files say: 0 to 400. At 0 they strike no player,
    /// whatever the creature.
    #[serde(default = "as_it_says")]
    pub strikes: u16,
}

const fn as_it_says() -> u16 {
    100
}

impl DangerRules {
    /// That of a world whose packs have none: each creature as its files say.
    pub const PLAIN: Self = Self {
        order: 0,
        first: false,
        comes: as_it_says(),
        strikes: as_it_says(),
    };
}

/// The dangers of a set of packs, by name (`pack:name`).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PackDangers(BTreeMap<String, DangerRules>);

impl PackDangers {
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&DangerRules> {
        self.0.get(name)
    }

    /// Every one, from the calmest.
    #[must_use]
    pub fn listed(&self) -> Vec<(&str, &DangerRules)> {
        let mut all: Vec<_> = (self.0.iter())
            .map(|(name, rules)| (name.as_str(), rules))
            .collect();
        all.sort_by_key(|(name, rules)| (rules.order, *name));
        all
    }

    /// That of a world in which nobody chose.
    #[must_use]
    pub fn first(&self) -> Option<&str> {
        let mut all = self.0.iter();
        all.find(|(_, rules)| rules.first)
            .map(|(name, _)| name.as_str())
    }

    /// The one `name` names: its whole name, or the part after the pack when one alone has it.
    #[must_use]
    pub fn named(&self, name: &str) -> Option<&str> {
        let of =
            |full: &str| full == name || full.split_once(':').is_some_and(|(_, path)| path == name);
        let mut found = self.0.keys().filter(|full| of(full));
        let one = found.next()?;
        found.next().is_none().then_some(one.as_str())
    }
}

/// One pack's `rules/dangers/` folder as the caller read it.
#[derive(Clone, Copy, Debug)]
pub struct DangerSource<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// Every danger of `packs`, every error collected.
pub fn load_dangers<S: AsRef<str>>(
    packs: &[DangerSource<'_, S>],
) -> Result<PackDangers, LoadError> {
    let mut errors = Vec::new();
    let mut all = BTreeMap::new();
    let mut first: Option<String> = None;
    for pack in packs {
        for (path, text) in pack.files {
            let (path, text) = (path.as_ref(), text.as_ref());
            let file = format!("{}/rules/dangers/{path}", pack.dir);
            let Some(stem) = file_stem(path, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let rules = match read(&file, text) {
                Ok(rules) => rules,
                Err(error) => {
                    errors.push(error);
                    continue;
                }
            };
            for (field, percent) in [("comes", rules.comes), ("strikes", rules.strikes)] {
                if percent > MAX_DANGER_PERCENT {
                    let message = format!("`{field}` is {percent}, at most {MAX_DANGER_PERCENT}");
                    errors.push(problem(&file, message));
                }
            }
            if rules.first {
                if let Some(other) = &first {
                    let message = format!("`first`: {other} says it too: only one may");
                    errors.push(problem(&file, message));
                } else {
                    first = Some(file);
                }
            }
            all.insert(format!("{}:{stem}", pack.manifest.id), rules);
        }
    }
    if all.len() > MAX_DANGERS {
        let message = format!("{} files, at most {MAX_DANGERS}", all.len());
        errors.push(problem("dangers", message));
    }
    if errors.is_empty() {
        Ok(PackDangers(all))
    } else {
        Err(LoadError::Invalid(errors))
    }
}

fn read(file: &str, text: &str) -> Result<DangerRules, ContentError> {
    if text.len() > MAX_DANGER_FILE_BYTES {
        let message = format!("a file of more than {MAX_DANGER_FILE_BYTES} bytes");
        return Err(problem(file, message));
    }
    parse_ron_with(&ron::Options::default(), text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}

fn problem(at: &str, message: String) -> ContentError {
    ContentError::Danger {
        at: at.to_owned(),
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::parse_manifest;
    use crate::test_support::{GAME_DANGER_FILES, GAME_DIR, GAME_MANIFEST};

    fn load(files: &[(&str, &str)]) -> Result<PackDangers, String> {
        let manifest =
            parse_manifest(r#"(id: "mymod", version: "1.0.0", api_version: 1)"#).unwrap();
        let source = DangerSource {
            dir: "content/mymod",
            manifest: &manifest,
            files,
        };
        load_dangers(&[source]).map_err(|error| error.to_string())
    }

    #[test]
    fn a_danger_says_what_it_changes_and_no_more() {
        let all = load(&[
            ("grim.ron", "(order: 3, comes: 200)"),
            ("calm.ron", "(comes: 0, strikes: 0)"),
            ("usual.ron", "(order: 2, first: true)"),
        ])
        .unwrap();
        let names: Vec<&str> = all.listed().into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["mymod:calm", "mymod:usual", "mymod:grim"]);
        let grim = all.get("mymod:grim").unwrap();
        assert_eq!((grim.comes, grim.strikes), (200, 100));
        assert_eq!(all.first(), Some("mymod:usual"));
        assert_eq!(all.named("grim"), Some("mymod:grim"));
        assert_eq!(all.named("mymod:calm"), Some("mymod:calm"));
        assert_eq!(all.named("none"), None);
        assert_eq!(load(&[]).unwrap().first(), None);
    }

    #[test]
    fn a_danger_that_cannot_be_is_refused() {
        for (files, said) in [
            (&[("a.ron", "(comes: 401)")][..], "`comes` is 401"),
            (&[("a.ron", "(strikes: 900)")], "`strikes` is 900"),
            (&[("a.ron", "(monsters: 1)")], "monsters"),
            (&[("A.ron", "()")], "A.ron"),
            (
                &[("a.ron", "(first: true)"), ("b.ron", "(first: true)")],
                "a.ron says it too",
            ),
        ] {
            let error = load(files).unwrap_err();
            assert!(error.contains(said), "{said}: {error}");
        }
    }

    /// A new world of the game is neither spared nor harder than its files say, and one may be calm.
    #[test]
    fn the_shipped_dangers_go_from_calm_to_hard() {
        let manifest = parse_manifest(GAME_MANIFEST).unwrap();
        let source = DangerSource {
            dir: GAME_DIR,
            manifest: &manifest,
            files: &GAME_DANGER_FILES,
        };
        let all = load_dangers(&[source]).unwrap();
        let listed = all.listed();
        assert!(listed.is_sorted_by_key(|(_, rules)| (rules.comes, rules.strikes)));
        let (_, calmest) = listed[0];
        assert_eq!((calmest.comes, calmest.strikes), (0, 0));
        let first = all.get(all.first().unwrap()).unwrap();
        assert_eq!((first.comes, first.strikes), (100, 100));
    }
}
