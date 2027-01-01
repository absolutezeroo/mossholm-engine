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
| `sounds` | | | play |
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
  busy server cannot defer. Built later: "Refusing an action" below.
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
| Memory of a script | 16 MiB | the event is lost, and the instance most often |
| Steps to load | 200 million | it does not load |
| Steps for one event | 3 million | the instance is lost |
| Steps a tick starts events in | 10 million | the rest waits, in order |
| Time of one call (backstop, clock time) | 250 ms (2.5 s to load) | the instance is lost |
| Questions about the world, per event | 256 | an error of the script |
| Commands per event | 64 | an error of the script |
| Commands of a pack, per tick | 512, one that moves many stacks counting for 16 | its next events wait |
| Commands of all packs, per tick | 1024 | the next events wait |
| Bytes of one answer | 64 KiB | the instance is lost |
| Failures, but for its own errors as it decides | in 10 different seconds of the last 60 | the script is stopped |
| Events waiting, per script | 4096 | its newest are dropped and counted |
| `print` | 16 lines an event, 1024 bytes each | ignored |

The event's own limit does not shrink when the tick is busy: a script never fails because of
another.

**What a failure costs** (ADR 0104, [`script-faults.md`](script-faults.md)). An error of the script loses the event: what
it asked and kept is taken back, and the next event is heard, with the script's local variables. A lost instance is loaded
again a second later, off the tick, its local variables gone; what waited, its timers and what its pack keeps are still
there. A script that decides is stopped at once instead: what it protects may rest on what is lost. A stopped script stays
stopped until a reload, and refuses all it decides; who may run `/scripts` is told. The others go on.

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
- The `emotes` module is experimental: a script that uses it loads only where
  `script_experimental` is on.
- While the server stops, no script runs.

Commands, each judged alone (one refused is logged, the others run):

- `blocks.set`: refused for an unknown name, a cell past the world's edge or not loaded, a cell
  that holds two blocks, a block of several cells (but for another state of its own, which changes it
  whole), a block that would not stand there, one that
  would close on a player, a world that is not saving, or no room among the modified chunks.
  Setting what is already there does nothing. With `was`, also refused where the cell holds
  anything else, which the refusal names.
- `items.give`: refused for an unknown item, a player who left, a full inventory, a world that
  is not saving. What fits of the count is given.
- `particles.emit`: refused for a name that is no effect name, a cell past the world's edge, or
  past the tick's particle cap. An effect no pack declares is shown by no client.
- No command is refused for how many there are in a tick. An event starts only while its pack asked for less than
  `script_pack_commands_per_tick`, and all of them for less than `script_commands_per_tick`; it is then made whole, and
  what is past them is paid by the next ticks first (ADR 0104). A pack that had no turn in a tick has the first of the
  next. Asked as an action is decided, they are counted apart, those about creatures and those about stacks picked up each
  apart again, with the same two bounds, past which the action is refused; asked from `items.on_block_gives` or `items.on_creature_gives`, apart
  again, past which the script is not asked and the block or the creature gives what the others say. There, a pack under an equal share is never closed by what the others asked.
- A timer whose handler fails is heard again after a second, then after twice as long each time, a minute at most.

Reads: `blocks.get` of an unloaded cell, `players.position` and `players.held` of a player who
left give nothing. `blocks.get` of a cell that holds two blocks gives the first.
`blocks.get_box` answers a box whole, "Many cells at once" below.
`players.held` is the item of the player's selected slot, as the server's inventory has it.

Logs: a script's lines are logged at most `script_log_lines_per_tick` a tick; a stopped script
is warned of once; refusals (logged one by one at debug), events dropped and lines left out are
counted and warned of once every `script_warn_interval_ticks`. A name a script sends is quoted
and escaped.

### Left for later

The persisted state of a mod (step S3b), a way to refuse an action.

## Step S3b: what a mod keeps

`storage.get(key)` and `storage.set(key, value)`, saved with the world. One store a pack, shared
by its scripts and seen by no other: the server takes the pack from the script's name, a script
cannot name another. A value is a number, a string, a boolean or a table of them; the guest
writes it as bytes, which the server keeps without reading them. The first byte is the format:
a saved world outlives the code that wrote it.

Unlike a command, a change is made at once, so that a handler reads what it just kept and two
events of one tick count twice. It stays only if every handler of the event ends well: an error,
a timeout or a command past its bounds takes all of it back.

What changed in a tick is saved in that tick's batch, with the blocks and items of the same
events: after a crash, a flag "already given" and the item given are both there or both gone.
All of it is read at start-up; nothing is read from the database while the world runs.

### What may go wrong, and what then

- A value that is none of the kinds (a function, a buffer), a table filed under something else
  than strings and numbers, more than 16 tables inside one another (a table that holds itself
  included), more than 16 KiB once written: an error in the handler, before anything is kept.
- A key that is not 1 to 256 bytes of text: an error.
- `set(key)` with no value: an error, `nil` being how a key is forgotten.
- Storage used as the script loads: an error, as any read of the world.
- No room (`script_storage_kib`, `script_storage_keys`) or too much set in the tick
  (`script_storage_tick_kib`): `set` answers `false`, nothing changes. A pack past a bound that
  was lowered keeps what it has and may only shrink.
- A command of the same handler that the server refuses: what was kept stays, the script is not
  told (a way to tell it is left for later).
- A stored value that is damaged: an error in the handler that reads it. A row past the bounds
  of the database: the world does not open (`DbError::Corrupt`).
- A pack removed from the world's content: its values stay in the database and come back with
  it. A pack renamed is another pack.
- The saves have halted: a change lives in memory and is lost with the run, as the blocks are.
- Every call counts among `script_reads`.

### Left for later

Nothing of this step: `storage.keys` lists a pack's keys and `server.on_refused` tells a script
its command was refused; `/scripts storage` and `/scripts clear` below are the operator's side.

### What an operator sees and clears

**Written 2026-12-30, not built nor run yet.** `/scripts storage` says how much the packs keep,
`/scripts storage <pack>` how much one does, its first keys in the server's log;
`/scripts clear <pack>` forgets every key its scripts set. Capability `mossholm.scripts`.

| Case | What happens |
|---|---|
| A pack that keeps nothing, or no pack of that name | said so |
| A pack taken out of the world's content | listed and cleared as the others: its values are still there |
| `clear` with no pack | refused: nothing is cleared all at once |
| The version of the pack's data | kept: no `on_upgrade` follows a clear |
| Its timers, the data on stacks, blocks and creatures | not touched |
| A script that holds a copy and writes it again | it is kept again: reload the scripts first when that matters |
| Public keys | the other scripts read nothing from then on |
| Saved | with the next tick's batch; while the world does not save, forgotten for this run only |

## The rest of the engine

The owner asked on 2026-12-26 for a script engine as complete as possible. In order; each step
is one or a few commits, tested before the next.

### S3c: what a script can already ask of the world, completed

No protocol change. Written 2026-12-26.

What the handlers of one event ask is made before any other event runs, so that a shop cannot
be paid once for two prizes by two presses of the same tick. A handler's own reads still do
not see its own commands.

- `items.count(player, item) -> number`, `items.take(player, item, count)`: `take` is a command,
  all of the count or nothing (a recipe half paid is a loss), judged by the item system.
- `players.all() -> {Player}`: who is in the world now, at most `MAX_PLAYERS`.
- `time.now() -> number`: the world's clock in seconds (ADR 0052), never the machine's.
- A command the server refuses raises `server.on_refused` for the script that asked, with what
  was asked and why, so that a mod can give back what it took. A refusal of a command asked
  from `on_refused` raises none (no loop).

Cases: taking from a player who left, more than held, stacks spread over slots, a tool with
wear (the least worn last), an unknown item (refused), `take` then `give` in one handler with
an inventory that is full only between the two (made in the order asked).

### S3d: timers

Written 2026-12-26, not yet built or tested.

`timers.start(name, seconds, value?)`, `timers.stop(name)`, `timers.left(name) -> number?`,
`timers.on_fired(handler)` with `event.name` and `event.value`. A timer belongs to the script
that starts it. One a name: starting again replaces it. Its value is at most 1 KiB. Saved with the world, in the tick's
batch, counted in the world's clock: it does not run while the server is down.

Cases: a timer due at once (fires at the next tick, never inside the handler that starts it);
stopped or restarted between its queueing and its run (not heard); a script that no longer
listens, or a pack removed (kept in the database); a handler that fails (the timer is undone
with the rest and fires again after a reload); more timers than `script_timers` a script
(`start` answers `false`); thousands due in one tick (run within the budget, the rest wait,
none lost); a crash between firing and the commit (fires again). Cost: the due ones only,
from an ordered index, never a walk over every timer (INV-30).

### S3e: protected areas

Written 2026-12-26, not yet built or tested.

`areas.protect(name, first, second, allowed, usable, harmless)` and `areas.release(name)`. Inside
the box only the listed players break or place; `usable` leaves doors and levers to anyone;
`harmless` keeps every harm but a command's from whoever stands in it. The server
keeps and applies the areas, not the script: **the owner decided (2026-12-26) that a script that
fails opens nothing**, and data does that without asking any script at each edit. A refusal is
the one a missing right gives, which the client's prediction already undoes. Saved with the
world (kind 2), enforced as long as the pack is there, whether its scripts load or not.

Cases: two packs cover one cell (both must let it); a name already there (replaced); more than
`script_areas` a pack; more than 64 players (refused to the script); a damaged saved area (left
out, with an error); a player with no number (kept out).

Not covered: the decision is by the one cell an edit changes (a block of two cells placed just
under an area reaches into it); what the world does on its own (falls, flows, pushes, a
collapse from outside) and what a script sets; no exception for operators.

A handler deciding each edit (the first plan) is left out until a need that lists cannot meet.

### S3f: talking with players

Written 2026-12-26, not yet built or tested. Protocol 42 (`WorldToClient::Notice`).

- `players.tell(player, text, seconds?)`: a line over the game, 1 to 60 seconds, plain text of at
  most 256 bytes; 4 a player a tick. The client shows 4 at once.
- `commands.add(name)` as the script loads, then `commands.on_typed`: `/name args`, run by
  everyone, listed for completion, rate-limited as any command. The event says whether the
  player may run `/scripts` (`admin`), for a mod to keep some of its commands to those.

Cases: a name the engine or an earlier script has (left out, logged); a command of a script
that failed or listens to nothing (answered so); the operator console (no player: refused); a
reload (the commands are registered anew and told to every client); text with control
characters or too long (refused to the script).

Not there: a chat (lines are told, not kept), a capability a command that `server.ron` could
give to a role, and translations of a mod's lines.

### S3g: moving players

Written 2026-12-26, not yet built or tested.

`players.teleport(player, pos)`: the server puts the player's feet in the middle of the cell
and places it as one who joins: it waits for the world there, lifts the player out of blocks,
and sends it to the spawn point when there is no room. The client's prediction follows as for a
correction. One who leaves before being placed is kept where it was sent. Not a cheat: the world's owner asked for it by installing the pack. Cases: into
blocks, past the world's edge (refused), far from anything loaded, a player flying, one who
left (refused).

### S4: `script(id, params)` on blocks

Written 2026-12-26, not yet built or tested.

- A block's file says `script(id: "pack:name", params: ..)`; that script reads the params with
  `blocks.params(block)`, nothing for another block or another script. Every script still hears
  every block event: one script serves many blocks by asking which one it was.
- `interact(action: use)`: a block that answers to a right click and stays as it is, so that a
  mod's block can open a screen. It names no property and has no `revert`; a sneaking player
  places against it (`sneaking`, as any press).

Cases: a block without a script, or with another's (nothing); a script no pack has (said at
start); a `use` with a player inside the block (no obstruction, nothing is put there); a `use` in
a protected area (refused as any use); nothing is saved or broadcast for it.

Not there: params of a permutation (the root list's alone are read), a saved value per cell (a
block entity, roadmap B5), and a declared schema for params.

### S5: reload and profiler

Written 2026-12-26, not yet built or tested.

`/scripts reload` reads the loaded packs' `scripts/` again and builds a new runtime off the tick,
which then takes over between two runs: what the packs keep, their timers, the protected areas
and the screens stay, and what waits to be heard goes to the script of the same name. A script
that no longer loads is left out, its timers kept for the day it loads again. `/scripts profile`
gives the events and steps since last asked, each script's in the server's log. Both ask the
capability `mossholm.scripts` (admin).

Cases: a second reload while one is under way (refused); files that cannot be read (the old
scripts run on); a world started with no script (nothing to reload: restart once); a pack added
to the folder since the start (not seen: the world's packs are fixed). What a script keeps in a
local variable is lost, as at a restart.

### S6: screens

Written 2026-12-26, not yet built or tested. No protocol change: the messages existed.

`screens.open(player, screen)`, `screens.close(player, screen)`, `screens.set_number`,
`set_flag`, `set_text`, `set_item`, the read `screens.shown(player)`, and the events
`screens.on_pressed` and `screens.on_closed`. A screen is a pack's `screens/<name>.ron` with its
look; a script only says which opens and what its values are. A session keeps what its client
is to be told and one system sends it, so what a player's request and a script do to the same
screen keeps its order.

Cases: a screen that does not exist, or a value it has not, or of another kind, or past its
bounds (refused, told to `server.on_refused`); a value for a screen the player closed
(refused); a player who left; two mods opening in one tick (the last wins, the first is never
told); more than 128 messages for one player in a tick (refused); a screen with no look (the
client closes it, `on_closed` hears it); a screen closed before it was drawn (the client also
drops the one it replaced); a button pressed on a screen a script has just replaced (refused:
its session is old).

Not there: slots of a container of the screen's own (chests, furnaces: block entities, roadmap
B5).

### Sounds and emotes

Written 2026-12-26, not yet built or tested.

- `sounds.play(sound, at)`: as `particles.emit`, heard by those within 5 chunks, 16 a player a
  tick at most. The server reads no sound: a player whose packs lack it hears nothing.
- `emotes`, experimental: `server.ron`'s `script_experimental` allows it, off by default; a
  script that uses it elsewhere is left out. `cargo xtask mod-test` always allows it.
- `emotes.on_asked`: while a script that runs hears it, a player's request is only told to the
  scripts, once an emote's cooldown at most, and only for an emote a pack has; the server plays
  none by itself. With no such script left running, requests play as usual. Stopping an emote
  is always the player's.
- `emotes.play`: the emote's own rule holds (cooldown, not while mining, not while moving
  unless it goes on then).
- `emotes.offer`: at most 64 names a pack has. The player's wheel shows those alone, in that
  order, and the server refuses a request for another. Sent when the list changes, once a
  cooldown at most. It lasts until the player leaves or is offered another list, a reload of
  the scripts included: a mod offers it again in `players.on_joined`.

### Gauges, statuses and harms

Written 2026-12-26, not yet built or tested; API 0.4.0. The table of reads, commands and events is
in `docs/specs/gauges.md`, "With the scripts". Cases, each settled:

- **Units**: a script reads and writes a gauge in the units its file writes; the server holds
  thousandths. A number that is none, or past a million, is refused.
- **Refused**: an unknown gauge, status or harm, a player who left or is dead, a status that would
  not change, one taken that the player does not have, a harm of 0 or less.
- **Spared is not refused**: a harm resisted whole, or dealt to one whose mode is not `harmed`, takes nothing
  and says nothing.
- **Told**: what the engine does. What a script's command changes is not, so no handler is called
  back by what it asked; a death it causes is told, and so is a status that follows one it gave,
  once its time is over.
- **A player who enters dead** dies again in the engine and is not told as dying.
- **Entering** tells nothing: no `started` for the statuses it kept, no `reached` for a gauge full.
- **`reached`** says the lowest or highest value alone; marks within a gauge are not built.

### Containers

Written 2026-12-26, not yet built or tested; API 0.5.0. `containers.load`, `on_loaded`,
`count`, `space`, `items`, `give`, `take`, `deposit`, `withdraw`. Cases, each settled:

- **Read first**: a cell's stacks come from the world's database, so a script asks (`load`) and
  is told (`on_loaded`, a tick later at the soonest, that script alone). They stay until the
  chunk leaves memory; before, the reads give nothing and the commands are refused.
- **Whole or nothing**: `give`, `take`, `deposit`, `withdraw` move the whole count or none, so
  that nothing is lost on a full container. `items.give` to a player keeps giving what fits.
- **A move keeps the stack**: `deposit` and `withdraw` keep ids and wear, in the tick's batch
  (one transaction); `items.take` then `give` would make a worn tool new.
- **Slots**: those the block's screen counts; stacks past them are kept, not counted nor moved.
- **Refused**: no container there, a cell not loaded, an unknown item, fewer held, no room, a
  player who left or is dead, a world that can no longer be saved, more than 64 cells waited
  for, rows that cannot be read.
- **Players with it open** see the change; an action of theirs on the older state is refused.
- **An edit being decided** reads no container: every read gives nothing.
- **What a player does** is heard (`on_put`, `on_taken`): once an item and an action, whatever
  the number of stacks, on the tick after. A swap is heard taken then put; a sort or a move
  inside the container is not heard. Only what changed: an action partly done tells that part.
- **Nothing a script does** (`give`, `deposit`...) is heard, so that no script answers itself.
- **Refused** (`on_putting`, `on_taking`, `containers.refuse`): asked before, once a slot that
  would change, slots counted from 1; one refusal keeps the whole action, and the client is told
  its stacks again. A move within the container is a take and a put. A script that fails refuses,
  as for blocks. While deciding, `containers.count` and the others give nothing. Not asked: what
  scripts move, and breaking the block (`blocks.on_breaking`).

### Using what is in hand

`items.on_used`: the tool of a mod. Protocol 49, `ClientIntent::UseItem`. What comes first, at a
press of use: a block that answers it, then a block the item places, then what it consumes, and
only then this. Cases, each settled:

- Held down: told once, at the press.
- Faster than five a second: the latest waits its turn, those before it are forgotten.
- Aimed at nothing: told with no block. Out of reach, or in an area that keeps the player out:
  not told at all, as the script would act there.
- Dead, without the right to interact, or without the item (where items are paid for): not told.
- In a world where items are free, the server takes the client's word for which item it holds.
- The others see the hand move. Anything else (a sound, particles, the item wearing) is the
  script's to do; wear and spending are not built.
- A press with no script to hear it costs its message and nothing more.

### What is consumed

`items.on_consumed`: a player consumed an item. Heard once it is gone and what it does is done,
in a world where blocks are free too, where nothing leaves the inventory. No question before it:
what may be consumed is the pack's (`consumed`, its gauges).

### Signals

`blocks.on_signalled`: a signal changed a block that reads one and names a script in its
`script` component; that script alone hears it, a tick later. A wire changing strength is not
told: a mod puts a block of its own that reads where it wants to hear. Sending is `blocks.set` of
a state that gives a signal. A script so makes a clock of itself, at the pace of signals and
within their budgets.

### Many cells at once

`blocks.get_box(first, second)` (API 0.27.0) gives the blocks of every cell of a box in one list: a cube of 7 a side takes
11 questions of the 256 an event has, and took 343.

```lua
-- How many blocks there are within three cells.
local at = event.at
local box = blocks.get_box({ x = at.x - 3, y = at.y - 3, z = at.z - 3 }, { x = at.x + 3, y = at.y + 3, z = at.z + 3 })
local count = 0
for _, block in box do
    if block and block ~= "mossholm:air" then count += 1 end
end
```

| Case | What happens |
|---|---|
| The order | along x, then z, then y: in a box `w` wide along x and `d` along z, `1 + dx + dz * w + dy * w * d` |
| Corners the other way round | the same box |
| A cell not loaded, or past the world's edge | `false`: `nil` would leave a hole in the list, and air would be a lie |
| A cell of two blocks | the first, as `blocks.get` |
| More than 4096 cells, whatever the sides | an error of the script |
| More questions than are left, one for each 32 cells begun | an error of the script, which `pcall` catches |
| Names longer together than `script_answer_kib` | an error of the script |
| While an action is decided | answered as in an event |

### Structures

`blocks.on_matched`: the structure around a block that names a script came, or is there no more (`stands`); that
script alone hears it, a tick later, once the block shows it (`matches`, ADR 0094). `turns` and `mirrored` say how it
stands, so that a script that knows its own drawing finds the cells it cares for. Not yet built or tested; API 0.6.0.
A structure found whole as its chunk loads, and shown so already, is no news: `blocks.get` says it.

### What an event says of a block

Written 2026-12-27, not yet built or tested; API 0.6.0. `on_broken`, `on_placed`, `on_used` and
`on_signalled` say what the cell held (`was`), the block's first cell (`origin`, what to file a block
of several cells under), which of its cells `at` is (`part`), and the chunk's number after the change
(`revision`): another number later means the chunk changed, not that the block did.
`blocks.set(at, block, was)` is the proof, made only where `was` still is. `on_signalled` also says how
strong what comes is (`strength`) and whether it came (`came`).

`blocks.origin`, `blocks.revision` and `blocks.properties` answer the same of any cell or name.

### What a script reads of a player and of slots

`players.yaw`, `pitch`, `slot`, `items.all`, `items.slot`, `containers.slot`. Slots are counted
from 1; a number that names none, an empty slot, or a player who left reads nothing. A stack is
`{ item, count, wear }`, a copy. `yaw` and `pitch` are what the player's client last sent: a
rule may aim with them, never trust them for reach.

### The hour and the weather

Written 2026-12-26, not yet built or tested; API 0.5.0. `time.hour`, `time.day`, `time.set`,
`time.set_rate`, `time.on_part`; `weather.current`, `weather.left`, `weather.set`,
`weather.free`, `weather.on_changed`. Cases, each settled:

- **As the commands**: what `/time` and `/weather` do, saved with the tick. No mark of cheating: a
  mod's weather is its game's.
- **Forward only**: the number of the day never falls; what grows and `time.now` are untouched.
- **Refused**: an hour outside 0 to 24, a rate outside 0 to 100, a sky without a day or without
  weathers, a weather's name not whole or unknown, under a second or past a week, a world that
  can no longer be saved.
- **Told**: by time passing or by a command. Not as the server starts (the first look takes note),
  nor for what a script set; a spell of the same weather after another is no change. A sky that
  runs fast may pass a part between two looks: the one there is, is told.
- **Asked every tick**: a weather held for good asked again writes nothing, and `free` with
  nothing asked writes nothing. A script that alternates weathers fills the 256 remembered, then
  is refused, as `/weather set` is until old ones are forgotten; `/weather free` always works.
- **Several skies**: the world has one sky and one weather, the same everywhere.

### The mode of a player

Written 2026-12-27, neither built nor tested yet; API 0.13.0 (ADR 0099, [`modes.md`](modes.md)). `modes.of`, `modes.rule`,
`modes.all`, `modes.set`, `modes.on_changed`. Cases, each settled:

- **Asked by rule**: `modes.rule(player, "harmed")` answers for the modes of every pack; a field that is not yes or no,
  or no field, reads nothing.
- **In its place**: the change is made among the handler's commands, so what it gives next goes to the new inventory.
  Within a transaction, what is asked of items comes first, as for every other command.
- **Refused**: a mode of no pack, a player who left, a world that does not save, a player with too many sets aside.
- **The mode one is in**: written down, nothing closes and nothing is refused.
- **Told**: a change by a command, after what the player did before it. Not one a script made, nor the mode a player
  comes in with.
- **Asked every tick**: it costs what sixteen commands do.

### Who struck

API 0.15.0 (ADR 0101). `harms.on_dealt` has `by`, the player whose blow it was, and `item`, what they held; `harms.on_died` has `by`. Its `source` is then `player`.

### What a player makes, throws and picks up

Written 2026-12-30, its tests passed on 2026-12-31; API 0.25.0 (hole MS-02 of `docs/MODDING_SURFACE.md`). `items.on_crafted`,
`ground.on_thrown` and `ground.on_picked_up`, heard after, for quests and progress. Cases, each settled:

- **Made**: the recipe and how many times it was, which may be fewer than asked. Not what it gave by chance.
- **A block that works by itself** made it for nobody: `containers.on_taken` says who takes it.
- **A stack that fits in part**: as many as were taken, told once; the rest is not told again while it waits for room.
- **Picked up again and again**: a stack that was thrown, that a broken container, a closed grid, a death or a block left,
  is told each time it is picked up. A script that adds up all that is picked up can be played: it asks `items.count`
  instead (`content/examples/scripts/gatherer.luau`), or counts what `source` says is new ("Where a stack came from"
  below).
- **Not told**: what a script gives, makes or moves, what a death leaves, what falls out of a grid that closes, what a
  block throws or gathers.
- **Asked before** with `items.on_crafting`, `ground.on_throwing` and `ground.on_picking_up`: "Refusing what a player makes,
  throws and picks up" below.
- **A script that throws back what is picked up** (`ground.eject_player` in `on_picked_up`) hears it again half a second
  later while the player stands there: slow, and within its budget as anything else.

### Where a stack came from

Written 2026-12-31, neither compiled nor tested; API 0.30.0 (hole MS-12 of `docs/MODDING_SURFACE.md`). The `source` of
`ground.on_picked_up`, so that a script counts what is gathered and not what is picked up again
(`content/examples/scripts/harvest.luau`). It is one of `block`, `creature`, `player`, `container` and `script`, and
nothing whenever that is not sure: a script never counts what it is not sure of. Cases, each settled:

- **A block that went**, broken or not, and what scripts add to what it gives: `block`. A block that a player had placed
  is one too: a script that counts an item that is a block can be played by placing it and breaking it again, and looks
  at who placed it (`blocks.on_placed`) or counts another item.
- **A block that stays** and gave something as a tool worked it or a rule turned it into another: `block` too, each time
  it gives.
- **A creature that died**, and what scripts add to what it leaves: `creature`. What it leaves is owed apart from what a
  block gives in the same place.
- **Thrown by a player**, out of what it carries or of a container it has open: `player`.
- **In a container that went**: `container`, however it had come in it. The container's own item is given by the block.
- **Made or taken out of an inventory by a script** (`ground.drop`, `ground.eject_player`, `ground.eject_container`):
  `script`.
- **Nothing**: what a dead player leaves and what falls out of a grid that closes (they had it from anywhere, and threw
  nothing); what a block throws; the item a player had no room for when a block turned (an item emptied or filled).
- **Two stacks that become one**: the source they share, or nothing.
- **After a restart, or once its chunk was unloaded**: nothing, since it is not saved. It is the same of what blocks
  and creatures gave and that no stack was made of yet when the server stopped.
- **Moved** by a fluid or into another chunk, and picked up in several times: the same source.

### Refusing what a player makes, throws and picks up

Written 2026-12-31, neither compiled nor tested; API 0.28.0 (hole MS-13 of `docs/MODDING_SURFACE.md`). `items.on_crafting`
with `items.refuse(why)`, `ground.on_throwing` and `ground.on_picking_up` with `ground.refuse(why)`
(`content/examples/scripts/keeper.luau`). The rules of "Refusing an action" hold here too: a script that fails refuses.
Cases, each settled:

- **Many made at once** (Shift): asked once, with how many times it would be made. One refusal keeps them all: what the
  recipe takes stays in the grid. Laying it there is not asked, for it makes nothing.
- **Not asked**: what a script makes, moves or gives; a block that works, gathers or throws by itself; what a death leaves.
- **A block that gathers** asks nobody, and takes a stack that was refused to every player unless it is told to leave it
  ("What no block gathers" below). From its container anybody takes
  it out: `containers.on_taking` says the item and the slot, but `containers` answers nothing while an edit is decided, so
  that a script cannot read whose the stack is there. So a refusal alone keeps no stack for its owner.
- **A grid that closes** on an inventory with no room throws what is left in it: asked as any throw, its `from_slot` being
  the slot of the grid. Refused, the stack stays there as where nothing may lie: it is the player's still, saved with the
  rest, comes back as soon as a slot is free, and a grid opened meanwhile gives back what is laid in it. It is asked about
  again every 2 seconds. Nobody is asked about the dead, whose things are left anyway, nor as a player changes of mode:
  while scripts run, nothing is thrown then, and what has no room is set aside with the stacks of the mode it was in.
- **Where nothing would be thrown** (a mode without `throws`, a chunk that is not loaded) nobody is asked.
- **What is picked up** is asked about with as many as have room, and not at all when none has. Refused, the stack lies
  there still, for the next player who stands on it, in the same tick. It is asked about again 2 seconds later for as long
  as the player stays; `why` is said the first time alone. What was kept on it is read with `ground.data(event.id)`.
- **What is read then**: of the players, the one it is about, as they are now. `ground` answers in `on_picking_up` alone.
- **Cost**: nothing is asked nor worked out while no script listens. 64 questions about stacks a tick at most, with steps
  and commands of their own (`script_tick_steps`, `script_pack_commands_per_tick`), so that a heap to walk over leaves
  neither the players' edits nor the blows on creatures without a judge. A question for which nothing is left is no
  refusal: it is asked at the next tick.
- **Two scripts that disagree**: the refusal wins, whichever is loaded first.

### What no block gathers

Written 2027-01-01, neither compiled nor tested; API 0.36.0 (hole MS-19 of `docs/MODDING_SURFACE.md`). `ground.set_gathered(id,
false)` has the blocks that gather what lies leave that stack there, and `true` has them pick it up again;
`ground.stack(id).gathered` says what they do. An item says it of all its stacks with `lies: (gathered: false)`, over which a
script's word is the stronger. Cases, each settled:

- **For how long**: while it lies there, a restart and a chunk that goes included. Picked up, it is forgotten: a script says it
  again in `ground.on_thrown` (`content/examples/scripts/keeper.luau`).
- **Before the script is heard**: a stack is left alone for half a second once it lies there (`taken_after_s`), and a script
  hears of a throw at the next tick. An item with no such wait may be gathered first.
- **Beside one like it**: two stacks become one only when the same was said of both, so that nothing is gathered with what should
  not be, nor kept with what should.
- **With the rest of a transaction**: said with what moves the stack, or not at all.
- **Players and creatures** do as ever: `ground.on_picking_up` is for the first.

### What a loot table gives

Written 2027-01-01, neither compiled nor tested; API 0.37.0 (hole MS-16 of `docs/MODDING_SURFACE.md`). `loot.draw(table, at,
tool)` tells what comes out of a table this time; `loot.all`, `loot.in_group` and `loot.entries` read the tables as they are once the
packs changed them (`content/examples/scripts/treasure.luau`). Cases, each settled:

- **Nothing is made**: what is drawn is a list, and the script gives it with the commands there are, in a transaction if it is to be
  whole. Drawing and not giving costs nobody anything; two draws are two chances.
- **Without a block**: `itself` gives nothing, what asks for a state or for a way other than `changed` does not hold. `at` is for the
  biomes alone, and its cell need not be loaded; without it, or without `tool`, what asks for them does not hold.
- **While something is decided** it answers too: in `items.on_block_gives`, a table may say what `items.give_more` adds.
- **Chance**: the server's own, which no client knows. `cargo xtask mod-test` draws the same at each run, in no biome: an example
  that wants certain things has entries that always give.
- **Cost**: `entries` and `draw` count as 8 questions each, and a draw as 20 steps more for each entry or choice it looks at, in the
  tables that one names too. A page is 64 names, or 64 entries and 256 choices: the next is asked for with how many came so far.
- **Improvements** of the tool change nothing of a draw, which is told an item and not a stack.
- **One chance, not several**: what was drawn and could not be given is lost, and another draw is another chance. A script that lets a
  player try again keeps the draw in `storage` first, and gives what it kept, as `treasure.luau` does.
- **A group** is a file of `tags/loot/`: a script that draws from each table of its own gives other packs a place to add theirs.

### What a block gives

Written 2026-12-30, its tests passed on 2026-12-31; API 0.26.0 (hole MS-01 of `docs/MODDING_SURFACE.md`, promised by ADR
0092). `items.on_block_gives`, asked once what a block gives is drawn and before it is made; there `items.give_more(item,
count)` and `items.give_less(item, count)` change it (`content/examples/scripts/plenty.luau`). Cases, each settled:

- **Several mods**: asked in load order, each is given what those before it left, so that what they add adds up. No
  command says the whole list again: one mod would undo the others.
- **A script that fails, is stopped, or loads again** changes nothing: the block gives what the packs say. It is the
  other way round from a refusal: failing there must open nothing, failing here must cost no player their items.
- **Many blocks at once**: these questions have an account of their own, of `script_tick_steps` a tick. Past it the
  blocks that go in that tick give what the packs say, which the log says once an interval: no script is left out in the
  middle of a block. The players' own actions still have their judges. With no script that listens, nothing is asked nor
  copied.
- **What a handler asks beside the two commands** has an account of its own for each pack (ADR 0104). Past it that pack's
  scripts are not asked of the next blocks, and the others are; `give_more` and `give_less` count for nothing.
- **What is asked**: every way a block goes that gives, one that gives nothing by its list too. Not a block broken with
  the wrong tool or in a mode without `drops`, not one turned into another that does not say it gives, not what a player
  had no room for nor a container's stacks. What a creature leaves has an event of its own, below.
- **What is read then**: the world, where the block is gone already, but `blocks.data(event.at)` reads what the mod kept
  on it; and of the players the one who broke it alone, with what they hold: `items.data(event.player, players.slot(event.player))` is what a mod kept on the tool.
- **Bounded**: scripts bring what one block gives to 16 stacks at most, as `ground.drop`. What the packs give past that
  stays.
- **An item of no pack**: refused as any command (`server.on_refused`); what else was asked is made. So is either of the
  two commands asked from another handler.
- **Data**: what is added is new, and may carry some (below). A handler that writes data or opens a transaction there
  has nothing of what it asked made, the changes included: what was to go with the write would go without it.
- **What a mod kept on the block** goes with an item of the block itself, if the scripts leave one.
- **Free items**: a script that adds the block's own item makes as many as one likes, by placing it again. The example
  leaves it out.
- `cargo xtask loot` says what the packs give, without the scripts; `cargo xtask mod-test` plays them (`Gives`).

### What a creature leaves, and data on what is given

Written 2026-12-31, neither compiled nor tested; API 0.29.0 (hole MS-14 of `docs/MODDING_SURFACE.md`).
`items.on_creature_gives`, asked as a creature that died is about to leave what was drawn of its kind's table, and
`items.give_more(item, count, data?, lines?, bar?)` there and in `items.on_block_gives`
(`content/examples/scripts/trophy.luau`). All of "What a block gives" holds for it, the steps and the commands included,
which both share. Cases, each settled:

- **What is asked**: every death, of a blow, of another creature or of its own gauges, and of a kind that leaves nothing
  too. Not one that a script or a command removed: it did not die.
- **When**: at the end of the tick it died in, before `creatures.on_died` is heard. It is gone already: `creatures.get`
  gives nothing, `creatures.data(event.id)` what this mod kept on it, and the other creatures are there to be read.
- **Who killed it** is the one player read, as they are then; `by` is nothing once they left, where `creatures.on_died`
  still names them.
- **What carries data or a tooltip** is made beside the rest: no script reads it in `event.gives` nor takes it away with
  `give_less`, but it counts in the 16 stacks. Refused, alone, when a stack would carry more than `stack_data_bytes`, or the
  pack writes more there than `script_storage_tick_kib` in a tick, each stack counted.
- **It waits as the rest** when its chunk has no room yet, and is saved with its data: a restart gives it once.

### What a player wears

Written 2026-12-27, neither built nor tested yet; API 0.14.0 (ADR 0100). `items.on_wearing` and `items.on_taking_off`,
asked before, where `items.refuse(why)` refuses; `items.on_worn` and `items.on_taken_off`, heard after; `items.worn`.
The rules of "Refusing an action" hold here too. Cases, each settled:

- **What is asked**: what a player does with its slots, an exchange as taking off then putting on, and the use of an
  item `worn` with `by_use`. One refusal keeps the whole action, what it would do in a container included. Not asked:
  what a script, a command, a mode, a death or a last use does.
- **From one slot to another** where the item is worn too: it stays on, so nothing is asked nor told.
- **What is kept on it**: `items.data(player, from_slot)`, as it is when the script is asked, whatever was asked
  before it in the same tick. Without `from_slot` it comes from a container, which cannot be read then.
- **Told whatever did it**, once a tick, what is taken off first. Put on and off again within a tick: nothing is told.
  Not what a player comes in with: `items.worn` in `players.on_joined` says it.
- **An item that becomes another** while worn: the first is taken off, the second put on if it stays worn.
- **What else a handler asks** while it decides is made even if the next one refuses: a script acts in `on_taken_off`,
  not in `on_taking_off`.
- **What a script reads while it decides**: the player's inventory as it is then; its gauges, statuses, mode and place as
  they were when the frame began.
- **No loop**: no command puts anything on.
- **The number of a slot** may change with the packs: a script keeps the `place`, never the `slot`.

### Refusing what a player draws and throws, and whom it strikes

Written 2027-01-01, neither compiled nor tested; API 0.35.0 (hole MS-27 of `docs/MODDING_SURFACE.md`). `items.on_drawing` and
`items.on_releasing` with `items.refuse(why)`, `projectiles.on_striking` with `projectiles.refuse(why)`
(`content/examples_hands/scripts/truce.luau`). The rules of "Refusing an action" hold here too. Cases, each settled:

- **Refused as it begins**: the arm does not go up. **Refused as it is let go of**: nothing leaves, nothing is taken nor worn,
  no cooldown starts, `items.on_released` is not heard, and the draw is over.
- **Asked last**: once the server has nothing against it, so never of a bow without an arrow. What is thrown without being
  drawn is asked about as it leaves alone.
- **Several at once** (an improvement that throws more): asked once. Whom each of them comes to is asked about apart.
- **Refused to strike**: it goes through them and on, as if they were not there: nothing is taken, `projectiles.on_met` is not
  heard of them, and they do not count among those it may go through. It is not asked about them again.
- **Where nothing harms, in an area, in a mode without harm**: one whose mode spares them is not met at all, nor any player where players do not harm one another; the others are,
  and it is asked, as it would stop there.
- **Around where it ends**: not asked of each. `creatures.on_harming` is, for what is a player's.
- **What a script reads**: who threw and who is struck, as they are then, and no other player; nobody for one who left or
  died. So does `creatures.on_harming` of a flight, which read the players of an older frame before.
- **Cost**: whom flights come to has its own steps and commands a tick. Past them nobody is struck unasked: what flies goes
  on, and is asked about again at the next tick if it is still in them.
- **Launched by a script**: asked about as any other, its own script included.

### Refusing an action

Written 2026-12-26, not yet built or tested.

`blocks.on_breaking`, `on_placing`, `on_using`, asked before the edit; `blocks.refuse(why)`
there refuses it. Areas stay the way to protect places: they cost no script and cover nothing
more. Cases, each settled:

- **A script that fails**: refuses that action. One that ran too long or out of memory, or that goes on failing on what it
  hears afterwards or on what blocks and creatures give, is stopped and refuses all it is asked about until `/scripts reload`:
  nothing is opened by failing (ADR 0104).
- **One that does not load**: decides nothing; the log says so.
- **Cost**: only for an edit the server's checks and cooldown would take, at most
  `script_tick_steps` of decisions a tick, past which edits are refused.
- **Several scripts**: in load order, the first refusal ends the asking.
- **What else the handler asks** (a line, a give): made after the frame's edits, whatever the
  answer. What it keeps in `storage` stays, even if the server's own rules then refuse.
- **What is asked**: a player's break (the block or the part that would go), placement (the cell
  it would go to) and use. Of a block of two cells, the one aimed at. Not asked: what then
  falls, collapses, flows or is pushed, and what scripts set.
- **The client** predicts the edit and takes it back, as for any refusal; `why` reaches it as a
  `players.tell` line.
- **Creatures**: `creatures.on_using` and `on_harming` with `creatures.refuse` follow the same rules (API 0.19.0); their
  cases are in `creatures.md`, "Scripts".

### S7: for the modder

Written 2026-12-26, not yet built or tested.

- `cargo xtask mod-new <id>`: a mod in the content folder, with a block that a script answers for
  (`use`, `script`, `blocks.params`, a `/<id>` command) and a test of it. Never writes over a
  folder.
- `content/examples_creatures`: a creature that a script gives its work (`fauna.md`, F8).
- `cargo xtask mod-test <id>`: the mod's content and scripts loaded as the server loads them,
  without a world, then the scenarios of `<id>/tests/*.ron`: what happens, and what the scripts
  then ask. A content error, a script that does not load or stops, a command nobody adds or a
  block naming a missing script fails it.

The scenarios' world (2026-12-27) holds the blocks the steps name, what the players hold, and what scripts keep on both.
It is more lenient than the server: data is kept on any block, `keeps_data` or not, and what is asked is made once
every event of the step was heard.

Not there: the values asked (names alone are compared), what scripts give, take or move, and a type check of the scripts (`luau-lsp analyze`).
