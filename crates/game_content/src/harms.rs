//! Harms (ADR 0086): the kinds of harm a player may take. `rules/harms/<name>.ron` ([`HarmRules`]) is the
//! harm `pack:name`: the gauge it takes from, whether a fall does it, and the words of a death by it.
//!
//! The server's alone: neither in the content hash nor sent. Read after the packs are loaded, so that
//! every name is checked in one place ([`load_harms`]): the gauge a harm takes from, and the harm a
//! gauge's change, a block's `hurts`, `destroys_items` or rule, a fluid's `contact` or an item's `lies`
//! names.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::blocks::{BodyDeed, LoadedPacks};
use crate::gauges::thousandths;
use crate::{ContentError, LoadError, file_stem, pack::PackManifest, parse_ron_with};

#[cfg(test)]
mod tests;

/// The most harms a set of packs may have.
pub const MAX_HARMS: usize = 256;
/// The most bytes one harm file may have, checked before it is parsed.
pub const MAX_HARM_FILE_BYTES: usize = 16 * 1024;
/// The most blocks a fall may go before it harms.
pub const MAX_FREE_BLOCKS: u16 = 512;

/// Contents of a `rules/harms/<name>.ron` file.
///
/// ```ron
/// // content/mymod/rules/harms/fall.ron: a fall of 5 blocks takes 2
/// (
///     takes_from: "mymod:life",
///     fall: (free_blocks: 3, each_block: 1),
///     words: "mymod.death.fall",
/// )
/// ```
#[derive(Clone, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HarmRules {
    /// The gauge it takes from, `pack:name`: this pack's, or one it depends on.
    pub takes_from: String,
    /// The harm a fall does; without it, none. A fluid that `resets_fall`, what is climbed and
    /// flight end a fall without harm, and so does a block that sends the body back up.
    #[serde(default)]
    pub fall: Option<FallHarm>,
    /// The harm this one is a kind of, `pack:name`: what a status resists of that one, it resists of
    /// this one too.
    #[serde(default)]
    pub kind_of: Option<String>,
    /// The status it gives to who it takes from, `pack:name`, a file of `rules/statuses/`.
    #[serde(default)]
    pub gives: Option<String>,
    /// What a player reads once it dies of it: the key of a text of the pack's `assets/lang/`.
    /// Without it, the game's own words.
    #[serde(default)]
    pub words: Option<String>,
}

/// The harm of a fall, by how high it was from.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FallHarm {
    /// How many blocks a player falls without harm, 512 at most.
    pub free_blocks: u16,
    /// How much each whole block past them takes.
    #[serde(deserialize_with = "thousandths")]
    pub each_block: i32,
}

/// The harms of a set of packs, by name (`pack:name`).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PackHarms(BTreeMap<String, HarmRules>);

impl PackHarms {
    /// Each with its name, sorted by it.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&str, &HarmRules)> {
        self.0.iter().map(|(name, rules)| (name.as_str(), rules))
    }

    /// The one of that full name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&HarmRules> {
        self.0.get(name)
    }
}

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
