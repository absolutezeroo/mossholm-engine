---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-25)
date: 2026-12-22
decision-makers: project owner (choices of 2026-12-22 recorded in `docs/specs/block-components.md`)
consulted: Claude agent (research `reports/Generic block components and behaviours.md`, notes in `research_notes/Generic block components and behaviours/`, chiefly `falling_and_growth.md` part D)
---

<!-- Template inspired by MADR 4.0 (translated). Create an ADR: `bash .agents/skills/write-adr/scripts/new-adr.sh "Title"`.
Keep it to 1 or 2 pages. An accepted ADR is not rewritten: it is superseded by a new one. -->

# ADR-0053: Timed block processes are pure functions of the world clock, caught up at load

> Accepted on 2026-12-25: asked whether to accept it, the owner left the decision to the agent that day, with thorough research wherever there was a doubt. It was checked against the code first; the differences are in the amendment "As built, checked on 2026-12-25".

Applies ADR 0029's rule 2 (lasting processes are caught up, bounded) to blocks; builds on ADR 0052 (world clock, per-chunk scheduler), ADR 0033 (components, properties) and ADR 0041 (one owner per property). Step K1-E of `docs/specs/block-components.md`; built at K15 and K16.

## Context and problem statement

Packs need blocks that change on their own over time: a block that grows through stages, ripens, dries or cools. Most survival games drive this with random ticks. Minecraft gives each loaded section 3 random ticks per tick, and a crop advances with probability 3/4096 × g per tick ([Tick](https://minecraft.wiki/w/Tick), [Crop farming](https://minecraft.wiki/w/Tutorial:Crop_farming)). ADR 0029 (INV-30) forbids that: the server's cost must follow player activity, never the loaded world. The owner chose on 2026-12-22 that growth **continues while a chunk is unloaded, caught up and capped** by a `server.ron` setting, with open sky as the only v1 condition and a seeded uniform jitter per stage. The questions are how a block's progress is stored, when it is evaluated, and what bounds it.

## Decision drivers

- INV-30: no sweep over loaded blocks and no random ticks. The cost is paid at load, or per visible transition in observed chunks, within a budget.
- Determinism (INV-05, ADR 0007): integer arithmetic only, with no `ln`/`exp`. A field watched all along and a field caught up at load must show the same stages.
- Content as data (INV-16, ADR 0039): a generic mechanism named `timed`. The engine never says crop, sapling or plant.
- Bounded against hostile packs and a corrupt or imported world: records, durations and elapsed time all have caps.
- Nothing blocking in the tick (INV-08): catch-up runs in the acquire task.

## Considered options

1. **A `timed` component whose stage is a pure function of the world clock and a per-cell record, caught up in the acquire task and fired as scheduled events while observed.**
2. **Random ticks** (Minecraft, Luanti ABMs).
3. **A periodic listener on every loaded process block** (Vintage Story's `BlockEntityFastForwardGrowth`: a 4.5 s listener per farmland block, fast-forwarding in 3 to 4 game-hour steps, [source](https://github.com/anegostudios/vssurvivalmod/blob/master/BlockEntity/BlockEntityFastForwardGrowth.cs)).
4. **State-only stages**: the stage property and nothing else, advanced from a per-chunk timestamp at load.
5. **Pause while unloaded**: run only in observed chunks and freeze elsewhere, as fluids do (ADR 0047).

## Decision

Chosen option: **1**. It is the only option that keeps Vintage Story's proven idea of catching up from a stored time while charging the cost to loads and visible transitions, as INV-30 requires. The stage durations are drawn once, so watching and catching up give the same result.

- **The component.** `timed(property: "…", stages: [...], jitter: …, needs: [sky_open])` declares the following:
  - **Property.** `timed` owns one bounded integer property of its block (ADR 0041's one-owner rule, checked at load; no transition, trait or script may write it). Value `k` is stage `k`, and the last value is final.
  - **Durations.** One duration per transition, in game ticks or in milliseconds converted at load at 30 Hz (`TICK_HZ`, rounded up, at least 1 tick). Each is at most 2^32 ticks (about 4.5 years). There are as many as the property has values minus one, at most 63 under ADR 0033's 64-state cap.
  - **Jitter.** A seeded uniform jitter of 0 to 50 % (per mille in the code).
  - **Conditions (`needs`).** v1 knows only `sky_open`: no sky blocker above the cell, read from the cell's chunk and its open mask (ADR 0042, L5 amendment). The server computes no block light (ADR 0042), so a light level cannot be a condition yet.
  - **Scope and errors.** The component is server-only (ADR 0033 scope: not in the snapshot or the content hash in v1). Errors are reported at their line.
- **The cell record** holds what the state alone cannot: `anchor` (a world-clock tick), `progress` at the anchor (ticks of full-speed progress, `u64`), `rate` (a `u16` fraction of full speed in 1/1024; v1 writes only 0, meaning paused, or 1024) and `seed`. That is about 24 bytes per cell.
  - **Seed.** `seed = splitmix64(world seed, cell position, start tick)` (ADR 0015's hash, never `DefaultHasher`). It is drawn once when the record starts and never re-drawn, so toggling a condition cannot re-roll the durations.
  - **Starting.** A record starts when an edit places a timed block in a non-final stage, or when the acquire task generates one, anchored at that tick.
  - **Lifetime.** A record ends when its cell stops holding that block type (a break, a replacement, a content removal under ADR 0037) or when it reaches the final stage. A record found at load whose cell no longer holds a timed block is dropped.
- **The stage function**, pure and integer, in `game_sim`:
  - `progress(now) = progress + ((now − anchor) × rate) >> 10`.
  - Stage `k` lasts `duration_k × (1000 + j_k) / 1000`, where `j_k` is drawn uniformly in ±jitter from `hash(seed, k)`.
  - The stage is the number of cumulative durations ≤ `progress(now)`, capped at the final stage: a few comparisons per cell.
  - The stored block state is a **cache** of that stage. Stages never go back: a cache ahead of the function (after a content edit of the durations) rebases the record's progress to that stage's threshold.
- **Conditions restart the record.** The rate is fixed when the record starts or restarts: 1024 if every `need` holds, else 0. An edit that changes a chunk's sky columns already identifies its columns (ADR 0042). It queues a condition check, through the budgeted update queue (`BlockUpdates`, ADR 0038), for the records below it in those columns in loaded chunks. A check whose condition changed rebases the record: `progress = progress(now)`, `anchor = now`, new rate, same seed. It also replaces the cell's scheduled event. A change made while a chunk was unloaded is seen at its next load and dated at that load.
- **Catch-up at load.** In the acquire task, off the tick and before the chunk's `ChunkData` is cached or sent, every record is evaluated and every cell whose cached stage is behind is advanced.
  - **Cap.** The time the chunk spent unloaded is capped by a `server.ron` setting (working name `timed_max_unloaded_ticks`, with a code ceiling). The chunk's record set stores `released_at`, the tick at which the chunk last left memory. If `now − released_at` exceeds the cap, every anchor moves forward by the excess, which is skipped, as Vintage Story skips past one year.
  - **Future ticks.** A `released_at` or `anchor` later than `now` (an imported world, a clock fault) is clamped to `now` and logged once per chunk with a count.
  - **What the result carries.** The acquire result carries the changed cells. The installing tick journals them as one edit set (ADR 0024). They are recomputable from the records and the clock, so a stop before the commit loses nothing, and they never wait on an edit cap.
- **Observed chunks.** Each record's next transition is one scheduled block event in its chunk's scheduler (ADR 0052: due tick, cell, expected state; fired within the `server.ron` budget, only in observed chunks; rebuilt at acquire from the record set). A firing recomputes the stage from the clock, so a late event still yields the right stage, possibly several stages at once. It applies the change through the shared transition core when the cell still holds the expected state, journals it and sends `BlockChanged`. It then schedules the next transition. Loaded but unobserved chunks fire nothing.
- **Storage.**
  - **The table.** A new per-chunk sparse table (one migration) holds a chunk's record set beside its blocks: `released_at`, a codec and the records sorted by local index. The row exists only while the chunk holds records.
  - **When it is written.** The checkpoint writes the set with the chunk's blocks and deletes its journal. Between checkpoints, each record change (start, rebase, end) is a journal row in the same transaction as the edit that caused it, replayed in sequence order at load like `chunk_edits`. `released_at` is updated when a chunk holding records unloads.
  - **Decided at K16.** The exact columns, with the `persistence-change` review.
- **Bounds.**
  - **Per chunk.** At most `timed_records_per_chunk` records per chunk (a `server.ron` setting with a code ceiling, working value 4,096, about 96 KiB raw: not verified, set by the K16 bench).
  - **Placing past the cap.** A placement that would start a record past the cap is refused with a typed refusal, as other edit caps are.
  - **Generating past the cap.** A generated cell past the cap stays dormant at its stage, logged, and flagged by the content report.
  - **Corrupt data.** A stored set past the code ceiling, or with a malformed record, is a decode error, reported like a corrupt chunk.
  - **Hostile content.** A zero or oversized duration, a jitter above 50 %, a second owner, or a `needs` the engine does not know is refused at load.
- **Completion into a structure.** A final stage that becomes a multi-cell structure is a later step with its own ADR. It will be one bounded event seeded from the record, so the result does not depend on when anyone looks, like ADR 0045's collapse. The acquire task never writes into chunks other than its own.

> Summary: in the context of blocks that change over time on a server that must hold 1000 players, facing ADR 0029's ban on random ticks and sweeps, we choose a `timed` component whose stage is a pure integer function of the world clock and a per-cell record, caught up in the acquire task with a capped unloaded span, and fired as budgeted scheduled events in observed chunks, so that cost follows loads and visible transitions and watching equals catching up, accepting a new per-chunk store with a migration and a condition change while unloaded dated at the next load.

### Consequences

- Positive:
  - **Idle cost.** An idle world with timed blocks costs nothing per tick. Catch-up costs O(records × stages) per load, off the tick, independent of how long the chunk was away.
  - **Exactness.** Results are exact and replayable: the same records and clock always give the same stages. Late scheduled events are harmless.
  - **Reuse.** The record shape (anchor, progress, rate, seed) also serves later spoilage, firing or cooling.
- Negative:
  - **A new store.** A new persisted per-chunk store, with its journal rows, migration and decode bounds.
  - **Condition timing.** A condition change in an unloaded chunk is dated at its load: growth under a roof built above an unloaded chunk counts until that load.
  - **Skipped time.** The cap measures unloaded time only: a chunk away longer than the cap loses the excess, which matters only for processes longer than the cap.
  - **Bandwidth.** One block change per visible transition (client-side stage prediction is left for later).
- What changes for the code and agents:
  - **`game_content`.** The `Timed` variant of `Component`, its `RULES` row and the one-owner check, the content report, and the crate's `DESIGN.md`/`AGENTS.md`.
  - **`game_sim`.** The pure stage function.
  - **`game_persistence`.** The record table, the journal rows and the migration.
  - **`game_server`.** Catch-up in `world/acquire.rs`, the scheduler entries, condition checks in `edit/updates.rs`, and the two `server.ron` settings.
  - **Docs.** `GLOSSARY.md` gains *timed*, *cell record* and *catch-up span*. `INVARIANTS.md`: "a timed stage is derived from its record and the world clock; the stored state is a cache that never goes back".

### Confirmation

- **Pure-function proptests.** The stage is monotone in `now`. It equals the count of thresholds. Rate 0 freezes it. A rebase preserves progress. Jitter stays within its bounds. The stage is identical for any split of an interval into steps.
- **Restart equivalence.** A field watched with every event fired, a field fired late under a starved budget, a field unloaded and reloaded, and a field across a server restart and a kill at failpoints all show the same stages at the same tick (unloaded spans within the cap).
- **Future timestamps.** An anchor and a `released_at` ahead of the clock are clamped and logged, never panic, and give no negative elapsed time. An unloaded span past the cap skips exactly the excess.
- **Hostile content.** Packs with zero, huge or too many durations, jitter above 50 %, a second owner or an unknown `needs` are each refused at their line. A stored set past the ceiling is refused at decode. Placement past the record cap is refused.
- **Bench (K16).** A 10,000-cell field (about ten chunks) caught up in the acquire task. The research estimates about 80,000 integer comparisons, sub-millisecond (not verified). The budget comes from this bench.
- **Called into question** if the bench shows catch-up dominating chunk acquisition, or if a condition needs time-varying input with no event (a day cycle, seasons). That input would then be integrated in closed form per ADR 0029 rule 4, in a new ADR.

## Amendment of 2026-12-23: as built at K15

The component and the stage function are written (`game_content` `components/timed.rs`, `game_sim` `timed.rs`); the cell records, the catch-up and the events are K16's. What differs from the decision above:

- **What else changes the property moves the process.** There is no one-owner rule: a press or a rule of the block (`responds`) may write the timed property, and the process goes on from the beginning of the stage it was put in. It is what picking a ripe block, or helping one along, needs. The other direction stays closed: nothing but such a change takes a stage back.
- **One wait for a cell.** `timed` never shares a block with an `after` or a `revert`, which are waits too: a cell owes one change at most (ADR 0058). Nor with `half_cell` (a cell of two blocks has one record), `branching`, `collapse` and `fluid`.
- **The stages are the values of any property the file declares** (`int`, `bool`, `enum`), in their order, not of an integer alone. Without a `property` the block has one stage and then becomes another block.
- **How long.** `stages` is one time for each stage that ends, or one time for all: `s(30)`, `min(20)`, `h(2)`, `ms(1500)`, of the running world, not of its days. From a second, since each stage is a change to save and send, to a year.
- **The end** (`on_complete`): `stops` in the last stage; `restarts` from the first, each lap as long as the one before; or `becomes(block, keeps)` once the last stage has had its time too.
- **The conditions are the tests of `responds`** (ADR 0058), which gains two for this: `sky_open` and `near`. `occupied` and `chance` are refused, since what they say changes without anything that tells it. `needs` stops the process while one does not hold; `speeds` lists up to eight more, each with the percentage (1 to 1000) it changes the speed by when it holds, multiplied together and held between 1/1024 and 64 times.
- **`while_unloaded: false`** makes the time of an unloaded chunk count for nothing, for one type.
- **Progress is kept in 1/1024 of a tick**, not in ticks: a process slowed down and looked at often would else lose a part of a tick at each change of speed. `rate` is named `speed`, and holds what `speeds` makes of it.
- **A stage of a content edit** (durations made longer, so a cell ahead of its record) is K16's to see to, with the records.

## Amendment of 2026-12-23: as built at K16

The server runs it: `game_persistence` keeps the records (migration `timed_cells`), `game_server` `edit/timed.rs` and its folder do the rest. What differs from the decision above:

- **One row for each cell**, not one blob for each chunk: `timed_cell` (chunk, cell, anchor, progress, speed, seed) and `timed_chunk` (when the chunk last left memory). A change of one cell is one row in the transaction of the edit that made it, with nothing to replay at load and nothing for the checkpoint to do. A damaged row is left out and counted; its cell begins again, and the chunk is not quarantined for it.
- **Its own list of what is due**, not ADR 0052's scheduler: a stage may be due in a year of the world's clock, and the scheduler counts the server's ticks. What it owes is the same: a budget for the tick and for a chunk, the chunks in turn, only those some client holds, never given up.
- **What stands there wins.** What is kept of a cell follows the world after every change of the frame, whoever made it. A state in the same stage goes on, one put in another stage begins that one, anything else ends it. A cell ahead of its record at load (a pack made its stages longer) begins the stage it is in.
- **Conditions are judged again on what changed**, not on every edit near: each frame marks, by cubes of four cells, what its changes and the sky's may have touched for the tests the loaded blocks make, and only the blocks there that have a test are judged, within `timed_checks_per_tick`. Until the first judgement a block stands still, and the time that takes counts once it is known. One that needs a chunk not loaded waits for it the same way. If its own chunk leaves before that, the wait is lost: its row says it stood still.
- **A growth nothing reads wakes nothing**: a field whose stages no test names, and that does not change what the sky sees, costs its own changes alone.
- **The time away** counts at the speed the cell had when its chunk left, up to `timed_max_unloaded_ticks` (seven days of the running world by default, a year at most, 0 for none). A chunk loaded when the world stopped, or was killed, counts from its reopening, dated then for all of them at once: the clock did not move meanwhile, and a later run that never loads the chunk is time away like any other.
- **At load** the cells caught up are ordinary edits of the chunk, each with its revision: journaled, or saved as one checkpoint when they would fill the journal. What stands around them is told of them once the chunk is in, so many a tick. A block of several cells is not changed by the task that loads one of its chunks, but by the tick, once all its parts are there.
- **Past the most a chunk keeps** (`timed_records_per_chunk`, 4,096 by default): a player's placement or press is refused, and a block that comes otherwise stays as it is until its chunk loads again with room.
- **No edit quota.** Growth does not count among a player's modified chunks, and a chunk generated and never saved loses what grew in it on a crash, as it would its other changes that no one made.
- **Not measured yet**: the bench of a 10,000-cell field, and with it the defaults above.

## Amendment of 2026-12-25: As built, checked on 2026-12-25

What the code does where the text above says otherwise or nothing. The two amendments before this one hold.

- **A time ahead of the clock** (an anchor, or when the chunk left) is brought back to now without a word: neither logged nor counted, as the decision and the Confirmation ask. A gap in the code (`edit/timed/arrival.rs`).
- **A chunk past its most records**: the operator is warned once and the cells left out are counted (`timed_dormant`). The content report says nothing of it, nor of `timed` at all.
- **The bound is judged on the world before the frame.** Of several such blocks placed in one frame, the last may be taken and stay as they are.
- **Blocks that become one another**: at most 16 ends are followed at one look (`MAX_ENDS`); past them the block begins at now. So blocks of short lives that turn in a circle are not exactly where watching would have them after a long absence. Within one block (`restarts` too) the result stays exact.
- **The seed** is drawn again when a press or a rule puts the block in another stage, which begins a new record; never when a test starts or stops holding.
- **A block that is pushed** keeps its stage and begins it again where it arrives.
- **A generated cell** has its record from the first time its chunk is acquired, made after the generator's bytes, which it does not change.

## Pros and cons of the options

### 1. Pure function of the clock and a record
- Pro: no idle cost, exact and deterministic catch-up in O(stages), conditions fold into a rate, ready for other processes.
- Con: a persisted record store; condition changes while unloaded are dated late.

### 2. Random ticks
- Pro: simplest, and no stored time.
- Con: cost per loaded section whether or not anyone looks (ADR 0029, INV-30). Unloaded chunks either do not grow, or grow only roughly: Luanti's `catch_up` applies at most one event per node per pass. The outcome depends on tick order, which is not deterministic.

### 3. A listener on every loaded process block (Vintage Story)
- Pro: proven catch-up model (stored time, a one-year cap, rollback of future timestamps).
- Con: its trigger is a periodic sweep over every loaded process block, so cost follows loaded farmland, not activity. Its step-wise replay costs O(elapsed time), not O(stages).

### 4. State-only stages
- Pro: no new store.
- Con: the elapsed time within a stage is unknowable. Each unload rounds progress down, so a field reloaded more often than a stage lasts never grows, or rounds it up and invents growth. Without a seed kept per cell, the jitter is re-drawn at every load, which lets players re-roll it by leaving and coming back.

### 5. Pause while unloaded
- Pro: no catch-up and no cap. Fluids made this choice because their flow depends on neighbours that may be unloaded.
- Con: against the owner's choice. A farmer who leaves finds nothing grown, which rewards keeping chunks loaded (loaders, idle players) and works against INV-30. A timed cell depends only on itself and its own column, so catching it up is safe.

## Open points and references

- **The time away that counts** (`timed_max_unloaded_ticks`, seven days of the running world). Recommendation of 2026-12-25: keep it, as built. Catching up costs the stages passed, not the time, so the bound is a rule of play and no bench decides it; Vintage Story, whose catch-up walks through the time in steps, stops at one game year ([source](https://github.com/anegostudios/vssurvivalmod/blob/master/BlockEntity/BlockEntityFastForwardGrowth.cs)).
- **The most records of a chunk** and the budgets of a tick stay defaults to measure: a field of 10,000 cells caught up in the acquire task, full chunks that come back past the bound (every row written again), and the rows written while something toggles beside a dense field.
- Geometric spread (Minecraft's statistics, about 38 % coefficient of variation over 7 stages, from the research's derivation) through an integer quantile table of `−ln(1−u)` generated offline, instead of the uniform jitter chosen for v1. Recommendation of 2026-12-25: keep the uniform jitter. It gives a pack a longest time it can count on; the other spread is what random ticks happen to give, not a wish of a game.
- Whether to store the tick at which a chunk's sky columns last changed (`chunk_sky`), so a condition change while unloaded is dated exactly instead of at load. Recommendation of 2026-12-25: do not store it. It takes a roof built in a loaded chunk above one that is not, and the error is at most the time away, itself bounded. Vintage Story reads the light once, as it is on return, for the whole time away (same source).
- Block light as a condition: needs ADR 0042's light function on the server (step L7). Recommendation of 2026-12-25: stay with the open sky until a pack needs lamps to grow by, then compute the light of that one cell when it is judged (INV-31), never a lit world on the server. Minecraft's plants take any light ([Light](https://minecraft.wiki/w/Light)); Vintage Story's fields take only the sun's unless a world allows growing underground.
- Client-side stage prediction from replicated records and the synced clock, to save one message per transition: would make `timed` a shared component (content hash). Recommendation of 2026-12-25: not before the load test shows these messages as a real part of the bytes sent to a client.
- Generated timed cells: settled as built, see the amendment of 2026-12-25.
- References: `reports/Generic block components and behaviours.md` (section "`timed` makes growth a pure function of a world clock"); `research_notes/Generic block components and behaviours/falling_and_growth.md` (D1 to D3) and `vs_luanti_hytale_catalog.md`; Luanti's LBM `dtime_s` and node timers ([lua_api.md](https://github.com/luanti-org/luanti/blob/master/doc/lua_api.md)); ADR 0015, 0024, 0029, 0033, 0038, 0039, 0041, 0042, 0045, 0047, 0052.
