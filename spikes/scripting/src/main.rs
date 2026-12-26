//! M1 of `docs/specs/scripting.md`: does the Luau guest run under wasmtime, with which Wasm
//! proposals, and what does it ask of its host? `spike_scripting <guest.wasm>`.

use std::time::Instant;

use wasmtime::{Caller, Config, Engine, Extern, Linker, Module, Store};

const WASI: &str = "wasi_snapshot_preview1";

/// Writes into the guest's memory: WASI's success, or its "bad address".
fn write(caller: &mut Caller<'_, ()>, at: i32, bytes: &[u8]) -> i32 {
    let memory = caller.get_export("memory").and_then(Extern::into_memory);
    let written = memory.and_then(|memory| {
        let at = usize::try_from(at).ok()?;
        memory.write(caller, at, bytes).ok()
    });
    if written.is_some() { 0 } else { 21 }
}

fn run(bytes: &[u8], exceptions: bool) -> wasmtime::Result<i32> {
    let mut config = Config::new();
    config.wasm_exceptions(exceptions);
    let engine = Engine::new(&config)?;
    let module = Module::new(&engine, bytes)?;
    let mut store = Store::new(&engine, ());
    let mut linker = Linker::new(&engine);
    // No WASI. The calls Luau needs get a clock that never moves and an empty environment
    // (`libunwind` reads it at the first error); what else the guest imports traps if it is
    // called.
    linker.func_wrap(
        WASI,
        "clock_time_get",
        |mut caller: Caller<'_, ()>, _id: i32, _precision: i64, result: i32| -> i32 {
            write(&mut caller, result, &0u64.to_le_bytes())
        },
    )?;
    linker.func_wrap(
        WASI,
        "environ_sizes_get",
        |mut caller: Caller<'_, ()>, count: i32, size: i32| -> i32 {
            let zero = 0u32.to_le_bytes();
            write(&mut caller, count, &zero).max(write(&mut caller, size, &zero))
        },
    )?;
    linker.func_wrap(WASI, "environ_get", |_list: i32, _buffer: i32| -> i32 { 0 })?;
    linker.define_unknown_imports_as_traps(&module)?;
    let instance = linker.instantiate(&mut store, &module)?;
    let init = instance.get_typed_func::<(), ()>(&mut store, "_initialize")?;
    init.call(&mut store, ())?;
    let spike = instance.get_typed_func::<(), i32>(&mut store, "spike_run")?;
    let result = spike.call(&mut store, ())?;
    let errors = instance.get_typed_func::<i32, i32>(&mut store, "spike_errors")?;
    for count in [1_000, 100_000, 1_000_000, 10_000_000] {
        let start = Instant::now();
        let outcome = errors.call(&mut store, count);
        let took = start.elapsed();
        match outcome {
            Ok(_) => println!("  {count} errors caught in {took:?}"),
            Err(error) => println!("  {count} errors: {}", error.root_cause()),
        }
    }
    Ok(result)
}

fn main() -> anyhow::Result<()> {
    let path = std::env::args()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("usage: spike_scripting <guest.wasm>"))?;
    let bytes = std::fs::read(path)?;
    println!("guest: {} bytes", bytes.len());
    for exceptions in [false, true] {
        match run(&bytes, exceptions) {
            Ok(result) => println!("exceptions={exceptions}: the script returned {result}"),
            Err(error) => println!("exceptions={exceptions}: {error:?}"),
        }
    }
    let engine = Engine::new(Config::new().wasm_exceptions(true))
        .map_err(|error| anyhow::anyhow!("{error:?}"))?;
    let module = Module::new(&engine, &bytes).map_err(|error| anyhow::anyhow!("{error:?}"))?;
    for import in module.imports() {
        println!("imports {}::{}", import.module(), import.name());
    }
    Ok(())
}
