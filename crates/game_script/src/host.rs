//! Every script of a server: loading them, queueing what happens and running, each tick, what
//! the tick's budget of steps holds.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use game_content::script_api::{self, API, Refusal};
use wasmtime::component::{Component, Linker};
use wasmtime::{Collector, Config, Engine};

use crate::account::{Accounts, Asking};
use crate::bindings::{
    Command, Hook, ItemsGiveMoreCommand, ModPre, ModsMessageEvent, ServerRefusedEvent, Stack,
    StorageUpgradeEvent, TimersFiredEvent,
};
use crate::event::{Event, changes_gives};
use crate::faults::{Faults, LoadAgain, LoadedAgain, decides, most};
use crate::limits::{CLOCK_MS, Limits, MOST_STACKS};
use crate::mods::{Others, pack_of};
use crate::script::{Fault, Script, ScriptWorld, link, opens, writes_data};
use crate::storage::{Change, Pack, Space};
use crate::timers::Timers;

/// The Luau VM, built by `cargo xtask script-guest` from `guest/`.
const GUEST: &[u8] = include_bytes!("../guest/mossholm.wasm");

/// Why a script does not run.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("the script runtime does not start: {0}")]
    Guest(String),
    #[error(transparent)]
    Module(#[from] Refusal),
    #[error("the script `{name}` does not load: {why}")]
    Script { name: String, why: String },
}

/// A script failed: the event is lost, or the script with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub script: String,
    pub why: String,
    /// Stopped until a reload. Otherwise it goes on, loaded again first if its instance is lost.
    pub stopped: bool,
}

/// What became of the script that a [`LoadedAgain`] is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Back {
    /// It hears what waited for it.
    Loaded,
    /// It does not load, or is not as it was: stopped until a reload.
    Stopped(Failure),
    /// Nothing waits for it any more: a reload came in between, or it was stopped meanwhile.
    Left,
}

/// What parts a script's name from a timer's in the key a timer is saved under.
const TIMER_KEY: char = '\u{1f}';
/// The longest name of a script: it is part of a saved key.
const MAX_SCRIPT_NAME: usize = 256;

/// A command a script asks.
#[derive(Clone, Debug)]
pub struct Asked {
    /// Who asks.
    pub script: String,
    pub command: Command,
    /// Asked by a handler that was hearing a refusal: its own refusal is told to nobody, or a
    /// script could answer refusals with refused commands for ever.
    pub of_a_refusal: bool,
    /// Asked by a handler that was hearing of a change of blocks, or of a stack improved or mended: what it
    /// changes raises no such event, or two scripts could answer each other's changes for ever.
    pub of_a_change: bool,
    /// It follows from a network that changed: the networks tell nobody of what it changes.
    pub of_a_network: bool,
}

impl Asked {
    /// Asked by `script` as it was asked about something else.
    fn by(script: &str, command: Command) -> Self {
        Self {
            script: script.to_owned(),
            command,
            of_a_refusal: false,
            of_a_change: false,
            of_a_network: false,
        }
    }
}

/// What a script answered as it was asked about what is being done.
struct Answer {
    /// What answers it, in the order asked.
    said: Vec<Command>,
    /// It also wrote data or opened a transaction: nothing it asked beside is made.
    writes: bool,
}

/// Whether `command` answers a script being asked about `hook`: any other is one like those of any event.
fn answers(hook: Hook, command: &Command) -> bool {
    let changes = matches!(
        command,
        Command::ItemsGiveMore(_) | Command::ItemsGiveLess(_)
    );
    let refuses = matches!(
        command,
        Command::BlocksRefuse(_)
            | Command::ContainersRefuse(_)
            | Command::ItemsRefuse(_)
            | Command::CreaturesRefuse(_)
            | Command::GroundRefuse(_)
            | Command::ProjectilesRefuse(_)
            | Command::PlayersRefuse(_)
    );
    if changes_gives(hook) {
        changes
    } else {
        refuses
    }
}

/// Why `command` refuses, when it does.
fn refusal(command: Command) -> Option<String> {
    match command {
        Command::BlocksRefuse(refuse) => Some(refuse.why),
        Command::ContainersRefuse(refuse) => Some(refuse.why),
        Command::ItemsRefuse(refuse) => Some(refuse.why),
        Command::CreaturesRefuse(refuse) => Some(refuse.why),
        Command::GroundRefuse(refuse) => Some(refuse.why),
        Command::ProjectilesRefuse(refuse) => Some(refuse.why),
        Command::PlayersRefuse(refuse) => Some(refuse.why),
        _ => None,
    }
}

/// How many of `item` scripts may bring `gives` to beside its other items and `carrying`, the stacks that carry something,
/// for all of it to make [`MOST_STACKS`] at most, `size` being how many of an item one holds. `new`: beside those of the
/// item itself too.
fn room_for(
    gives: &[Stack],
    (item, new): (&str, bool),
    carrying: u32,
    size: impl Fn(&str) -> Option<u32>,
) -> u32 {
    let size = |item: &str| size(item).unwrap_or(1).max(1);
    let others = gives.iter().filter(|given| new || given.item != item);
    let others = others.map(|given| given.count.div_ceil(size(&given.item)));
    let taken = others.fold(carrying, u32::saturating_add);
    (MOST_STACKS.saturating_sub(taken)).saturating_mul(size(item))
}

/// Adds `count` of `item` to `gives`, `most` at most: what a pack gives past that stays.
fn give_more(gives: &mut Vec<Stack>, item: String, count: u32, most: u32) {
    if let Some(given) = gives.iter_mut().find(|given| given.item == item) {
        let most = most.max(given.count);
        given.count = given.count.saturating_add(count).min(most);
    } else if count.min(most) > 0 {
        gives.push(Stack {
            item,
            count: count.min(most),
            wear: 0,
        });
    }
}

/// Takes `count` of `item` out of `gives`, or all there is.
fn give_less(gives: &mut Vec<Stack>, item: &str, count: u32) {
    for given in gives.iter_mut().filter(|given| given.item == item) {
        given.count = given.count.saturating_sub(count);
    }
    gives.retain(|given| given.count > 0);
}

/// A script refused what a player is about to do.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Refused {
    /// Which one.
    pub script: String,
    /// What it says to the player, empty for nothing.
    pub why: String,
    /// It was not even asked: the tick, or its pack, has nothing left for such questions. It may be at another.
    pub not_asked: bool,
}

/// What one pack keeps for its scripts' `storage`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Stored {
    pub pack: String,
    pub keys: usize,
    /// Those of the keys and of their values.
    pub bytes: usize,
    /// The first of its keys, in their order, 64 at most.
    pub first: Vec<String>,
}

/// The keys of a pack that [`Stored`] names.
const KEYS_NAMED: usize = 64;

/// What one script cost and lost since it was last asked.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ScriptStats {
    pub script: String,
    /// Events queued for it, those dropped included.
    pub received: u64,
    /// Events it ran.
    pub events: u64,
    /// Steps it spent on them.
    pub steps: u64,
    /// Events waiting for it now.
    pub waiting: usize,
    /// How long the first of them has waited, in milliseconds; 0 when none does.
    pub oldest_ms: u64,
    /// Events lost because too many waited.
    pub dropped: u64,
    /// Events lost because it failed on them.
    pub failed: u64,
    /// Commands of its own that were not made, by name, the most refused first.
    pub refused: Vec<(String, u64)>,
    /// Why it is stopped, `None` while it runs.
    pub stopped: Option<String>,
}

/// What is counted of one script between two askings.
#[derive(Default)]
struct Counts {
    received: u64,
    events: u64,
    steps: u64,
    dropped: u64,
    failed: u64,
    refused: BTreeMap<String, u64>,
}

/// An event that waits for a script.
struct Queued {
    /// Its place among all that was queued.
    place: u64,
    event: Arc<Event>,
    /// What it follows from.
    after: After,
    /// The world's tick it was queued at.
    since: u64,
}

/// What the scripts did in one tick.
#[derive(Debug, Default)]
pub struct Tick {
    /// What they ask, in the order asked, as [`ScriptHost::run`] gathers it.
    pub commands: Vec<Asked>,
    /// What the packs keep that changed, for the server to save.
    pub changes: Vec<Change>,
    /// Lines for the server's log, with who wrote them.
    pub lines: Vec<(String, String)>,
    /// Scripts that failed, those stopped by it included.
    pub failures: Vec<Failure>,
    /// Calls left for a later tick.
    pub waiting: usize,
    /// Calls dropped since the last tick because too many waited.
    pub dropped: u64,
    /// Steps spent.
    pub steps: u64,
    /// Blocks and creatures that gave what their packs say without a script being asked, the steps for it being spent.
    pub not_asked: u64,
}

/// What a queued event follows from, which what its handler asks inherits.
#[derive(Clone, Copy, Default)]
struct After {
    /// It tells of a change or follows from one ([`Asked::of_a_change`]).
    change: bool,
    /// Of a network's ([`Asked::of_a_network`]).
    network: bool,
}

/// What each may spend of a tick before those that spent less go first.
struct Share {
    /// Steps of a script.
    steps: u64,
    /// Commands of a pack.
    commands: usize,
}

/// A loaded script and what waits for it.
struct Hearing<W: 'static> {
    script: Script<W>,
    /// What it was loaded from.
    source: Arc<str>,
    /// Its instance is lost: it is loaded again at this tick of the world at the earliest, and runs nothing before.
    again: Option<u64>,
    faults: Faults,
    /// Its pack's place among [`ScriptHost::packs`].
    pack: usize,
    /// The events it hears that have not run, oldest first.
    queue: VecDeque<Queued>,
    /// Steps it spent in the tick being run.
    spent: u64,
    counts: Counts,
    /// Why it is stopped.
    failure: Option<String>,
    timers: Timers,
}

impl<W: 'static> Hearing<W> {
    /// Stops it until a reload.
    fn stop(&mut self, others: &mut Arc<Others>, why: String) -> Failure {
        self.script.stopped = true;
        self.again = None;
        self.queue.clear();
        self.failure = Some(why.clone());
        Arc::make_mut(others).running.remove(&self.script.name);
        Failure {
            script: self.script.name.clone(),
            why,
            stopped: true,
        }
    }

    /// What becomes of it after `fault` as it heard `hook` at the tick `now`, `rate` of them making a second. One that
    /// decides stays closed when its instance is lost: what it protects may rest on what it only held there. Its own
    /// error as it decides counts for nothing: that action is refused, and a player who does it again and again would
    /// close all the rest. Where the first failure stops a script, that one does as well.
    fn failed(
        &mut self,
        others: &mut Arc<Others>,
        limits: &Limits,
        (now, rate): (u64, u32),
        hook: Hook,
        fault: Fault,
    ) -> Failure {
        self.counts.failed = self.counts.failed.saturating_add(1);
        let refused_alone = decides(hook) && !fault.lost && most(limits) > 1;
        let too_many = !refused_alone && self.faults.count(limits, now, rate);
        let closed = fault.lost && self.script.hears.iter().copied().any(decides);
        if too_many || closed {
            return self.stop(others, fault.why);
        }
        if fault.lost {
            self.again = Some(now.saturating_add(u64::from(rate)));
        }
        Failure {
            script: self.script.name.clone(),
            why: fault.why,
            stopped: false,
        }
    }

    /// Whether an event of its queue may run.
    fn is_ready(&self) -> bool {
        self.again.is_none() && !self.queue.is_empty()
    }
}

/// The scripts of a server.
pub struct ScriptHost<W: 'static> {
    pre: ModPre<crate::script::State<W>>,
    limits: Limits,
    /// The modules every script may use.
    allowed: Vec<String>,
    scripts: Vec<Hearing<W>>,
    /// How many packs are asked about each kind of [`Asking`], in its order: a script hears the same while it is there.
    asked: [usize; Asking::ALL.len()],
    /// What each pack keeps, by name: what was saved, and what its scripts set.
    packs: Vec<(String, Pack)>,
    /// The `data_version` of each pack with a script.
    declared: BTreeMap<String, u32>,
    /// The packs with a script that say they know of other realms than the main one.
    in_realms: BTreeSet<String>,
    /// Packs one of whose scripts did not load.
    incomplete: BTreeSet<String>,
    /// The timers saved for scripts that are not loaded, by script.
    kept: BTreeMap<String, Timers>,
    /// What each script knows of the others.
    others: Arc<Others>,
    /// Messages sent and not yet queued, each with its receiver: the next run queues them, so
    /// that two scripts answering each other take a tick each time.
    outbox: Vec<(String, Event, After)>,
    /// Events pushed so far: the next one's place.
    pushed: u64,
    /// The world's tick at the last run, and how many a second, to say how long events wait.
    now: u64,
    rate: u32,
    dropped: u64,
    /// What the scripts of every pack asked.
    accounts: Accounts,
    /// What the decisions made since the last run left for it: the commands they asked, their
    /// lines and failures, and whether there was one at all (what they kept is taken there).
    deferred: Vec<Asked>,
    said: Tick,
    /// Steps the decisions spent since the last run.
    deciding: u64,
    /// The same for those about creatures, counted apart: one blow asks about several, which must not leave the
    /// players' edits without a judge.
    deciding_creatures: u64,
    /// The same for the stacks they walk over: a heap underfoot asks about many.
    deciding_stacks: u64,
    /// The same for what blocks and creatures give: a thousand that fall at once spend no step of a player's own actions.
    deciding_gives: u64,
    /// The same for what flies, which goes on without its player: a volley spends nothing of what anyone does.
    deciding_flights: u64,
    /// The script being loaded again, if one is, and how many were: one at a time.
    loading: Option<u64>,
    loadings: u64,
}

/// What `commands` count for against those of a tick.
fn cost_of<W: ScriptWorld>(commands: &[Command]) -> usize {
    commands.iter().map(W::cost).fold(0, usize::saturating_add)
}

/// Shows the other scripts the public keys `pack`, of the script or the pack `name`, changed.
fn publish(others: &mut Arc<Others>, name: &str, pack: &mut Pack) {
    let changed = pack.take_published();
    if changed.is_empty() {
        return;
    }
    let others = Arc::make_mut(others);
    for (key, value) in changed {
        others.publish(pack_of(name), key, value);
    }
}

/// What a message counts for beside its topic and value, so that empty ones are bounded too.
const SEND_BYTES: usize = 64;

/// The engine's settings: exceptions, which Luau needs, and no other proposal a guest does
/// without.
fn config() -> Config {
    let mut config = Config::new();
    config.wasm_exceptions(true);
    // The collector that frees what is thrown; the other one never does.
    config.collector(Collector::DeferredReferenceCounting);
    config.consume_fuel(true);
    config.epoch_interruption(true);
    // Nothing here is asynchronous.
    config.concurrency_support(false);
    // Exceptions need the reference types and their collector, not the proposals built on them.
    config.wasm_function_references(false);
    config.wasm_gc(false);
    config.wasm_relaxed_simd(false);
    config.wasm_simd(false);
    config.wasm_multi_memory(false);
    config.wasm_memory64(false);
    config.wasm_tail_call(false);
    config.wasm_custom_page_sizes(false);
    config.wasm_wide_arithmetic(false);
    config.wasm_stack_switching(false);
    config
}

/// The engine, and the clock that ends what its fuel would not.
fn engine(config: &Config) -> wasmtime::Result<Engine> {
    let engine = Engine::new(config)?;
    // The clock of the backstop: it ends with the engine.
    let weak = engine.weak();
    thread::Builder::new()
        .name("script-clock".to_owned())
        .spawn(move || {
            loop {
                thread::sleep(Duration::from_millis(CLOCK_MS));
                let Some(engine) = weak.upgrade() else {
                    break;
                };
                engine.increment_epoch();
            }
        })
        .map_err(wasmtime::Error::from)?;
    Ok(engine)
}

/// The compiled guest: made once, shared by every host (a reload builds another on it).
pub struct Guest {
    engine: Engine,
    component: Component,
}

impl Guest {
    /// Compiles the guest: seconds, never in a tick.
    pub fn compile() -> Result<Self, LoadError> {
        Self::with(&config())
    }

    /// The same guest, compiled only when `cache` does not hold it yet. For the tests alone: what
    /// the cache reads back is machine code, run as it is, so a server never takes it from a file.
    #[cfg(test)]
    pub(crate) fn compile_cached(cache: &wasmtime::Cache) -> Result<Self, LoadError> {
        let mut config = config();
        config.cache(Some(cache.clone()));
        Self::with(&config)
    }

    fn with(config: &Config) -> Result<Self, LoadError> {
        (|| {
            let engine = engine(config)?;
            let component = Component::new(&engine, GUEST)?;
            Ok(Self { engine, component })
        })()
        .map_err(|error: wasmtime::Error| LoadError::Guest(format!("{error:?}")))
    }
}

impl<W: ScriptWorld> ScriptHost<W> {
    /// A host with no script yet. `experimental` are the experimental modules the server's
    /// owner allows.
    pub fn new(guest: &Guest, limits: Limits, experimental: &[&str]) -> Result<Self, LoadError> {
        // Every name asked for is a module, or the server's setting is wrong.
        let unknown = script_api::refusals(experimental.iter().copied(), experimental);
        if let Some(refusal) = unknown.into_iter().next() {
            return Err(refusal.into());
        }
        let allowed = (API.iter())
            .filter(|module| !module.experimental || experimental.contains(&module.name))
            .map(|module| module.name.to_owned())
            .collect();
        let pre = (|| {
            let mut linker = Linker::new(&guest.engine);
            link(&mut linker)?;
            ModPre::new(linker.instantiate_pre(&guest.component)?)
        })()
        .map_err(|error: wasmtime::Error| LoadError::Guest(format!("{error:?}")))?;
        Ok(Self {
            pre,
            limits,
            allowed,
            scripts: Vec::new(),
            asked: [0; Asking::ALL.len()],
            packs: Vec::new(),
            declared: BTreeMap::new(),
            in_realms: BTreeSet::new(),
            incomplete: BTreeSet::new(),
            kept: BTreeMap::new(),
            others: Arc::default(),
            outbox: Vec::new(),
            pushed: 0,
            now: 0,
            rate: 1,
            dropped: 0,
            accounts: Accounts::default(),
            deferred: Vec::new(),
            said: Tick::default(),
            deciding: 0,
            deciding_creatures: 0,
            deciding_stacks: 0,
            deciding_gives: 0,
            deciding_flights: 0,
            loading: None,
            loadings: 0,
        })
    }

    /// Runs `source` under `name`, after those loaded before it: what it wrote to the log.
    pub fn load(&mut self, name: &str, source: &str) -> Result<Vec<String>, LoadError> {
        if name.len() > MAX_SCRIPT_NAME || name.contains(TIMER_KEY) {
            return Err(LoadError::Script {
                name: name.to_owned(),
                why: "its name is not one a script may have".to_owned(),
            });
        }
        let may = (self.allowed.as_slice(), self.knows_realms(name));
        let loaded = Script::load(&self.pre, &self.limits, name, source, may);
        let (script, lines) = match loaded {
            Ok(loaded) => loaded,
            Err(why) => {
                self.incomplete.insert(pack_of(name).to_owned());
                let name = name.to_owned();
                return Err(LoadError::Script { name, why });
            }
        };
        let pack = self.pack(pack_of(name));
        Arc::make_mut(&mut self.others)
            .running
            .insert(name.to_owned());
        self.scripts.push(Hearing {
            script,
            source: source.into(),
            again: None,
            faults: Faults::default(),
            pack,
            queue: VecDeque::new(),
            spent: 0,
            counts: Counts::default(),
            failure: None,
            timers: self.kept.remove(name).unwrap_or_default(),
        });
        self.asked = self.count_asked();
        Ok(lines)
    }

    /// Says what `data_version` the pack of the script `script` is of, before it loads.
    pub fn expect_data(&mut self, script: &str, version: u32) {
        self.declared.insert(pack_of(script).to_owned(), version);
    }

    /// The pack of the script `script` knows of other realms than the main one (`realms: true` of its `pack.ron`), said before it
    /// loads. To the others they are not there: nothing that happens in one is told to them, and nothing in one is read.
    pub fn expect_realms(&mut self, script: &str) {
        self.in_realms.insert(pack_of(script).to_owned());
    }

    /// Whether the pack of the script `script` does.
    #[must_use]
    pub fn knows_realms(&self, script: &str) -> bool {
        self.in_realms.contains(pack_of(script))
    }

    /// Whether any does: no other realm is worth lending otherwise.
    #[must_use]
    pub fn has_realms(&self) -> bool {
        !self.in_realms.is_empty()
    }

    /// The packs of [`Self::knows_realms`].
    #[must_use]
    pub fn packs_in_realms(&self) -> &BTreeSet<String> {
        &self.in_realms
    }

    /// The packs of [`Self::packs_in_realms`] all of whose scripts are loaded and run: those that keep a realm as they say.
    #[must_use]
    pub fn guards(&self) -> BTreeSet<String> {
        let runs = |pack: &String| {
            let mut own = (self.scripts.iter())
                .filter(|hearing| pack_of(&hearing.script.name) == pack)
                .peekable();
            own.peek().is_some()
                && own.all(|hearing| !hearing.script.stopped && hearing.again.is_none())
        };
        (self.in_realms.iter())
            .filter(|pack| !self.incomplete.contains(*pack) && runs(pack))
            .cloned()
            .collect()
    }

    /// Compares what each pack's data is of with what the pack says, once what was saved is
    /// restored and the scripts are loaded: an upgrade is queued, to be heard before anything
    /// else of its pack, or the pack's scripts are stopped. Why, for each one stopped.
    pub fn check_data(&mut self) -> Vec<Failure> {
        let mut stopped = Vec::new();
        for (name, version) in self.declared.clone() {
            let index = self.pack(&name);
            let hearers: Vec<usize> = (self.scripts.iter().enumerate())
                .filter(|(_, hearing)| {
                    hearing.pack == index && hearing.script.hears.contains(&Hook::StorageUpgrade)
                })
                .map(|(at, _)| at)
                .collect();
            let Some((_, pack)) = self.packs.get_mut(index) else {
                continue;
            };
            let why = match pack.data_version() {
                Some(was) if was == version => continue,
                None => "the version of its data cannot be read".to_owned(),
                Some(was) if was > version => format!(
                    "its data is of version {was}, newer than the pack's {version}: left as it is"
                ),
                Some(_) if self.incomplete.contains(&name) => {
                    "a script of its pack did not load: its data is not brought up to date"
                        .to_owned()
                }
                Some(was) => match hearers.as_slice() {
                    // Nothing to change in it.
                    [] => {
                        pack.stamp(version);
                        pack.keep();
                        continue;
                    }
                    &[at] => {
                        pack.upgrading = true;
                        let event = Event::StorageUpgrade(StorageUpgradeEvent { was, version });
                        if let Some(hearing) = self.scripts.get_mut(at) {
                            hearing.queue.push_front(Queued {
                                // Before all that was queued.
                                place: 0,
                                event: Arc::new(event),
                                after: After::default(),
                                since: self.now,
                            });
                        }
                        continue;
                    }
                    _ => "two scripts of its pack hear storage.on_upgrade".to_owned(),
                },
            };
            stopped.extend(self.hold(index, &why));
        }
        stopped
    }

    /// Stops every script of the pack at `index` that still runs.
    fn hold(&mut self, index: usize, why: &str) -> Vec<Failure> {
        let mut stopped = Vec::new();
        for hearing in &mut self.scripts {
            if hearing.pack != index || hearing.script.stopped {
                continue;
            }
            stopped.push(hearing.stop(&mut self.others, why.to_owned()));
        }
        if let Some((_, pack)) = self.packs.get_mut(index) {
            pack.upgrading = false;
        }
        stopped
    }

    /// After the upgrade of the pack at `index` to `version` ran: its other scripts run if it
    /// was made, none does otherwise.
    fn end_upgrade(&mut self, index: usize, version: u32) -> Vec<Failure> {
        let Some((_, pack)) = self.packs.get_mut(index) else {
            return Vec::new();
        };
        pack.upgrading = false;
        if pack.data_version() == Some(version) {
            return Vec::new();
        }
        self.hold(index, "its data was not brought up to date")
    }

    /// The place of the pack `name`, a new one when it has none.
    fn pack(&mut self, name: &str) -> usize {
        if let Some(index) = self.packs.iter().position(|(pack, _)| pack == name) {
            return index;
        }
        self.packs.push((name.to_owned(), Pack::default()));
        self.packs.len() - 1
    }

    /// Gives `pack` what was saved of it, before any event runs.
    pub fn restore(&mut self, pack: &str, key: &str, value: Vec<u8>) {
        let index = self.pack(pack);
        if let Some((_, pack)) = self.packs.get_mut(index) {
            pack.restore(key, value);
        }
        if let Some((name, pack)) = self.packs.get_mut(index) {
            publish(&mut self.others, name, pack);
        }
    }

    /// Gives back a saved timer, at start-up, before its script loads.
    pub fn restore_timer(&mut self, key: &str, saved: &[u8]) {
        if let Some((script, name)) = key.split_once(TIMER_KEY) {
            let timers = self.kept.entry(script.to_owned()).or_default();
            timers.restore(name, saved);
        }
    }

    /// Whether a timer is due at tick `now` and its script can hear it: [`Self::run`] has work
    /// though nothing waits.
    #[must_use]
    pub fn has_due(&self, now: u64) -> bool {
        self.scripts.iter().any(|hearing| {
            !hearing.script.stopped
                && hearing.script.hears.contains(&Hook::TimersFired)
                && hearing.queue.len() < self.limits.waiting
                && hearing.timers.has_due(now)
        })
    }

    /// The world's tick, and how many a second, for how long events wait: given before events
    /// are queued, or the wait of those would count from an old tick.
    pub fn set_clock(&mut self, now: u64, rate: u32) {
        (self.now, self.rate) = (now, rate.max(1));
    }

    /// Counts commands of scripts that were refused: the script's name, then the command's.
    pub fn count_refused(&mut self, refused: impl IntoIterator<Item = (String, String)>) {
        for (script, command) in refused {
            let hearing = self.scripts.iter_mut().find(|h| h.script.name == script);
            if let Some(hearing) = hearing {
                let count = hearing.counts.refused.entry(command).or_default();
                *count = count.saturating_add(1);
            }
        }
    }

    /// Queues the timers due at tick `now`, as far as there is room: the rest stays due.
    fn queue_due(&mut self, now: u64) {
        for hearing in &mut self.scripts {
            if hearing.script.stopped || !hearing.script.hears.contains(&Hook::TimersFired) {
                continue;
            }
            while hearing.queue.len() < self.limits.waiting {
                let Some((name, value)) = hearing.timers.pop_due(now) else {
                    break;
                };
                let event = Event::TimersFired(TimersFiredEvent { name, value });
                hearing.queue.push_back(Queued {
                    place: self.pushed,
                    event: Arc::new(event),
                    after: After::default(),
                    since: now,
                });
                hearing.counts.received = hearing.counts.received.saturating_add(1);
                self.pushed = self.pushed.wrapping_add(1);
            }
        }
    }

    /// Forgets every script and what waits: a reload loads them again. What the packs keep and
    /// the timers stay.
    pub fn clear(&mut self) {
        for hearing in self.scripts.drain(..) {
            let mut timers = hearing.timers;
            timers.unqueue();
            self.kept.insert(hearing.script.name.clone(), timers);
        }
        Arc::make_mut(&mut self.others).running.clear();
        self.outbox.clear();
        self.declared.clear();
        self.in_realms.clear();
        self.incomplete.clear();
        for (_, pack) in &mut self.packs {
            pack.upgrading = false;
        }
        self.dropped = 0;
        self.loading = None;
    }

    /// The next script whose instance is lost and whose time has come, to be loaded again off the tick, then given
    /// to [`Self::loaded_again`]. One at a time: none while another is awaited.
    pub fn to_load_again(&mut self) -> Option<LoadAgain<W>> {
        if self.loading.is_some() {
            return None;
        }
        let (_, hearing) = (self.scripts.iter())
            .filter_map(|hearing| Some((hearing.again?, hearing)))
            .min_by_key(|&(from, _)| from)
            .filter(|&(from, _)| from <= self.now)?;
        self.loadings = self.loadings.wrapping_add(1);
        self.loading = Some(self.loadings);
        Some(LoadAgain {
            pre: self.pre.clone(),
            limits: self.limits,
            name: hearing.script.name.clone(),
            source: Arc::clone(&hearing.source),
            allowed: self.allowed.clone(),
            realms: self.knows_realms(&hearing.script.name),
            number: self.loadings,
        })
    }

    /// Puts a script loaded again in the place of the one that was lost: it hears what waited meanwhile. One that
    /// does not load, or is not as it was, is stopped. Nothing is done if a reload came in between.
    pub fn loaded_again(&mut self, done: LoadedAgain<W>) -> Back {
        if self.loading != Some(done.number) {
            return Back::Left;
        }
        self.loading = None;
        // Stopped meanwhile, with its pack: nothing waits for it.
        let Some(hearing) = (self.scripts.iter_mut())
            .find(|hearing| hearing.script.name == done.name && hearing.again.is_some())
        else {
            return Back::Left;
        };
        let (script, lines) = match done.loaded {
            Ok(loaded) => loaded,
            Err(why) => return Back::Stopped(hearing.stop(&mut self.others, why)),
        };
        // What it hears is what it answers for, and the server knows its commands and its uses by now.
        let was = &hearing.script;
        let same = (&script.hears, &script.commands, &script.uses)
            == (&was.hears, &was.commands, &was.uses);
        if !same {
            let why = "loaded again, it does not hear or add what it did".to_owned();
            return Back::Stopped(hearing.stop(&mut self.others, why));
        }
        hearing.script = script;
        hearing.again = None;
        let name = done.name;
        (self.said.lines).extend(lines.into_iter().map(|line| (name.clone(), line)));
        Back::Loaded
    }

    /// Takes over from `old`, which a reload replaces: what the packs keep, the timers and, for
    /// the scripts of the same name, what waits to be heard. `old` is left with nothing.
    pub fn take_over(&mut self, old: &mut Self) -> Vec<Failure> {
        for (name, pack) in old.packs.drain(..) {
            let index = self.pack(&name);
            if let Some((_, place)) = self.packs.get_mut(index) {
                *place = pack;
                place.upgrading = false;
            }
        }
        self.kept.append(&mut old.kept);
        self.deferred.append(&mut old.deferred);
        self.outbox.append(&mut old.outbox);
        for (name, pack) in &mut self.packs {
            pack.republish();
            publish(&mut self.others, name, pack);
        }
        for mut hearing in old.scripts.drain(..) {
            // The events of its timers are queued again from the timers themselves.
            hearing.timers.unqueue();
            let name = &hearing.script.name;
            match self.scripts.iter_mut().find(|new| new.script.name == *name) {
                Some(new) => {
                    new.timers = hearing.timers;
                    let script = &new.script;
                    new.queue = (hearing.queue.into_iter())
                        .filter(|queued| {
                            // Both are queued again, from what they tell of.
                            !matches!(
                                *queued.event,
                                Event::TimersFired(_) | Event::StorageUpgrade(_)
                            ) && script.is_for(&queued.event)
                        })
                        .collect();
                }
                None => {
                    self.kept.insert(name.clone(), hearing.timers);
                }
            }
        }
        // Those of a script that was left out before and loads now.
        for new in &mut self.scripts {
            if let Some(timers) = self.kept.remove(&new.script.name) {
                new.timers = timers;
            }
        }
        self.pushed = old.pushed;
        self.accounts = old.accounts;
        // One the old scripts still wait for is no answer to these.
        self.loadings = old.loadings;
        (self.now, self.rate) = (old.now, old.rate);
        self.check_data()
    }

    /// The stats of every script, in load order, or of `only` that one: those given are counted
    /// from nothing again.
    pub fn take_stats(&mut self, only: Option<&str>) -> Vec<ScriptStats> {
        let (now, rate) = (self.now, u64::from(self.rate.max(1)));
        (self.scripts.iter_mut())
            .filter(|hearing| only.is_none_or(|name| hearing.script.name == name))
            .map(|hearing| {
                let counts = std::mem::take(&mut hearing.counts);
                let oldest = (hearing.queue.front()).map_or(0, |first| now - first.since.min(now));
                let mut refused: Vec<_> = counts.refused.into_iter().collect();
                refused.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                ScriptStats {
                    script: hearing.script.name.clone(),
                    received: counts.received,
                    events: counts.events,
                    steps: counts.steps,
                    waiting: hearing.queue.len(),
                    oldest_ms: oldest.saturating_mul(1000) / rate,
                    dropped: counts.dropped,
                    failed: counts.failed,
                    refused,
                    stopped: hearing.failure.clone(),
                }
            })
            .collect()
    }

    /// What each pack keeps for `storage`, by name, or `only` that one. One that keeps nothing is not said.
    #[must_use]
    pub fn stored(&self, only: Option<&str>) -> Vec<Stored> {
        let asked = (self.packs.iter()).filter(|(name, _)| only.is_none_or(|only| name == only));
        let mut all: Vec<Stored> = asked
            .filter_map(|(name, pack)| {
                let (keys, bytes) = pack.own();
                let mut first = pack.keys("", None);
                first.truncate(KEYS_NAMED);
                (keys > 0).then(|| Stored {
                    pack: name.clone(),
                    keys,
                    bytes,
                    first,
                })
            })
            .collect();
        all.sort_by(|a, b| a.pack.cmp(&b.pack));
        all
    }

    /// Forgets every key the scripts of the pack `name` set: how many. `None`: it keeps none. To be saved as
    /// any change, by the next run.
    pub fn clear_storage(&mut self, name: &str) -> Option<usize> {
        let (name, pack) = self.packs.iter_mut().find(|(pack, _)| pack == name)?;
        let cleared = pack.clear();
        publish(&mut self.others, name, pack);
        (cleared > 0).then_some(cleared)
    }

    /// Whether something the packs keep changed and waits for a run to hand it over.
    #[must_use]
    pub fn has_unsaved(&self) -> bool {
        self.packs.iter().any(|(_, pack)| pack.has_changes())
    }

    /// Whether a script hears `hook`: the server need not describe an event none does.
    #[must_use]
    pub fn hears(&self, hook: Hook) -> bool {
        (self.scripts.iter())
            .any(|hearing| !hearing.script.stopped && hearing.script.hears.contains(&hook))
    }

    /// Whether a script decides `hook`, one that failed included: [`Self::decide`] refuses for
    /// it.
    #[must_use]
    pub fn decides(&self, hook: Hook) -> bool {
        (self.scripts.iter()).any(|hearing| hearing.script.hears.contains(&hook))
    }

    /// Whether [`Self::run_each`] has something to do for the decisions made since it last ran.
    #[must_use]
    pub fn decided(&self) -> bool {
        let spent = [
            self.deciding,
            self.deciding_creatures,
            self.deciding_stacks,
            self.deciding_gives,
            self.deciding_flights,
        ];
        spent.iter().any(|&steps| steps > 0) || !self.deferred.is_empty()
    }

    /// Whether more was asked than the ticks run so far may pay for: [`Self::run_each`] pays it, events or none.
    #[must_use]
    pub fn owes(&self) -> bool {
        self.accounts.owes() || (self.packs.iter()).any(|(_, pack)| pack.accounts.owes())
    }

    /// Has `asked` made by the next run, before any event. A player is told the same of a refusal once: one
    /// blow may be refused for each it meets.
    pub fn defer(&mut self, asked: Asked) {
        if asked.of_a_refusal
            && let Command::PlayersTell(told) = &asked.command
            && self.deferred.iter().any(|other| {
                other.of_a_refusal
                    && matches!(&other.command, Command::PlayersTell(was)
                        if was.player == told.player && was.text == told.text)
            })
        {
            return;
        }
        self.deferred.push(asked);
    }

    /// Asks every script that decides `event`, now and in load order, until one refuses. One
    /// that fails refuses, one that is stopped refuses everything; so does a tick whose decisions spent its steps, or
    /// asked for all the commands that its pack has ([`Self::may_ask`]): [`Refused::not_asked`] tells that apart.
    /// What else they ask is made by the next [`Self::run_each`]. `None` for the world only if
    /// a fault of the engine lost it.
    pub fn decide(&mut self, world: W, event: &Event) -> (Option<W>, Option<Refused>) {
        let hook = event.hook();
        debug_assert!(decides(hook), "{hook:?} is not known to decide");
        let mut world = Some(world);
        for index in 0..self.scripts.len() {
            let Some(script) = self.hearer(index, event) else {
                continue;
            };
            let not_asked = self.is_spent_on(hook)
                || (self.scripts.get(index))
                    .is_none_or(|hearing| !self.may_ask(hearing.pack, Asking::of(hook)));
            let asked = (!not_asked).then(|| self.ask(index, &mut world, event));
            let why = match asked.flatten() {
                // The last one asked is what is said.
                Some(answer) => answer.said.into_iter().filter_map(refusal).next_back(),
                None => Some(String::new()),
            };
            if let Some(why) = why {
                let refused = Refused {
                    script,
                    why,
                    not_asked,
                };
                return (world, Some(refused));
            }
        }
        (world, None)
    }

    /// Asks every script that hears `giving`, what a block or a creature gives, what that becomes, now and in load order:
    /// each is given what those before it left. One that fails or is stopped changes nothing, nor does one whose pack has
    /// asked for all the commands it may there. Once the steps such questions have in a tick are spent, or no pack may ask
    /// for more, none is asked of the next, which gives what its pack says. `size` says how many of an item a stack holds; a
    /// change that names one it does not know is left to the server to refuse. `carry` is given what a script adds with
    /// data or a tooltip, with the pack it is of and how many stacks it makes: it keeps it, to be made beside the rest, or
    /// says no, and that is refused in the same way. `None` for the world as [`Self::decide`].
    pub fn change_gives(
        &mut self,
        world: W,
        mut giving: Event,
        size: impl Fn(&str) -> Option<u32>,
        mut carry: impl FnMut(&str, &ItemsGiveMoreCommand, u32) -> bool,
    ) -> (Option<W>, Vec<Stack>) {
        let hook = giving.hook();
        debug_assert!(changes_gives(hook), "{hook:?} is not known to give");
        let mut gives = giving.gives().cloned().unwrap_or_default();
        let mut hearers = (self.scripts.iter())
            .filter(|hearing| hearing.script.hears.contains(&hook))
            .peekable();
        let none_may = hearers.peek().is_some()
            && !hearers.any(|hearing| self.may_ask(hearing.pack, Asking::of(hook)));
        if none_may || self.is_spent_on(hook) {
            self.said.not_asked = self.said.not_asked.saturating_add(1);
            return (Some(world), gives);
        }
        let mut world = Some(world);
        // The stacks that carry something: no script is told of them, but they count.
        let mut carrying = 0_u32;
        for index in 0..self.scripts.len() {
            let Some(script) = self.hearer(index, &giving) else {
                continue;
            };
            if let Some(told) = giving.gives() {
                told.clone_from(&gives);
            }
            // What goes with a write that is not made is not made either.
            let Some(answer) = (self.ask(index, &mut world, &giving)).filter(|asked| !asked.writes)
            else {
                continue;
            };
            let mut unknown = Vec::new();
            for command in answer.said {
                match command {
                    Command::ItemsGiveMore(mut more) if size(&more.item).is_some() => {
                        let carries =
                            more.data.is_some() || !more.lines.is_empty() || more.bar.is_some();
                        let most = room_for(&gives, (&more.item, carries), carrying, &size);
                        if !carries {
                            give_more(&mut gives, more.item, more.count, most);
                            continue;
                        }
                        more.count = more.count.min(most);
                        let stacks = (more.count).div_ceil(size(&more.item).unwrap_or(1).max(1));
                        if stacks == 0 {
                            continue;
                        }
                        if carry(pack_of(&script), &more, stacks) {
                            carrying = carrying.saturating_add(stacks);
                        } else {
                            unknown.push(Command::ItemsGiveMore(more));
                        }
                    }
                    Command::ItemsGiveLess(less) if size(&less.item).is_some() => {
                        give_less(&mut gives, &less.item, less.count);
                    }
                    command => unknown.push(command),
                }
            }
            self.leave(&script, hook, unknown);
        }
        (world, gives)
    }

    /// The name of the script at `index`, if it is asked about `event`.
    fn hearer(&self, index: usize, event: &Event) -> Option<String> {
        let script = &self.scripts.get(index)?.script;
        script.is_for(event).then(|| script.name.clone())
    }

    /// The steps that questions such as `hook` spent since the last run.
    fn spent_on(&mut self, hook: Hook) -> &mut u64 {
        match Asking::of(hook) {
            Asking::Creatures => &mut self.deciding_creatures,
            Asking::Stacks => &mut self.deciding_stacks,
            Asking::Gives => &mut self.deciding_gives,
            Asking::Flights => &mut self.deciding_flights,
            Asking::Players => &mut self.deciding,
        }
    }

    /// Whether questions such as `hook` spent all the steps that a tick has for them.
    fn is_spent_on(&mut self, hook: Hook) -> bool {
        *self.spent_on(hook) >= self.limits.tick_steps
    }

    /// Whether the pack at `index` may ask for more beside its answers about `asking`. Once all of them together asked
    /// for what a tick has, one that asked for less than an equal share of it still may: a noisy pack closes nothing
    /// of the others.
    fn may_ask(&self, index: usize, asking: Asking) -> bool {
        let Some((_, pack)) = self.packs.get(index) else {
            return false;
        };
        let (own, limits) = (pack.accounts.beside(asking), &self.limits);
        if !own.is_open(limits.pack_tick_commands) {
            return false;
        }
        if (self.accounts.beside(asking)).is_open(limits.tick_commands) {
            return true;
        }
        own.is_open(self.share_of(asking))
    }

    /// An equal share of what all packs together may ask in a tick beside their answers about `asking`.
    fn share_of(&self, asking: Asking) -> usize {
        self.limits.tick_commands / self.asked[asking as usize].max(1)
    }

    /// How many packs are asked about each kind.
    fn count_asked(&self) -> [usize; Asking::ALL.len()] {
        let asks = |hook: Hook| decides(hook) || changes_gives(hook);
        Asking::ALL.map(|asking| {
            let packs: BTreeSet<usize> = (self.scripts.iter())
                .filter(|hearing| {
                    (hearing.script.hears.iter())
                        .any(|&hook| asks(hook) && Asking::of(hook) == asking)
                })
                .map(|hearing| hearing.pack)
                .collect();
            packs.len()
        })
    }

    /// Leaves `commands` of `script`, asked as it was asked about `hook`, for the next run, and counts them.
    fn leave(&mut self, script: &str, hook: Hook, commands: Vec<Command>) {
        if commands.is_empty() {
            return;
        }
        let (asking, cost) = (Asking::of(hook), cost_of::<W>(&commands));
        self.accounts.spend_beside(asking, cost);
        let pack = self
            .packs
            .iter_mut()
            .find(|(name, _)| name == pack_of(script));
        if let Some((_, pack)) = pack {
            pack.accounts.spend_beside(asking, cost);
        }
        let commands = commands
            .into_iter()
            .map(|command| Asked::by(script, command));
        self.deferred.extend(commands);
    }

    /// Has the script at `index` hear `event` now, with `world` to read, and defers what it asks that does not answer
    /// the event. `None` when it does not answer: it is stopped, it fails, or its pack has asked for all it may. Its
    /// caller looks at the tick's steps.
    fn ask(&mut self, index: usize, world: &mut Option<W>, event: &Event) -> Option<Answer> {
        let hook = event.hook();
        if !self.may_ask(self.scripts.get(index)?.pack, Asking::of(hook)) {
            return None;
        }
        let hearing = self.scripts.get_mut(index)?;
        let (_, pack) = self.packs.get_mut(hearing.pack)?;
        let closed = hearing.script.stopped || hearing.again.is_some();
        // A pack whose data is not brought up to date yet decides nothing.
        if closed || pack.upgrading {
            return None;
        }
        let lent = world.take()?;
        let script = &mut hearing.script;
        let timers = &mut hearing.timers;
        let (answer, lines, steps, back) =
            script.call(&self.limits, event, lent, pack, timers, &self.others);
        *world = back;
        // Never made while an action is decided: nor is what it wrote kept.
        if (answer.as_ref()).is_ok_and(|commands| commands.iter().any(opens)) {
            pack.undo();
            timers.undo();
        }
        publish(&mut self.others, &script.name, pack);
        let name = script.name.clone();
        hearing.counts.events = hearing.counts.events.saturating_add(1);
        hearing.counts.steps = hearing.counts.steps.saturating_add(steps);
        (self.said.lines).extend(lines.into_iter().map(|line| (name.clone(), line)));
        let commands = match answer {
            Ok(commands) => Some(commands),
            Err(fault) => {
                let at = (self.now, self.rate);
                let failure = hearing.failed(&mut self.others, &self.limits, at, hook, fault);
                self.said.failures.push(failure);
                None
            }
        };
        // At least one: a decision is work the next run answers for.
        let spent = self.spent_on(hook);
        *spent = spent.saturating_add(steps.max(1));
        let commands = commands?;
        // What is read before the action and written after it may have changed
        // between: a decision that writes data, or opens a transaction, is made of
        // nothing but its answer. Dropping the write alone would give or take what
        // it was to go with.
        let writes = commands.iter().any(writes_data);
        if writes {
            self.said.lines.push((
                name.clone(),
                "data is not written while an action is decided: nothing it asked is made"
                    .to_owned(),
            ));
        }
        let (said, beside): (Vec<_>, Vec<_>) =
            (commands.into_iter()).partition(|command| answers(hook, command));
        if !writes {
            self.leave(&name, hook, beside);
        }
        Some(Answer { said, writes })
    }

    /// The `/name` commands the scripts added, each with its script, in load order.
    #[must_use]
    pub fn commands(&self) -> Vec<(String, String)> {
        (self.scripts.iter())
            .flat_map(|hearing| {
                let script = &hearing.script;
                let named = |name: &String| (script.name.clone(), name.clone());
                script.commands.iter().map(named)
            })
            .collect()
    }

    /// The uses on creatures the scripts added, in load order: a kind, or any, and an item, or an
    /// empty hand.
    #[must_use]
    pub fn creature_uses(&self) -> Vec<(Option<String>, Option<String>)> {
        (self.scripts.iter())
            .flat_map(|hearing| hearing.script.uses.iter().cloned())
            .collect()
    }

    /// All that the scripts hear.
    #[cfg(test)]
    pub(crate) fn scripts_hear(&self) -> Vec<Hook> {
        (self.scripts.iter())
            .flat_map(|hearing| hearing.script.hears.iter().copied())
            .collect()
    }

    /// Whether the script `name` runs and hears `hook`.
    #[must_use]
    pub fn listens(&self, name: &str, hook: Hook) -> bool {
        self.scripts.iter().any(|hearing| {
            let script = &hearing.script;
            script.name == name && !script.stopped && script.hears.contains(&hook)
        })
    }

    /// The creatures whose death a script has yet to hear of: what was kept on them is to be kept
    /// still. One held back by a tick's steps is heard at a later one.
    #[must_use]
    pub fn unheard_deaths(&self) -> BTreeSet<u32> {
        let queued = self.scripts.iter().flat_map(|hearing| &hearing.queue);
        (queued.filter_map(|queued| match &*queued.event {
            Event::CreaturesDied(died) => Some(died.id),
            _ => None,
        }))
        .collect()
    }

    /// Events waiting to run, over all scripts.
    #[must_use]
    pub fn waiting(&self) -> usize {
        let queued: usize = self.scripts.iter().map(|hearing| hearing.queue.len()).sum();
        queued + self.outbox.len()
    }

    /// Takes the messages out of `asked`, each to be queued by the next run: what is left, and
    /// whom to tell of the messages that are not sent.
    fn post(&mut self, asked: Vec<Asked>) -> (Vec<Asked>, Vec<(String, Event)>) {
        let mut rest = Vec::with_capacity(asked.len());
        let mut refused = Vec::new();
        for asked in asked {
            let Command::ModsSend(send) = asked.command else {
                rest.push(asked);
                continue;
            };
            let heard = self.listens(&send.to, Hook::ModsMessage);
            let limits = self.limits;
            let carried = send.value.as_ref().map_or(0, Vec::len);
            let bytes = SEND_BYTES + send.topic.len() + carried;
            let pack = pack_of(&asked.script);
            let why = if !heard {
                Some("no running script of that name hears messages")
            } else if (self.packs.iter_mut())
                .find(|(name, _)| name == pack)
                .is_some_and(|(_, pack)| pack.spend(&limits, bytes))
            {
                None
            } else {
                Some("more sent than a pack may set in a tick")
            };
            if let Some(why) = why {
                self.count_refused([(asked.script.clone(), "mods.send".to_owned())]);
                // A handler of refusals is told of none of its own, or it could loop for ever.
                if !asked.of_a_refusal {
                    let heard = ServerRefusedEvent {
                        command: "mods.send".to_owned(),
                        why: why.to_owned(),
                        player: None,
                        at: None,
                        name: Some(send.to),
                        count: None,
                    };
                    refused.push((asked.script, Event::ServerRefused(heard)));
                }
                continue;
            }
            let message = ModsMessageEvent {
                sender: asked.script,
                topic: send.topic,
                value: send.value,
            };
            let message = Event::ModsMessage(message);
            self.outbox.push((send.to, message, After::default()));
        }
        (rest, refused)
    }

    /// Keeps what the last event of the script at `index` wrote, or takes it back: the storage
    /// and timers of a call that opened a transaction follow it. `fired` is where its timers'
    /// changes begin.
    fn settle(&mut self, index: usize, done: bool, fired: usize) {
        let Some(hearing) = self.scripts.get_mut(index) else {
            return;
        };
        let Some((_, pack)) = self.packs.get_mut(hearing.pack) else {
            return;
        };
        if done {
            pack.keep();
            hearing.timers.keep();
        } else {
            pack.undo();
            hearing.timers.undo_to(fired);
        }
        publish(&mut self.others, &hearing.script.name, pack);
    }

    /// Queues `event` for each script that hears it.
    pub fn push(&mut self, event: Event) {
        let hook = event.hook();
        let event = Arc::new(event);
        // Many creatures, what flies and what scripts do to stacks leave room for what a script cannot miss.
        let room = if matches!(
            hook,
            Hook::CreaturesDeed
                | Hook::CreaturesHarmed
                | Hook::CreaturesCame
                | Hook::ProjectilesMet
                | Hook::ItemsImproved
                | Hook::ItemsMended
        ) {
            self.limits.waiting / 2
        } else {
            self.limits.waiting
        };
        // What such a handler asks is told to none of them.
        let after = After {
            change: matches!(hook, Hook::ItemsImproved | Hook::ItemsMended),
            network: false,
        };
        let place = self.pushed;
        self.pushed = self.pushed.wrapping_add(1);
        for hearing in &mut self.scripts {
            if hearing.script.stopped || !hearing.script.is_for(&event) {
                continue;
            }
            hearing.counts.received = hearing.counts.received.saturating_add(1);
            if hearing.queue.len() >= room {
                hearing.counts.dropped = hearing.counts.dropped.saturating_add(1);
                self.dropped += 1;
                continue;
            }
            hearing.queue.push_back(Queued {
                place,
                event: Arc::clone(&event),
                after,
                since: self.now,
            });
        }
    }

    /// Queues `event` for the script `name` alone, if it hears it.
    pub fn tell(&mut self, name: &str, event: Event) {
        self.tell_after(name, event, After::default());
    }

    /// [`Self::tell`], `after` saying what the event follows from. News of blocks and of
    /// networks takes no more than half of a queue: a flood of changes leaves room for what a
    /// script cannot miss.
    fn tell_after(&mut self, name: &str, event: Event, after: After) {
        let hook = event.hook();
        let news = matches!(hook, Hook::BlocksChanged | Hook::BlocksNeighborChanged);
        let joined = hook == Hook::NetworksChanged;
        // Another's messages leave room for news of the world, which leaves room for the rest.
        // The end of a transaction is always queued: each answers one handler that ran, so they
        // add none to what waits, and a script waits for it.
        let room = if hook == Hook::TransactionsEnded {
            usize::MAX
        } else if hook == Hook::ModsMessage {
            self.limits.waiting / 4
        } else if news || joined {
            self.limits.waiting / 2
        } else {
            self.limits.waiting
        };
        let after = After {
            change: after.change || news || joined,
            network: after.network || joined,
        };
        let place = self.pushed;
        self.pushed = self.pushed.wrapping_add(1);
        for hearing in &mut self.scripts {
            let script = &hearing.script;
            if script.name != name || script.stopped || !script.is_for(&event) {
                continue;
            }
            hearing.counts.received = hearing.counts.received.saturating_add(1);
            if hearing.queue.len() >= room {
                hearing.counts.dropped = hearing.counts.dropped.saturating_add(1);
                self.dropped += 1;
                continue;
            }
            hearing.queue.push_back(Queued {
                place,
                event: Arc::new(event.clone()),
                after,
                since: self.now,
            });
        }
    }

    /// The script whose event runs next. A pack that had no turn in the ticks before has one first, who waited longest
    /// before the others: an event may spend a whole tick, and packs whose old events do would leave none to a new
    /// one until all of theirs had run. Then, each has an equal share of the tick's steps, and each
    /// pack of its commands: those within their share go first, the oldest event first and, for
    /// one event, the first loaded. What is left goes to those that spent the least. A costly
    /// script so takes what the others leave, never their turn. An event starts only while its
    /// pack, and all of them together, may ask for more.
    fn next(&self, share: &Share) -> Option<usize> {
        let limits = &self.limits;
        let all_may = self.accounts.events.is_open(limits.tick_commands);
        (self.scripts.iter().enumerate())
            .filter_map(|(index, hearing)| {
                let front = hearing.queue.front().filter(|_| hearing.is_ready())?;
                let (_, pack) = self.packs.get(hearing.pack)?;
                let asked = pack.accounts.events;
                // Its pack waits for it: nothing holds it back.
                let upgrade = matches!(*front.event, Event::StorageUpgrade(_));
                let may_ask = all_may && asked.is_open(limits.pack_tick_commands);
                if !upgrade && (pack.upgrading || !may_ask) {
                    return None;
                }
                let place = front.place;
                let over = hearing.spent >= share.steps || !asked.is_open(share.commands);
                let order = if over { hearing.spent } else { place };
                Some(((Reverse(pack.missed), over, order), index))
            })
            .min()
            .map(|(_, index)| index)
    }

    /// [`Self::run_each`] with what the scripts ask gathered in [`Tick::commands`] and none of
    /// it made meanwhile: for what only looks at what is asked.
    pub fn run(&mut self, world: W) -> (Option<W>, Tick) {
        let mut asked = Vec::new();
        let (world, mut tick) = self.run_each(world, |world, more| {
            asked.extend(more);
            (world, Vec::new())
        });
        tick.commands = asked;
        (world, tick)
    }

    /// Runs what waits until the tick's steps or its commands are spent, each script's events in order; `world`
    /// is lent to each in turn and given back. `None` only if a fault of the engine lost it.
    ///
    /// What the handlers of an event ask goes to `make` before any other event is run, so that
    /// none decides on a world that what was asked before it is about to change. `make` gives
    /// the world back, with what to tell which script of what it refused.
    pub fn run_each(
        &mut self,
        world: W,
        mut make: impl FnMut(W, Vec<Asked>) -> (W, Vec<(String, Event)>),
    ) -> (Option<W>, Tick) {
        self.set_clock(world.ticks(), world.tick_rate());
        for (to, event, after) in std::mem::take(&mut self.outbox) {
            self.tell_after(&to, event, after);
        }
        self.queue_due(world.ticks());
        let mut tick = std::mem::take(&mut self.said);
        tick.dropped = std::mem::take(&mut self.dropped);
        self.deciding = 0;
        self.deciding_creatures = 0;
        self.deciding_stacks = 0;
        self.deciding_gives = 0;
        self.deciding_flights = 0;
        for hearing in &mut self.scripts {
            hearing.spent = 0;
        }
        for (_, pack) in &mut self.packs {
            pack.tick();
        }
        for hearing in &mut self.scripts {
            hearing.timers.tick();
        }
        let ready = (self.scripts.iter()).filter(|hearing| hearing.is_ready());
        let packs_ready: Vec<usize> = ready.map(|hearing| hearing.pack).collect();
        let scripts = u64::try_from(packs_ready.len().max(1)).unwrap_or(u64::MAX);
        let packs = packs_ready.into_iter().collect::<BTreeSet<_>>().len();
        let share = Share {
            steps: self.limits.tick_steps / scripts,
            commands: self.limits.tick_commands / packs.max(1),
        };
        let mut world = Some(world);
        // What was asked while the edits were decided, before anything else is run.
        if !self.deferred.is_empty()
            && let Some(lent) = world.take()
        {
            let deferred = std::mem::take(&mut self.deferred);
            let (asked, refused) = self.post(deferred);
            let (back, told) = make(lent, asked);
            world = Some(back);
            for (script, event) in refused.into_iter().chain(told) {
                self.tell(&script, event);
            }
        }
        while tick.steps < self.limits.tick_steps {
            let Some(index) = self.next(&share) else {
                break;
            };
            let Some(hearing) = self.scripts.get_mut(index) else {
                break;
            };
            let Some(lent) = world.take() else {
                break;
            };
            let Some(Queued { event, after, .. }) = hearing.queue.pop_front() else {
                world = Some(lent);
                break;
            };
            let script = &mut hearing.script;
            let Some((_, pack)) = self.packs.get_mut(hearing.pack) else {
                world = Some(lent);
                break;
            };
            // One stopped or started again since it was queued is not heard.
            if let Event::TimersFired(fired) = &*event
                && !hearing.timers.fire(&fired.name)
            {
                world = Some(lent);
                continue;
            }
            (pack.missed, pack.heard) = (0, true);
            let timers = &mut hearing.timers;
            // Where what the handler changes begins: a timer it hears has fired for good.
            let fired = timers.mark();
            let upgrade = match &*event {
                Event::StorageUpgrade(upgrade) => Some(upgrade.version),
                _ => None,
            };
            let at = hearing.pack;
            let limits = match upgrade {
                // Said with what the handler writes: both stay, or neither.
                Some(version) => {
                    pack.stamp(version);
                    self.limits.upgrading()
                }
                None => self.limits,
            };
            let (answer, lines, steps, back) =
                script.call(&limits, &event, lent, pack, timers, &self.others);
            world = back;
            // The bytes of an upgrade are not this tick's: its messages are still sent.
            if upgrade.is_some() {
                pack.tick();
            }
            publish(&mut self.others, &script.name, pack);
            hearing.spent = hearing.spent.saturating_add(steps);
            hearing.counts.events = hearing.counts.events.saturating_add(1);
            hearing.counts.steps = hearing.counts.steps.saturating_add(steps);
            tick.steps = tick.steps.saturating_add(steps);
            let name = &script.name;
            tick.lines
                .extend(lines.into_iter().map(|line| (name.clone(), line)));
            match answer {
                Ok(commands) if commands.is_empty() => {}
                Ok(commands) => {
                    let cost = cost_of::<W>(&commands);
                    pack.accounts.events.spend(cost);
                    self.accounts.events.spend(cost);
                    let of_a_refusal = event.hook() == Hook::ServerRefused;
                    let transaction = commands.iter().any(opens);
                    let name = name.clone();
                    let asked: Vec<Asked> = (commands.into_iter())
                        .map(|command| Asked {
                            script: name.clone(),
                            command,
                            of_a_refusal,
                            of_a_change: after.change,
                            of_a_network: after.network,
                        })
                        .collect();
                    // A transaction's messages are sent once it is made, or not at all.
                    let (held, asked): (Vec<_>, Vec<_>) = (asked.into_iter()).partition(|asked| {
                        transaction && matches!(asked.command, Command::ModsSend(_))
                    });
                    let (asked, mut refused) = self.post(asked);
                    if let Some(lent) = world.take() {
                        let (back, told) = make(lent, asked);
                        world = Some(back);
                        if transaction {
                            let done = !told.iter().any(|(to, event)| {
                                *to == name
                                    && matches!(event, Event::TransactionsEnded(end) if !end.done)
                            });
                            self.settle(index, done, fired);
                            if done {
                                refused.extend(self.post(held).1);
                            }
                        }
                        for (script, event) in refused.into_iter().chain(told) {
                            // Heard in a later tick: a handler that opens another is not run
                            // again within this one, however many times it is refused.
                            if matches!(event, Event::TransactionsEnded(_)) {
                                self.outbox.push((script, event, after));
                            } else {
                                self.tell_after(&script, event, after);
                            }
                        }
                    }
                }
                // Half made, or not at all: its pack is stopped below, and it first, for what it did.
                Err(fault) if upgrade.is_some() => {
                    tick.failures
                        .push(hearing.stop(&mut self.others, fault.why));
                }
                Err(fault) => {
                    let at = (self.now, self.rate);
                    let failure =
                        hearing.failed(&mut self.others, &self.limits, at, event.hook(), fault);
                    tick.failures.push(failure);
                    // It is to be heard still, but not at once.
                    if let Event::TimersFired(fired) = &*event {
                        let second = u64::from(self.rate);
                        hearing.timers.put_off(&fired.name, self.now, second);
                    }
                }
            }
            if let Some(version) = upgrade {
                tick.failures.extend(self.end_upgrade(at, version));
            }
        }
        // Those that the others left no turn, before their own debts are paid: one that waits for these had its turn.
        let ready = (self.scripts.iter()).filter(|hearing| hearing.is_ready());
        let ready: BTreeSet<usize> = ready.map(|hearing| hearing.pack).collect();
        for (index, (_, pack)) in self.packs.iter_mut().enumerate() {
            let heard = std::mem::take(&mut pack.heard);
            let its_own = !pack.accounts.events.is_open(self.limits.pack_tick_commands);
            pack.missed = if ready.contains(&index) && !heard && !its_own {
                pack.missed.saturating_add(1)
            } else {
                0
            };
        }
        // Where all packs together asked for more than a tick has, each pays its share of it and no more: paying all it
        // has alone, several would ask again sooner than what they asked together is paid, and owe more each tick.
        let (all, own) = (self.limits.tick_commands, self.limits.pack_tick_commands);
        let paid = Asking::ALL.map(|asking| {
            if self.accounts.beside(asking).is_open(all) {
                own
            } else {
                own.min(self.share_of(asking))
            }
        });
        self.accounts.pay(all, |_| all);
        for (name, pack) in &mut self.packs {
            pack.accounts.pay(own, |asking| paid[asking as usize]);
            pack.take_changes(name, &mut tick.changes);
        }
        for hearing in &mut self.scripts {
            let script = &hearing.script.name;
            let pack = script
                .split_once(':')
                .map_or(script.as_str(), |(pack, _)| pack);
            hearing.timers.take_changes(|timer, value| {
                tick.changes.push(Change {
                    pack: pack.to_owned(),
                    space: Space::Timers,
                    key: format!("{script}{TIMER_KEY}{timer}"),
                    value,
                });
            });
        }
        tick.waiting = self.waiting();
        (world, tick)
    }
}
