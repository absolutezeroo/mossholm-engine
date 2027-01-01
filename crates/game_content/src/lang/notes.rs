//! What an author should know of the language files that load: what is missing, what nothing uses,
//! and arguments, roles or pictures that differ from the English text's.

use std::collections::{BTreeMap, BTreeSet};

use super::{FALLBACK_LANGUAGE, Languages, PackLanguage, Phrase, arguments, namespace, rich};
use crate::pack::ENGINE_PACK_ID;

/// The arguments a text names, whatever its form.
fn all_arguments(phrase: &Phrase) -> BTreeSet<usize> {
    phrase.forms().into_iter().flat_map(arguments).collect()
}

fn listed(arguments: &BTreeSet<usize>) -> String {
    if arguments.is_empty() {
        return "none".to_owned();
    }
    let named: Vec<String> = arguments.iter().map(|n| format!("{{{n}}}")).collect();
    named.join(" ")
}

/// One line for each thing to know of `files`: a key of `needed` (those the packs' settings,
/// actions and screens name) without an English text, a key with no English text or that no
/// setting or action uses, arguments that are not the English ones, and what a language that
/// translates a pack leaves in English.
#[must_use]
pub fn language_notes(files: &[PackLanguage], needed: &BTreeSet<String>) -> Vec<String> {
    let merged = Languages::merge(files);
    let nothing = BTreeMap::new();
    let english = merged.0.get(FALLBACK_LANGUAGE);
    let english = english.map_or(&nothing, |language| &language.texts);

    let mut notes: Vec<String> = needed
        .iter()
        .filter(|key| !english.contains_key(*key))
        .map(|key| format!("{FALLBACK_LANGUAGE}: missing `{key}`: the key is shown"))
        .collect();
    for file in files {
        for (key, phrase) in &file.texts {
            let at = &file.file;
            if file.code == FALLBACK_LANGUAGE {
                if is_unused(key, needed) {
                    notes.push(format!("{at}: `{key}`: no setting or action of this name"));
                }
                continue;
            }
            match english.get(key) {
                None => notes.push(format!("{at}: unknown `{key}`: it has no English text")),
                Some(source) => {
                    let (own, expected) = (all_arguments(phrase), all_arguments(source));
                    if own != expected {
                        notes.push(format!(
                            "{at}: `{key}`: arguments {}, the English text has {}",
                            listed(&own),
                            listed(&expected)
                        ));
                    }
                    let (own, expected) = (rich::tags(phrase), rich::tags(source));
                    if own != expected {
                        let listed = |tags: BTreeSet<String>| match tags.len() {
                            0 => "none".to_owned(),
                            _ => tags.into_iter().collect::<Vec<_>>().join(" "),
                        };
                        notes.push(format!(
                            "{at}: `{key}`: roles and pictures {}, the English text has {}",
                            listed(own),
                            listed(expected)
                        ));
                    }
                }
            }
        }
    }
    for (code, language) in &merged.0 {
        let packs: BTreeSet<&str> = language.texts.keys().map(|key| namespace(key)).collect();
        let missing = english
            .keys()
            .filter(|key| packs.contains(namespace(key)) && !language.texts.contains_key(*key));
        notes.extend(missing.map(|key| format!("{code}: missing `{key}`: shown in English")));
    }
    notes
}

/// Whether `key` is of a pack's setting or action that is not in `needed`. The engine's own are
/// the client's to check, which knows them.
fn is_unused(key: &str, needed: &BTreeSet<String>) -> bool {
    let mut parts = key.split('.');
    if parts.next() == Some(ENGINE_PACK_ID) || !matches!(parts.next(), Some("setting" | "action")) {
        return false;
    }
    // The explanation and the unit of a setting may be left out: nothing needs them.
    let of = key
        .strip_suffix(".doc")
        .or_else(|| key.strip_suffix(".unit"));
    !needed.contains(of.unwrap_or(key))
}
