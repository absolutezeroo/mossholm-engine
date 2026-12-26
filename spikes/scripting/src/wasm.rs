//! (a): the Luau guest as a component under wasmtime.

use std::thread;
use std::time::Duration;

use wasmtime::component::{Component, ComponentType, HasSelf, Linker, Lower};
use wasmtime::{Config, Engine, ResourceLimiter, Store, StoreContextMut};

use crate::hooks::{Call, Instance, Limits, Runtime, block_at};

wasmtime::component::bindgen!({ path: "wit", world: "mod" });

/// Which of wasmtime's two meters is compiled in.
#[derive(Clone, Copy)]
pub struct Meter {
    pub fuel: bool,
    pub epoch: bool,
}

/// The planned one (ADR 0050): fuel, and the epoch as a backstop.
pub const BOTH: Meter = Meter {
    fuel: true,
    epoch: true,
};

pub struct Wasm {
    engine: Engine,
    pre: ModPre<State>,
    meter: Meter,
}

struct State {
    memory_cap: usize,
    memory: usize,
    reads: u64,
}

impl ModImports for State {
    fn get_block(&mut self, at: Pos) -> u32 {
        self.reads += 1;
        block_at(at.x, at.y, at.z)
    }
}

impl ResourceLimiter for State {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let allowed = desired <= self.memory_cap;
        if allowed {
            self.memory += desired - current;
        }
        Ok(allowed)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        _desired: usize,
        _maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        Ok(true)
    }
}

#[derive(ComponentType, Lower)]
#[component(record)]
struct Datetime {
    seconds: u64,
    nanoseconds: u32,
}

fn error(error: wasmtime::Error) -> anyhow::Error {
    anyhow::anyhow!("{error:?}")
}

/// No WASI: a clock that never moves and an empty environment, as in M1, and a trap for the rest.
fn link(engine: &Engine, component: &Component) -> wasmtime::Result<Linker<State>> {
    let mut linker: Linker<State> = Linker::new(engine);
    linker.define_unknown_imports_as_traps(component)?;
    linker.allow_shadowing(true);
    Mod::add_to_linker::<State, HasSelf<State>>(&mut linker, |state| state)?;
    for (name, _) in component.component_type().imports(engine) {
        if name.starts_with("wasi:cli/environment@") {
            linker.instance(name)?.func_wrap(
                "get-environment",
                |_: StoreContextMut<'_, State>, (): ()| Ok((Vec::<(String, String)>::new(),)),
            )?;
        } else if name.starts_with("wasi:clocks/monotonic-clock@") {
            linker
                .instance(name)?
                .func_wrap("now", |_: StoreContextMut<'_, State>, (): ()| Ok((0_u64,)))?;
        } else if name.starts_with("wasi:clocks/wall-clock@") {
            linker
                .instance(name)?
                .func_wrap("now", |_: StoreContextMut<'_, State>, (): ()| {
                    Ok((Datetime {
                        seconds: 0,
                        nanoseconds: 0,
                    },))
                })?;
        }
    }
    Ok(linker)
}

impl Wasm {
    pub fn new(bytes: &[u8], meter: Meter) -> anyhow::Result<Self> {
        let mut config = Config::new();
        config.wasm_exceptions(true);
        config.consume_fuel(meter.fuel);
        config.epoch_interruption(meter.epoch);
        let engine = Engine::new(&config).map_err(error)?;
        let component = Component::new(&engine, bytes).map_err(error)?;
        let linker = link(&engine, &component).map_err(error)?;
        let pre = linker.instantiate_pre(&component).map_err(error)?;
        if meter.epoch {
            let ticking = engine.clone();
            thread::spawn(move || {
                loop {
                    thread::sleep(Duration::from_millis(1));
                    ticking.increment_epoch();
                }
            });
        }
        Ok(Self {
            engine,
            pre: ModPre::new(pre).map_err(error)?,
            meter,
        })
    }

    /// The interfaces the guest asks its host for.
    pub fn imports(&self) -> Vec<String> {
        self.pre
            .instance_pre()
            .component()
            .component_type()
            .imports(&self.engine)
            .map(|(name, _)| name.to_owned())
            .collect()
    }
}

struct Loaded {
    store: Store<State>,
    exports: Mod,
    meter: Meter,
    limits: Limits,
}

impl Loaded {
    fn arm(&mut self) -> wasmtime::Result<()> {
        if self.meter.fuel {
            self.store.set_fuel(self.limits.steps.unwrap_or(u64::MAX))?;
        }
        if self.meter.epoch {
            // Far enough to be no limit, without overflowing the engine's count.
            self.store
                .set_epoch_deadline(self.limits.time_ms.unwrap_or(u64::MAX / 4));
        }
        Ok(())
    }
}

impl Runtime for Wasm {
    fn start(&self, source: &str, limits: Limits) -> anyhow::Result<Box<dyn Instance>> {
        let state = State {
            memory_cap: limits.memory.unwrap_or(usize::MAX),
            memory: 0,
            reads: 0,
        };
        let mut store = Store::new(&self.engine, state);
        store.limiter(|state| state);
        let mut loaded_limits = limits;
        // Loading is not a hook: no time nor step budget.
        loaded_limits.time_ms = None;
        loaded_limits.steps = None;
        if self.meter.fuel {
            store.set_fuel(u64::MAX).map_err(error)?;
        }
        if self.meter.epoch {
            store.set_epoch_deadline(u64::MAX / 4);
        }
        let exports = self.pre.instantiate(&mut store).map_err(error)?;
        exports
            .call_load(&mut store, source)
            .map_err(error)?
            .map_err(|message| anyhow::anyhow!(message))?;
        Ok(Box::new(Loaded {
            store,
            exports,
            meter: self.meter,
            limits,
        }))
    }
}

impl Instance for Loaded {
    fn call(&mut self, call: Call) -> Result<usize, String> {
        let trapped = |error: wasmtime::Error| error.root_cause().to_string();
        self.arm().map_err(trapped)?;
        let store = &mut self.store;
        match call {
            Call::Broken { player, x, block } => self
                .exports
                .call_block_broken(
                    store,
                    Broken {
                        player,
                        at: Pos { x, y: 0, z: 0 },
                        block,
                    },
                )
                .map_err(trapped)?
                .map(|commands| std::hint::black_box(commands).len()),
            Call::Used { player, x } => self
                .exports
                .call_block_used(
                    store,
                    Used {
                        player,
                        at: Pos { x, y: 0, z: 0 },
                    },
                )
                .map_err(trapped)?
                .map(|commands| std::hint::black_box(commands).len()),
            Call::Opened { player, screen } => self
                .exports
                .call_screen_opened(store, Opened { player, screen })
                .map_err(trapped)?
                .map(|values| std::hint::black_box(values).len()),
        }
    }

    fn memory(&self) -> usize {
        self.store.data().memory
    }

    fn blocks_read(&self) -> u64 {
        self.store.data().reads
    }
}
