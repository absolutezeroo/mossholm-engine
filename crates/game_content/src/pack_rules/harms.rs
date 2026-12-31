//! Reads the harms of a set of packs (`rules/harms/<name>.ron`, ADR 0086), every error collected, those of
//! the gauges, the blocks, the fluids and the items that name one no pack has included.

use std::collections::{BTreeMap, BTreeSet};

use crate::blocks::{BodyDeed, LoadedPacks};
use crate::harms::{HarmRules, MAX_FREE_BLOCKS, MAX_HARM_FILE_BYTES, MAX_HARMS, PackHarms};
use crate::{ContentError, LoadError, file_stem, pack::PackManifest, parse_ron_with};

#[cfg(test)]
mod tests;

/// One pack's `rules/harms/` folder as the caller read it.
#[derive(Clone, Copy, Debug)]
pub struct HarmSource<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// Every harm of `packs`, whose other files are `loaded`. Every error is collected, those of the
/// gauges, the blocks and the fluids that name a harm no pack has included.
pub fn load_harms<S: AsRef<str>>(
    packs: &[HarmSource<'_, S>],
    loaded: &LoadedPacks,
) -> Result<PackHarms, LoadError> {
    let mut errors = Vec::new();
    let mut harms: BTreeMap<String, HarmRules> = BTreeMap::new();
    // Harms whose file is there but is not read: what names them is not at fault.
    let mut broken: BTreeSet<String> = BTreeSet::new();
    for pack in packs {
        for (file_name, text) in pack.files {
            let (file_name, text) = (file_name.as_ref(), text.as_ref());
            let file = format!("{}/rules/harms/{file_name}", pack.dir);
            let Some(stem) = file_stem(file_name, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            let name = format!("{}:{stem}", pack.manifest.id);
            match read(&file, text) {
                Ok(rules) => {
                    let found = problems(&rules, pack.manifest, loaded);
                    errors.extend(found.into_iter().map(|message| problem(&file, message)));
                    harms.insert(name, rules);
                }
                Err(error) => {
                    errors.push(error);
                    broken.insert(name);
                }
            }
        }
    }
    if harms.len() + broken.len() > MAX_HARMS {
        let count = harms.len() + broken.len();
        errors.push(problem(
            "harms",
            format!("{count} harms, at most {MAX_HARMS}"),
        ));
    }
    for (name, rules) in &harms {
        let Some(parent) = &rules.kind_of else {
            continue;
        };
        let at = format!("harm `{name}`");
        if !harms.contains_key(parent) {
            if !broken.contains(parent) {
                errors.push(problem(&at, unknown(parent)));
            }
            continue;
        }
        let parents =
            std::iter::successors(Some(parent), |parent| harms.get(*parent)?.kind_of.as_ref());
        // In a loop it is met again before there are more of them than harms.
        if parents.take(harms.len()).any(|parent| parent == name) {
            errors.push(problem(&at, "`kind_of` leads back to itself".to_owned()));
        }
    }
    // What a gauge loses by a change that is a harm is its own.
    for (gauge, rules) in loaded.gauges.iter() {
        for harm in rules
            .changes
            .iter()
            .filter_map(|change| change.harm.as_deref())
        {
            let at = format!("gauge `{gauge}`");
            match harms.get(harm) {
                Some(rules) if rules.takes_from != gauge => {
                    let takes_from = &rules.takes_from;
                    let message = format!("harm `{harm}` takes from `{takes_from}`");
                    errors.push(problem(&at, message));
                }
                Some(_) => {}
                None if broken.contains(harm) => {}
                None => errors.push(problem(&at, unknown(harm))),
            }
        }
    }
    let of_blocks = loaded.rules.touch.iter().flat_map(|(block, states)| {
        states.iter().flat_map(move |state| {
            let hurts = state.hurts.as_ref().map(|hurts| hurts.harm.as_str());
            let destroys = state.destroys_items.as_deref();
            (hurts.into_iter().chain(destroys)).map(move |harm| (block, harm))
        })
    });
    let of_fluids = loaded.rules.fluids.iter();
    let of_fluids =
        of_fluids.filter_map(|(block, rule)| Some((block, rule.contact.harm.as_deref()?)));
    let of_rules = (loaded.rules.responds.deeds()).filter_map(|(block, does)| match does {
        BodyDeed::Harm { harm, .. } => Some((block, &**harm)),
        BodyDeed::Give { .. } | BodyDeed::End { .. } => None,
    });
    let named: BTreeSet<(&String, &str)> = of_blocks.chain(of_fluids).chain(of_rules).collect();
    for (block, harm) in named {
        if !harms.contains_key(harm) && !broken.contains(harm) {
            errors.push(problem(&format!("block `{block}`"), unknown(harm)));
        }
    }
    for (item, rules) in loaded.rules.lying.iter() {
        let survived = rules.survives.iter();
        for harm in survived.filter(|harm| !harms.contains_key(*harm) && !broken.contains(*harm)) {
            errors.push(problem(&format!("item `{item}`"), unknown(harm)));
        }
    }
    for (_, item) in loaded.items.iter() {
        let costs = item
            .durability
            .iter()
            .flat_map(|wears| wears.costs.harmed.keys());
        for harm in costs.filter(|harm| !harms.contains_key(*harm) && !broken.contains(*harm)) {
            errors.push(problem(&format!("item `{}`", item.name), unknown(harm)));
        }
    }
    for (item, rules) in loaded.rules.striking.iter() {
        let harm = &rules.harm;
        if !harms.contains_key(harm) && !broken.contains(harm) {
            errors.push(problem(&format!("item `{item}`"), unknown(harm)));
        }
    }
    if let Some(rules) = loaded.rules.striking.hand() {
        let harm = &rules.harm;
        if !harms.contains_key(harm) && !broken.contains(harm) {
            errors.push(problem("the bare hand (`hand.ron`)", unknown(harm)));
        }
    }
    if errors.is_empty() {
        Ok(PackHarms(harms))
    } else {
        Err(LoadError::Invalid(errors))
    }
}

fn unknown(harm: &str) -> String {
    format!("no loaded pack has the harm `{harm}`")
}

fn problem(at: &str, message: String) -> ContentError {
    ContentError::Harm {
        at: at.to_owned(),
        message,
    }
}

fn read(file: &str, text: &str) -> Result<HarmRules, ContentError> {
    if text.len() > MAX_HARM_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_HARM_FILE_BYTES}", text.len());
        return Err(problem(file, message));
    }
    // `implicit_some`: the file writes `words: "a.b"`, not `Some("a.b")`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}

fn problems(rules: &HarmRules, pack: &PackManifest, loaded: &LoadedPacks) -> Vec<String> {
    let mut found = Vec::new();
    let gauge = &rules.takes_from;
    if let Err(message) = crate::gauges::reachable(pack, gauge) {
        found.push(message);
    } else if !loaded.gauges.iter().any(|(name, _)| name == gauge) {
        found.push(format!("no loaded pack has the gauge `{gauge}`"));
    }
    if let Some(fall) = rules.fall {
        if fall.free_blocks > MAX_FREE_BLOCKS {
            found.push(format!(
                "`free_blocks: {}`, at most {MAX_FREE_BLOCKS}",
                fall.free_blocks
            ));
        }
        if fall.each_block <= 0 {
            found.push("an `each_block` harms from 0.001 up".to_owned());
        }
    }
    if let Some(words) = &rules.words
        && !crate::lang::is_text_key(words)
    {
        found.push(format!("`{words}` is no key of a text, `pack.path`"));
    }
    found
}
