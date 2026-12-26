//! M2 to M8, both choices side by side, as Markdown tables.

use std::time::{Duration, Instant};

use crate::hooks::{self, Call, Limits, Runtime};
use crate::native::Native;
use crate::wasm::{BOTH, Meter, Wasm};

const MIB: usize = 1024 * 1024;

/// The limits an ordinary call runs under: what a tick would give it.
const ORDINARY: Limits = Limits {
    time_ms: Some(1000),
    memory: Some(32 * MIB),
    steps: Some(1_000_000_000),
};

/// The limits of M6.
const HOSTILE: Limits = Limits {
    time_ms: Some(5),
    memory: Some(32 * MIB),
    steps: None,
};

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort_unstable();
    times.get(times.len() / 2).copied().unwrap_or_default()
}

fn micros(time: Duration) -> f64 {
    time.as_secs_f64() * 1e6
}

/// Resident memory of the process.
fn resident() -> usize {
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|text| text.split_whitespace().nth(1)?.parse::<usize>().ok())
        .map_or(0, |pages| pages * 4096)
}

/// The time of one call: the median of seven batches.
fn per_call(
    runtime: &dyn Runtime,
    source: &str,
    call: Call,
    batch: u32,
) -> anyhow::Result<Duration> {
    let mut instance = runtime.start(source, ORDINARY)?;
    let mut times = Vec::new();
    for _ in 0..7 {
        let start = Instant::now();
        for _ in 0..batch {
            instance.call(call).map_err(|e| anyhow::anyhow!(e))?;
        }
        times.push(start.elapsed() / batch);
    }
    Ok(median(times))
}

fn rows() -> [(&'static str, &'static str, Call, u32); 5] {
    let broken = |block| Call::Broken {
        player: 1,
        x: 5,
        block,
    };
    [
        ("block broken, no command", hooks::HOOKS, broken(1), 20_000),
        (
            "block broken, one item given",
            hooks::HOOKS,
            broken(4),
            20_000,
        ),
        (
            "block used, six host calls",
            hooks::HOOKS,
            Call::Used { player: 1, x: 5 },
            20_000,
        ),
        (
            "screen opened, 16 values",
            hooks::HOOKS,
            Call::Opened {
                player: 1,
                screen: 2,
            },
            5_000,
        ),
        ("10,000-turn loop (extra)", hooks::COMPUTE, broken(1), 500),
    ]
}

fn calls(a: &Wasm, b: &Native) -> anyhow::Result<()> {
    println!("\n## M2: one call (µs, median)\n\n| Hook | (a) | (b) |\n|---|---|---|");
    for (name, source, call, batch) in rows() {
        let wasm = per_call(a, source, call, batch)?;
        let native = per_call(b, source, call, batch)?;
        println!("| {name} | {:.2} | {:.2} |", micros(wasm), micros(native));
    }
    Ok(())
}

fn ticks(a: &Wasm, b: &Native) -> anyhow::Result<()> {
    println!("\n## M3: the hooks of a tick (ms, over 600 ticks)\n");
    println!("| Calls a tick | Choice | median | p99 | worst |\n|---|---|---|---|---|");
    for count in [167_u64, 667] {
        for (name, runtime) in [("(a)", a as &dyn Runtime), ("(b)", b as &dyn Runtime)] {
            let mut instance = runtime.start(hooks::HOOKS, ORDINARY)?;
            let mut times = Vec::new();
            for tick in 0..600 {
                let start = Instant::now();
                for index in 0..count {
                    instance
                        .call(Call::sample(tick * count + index))
                        .map_err(|e| anyhow::anyhow!(e))?;
                }
                times.push(start.elapsed());
            }
            times.sort_unstable();
            let at = |share: usize| micros(times[(times.len() - 1) * share / 100]) / 1000.0;
            println!(
                "| {count} | {name} | {:.3} | {:.3} | {:.3} |",
                at(50),
                at(99),
                at(100)
            );
        }
    }
    Ok(())
}

fn meters(bytes: &[u8]) -> anyhow::Result<()> {
    println!("\n## M4: (a) by meter (µs a call, median)\n");
    println!("| Hook | none | fuel | epoch | both |\n|---|---|---|---|---|");
    let meters = [
        Meter {
            fuel: false,
            epoch: false,
        },
        Meter {
            fuel: true,
            epoch: false,
        },
        Meter {
            fuel: false,
            epoch: true,
        },
        BOTH,
    ];
    let runtimes = meters
        .into_iter()
        .map(|meter| Wasm::new(bytes, meter))
        .collect::<anyhow::Result<Vec<_>>>()?;
    for (name, source, call, batch) in rows() {
        print!("| {name} |");
        for runtime in &runtimes {
            print!(" {:.2} |", micros(per_call(runtime, source, call, batch)?));
        }
        println!();
    }
    Ok(())
}

fn memory(bytes: &[u8], b: &Native) -> anyhow::Result<()> {
    println!("\n## M5: memory and start-up\n");
    let start = Instant::now();
    let a = Wasm::new(bytes, BOTH)?;
    println!(
        "(a) compiling the component once: {:.0} ms\n",
        micros(start.elapsed()) / 1000.0
    );
    println!(
        "| Mods | Choice | start-up of the new ones (ms) | own each (KiB) | resident each (KiB) |"
    );
    println!("|---|---|---|---|---|");
    // (b) first: it takes its memory from the heap, which would hide it if (a) had freed some.
    for (name, runtime) in [("(b)", b as &dyn Runtime), ("(a)", &a as &dyn Runtime)] {
        let before = resident();
        // Kept and grown, so that no count reuses what an earlier one freed.
        let mut mods = Vec::new();
        for count in [1_usize, 20, 50] {
            let start = Instant::now();
            while mods.len() < count {
                let mut instance = runtime.start(hooks::HOOKS, ORDINARY)?;
                instance
                    .call(Call::sample(0))
                    .map_err(|e| anyhow::anyhow!(e))?;
                mods.push(instance);
            }
            let took = start.elapsed();
            let own = mods.iter().map(|m| m.memory()).sum::<usize>() / count;
            let shared = resident().saturating_sub(before) / count;
            println!(
                "| {count} | {name} | {:.2} | {} | {} |",
                micros(took) / 1000.0,
                own / 1024,
                shared / 1024
            );
        }
    }
    Ok(())
}

fn hostile(a: &Wasm, b: &Native) {
    println!("\n## M6: hostile scripts (32 MiB)\n");
    println!("| Script | limit (ms) | Choice | after (ms) | how it ended | host answers after |");
    println!("|---|---|---|---|---|---|");
    // Those that fill the memory run a second time with time enough to reach its limit.
    let scripts = hooks::HOSTILE.into_iter().map(|script| (script, 5)).chain(
        hooks::HOSTILE
            .into_iter()
            .filter(|(name, _)| hooks::FILLING.contains(name))
            .map(|script| (script, 1000)),
    );
    for ((name, body), time_ms) in scripts {
        let limits = Limits {
            time_ms: Some(time_ms),
            ..HOSTILE
        };
        for (choice, runtime) in [("(a)", a as &dyn Runtime), ("(b)", b as &dyn Runtime)] {
            let outcome = runtime
                .start(&hooks::hostile(body), limits)
                .map(|mut instance| {
                    let start = Instant::now();
                    let ended = instance.call(Call::sample(0));
                    (start.elapsed(), ended)
                });
            let alive = runtime
                .start(hooks::HOOKS, ORDINARY)
                .is_ok_and(|mut instance| instance.call(Call::sample(0)).is_ok());
            match outcome {
                Ok((took, ended)) => {
                    let ended = match ended {
                        Ok(count) => format!("returned {count}"),
                        Err(error) => error.lines().next().unwrap_or_default().replace('|', "/"),
                    };
                    println!(
                        "| {name} | {time_ms} | {choice} | {:.1} | {ended} | {alive} |",
                        micros(took) / 1000.0
                    );
                }
                Err(error) => println!(
                    "| {name} | {time_ms} | {choice} | - | not loaded: {error} | {alive} |"
                ),
            }
        }
    }
}

fn same_point(a: &Wasm, b: &Native) -> anyhow::Result<()> {
    println!("\n## M7: stopped at the same point (host calls before the stop, twice)\n");
    println!("| Choice | budget | first | second |\n|---|---|---|---|");
    for (name, runtime, steps) in [
        ("(a) fuel", a as &dyn Runtime, 10_000_000_u64),
        ("(b) interrupts", b as &dyn Runtime, 10_000),
    ] {
        let limits = Limits {
            time_ms: None,
            steps: Some(steps),
            ..ORDINARY
        };
        let reached = || -> anyhow::Result<u64> {
            let mut instance = runtime.start(hooks::COUNTING, limits)?;
            let ended = instance.call(Call::sample(0));
            anyhow::ensure!(ended.is_err(), "the endless script ended by itself");
            Ok(instance.blocks_read())
        };
        println!("| {name} | {steps} | {} | {} |", reached()?, reached()?);
    }
    Ok(())
}

fn reload(a: &Wasm, b: &Native) -> anyhow::Result<()> {
    let source = hooks::large(2000);
    println!(
        "\n## M8: loading a mod of {} KiB again (ms, median of 20)\n",
        source.len() / 1024
    );
    println!("| Choice | ms |\n|---|---|");
    for (name, runtime) in [("(a)", a as &dyn Runtime), ("(b)", b as &dyn Runtime)] {
        let mut times = Vec::new();
        for _ in 0..20 {
            let start = Instant::now();
            let instance = runtime.start(&source, ORDINARY)?;
            times.push(start.elapsed());
            drop(instance);
        }
        println!("| {name} | {:.2} |", micros(median(times)) / 1000.0);
    }
    Ok(())
}

pub fn report(path: &str) -> anyhow::Result<()> {
    let bytes = std::fs::read(path)?;
    let a = Wasm::new(&bytes, BOTH)?;
    let b = Native {
        clock: hooks::clock(),
    };
    println!("component: {} bytes", bytes.len());
    println!("imports: {}", a.imports().join(", "));
    // Memory first: what runs before it would be reused and hide its cost.
    memory(&bytes, &b)?;
    calls(&a, &b)?;
    ticks(&a, &b)?;
    meters(&bytes)?;
    same_point(&a, &b)?;
    reload(&a, &b)?;
    hostile(&a, &b);
    Ok(())
}
