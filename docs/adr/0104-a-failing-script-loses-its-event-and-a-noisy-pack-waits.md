---
status: Accepted (2026-12-31)
date: 2026-12-30
decision-makers: project owner
consulted: Claude agent
---

# ADR-0104: A failing script loses its event, and a pack out of commands waits

Amends ADR 0050, which says that "a trap disables the mod". Plan: `docs/specs/script-faults.md`.

## Context and problem statement

One Lua error, or 257 questions about the world in one event (a cube of 7 blocks a side), stops a script until `/scripts reload`; if it decides (`blocks.on_breaking`...), all it is asked about is refused meanwhile. The commands of a tick are one count for every mod: past 1024 they are refused, whoever spent them, while what the refused handler kept in `storage` stays. So one mod in fault or too noisy harms the players and the other mods. What does a script lose when it fails, and who pays for a noisy one?

## Decision drivers

- A fault costs its author's mod, never another mod nor the server.
- A script that fails opens nothing (the owner's decision of 2026-12-26).
- What an event keeps and what it asks are both there or both gone.
- Every present bound stays: steps, clock, memory, questions, queues.
- Nothing is compiled in a tick (INV-09).

## Considered options

For a failure: (1) stop at the first one, as today; (2) lose the event, keep the instance when it is sound, load the script again when it is not, stop past a number of failures; (3) as 2, never stopping.

For the commands: (4) one count for all, refusing past it, as today; (5) an account a pack, whose next event waits when it is empty; (6) an account a pack, the commands past it put off to the next tick.

## Decision

Chosen options: **2 and 5**.

**Failures.**

- An error of the script itself (a Lua error) ends its event: what it kept and asked is taken back, as today. The instance is sound, and goes on with its local variables.
- A question past `script_reads` becomes such an error. The guest raises it before asking; the host still stops a guest that asks all the same.
- A trap (steps, clock, memory, an answer too large) ends the instance for good: wasmtime enters no component of a store that trapped. The script is loaded again from its source, off the tick, one second later at the earliest. Its queue, its timers and what its pack keeps are the host's and stay. Its local variables are lost, as at a restart of the server.
- **A script that decides is not loaded again after a trap: it stays closed until `/scripts reload`.** What it protects may rest on local variables that a new instance does not have.
- A script is stopped when it failed in 10 different seconds of the last 60 (`script_failures`, `script_failure_seconds`; world time). A new instance that does not load, or does not hear, add and use the same as before, is stopped at once.
- A script that is loading again, stopped or trapped refuses everything it decides.

**Commands.**

- Each pack has `script_pack_commands_per_tick` (512), counted by `About::cost`. An event of a pack starts only while its account is above zero; what it asks is then made whole, and may leave a debt that the next ticks pay back first. An event that waits keeps its place, as for the steps.
- `script_commands_per_tick` (1024) stays as the bound of all packs together. It too holds events back, and refuses no command any more. Among the packs with something waiting, those that asked for less than an equal share of it go first, as with the steps.
- Decisions have an account of their own, of the same two sizes. Past it the action is refused before the script is asked, as past the steps. A refusal itself counts for nothing. What is asked from `items.on_block_gives` has a third account, past which the script is not asked and the block gives what the others say: a thousand blocks that fall must not close what players do.

> Summary: in the context of mods nobody has read, facing one fault that stops a mod or silences its neighbours, we choose to lose the event and to make a noisy pack wait, to keep each fault with its author, accepting that a mod fails in part and that a protecting script still closes on a trap.

### Consequences

- Positive: the usual mistakes cost one event. No command is refused for want of quota, so `storage` never says that something was done when it was not.
- Negative: an event that failed is lost. A script that notes what it protects as it is placed may miss one placement, and that block is then not protected, where today everything would be closed.
- Negative: a player who can make a protecting script trap closes it for everyone, as today; now far rarer, since questions no longer trap.
- Negative: a tick may make more than 1024 commands: the last event started may add up to 1024 (64 commands of cost 16). Asked as actions are decided, one such event of each pack that decides.
- What changes for agents or the code: INV-09 also allows loading a script again off the tick; `RULES` of the script API, `docs/specs/scripting.md`, `config/server.ron.example`.

### What packs and scripts can do with it

- **Data**: nothing: the bounds protect the server, so they are the administrator's, in `server.ron`.
- **Other packs**: each keeps its own script and its own account; none can stop another's, nor spend for it.
- **Scripts**: a script goes on from a question too many with `pcall`. It is not told that it failed or was loaded again: what matters is in `storage`, which its first handler reads, since a script reads nothing as it loads.
- **Shown**: who may run `/scripts` is told of a script that stopped, by a line of the server.
- **Kept**: nothing new is saved; the failures are forgotten with the server.

### Confirmation

- `game_script` `tests/faults.rs`; `game_server` `a_mod_that_spends_its_commands_leaves_those_of_another`, `no_event_keeps_what_it_wrote_when_its_commands_are_past_the_quota`.
- Called into question if a mod seen in play is stopped by faults that harmed nobody, or if a protecting script traps in ordinary play.

## Pros and cons of the options

### 1. Stop at the first failure
- Pro: simple; nothing runs on a state left half changed.
- Con: one rare case of one handler takes the whole mod away, and closes the server when it decides.

### 2. Lose the event, stop past a number of failures
- Pro: the harm is that of the fault. Con: two ways to go on, by the kind of failure.

### 3. Never stop
- Pro: no threshold to choose. Con: a script that always traps is compiled again for ever.

### 4. One count for all
- Pro: the strictest bound of a tick. Con: the noisiest mod decides what the others may do.

### 5. A pack out of commands waits
- Pro: order and transactions are untouched; the same rule as the steps. Con: the bound is passed by one event.

### 6. Commands put off
- Pro: exact bound. Con: a transaction or a payment is cut in two, on a world that changed in between.

## Amendment of 2026-12-31, from the review of the three commits

The decision stands. Five rules make it hold where it did not:

- **Who waited goes first.** An equal share of each tick was not enough: two packs whose old events each spend a whole tick left none to a newer event until all of theirs had run, minutes later, while a script that notes what it protects had not heard of it. A pack that had something to hear and no turn in a tick now comes before the others in the next, whether the commands or the steps ran out.
- **What is asked about creatures has an account of its own**, as its steps have.
- **The total of the decisions closes nobody under an equal share of it**: past 1024, a pack that decides may still ask that much, so that the commands of a noisy one never have the edits judged by another refused. While the total is owed, each pack pays back that share a tick and not its 512: paying more than the total does, three noisy packs would owe more each tick, for as long as they last.
- **One timer that fails again and again waits twice as long each time**, a minute at most. Heard each second, it stopped its script in nine seconds, and again after each reload. Several of them may still stop it.
- **A Lua error as a script decides does not count towards its stop** (the owner's decision). That action is refused, and nothing opens. Counted, it let a player who does again and again the one thing a script is wrong about close all it protects, for everyone, in ten seconds. A trap still closes the script at once, and its errors on the events it hears afterwards, or on what blocks give, still count: a script that decides and fails there ten times a minute is closed. With `script_failures: 1`, the first failure stops a script, whatever it is. The price: a script wrong in its decisions is never stopped for it, and says so in the log, at most once an interval.

## Open points and references

- Settled by the owner on 2026-12-30: a deciding script stays closed after a trap, until a reload.
- **The steps of the decisions stay common to all packs.** A pack whose handler takes nearly 2 million of them has the edits that others judge refused once five or six edits are decided in one tick, until the next. A share for each pack, as for the commands, would lengthen the worst tick by up to what an event may take (`script_event_steps`, 3 million since 2027-01-01) a pack: not decided.
- Not measured yet: whether each way of running out of memory ends in a Lua error or a trap. Both are handled.
- wasmtime 48.0.12, read 2026-12-30: `set_trapped` in `src/runtime/func.rs` and `component/store.rs`, refused in `component/func.rs` (`CannotEnterComponent`).
