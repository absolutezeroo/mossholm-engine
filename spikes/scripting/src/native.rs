//! (b): native Luau through `mlua`, with the limits (a) has.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use mlua::{Function, Lua, Table, VmState};

use crate::hooks::{Call, Instance, Limits, Runtime, block_at};

/// What one call may return, as in the guest of (a).
const MAX_ENTRIES: usize = 64;

pub struct Native {
    pub clock: Arc<AtomicU64>,
}

struct Mod {
    lua: Lua,
    clock: Arc<AtomicU64>,
    limits: Limits,
    deadline: Rc<Cell<u64>>,
    steps: Rc<Cell<u64>>,
    reads: Rc<Cell<u64>>,
}

fn error(error: mlua::Error) -> String {
    error.to_string()
}

impl Runtime for Native {
    fn start(&self, source: &str, limits: Limits) -> anyhow::Result<Box<dyn Instance>> {
        let failed = |e: mlua::Error| anyhow::anyhow!("{e}");
        let lua = Lua::new();
        let reads = Rc::new(Cell::new(0_u64));
        let counted = Rc::clone(&reads);
        let get_block = lua
            .create_function(move |_, (x, y, z): (i32, i32, i32)| {
                counted.set(counted.get() + 1);
                Ok(block_at(x, y, z))
            })
            .map_err(failed)?;
        lua.globals().set("get_block", get_block).map_err(failed)?;
        lua.sandbox(true).map_err(failed)?;
        let deadline = Rc::new(Cell::new(u64::MAX));
        let steps = Rc::new(Cell::new(u64::MAX));
        let (clock, until, left) = (
            Arc::clone(&self.clock),
            Rc::clone(&deadline),
            Rc::clone(&steps),
        );
        lua.set_interrupt(move |_| {
            if clock.load(Ordering::Relaxed) > until.get() || left.get() == 0 {
                return Err(mlua::Error::runtime("stopped"));
            }
            left.set(left.get() - 1);
            Ok(VmState::Continue)
        });
        if let Some(memory) = limits.memory {
            lua.set_memory_limit(memory).map_err(failed)?;
        }
        lua.load(source).exec().map_err(failed)?;
        Ok(Box::new(Mod {
            lua,
            clock: Arc::clone(&self.clock),
            limits,
            deadline,
            steps,
            reads,
        }))
    }
}

impl Mod {
    fn run(&self, hook: &str, event: Table) -> mlua::Result<usize> {
        let function: Function = self.lua.globals().get(hook)?;
        let returned: Table = function.call(event)?;
        let count = returned.raw_len();
        if count > MAX_ENTRIES {
            return Err(mlua::Error::runtime("too many entries returned"));
        }
        // Read as (a) lifts them, so that both pay for the data.
        for entry in returned.sequence_values::<Table>() {
            let entry = entry?;
            if hook == "screen_opened" {
                let name: String = entry.get("name")?;
                let value: f64 = entry.get("value")?;
                std::hint::black_box((name, value));
            } else if entry.get::<String>("kind")? == "give" {
                let item: String = entry.get("item")?;
                let count: Option<u32> = entry.get("count")?;
                let player: Option<u64> = entry.get("player")?;
                std::hint::black_box((item, count, player));
            } else {
                let at: (i32, i32, i32) = (entry.get("x")?, entry.get("y")?, entry.get("z")?);
                let block: u32 = entry.get("block")?;
                std::hint::black_box((at, block));
            }
        }
        Ok(count)
    }

    fn event(&self, call: Call) -> mlua::Result<(&'static str, Table)> {
        let event = self.lua.create_table()?;
        let hook = match call {
            Call::Broken { player, x, block } => {
                event.set("player", player)?;
                event.set("x", x)?;
                event.set("y", 0)?;
                event.set("z", 0)?;
                event.set("block", block)?;
                "block_broken"
            }
            Call::Used { player, x } => {
                event.set("player", player)?;
                event.set("x", x)?;
                event.set("y", 0)?;
                event.set("z", 0)?;
                "block_used"
            }
            Call::Opened { player, screen } => {
                event.set("player", player)?;
                event.set("screen", screen)?;
                "screen_opened"
            }
        };
        Ok((hook, event))
    }
}

impl Instance for Mod {
    fn call(&mut self, call: Call) -> Result<usize, String> {
        let until = self
            .limits
            .time_ms
            .map_or(u64::MAX, |ms| self.clock.load(Ordering::Relaxed) + ms);
        self.deadline.set(until);
        self.steps.set(self.limits.steps.unwrap_or(u64::MAX));
        let (hook, event) = self.event(call).map_err(error)?;
        self.run(hook, event).map_err(error)
    }

    fn memory(&self) -> usize {
        self.lua.used_memory()
    }

    fn blocks_read(&self) -> u64 {
        self.reads.get()
    }
}
