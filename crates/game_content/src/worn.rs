//! The slots where a player wears things: `player/worn_slots/<name>.ron` ([`WornSlotFile`]) is the slot `pack:name`.
//! The engine has none: a pack declares its own, and an item says in its file which one it goes in
//! (`crate::items::WornRules`).
//!
//! [`WornSlots`] numbers them all, from 0, in the order a screen shows them. A number is only good for the
//! content that gave it and is never kept: which slot a stack belongs in is told by its item, so a player
//! whose packs changed finds each of its things in its slot again.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use serde::Deserialize;

use crate::blocks::LoadedPacks;
use crate::gauges::may_name;
use crate::items::ItemError;
use crate::screens::{
    MAX_SCREEN_SLOTS, MAX_WORN_SLOTS, ScreenDef, ScreenDefs, SlotHolder, WornPlace,
};
use crate::{ContentError, LoadError, file_stem, pack::PackManifest, parse_ron_with};

/// The most bytes one file may have, checked before it is parsed.
pub const MAX_WORN_SLOT_FILE_BYTES: usize = 4 * 1024;

/// Contents of a `player/worn_slots/<name>.ron` file.
///
/// ```ron
/// // content/mymod/player/worn_slots/finger.ron: two slots `mymod:finger`, after those of a lower order
/// (order: 40, count: 2)
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WornSlotFile {
    /// Its place among the others, the lowest first (0); those of one order follow by name.
    #[serde(default)]
    pub order: i32,
    /// How many there are of it, 1 to 8 (1): each takes one of the items that name it.
    #[serde(default = "one")]
    pub count: u16,
}

fn one() -> u16 {
    1
}

/// The most there are of one slot.
const MAX_COUNT: u16 = 8;

/// The slots of a set of packs, numbered.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct WornSlots {
    /// The numbers of each, by its name.
    by_name: BTreeMap<String, Range<u16>>,
    count: u16,
}

impl WornSlots {
    /// The numbers of the slot `name`, one or more.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<Range<u16>> {
        self.by_name.get(name).cloned()
    }

    /// How many there are in all.
    #[must_use]
    pub fn count(&self) -> u16 {
        self.count
    }

    /// The name of the slot of that number.
    #[must_use]
    pub fn name_of(&self, number: u16) -> Option<&str> {
        (self.by_name.iter())
            .find(|(_, numbers)| numbers.contains(&number))
            .map(|(name, _)| name.as_str())
    }

    fn new(mut files: Vec<(String, WornSlotFile)>) -> Self {
        files.sort_by(|(name, file), (other, than)| {
            (file.order, name.as_str()).cmp(&(than.order, other.as_str()))
        });
        let mut slots = Self::default();
        for (name, file) in files {
            let first = slots.count;
            slots.count = first.saturating_add(file.count);
            slots.by_name.insert(name, first..slots.count);
        }
        slots
    }
}

/// One pack's `player/worn_slots/` folder as the caller read it.
#[derive(Clone, Copy, Debug)]
pub struct WornSlotSource<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
}

/// The slots of `packs`, every error collected.
pub fn load_worn_slots<S: AsRef<str>>(
    packs: &[WornSlotSource<'_, S>],
) -> Result<WornSlots, LoadError> {
    let mut errors = Vec::new();
    let mut found = Vec::new();
    for pack in packs {
        for (file_name, text) in pack.files {
            let file_name = file_name.as_ref();
            let file = format!("{}/player/worn_slots/{file_name}", pack.dir);
            let Some(stem) = file_stem(file_name, "ron") else {
                errors.push(ContentError::InvalidFileName {
                    file,
                    extension: "ron",
                });
                continue;
            };
            match read(&file, text.as_ref()) {
                Ok(slot) => found.push((format!("{}:{stem}", pack.manifest.id), slot)),
                Err(error) => errors.push(error),
            }
        }
    }
    let total = (found.iter()).fold(0_u32, |sum, (_, slot)| {
        sum.saturating_add(u32::from(slot.count))
    });
    if total > u32::from(MAX_WORN_SLOTS) {
        errors.push(problem(
            "worn_slots",
            format!("{total} slots to wear things in, at most {MAX_WORN_SLOTS}"),
        ));
    }
    if errors.is_empty() {
        Ok(WornSlots::new(found))
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// Gives the content of `loaded` the `slots` of its packs: to its items, those they name, and to its screens,
/// those they show. Once every pack is read, before anything else reads its screens.
pub fn settle(loaded: &mut LoadedPacks, slots: &WornSlots) -> Result<(), LoadError> {
    let mut errors = Vec::new();
    if let Err(LoadError::Invalid(found)) =
        settle_screens(&mut loaded.screens, slots, &loaded.manifests)
    {
        errors.extend(found);
    }
    let mut places = BTreeMap::new();
    for (item, rules) in loaded.rules.held.worn() {
        match slots.get(&rules.slot) {
            Some(numbers) => {
                places.insert(item.to_owned(), numbers);
            }
            None => {
                let (pack, stem) = item.split_once(':').unwrap_or(("", item));
                errors.push(ContentError::Item {
                    at: format!("{pack}/items/{stem}.ron"),
                    error: ItemError::BadWorn {
                        name: item.to_owned(),
                        problem: format!(
                            "no loaded pack has the slot `{}` (a `player/worn_slots/` file)",
                            rules.slot
                        ),
                    },
                });
            }
        }
    }
    loaded.rules.held.places = places;
    if errors.is_empty() {
        Ok(())
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// Tells the groups `from: Worn` of `screens`, which are of the packs `manifests`, which slots they show: those
/// they name, or all that the others of their screen do not.
fn settle_screens(
    screens: &mut ScreenDefs,
    slots: &WornSlots,
    manifests: &[PackManifest],
) -> Result<(), LoadError> {
    let mut errors = Vec::new();
    for (screen, definition) in screens.iter_mut() {
        let (pack, stem) = screen.split_once(':').unwrap_or(("", screen));
        let manifest = manifests.iter().find(|manifest| manifest.id == pack);
        let wrong = settle_screen(definition, slots, manifest);
        errors.extend(wrong.into_iter().map(|message| ContentError::Screen {
            at: format!("{pack}/screens/{stem}.ron"),
            message,
        }));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// What is wrong with the groups of `screen`, of the pack `manifest`, whose slots are found.
fn settle_screen(
    screen: &mut ScreenDef,
    slots: &WornSlots,
    manifest: Option<&PackManifest>,
) -> Vec<String> {
    let mut wrong = Vec::new();
    // Those another group shows already.
    let mut shown: BTreeSet<u16> = BTreeSet::new();
    let worn = |from: SlotHolder| from == SlotHolder::Worn;
    for group in screen.slots.iter_mut().filter(|group| worn(group.from)) {
        group.worn.clear();
        for name in &group.slots {
            let may = manifest.map(|manifest| may_name(manifest, "slot to wear things in", name));
            match (may, slots.get(name)) {
                (Some(Err(message)), _) => wrong.push(format!("`{}`: {message}", group.name)),
                (_, None) => wrong.push(format!(
                    "`{}`: no loaded pack has the slot `{name}` (a `player/worn_slots/` file)",
                    group.name
                )),
                (_, Some(numbers)) => {
                    for number in numbers {
                        if shown.insert(number) {
                            let slot = name.clone();
                            group.worn.push(WornPlace { number, slot });
                        } else {
                            wrong.push(format!("`{}`: `{name}` is shown twice", group.name));
                            break;
                        }
                    }
                }
            }
        }
    }
    let rest = (screen.slots.iter_mut()).filter(|group| worn(group.from) && group.slots.is_empty());
    for (before, group) in rest.enumerate() {
        if before > 0 {
            let message = "a screen has one group of all the slots no other names";
            wrong.push(format!("`{}`: {message}", group.name));
            break;
        }
        group.worn = (0..slots.count())
            .filter(|number| !shown.contains(number))
            .filter_map(|number| {
                let slot = slots.name_of(number)?.to_owned();
                Some(WornPlace { number, slot })
            })
            .collect();
    }
    for group in screen.slots.iter_mut().filter(|group| worn(group.from)) {
        group.count = u16::try_from(group.worn.len()).unwrap_or(u16::MAX);
    }
    let total = (screen.slots.iter()).fold(0_u32, |sum, group| {
        sum.saturating_add(u32::from(group.count))
    });
    if total > u32::from(MAX_SCREEN_SLOTS) {
        wrong.push(format!(
            "{total} slots with those where things are worn, at most {MAX_SCREEN_SLOTS}"
        ));
    }
    wrong
}

fn read(file: &str, text: &str) -> Result<WornSlotFile, ContentError> {
    if text.len() > MAX_WORN_SLOT_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_WORN_SLOT_FILE_BYTES}", text.len());
        return Err(problem(file, message));
    }
    let slot: WornSlotFile =
        parse_ron_with(&ron::Options::default(), text).map_err(|error| ContentError::Parse {
            file: file.to_owned(),
            error,
        })?;
    if (1..=MAX_COUNT).contains(&slot.count) {
        Ok(slot)
    } else {
        let message = format!("a `count` of {}, expected 1 to {MAX_COUNT}", slot.count);
        Err(problem(file, message))
    }
}

fn problem(at: &str, message: String) -> ContentError {
    ContentError::WornSlot {
        at: at.to_owned(),
        message,
    }
}

#[cfg(test)]
mod tests;
