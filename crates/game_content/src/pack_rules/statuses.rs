//! Reads the statuses of a set of packs (`rules/statuses/<name>.ron`, ADR 0086), with what packs change of those of others
//! (`rules/status_changes/<name>.ron`), every error collected, those of the gauges, the harms, the fluids, the blocks and the consumed items that name what no pack has
//! included.

use std::collections::{BTreeMap, BTreeSet};

use crate::blocks::{BodyDeed, LoadedPacks};
use crate::changed_files::{ChangeSource, Changed, Own, changed};
use crate::checks::named_files;
use crate::gauges::may_name;
use crate::harms::PackHarms;
use crate::realms::PackRealms;
use crate::statuses::{
    Again, Allows, Cannot, HANDS_REACH_RANGE, MAX_BODY_PERCENT, MAX_PACK_STATUSES,
    MAX_STATUS_FILE_BYTES, MAX_STATUS_GAUGES, MAX_STATUS_MS, MAX_STATUS_NAME_BYTES, PackStatuses,
    STATUS_FILES, StatusBody, StatusHands, StatusRules,
};
use crate::{ContentError, LoadError, pack::PackManifest, parse_ron_with};

#[cfg(test)]
mod tests;

/// One pack's `rules/statuses/` and `rules/status_changes/` folders as the caller read them.
#[derive(Clone, Copy, Debug)]
pub struct StatusSource<'a, S> {
    /// The pack's folder as messages show it.
    pub dir: &'a str,
    pub manifest: &'a PackManifest,
    /// `(file name, contents)`.
    pub files: &'a [(S, S)],
    /// Those of `rules/status_changes/`, the same way.
    pub changes: &'a [(S, S)],
}

/// The least a status that a fluid gives lasts, in milliseconds.
const LEAST_OF_A_FLUID_MS: i32 = 1000;

/// A status as its file says it, and those that changed it.
struct Written<'a> {
    file: String,
    /// Whose names it may say.
    pack: &'a PackManifest,
    rules: StatusRules,
}

/// Every status of `packs`, as they change it, whose other files are `loaded` and `harms`.
pub fn load_statuses<S: AsRef<str>>(
    packs: &[StatusSource<'_, S>],
    loaded: &LoadedPacks,
    harms: &PackHarms,
) -> Result<PackStatuses, LoadError> {
    let mut errors = Vec::new();
    let mut written: BTreeMap<String, Written<'_>> = BTreeMap::new();
    // Statuses whose file is there but is not read: what names them is not at fault.
    let mut broken: BTreeSet<String> = BTreeSet::new();
    let mut own: BTreeMap<String, Own<'_>> = BTreeMap::new();
    for pack in packs {
        let folder = format!("{}/rules/statuses", pack.dir);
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
    let changed = changed(&STATUS_FILES, &sources, &own, &mut errors);
    for (name, own) in &own {
        let change = changed.get(name);
        match read(own, name, change) {
            Ok(rules) => {
                let (file, pack) = match change {
                    Some(change) => (change.at.clone(), &change.pack),
                    None => (own.file.clone(), own.pack),
                };
                written.insert(name.clone(), Written { file, pack, rules });
            }
            Err(error) => {
                errors.push(error);
                broken.insert(name.clone());
            }
        }
    }
    let count = written.len() + broken.len();
    if count > MAX_PACK_STATUSES {
        let message = format!("{count} statuses, at most {MAX_PACK_STATUSES}");
        errors.push(problem("statuses", message));
    }
    let known = |name: &str| written.contains_key(name) || broken.contains(name);
    for one in written.values() {
        let mut found = problems(&one.rules);
        found.extend(names(one, loaded, harms));
        if let Some(then) = &one.rules.then {
            if let Err(message) = may_name(one.pack, "status", then) {
                found.push(message);
            } else if !known(then) {
                found.push(unknown(then));
            }
        }
        errors.extend(found.into_iter().map(|message| problem(&one.file, message)));
    }
    for (harm, rules) in harms.iter() {
        if let Some(status) = rules.gives.as_deref().filter(|status| !known(status)) {
            errors.push(problem(&format!("harm `{harm}`"), unknown(status)));
        }
    }
    for (block, rule) in &loaded.rules.fluids {
        let contact = &rule.contact;
        for status in contact.gives.iter().chain(&contact.ends) {
            if !known(status) {
                errors.push(problem(&format!("block `{block}`"), unknown(status)));
            }
        }
        // It would be over, and given anew, many times a second.
        if let Some(status) = &contact.gives
            && let Some(lasts) = written.get(status).and_then(|one| one.rules.lasts_s)
            && lasts < LEAST_OF_A_FLUID_MS
        {
            let message = format!("a fluid gives `{status}`: it lasts a second at least");
            errors.push(problem(&format!("block `{block}`"), message));
        }
    }
    for (gauge, rules) in loaded.gauges.iter() {
        for status in rules.gives.iter().map(|given| &given.status) {
            let given = written.get(status).map(|one| &one.rules);
            let message = if !known(status) {
                unknown(status)
            } else if given.is_some_and(|rules| rules.lasts_s.is_some()) {
                format!("a gauge gives `{status}` and takes it off: it has no `lasts_s`")
            } else if given.is_some_and(|rules| rules.gauges.iter().any(|moved| moved.max != 0)) {
                // It is not saved: its player would come back with a value its bounds have not yet, and one
                // that decides of a bound it goes by could come and go for ever.
                format!("a gauge gives `{status}`: it moves no gauge's `max`")
            } else {
                continue;
            };
            errors.push(problem(&loaded.gauge_at(gauge), message));
        }
    }
    let of_rules = (loaded.rules.responds.deeds()).filter_map(|(block, does)| match does {
        BodyDeed::Give { status, .. } | BodyDeed::End { status } => Some((block, &**status)),
        BodyDeed::Harm { .. } => None,
    });
    for (block, status) in of_rules.collect::<BTreeSet<(&String, &str)>>() {
        if !known(status) {
            errors.push(problem(&format!("block `{block}`"), unknown(status)));
        }
    }
    errors.extend(given_by_items(&written, &broken, loaded, harms));
    let consumed = &loaded.rules.consumed;
    for (item, message) in consumed.unknown_names(&loaded.gauges, harms, known) {
        errors.push(problem(&format!("item `{item}`"), message));
    }
    if errors.is_empty() {
        Ok(PackStatuses(
            written
                .into_iter()
                .map(|(name, one)| (name, one.rules))
                .collect(),
        ))
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// Each status that something gives when it happens, with what does, but for a status that another follows.
fn given_at_once<'a>(
    loaded: &'a LoadedPacks,
    harms: &'a PackHarms,
) -> impl Iterator<Item = (String, &'a str)> {
    let struck = (loaded.rules.improvements.given_struck())
        .map(|(status, name)| (format!("improvement `{name}`"), status));
    let gauges = loaded.gauges.iter().flat_map(move |(gauge, rules)| {
        let given = rules.gives.iter().map(|given| &*given.status);
        given.map(move |status| (loaded.gauge_at(gauge), status))
    });
    let of_harms = harms.iter().filter_map(|(harm, rules)| {
        let status = rules.gives.as_deref()?;
        Some((format!("harm `{harm}`"), status))
    });
    let fluids = loaded.rules.fluids.iter().filter_map(|(block, rule)| {
        let status = rule.contact.gives.as_deref()?;
        Some((format!("block `{block}`"), status))
    });
    let blocks = (loaded.rules.responds.deeds()).filter_map(|(block, does)| match does {
        BodyDeed::Give { status, .. } => Some((format!("block `{block}`"), &**status)),
        BodyDeed::End { .. } | BodyDeed::Harm { .. } => None,
    });
    let consumed = loaded.rules.consumed.iter().flat_map(|(item, rules)| {
        let given = rules.gives.iter().map(|given| &*given.status);
        given.map(move |status| (format!("item `{item}`"), status))
    });
    (gauges.chain(of_harms).chain(fluids).chain(struck))
        .chain(blocks)
        .chain(consumed)
}

/// What is wrong with the statuses that `realms` give whoever is in them: they are held to what items give for as long as
/// they are worn. Once the statuses of `loaded` are read.
pub(super) fn given_by_realms(realms: &PackRealms, loaded: &LoadedPacks) -> Vec<ContentError> {
    let rules = &loaded.rules;
    let mut by_realms: BTreeMap<&str, String> = BTreeMap::new();
    let mut found = Vec::new();
    for (realm, def) in realms.iter() {
        let realm = format!("realm `{realm}`");
        for status in &def.statuses {
            // One that is not there is told where the realms are read.
            let Some(status_rules) = rules.statuses.0.get(status) else {
                continue;
            };
            let mut wrong = Vec::new();
            if status_rules.lasts_s.is_some() {
                wrong.push("it has no `lasts_s`");
            }
            // Gone out of and come back to, it would do it again.
            if status_rules.gauges.iter().any(|moved| moved.once != 0) {
                wrong.push("it moves no gauge at `once`");
            }
            for wrong in wrong {
                let message = format!("it gives `{status}` to whoever is there: {wrong}");
                found.push(problem(&realm, message));
            }
            by_realms.entry(status).or_insert_with(|| realm.clone());
        }
    }
    if by_realms.is_empty() {
        return found;
    }
    let followed = rules.statuses.0.iter().filter_map(|(name, one)| {
        let then = one.then.as_deref()?;
        Some((format!("status `{name}`"), then))
    });
    let given = given_at_once(loaded, &rules.harms).chain(followed);
    let given = given.map(|(at, status)| (at, status, "gives"));
    let fluids = rules.fluids.iter().flat_map(|(block, rule)| {
        let ended = rule.contact.ends.iter();
        ended.map(move |status| (format!("block `{block}`"), &**status, "ends"))
    });
    // A block says the same in each of its states.
    let twice: BTreeSet<(String, &str, &str)> = given.chain(fluids).collect();
    for (at, status, does) in twice {
        if let Some(realm) = by_realms.get(status) {
            let message = format!("it {does} `{status}`, which {realm} gives to whoever is there");
            found.push(problem(&at, message));
        }
    }
    found
}

/// What is wrong with the statuses items give for as long as they are held, which nothing else may give.
fn given_by_items(
    written: &BTreeMap<String, Written<'_>>,
    broken: &BTreeSet<String>,
    loaded: &LoadedPacks,
    harms: &PackHarms,
) -> Vec<ContentError> {
    let (held, improvements) = (&loaded.rules.held, &loaded.rules.improvements);
    let item = |(status, item)| (status, format!("item `{item}`"));
    let improvement = |(status, name)| (status, format!("improvement `{name}`"));
    // What an improvement gives may be given in hand, whatever it is on.
    let mut in_hand: BTreeMap<&str, String> = held.in_hand().into_iter().map(item).collect();
    let mut by_items: BTreeMap<&str, String> = held.statuses().into_iter().map(item).collect();
    for (status, by) in improvements.given().into_iter().map(improvement) {
        in_hand.entry(status).or_insert_with(|| by.clone());
        by_items.entry(status).or_insert(by);
    }
    let mut found = Vec::new();
    for (&status, item) in &by_items {
        let Some(rules) = written.get(status).map(|one| &one.rules) else {
            if !broken.contains(status) {
                found.push(problem(item, unknown(status)));
            }
            continue;
        };
        let mut wrong = Vec::new();
        if rules.lasts_s.is_some() {
            wrong.push("it has no `lasts_s`");
        }
        // Put away and taken out again, it would do it again: life for a turn of the wheel.
        if rules.gauges.iter().any(|moved| moved.once != 0) {
            wrong.push("it moves no gauge at `once`");
        }
        // Worn, it may: that takes more than a turn of the wheel.
        if in_hand.contains_key(status) && rules.gauges.iter().any(|moved| moved.max != 0) {
            wrong.push("it moves no gauge's `max`");
        }
        for wrong in wrong {
            let message = format!("it gives `{status}` as long as it is held or worn: {wrong}");
            found.push(problem(item, message));
        }
    }
    for (status, name) in improvements.given_struck() {
        if !written.contains_key(status) && !broken.contains(status) {
            let at = format!("improvement `{name}`");
            found.push(problem(&at, unknown(status)));
        }
    }
    // Ended by a fluid, it would end and begin again at every tick.
    for (block, rule) in &loaded.rules.fluids {
        for status in &rule.contact.ends {
            if let Some(item) = by_items.get(status.as_str()) {
                let message =
                    format!("it ends `{status}`, which {item} gives as long as it is held or worn");
                found.push(problem(&format!("block `{block}`"), message));
            }
        }
    }
    let followed = written.values().filter_map(|one| {
        let then = one.rules.then.as_deref()?;
        Some((one.file.clone(), then))
    });
    // A block says the same in each of its states.
    let twice: BTreeSet<(String, &str)> = (given_at_once(loaded, harms).chain(followed))
        .filter(|(_, status)| by_items.contains_key(status))
        .collect();
    for (at, status) in twice {
        let item = by_items.get(status).map_or("", String::as_str);
        let message =
            format!("it gives `{status}`, which {item} gives as long as it is held or worn");
        found.push(problem(&at, message));
    }
    found
}

fn unknown(status: &str) -> String {
    format!("no loaded pack has the status `{status}`")
}

fn problem(at: &str, message: String) -> ContentError {
    ContentError::Status {
        at: at.to_owned(),
        message,
    }
}

/// The status `name`, whose own file is `own`, as `change` has it if a pack changes it.
fn read(
    own: &Own<'_>,
    name: &str,
    change: Option<&Changed<'_>>,
) -> Result<StatusRules, ContentError> {
    let (file, text) = match change {
        Some(change) => (change.at.as_str(), change.text()),
        None => (own.file.as_str(), own.text),
    };
    if text.len() > MAX_STATUS_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_STATUS_FILE_BYTES}", text.len());
        return Err(problem(file, message));
    }
    if name.len() > MAX_STATUS_NAME_BYTES {
        let message = format!(
            "the status's name `{name}` is {} bytes, at most {MAX_STATUS_NAME_BYTES}",
            name.len()
        );
        return Err(problem(file, message));
    }
    // `implicit_some`: the file writes `lasts_s: 10`, not `Some(10)`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    if let Some(change) = change {
        return change.parse(&options);
    }
    parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}

/// What one file says that cannot be, by itself.
fn problems(rules: &StatusRules) -> Vec<String> {
    let mut found = Vec::new();
    if let Some(lasts) = rules.lasts_s {
        if !(1..=MAX_STATUS_MS).contains(&lasts) {
            found.push(format!(
                "`lasts_s` is from 0.001 to {}",
                MAX_STATUS_MS / 1000
            ));
        }
    } else {
        if rules.then.is_some() {
            found.push("a status without `lasts_s` is never over: nothing follows it".to_owned());
        }
        if rules.again == Again::Extend {
            found.push("a status without `lasts_s` cannot last longer".to_owned());
        }
    }
    if let Again::Stack(most) = rules.again
        && most < 2
    {
        found.push(format!("`stack({most})` adds nothing up: at least 2"));
    }
    if rules.gauges.len() > MAX_STATUS_GAUGES {
        let count = rules.gauges.len();
        found.push(format!("{count} gauges, at most {MAX_STATUS_GAUGES}"));
    }
    for moved in &rules.gauges {
        let gauge = &moved.gauge;
        if moved.each_s == 0 && moved.once == 0 && moved.max == 0 {
            found.push(format!(
                "`{gauge}`: give it an `each_s`, a `once` or a `max`, not 0"
            ));
        }
        if moved.harm.is_some() && moved.each_s >= 0 && moved.once >= 0 {
            found.push(format!(
                "`{gauge}`: a `harm` is for what goes down, under 0"
            ));
        }
    }
    let StatusBody {
        walk,
        sprint,
        jump,
        gravity,
        climb,
        swim,
        fly,
        glide,
        glide_fall,
    } = rules.body;
    for (field, percent, most) in [
        ("walk", walk, MAX_BODY_PERCENT),
        ("sprint", sprint, MAX_BODY_PERCENT),
        ("jump", jump, MAX_BODY_PERCENT),
        ("gravity", gravity, MAX_BODY_PERCENT),
        ("climb", climb, MAX_BODY_PERCENT),
        ("swim", swim, MAX_BODY_PERCENT),
        ("fly", fly, 0),
        ("glide", glide, MAX_BODY_PERCENT),
    ] {
        if !(-100..=most).contains(&percent) {
            found.push(format!(
                "`body.{field}: {percent}` is not from -100 to {most}"
            ));
        }
    }
    if !(-90..=MAX_BODY_PERCENT).contains(&glide_fall) {
        found.push(format!(
            "`body.glide_fall: {glide_fall}` is not from -90 to {MAX_BODY_PERCENT}"
        ));
    }
    for (allowed, kept, name) in [
        (Allows::Fly, Cannot::Fly, "fly"),
        (Allows::Glide, Cannot::Glide, "glide"),
    ] {
        if rules.allows.contains(&allowed) && rules.cannot.contains(&kept) {
            found.push(format!("`{name}` is in both `allows` and `cannot`"));
        }
    }
    let StatusHands {
        mine,
        reach,
        strike,
        recover,
    } = rules.hands;
    for (field, percent, least) in [
        ("mine", mine, -90),
        ("strike", strike, -100),
        ("recover", recover, -90),
    ] {
        if !(least..=MAX_BODY_PERCENT).contains(&percent) {
            found.push(format!(
                "`hands.{field}: {percent}` is not from {least} to {MAX_BODY_PERCENT}"
            ));
        }
    }
    if rules.resists_push > 100 {
        let percent = rules.resists_push;
        found.push(format!("`resists_push: {percent}` is more than 100"));
    }
    if !HANDS_REACH_RANGE.contains(&reach) {
        let (least, most) = (
            HANDS_REACH_RANGE.start() / 1000,
            HANDS_REACH_RANGE.end() / 1000,
        );
        found.push(format!("`hands.reach` is from {least} to {most}"));
    }
    for (harm, percent) in &rules.resists {
        if !(1..=100).contains(percent) {
            found.push(format!(
                "`resists` `{harm}`: {percent} is not from 1 to 100"
            ));
        }
    }
    found
}

/// The gauges and the harms one names that it may not, or that are not there.
fn names(one: &Written<'_>, loaded: &LoadedPacks, harms: &PackHarms) -> Vec<String> {
    let mut found = Vec::new();
    let harm = |name: &str| harms.iter().find(|(other, _)| *other == name);
    for moved in &one.rules.gauges {
        let gauge = &moved.gauge;
        if let Err(message) = may_name(one.pack, "gauge", gauge) {
            found.push(message);
        } else if !loaded.gauges.iter().any(|(name, _)| name == gauge) {
            found.push(format!("no loaded pack has the gauge `{gauge}`"));
        }
        let Some(name) = &moved.harm else {
            continue;
        };
        match harm(name) {
            Some((_, rules)) if rules.takes_from != *gauge => {
                let takes_from = &rules.takes_from;
                found.push(format!("harm `{name}` takes from `{takes_from}`"));
            }
            Some(_) => {}
            None => found.push(format!("no loaded pack has the harm `{name}`")),
        }
    }
    for name in one.rules.resists.keys() {
        if harm(name).is_none() {
            found.push(format!("no loaded pack has the harm `{name}`"));
        }
    }
    found
}
