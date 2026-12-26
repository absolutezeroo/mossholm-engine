# Scripting, step S0: choosing how Luau runs

Status: **approved by the owner on 2026-12-26**; measured on Linux the same day (see Results).
Neither choice passed the tick budget on the measured mix; the owner chose (a) the same day, with
screens budgeted apart (ADR 0050, amendment of 2026-12-26).

ADR 0050 decides the language (Luau), the contract (WIT, "events in, validated commands out")
and the budgets. It leaves one choice to a measured spike, S0:

- **(a)** the Luau VM compiled to Wasm, run by wasmtime (preferred: two walls);
- **(b)** native Luau through `mlua`.

S0 builds nothing into the server: no API, no mod loading, no protocol change.

## Since the research of 2026-12-22

Checked on 2026-12-26: wasmtime 52.0.1, its long-term line 48.0.12 (no advisory published
after 2026-12-17); mlua 0.12.3 with Luau 748 (`luau0-src` 0.24.1), Luau itself at 0.751;
wit-bindgen 0.64.1.

**One risk the ADR did not see.** Luau reports its errors with C++ exceptions. Compiled to
Wasm, they need the Wasm exception-handling proposal, both in the C++ toolchain (`wasi-sdk`)
and in wasmtime (third-party reports, not verified:
[rune#911](https://github.com/anomalyco/rune/issues/911),
[anubis#300](https://github.com/forrestthewoods/anubis/issues/300); the `setjmp` path is
lowered to the same proposal, [hermes#3](https://github.com/rust-hermes/hermes/issues/3)).
ADR 0050 says to disable that proposal, and one 2026 fuel-accounting bypass was in it
(CVE-2026-115390, fixed). So the first thing S0 does is find out which proposals (a) needs. If
it needs exceptions, the owner chooses before the rest goes on: allow that one proposal (the
epoch backstop covers a new accounting bug), or drop (a) and measure (b) alone.

## Where the spike lives

`spikes/scripting/`, a Cargo workspace of its own, listed in the root `exclude` as `fuzz` is:
no ordinary build, test or CI run compiles wasmtime. Its dependencies are pinned to exact
versions and checked with `cargo deny --manifest-path`. It was deleted with S2 (2026-12-26):
its sources are in git, at commit `1bc631d8`.

## The hooks measured

Three, shaped on what the game already does, each a Luau script:

| Hook | Reads | Returns |
|---|---|---|
| a block was broken | the event | no command, or one item given |
| a block was used | six neighbours, through host calls | a block set |
| a screen was opened | the event | sixteen named values |

The third is what fills a mod's screen (S6). Emotes later need the same shape as the first
(an emote asked: allowed or not).

## Measurements

| # | What | Compared |
|---|---|---|
| M1 | Does (a) build and run at all, and with which Wasm proposals | gate |
| M2 | One call: each hook | mlua; wasmtime component with the real event and `list<command>` |
| M3 | A tick's hooks at 5,000 and 20,000 calls a second (167 and 667 a tick at 30 Hz) | (a), (b) |
| M4 | Fuel against epochs against nothing, wasmtime 48.0.12 | (a) |
| M5 | Memory and start-up with 1, 20 and 50 mods | (a), (b) |
| M6 | Hostile scripts: endless loop, memory bomb, one very long built-in call (a pathological `string.find`), recursion, huge results | (a), (b): each stopped, the host alive |
| M7 | The same script stops at the same point twice | (a), (b); on Linux now, Windows when a Windows machine is there |
| M8 | Reload: loading a large mod again between two ticks | (a), (b) |
| M9 | Build time and binary size added to the server | (a), (b) |

**One change to ADR 0050, to approve.** Its "Confirmation" asks for the hook load inside
`cargo xtask load-test`, which needs hooks inside the server: that is S3's. S0 replays the hook
rate in its own harness instead (M3), and S3 repeats it in the load test.

## What passes (proposed, to settle before measuring)

- All the hooks of a tick at 20,000 calls a second cost at most **2 ms** of the 33 ms tick.
- A mod at rest takes at most **4 MiB**.
- Every hostile script of M6 is stopped within the tick, with the host unharmed.

(a) is chosen if it passes (and M1 is settled). Otherwise (b) if it passes. If neither does,
the numbers go back to the owner: nothing is chosen by default.

## Commits

1. M1: Luau built to Wasm, running a script.
2. The harness and the three hooks, with (b).
3. (a) as a component, then M4.
4. The hostile scripts (M6, M7).
5. The results in this file, ADR 0050 amended (Proposed until the owner accepts).

Numbers that must be watched afterwards join `perf/budgets.json` at S2, with the code.

## What it needs

- A download of the WebAssembly C++ toolchain (`wasi-sdk`) into `target/tools/`.
- Compiling and running the spike, when no other session compiles.

## After S0

S1 (one Rust description of the API, generating the WIT package, the Luau definition file and
the reference), S2 (the runtime and its limits), S3 (commands judged by the server, mod state
saved), then C5 (the server sends looks and textures to players) and S6 (scripts fill screens
and receive their clicks). Emotes are added to S1's list: which emotes a player is offered,
and when one plays; the wheel then gets its list from the server, a protocol change.

## Results

### M1, 2026-12-26 (Linux x86-64, wasi-sdk 35, wasmtime 48.0.12, Luau 748)

The Luau VM and compiler build into a Wasm guest of 2.2 MB, which runs a script under wasmtime.

- **The exception-handling proposal is required.** With it off, wasmtime refuses the module.
  `LUA_USE_LONGJMP` changes nothing: `setjmp`/`longjmp` is lowered to the same proposal. There
  is no way around it short of patching Luau.
- wasmtime needs its `gc` feature for it, and the collector matters: ten million errors caught
  peak the process at 64 MB with the reference-counting one (`gc-drc`), at 307 MB with the null
  one, which never frees. So `gc-drc`.
- One error raised and caught costs about 1.2 µs.
- The guest imports nine WASI functions. It runs with three of them answered by the host (a
  clock that never moves, an empty environment) and the rest trapping: no real WASI. Luau seeds
  `math.random` from the clock, so a fixed clock also makes it reproducible.

**The choice this opened** (ADR 0050 disables the proposal): the owner allowed exceptions on
2026-12-26 for the measurements, not yet for the server. That is taken with the ADR's amendment.

### M2 to M9, 2026-12-26 (same machine, 16 threads, rustc 1.100.1)

(a) is a component (`wit/hooks.wit`) under wasmtime with fuel and epochs, (b) is native Luau
through mlua with an interrupt on the same 1 ms clock and a memory limit. Two runs with no build
beside them agree within about 10 %; the figures are the first run's.

**M2, one call** (µs, median):

| Hook | (a) | (b) |
|---|---|---|
| block broken, no command | 1.3 | 2.5 |
| block broken, one item given | 2.1 | 3.6 |
| block used, six host calls | 3.7 | 4.3 |
| screen opened, 16 values | 12.4 | 11.8 |
| a loop of 10,000 turns (added: the interpreter alone) | 209 | 213 |

**M3, the hooks of a tick** (ms, 600 ticks, the three hooks in turn):

| Calls a tick | (a) median / p99 / worst | (b) median / p99 / worst |
|---|---|---|
| 167 (5,000 a second) | 1.0 / 1.5 / 1.9 | 1.0 / 1.6 / 1.8 |
| 667 (20,000 a second) | **3.7** / 4.5 / 6.5 | **4.1** / 5.2 / 7.4 |

**M4, (a) by meter** (µs a call): fuel costs 25 to 40 %, the epoch 5 to 25 %.

| Hook | none | fuel | epoch | both |
|---|---|---|---|---|
| block broken, no command | 0.95 | 1.28 | 1.08 | 1.52 |
| block used, six host calls | 2.8 | 3.5 | 3.1 | 3.7 |
| screen opened, 16 values | 7.4 | 10.3 | 9.1 | 11.0 |
| loop of 10,000 turns | 137 | 186 | 147 | 194 |

**M5, memory and start-up.** One mod takes 640 KiB of linear memory in (a) (316 KiB resident)
and 554 KiB in (b) by Luau's own count; the resident size of (b) could not be isolated. 50 mods
start in 11 ms (a) and 6 ms (b). (a) also compiles the component once, 1.6 s.

**M6, hostile scripts** (5 ms, 32 MiB). Both stop all of them and answer the next call: endless
loop, loop catching its errors, memory bomb, one very long `string.find`, huge result (4.3 to
6.5 ms), endless recursion (1 ms). With 1 s instead, the memory bomb ends on the memory limit in
24 ms (a) and 10 ms (b). The 1 ms difference around 5 ms is how the harness compares the clock.

**M7, same stopping point.** (a) with fuel: 10,804 host calls both times. (b) with a count of
interrupts: 5,000 both times. Windows is not measured.

**M8, loading a mod of 184 KiB again**: 42 to 46 ms (a), 12 ms (b). (a) is longer than a tick
(33 ms), so a reload has to happen off the tick.

**M9, what each adds** (stripped binary; seconds of one core to build): (b) 1.8 MB and 65 s.
(a) 13 MB, plus the 2.2 MB guest, and at least 150 s (some of its crates were already built).

### Against what passes

- **Tick budget: neither passes** (2 ms at 667 calls a tick). The mix opens a screen every third
  call, about 6,700 a second, far above what a game does. Computed from M2, not measured: with the
  two block hooks only, 667 calls cost about 1.7 ms (a) and 2.4 ms (b).
- Memory: both pass (under 1 MiB a mod, against 4).
- Hostile scripts: both pass.

By the rule above the numbers go back to the owner and nothing is chosen. Recommended: (a), with
the budget counted on block hooks and screens budgeted apart. It has two walls, is as fast or
faster, and passes the rest; it costs a larger server, a longer build, a reload off the tick and
the exception proposal.

To settle at S2 whichever is chosen: the guest of (a) asks for 16 WASI interfaces through its C
library, which the harness stubs or traps; the server's guest should not need them.

## S1: the description of the API

Written 2026-12-26 in `game_content::script_api` (`src/script_api/description.rs` says what a
script sees; `cargo xtask script-api` writes `wit/mossholm.wit` and `docs/script-api/`).
Version 0.1.0. Nothing runs yet: S2 loads scripts, S3 judges their commands.

What 0.1 holds, chosen among what the server already does:

| Module | Events | Reads | Commands |
|---|---|---|---|
| `blocks` | broken, placed, used | get | set |
| `players` | joined, left | position, held | |
| `items` | | | give |
| `particles` | | | emit |
| `emotes` (experimental) | asked | | play, offer |

Cases settled, each also in `script_api::RULES` where a modder must know it: an event comes after
the fact; commands run after the handler, in order, a refused one leaving the others; a change a
script made raises no event; a read sees the present; a busy server runs a handler later, in
order; several scripts each hear an event, in pack order; a player who left can still be named in
a late event, and a command naming them is refused; giving more than fits gives what fits.

The opt-in of experimental modules is `script_api::refusals`; the `server.ron` setting comes
with S3, when a pack can declare a script.

Not in 0.1, each to decide before it is added:

- **Refusing an action** (protected areas need it): a hook before the edit, in the tick, which a
  busy server cannot defer. The first one to decide.
- **A message to a player**: no message of the protocol carries free text to a player.
- **Time passing** (timers, a hook each tick), bounded by ADR 0029.
- **Commands a mod adds** (`/home`).
- **The mod's saved state** (S3) and **screens** (S6).
- Who is online, a player's name, what an inventory or a container holds, moving a player, the
  hour and the weather, sounds.

## S2: the runtime and its limits

Built in `crates/game_script` (ADR 0050, amendment "step S2"). The server does not load scripts
yet: S3 wires it, with the packs' declaration of a script and the `server.ron` settings (the
limits below, the experimental modules allowed).

What a script may spend (`game_script::Limits`):

| Limit | Default | Past it |
|---|---|---|
| Memory of a script | 16 MiB | the script is stopped |
| Steps to load | 200 million | it does not load |
| Steps for one event | 2 million | the script is stopped |
| Steps a tick starts events in | 10 million | the rest waits, in order |
| Time of one call (backstop, clock time) | 250 ms (2.5 s to load) | the script is stopped |
| Questions about the world, per event | 256 | the script is stopped |
| Commands per event | 64 | the script is stopped |
| Bytes of one answer | 64 KiB | the script is stopped |
| Events waiting, per script | 4096 | its newest are dropped and counted |
| `print` | 16 lines an event, 1024 bytes each | ignored |

The event's own limit does not shrink when the tick is busy: a script never fails because of
another. A stopped script stays stopped until a reload; the others go on.

The cases, each a test of `src/tests.rs`: endless loop, loop catching its errors, one very long
library call, memory bomb, deep recursion (Lua's and the C side's), endless questions, huge
answer, flood of `print`, values out of bounds (positions, names, counts, lists), `error` of
something that is not a message, the sandbox (no `io`, `os`, `require`, `load`; libraries and
modules read-only), the world touched while loading, an experimental module not allowed, a busy
tick, a full queue, one script failing beside another.

**Measured** (2026-12-26, i7-10700, Linux): an event whose handler gives an item costs 2.3 us,
so the 667 calls of a tick at 20,000 a second cost about 1.5 ms, under the 2 ms; a small script
loads in 0.2 ms; the guest compiles once in 1.9 s. Watched in `perf/budgets.json`
(`script-hundred-hooks`, `script-load`). Screen hooks have no budget before S6, which makes
them.

What reaches the log is text on one line: a byte that is not becomes `?`, a control character a
space. The host checks the bounds itself (names, commands, lines), whatever the guest does. The
guest has 1 MiB of stack.

Not covered yet:

- A limit on the log across events (S3).
- The same stopping point on Windows, screen hooks (S6).

Each script has its own queue and an equal share of the tick's steps: those within their share
run first, in the order things happened, and what is left goes to those that spent the least.

The guest is built by `cargo xtask script-guest` (`tools/script_guest`): wasi-sdk 35 compiles
Luau and `guest/`, and the component asks its host for no WASI interface (the C library's system
calls are answered inside it, `guest/no_wasi.c`).

## Step S3a: the server runs the packs' scripts

A pack's `scripts/<stem>.luau` is the script `pack:stem`. The scripts run on the server, in pack
load order then by name. They are read by the server alone: not hashed, never sent. A tick's
events are heard between the players' edits and what follows from them, so that what a script
changes is journaled, sent and settled with the rest of the frame.

### What may go wrong, and what then

Content and start-up:

- A file of `scripts/` that is not `[a-z0-9_]+.luau`, is larger than 64 KiB, or a set of packs
  with more than 64 scripts: the content does not load, as any pack error.
- A script that does not compile, fails or takes too long as it loads, or asks for a module the
  server does not offer: logged, left out; the server starts with the others.
- No pack has a script: the runtime is not compiled and nothing runs.
- The runtime itself does not load: logged, the server starts without scripts.

Events:

- A refused edit raises nothing. A change a script made raises nothing.
- A player who joins and leaves in one tick: both events, in that order.
- A handler that names a player who left since: the command is refused.
- The `emotes` module is experimental and not offered by this step: a script that uses it does
  not load.
- While the server stops, no script runs.

Commands, each judged alone (one refused is logged, the others run):

- `blocks.set`: refused for an unknown name, a cell past the world's edge or not loaded, a cell
  that holds two blocks, a block of several cells, a block that would not stand there, one that
  would close on a player, a world that is not saving, or no room among the modified chunks.
  Setting what is already there does nothing.
- `items.give`: refused for an unknown item, a player who left, a full inventory, a world that
  is not saving. What fits of the count is given.
- `particles.emit`: refused for a name that is no effect name, a cell past the world's edge, or
  past the tick's particle cap. An effect no pack declares is shown by no client.
- More commands in a tick than `script_commands_per_tick`: the rest are refused, counted.

Reads: `blocks.get` of an unloaded cell, `players.position` and `players.held` of a player who
left give nothing. `blocks.get` of a cell that holds two blocks gives the first.
`players.held` is the item of the player's selected slot, as the server's inventory has it.

Logs: a script's lines are logged at most `script_log_lines_per_tick` a tick; a stopped script
is warned of once; refusals (logged one by one at debug), events dropped and lines left out are
counted and warned of once every `script_warn_interval_ticks`. A name a script sends is quoted
and escaped.

### Left for later

The persisted state of a mod, emotes, a way to refuse an action.
