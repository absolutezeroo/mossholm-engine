//! Reads the modes of a set of packs (`rules/modes/<name>.ron`, ADR 0099), with what packs change of those of others
//! (`rules/mode_changes/<name>.ron`), every error collected.

use std::collections::BTreeMap;

use super::{MAX_MODE_FILE_BYTES, MAX_MODES, MODE_FILES, ModeRules, ModeTable, is_mode_name};
use crate::changed_files::{ChangeSource, Own, changed};
use crate::checks::named_files;
use crate::gauges::may_name;
use crate::{ContentError, LoadError, file_stem, pack::PackManifest, parse_ron_with};

/// One pack's `rules/modes/` and `rules/mode_changes/` folders as the caller read them.
#[derive(Clone, Copy, Debug)]
pub struct ModeSource<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
    /// Those of `rules/mode_changes/`, the same way.
    pub changes: &'a [(S, S)],
}

/// Every mode of `packs`, as they change it, whose screens are `screens` (their names alone are read), and the one that the game pack proposes.
pub fn load_modes<S: AsRef<str>, D>(
    packs: &[ModeSource<'_, S>],
    screens: &BTreeMap<String, D>,
) -> Result<ModeTable, LoadError> {
    let mut errors = Vec::new();
    let mut modes: BTreeMap<String, ModeRules> = BTreeMap::new();
    let mut own: BTreeMap<String, Own<'_>> = BTreeMap::new();
    for pack in packs {
        let folder = format!("{}/rules/modes", pack.dir);
        for (stem, file, text) in named_files(&folder, pack.files, &mut errors) {
            let pack = pack.manifest;
            own.insert(format!("{}:{stem}", pack.id), Own { file, pack, text });
        }
    }
    let sources: Vec<ChangeSource<'_, S>> = (packs.iter())
        .map(|pack| ChangeSource {
            dir: pack.dir,
            manifest: pack.manifest,
            files: pack.changes,
        })
        .collect();
    let changed = changed(&MODE_FILES, &sources, &own, &mut errors);
    let count = own.len();
    for (name, own) in own {
        // As messages name it, and the pack whose names it may say.
        let (file, pack, rules) = match changed.get(&name) {
            Some(change) => (&change.at, &change.pack, change.parse(&options())),
            None => (&own.file, own.pack, read(&own.file, own.text)),
        };
        if !is_mode_name(&name) {
            errors.push(problem(file, format!("`{name}` is too long a name")));
            continue;
        }
        let rules: ModeRules = match rules {
            Ok(rules) => rules,
            Err(error) => {
                errors.push(error);
                continue;
            }
        };
        let wrong = rules.problems().into_iter();
        errors.extend(wrong.map(|message| problem(file, message)));
        // A set of slots is the pack's own, or one of a pack it depends on that it shares.
        let slots = rules.inventory.as_deref();
        let shared = slots.map(|slots| may_name(pack, "set of slots", slots));
        errors.extend(
            shared
                .and_then(Result::err)
                .map(|message| problem(file, message)),
        );
        if let Some(screen) = &rules.inventory_screen {
            if let Err(message) = may_name(pack, "screen", screen) {
                errors.push(problem(file, message));
            } else if !screens.contains_key(screen) {
                let message = format!("no loaded pack has the screen `{screen}`");
                errors.push(problem(file, message));
            }
        }
        modes.insert(name, rules);
    }
    if count > MAX_MODES {
        errors.push(problem(
            "modes",
            format!("{count} modes, at most {MAX_MODES}"),
        ));
    }
    let mut first = None;
    for pack in packs {
        let Some(stem) = &pack.manifest.first_mode else {
            continue;
        };
        first = Some(format!("{}:{stem}", pack.manifest.id));
        let there = |(name, _): &(S, S)| file_stem(name.as_ref(), "ron") == Some(stem.as_str());
        if !pack.files.iter().any(there) {
            errors.push(ContentError::FirstMode {
                pack: pack.manifest.id.clone(),
                name: stem.clone(),
            });
        }
    }
    if !errors.is_empty() {
        return Err(LoadError::Invalid(errors));
    }
    let first = first
        .and_then(|first| modes.keys().position(|name| *name == first))
        .and_then(|place| u8::try_from(place).ok());
    ModeTable::new(modes.into_iter().collect(), first)
        .map_err(|error| LoadError::Invalid(vec![problem("modes", error.to_string())]))
}

/// The modes a pack has, with their rules, for who chooses among packs before any is loaded. A file that cannot be
/// read is left out: [`load_modes`] says why once the pack is loaded.
pub fn modes_of<S: AsRef<str>>(pack: &str, files: &[(S, S)]) -> Vec<(String, ModeRules)> {
    (files.iter().take(MAX_MODES))
        .filter_map(|(file_name, text)| {
            let name = format!("{pack}:{}", file_stem(file_name.as_ref(), "ron")?);
            let rules = read(file_name.as_ref(), text.as_ref()).ok()?;
            is_mode_name(&name).then_some((name, rules))
        })
        .collect()
}

fn problem(at: &str, message: String) -> ContentError {
    ContentError::Mode {
        at: at.to_owned(),
        message,
    }
}

fn read(file: &str, text: &str) -> Result<ModeRules, ContentError> {
    if text.len() > MAX_MODE_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_MODE_FILE_BYTES}", text.len());
        return Err(problem(file, message));
    }
    parse_ron_with(&options(), text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}

/// `implicit_some`: the file writes `more_reach: 0.5`, not `Some(0.5)`.
fn options() -> ron::Options {
    ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
}
