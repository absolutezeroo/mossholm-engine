# Scripts in fault, and scripts too noisy

Status: **approved by the owner on 2026-12-30**, a deciding script staying closed after a trap. Decision: ADR 0104. The three
commits are made, each built and tested on `game_script`, `game_server` and `game_content` by the owner.

## What was found

Read on `90d21fe7c`; the tests were run by the owner on 2026-12-30.

| Finding | Verdict |
|---|---|
| `creatures.refuse` missing from `COMMANDS` | Mended since by `ad346b360`; `every_command_is_known_for_what_it_changes` passes |
| Past 256 questions the script is stopped | True, and so does any Lua error. |
| `commands_per_tick` is common, and the storage of a refused event stays | True, but for a transaction, whose storage is already taken back |

Five tests fail as expected: `the_event_after_one_that_failed_is_heard`, `a_script_that_goes_on_failing_is_stopped`,
`a_script_that_fails_deciding_refuses_that_action_alone` (`game_script`),
`a_mod_that_spends_its_commands_leaves_those_of_another`,
`no_event_keeps_what_it_wrote_when_its_commands_are_past_the_quota` (`game_server`). The first three stop at their first
case, a Lua error: their second case, the questions, has not been seen failing yet.

## 1. Going on after a failure

| What happens | The instance | Local variables | Then |
|---|---|---|---|
| Lua error, more than 64 commands, a value out of bounds | sound | kept | the next event |
| Too many questions | sound (today: a trap) | kept | the next event |
| Steps, clock, memory, answer too large | lost | lost | loaded again, or closed if it decides |

- **Questions.** The guest asks the host how many it may ask, at the first question of an event, and raises a Lua error
  at the one too many. The host's own count stays and traps. This changes the contract (`wit`), so the guest is built
  again.
- **Loading again.** The host keeps each source. It gives the server a job that holds no world; the server runs it on
  the I/O pool, as `/scripts reload` does, one at a time for all scripts, and hands the instance back between two ticks.
  A job begun before a reload is dropped when it comes back.
- **Meanwhile** the script's events wait in its queue, within `script_waiting`. Its timers stay due, and messages to it
  are taken.
- **The event that failed** is not run again. A **timer** that failed is put back and waits one second, then twice as
  long each time, a minute at most: heard at once it would spend the ten failures in ten ticks, and each second in ten. A `storage.on_upgrade` that fails stops its pack, as today.
- **Stopped for good**: failures in 10 different seconds of the last 60. Seconds and not failures, so that thirty events
  of one tick count once. A Lua error as the script decides does not count: that action alone is refused (owner's
  decision of 2026-12-31). `script_failures: 1` gives today's rule back, decisions included.
- **Who is told**: the log, for each script at most once a `script_warn_interval_ticks` while it goes on, and once as it
  stops; `/scripts profile`, which also counts failures; and, as it stops, the players in game who may run `/scripts`,
  by one line.
- **What it protects** stays closed in every state but running. The areas (`areas.protect`) are the server's and never
  depend on any of this.

Failure modes, each a test first: a trap while a job for the same script runs; a reload during a job; a job that never
ends (clock); an instance that hears something else than before; a script removed by the reload; a trap within a
decision; ten traps in a row; a timer that always fails; a queue that fills up while loading; a `pcall` around the
question too many.

## 2. The commands of each pack

- `ScriptWorld` gives the cost of a command (`About::cost` on the server), so that the host keeps the accounts and picks
  the next event with them, as it does with the steps.
- An account goes up by its quota each tick, never above it. An event may take it below zero, by 1024 at most: with 512
  a tick, the pack waits two ticks.
- Several scripts of a pack share its account. The oldest event of a pack that may ask goes first, so that when the
  total holds everybody back, nobody waits for ever.
- `mods.send` counts for one too; today it counts for nothing.
- The refusal "too many commands in this tick" goes away.
- Each pack with something waiting has an equal share of the total, as each script has of the steps: those within their
  share go first. Without it, two noisy packs with old events spend the total, and a quiet one waits behind them all.
- A pack that had no turn in a tick has the first of the next (review of 2026-12-31): the share of one tick alone let two
  packs with old events of 1024 commands hold a new one back for minutes.
- What decisions owe together is paid back by each pack at its equal share a tick, not at its own quota: from three
  noisy packs up, the total would otherwise grow for as long as they last (second review of 2026-12-31).
- An account is paid at the end of a run. The server runs the scripts while something is owed, or a debt would last as
  long as nothing happens.

Failure modes, each a test first: one event above the quota alone; a debt of several ticks; two scripts of one pack; the
total spent by one pack; a transaction above the quota; an upgrade while in debt; decisions past their account.

## 3. `blocks.get_box(first, second)`

- **Volume**: 4096 cells at most (16 a side, or any other shape); more is a Lua error. The corners come in any order.
- **Cost**: one question, thus 1000 steps, for each 32 cells begun. 7x7x7 costs 11 of the 256 questions, the largest box
  128. What the guest does to build the table is counted by its own steps. It was 64 cells in the plan: the run of
  2026-12-31 showed four of the largest boxes past the two million steps of an event before its questions were spent,
  and running out of steps ends the instance, where a question too many is an error that a script goes on from. Two of
  them alone came to 1.9 million, so that what a script did beside them ended it: an event has three million since
  2027-01-01, and a tick still starts events in ten.
- **Answer**: one list of names, in the order of x, then z, then y; the cell at `(dx, dy, dz)` from the lowest corner is
  `1 + dx + dz * width + dy * width * depth`. A cell of two blocks gives the first, as `blocks.get`.
- **Not loaded**, or past the world's edge: `false`, never `nil`, which would leave a hole in the list, and never air.
- **Size**: `answer_bytes` does not bound this. It is what the guest makes the host allocate; what the host gives is not
  limited by wasmtime. So the answer goes as each different name once and a number of two bytes a cell: 8 KiB of numbers
  at most, and names up to `script_answer_kib`, past which it is a Lua error.

Failure modes, each a test first: corners inverted; one cell; 4096 and 4097 cells; sides whose product overflows; a box
across a chunk that is not loaded; a cell of two blocks; a box while an action is decided; more questions than are left.

## Commits, in order

Each is committed only once the owner's run is green.

1. Failures: runtime, guest, settings, notice, docs. Script API 0.24.0.
2. Quota of each pack: host, server, settings, docs.
3. `blocks.get_box`: description, guest, server, benchmark, docs. Script API 0.27.0.

## Tests that change

- **Replaced**: `commands_past_the_ticks_share_are_refused`. It holds the rule that step 2 takes away. In its place: an
  event past the quota is made whole, and the next one waits.
- **Set to `failures: 1`, their assertions untouched**: those whose subject is a stopped script (`failure_of`,
  `a_stopped_script_leaves_the_queue`, `what_a_script_loses_is_counted_and_asking_of_one_leaves_the_others`,
  `a_failed_event_publishes_nothing`, `a_failed_script_leaves_the_others_running`, and the four on a script that fails
  while it decides).
