//! Reads the creatures of a set of packs (`creatures/<name>.ron`), their groups (`tags/creatures/<name>.ron`) and
//! where they come from (`world/spawns/<name>.ron`, ADR 0096), with what packs change of those of others
//! (`creature_changes/<name>.ron`), every error collected. What a file names comes out whole, and a tag as the names of its members.

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::light::MAX_LIGHT_LEVEL;
use serde::de::DeserializeOwned;

use super::{
    BORN_RANGE, BREEDS_MOST_RANGE, BREEDS_WITHIN_RANGE, BRINGS_AWAY_RANGE, Breeds,
    CIRCLE_HIGH_RANGE, CIRCLE_RADIUS_RANGE, CLINGS_UP_RANGE, CREATURE_BLOW_EVERY_S_RANGE,
    CREATURE_REACH_RANGE, CREATURE_THROW_RANGE, Clings, Creature, CreatureCall, CreatureFile,
    CreatureGroup, CreatureHome, CreatureSenses, CreatureSource, CreatureStatus, CreatureStrike,
    CreatureTagFile, CreatureTest, CreatureThrows, CreatureTrait, CreatureWays, DEED_S_RANGE,
    DEEP_RANGE, DROPS_RANGE, Deed, FLIES_RANGE, Feeling, GROUP_MOST_RANGE, GROUP_WITHIN_RANGE,
    GROWS_S_RANGE, Grows, HARMED_S_RANGE, Heeds, LEAVES_AFTER_S_RANGE, LEAVES_BEYOND_RANGE,
    MAX_ACT_NAME_BYTES, MAX_CALLS, MAX_CREATURE_BLOW, MAX_CREATURE_BREAKS, MAX_CREATURE_BRINGS,
    MAX_CREATURE_BROUGHT, MAX_CREATURE_FILE_BYTES, MAX_CREATURE_GAUGES, MAX_CREATURE_NAME_BYTES,
    MAX_CREATURE_NAMES, MAX_CREATURE_RESISTS, MAX_CREATURE_SHOTS, MAX_CREATURE_STATUSES,
    MAX_CREATURE_STRIKES, MAX_CREATURE_TESTS, MAX_CREATURES, MAX_DEEDS, MAX_FEELINGS, MAX_SHOWS,
    MAX_STEP_BLOWS, MAX_STEPS, MAX_TAKEN_ITEMS, MAX_TAKES, MAX_TAKES_GAUGES, MAX_TRAIT_NAME_BYTES,
    MAX_TRAITS, MAX_TRUST, MAX_WORTHS, Pace, PackCreatures, REMEMBERS_S_RANGE, SEEKS_RANGE,
    SENSES_EVERY_S_RANGE, SENSES_RANGE, Shows, Step, StruckBack, TRAIT_RANGE, Takes, TakesGauge,
    TraitMoves, VOICE_EVERY_S_RANGE, Voice, WITHIN_RANGE, WhenStruck, Who, Worth,
};
use crate::between::Between;
use crate::blocks::LoadedPacks;
use crate::checks::{Checks, named_files, whole_name};
use crate::gauges::{
    AfterDeath, AtMin, GaugeRules, GaugeTest, MAX_GAUGE_NAME_BYTES, MAX_TEST_DEPTH, PackGauges,
    ShownTo, problems,
};
use crate::items::{ItemTags, MAX_PUSH, MAX_SPREAD, THROW_SPEED};
use crate::pack::{PackManifest, is_valid_pack_id, pack_set};
use crate::{ContentError, LoadError, parse_ron_with};

mod based;
mod changes;
mod spawns;

/// A creature as its file says it.
struct Written<'a> {
    file: String,
    pack: &'a str,
    says: CreatureFile,
    /// The packs that changed it, or what it is based on.
    changed_by: BTreeSet<&'a str>,
}

impl Written<'_> {
    /// The packs whose things it may name: those that its own needs, and each that changed it.
    fn needs(&self, needs: &BTreeMap<&str, BTreeSet<String>>) -> BTreeSet<String> {
        let packs = std::iter::once(&self.pack).chain(&self.changed_by);
        let all = packs.filter_map(|pack| needs.get(pack)).flatten();
        all.cloned().collect()
    }
}

/// What the files of creatures may name.
struct Known<'a> {
    loaded: &'a LoadedPacks,
    items: &'a ItemTags,
    /// Every body, and whether it can fly, swim, and hold on to blocks.
    bodies: BTreeMap<&'a str, [bool; 3]>,
    /// Every creature with a file, one that is not read too: what names it is not at fault.
    kinds: BTreeSet<String>,
    /// The creatures of each group, both by their whole names.
    tags: BTreeMap<String, BTreeSet<String>>,
    /// The names of the calls of each creature whose file is read.
    calls: BTreeMap<String, BTreeSet<String>>,
}

/// Every creature of `packs`, whose other files are `loaded`, every error collected.
pub fn load_creatures<S: AsRef<str>>(
    packs: &[CreatureSource<'_, S>],
    loaded: &LoadedPacks,
    items: &ItemTags,
) -> Result<PackCreatures, LoadError> {
    let manifests: Vec<PackManifest> = packs.iter().map(|pack| pack.manifest.clone()).collect();
    let needs: BTreeMap<&str, BTreeSet<String>> = packs
        .iter()
        .map(|pack| pack.manifest.id.as_str())
        .map(|id| (id, pack_set(&manifests, [id])))
        .collect();
    let mut errors = Vec::new();
    let mut known = Known {
        loaded,
        items,
        // The engine's own body flies and swims, and does not hold on.
        bodies: (loaded.bodies.iter())
            .map(|(name, body)| {
                let can = |way: Option<bool>| way.unwrap_or(true);
                let clings = body.can.cling == Some(true);
                (name, [can(body.can.fly), can(body.can.swim), clings])
            })
            .collect(),
        kinds: BTreeSet::new(),
        tags: BTreeMap::new(),
        calls: BTreeMap::new(),
    };
    let mut written: BTreeMap<String, Written<'_>> = BTreeMap::new();
    for pack in packs {
        let id = pack.manifest.id.as_str();
        let folder = format!("{}/tags/creatures", pack.dir);
        for (stem, file, text) in named_files(&folder, pack.tags, &mut errors) {
            // Declared even when its text is wrong: what joins it is not at fault.
            known.tags.entry(format!("{id}:{stem}")).or_default();
            if let Err(error) = parsed::<CreatureTagFile>(&file, text) {
                errors.push(error);
            }
        }
        let folder = format!("{}/creatures", pack.dir);
        for (stem, file, text) in named_files(&folder, pack.files, &mut errors) {
            let name = format!("{id}:{stem}");
            known.kinds.insert(name.clone());
            match parsed(&file, text) {
                Ok(says) => {
                    let one = Written {
                        file,
                        pack: id,
                        says,
                        changed_by: BTreeSet::new(),
                    };
                    written.insert(name, one);
                }
                Err(error) => errors.push(error),
            }
        }
    }
    if known.kinds.len() > MAX_CREATURES {
        let message = format!("{} creatures, at most {MAX_CREATURES}", known.kinds.len());
        errors.push(problem("creatures", message));
    }
    // Those that say it themselves: one that has it of another, whose mate knows nothing of it, only has no young.
    let breeds: BTreeSet<String> = (written.iter())
        .filter(|(_, one)| one.says.breeds.is_some())
        .map(|(name, _)| name.clone())
        .collect();
    let changes = changes::all_changes(packs, &written, &known, &needs, &mut errors);
    let plain = (&written, &known.kinds);
    let written = based::all_whole(plain, &needs, &changes, &mut errors);
    // Who is of which group first: any file may name any group.
    for (name, one) in &written {
        let calls = one.says.calls.keys().cloned().collect();
        known.calls.insert(name.clone(), calls);
        let needs = one.needs(&needs);
        let mut checks = Checks {
            at: one.file.clone(),
            pack: one.pack,
            needs: &needs,
            errors: &mut errors,
            problem,
        };
        checks.count("tags", one.says.tags.len(), 0..=MAX_CREATURE_NAMES);
        for tag in &one.says.tags {
            let Some(whole) = checks.name("tags", tag) else {
                continue;
            };
            match known.tags.get_mut(&whole) {
                Some(members) => {
                    if !members.insert(name.clone()) {
                        checks.refuse(format!("`tags`: `{whole}` is there twice"));
                    }
                }
                None => checks.refuse(format!(
                    "`tags`: no pack has the group `{whole}` (a `tags/creatures/` file)"
                )),
            }
        }
    }
    let mut creatures = BTreeMap::new();
    for (name, one) in written {
        let needs = one.needs(&needs);
        let mut checks = Checks {
            at: one.file,
            pack: one.pack,
            needs: &needs,
            errors: &mut errors,
            problem,
        };
        if name.len() > MAX_CREATURE_NAME_BYTES {
            checks.refuse(format!(
                "the creature's name `{name}` is {} bytes, at most {MAX_CREATURE_NAME_BYTES}",
                name.len()
            ));
        }
        if let Some(creature) = checks.creature(one.says, &name, &known) {
            creatures.insert(name, creature);
        }
    }
    for name in grown_round(&creatures) {
        let message = "`grows`: it comes round to itself, so none is ever grown".to_owned();
        errors.push(problem(&format!("creature `{name}`"), message));
    }
    for name in breeds_alone(&creatures, &breeds) {
        let message = "`breeds.with`: none of those has a `breeds` that names it back".to_owned();
        errors.push(problem(&format!("creature `{name}`"), message));
    }
    let spawns = spawns::all_spawns(packs, &known, &needs, &mut errors);
    if errors.is_empty() {
        Ok(PackCreatures {
            creatures,
            spawns,
            tags: known.tags,
        })
    } else {
        Err(LoadError::Invalid(errors))
    }
}

/// Those that become, sooner or later, what they were.
fn grown_round(creatures: &BTreeMap<String, Creature>) -> Vec<&str> {
    let next = |name: &str| Some(&*creatures.get(name)?.grows.as_ref()?.into);
    let comes_round = |name: &&str| {
        let mut ages = BTreeSet::new();
        let mut last = next(name);
        // One of another round ends too: at the first it meets again.
        while let Some(age) = last.filter(|age| ages.insert(*age)) {
            last = next(age);
        }
        ages.contains(name)
    };
    let names = creatures.keys().map(String::as_str);
    names.filter(comes_round).collect()
}

/// Those of `named` that breed with none that breeds with them.
fn breeds_alone<'a>(
    creatures: &'a BTreeMap<String, Creature>,
    named: &BTreeSet<String>,
) -> Vec<&'a str> {
    let mates = |name: &str| Some(&creatures.get(name)?.breeds.as_ref()?.with);
    let named_back = |name: &String, with: &[String]| {
        // One whose file is not read may: it is told already.
        (with.iter()).any(|other| {
            !creatures.contains_key(other) || mates(other).is_some_and(|with| with.contains(name))
        })
    };
    (creatures.keys())
        .filter(|name| named.contains(*name))
        .filter(|name| mates(name).is_some_and(|with| !named_back(name, with)))
        .map(String::as_str)
        .collect()
}

fn problem(at: &str, message: String) -> ContentError {
    ContentError::Creature {
        at: at.to_owned(),
        message,
    }
}

fn parsed<T: DeserializeOwned>(file: &str, text: &str) -> Result<T, ContentError> {
    if text.len() > MAX_CREATURE_FILE_BYTES {
        let message = format!("{} bytes, at most {MAX_CREATURE_FILE_BYTES}", text.len());
        return Err(problem(file, message));
    }
    // `implicit_some`: the file writes `again_s: 4`, not `Some(4)`.
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    parse_ron_with(&options, text).map_err(|error| ContentError::Parse {
        file: file.to_owned(),
        error,
    })
}

/// What one creature's file has said so far that its other parts name.
struct Own {
    /// Its gauges, by their whole names.
    gauges: BTreeSet<String>,
    /// Those that somebody makes go up: by what it feels, by a call or by a blow.
    felt: BTreeSet<String>,
    senses: bool,
    /// The kinds of its group; none for one that lives alone.
    group: BTreeSet<String>,
    calls: BTreeSet<String>,
    strikes: BTreeSet<String>,
    home: bool,
    grows: bool,
    breeds: bool,
    /// The tests it holds, those inside another counted.
    tests: usize,
}

impl Checks<'_> {
    /// `None` when its body is none; what else is wrong is among the errors.
    fn creature(&mut self, file: CreatureFile, name: &str, known: &Known<'_>) -> Option<Creature> {
        let gauges = self.creature_gauges(file.gauges);
        let mut group = file.group;
        if let Some(group) = &mut group {
            self.group(group, name, file.senses.is_some(), known);
        }
        let heeded = file.heeds.iter().map(|heeds| (&heeds.gauge, heeds.adds));
        let struck = file.struck.iter().flat_map(|struck| &struck.gauges);
        let felt = heeded.chain(struck.map(|moved| (&moved.gauge, moved.by)));
        let mut own = Own {
            gauges: gauges.keys().cloned().collect(),
            felt: (felt.filter(|(_, by)| *by > 0))
                // One that is no name is told with what says it.
                .filter_map(|(gauge, _)| whole_name(gauge, self.pack, self.needs).ok())
                .collect(),
            senses: file.senses.is_some(),
            group: (group.iter().flat_map(|group| &group.of).cloned()).collect(),
            calls: file.calls.keys().cloned().collect(),
            strikes: file.strikes.keys().cloned().collect(),
            home: file.home.is_some(),
            grows: file.grows.is_some(),
            breeds: file.breeds.is_some(),
            tests: 0,
        };
        if let Some(senses) = &file.senses {
            self.creature_senses(senses);
        }
        self.count("feels", file.feels.len(), 0..=MAX_FEELINGS);
        let mut feels = file.feels;
        for (at, feeling) in feels.iter_mut().enumerate() {
            self.feeling(&format!("feels[{at}]"), feeling, known, &mut own);
        }
        // Once all it feels is read: a test of the first may ask who is behind the last.
        for (at, feeling) in feels.iter_mut().enumerate() {
            if let Some(when) = &mut feeling.when {
                self.creature_test(&format!("feels[{at}].when"), when, 1, known, &mut own);
            }
        }
        self.count("calls", file.calls.len(), 0..=MAX_CALLS);
        let mut calls = file.calls;
        for (name, call) in &mut calls {
            self.call(name, call, known, &own);
        }
        self.count("voice", file.voice.len(), 0..=MAX_CALLS);
        let mut voice = file.voice;
        for (at, voice) in voice.iter_mut().enumerate() {
            self.voice(&format!("voice[{at}]"), voice, known, &mut own);
        }
        self.count("heeds", file.heeds.len(), 0..=MAX_CALLS);
        let mut heeds = file.heeds;
        for (at, heeds) in heeds.iter_mut().enumerate() {
            self.heeds(&format!("heeds[{at}]"), heeds, known, &mut own);
        }
        self.count("does", file.does.len(), 0..=MAX_DEEDS);
        let mut does = file.does;
        let mut names = BTreeSet::new();
        for deed in &mut does {
            self.deed(deed, known, &mut own);
            if !names.insert(deed.name.clone()) {
                self.refuse(format!("`does`: two are named `{}`", deed.name));
            }
        }
        self.count("takes", file.takes.len(), 0..=MAX_TAKES);
        let mut takes = file.takes;
        self.all_takes(&mut takes, (&does, name), known, &mut own);
        let mut shows = file.shows;
        self.shows(&mut shows, known, &mut own);
        let mut statuses = file.statuses;
        self.count("statuses", statuses.len(), 0..=MAX_CREATURE_STATUSES);
        for (at, CreatureStatus { status, when }) in statuses.iter_mut().enumerate() {
            let at = format!("statuses[{at}]");
            if let Some(whole) = self.name(&format!("{at}.status"), status) {
                *status = whole;
            }
            self.creature_test(&format!("{at}.when"), when, 1, known, &mut own);
        }
        let mut breeds = file.breeds;
        if let Some(breeds) = &mut breeds {
            self.breeds(breeds, name, known, &mut own);
        }
        let mut traits = file.traits;
        self.traits(&mut traits, &gauges);
        if own.tests > MAX_CREATURE_TESTS {
            self.refuse(format!(
                "{} tests in all, at most {MAX_CREATURE_TESTS}",
                own.tests
            ));
        }
        let mut ways = file.ways.unwrap_or_default();
        self.ways(&mut ways, known);
        let gives = (file.gives.as_ref()).and_then(|table| self.name("gives", table));
        let dies = gauges
            .values()
            .any(|rules| rules.at_min == Some(AtMin::Die));
        if gives.is_some() && !dies {
            self.refuse("`gives`: it never dies without a gauge of `at_min: die`".to_owned());
        }
        let resists_push = file.resists_push.unwrap_or(0);
        if resists_push > 100 {
            self.refuse(format!(
                "`resists_push`: {resists_push} is not from 0 to 100"
            ));
        }
        let resists = self.resists(file.resists);
        self.count("strikes", file.strikes.len(), 0..=MAX_CREATURE_STRIKES);
        let mut strikes = file.strikes;
        for (name, strike) in &mut strikes {
            self.strike(name, strike);
        }
        let mut struck = file.struck;
        if let Some(struck) = &mut struck {
            self.struck(struck, &own);
        }
        let mut home = file.home;
        if let Some(CreatureHome { on }) = &mut home
            && !on.is_empty()
        {
            self.blocks_of("home.on", on, known);
        }
        let mut grows = file.grows;
        if let Some(grows) = &mut grows {
            self.grows(grows, name, known);
        }
        let Some(body) = &file.body else {
            self.refuse("`body`: it has none, of its own or of one it is `based_on`".to_owned());
            return None;
        };
        let body = self.name("body", body)?;
        let Some(&[can_fly, can_swim, can_cling]) = known.bodies.get(body.as_str()) else {
            self.refuse(format!("`body`: no pack has the body `{body}`"));
            return None;
        };
        let flies = |deed: &&Deed| (deed.steps()).any(|step| step.pace().is_some_and(Pace::flies));
        if !can_fly && let Some(deed) = does.iter().find(flies) {
            self.refuse(format!(
                "`does.{}`: it flies, and its body `{body}` cannot (`can.fly`)",
                deed.name
            ));
        }
        let swims = |deed: &&Deed| (deed.steps()).any(|step| step.pace().is_some_and(Pace::swims));
        if !can_swim && let Some(deed) = does.iter().find(swims) {
            self.refuse(format!(
                "`does.{}`: it swims, and its body `{body}` cannot (`can.swim`)",
                deed.name
            ));
        }
        let holds_on = |step: &Step| {
            step.pace() == Some(Pace::Climb)
                || matches!(
                    step,
                    Step::GoTo {
                        clings: Some(_),
                        ..
                    }
                )
        };
        let clings = does.iter().find(|deed| deed.steps().any(holds_on));
        if !can_cling && let Some(deed) = clings {
            self.refuse(format!(
                "`does.{}`: it holds on to blocks, and its body `{body}` does not (`can.cling`)",
                deed.name
            ));
        }
        Some(Creature {
            body,
            gauges: PackGauges::from_iter(gauges),
            senses: file.senses,
            feels,
            group,
            calls,
            voice,
            heeds,
            does,
            takes,
            shows,
            ways,
            strikes,
            struck,
            statuses,
            home,
            grows,
            breeds,
            traits,
            gives,
            resists_push,
            resists,
        })
    }

    /// `written` by whole names. The harms are looked for once those of the packs are read ([`super::unknown_harms`]).
    fn resists(&mut self, written: BTreeMap<String, u8>) -> BTreeMap<String, u8> {
        self.count("resists", written.len(), 0..=MAX_CREATURE_RESISTS);
        let mut resists = BTreeMap::new();
        for (short, percent) in written {
            if !(1..=100).contains(&percent) {
                self.refuse(format!("`resists.{short}`: {percent} is not from 1 to 100"));
            }
            let Some(name) = self.name("resists", &short) else {
                continue;
            };
            if resists.insert(name, percent).is_some() {
                self.refuse(format!("`resists`: `{short}` is there twice"));
            }
        }
        resists
    }

    /// The harm it names is looked for once those of the packs are read ([`super::unknown_harms`]).
    fn strike(&mut self, name: &str, strike: &mut CreatureStrike) {
        self.call_name("strikes", name);
        let CreatureStrike {
            harm,
            amount,
            throws,
            reach,
            push,
            lands_s,
            every_s,
        } = strike;
        let at = format!("strikes.{name}");
        let within = if let Some(throws) = throws {
            if !harm.is_empty() || *amount != 0 || *push != 0 {
                self.refuse(format!(
                    "`{at}`: with `throws`, the projectile says its `harm`, `amount` and `push` (`strikes` of its file)"
                ));
            }
            self.throws(&at, throws);
            CREATURE_THROW_RANGE
        } else {
            if harm.is_empty() {
                self.refuse(format!("`{at}`: give it `harm` and `amount`, or `throws`"));
            } else if let Some(whole) = self.name(&format!("{at}.harm"), harm) {
                *harm = whole;
            }
            if !(1..=MAX_CREATURE_BLOW).contains(amount) {
                self.refuse(format!("`{at}.amount`: expected above 0, to 1000"));
            }
            CREATURE_REACH_RANGE
        };
        if !(0..=i32::from(MAX_PUSH)).contains(push) {
            let most = f64::from(MAX_PUSH) / 1000.0;
            self.refuse(format!("`{at}.push`: expected 0 to {most}"));
        }
        self.within(&format!("{at}.reach"), *reach, within);
        self.within(
            &format!("{at}.every_s"),
            *every_s,
            CREATURE_BLOW_EVERY_S_RANGE,
        );
        // Not `<=`: no number is refused too.
        if !(*lands_s >= 0.0 && *lands_s <= *every_s) {
            self.refuse(format!(
                "`{at}.lands_s` is {lands_s}, expected 0 to its `every_s`, {every_s}"
            ));
        }
    }

    /// The projectile it names is looked for with those of the packs ([`super::unknown_projectiles`]).
    fn throws(&mut self, at: &str, throws: &mut CreatureThrows) {
        let CreatureThrows {
            projectile,
            speed,
            spread,
            shots,
            apart,
        } = throws;
        let at = format!("{at}.throws");
        if let Some(whole) = self.name(&format!("{at}.projectile"), projectile) {
            *projectile = whole;
        }
        if !u32::try_from(*speed).is_ok_and(|speed| THROW_SPEED.contains(&speed)) {
            self.refuse(format!("`{at}.speed`: expected 1 to 100"));
        }
        if !(1..=MAX_CREATURE_SHOTS).contains(shots) {
            self.refuse(format!(
                "`{at}.shots` is {shots}, expected 1 to {MAX_CREATURE_SHOTS}"
            ));
        }
        for (field, angle) in [("spread", *spread), ("apart", *apart)] {
            if !u32::try_from(angle).is_ok_and(|angle| angle <= MAX_SPREAD) {
                self.refuse(format!("`{at}.{field}`: expected 0 to 45"));
            }
        }
    }

    fn light(&mut self, at: &str, least: u8, most: u8) {
        if least > most || most > MAX_LIGHT_LEVEL {
            self.refuse(format!(
                "`{at}`: a light from {least} to {most}, expected 0 to {MAX_LIGHT_LEVEL}, the least first"
            ));
        }
    }

    fn struck(&mut self, struck: &mut WhenStruck, own: &Own) {
        let WhenStruck {
            trust,
            gauges,
            back,
        } = struck;
        if trust.unsigned_abs() > MAX_TRUST.unsigned_abs() {
            self.refuse("`struck.trust`: expected -100 to 100".to_owned());
        }
        if *trust == 0 && gauges.is_empty() && back.is_none() {
            self.refuse(
                "`struck`: it changes nothing: give it `trust`, `gauges` or `back`".to_owned(),
            );
        }
        if let Some(StruckBack {
            harm,
            amount,
            within,
        }) = back
        {
            if let Some(whole) = self.name("struck.back.harm", harm) {
                *harm = whole;
            }
            if !(1..=MAX_CREATURE_BLOW).contains(amount) {
                self.refuse("`struck.back.amount`: expected above 0, to 1000".to_owned());
            }
            self.within("struck.back.within", *within, CREATURE_REACH_RANGE);
        }
        self.gauges_moved("struck", gauges, own);
    }

    /// The gauges of its own that something at `at` moves.
    fn gauges_moved(&mut self, at: &str, gauges: &mut [TakesGauge], own: &Own) {
        self.count(&format!("{at}.gauges"), gauges.len(), 0..=MAX_TAKES_GAUGES);
        for TakesGauge { gauge, by } in gauges {
            self.own_gauge(&format!("{at}.gauges"), gauge, &own.gauges);
            if *by == 0 {
                self.refuse(format!("`{at}.gauges`: `{gauge}` by 0 changes nothing"));
            }
        }
    }

    fn grows(&mut self, grows: &mut Grows, name: &str, known: &Known<'_>) {
        let Grows { into, after_s } = grows;
        self.span("grows.after_s", *after_s, GROWS_S_RANGE);
        let Some(whole) = self.name("grows.into", into) else {
            return;
        };
        if !known.kinds.contains(&whole) {
            self.refuse(format!("`grows.into`: no pack has the creature `{whole}`"));
        } else if whole == name {
            self.refuse("`grows.into`: it is that one already".to_owned());
        }
        *into = whole;
    }

    /// How the creature `name` has young. That one of those it breeds with names it back is looked at once all are read
    /// ([`breeds_alone`]).
    fn breeds(&mut self, breeds: &mut Breeds, name: &str, known: &Known<'_>, own: &mut Own) {
        let Breeds {
            with,
            when,
            gauges,
            young,
            count: (least, greatest),
            most,
            within,
        } = breeds;
        if !own.senses {
            self.refuse("`breeds`: it knows nobody without `senses`".to_owned());
        }
        if with.is_empty() {
            with.push(name.to_owned());
        } else {
            self.kinds_of("breeds.with", with, known);
        }
        if let Some(when) = when {
            self.creature_test("breeds.when", when, 1, known, own);
        }
        self.count("breeds.gauges", gauges.len(), 1..=MAX_TAKES_GAUGES);
        self.gauges_moved("breeds", gauges, own);
        let young = young.get_or_insert_with(|| name.to_owned());
        if self.whole("breeds.young", young) && !known.kinds.contains(&*young) {
            self.refuse(format!(
                "`breeds.young`: no pack has the creature `{young}`"
            ));
        }
        if least > greatest || !BORN_RANGE.contains(least) || !BORN_RANGE.contains(greatest) {
            let (first, last) = BORN_RANGE.into_inner();
            self.refuse(format!(
                "`breeds.count` is ({least}, {greatest}), expected {first} to {last}, the least first"
            ));
        }
        if !BREEDS_MOST_RANGE.contains(most) {
            let (first, last) = BREEDS_MOST_RANGE.into_inner();
            self.refuse(format!(
                "`breeds.most` is {most}, expected {first} to {last}"
            ));
        }
        self.within("breeds.within", *within, BREEDS_WITHIN_RANGE);
    }

    /// What differs between those of a kind that has `gauges`.
    fn traits(
        &mut self,
        traits: &mut BTreeMap<String, CreatureTrait>,
        gauges: &BTreeMap<String, GaugeRules>,
    ) {
        self.count("traits", traits.len(), 0..=MAX_TRAITS);
        for (name, one) in traits {
            let CreatureTrait {
                from,
                to,
                strays,
                moves,
            } = one;
            if !is_valid_pack_id(name) || name.len() > MAX_TRAIT_NAME_BYTES {
                self.refuse(format!(
                    "`traits`: `{name}`, expected a name `[a-z0-9_]+` of at most {MAX_TRAIT_NAME_BYTES} bytes"
                ));
            }
            if from >= to || !TRAIT_RANGE.contains(from) || !TRAIT_RANGE.contains(to) {
                let of = |thousandths: i32| f64::from(thousandths) / 1000.0;
                let (least, most) = TRAIT_RANGE.into_inner();
                self.refuse(format!(
                    "`traits.{name}`: from {} to {}, expected {} to {}, the least first",
                    of(*from),
                    of(*to),
                    of(least),
                    of(most)
                ));
            }
            if !(0..=1000).contains(strays) {
                let strays = f64::from(*strays) / 1000.0;
                self.refuse(format!(
                    "`traits.{name}.strays` is {strays}, expected 0 to 1"
                ));
            }
            let at = format!("traits.{name}.moves");
            let names = || -> BTreeSet<String> { gauges.keys().cloned().collect() };
            match moves {
                TraitMoves::Feels(gauge) => self.own_gauge(&at, gauge, &names()),
                TraitMoves::Needs(gauge) => {
                    self.own_gauge(&at, gauge, &names());
                    if gauges
                        .get(&*gauge)
                        .is_some_and(|rules| rules.changes.is_empty())
                    {
                        self.refuse(format!(
                            "`{at}`: `{gauge}` has no `changes`: it goes nowhere by itself"
                        ));
                    }
                }
                TraitMoves::Gives | TraitMoves::Nothing => {}
            }
        }
    }

    /// Those that the creature `name` keeps to: its own kind when it says none.
    fn group(&mut self, group: &mut CreatureGroup, name: &str, senses: bool, known: &Known<'_>) {
        let CreatureGroup { within, most, of } = group;
        if !senses {
            self.refuse("`group`: it knows nobody without `senses`".to_owned());
        }
        self.within("group.within", *within, GROUP_WITHIN_RANGE);
        if !GROUP_MOST_RANGE.contains(most) {
            let (least, greatest) = GROUP_MOST_RANGE.into_inner();
            self.refuse(format!(
                "`group.most` is {most}, expected {least} to {greatest}"
            ));
        }
        if of.is_empty() {
            of.push(name.to_owned());
        } else {
            self.kinds_of("group.of", of, known);
        }
    }

    fn call(&mut self, name: &str, call: &mut CreatureCall, known: &Known<'_>, own: &Own) {
        let CreatureCall { reaches, about } = call;
        self.call_name("calls", name);
        let range = 1.0..=*SENSES_RANGE.end();
        self.within(&format!("calls.{name}.reaches"), *reaches, range);
        if let Some(about) = about {
            self.who(&format!("calls.{name}.about"), about, known, own);
        }
    }

    fn call_name(&mut self, at: &str, name: &str) {
        if !is_valid_pack_id(name) || name.len() > MAX_ACT_NAME_BYTES {
            self.refuse(format!(
                "`{at}`: `{name}`, expected a name `[a-z0-9_]+` of at most {MAX_ACT_NAME_BYTES} bytes"
            ));
        }
    }

    /// Refuses a `call` that is none of its own.
    fn own_call(&mut self, at: &str, call: &str, own: &Own) {
        if !own.calls.contains(call) {
            self.refuse(format!("`{at}`: it has no call `{call}` among its `calls`"));
        }
    }

    fn voice(&mut self, at: &str, voice: &mut Voice, known: &Known<'_>, own: &mut Own) {
        let Voice {
            call,
            when,
            every_s,
        } = voice;
        self.own_call(&format!("{at}.call"), call, own);
        self.span(&format!("{at}.every_s"), *every_s, VOICE_EVERY_S_RANGE);
        if let Some(when) = when {
            self.creature_test(&format!("{at}.when"), when, 1, known, own);
        }
    }

    fn heeds(&mut self, at: &str, heeds: &mut Heeds, known: &Known<'_>, own: &mut Own) {
        let Heeds {
            call,
            of,
            gauge,
            adds,
            when,
        } = heeds;
        self.call_name(&format!("{at}.call"), call);
        match of {
            Who::OneOf(_) | Who::Group => self.who(&format!("{at}.of"), of, known, own),
            Who::Player
            | Who::Cause(_)
            | Who::Leader
            | Who::Trusted(_)
            | Who::Stranger(_)
            | Who::Holding(_)
            | Who::Striker
            | Who::Parent
            | Who::Young
            | Who::Mate => {
                self.refuse(format!("`{at}.of`: say `one_of` or `group`"));
            }
        }
        if matches!(of, Who::Group) {
            *of = Who::OneOf(own.group.iter().cloned().collect());
        }
        if let Who::OneOf(kinds) = of {
            // One whose file is not read may have it.
            let may = |kind: &String| known.calls.get(kind).is_none_or(|it| it.contains(&*call));
            if !kinds.is_empty() && !kinds.iter().any(may) {
                self.refuse(format!(
                    "`{at}`: none of those it heeds has the call `{call}`"
                ));
            }
        }
        self.own_gauge(&format!("{at}.gauge"), gauge, &own.gauges);
        if *adds == 0 {
            self.refuse(format!("`{at}.adds` is 0: it changes nothing"));
        }
        if let Some(when) = when {
            self.creature_test(&format!("{at}.when"), when, 1, known, own);
        }
    }

    fn ways(&mut self, ways: &mut CreatureWays, known: &Known<'_>) {
        let CreatureWays {
            never,
            avoids,
            likes,
            fluids: _,
            drops,
            flies,
            deep,
            straight: _,
        } = ways;
        let lists = [
            ("ways.never", never),
            ("ways.avoids", &mut *avoids),
            ("ways.likes", &mut *likes),
        ];
        for (at, names) in lists {
            if !names.is_empty() {
                self.blocks_of(at, names, known);
            }
        }
        if let Some(both) = avoids.iter().find(|name| likes.contains(name)) {
            self.refuse(format!("`ways`: it both avoids and likes `{both}`"));
        }
        if let Some(drops) = drops {
            self.within("ways.drops", *drops, DROPS_RANGE);
        }
        if let Some(flies) = flies {
            self.span("ways.flies", *flies, FLIES_RANGE);
        }
        if let Some(deep) = deep {
            self.span("ways.deep", *deep, DEEP_RANGE);
        }
    }

    /// The gauges of a creature by their whole names, those their tests name whole too.
    fn creature_gauges(
        &mut self,
        written: BTreeMap<String, GaugeRules>,
    ) -> BTreeMap<String, GaugeRules> {
        self.count("gauges", written.len(), 0..=MAX_CREATURE_GAUGES);
        let mut gauges = BTreeMap::new();
        for (short, rules) in written {
            let Some(name) = self.name("gauges", &short) else {
                continue;
            };
            if name.len() > MAX_GAUGE_NAME_BYTES {
                self.refuse(format!(
                    "`gauges.{short}`: the name is {} bytes, at most {MAX_GAUGE_NAME_BYTES}",
                    name.len()
                ));
            }
            let players = [
                (!rules.gives.is_empty(), "gives"),
                (rules.in_every_mode, "in_every_mode"),
                (rules.after_death != AfterDeath::default(), "after_death"),
                (rules.shown_to != ShownTo::default(), "shown_to"),
                (
                    rules.changes.iter().any(|change| change.harm.is_some()),
                    "harm",
                ),
                (
                    rules.changes.iter().any(|change| change.name.is_some()),
                    "name",
                ),
            ];
            for (_, field) in players.iter().filter(|(is, _)| *is) {
                self.refuse(format!(
                    "`gauges.{short}.{field}`: for the gauges of players alone"
                ));
            }
            for message in problems(&rules) {
                self.refuse(format!("`gauges.{short}`: {message}"));
            }
            if gauges.insert(name, rules).is_some() {
                self.refuse(format!("`gauges`: `{short}` is there twice"));
            }
        }
        let names: BTreeSet<String> = gauges.keys().cloned().collect();
        for rules in gauges.values_mut() {
            for when in (rules.changes.iter_mut()).filter_map(|change| change.when.as_mut()) {
                self.gauge_test(when, &names);
            }
        }
        gauges
    }

    /// Makes whole the names of `names` that a test of a gauge says.
    fn gauge_test(&mut self, test: &mut GaugeTest, names: &BTreeSet<String>) {
        match test {
            GaugeTest::Gauge { name, .. } => self.own_gauge("gauges", name, names),
            GaugeTest::All(tests) | GaugeTest::Any(tests) => {
                for test in tests {
                    self.gauge_test(test, names);
                }
            }
            GaugeTest::Not(test) => self.gauge_test(test, names),
            GaugeTest::Gliding => {
                self.refuse("`gliding`: for the gauges of players alone".to_owned());
            }
            GaugeTest::Walking
            | GaugeTest::Sprinting
            | GaugeTest::Sneaking
            | GaugeTest::Swimming
            | GaugeTest::Flying
            | GaugeTest::Still
            | GaugeTest::InFluid
            | GaugeTest::Breathless => {}
        }
    }

    /// Makes `name` whole, and refuses one that is none of `names`, the creature's own gauges.
    fn own_gauge(&mut self, at: &str, name: &mut String, names: &BTreeSet<String>) {
        let Some(whole) = self.name(at, name) else {
            return;
        };
        if !names.contains(&whole) {
            self.refuse(format!("`{at}`: it has no gauge `{whole}`"));
        }
        *name = whole;
    }

    fn creature_senses(&mut self, senses: &CreatureSenses) {
        let CreatureSenses {
            sees,
            hears,
            through_walls,
            asleep,
            smells,
            every_s,
            remembers_s,
            blames_s,
        } = senses;
        if let Some(sight) = sees {
            self.within("senses.sees.range", sight.range, SENSES_RANGE);
            self.within("senses.sees.dark", sight.dark, 0.0..=1.0);
            self.within("senses.sees.sneaking", sight.sneaking, 0.0..=1.0);
            let (dark, whole) = sight.lit;
            if dark >= whole || whole > MAX_LIGHT_LEVEL {
                self.refuse(format!(
                    "`senses.sees.lit` is ({dark}, {whole}), expected a light, then a greater one, 0 to \
                     {MAX_LIGHT_LEVEL}"
                ));
            }
            // Not `<=`: no number is refused too.
            if !(sight.angle > 0.0 && sight.angle <= 360.0) {
                let angle = sight.angle;
                self.refuse(format!(
                    "`senses.sees.angle` is {angle}, expected above 0, to 360"
                ));
            }
        }
        self.within("senses.hears", *hears, 0.0..=3.0);
        self.within("senses.through_walls", *through_walls, 0.0..=1.0);
        self.within("senses.asleep", *asleep, 0.0..=1.0);
        self.within("senses.smells", *smells, SENSES_RANGE);
        self.within("senses.every_s", *every_s, SENSES_EVERY_S_RANGE);
        self.within("senses.remembers_s", *remembers_s, REMEMBERS_S_RANGE);
        self.within("senses.blames_s", *blames_s, REMEMBERS_S_RANGE);
    }

    fn feeling(&mut self, at: &str, feeling: &mut Feeling, known: &Known<'_>, own: &mut Own) {
        let Feeling {
            of,
            gauge,
            within,
            each_s,
            at_once,
            when: _,
        } = feeling;
        match of {
            Who::Player | Who::OneOf(_) | Who::Trusted(_) | Who::Stranger(_) | Who::Holding(_) => {
                self.who(&format!("{at}.of"), of, known, own);
            }
            Who::Cause(_) => self.refuse(format!(
                "`{at}.of`: `cause` is found from what it feels: say `player` or `one_of`"
            )),
            Who::Leader | Who::Group | Who::Striker | Who::Parent | Who::Young | Who::Mate => self
                .refuse(format!(
                    "`{at}.of`: it feels for a kind: say `player` or `one_of`"
                )),
        }
        self.own_gauge(&format!("{at}.gauge"), gauge, &own.gauges);
        self.within(&format!("{at}.within"), *within, 1.0..=*SENSES_RANGE.end());
        if *each_s == 0 && *at_once == 0 {
            self.refuse(format!(
                "`{at}` changes nothing: give it `each_s` or `at_once`"
            ));
        }
        if *each_s > 0 || *at_once > 0 {
            own.felt.insert(gauge.clone());
        }
    }

    /// Makes whole what `who` names, its groups given as their members.
    fn who(&mut self, at: &str, who: &mut Who, known: &Known<'_>, own: &Own) {
        if !own.senses {
            self.refuse(format!("`{at}`: it senses nobody without `senses`"));
        }
        match who {
            Who::Player | Who::Striker | Who::Parent | Who::Young => {}
            Who::Mate => self.has_mates(at, own),
            Who::OneOf(names) => self.kinds_of(at, names, known),
            Who::Holding(names) => self.items_of(at, names, known),
            Who::Trusted(trust) | Who::Stranger(trust) => {
                if !(1..=MAX_TRUST).contains(trust) {
                    let trust = f64::from(*trust) / 1000.0;
                    self.refuse(format!(
                        "`{at}`: a trust of {trust}, expected above 0, to 100"
                    ));
                }
            }
            Who::Leader | Who::Group => {
                if own.group.is_empty() {
                    self.refuse(format!("`{at}`: it keeps to nobody without `group`"));
                }
            }
            Who::Cause(gauge) => {
                self.own_gauge(at, gauge, &own.gauges);
                if own.gauges.contains(gauge) && !own.felt.contains(gauge) {
                    self.refuse(format!(
                        "`{at}`: nothing it `feels` or `heeds`, and no blow, makes `{gauge}` go up, so nobody is its cause"
                    ));
                }
            }
        }
    }

    /// Makes whole the creatures `names` names, its groups given as their members.
    fn kinds_of(&mut self, at: &str, names: &mut Vec<String>, known: &Known<'_>) {
        self.count(at, names.len(), 1..=MAX_CREATURE_NAMES);
        let mut kinds = BTreeSet::new();
        for name in names.iter() {
            match name.strip_prefix('#') {
                Some(tag) => {
                    let Some(tag) = self.name(at, tag) else {
                        continue;
                    };
                    match known.tags.get(&tag) {
                        Some(members) => kinds.extend(members.iter().cloned()),
                        None => self.refuse(format!(
                            "`{at}`: no pack has the group `{tag}` (a `tags/creatures/` file)"
                        )),
                    }
                }
                None => {
                    let Some(kind) = self.name(at, name) else {
                        continue;
                    };
                    if !known.kinds.contains(&kind) {
                        self.refuse(format!("`{at}`: no pack has the creature `{kind}`"));
                    }
                    kinds.insert(kind);
                }
            }
        }
        *names = kinds.into_iter().collect();
    }

    /// The rules of what may be done to it, whose deeds are among `does`.
    fn all_takes(
        &mut self,
        takes: &mut [Takes],
        (does, kind): (&[Deed], &str),
        known: &Known<'_>,
        own: &mut Own,
    ) {
        let mut names = BTreeSet::new();
        let mut items = BTreeSet::new();
        for rule in takes.iter_mut() {
            self.takes(rule, (does, kind), known, own);
            if !names.insert(rule.name.clone()) {
                self.refuse(format!("`takes`: two are named `{}`", rule.name));
            }
            items.extend(rule.of.iter().cloned());
        }
        if items.len() > MAX_TAKEN_ITEMS {
            let count = items.len();
            self.refuse(format!(
                "`takes`: {count} items in all, at most {MAX_TAKEN_ITEMS}"
            ));
        }
        // A rule of `takes` gives no place, nor does one that begins by itself.
        let placed =
            |deed: &&Deed| (deed.steps()).any(|step| matches!(step, Step::GoToPlace { .. }));
        for deed in does.iter().filter(placed) {
            if !(deed.asked && deed.told) {
                let name = &deed.name;
                self.refuse(format!(
                    "`does.{name}`: `go_to_place` goes where a script says: the deed is `asked: true` and `told: true`"
                ));
            }
        }
        // The scripts are not read here: one that they ask for says so by being told to them.
        for deed in does.iter().filter(|deed| deed.asked && !deed.told) {
            let asks = |rule: &Takes| rule.does.as_ref() == Some(&deed.name);
            if !takes.iter().any(asks) {
                let name = &deed.name;
                self.refuse(format!(
                    "`does`: `{name}` is `asked`, and no rule of `takes` asks for it; one for scripts alone to ask for is `told: true` too"
                ));
            }
        }
    }

    /// A rule of the creature `kind`, whose deeds are `all`.
    fn takes(
        &mut self,
        rule: &mut Takes,
        (all, kind): (&[Deed], &str),
        known: &Known<'_>,
        own: &mut Own,
    ) {
        let Takes {
            name,
            of,
            takes,
            when,
            trusts,
            gauges,
            trust,
            does,
            gives,
            leaves,
            becomes,
            ages_s,
        } = rule;
        if !is_valid_pack_id(name) || name.len() > MAX_CREATURE_NAME_BYTES {
            self.refuse(format!("`takes`: `{name}`, expected a name `[a-z0-9_]+`"));
        }
        let at = format!("takes.{name}");
        if of.is_empty() {
            if *takes > 0 {
                self.refuse(format!("`{at}.takes`: an empty hand has nothing to take"));
            }
        } else {
            self.items_of(&format!("{at}.of"), of, known);
        }
        if *takes > 64 {
            self.refuse(format!("`{at}.takes` is {takes}, expected 0 to 64"));
        }
        if let Some(when) = when {
            self.creature_test(&format!("{at}.when"), when, 1, known, own);
        }
        if !(0..=MAX_TRUST).contains(trusts) {
            self.refuse(format!("`{at}.trusts`: expected 0 to 100"));
        }
        if trust.unsigned_abs() > MAX_TRUST.unsigned_abs() {
            self.refuse(format!("`{at}.trust`: expected -100 to 100"));
        }
        self.gauges_moved(&at, gauges, own);
        if let Some(deed) = does
            && !all.iter().any(|one| one.name == *deed)
        {
            self.refuse(format!(
                "`{at}.does`: it has no deed `{deed}` among its `does`"
            ));
        }
        if let Some(table) = gives {
            self.whole(&format!("{at}.gives"), table);
        }
        if let Some(item) = leaves {
            if *takes == 0 {
                self.refuse(format!(
                    "`{at}.leaves`: nothing goes, so nothing comes in its place: say how many it `takes`"
                ));
            }
            if self.whole(&format!("{at}.leaves"), item) && known.loaded.items.id_of(item).is_none()
            {
                self.refuse(format!("`{at}.leaves`: no pack has the item `{item}`"));
            }
        }
        if let Some(into) = becomes {
            if self.whole(&format!("{at}.becomes"), into) && !known.kinds.contains(&*into) {
                self.refuse(format!("`{at}.becomes`: no pack has the creature `{into}`"));
            } else if *into == *kind {
                self.refuse(format!("`{at}.becomes`: it is that one already"));
            }
            if does.is_some() {
                self.refuse(format!(
                    "`{at}`: either `does` or `becomes`: what it does ends as it becomes another"
                ));
            }
        }
        // Not `!=`: no number is refused too.
        if !(*ages_s >= 0.0 && *ages_s <= *GROWS_S_RANGE.end()) {
            let most = GROWS_S_RANGE.end();
            self.refuse(format!("`{at}.ages_s` is {ages_s}, expected 0 to {most}"));
        } else if *ages_s > 0.0 && !own.grows {
            self.refuse(format!("`{at}.ages_s`: it does not grow (`grows`)"));
        }
    }

    /// Makes `name`, that something at `at` says, whole; whether it is a name.
    fn whole(&mut self, at: &str, name: &mut String) -> bool {
        let whole = self.name(at, name);
        let is_name = whole.is_some();
        if let Some(whole) = whole {
            *name = whole;
        }
        is_name
    }

    fn shows(&mut self, shows: &mut [Shows], known: &Known<'_>, own: &mut Own) {
        self.count("shows", shows.len(), 0..=MAX_SHOWS);
        let mut names = BTreeSet::new();
        for Shows { name, when } in shows {
            self.call_name("shows", name);
            if !names.insert(name.clone()) {
                self.refuse(format!("`shows`: two are named `{name}`"));
            }
            self.creature_test(&format!("shows.{name}.when"), when, 1, known, own);
        }
    }

    /// Makes whole the items `names` names, its tags given as their members.
    fn items_of(&mut self, at: &str, names: &mut Vec<String>, known: &Known<'_>) {
        self.count(at, names.len(), 1..=MAX_CREATURE_NAMES);
        let mut items = BTreeSet::new();
        for name in names.iter() {
            match name.strip_prefix('#') {
                Some(tag) => {
                    let Some(tag) = self.name(at, tag) else {
                        continue;
                    };
                    match known.items.items(&tag) {
                        Some(members) => items.extend(members.map(str::to_owned)),
                        None => {
                            self.refuse(format!("`{at}`: no pack has the tag `{tag}` of items"));
                        }
                    }
                }
                None => {
                    let Some(item) = self.name(at, name) else {
                        continue;
                    };
                    if known.loaded.items.id_of(&item).is_none() {
                        self.refuse(format!("`{at}`: no pack has the item `{item}`"));
                    }
                    items.insert(item);
                }
            }
        }
        *names = items.into_iter().collect();
    }

    /// Makes whole the blocks `names` names, its tags given as their members.
    fn blocks_of(&mut self, at: &str, names: &mut Vec<String>, known: &Known<'_>) {
        self.count(at, names.len(), 1..=MAX_CREATURE_NAMES);
        let mut blocks = BTreeSet::new();
        for name in names.iter() {
            match name.strip_prefix('#') {
                Some(tag) => {
                    let Some(tag) = self.name(at, tag) else {
                        continue;
                    };
                    match known.loaded.tags.get(&tag) {
                        Some(tag) => blocks.extend(tag.members.iter().cloned()),
                        None => {
                            self.refuse(format!("`{at}`: no pack has the tag `{tag}` of blocks"));
                        }
                    }
                }
                None => {
                    let Some(block) = self.name(at, name) else {
                        continue;
                    };
                    if known.loaded.registry.type_of(&block).is_none() {
                        self.refuse(format!("`{at}`: no pack has the block `{block}`"));
                    }
                    blocks.insert(block);
                }
            }
        }
        *names = blocks.into_iter().collect();
    }

    /// The step at `at` leads out of a fluid.
    fn not_in_a_fluid(&mut self, at: &str, pace: Pace) {
        if pace.swims() {
            self.refuse(format!(
                "`{at}.pace`: it is on the ground, and `swim` never leads out of a fluid"
            ));
        }
    }

    fn creature_test(
        &mut self,
        at: &str,
        test: &mut CreatureTest,
        depth: usize,
        known: &Known<'_>,
        own: &mut Own,
    ) {
        own.tests += 1;
        if depth > MAX_TEST_DEPTH {
            self.refuse(format!(
                "`{at}`: more than {MAX_TEST_DEPTH} tests inside one another"
            ));
            return;
        }
        match test {
            CreatureTest::Gauge {
                name,
                at_least,
                under,
            } => {
                self.own_gauge(at, name, &own.gauges);
                if at_least.is_none() && under.is_none() {
                    self.refuse(format!(
                        "`{at}`: `gauge(name: \"{name}\")` asks nothing: give it `at_least` or `under`"
                    ));
                }
            }
            CreatureTest::Hours { from, to } => {
                self.within(&format!("{at}.from"), *from, 0.0..=24.0);
                self.within(&format!("{at}.to"), *to, 0.0..=24.0);
                if from == to {
                    self.refuse(format!("`{at}`: from {from} to {to} is no time at all"));
                }
            }
            CreatureTest::Knows { who, within, lit } => {
                self.who(&format!("{at}.who"), who, known, own);
                if let Some(within) = within {
                    let range = 1.0..=*SENSES_RANGE.end();
                    self.within(&format!("{at}.within"), *within, range);
                }
                if let Some((least, most)) = *lit {
                    self.light(&format!("{at}.lit"), least, most);
                }
            }
            CreatureTest::On(blocks) => self.blocks_of(at, blocks, known),
            CreatureTest::InFluid | CreatureTest::HoldsOn | CreatureTest::UnderSky => {}
            CreatureTest::HarmedWithin(s) => {
                self.within(at, *s, HARMED_S_RANGE);
            }
            CreatureTest::HomeWithin(blocks) => {
                self.has_home(at, own);
                self.within(at, *blocks, WITHIN_RANGE);
            }
            CreatureTest::GroupOf(count) => {
                if own.group.is_empty() {
                    self.refuse(format!("`{at}`: it keeps to nobody without `group`"));
                }
                if !GROUP_MOST_RANGE.contains(count) {
                    let (least, most) = GROUP_MOST_RANGE.into_inner();
                    self.refuse(format!(
                        "`{at}`: `group_of({count})`, expected {least} to {most}"
                    ));
                }
            }
            CreatureTest::Lit { least, most } => self.light(at, *least, *most),
            CreatureTest::Weather(names) => {
                self.count(at, names.len(), 1..=MAX_CREATURE_NAMES);
                for name in names.iter_mut() {
                    let Some(whole) = self.name(at, name) else {
                        continue;
                    };
                    let mut skies = known.loaded.skies.iter();
                    if !skies.any(|(_, sky)| sky.weathers.iter().any(|(it, _)| *it == whole)) {
                        self.refuse(format!("`{at}`: no pack has the weather `{whole}`"));
                    }
                    *name = whole;
                }
            }
            CreatureTest::All(tests) | CreatureTest::Any(tests) => {
                if tests.is_empty() {
                    self.refuse(format!("`{at}`: an `all` or an `any` of nothing"));
                }
                for test in tests {
                    self.creature_test(at, test, depth + 1, known, own);
                }
            }
            CreatureTest::Not(test) => self.creature_test(at, test, depth + 1, known, own),
        }
    }

    fn deed(&mut self, deed: &mut Deed, known: &Known<'_>, own: &mut Own) {
        let name = deed.name.clone();
        if !is_valid_pack_id(&name) || name.len() > MAX_CREATURE_NAME_BYTES {
            self.refuse(format!("`does`: `{name}`, expected a name `[a-z0-9_]+`"));
        }
        if !(-100..=100).contains(&deed.rank) {
            let rank = deed.rank;
            self.refuse(format!("`{name}.rank` is {rank}, expected -100 to 100"));
        }
        // Not `<=`: no number is refused too.
        if !(deed.weight > 0.0 && deed.weight <= 1000.0) {
            let weight = deed.weight;
            self.refuse(format!(
                "`{name}.weight` is {weight}, expected above 0, to 1000"
            ));
        }
        if let Some(again) = deed.again_s {
            self.span(&format!("{name}.again_s"), again, DEED_S_RANGE);
        }
        self.count(&format!("{name}.by"), deed.by.len(), 0..=MAX_WORTHS);
        for worth in &mut deed.by {
            self.worth(&format!("{name}.by"), worth, known, own);
        }
        if let Some(when) = &mut deed.when {
            self.creature_test(&format!("{name}.when"), when, 1, known, own);
        }
        if let Some(lasts) = &mut deed.lasts {
            self.creature_test(&format!("{name}.while"), lasts, 1, known, own);
        }
        self.count(&format!("{name}.then"), deed.then.len(), 0..=MAX_STEPS - 1);
        self.step(&format!("{name}.do"), &mut deed.step, known, own);
        for (at, step) in deed.then.iter_mut().enumerate() {
            self.step(&format!("{name}.then[{at}]"), step, known, own);
        }
    }

    fn has_home(&mut self, at: &str, own: &Own) {
        if !own.home {
            self.refuse(format!("`{at}`: it has no `home`"));
        }
    }

    fn has_mates(&mut self, at: &str, own: &Own) {
        if !own.breeds {
            self.refuse(format!("`{at}`: it has no `breeds`"));
        }
    }

    fn worth(&mut self, at: &str, worth: &mut Worth, known: &Known<'_>, own: &Own) {
        match worth {
            Worth::Low(gauge) | Worth::High(gauge) => self.own_gauge(at, gauge, &own.gauges),
            Worth::Between { gauge, zero, one } => {
                self.own_gauge(at, gauge, &own.gauges);
                if zero == one {
                    self.refuse(format!("`{at}`: `zero` and `one` are the same value"));
                }
            }
            Worth::Near { who, blocks } => {
                self.who(at, who, known, own);
                self.within(&format!("{at}.blocks"), *blocks, 1.0..=*SENSES_RANGE.end());
            }
        }
    }

    fn step(&mut self, at: &str, step: &mut Step, known: &Known<'_>, own: &Own) {
        let lasts = |checks: &mut Self, s: Between| {
            checks.span(&format!("{at}.s"), s, DEED_S_RANGE);
        };
        if step.pace() == Some(Pace::Climb) && !matches!(step, Step::Wander { .. }) {
            self.refuse(format!("`{at}.pace`: `climb` is for `wander` alone"));
        }
        match step {
            Step::Wander { within, pace: _ } => {
                self.within(&format!("{at}.within"), *within, WITHIN_RANGE);
            }
            Step::Stand { s } | Step::LookAround { s } | Step::Sleep { s } | Step::Hide { s } => {
                lasts(self, *s);
            }
            Step::GoHome { pace: _ } => self.has_home(at, own),
            Step::GoToPlace { pace: _ } => {}
            Step::Attack {
                who,
                by,
                s,
                blows,
                pace: _,
            } => {
                lasts(self, *s);
                self.who(&format!("{at}.who"), who, known, own);
                if !own.strikes.contains(&*by) {
                    self.refuse(format!("`{at}.by`: it has no `{by}` among its `strikes`"));
                }
                if let Some(blows) = blows.filter(|blows| !(1..=MAX_STEP_BLOWS).contains(blows)) {
                    self.refuse(format!(
                        "`{at}.blows` is {blows}, expected 1 to {MAX_STEP_BLOWS}"
                    ));
                }
            }
            Step::Act { name, s } => {
                lasts(self, *s);
                if !is_valid_pack_id(name) || name.len() > MAX_ACT_NAME_BYTES {
                    self.refuse(format!(
                        "`{at}.name`: `{name}`, expected a name `[a-z0-9_]+` of at most {MAX_ACT_NAME_BYTES} bytes"
                    ));
                }
            }
            Step::LookAt { who, s } => {
                lasts(self, *s);
                self.who(&format!("{at}.who"), who, known, own);
            }
            Step::Flee { from, to, pace: _ } => {
                self.who(&format!("{at}.from"), from, known, own);
                self.within(&format!("{at}.to"), *to, WITHIN_RANGE);
            }
            Step::Approach {
                who,
                stops,
                pace: _,
            } => {
                self.who(&format!("{at}.who"), who, known, own);
                let range = 1.0..=*SENSES_RANGE.end();
                self.within(&format!("{at}.stops"), *stops, range);
            }
            Step::Follow {
                who,
                least,
                most,
                s,
                pace: _,
            } => {
                lasts(self, *s);
                self.who(&format!("{at}.who"), who, known, own);
                self.within(&format!("{at}.least"), *least, SENSES_RANGE);
                let range = 1.0..=*SENSES_RANGE.end();
                self.within(&format!("{at}.most"), *most, range);
                if least >= most {
                    self.refuse(format!(
                        "`{at}`: `least` is {least} and `most` {most}, expected the least first"
                    ));
                }
            }
            Step::ToCover { within, pace } => {
                self.within(&format!("{at}.within"), *within, SEEKS_RANGE);
                self.not_in_a_fluid(at, *pace);
            }
            Step::Call(call) => self.own_call(at, call, own),
            Step::GoTo {
                blocks,
                within,
                beside,
                clings,
                up,
                pace,
            } => {
                self.blocks_of(&format!("{at}.blocks"), blocks, known);
                self.within(&format!("{at}.within"), *within, SEEKS_RANGE);
                if *beside || clings.is_some() {
                    self.not_in_a_fluid(at, *pace);
                }
                if *beside && clings.is_some() {
                    self.refuse(format!("`{at}`: either `beside` or `clings`, not both"));
                }
                if *clings == Some(Clings::Under) && !pace.flies() {
                    self.refuse(format!(
                        "`{at}.clings`: `under` is reached by one that flies; on foot, to a `side`, then `wander` with the pace `climb`"
                    ));
                }
                if let Some(up) = up {
                    if clings.is_none() {
                        self.refuse(format!("`{at}.up`: it is for one that `clings`"));
                    }
                    self.span(&format!("{at}.up"), *up, CLINGS_UP_RANGE);
                }
            }
            Step::Circle {
                radius,
                high,
                s,
                pace,
            } => {
                lasts(self, *s);
                self.within(&format!("{at}.radius"), *radius, CIRCLE_RADIUS_RANGE);
                self.span(&format!("{at}.high"), *high, CIRCLE_HIGH_RANGE);
                if !pace.flies() {
                    self.refuse(format!("`{at}.pace`: expected `fly` or `fly_fast`"));
                }
            }
            Step::Adds { gauge, amount } => {
                self.own_gauge(&format!("{at}.gauge"), gauge, &own.gauges);
                if *amount == 0 {
                    self.refuse(format!("`{at}.amount` is 0: it changes nothing"));
                }
            }
            Step::Gives(table) => {
                self.whole(at, table);
            }
            Step::Breed => self.has_mates(at, own),
            Step::Breaks { blocks, most } => {
                self.blocks_of(&format!("{at}.blocks"), blocks, known);
                if !(1..=MAX_CREATURE_BREAKS).contains(most) {
                    self.refuse(format!(
                        "`{at}.most` is {most}, expected 1 to {MAX_CREATURE_BREAKS}"
                    ));
                }
            }
            Step::Opens { blocks } => self.blocks_of(&format!("{at}.blocks"), blocks, known),
            Step::Brings {
                creature,
                count: (least, greatest),
                most,
                away,
                leaves,
            } => {
                if self.whole(&format!("{at}.creature"), creature)
                    && !known.kinds.contains(&*creature)
                {
                    self.refuse(format!(
                        "`{at}.creature`: no pack has the creature `{creature}`"
                    ));
                }
                if *least == 0 || least > greatest || *greatest > MAX_CREATURE_BRINGS {
                    self.refuse(format!(
                        "`{at}.count` is ({least}, {greatest}), expected 1 to {MAX_CREATURE_BRINGS}, the least first"
                    ));
                }
                if !(1..=MAX_CREATURE_BROUGHT).contains(most) {
                    self.refuse(format!(
                        "`{at}.most` is {most}, expected 1 to {MAX_CREATURE_BROUGHT}"
                    ));
                }
                self.span(&format!("{at}.away"), *away, BRINGS_AWAY_RANGE);
                self.within(
                    &format!("{at}.leaves.beyond"),
                    leaves.beyond,
                    LEAVES_BEYOND_RANGE,
                );
                self.within(
                    &format!("{at}.leaves.after_s"),
                    leaves.after_s,
                    LEAVES_AFTER_S_RANGE,
                );
            }
            Step::EatItem {
                items,
                within,
                pace: _,
            } => {
                self.items_of(&format!("{at}.items"), items, known);
                self.within(&format!("{at}.within"), *within, SEEKS_RANGE);
            }
        }
    }
}
