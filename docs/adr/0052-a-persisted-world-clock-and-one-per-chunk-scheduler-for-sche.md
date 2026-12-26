---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-25)
date: 2026-12-22
decision-makers: project owner
consulted: Claude agent (research `reports/Generic block components and behaviours.md`, notes `research_notes/Generic block components and behaviours/falling_and_growth.md` and `surfaces_and_toggles.md`; plan `docs/specs/block-components.md`)
---

<!-- Template inspired by MADR 4.0 (translated). Create an ADR: `bash .agents/skills/write-adr/scripts/new-adr.sh "Title"`.
Keep it to 1 or 2 pages. An accepted ADR is not rewritten: it is superseded by a new one. -->

# ADR-0052: A persisted world clock and one per-chunk scheduler for scheduled block events

> Accepted on 2026-12-25: asked whether to accept it, the owner left the decision to the agent that day, with thorough research wherever there was a doubt. It was checked against the code first; the differences are in the amendment "As built, checked on 2026-12-25". What is accepted is the clock, and the contract every list of owed changes keeps; not the single scheduler of option 1, which was never built.

> Proposed to amend ADR 0047: its flow scheduling becomes one kind of the scheduler below. The water work agreed on 2026-12-22, with the `flow` rules below (per-kind sub-cap, type-only `expected`, merge rule); it writes the pointer in ADR 0047 and its W7 row.

## Context and problem statement

The block components the owner chose on 2026-12-22 (`docs/specs/block-components.md`) need two things the server lacks. The first is a time that survives a restart: `game_sim::Tick` is a `u32` that restarts at 1 on each run, wraps, and can jump when lightyear resyncs. The second is a way to owe one cell a change at a later tick. Interact's timed revert, `timed` growth (ADR 0053), a long fall's continuation and water flow (ADR 0047) all need it. ADR 0029 (INV-30) forbids random ticks and sweeps. A lasting process must be caught up when it is observed or loaded, and block updates must come from events through a budgeted queue. ADR 0047 already designs such a queue for fluids alone. The question is whether each mechanism gets its own clock and queue, or whether one clock and one scheduler serve all of them, and what survives a stop or a crash.

## Decision drivers

- **Cost follows activity** (INV-30). An idle world costs zero, every tick's work is bounded by a budget with a ceiling, and nothing ever loads a chunk.
- **The same world after a crash** (ADR 0038's F03-B standard). After a restart the world owes the same events, and a stored timestamp is never ahead of the clock.
- **Deterministic and testable.** The order is fixed (`BTreeMap`, no `HashMap` iteration), time is stepped by tests, and there is no wall clock.
- **One mechanism, not four.** There is one budget to size, one metrics row, one kill test, and one rebuild pattern. The rule layer (K21, `timer_elapsed`) and mods later reuse it.
- **No new persisted queue** unless the state cannot say what is owed, because a stored queue has to stay consistent with the chunk it describes.

## Considered options

Clock:
- a. **A game-tick counter (`u64`) persisted in `world_meta`, advancing only while the server simulates.**
- b. Wall time (UTC seconds).

Scheduler:
1. **One generic per-chunk scheduler, not persisted, rebuilt from the stored state at acquire.**
2. Minecraft-style global scheduled ticks under one global cap.
3. A persisted per-chunk queue (Minecraft's per-chunk `block_ticks`, not verified here).
4. One scheduler per mechanism (water's own, growth's own...).

## Decision

Chosen options: **a and 1**.

### The world clock

- `WorldClock(u64)` is a server resource, separate from `game_sim::Tick`. It advances by one per simulated server tick, so it pauses whenever the simulation pauses (the integrated server's pause, ADR 0018 and ADR 0028, decides that, not this ADR). It never wraps: at 30 Hz a `u64` outlasts any world.
- **Persisted** under a new `MetaKey::WorldClock` in `world_meta` (a key, so no migration). Every non-empty tick transaction (`TickBatch`, ADR 0006 amendments) writes the clock beside its journal rows and checkpoints. That makes the property hold by construction: every stored tick value (a cell record of ADR 0053, a journal row) is at most the stored clock. An otherwise idle running server also writes it once every `world_clock_save_interval_ticks` (`server.ron`, placeholder default 900, 30 s), and the final save writes it. A crash loses at most that interval of game time, never the order.
- **On open**: an absent key reads 0, which covers new worlds and worlds from before this ADR (they hold no stamps). An unreadable value stops the start with a typed error. It is never reset to 0, which would put every stored stamp in the future.
- **Never back**: a stamp found ahead of the clock (a restored backup of part of a world, an imported structure, a hand-edited file) is treated as "now" and counted. This is Vintage Story's rollback rule, as described in the research notes.
- **Why not wall time**: wall time jumps after downtime, so a week offline would make every revert and every stage due in one burst at load. It moves with the system clock (NTP, a wrong date). It makes a restored backup hold stamps from the future. It cannot be stepped in a test. Luanti's `get_gametime()` and Vintage Story's `Calendar.TotalHours` count game time for the same reasons (research notes). A later day cycle derives from this clock and does not replace it. The clock is not sent to clients by this ADR.

### Scheduled block events

- **An entry** is a change owed to one cell: `(due: WorldClock, cell: LocalPos, kind, expected)`, held under its `ChunkPos`.
  - `kind` is a closed engine enum named by mechanism: `revert`, `stage`, `flow`, `fall_continue`. A kind says which layer it reads (block, second, fluid) and owns a pure handler that computes the new state.
  - `expected` is what the kind checks of that layer when the entry fires, taken when the entry was made: the cell's full state for `revert` and `stage`, only the fluid **type** for `flow`. A flow event re-evaluates the current neighbourhood, so it is right whenever the cell still holds that fluid; a full-state check would drop a valid re-evaluation as stale after any level change (Minecraft checks only the fluid type when a scheduled fluid tick fires, per the water work).
  - An optional `PlayerId` names the player whose action seeded it, kept in memory only.
- **Stale entries are dropped.** At firing, the cell must still hold `expected`. Otherwise the entry is dropped and counted, and nothing else happens: a stale revert never flips another block. For `flow` this is safe because every write to the fluid layer goes through one server function that schedules the cell itself and its neighbours (across chunk borders: frozen if unobserved, parked if unknown), covering flow, player edits, the `floodable` wash, the interaction table and the catch-up; only cells that hold fluid are scheduled for `flow` (air beside fluid is filled by its neighbour's event), so "the cell no longer holds this fluid" is exactly the stale case. W7 proves it: after any edit sequence, once the queue drains, `scan_fluids` returns nothing. A kind whose result depends on time (`stage`) recomputes it from the clock, so firing late is still correct, only late.
- **Order and de-duplication per chunk**: one ordered map per kind (the enum is closed), each a `BTreeMap` keyed by `(due, cell)`, with an index of at most one entry per `(cell, kind)`, so a flood's thousands of `flow` entries are never iterated to reach a revert in the same chunk. Scheduling an existing `(cell, kind)` replaces it, except for re-evaluation kinds (`flow`): there `due` = min(old, new) as Minecraft keeps the earlier tick, and `expected` takes the **new** value (keeping the old one with the earlier due would fire stale, drop the entry and lose the new schedule, leaving the fluid hanging). Each firing step takes the earliest due entry across the kinds whose cap is not spent. A global `BTreeMap` from each chunk's earliest due tick to its chunks finds due work without visiting chunks that have nothing due.
- **Budget**: `scheduled_events_per_tick` in `server.ron` (placeholder default 256, a code ceiling of 4,096 that a setting may lower, never raise, ADR 0020). It is dealt round-robin over the observed chunks with due work, at most `scheduled_events_per_chunk_per_tick` each (placeholder 32). Kinds may carry a **sub-cap** inside it, validated at or below it (ADR 0020's ceiling rule): `flow`'s is ADR 0047's `fluid_updates_per_tick`, kept separate because a flow event costs several times a revert (a slope search of up to `slope_search` cells each way and up to five writes, against one read and one write), because a round-robin per chunk cannot stop a flood from starving a revert or a stage in the same chunk, and because one shared cap eaten by fluid bursts is the failure behind Minecraft's MC-135289. **Overflow stays pending and is never dropped**: it fires on a later tick. Fired changes go through the normal edit path (`FrameEdits`: journal, revision, `BlockChanged`, `max_modified_chunks`, the halt rule), so their consequences enter ADR 0033's `BlockUpdates` queue under its own budget.
- **Pending cap**: at most `max_scheduled_per_chunk` entries per chunk (placeholder 4,096) bound memory against "lever spam". A player action whose consequence cannot be scheduled is refused with a typed reason (`ScheduleFull`) before it changes anything. A derived entry (flow, catch-up) past the cap marks the chunk for a rescan when room frees. Nothing is silently lost, because the stored state still says what is owed.
- **Observation**: events fire only in chunks held by some player's streaming window, the same set as ADR 0047. In a loaded chunk nobody observes, entries stay frozen and fire, late and under the budget, once a player comes near. **The scheduler never loads a chunk.** A handler whose change needs a cell in an unknown chunk parks it with ADR 0038's machinery. Unloading a chunk drops its entries.

### What survives a stop: the state, not the queue

- **Entries are not persisted by default.** The acquire task (off the tick, INV-08) runs a pure scan of the replayed chunk, beside `scan_supports` (ADR 0038) and `scan_fluids` (ADR 0047). It lists what the stored state says is owed, and the tick inserts those entries under the budget:
  - **Revert**: a cell in the non-rest state of an `interact` with a timed revert (ADR 0041 amendment, a pressed state for example) owes a revert **at once** (`due` = now). The remaining duration is not stored, and a switch pressed when the server stopped reverts as soon as its chunk is observed.
  - **Stage**: ADR 0053's cell record (start tick, rate, seed, stored per chunk) gives the next due tick exactly. A kind whose due time cannot be derived from the cell's state uses that record. **It never uses a persisted queue.**
  - **Flow**: `scan_fluids`'s cells (ADR 0047).
  - **Fall continuation**: a column hanging over passable cells is re-judged by the support catch-up. Whether `falls` needs its own kind is decided by the `falls` amendment of ADR 0045.
- A kind may apply its own catch-up in the acquire task before the chunk is sent (ADR 0053 does so for stages). The scheduler then receives only the next due entry.

### Users and attribution

- Users: `interact`'s timed revert (K10), `timed` stages (ADR 0053, K16), fall continuations if `falls` needs them (K12), water flow (ADR 0047, W7), and later the rule layer's timers (K21). Agreed with the water work on 2026-12-22: K8 builds the scheduler with a `flow` stub and the contract W7 needs (a `schedule(chunk, cell, kind, expected, due)` callable from the `FrameEdits::record` hook, the per-kind sub-cap slot, the merge rule, the type-only `expected` for `flow`, the acquire scan accepting `scan_fluids`'s list, ADR 0038's parking path for unknown chunks); W7 fills the handler, or builds the scheduler in this shape if it gets there first. Packs write delays in milliseconds (ADR 0047's W1); the server converts them to ticks at load, and `due` counts `WorldClock` ticks.
- `ServerMetrics` gains, per tick and since start, per kind: pending, fired, stale, deferred (budget overflow), refused (`ScheduleFull`), rescans, plus the clock value. An idle world shows zero pending and a flat fired count. Backlog is attributed to the seeding player for rate limits and telemetry. Rebuilt entries are attributed to the world.

> Summary: in the context of block components that owe cells changes later (timed reverts, growth, long falls, fluid flow) under a cost model with no random ticks, facing four mechanisms that would each grow their own queue and a server time that restarts with the process, we decided for one persisted game-tick world clock in `world_meta` and one per-chunk, de-duplicated, budgeted, round-robin scheduler that fires only in observed chunks and is rebuilt from the stored state at load, to get one bounded, crash-consistent mechanism that idle worlds never pay for, accepting that a pending revert fires at once after a restart and that each kind must prove its owed events derivable from stored state (or from ADR 0053's cell record).

### Consequences

- Positive:
  - One budget, one metrics row and one kill test for every time-driven block change. Mods and the rule layer gain timers without a new mechanism.
  - No migration and no schema change. A crash loses no owed event: the next load rebuilds it.
  - Floods, lever spam and ripe fields share a bounded per-tick cost and slow only their own chunks.
- Negative:
  - Each acquisition pays one more palette-filtered scan (cost to measure, as ADR 0038's).
  - A revert loses its remaining time across a restart.
  - A busy chunk's events fire late under load, so gameplay timing is "at least after", never "exactly at".
  - Water W7 depends on this step (K8), as agreed with the water work.
- For agents and the code:
  - `game_server`: `WorldClock`, the scheduler beside `edit/updates.rs`, the scan hook in `world/acquire.rs`, the settings and metrics. `game_persistence`: `MetaKey::WorldClock` and the clock in `TickBatch`. `game_voxel`: the pure scans.
  - INV-30 gains a note: time-driven block changes go through the scheduler, never a per-mechanism timer, and no new kind persists a queue without an ADR.
  - `docs/GLOSSARY.md`: "scheduled block event", "stale entry"; the "world clock" entry loses "(planned)" when K7 lands.
  - The engine words are `revert`, `stage`, `flow`, `scheduled`, never game things (`cargo xtask engine-names`).

### Confirmation

- **Clock**: a kill at every failpoint of the tick transaction, then a restart. The next run starts at the stored value, which is never below any stored stamp. Over many restarts the clock never decreases. An unreadable value refuses the open. A future stamp is rebased and counted.
- **Kill test**: a world with pressed switches, a growing field and a flood stopped mid-way is killed at failpoints and restarted. It owes the same set of `(cell, kind)`, with the same due ticks for clock-derived kinds, and it settles to the same final state as an uninterrupted run.
- **Idle**: a loaded world with no edits runs N ticks. The scheduler visits zero entries, and the counters stay flat.
- **Budget** (proptest over random schedules): fired per tick ≤ the budget and ≤ the per-chunk share; every entry eventually fires or is dropped as stale; nothing is dropped for overflow; the order is identical across runs.
- **Observation**: nothing fires in a loaded, unobserved chunk until it is observed. The scheduler never requests a chunk load.
- **Load test** (ADR 0030, asked first): a lever-spam and flood scenario keeps the tick's p99 within budget. The defaults come from that bench, never from a guess.
- **Would call it into question**: the rebuild scans measurably slowing acquisition, or a kind that often needs exact remaining durations (then its record moves into ADR 0053's cell record, still not a queue).

## Pros and cons of the options

### a. Game-tick clock
- Pro: no jumps after downtime, deterministic, steppable in tests, consistent with backups.
- Con: the clock lags real time after a crash by up to the save interval.

### b. Wall time
- Con: bursts after downtime, system-clock dependence, future stamps after restores, untestable without injection.

### 1. One generic scheduler rebuilt from state
- Pro: bounded, fair, crash-consistent without a table, shared by every mechanism.
- Con: a revert's remaining time is lost on restart. Each kind needs a scan, and the kinds must agree on one budget.

### 2. Global scheduled ticks, one global cap
- Pro: simple, and proven in Minecraft.
- Con: Java allows 65,536 a tick (Minecraft Wiki, Tick), so one flood stalls everyone (MC-135289: 81 to 150 ms ticks, ADR 0047). It runs wherever chunks are loaded, not where players observe (not verified in detail).

### 3. A persisted per-chunk queue
- Pro: exact remaining durations, and events that the state cannot derive.
- Con: a write for every scheduled change (every flow step), a migration, a second record that has to stay consistent with the chunk (kill tests, ADR 0037 removals leaving orphans). ADR 0038 rejected the same idea for supports. Non-derivable times are better kept in ADR 0053's cell record.

### 4. One scheduler per mechanism
- Pro: each mechanism is tuned and shipped independently, so water need not wait.
- Con: N budgets whose sum no one bounds, N round-robins, metrics and kill tests, no fairness between mechanisms, and another one for every future mechanism or mod.

## Open points and references

- **Clock with no player online**: settled by the owner on 2026-12-25, see the amendment of that day: it stands still, unless `world_clock_runs_when_empty` says otherwise.
- **Default budgets** are placeholders still. What settles them: the load test of the Confirmation (pressed switches and a flood, with a `timed` field), read as the tick's p99 with every list of changes full at once.
- **Reverts across a restart**: settled on 2026-12-25 as built, at once. A press is over at most `after_ms` early, once, and storing its tick would cost a row for each press; a wait whose length matters is a `timed` block, whose record keeps it (ADR 0053).
- **Water**: settled with W7 on 2026-12-22 (sub-cap, type-only `expected`, merge rule, who builds); the ADR 0047 pointer is the water work's to write.
- Sending the clock to clients (day cycle, client-side timing) is left to a later ADR; nothing built needs it.
- References: ADR 0006, 0018, 0020, 0024, 0028, 0029, 0030, 0033, 0037, 0038, 0041, 0045, 0047, 0053; `crates/game_server/src/edit/updates.rs`; `crates/game_persistence/src/request.rs` (`MetaKey`); Minecraft Wiki, Tick (65,536 scheduled ticks a tick in Java, 100 per chunk in Bedrock, via the research notes); Luanti `lua_api.md` (`get_gametime`, node timers, LBM `dtime_s`); vssurvivalmod `BlockEntityFastForwardGrowth.cs` (game-time stamps, the one-year cap, rollback).

## Amendment (2026-12-22, steps K8 and K10): the fluids keep their own schedule

The decision above is one scheduler for every kind. As built there are **two**: the water work reached its step W7 first and built `edit/flow/schedule.rs`, and the changes blocks owe by themselves are in `edit/scheduled.rs`.

- **Why not one.** What the two share is small: a due tick per cell, the round-robin over chunks, and dropping a chunk's entries when it unloads. The rest differs. A turn of a fluid has no expected state, keeps the earliest due tick, remembers contacts that last, and meets the borders of chunks that load; a block's change is tied to the state that owes it, is replaced by a later one, and counts its tries. One structure would carry both sets of fields for every entry.
- **What stays from the decision.** One scheduler for all **block-state** kinds: the revert (K10), then `timed` stages (K16) and a long fall's continuation (K12) if it needs one. A new mechanism joins `edit/scheduled.rs`; it does not bring a third schedule.
- **The budgets still add up to one bound.** A tick makes at most `scheduled_changes_per_tick` plus `fluid_updates_per_tick` changes (256 each by default, 4,096 each at most). Separate budgets are what the sub-cap above was for: a flood never delays a revert, nor the reverse.
- **Names as built.** `scheduled_changes_per_tick`, `scheduled_changes_per_chunk_per_tick`, `max_scheduled_per_chunk` (1,024 by default).
- **The clock.** `due` counts server ticks, read once per frame in `settle_edits`: nothing here is stored, so moving to `WorldClock` (K7) changes one line and no data.
- **A generated chunk is scanned too**, by the same rule as a saved one; its palette answers for almost all of them.


## Amendment (2026-12-23, step K7): the world clock as built

The clock is as decided above; this says what was settled while building it.

- **Where it advances.** `WorldClock` (`game_server/src/world/clock.rs`) moves by one in `FixedFirst` (the system set `AdvanceWorldClock`): all a fixed step runs reads that step's time, and all `Update` runs, the edits included, reads the time of the frame's last step. No other code moves it: a world's clock is read when the world opens, and nothing sets it.
- **How it is saved.** `TickBatch::clock`, written last in the tick's transaction. A batch a full queue refused keeps the clock of its own tick and goes before any later one. `world_clock_save_interval_ticks` is a setting of `server.ron`: 900 by default (30 s), from 30 (a second) to 108,000 (an hour). While the server stops, a clock that moved since its last save counts as something to save, so the final save ends with it.
- **Never back is checked where it is written**, in the same SQL statement: a batch whose clock is before the stored one fails (`DbError::ClockBack`), which stops the saves as any failed tick does. It means a server that runs a world without the clock it was opened with, a bug this turns into a refusal instead of a world whose times are all in the future.
- **Read strictly.** Only what a tick writes is taken: a decimal number of at most 2^63 - 1. Anything else refuses the world before anything but the migrations is written to it, a removal of missing content (ADR 0037) before its backup, and `cargo xtask world-check` says so without opening it.
- **The scheduler of blocks' changes still counts server ticks** (`edit/scheduled.rs`): nothing it holds is stored. A time that is stored (ADR 0053's records, K16) counts in the world's clock and is turned into a tick when it is scheduled.
- **With nobody in the world** the clock went on as built that day. Changed on 2026-12-25 (last amendment).

## Amendment (2026-12-25): As built, checked on 2026-12-25

What the code does where the text above says otherwise. The clock is as decided. The one scheduler for every kind (option 1) is not what was built; what was kept of it is its shape.

- **One list for each mechanism**, not one, nor the two of the amendment of 2026-12-22, whose rule "it does not bring a third schedule" did not last:
  - `edit/scheduled.rs`: `interact`'s reverts and the `after` of `responds`, in server ticks;
  - `edit/flow/schedule.rs`: the turns of the fluids, and of the falls and the pushes that wait, in server ticks;
  - `edit/timed/updates.rs`: the stages of `timed`, in the world's clock, since one may be due in a year (ADR 0053);
  - `edit/spreads/updates.rs`: the cells about to be taken, whose bound must never refuse a press (ADR 0060);
  - `edit/responses/updates.rs`: the events that wait for their rules (ADR 0058).
  Since ADR 0078 these files are under `mechanisms/`, no longer `edit/`.
- **What they share is the contract**, and a new one has to keep it: nothing stored but what the state cannot say, found again by a scan when the chunk loads; only in chunks some client holds; a budget for the tick and one for a chunk, the chunks in turn; what is late waits and is never given up for being late; an entry whose cell changed is dropped; never a chunk loaded.
- **So a tick is bounded by the sum of the budgets**, not by one. By default: 256 scheduled changes, 256 turns of fluids, 256 changes of `timed`, 128 of `spreads`, 256 events of `responds`, beside the falls and pushes, held by the block updates' own budget. Each has a ceiling in the code. The con of option 4 ("N budgets whose sum no one bounds") is accepted with its remedy: the sum is what the load test has to measure.
- **An entry has no `kind` and names no player.** The module it is in says its kind. Nothing attributes a backlog to the player who began it.
- **A change that needs a cell of a chunk not loaded** is tried again every `revert_retry_ticks`, not parked with ADR 0038's machinery. A cell of two blocks owes nothing.
- **Metrics**: `scheduled_made`, `scheduled_put_off`, `scheduled_waiting`, and the same kind of numbers for each other list; the clock. Stale entries are `scheduled_stale`; there is no count of refusals or of new scans.
- **A stored time ahead of the clock** is taken as now, for `timed`'s records, the only ones there are. Counted (`timed_ahead`), and the operator is warned of the first.
- **The kill test** covers the clock, the blocks and the rows of `timed` (`game_persistence/tests/kill.rs`). That a stopped world owes the same reverts, flows, falls and stages is tested for each mechanism apart, never for all together as the Confirmation describes.

## Amendment (2026-12-25): the world's time waits for the players

Decided by the owner on 2026-12-25. **The clock stands still while nobody plays**, and a setting of `server.ron`, `world_clock_runs_when_empty` (off by default), lets it go on for as long as the server runs.

- **Why.** With the clock going on, players come back to a world that lived without them: all that grows is ripe, all that wears is worn. Others stop too. Minecraft Java stops an empty server after 60 seconds by default (`pause-when-empty-seconds`, [server.properties](https://minecraft.wiki/w/Server.properties)); some modified servers turn that off. Vintage Story's time stands still by default (`"PassTimeWhenEmpty": false`, [Server Config](https://wiki.vintagestory.at/index.php/Server_Config)). Factorio pauses by default. A server that wants a world that lives on its own says so.
- **Who counts.** A player from its spawn to the end of its session (`Sessions::online`). One whose player is still loading does not. No delay before it stops: only the clock stands still, not the server, so there is nothing to wake.
- **How.** One run condition on `AdvanceWorldClock` (`game_server/src/session/presence.rs`). What is stored stays at or before the clock either way, so the setting may change from one start to the next.
- **What does not change.** The rest of an empty server goes on: saves, generation, unloading. Blocks already changed only in chunks a client holds, so none did there. Single player always has its player in, and its pause is the simulation's (ADR 0018, 0028).
