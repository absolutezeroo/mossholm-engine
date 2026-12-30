//! A creature's file that says only what differs from another's (`based_on`, ADR 0102): the two put together, before
//! anything of them is checked.

use std::collections::{BTreeMap, BTreeSet};

use super::Written;
use crate::ContentError;
use crate::checks::{Checks, whole_name};
use crate::creatures::{
    CreatureFile, CreatureHome, CreatureTest, Deed, Feeling, Grows, Heeds, MAX_BASED_ON, Step,
    Takes, TakesGauge, Voice, WhenStruck, Who, Worth,
};
use crate::gauges::GaugeTest;

/// The creatures of `written` with what each takes from the one it is based on. One whose chain is not sound is left out,
/// and why is among `errors`, unless the file it is based on is what is wrong: `kinds` has that one's name then.
pub(super) fn all_whole<'a>(
    written: &BTreeMap<String, Written<'a>>,
    kinds: &BTreeSet<String>,
    needs: &BTreeMap<&str, BTreeSet<String>>,
    (problem, errors): (fn(&str, String) -> ContentError, &mut Vec<ContentError>),
) -> BTreeMap<String, Written<'a>> {
    let none = BTreeSet::new();
    let mut whole = BTreeMap::new();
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
        let says = if one.says.based_on.is_some() {
            checks.said_twice(one);
            checks.put_together(&chain)
        } else {
            if !one.says.without.is_empty() {
                checks.refuse("`without`: it is `based_on` nothing".to_owned());
            }
            one.says.clone()
        };
        let one = Written {
            file: one.file.clone(),
            pack: one.pack,
            says,
        };
        whole.insert(name.clone(), one);
    }
    whole
}

impl Checks<'_> {
    /// The file `one` of the creature `name`, then the one it is based on, and so on to one that is based on none.
    fn chain<'w, 'a>(
        &mut self,
        name: &str,
        one: &'w Written<'a>,
        (written, kinds): (&'w BTreeMap<String, Written<'a>>, &BTreeSet<String>),
    ) -> Option<Vec<&'w Written<'a>>> {
        let mut chain = vec![one];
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
            chain.push(next);
            last = next;
        }
        Some(chain)
    }

    /// Refuses what `one` itself says twice: once put together, the last would take the place of the first.
    fn said_twice(&mut self, one: &Written<'_>) {
        let says = &one.says;
        let gauges = (says.gauges.keys()).map(|name| {
            let mut name = name.clone();
            whole(&mut name, one.pack);
            ("gauges", name)
        });
        let deeds = says.does.iter().map(|deed| ("does", deed.name.clone()));
        let rules = says.takes.iter().map(|rule| ("takes", rule.name.clone()));
        let mut seen = BTreeSet::new();
        for (field, name) in gauges.chain(deeds).chain(rules) {
            if !seen.insert((field, name.clone())) {
                self.refuse(format!("`{field}`: two are named `{name}`"));
            }
        }
    }

    /// What the first of `chain` comes to, each saying what differs from the next.
    fn put_together(&mut self, chain: &[&Written<'_>]) -> CreatureFile {
        let mut all = CreatureFile::default();
        for (at, one) in chain.iter().enumerate().rev() {
            let mut says = one.says.clone();
            // The names of each are of its own pack.
            whole_names(&mut says, one.pack);
            for part in std::mem::take(&mut says.without) {
                // What another file leaves out is told with that file.
                if !leave_out(&mut all, &part, one.pack) && at == 0 {
                    self.refuse(format!(
                        "`without`: what it is based on has no `{part}` (a field, or `does.name`, `takes.name`, `gauges.name`, `calls.name`, `strikes.name`)"
                    ));
                }
            }
            lay_over(&mut all, says);
        }
        all
    }
}

/// `over` says what differs from `all`.
fn lay_over(all: &mut CreatureFile, over: CreatureFile) {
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
        ways,
        gives,
        resists_push,
        strikes,
        struck,
        home,
        grows,
    } = over;
    fn one<T>(all: &mut Option<T>, over: Option<T>) {
        if over.is_some() {
            *all = over;
        }
    }
    fn list<T>(all: &mut Vec<T>, over: Vec<T>) {
        if !over.is_empty() {
            *all = over;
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
    list(&mut all.tags, tags);
    all.gauges.extend(gauges);
    one(&mut all.senses, senses);
    list(&mut all.feels, feels);
    one(&mut all.group, group);
    all.calls.extend(calls);
    list(&mut all.voice, voice);
    list(&mut all.heeds, heeds);
    named(&mut all.does, does, |deed| &deed.name);
    named(&mut all.takes, takes, |rule| &rule.name);
    one(&mut all.ways, ways);
    one(&mut all.gives, gives);
    one(&mut all.resists_push, resists_push);
    all.strikes.extend(strikes);
    one(&mut all.struck, struck);
    one(&mut all.home, home);
    one(&mut all.grows, grows);
}

/// Takes `part` out of `all`; whether it was there.
fn leave_out(all: &mut CreatureFile, part: &str, pack: &str) -> bool {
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
        Some(("calls", name)) => all.calls.remove(name).is_some(),
        Some(("strikes", name)) => all.strikes.remove(name).is_some(),
        Some(("gauges", name)) => {
            let mut name = name.to_owned();
            whole(&mut name, pack);
            all.gauges.remove(&name).is_some()
        }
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
            "ways" => all.ways.take().is_some(),
            "gives" => all.gives.take().is_some(),
            "resists_push" => all.resists_push.take().is_some(),
            "strikes" => !std::mem::take(&mut all.strikes).is_empty(),
            "struck" => all.struck.take().is_some(),
            "home" => all.home.take().is_some(),
            "grows" => all.grows.take().is_some(),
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

fn all_of(names: &mut [String], pack: &str) {
    for name in names {
        whole(name, pack);
    }
}

/// Every name that a file of `pack` says without its pack, made whole: it is laid under a file that may be of another.
fn whole_names(file: &mut CreatureFile, pack: &str) {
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
        ways,
        gives,
        resists_push: _,
        strikes,
        struck,
        home,
        grows,
    } = file;
    for name in body.iter_mut().chain(gives) {
        whole(name, pack);
    }
    all_of(tags, pack);
    *gauges = std::mem::take(gauges)
        .into_iter()
        .map(|(mut name, mut rules)| {
            whole(&mut name, pack);
            for when in (rules.changes.iter_mut()).filter_map(|change| change.when.as_mut()) {
                of_gauges(when, pack);
            }
            (name, rules)
        })
        .collect();
    for Feeling {
        of, gauge, when, ..
    } in feels
    {
        who(of, pack);
        whole(gauge, pack);
        maybe(when, pack);
    }
    if let Some(group) = group {
        all_of(&mut group.of, pack);
    }
    for about in calls.values_mut().filter_map(|call| call.about.as_mut()) {
        who(about, pack);
    }
    for Voice { when, .. } in voice {
        maybe(when, pack);
    }
    for Heeds {
        of, gauge, when, ..
    } in heeds
    {
        who(of, pack);
        whole(gauge, pack);
        maybe(when, pack);
    }
    for deed in does {
        of_deed(deed, pack);
    }
    for Takes {
        of, when, gauges, ..
    } in takes
    {
        all_of(of, pack);
        maybe(when, pack);
        for TakesGauge { gauge, .. } in gauges {
            whole(gauge, pack);
        }
    }
    if let Some(ways) = ways {
        for names in [&mut ways.never, &mut ways.avoids, &mut ways.likes] {
            all_of(names, pack);
        }
    }
    for strike in strikes.values_mut() {
        whole(&mut strike.harm, pack);
    }
    if let Some(WhenStruck { gauges, .. }) = struck {
        for TakesGauge { gauge, .. } in gauges {
            whole(gauge, pack);
        }
    }
    if let Some(CreatureHome { on }) = home {
        all_of(on, pack);
    }
    if let Some(Grows { into, .. }) = grows {
        whole(into, pack);
    }
}

fn of_deed(deed: &mut Deed, pack: &str) {
    for worth in &mut deed.by {
        match worth {
            Worth::Low(gauge) | Worth::High(gauge) | Worth::Between { gauge, .. } => {
                whole(gauge, pack);
            }
            Worth::Near { who: near, .. } => who(near, pack),
        }
    }
    maybe(&mut deed.when, pack);
    maybe(&mut deed.lasts, pack);
    for step in std::iter::once(&mut deed.step).chain(&mut deed.then) {
        match step {
            Step::LookAt { who: one, .. }
            | Step::Approach { who: one, .. }
            | Step::Follow { who: one, .. }
            | Step::Attack { who: one, .. }
            | Step::Flee { from: one, .. } => who(one, pack),
            Step::GoTo { blocks, .. } => all_of(blocks, pack),
            Step::Adds { gauge, .. } => whole(gauge, pack),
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
            | Step::Call(_) => {}
        }
    }
}

fn who(who: &mut Who, pack: &str) {
    match who {
        Who::OneOf(names) | Who::Holding(names) => all_of(names, pack),
        Who::Cause(gauge) => whole(gauge, pack),
        Who::Player
        | Who::Leader
        | Who::Group
        | Who::Trusted(_)
        | Who::Stranger(_)
        | Who::Striker
        | Who::Parent
        | Who::Young => {}
    }
}

fn maybe(test: &mut Option<CreatureTest>, pack: &str) {
    if let Some(test) = test {
        of_test(test, pack);
    }
}

fn of_test(test: &mut CreatureTest, pack: &str) {
    match test {
        CreatureTest::Gauge { name, .. } => whole(name, pack),
        CreatureTest::Knows { who: known, .. } => who(known, pack),
        CreatureTest::On(blocks) => all_of(blocks, pack),
        CreatureTest::All(tests) | CreatureTest::Any(tests) => {
            for test in tests {
                of_test(test, pack);
            }
        }
        CreatureTest::Not(test) => of_test(test, pack),
        CreatureTest::Weather(names) => all_of(names, pack),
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

fn of_gauges(test: &mut GaugeTest, pack: &str) {
    match test {
        GaugeTest::Gauge { name, .. } => whole(name, pack),
        GaugeTest::All(tests) | GaugeTest::Any(tests) => {
            for test in tests {
                of_gauges(test, pack);
            }
        }
        GaugeTest::Not(test) => of_gauges(test, pack),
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
