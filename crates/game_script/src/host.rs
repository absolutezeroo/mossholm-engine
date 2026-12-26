//! Every script of a server: loading them, queueing what happens and running, each tick, what
//! the tick's budget of steps holds.

use std::collections::VecDeque;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use game_content::script_api::{self, API, Refusal};
use wasmtime::component::{Component, Linker};
use wasmtime::{Collector, Config, Engine};

use crate::bindings::{Command, Hook, ModPre};
use crate::event::Event;
use crate::limits::{CLOCK_MS, Limits};
use crate::script::{Script, ScriptWorld, link};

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

/// A script stopped by what it did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub script: String,
    pub why: String,
}

/// What the scripts did in one tick.
#[derive(Debug, Default)]
pub struct Tick {
    /// What they ask, in the order asked, with who asks: the server judges each.
    pub commands: Vec<(String, Command)>,
    /// Lines for the server's log, with who wrote them.
    pub lines: Vec<(String, String)>,
    /// Scripts stopped in this tick.
    pub failures: Vec<Failure>,
    /// Calls left for a later tick.
    pub waiting: usize,
    /// Calls dropped since the last tick because too many waited.
    pub dropped: u64,
    /// Steps spent.
    pub steps: u64,
}

/// A loaded script and what waits for it.
struct Hearing<W: 'static> {
    script: Script<W>,
    /// The events it hears that have not run, each with its place among all of them.
    queue: VecDeque<(u64, Arc<Event>)>,
    /// Steps it spent in the tick being run.
    spent: u64,
}

/// The scripts of a server.
pub struct ScriptHost<W: 'static> {
    pre: ModPre<crate::script::State<W>>,
    limits: Limits,
    /// The modules every script may use.
    allowed: Vec<String>,
    scripts: Vec<Hearing<W>>,
    /// Events pushed so far: the next one's place.
    pushed: u64,
    dropped: u64,
}

/// The engine: exceptions, which Luau needs, and no other proposal a guest does without.
fn engine() -> wasmtime::Result<Engine> {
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
    let engine = Engine::new(&config)?;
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
        (|| {
            let engine = engine()?;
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
            pushed: 0,
            dropped: 0,
        })
    }

    /// Runs `source` under `name`, after those loaded before it: what it wrote to the log.
    pub fn load(&mut self, name: &str, source: &str) -> Result<Vec<String>, LoadError> {
        let (script, lines) = Script::load(&self.pre, &self.limits, name, source, &self.allowed)
            .map_err(|why| LoadError::Script {
                name: name.to_owned(),
                why,
            })?;
        self.scripts.push(Hearing {
            script,
            queue: VecDeque::new(),
            spent: 0,
        });
        Ok(lines)
    }

    /// Forgets every script and what waits: a reload loads them again.
    pub fn clear(&mut self) {
        self.scripts.clear();
        self.dropped = 0;
    }

    /// Whether a script hears `hook`: the server need not describe an event none does.
    #[must_use]
    pub fn hears(&self, hook: Hook) -> bool {
        (self.scripts.iter())
            .any(|hearing| !hearing.script.stopped && hearing.script.hears.contains(&hook))
    }

    /// Events waiting to run, over all scripts.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.scripts.iter().map(|hearing| hearing.queue.len()).sum()
    }

    /// Queues `event` for each script that hears it.
    pub fn push(&mut self, event: Event) {
        let hook = event.hook();
        let event = Arc::new(event);
        let place = self.pushed;
        self.pushed = self.pushed.wrapping_add(1);
        for hearing in &mut self.scripts {
            if hearing.script.stopped || !hearing.script.hears.contains(&hook) {
                continue;
            }
            if hearing.queue.len() >= self.limits.waiting {
                self.dropped += 1;
                continue;
            }
            hearing.queue.push_back((place, Arc::clone(&event)));
        }
    }

    /// The script whose event runs next. Each has an equal share of the tick's steps: those
    /// within their share go first, the oldest event first and, for one event, the first
    /// loaded. What is left goes to those that spent the least. A costly script so takes what
    /// the others leave, never their turn.
    fn next(&self, share: u64) -> Option<usize> {
        (self.scripts.iter().enumerate())
            .filter_map(|(index, hearing)| {
                let &(place, _) = hearing.queue.front()?;
                let over = hearing.spent >= share;
                let order = if over { hearing.spent } else { place };
                Some(((over, order), index))
            })
            .min()
            .map(|(_, index)| index)
    }

    /// Runs what waits until the tick's steps are spent, each script's events in order; `world`
    /// is lent to each in turn and given back. `None` only if a fault of the engine lost it.
    pub fn run(&mut self, world: W) -> (Option<W>, Tick) {
        let mut tick = Tick {
            dropped: std::mem::take(&mut self.dropped),
            ..Tick::default()
        };
        for hearing in &mut self.scripts {
            hearing.spent = 0;
        }
        let waiting = (self.scripts.iter())
            .filter(|hearing| !hearing.queue.is_empty())
            .count();
        let share = self.limits.tick_steps / u64::try_from(waiting.max(1)).unwrap_or(u64::MAX);
        let mut world = Some(world);
        while tick.steps < self.limits.tick_steps {
            let Some(index) = self.next(share) else {
                break;
            };
            let Some(hearing) = self.scripts.get_mut(index) else {
                break;
            };
            let Some(lent) = world.take() else {
                break;
            };
            let Some((_, event)) = hearing.queue.pop_front() else {
                world = Some(lent);
                break;
            };
            let script = &mut hearing.script;
            let (answer, lines, steps, back) = script.call(&self.limits, &event, lent);
            world = back;
            hearing.spent = hearing.spent.saturating_add(steps);
            tick.steps = tick.steps.saturating_add(steps);
            let name = &script.name;
            tick.lines
                .extend(lines.into_iter().map(|line| (name.clone(), line)));
            match answer {
                Ok(commands) => tick
                    .commands
                    .extend(commands.into_iter().map(|command| (name.clone(), command))),
                Err(why) => {
                    tick.failures.push(Failure {
                        script: name.clone(),
                        why,
                    });
                    script.stopped = true;
                    hearing.queue.clear();
                }
            }
        }
        tick.waiting = self.waiting();
        (world, tick)
    }
}
