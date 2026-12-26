//! One script: its instance, what it holds and what it asked while a call ran.

use std::panic::{AssertUnwindSafe, catch_unwind};

use wasmtime::component::Linker;
use wasmtime::{Store, StoreLimits, StoreLimitsBuilder};

use crate::bindings::mossholm_script::api::{blocks, players, types};
use crate::bindings::{Command, Hook, Mod, ModImports, ModPre, Pos};
use crate::event::Event;
use crate::limits::{CLOCK_MS, Limits};

/// What a script reads of the world, answered by the server.
pub trait ScriptWorld: 'static {
    /// The block of a cell, `None` where nothing is loaded.
    fn block(&self, at: (i32, i32, i32)) -> Option<String>;
    /// The cell a player's feet are in, `None` for one who left.
    fn position(&self, player: u32) -> Option<(i32, i32, i32)>;
    /// What a player holds.
    fn held(&self, player: u32) -> Option<String>;
}

/// What the guest holds to itself and the host holds it to: it trusts nothing of it.
/// The most lines a call may write to the log, and the bytes of a line.
const MAX_LINES: usize = 16;
const MAX_LINE: usize = 1024;
/// The most commands one event may ask, the bytes of a name and the emotes of one offer.
const MAX_COMMANDS: usize = 64;
const MAX_NAME: usize = 256;
const MAX_OFFERED: usize = 64;

/// `text` as a line of the server's log: short, and nothing of it starts a line of its own or
/// drives a terminal.
fn line(text: &str) -> String {
    let mut out = String::new();
    for found in text.chars() {
        let found = if found.is_control() && found != '\t' {
            ' '
        } else {
            found
        };
        if out.len() + found.len_utf8() > MAX_LINE {
            break;
        }
        out.push(found);
    }
    out
}

/// Whether what `command` holds is within the contract's bounds.
fn bounded(command: &Command) -> bool {
    let name = |name: &String| name.len() <= MAX_NAME;
    match command {
        Command::BlocksSet(set) => name(&set.block),
        Command::ItemsGive(give) => name(&give.item),
        Command::ParticlesEmit(emit) => name(&emit.effect),
        Command::EmotesPlay(play) => name(&play.emote),
        Command::EmotesOffer(offer) => {
            offer.emotes.len() <= MAX_OFFERED && offer.emotes.iter().all(name)
        }
    }
}

/// What a script's instance can reach: nothing but this.
pub(crate) struct State<W> {
    /// Lent for the length of one call.
    world: Option<W>,
    memory: StoreLimits,
    reads: u32,
    most_reads: u32,
    pub(crate) lines: Vec<String>,
}

impl<W> State<W> {
    fn read(&mut self) -> wasmtime::Result<&W> {
        self.reads += 1;
        if self.reads > self.most_reads {
            return Err(wasmtime::Error::msg(
                "too many questions about the world in one event",
            ));
        }
        self.world
            .as_ref()
            .ok_or_else(|| wasmtime::Error::msg("the world is read from a handler"))
    }
}

impl<W> types::Host for State<W> {}

impl<W: ScriptWorld> blocks::Host for State<W> {
    fn get(&mut self, at: Pos) -> wasmtime::Result<Option<String>> {
        Ok(self.read()?.block((at.x, at.y, at.z)))
    }
}

impl<W: ScriptWorld> players::Host for State<W> {
    fn position(&mut self, player: u32) -> wasmtime::Result<Option<Pos>> {
        let found = self.read()?.position(player);
        Ok(found.map(|(x, y, z)| Pos { x, y, z }))
    }

    fn held(&mut self, player: u32) -> wasmtime::Result<Option<String>> {
        Ok(self.read()?.held(player))
    }
}

impl<W> ModImports for State<W> {
    fn log(&mut self, message: String) -> wasmtime::Result<()> {
        // The guest stops at the last line: one more means it is not the guest any more.
        if self.lines.len() >= MAX_LINES {
            return Err(wasmtime::Error::msg("more lines than one event may write"));
        }
        self.lines.push(line(&message));
        Ok(())
    }
}

/// What a script's instance imports, for the linker.
pub(crate) fn link<W: ScriptWorld>(linker: &mut Linker<State<W>>) -> wasmtime::Result<()> {
    Mod::add_to_linker::<State<W>, wasmtime::component::HasSelf<State<W>>>(linker, |state| state)
}

/// One loaded script.
pub(crate) struct Script<W: 'static> {
    pub(crate) name: String,
    pub(crate) hears: Vec<Hook>,
    /// Stopped by a failure, until the next reload.
    pub(crate) stopped: bool,
    store: Store<State<W>>,
    exports: Mod,
}

/// Why a call stopped, in words for the log.
fn trapped(error: &wasmtime::Error) -> String {
    match error.downcast_ref::<wasmtime::Trap>() {
        Some(wasmtime::Trap::OutOfFuel | wasmtime::Trap::Interrupt) => "it ran too long".to_owned(),
        _ => line(&error.root_cause().to_string()),
    }
}

/// How many ticks of the engine's clock make `call_ms`, one more so that it is never shorter.
fn deadline(limits: &Limits) -> u64 {
    limits.call_ms / CLOCK_MS + 1
}

impl<W: ScriptWorld> Script<W> {
    /// Runs `source`, which registers its handlers: what it hears. `allowed` are the modules it
    /// may use.
    pub(crate) fn load(
        pre: &ModPre<State<W>>,
        limits: &Limits,
        name: &str,
        source: &str,
        allowed: &[String],
    ) -> Result<(Self, Vec<String>), String> {
        let state = State {
            world: None,
            memory: StoreLimitsBuilder::new()
                .memory_size(limits.memory_bytes)
                .memories(1)
                .build(),
            reads: 0,
            most_reads: limits.reads,
            lines: Vec::new(),
        };
        let mut store = Store::new(pre.engine(), state);
        store.limiter(|state| &mut state.memory);
        store.set_hostcall_fuel(limits.answer_bytes);
        store
            .set_fuel(limits.load_steps)
            .map_err(|error| error.to_string())?;
        // Loading is off the tick: ten times a call's time.
        store.set_epoch_deadline(deadline(limits) * 10);
        let exports = pre
            .instantiate(&mut store)
            .map_err(|error| trapped(&error))?;
        let heard = exports
            .call_load(&mut store, name, source, allowed)
            .map_err(|error| trapped(&error))?
            .map_err(|error| line(&error))?;
        let mut hears = Vec::new();
        for hook in heard {
            if !hears.contains(&hook) {
                hears.push(hook);
            }
        }
        let lines = std::mem::take(&mut store.data_mut().lines);
        let script = Self {
            name: name.to_owned(),
            hears,
            stopped: false,
            store,
            exports,
        };
        Ok((script, lines))
    }

    /// Runs the handlers of `event` with `world` to read: the commands they asked, what was
    /// written to the log, the steps spent, and the world back.
    pub(crate) fn call(
        &mut self,
        limits: &Limits,
        event: &Event,
        world: W,
    ) -> (Result<Vec<Command>, String>, Vec<String>, u64, Option<W>) {
        let state = self.store.data_mut();
        state.world = Some(world);
        state.reads = 0;
        state.lines.clear();
        // The world is inside the store during the call: a panic that unwound past here would
        // lose it with the script.
        let answer = catch_unwind(AssertUnwindSafe(|| {
            self.arm(limits).and_then(|()| self.run(event))
        }))
        .unwrap_or_else(|_| Err(wasmtime::Error::msg("the runtime failed")));
        let left = self.store.get_fuel().unwrap_or(0);
        let state = self.store.data_mut();
        let spent = limits.event_steps.saturating_sub(left)
            + u64::from(state.reads) * crate::limits::READ_STEPS;
        let world = state.world.take();
        let lines = std::mem::take(&mut state.lines);
        let answer = match answer {
            Ok(Ok(commands)) if commands.len() > MAX_COMMANDS => {
                Err("more commands than one event may ask".to_owned())
            }
            Ok(Ok(commands)) if !commands.iter().all(bounded) => {
                Err("a command past its bounds".to_owned())
            }
            Ok(Ok(commands)) => Ok(commands),
            Ok(Err(error)) => Err(line(&error)),
            Err(error) => Err(trapped(&error)),
        };
        (answer, lines, spent, world)
    }

    fn arm(&mut self, limits: &Limits) -> wasmtime::Result<()> {
        self.store.set_fuel(limits.event_steps)?;
        self.store.set_epoch_deadline(deadline(limits));
        self.store.set_hostcall_fuel(limits.answer_bytes);
        Ok(())
    }

    fn run(&mut self, event: &Event) -> wasmtime::Result<Result<Vec<Command>, String>> {
        let store = &mut self.store;
        let exports = &self.exports;
        match event {
            Event::BlocksBroken(event) => exports.call_blocks_broken(store, event),
            Event::BlocksPlaced(event) => exports.call_blocks_placed(store, event),
            Event::BlocksUsed(event) => exports.call_blocks_used(store, event),
            Event::PlayersJoined(event) => exports.call_players_joined(store, *event),
            Event::PlayersLeft(event) => exports.call_players_left(store, *event),
            Event::EmotesAsked(event) => exports.call_emotes_asked(store, event),
        }
    }
}
