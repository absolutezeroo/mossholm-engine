//! A creature's file that says only what differs from another's (`based_on`, ADR 0102), and what other packs change of
//! it ([`super::changes`]): all of them put together, before anything is checked.

use std::collections::{BTreeMap, BTreeSet};

use super::changes::Changes;
use super::{Written, problem};
use crate::ContentError;
use crate::changes::holds;
use crate::checks::{Checks, whole_name};
use crate::creatures::{
    Breeds, CreatureFile, CreatureHome, CreatureStatus, CreatureTest, Deed, Feeling, Grows, Heeds,
    MAX_BASED_ON, Shows, Step, Takes, TakesGauge, TraitMoves, Voice, WhenStruck, Who, Worth,
};
use crate::gauges::GaugeTest;

/// The creatures of `written` with what each takes from the one it is based on, and with the `changes` made of them: those
/// of a creature are made before what is based on it says what differs. One whose chain is not sound is left out,
/// and why is among `errors`, unless the file it is based on is what is wrong: `kinds` has that one's name then.
pub(super) fn all_whole<'a>(
    (written, kinds): (&BTreeMap<String, Written<'a>>, &BTreeSet<String>),
    needs: &BTreeMap<&str, BTreeSet<String>>,
    changes: &Changes<'a>,
    errors: &mut Vec<ContentError>,
) -> BTreeMap<String, Written<'a>> {
    let none = BTreeSet::new();
    let mut whole = BTreeMap::new();
    let mut done = Done::default();
    for (name, one) in written {
        let mut checks = Checks {
            at: one.file.clone(),
            pack: one.pack,
            needs: needs.get(one.pack).unwrap_or(&none),
            errors: &mut *errors,
            problem,
        };
        let Some(chain) = checks.chain(name, one, (written, kinds)) else {
            continue;
        };
        let by: Vec<&Written<'_>> = (chain.iter())
            .flat_map(|(name, _)| changes.of(name))
            .map(|(_, change)| change)
            .collect();
        if one.says.based_on.is_none() && !one.says.without.is_empty() {
            checks.refuse("`without`: it is `based_on` nothing".to_owned());
        }
        let says = if one.says.based_on.is_some() || !by.is_empty() {
            said_twice(&mut checks, one);
            checks.put_together(&chain, changes, &mut done)
        } else {
            one.says.clone()
        };
        let mut file = one.file.clone();
        if !by.is_empty() {
            // What is wrong of it may be of any of them.
            let files: Vec<&str> = by.iter().map(|change| change.file.as_str()).collect();
            file = format!("{file}, changed by {}", files.join(", "));
        }
        let one = Written {
            file,
            pack: one.pack,
            says,
            changed_by: by.iter().map(|change| change.pack).collect(),
        };
        whole.insert(name.clone(), one);
    }
    changes.refuse_not_there(&done.made, &done.found, errors);
    whole
}

/// What came of the changes: the files that some creature was made with, and what each took away that was there.
#[derive(Default)]
struct Done {
    made: BTreeSet<usize>,
    found: BTreeSet<(usize, String)>,
}

impl Checks<'_> {
    /// The file `one` of the creature `name`, then the one it is based on, and so on to one that is based on none, each
    /// with the name of its creature.
    fn chain<'w, 'a>(
        &mut self,
        name: &str,
        one: &'w Written<'a>,
        (written, kinds): (&'w BTreeMap<String, Written<'a>>, &BTreeSet<String>),
    ) -> Option<Vec<(String, &'w Written<'a>)>> {
        let mut chain = vec![(name.to_owned(), one)];
        let mut names = BTreeSet::from([name.to_owned()]);
        let mut last = one;
        while let Some(base) = &last.says.based_on {
            let own = chain.len() == 1;
            let whole = match whole_name(base, last.pack, self.needs) {
                Ok(whole) => whole,
                Err(message) => {
                    // That of another file is told with that file.
                    if own {
                        self.refuse(format!("`based_on`: {message}"));
                    }
                    return None;
                }
            };
            if !names.insert(whole.clone()) {
                self.refuse(format!("`based_on`: it comes round to `{whole}` again"));
                return None;
            }
            if chain.len() > MAX_BASED_ON {
                self.refuse(format!(
                    "`based_on`: more than {MAX_BASED_ON} files one on the other"
                ));
                return None;
            }
            let Some(next) = written.get(&whole) else {
                if own && !kinds.contains(&whole) {
                    self.refuse(format!("`based_on`: no pack has the creature `{whole}`"));
                }
                return None;
            };
            chain.push((whole, next));
            last = next;
        }
        Some(chain)
    }

    /// What the first of `chain` comes to, each saying what differs from the next with its `changes`.
    fn put_together(
        &mut self,
        chain: &[(String, &Written<'_>)],
        changes: &Changes<'_>,
        done: &mut Done,
    ) -> CreatureFile {
        let mut all = CreatureFile::default();
        // What the changes took away: a file that leaves it out as well is not at fault.
        let mut gone: Vec<String> = Vec::new();
        for (at, (name, one)) in chain.iter().enumerate().rev() {
            let mut says = one.says.clone();
            // The names of each are of its own pack.
            whole_names(&mut says, one.pack);
            for part in std::mem::take(&mut says.without) {
                let whole = whole_part(&part, one.pack);
                let there =
                    leave_out(&mut all, &whole) || gone.iter().any(|gone| holds(gone, &whole));
                // What another file leaves out is told with that file, and that it is based on none is told already.
                if !there && at == 0 && one.says.based_on.is_some() {
                    self.refuse(format!(
                        "`without`: what it is based on has no `{part}` (a field, or `does.name`, `takes.name`, `gauges.name`, `calls.name`, `strikes.name`, `traits.name`, `shows.name`, `resists.name`)"
                    ));
                }
            }
            lay_over(&mut all, says, Lists::Whole);
            for (place, change) in changes.of(name) {
                done.made.insert(place);
                let mut says = change.says.clone();
                for part in std::mem::take(&mut says.without) {
                    // What another change took away first is no mistake of this one.
                    if leave_out(&mut all, &part) || gone.iter().any(|gone| holds(gone, &part)) {
                        done.found.insert((place, part.clone()));
                        gone.push(part);
                    }
                }
                lay_over(&mut all, says, Lists::Added);
            }
        }
        all
    }
}

/// Refuses what `one` itself says twice: once put together, the last would take the place of the first.
pub(super) fn said_twice(checks: &mut Checks<'_>, one: &Written<'_>) {
    let says = &one.says;
    let gauges = (says.gauges.keys()).map(|name| {
        let mut name = name.clone();
        whole(&mut name, one.pack);
        ("gauges", name)
    });
    let resists = (says.resists.keys()).map(|name| {
        let mut name = name.clone();
        whole(&mut name, one.pack);
        ("resists", name)
    });
    let deeds = says.does.iter().map(|deed| ("does", deed.name.clone()));
    let rules = says.takes.iter().map(|rule| ("takes", rule.name.clone()));
    let shows = says.shows.iter().map(|one| ("shows", one.name.clone()));
    let mut seen = BTreeSet::new();
    for (field, name) in gauges.chain(resists).chain(deeds).chain(rules).chain(shows) {
        if !seen.insert((field, name.clone())) {
            checks.refuse(format!("`{field}`: two are named `{name}`"));
        }
    }
}

/// What becomes of a list laid over another, but for entries that find one of their name there.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lists {
    /// It takes the place of the other.
    Whole,
    /// Its entries come after the others, but for those that are there. The rules of `takes`, and what it `shows`, have names,
    /// and an order: the first that fits is done, so that new ones come before the others, where one that always fits
    /// would hide them.
    Added,
}

/// `over` says what differs from `all`.
fn lay_over(all: &mut CreatureFile, over: CreatureFile, lists: Lists) {
    let CreatureFile {
        based_on: _,
        without: _,
        body,
        tags,
        gauges,
        senses,
        feels,
        group,
        calls,
        voice,
        heeds,
        does,
        takes,
        shows,
        ways,
        gives,
        resists_push,
        strikes,
        struck,
        statuses,
        home,
        grows,
        breeds,
        traits,
        resists,
    } = over;
    fn one<T>(all: &mut Option<T>, over: Option<T>) {
        if over.is_some() {
            *all = over;
        }
    }
    fn list<T: PartialEq>(all: &mut Vec<T>, over: Vec<T>, lists: Lists) {
        if lists == Lists::Whole {
            if !over.is_empty() {
                *all = over;
            }
            return;
        }
        for entry in over {
            if !all.contains(&entry) {
                all.push(entry);
            }
        }
    }
    fn named<T>(all: &mut Vec<T>, over: Vec<T>, name: fn(&T) -> &str) {
        for entry in over {
            match all.iter_mut().find(|other| name(other) == name(&entry)) {
                Some(other) => *other = entry,
                None => all.push(entry),
            }
        }
    }
    one(&mut all.body, body);
    list(&mut all.tags, tags, lists);
    all.gauges.extend(gauges);
    one(&mut all.senses, senses);
    list(&mut all.feels, feels, lists);
    one(&mut all.group, group);
    all.calls.extend(calls);
    list(&mut all.voice, voice, lists);
    list(&mut all.heeds, heeds, lists);
    named(&mut all.does, does, |deed| &deed.name);
    let there = (all.takes.len(), all.shows.len());
    named(&mut all.takes, takes, |rule| &rule.name);
    named(&mut all.shows, shows, |one| &one.name);
    if lists == Lists::Added {
        all.takes.rotate_left(there.0);
        all.shows.rotate_left(there.1);
    }
    one(&mut all.ways, ways);
    one(&mut all.gives, gives);
    one(&mut all.resists_push, resists_push);
    all.strikes.extend(strikes);
    one(&mut all.struck, struck);
    list(&mut all.statuses, statuses, lists);
    one(&mut all.home, home);
    one(&mut all.grows, grows);
    one(&mut all.breeds, breeds);
    all.traits.extend(traits);
    all.resists.extend(resists);
}

/// What a `without` of the pack `pack` names, a gauge or a harm by its whole name.
pub(super) fn whole_part(part: &str, pack: &str) -> String {
    match part.split_once('.') {
        Some((field @ ("gauges" | "resists"), name)) => {
            let mut name = name.to_owned();
            whole(&mut name, pack);
            format!("{field}.{name}")
        }
        _ => part.to_owned(),
    }
}

/// Takes `part`, as [`whole_part`] gives it, out of `all`; whether it was there.
fn leave_out(all: &mut CreatureFile, part: &str) -> bool {
    fn list<T>(all: &mut Vec<T>) -> bool {
        !std::mem::take(all).is_empty()
    }
    fn named<T>(all: &mut Vec<T>, is: impl Fn(&T) -> bool) -> bool {
        let before = all.len();
        all.retain(|entry| !is(entry));
        all.len() < before
    }
    match part.split_once('.') {
        Some(("does", name)) => named(&mut all.does, |deed| deed.name == name),
        Some(("takes", name)) => named(&mut all.takes, |rule| rule.name == name),
        Some(("shows", name)) => named(&mut all.shows, |one| one.name == name),
        Some(("calls", name)) => all.calls.remove(name).is_some(),
        Some(("strikes", name)) => all.strikes.remove(name).is_some(),
        Some(("traits", name)) => all.traits.remove(name).is_some(),
        Some(("gauges", name)) => all.gauges.remove(name).is_some(),
        Some(("resists", name)) => all.resists.remove(name).is_some(),
        Some(_) => false,
        None => match part {
            "tags" => list(&mut all.tags),
            "gauges" => !std::mem::take(&mut all.gauges).is_empty(),
            "senses" => all.senses.take().is_some(),
            "feels" => list(&mut all.feels),
            "group" => all.group.take().is_some(),
            "calls" => !std::mem::take(&mut all.calls).is_empty(),
            "voice" => list(&mut all.voice),
            "heeds" => list(&mut all.heeds),
            "does" => list(&mut all.does),
            "takes" => list(&mut all.takes),
            "shows" => list(&mut all.shows),
            "ways" => all.ways.take().is_some(),
            "gives" => all.gives.take().is_some(),
            "resists_push" => all.resists_push.take().is_some(),
            "strikes" => !std::mem::take(&mut all.strikes).is_empty(),
            "struck" => all.struck.take().is_some(),
            "statuses" => list(&mut all.statuses),
            "home" => all.home.take().is_some(),
            "grows" => all.grows.take().is_some(),
            "breeds" => all.breeds.take().is_some(),
            "traits" => !std::mem::take(&mut all.traits).is_empty(),
            "resists" => !std::mem::take(&mut all.resists).is_empty(),
            _ => false,
        },
    }
}

/// `name`, or `#name` for a tag, with the pack it is of.
fn whole(name: &mut String, pack: &str) {
    if name.contains(':') {
        return;
    }
    *name = match name.strip_prefix('#') {
        Some(tag) => format!("#{pack}:{tag}"),
        None => format!("{pack}:{name}"),
    };
}

fn all_of(names: &mut [String], each: &mut dyn FnMut(&mut String)) {
    for name in names {
        each(name);
    }
}

/// Every name that a file of `pack` says without its pack, made whole: it is laid under a file that may be of another.
pub(super) fn whole_names(file: &mut CreatureFile, pack: &str) {
    every_name(file, &mut |name| whole(name, pack));
}

/// Does `each` to every name of something of a pack that `file` says, but for its `based_on` and its `without`: a tag has its `#`.
pub(super) fn every_name(file: &mut CreatureFile, each: &mut dyn FnMut(&mut String)) {
    let CreatureFile {
        based_on: _,
        without: _,
        body,
        tags,
        gauges,
        senses: _,
        feels,
        group,
        // By names of its own.
        calls,
        voice,
        heeds,
        does,
        takes,
        shows,
        ways,
        gives,
        resists_push: _,
        strikes,
        struck,
        statuses,
        home,
        grows,
        breeds,
        traits,
        resists,
    } = file;
    for name in body.iter_mut().chain(gives) {
        each(name);
    }
    all_of(tags, each);
    *resists = std::mem::take(resists)
        .into_iter()
        .map(|(mut name, percent)| {
            each(&mut name);
            (name, percent)
        })
        .collect();
    *gauges = std::mem::take(gauges)
        .into_iter()
        .map(|(mut name, mut rules)| {
            each(&mut name);
            for when in (rules.changes.iter_mut()).filter_map(|change| change.when.as_mut()) {
                of_gauges(when, each);
            }
            (name, rules)
        })
        .collect();
    for Feeling {
        of, gauge, when, ..
    } in feels
    {
        who(of, each);
        each(gauge);
        maybe(when, each);
    }
    if let Some(group) = group {
        all_of(&mut group.of, each);
    }
    for about in calls.values_mut().filter_map(|call| call.about.as_mut()) {
        who(about, each);
    }
    for Voice { when, .. } in voice {
        maybe(when, each);
    }
    for Heeds {
        of, gauge, when, ..
    } in heeds
    {
        who(of, each);
        each(gauge);
        maybe(when, each);
    }
    for deed in does {
        of_deed(deed, each);
    }
    for Takes {
        of,
        when,
        gauges,
        gives,
        leaves,
        becomes,
        ..
    } in takes
    {
        all_of(of, each);
        maybe(when, each);
        for name in gives.iter_mut().chain(leaves).chain(becomes) {
            each(name);
        }
        for TakesGauge { gauge, .. } in gauges {
            each(gauge);
        }
    }
    for Shows { when, .. } in shows {
        of_test(when, each);
    }
    if let Some(ways) = ways {
        for names in [&mut ways.never, &mut ways.avoids, &mut ways.likes] {
            all_of(names, each);
        }
    }
    for strike in strikes.values_mut() {
        // One that throws has none.
        if !strike.harm.is_empty() {
            each(&mut strike.harm);
        }
        if let Some(throws) = &mut strike.throws {
            each(&mut throws.projectile);
        }
    }
    if let Some(WhenStruck { gauges, back, .. }) = struck {
        for TakesGauge { gauge, .. } in gauges {
            each(gauge);
        }
        if let Some(back) = back {
            each(&mut back.harm);
        }
    }
    for CreatureStatus { status, when } in statuses {
        each(status);
        of_test(when, each);
    }
    if let Some(CreatureHome { on }) = home {
        all_of(on, each);
    }
    if let Some(Grows { into, .. }) = grows {
        each(into);
    }
    if let Some(Breeds {
        with,
        when,
        gauges,
        young,
        ..
    }) = breeds
    {
        all_of(with, each);
        maybe(when, each);
        for TakesGauge { gauge, .. } in gauges {
            each(gauge);
        }
        if let Some(young) = young {
            each(young);
        }
    }
    for one in traits.values_mut() {
        match &mut one.moves {
            TraitMoves::Feels(gauge) | TraitMoves::Needs(gauge) => each(gauge),
            TraitMoves::Gives | TraitMoves::Nothing => {}
        }
    }
}

fn of_deed(deed: &mut Deed, each: &mut dyn FnMut(&mut String)) {
    for worth in &mut deed.by {
        match worth {
            Worth::Low(gauge) | Worth::High(gauge) | Worth::Between { gauge, .. } => {
                each(gauge);
            }
            Worth::Near { who: near, .. } => who(near, each),
        }
    }
    maybe(&mut deed.when, each);
    maybe(&mut deed.lasts, each);
    for step in std::iter::once(&mut deed.step).chain(&mut deed.then) {
        match step {
            Step::LookAt { who: one, .. }
            | Step::Approach { who: one, .. }
            | Step::Follow { who: one, .. }
            | Step::Attack { who: one, .. }
            | Step::Flee { from: one, .. } => who(one, each),
            Step::GoTo { blocks, .. } | Step::Breaks { blocks, .. } | Step::Opens { blocks } => {
                all_of(blocks, each);
            }
            Step::EatItem { items, .. } => all_of(items, each),
            Step::Adds { gauge, .. } => each(gauge),
            Step::Gives(table) => each(table),
            Step::Brings { creature, .. } => each(creature),
            Step::Wander { .. }
            | Step::Stand { .. }
            | Step::LookAround { .. }
            | Step::Act { .. }
            | Step::Sleep { .. }
            | Step::Hide { .. }
            | Step::ToCover { .. }
            | Step::Circle { .. }
            | Step::GoHome { .. }
            | Step::GoToPlace { .. }
            | Step::Breed
            | Step::Call(_) => {}
        }
    }
}

fn who(who: &mut Who, each: &mut dyn FnMut(&mut String)) {
    match who {
        Who::OneOf(names) | Who::Holding(names) => all_of(names, each),
        Who::Cause(gauge) => each(gauge),
        Who::Player
        | Who::Leader
        | Who::Group
        | Who::Trusted(_)
        | Who::Stranger(_)
        | Who::Striker
        | Who::Parent
        | Who::Young
        | Who::Mate => {}
    }
}

fn maybe(test: &mut Option<CreatureTest>, each: &mut dyn FnMut(&mut String)) {
    if let Some(test) = test {
        of_test(test, each);
    }
}

fn of_test(test: &mut CreatureTest, each: &mut dyn FnMut(&mut String)) {
    match test {
        CreatureTest::Gauge { name, .. } => each(name),
        CreatureTest::Knows { who: known, .. } => who(known, each),
        CreatureTest::On(blocks) => all_of(blocks, each),
        CreatureTest::All(tests) | CreatureTest::Any(tests) => {
            for test in tests {
                of_test(test, each);
            }
        }
        CreatureTest::Not(test) => of_test(test, each),
        CreatureTest::Weather(names) => all_of(names, each),
        CreatureTest::Hours { .. }
        | CreatureTest::InFluid
        | CreatureTest::HoldsOn
        | CreatureTest::GroupOf(_)
        | CreatureTest::Lit { .. }
        | CreatureTest::HarmedWithin(_)
        | CreatureTest::HomeWithin(_)
        | CreatureTest::UnderSky => {}
    }
}

fn of_gauges(test: &mut GaugeTest, each: &mut dyn FnMut(&mut String)) {
    match test {
        GaugeTest::Gauge { name, .. } => each(name),
        GaugeTest::All(tests) | GaugeTest::Any(tests) => {
            for test in tests {
                of_gauges(test, each);
            }
        }
        GaugeTest::Not(test) => of_gauges(test, each),
        GaugeTest::Walking
        | GaugeTest::Sprinting
        | GaugeTest::Sneaking
        | GaugeTest::Swimming
        | GaugeTest::Flying
        | GaugeTest::Gliding
        | GaugeTest::Still
        | GaugeTest::InFluid
        | GaugeTest::Breathless => {}
    }
}
