//! The emotes of a set of packs: what a player may be asked to play for the others to see, a wave or
//! a dance (ADR 0074). `player/emotes/<name>.ron` ([`EmoteRule`]) is the emote `pack:name` and its rule:
//! how long it lasts, whether its player may move meanwhile.
//!
//! Read by the server alone, which plays or refuses: neither in the content hash nor sent to clients.
//! What an emote looks like is an entry of `assets/animations/` (`AnimationsFile::emote`), which the
//! server does not know.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use serde::Deserialize;

use crate::{ContentError, LoadError, file_stem, pack::PackManifest, parse_ron_with};

/// The most emotes a set of packs may have.
pub const MAX_EMOTES: usize = 1024;
/// The most bytes one emote file may have, checked before it is parsed.
pub const MAX_EMOTE_FILE_BYTES: usize = 16 * 1024;
/// The most bytes of an emote's name, `pack:name` (`game_protocol::MAX_EMOTE_NAME_BYTES`, checked
/// where both are known).
pub const MAX_EMOTE_NAME_BYTES: usize = 64;
/// How long an emote may last, in milliseconds.
pub const EMOTE_LASTS_MS_RANGE: RangeInclusive<u32> = 100..=600_000;

/// One pack's `player/emotes/` folder as the caller read it.
#[derive(Clone, Copy, Debug)]
pub struct EmoteSource<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// Contents of a `player/emotes/<name>.ron` file. Every field may be left out.
///
/// ```ron
/// // content/mymod/player/emotes/bow.ron
/// (lasts_ms: 1200)
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct EmoteRule {
    /// How long it lasts, in milliseconds; without it, until its player ends it.
    pub lasts_ms: Option<u32>,
    /// Whether it goes on while its player walks, jumps, swims or flies; it ends then without this.
    pub while_moving: bool,
}

/// The emotes of a set of packs, by name (`pack:name`).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PackEmotes(BTreeMap<String, EmoteRule>);

impl PackEmotes {
    #[must_use]
    pub fn get(&self, name: &str) -> Option<EmoteRule> {
        self.0.get(name).copied()
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, EmoteRule)> {
        self.0.iter().map(|(name, rule)| (name.as_str(), *rule))
    }
}

impl FromIterator<(String, EmoteRule)> for PackEmotes {
    fn from_iter<I: IntoIterator<Item = (String, EmoteRule)>>(emotes: I) -> Self {
        Self(emotes.into_iter().collect())
    }
}

/// Every emote of `packs`, every error collected.
pub fn load_emotes<S: AsRef<str>>(packs: &[EmoteSource<'_, S>]) -> Result<PackEmotes, LoadError> {
    let mut errors = Vec::new();
    let mut emotes = BTreeMap::new();
    for pack in packs {
        for (file_name, text) in pack.files {
            let (file_name, text) = (file_name.as_ref(), text.as_ref());
            let file = format!("{}/player/emotes/{file_name}", pack.dir);
            let Some(stem) = file_stem(file_name, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let name = format!("{}:{stem}", pack.manifest.id);
            match read(&file, text, &name) {
                Ok(rule) => {
                    emotes.insert(name, rule);
                }
                Err(error) => errors.push(error),
            }
        }
    }
    if emotes.len() > MAX_EMOTES {
        let message = format!("{} emotes, at most {MAX_EMOTES}", emotes.len());
        errors.push(error_at("emotes", message));
    }
    if errors.is_empty() {
        Ok(PackEmotes(emotes))
    } else {
        Err(LoadError::Invalid(errors))
    }
}

fn error_at(at: &str, message: String) -> ContentError {
    ContentError::Emote {
        at: at.to_owned(),
        message,
    }
}

fn read(file: &str, text: &str, name: &str) -> Result<EmoteRule, ContentError> {
    if text.len() > MAX_EMOTE_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_EMOTE_FILE_BYTES}", text.len());
        return Err(error_at(file, message));
    }
    if name.len() > MAX_EMOTE_NAME_BYTES {
        let message = format!(
            "the emote's name `{name}` is {} bytes, at most {MAX_EMOTE_NAME_BYTES}",
            name.len()
        );
        return Err(error_at(file, message));
    }
    // `implicit_some`: the file writes `lasts_ms: 1200`, not `Some(1200)`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    let rule: EmoteRule = parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })?;
    match rule.lasts_ms {
        Some(lasts) if !EMOTE_LASTS_MS_RANGE.contains(&lasts) => {
            let (min, max) = EMOTE_LASTS_MS_RANGE.into_inner();
            let message = format!("a `lasts_ms` of {lasts}, expected {min} to {max}");
            Err(error_at(file, message))
        }
        _ => Ok(rule),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::parse_manifest;

    fn load(files: &[(&str, &str)]) -> Result<PackEmotes, String> {
        let manifest =
            parse_manifest(r#"(id: "mymod", version: "0.1.0", api_version: 1)"#).unwrap();
        let source = EmoteSource {
            dir: "content/mymod",
            manifest: &manifest,
            files,
        };
        load_emotes(&[source]).map_err(|error| match error {
            LoadError::Invalid(errors) => match errors.as_slice() {
                [error] => error.to_string(),
                _ => panic!("{errors:#?}"),
            },
            other => panic!("{other:?}"),
        })
    }

    #[test]
    fn a_file_is_an_emote_and_says_only_what_it_changes() {
        let emotes = load(&[
            ("bow.ron", "(lasts_ms: 1200)"),
            ("sit.ron", "()"),
            ("wave.ron", "(while_moving: true)"),
        ])
        .unwrap();
        let rule = |lasts_ms, while_moving| {
            Some(EmoteRule {
                lasts_ms,
                while_moving,
            })
        };
        assert_eq!(emotes.get("mymod:bow"), rule(Some(1200), false));
        assert_eq!(emotes.get("mymod:sit"), rule(None, false));
        assert_eq!(emotes.get("mymod:wave"), rule(None, true));
        assert_eq!(emotes.get("wave"), None);
        assert_eq!(emotes.iter().len(), 3);
    }

    #[test]
    fn each_rule_of_a_file_is_told() {
        let long_name = format!("{}.ron", "a".repeat(MAX_EMOTE_NAME_BYTES));
        let long = " ".repeat(MAX_EMOTE_FILE_BYTES) + "()";
        for (name, text, said) in [
            ("bow.ron", "(lasts_ms: 99)", "expected 100 to 600000"),
            ("bow.ron", "(lasts_ms: 600001)", "expected 100 to 600000"),
            ("bow.ron", "(speed: 2)", "speed"),
            ("bow.ron", &long, "at most 16384"),
            ("Bow.ron", "()", "Bow.ron"),
            ("bow.json", "()", "bow.json"),
            (&long_name, "()", "at most 64"),
        ] {
            let error = load(&[(name, text)]).unwrap_err();
            assert!(error.contains(said), "{error}");
            assert!(error.contains("content/mymod/player/emotes/"), "{error}");
        }
    }
}
