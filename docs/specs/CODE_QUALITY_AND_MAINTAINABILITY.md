# CODE QUALITY AND MAINTAINABILITY

**The plan and its order were approved by the owner on 2027-01-01.**

| Item | State |
|---|---|
| CQ-11 | Done: four runs of the CI in a row pass, from `dbf2d20d6` to `dde9e82b5` (2027-01-02), and `tools/ci/errors.py` named the test that `85da98fa7` broke. The rivers of the heights are told below |
| CQ-12 | (a) in `AGENTS.md`. (b) and (c) in `ci.yml`, applied by the owner |
| CQ-13 | Done: `quality/week.rs`, the depth of blocks, the three levels. Its tests pass (run of 2027-01-01, 17:18) |
| CQ-14 | In `cargo xtask all`. In the summary of each run of the CI |
| CQ-15 | Written and kept by the owner on 2027-01-01, after two readings of the five (end of section 10) |
| CQ-16 | `AGENTS.md` is 22,921 bytes, from 34,938; the details of the commands and of the build folders are in `docs/COMMANDS.md`, word for word. The stale sentences of F-12 are mended. The two tasks of `EVALS.md` were not played |
| CQ-17 | `too_many_arguments` on in twelve crates, the seven functions past seven each with its reason. `type_complexity` stays off (section 12). Clippy is clean |
| CQ-18 | Done: `quality/compare/copies.rs`, runs of 45 words and not 60. Its tests pass; what it was tried on is in `quality-report.md` |
| CQ-19 | Every library whose domains use one another has its order; the four pairs are four links that go up, each with its reason, and `mutual_domains.txt` is gone. Its tests pass (the same run) |
| CQ-20 | Written: `commands/own.rs`, for 19 commands and those of mods, where the plan counted thirteen files: `/particle`, `/sound` and `/creature` asked through `/pour`'s `feet`. Its tests pass (the owner's run of `game_server`) |
| CQ-21 | Written: `ReadPack` in `blocks/packs.rs`, one list of the packs in load order. Its tests pass (the owner's run of `game_content`) |
| CQ-22 | Written, and not as planned: the registry has the first id of each state already (`states`, its canonical ids), so the tables are gone rather than shared. `BlockRegistry::state_at` reads it. `responses.rs` had a fourth, in other words. Its tests pass (the owner's run of 2027-01-02) |
| CQ-23 | Written: `edit/read_so_far.rs`, the place of a reader, which gives what is new and moves on in one call. The six readers use it; `poured` counts the last records and stays. Its tests pass (the owner's run of 2027-01-02). `bench-world` was not played: one look-up for another, no allocation |
| CQ-24 | Written: `once_in_its_session` and `named_once` in `database/players.rs`. Each refusal had its test; one more holds the four messages. Its tests pass (the owner's run of 2027-01-02) |
| CQ-25 | Written: `type_connects` and `state_shapes` name what they read. `scope` and `problem` keep every component. Its tests pass (the owner's run of 2027-01-02) |
| CQ-27 | Read, then written (end of F-09). Eight of the nine pairs are one; `ItemSystem` stays whole. Its tests pass (the owner's run of 2027-01-02) |
| CQ-28, CQ-29 | Left out with the owner on 2027-01-02: nobody asked for the first, and the second waits for it |
| Others | Not begun |

**The rivers of the heights.** `rivers_of_the_heights_stand_still` asked that more than half of the twelve most raised reaches stand
on over 20 blocks of `uplift`, before it looked at any cell. They stand on 22.4, 13.6, 8.9, then 8.4 down to 2.8. The land does as its plan
says: `course_order` gives the crests 65 blocks and the raised land 40, so that rivers go round them, and a massif is whole (40) only where
erosion is under -0.7. The 20 was a guess: the commit that wrote it, `48f194875`, left the run to judge it. So the test stopped at its
premise, and what it is for, no source beside a dry cell, was not checked on the raised land. By the owner's choice of 2027-01-01 it asks
only that the twelve stand on raised land, and then looks at their cells. Higher rivers are a matter of the land (`geography.md`, delivery 2).

It goes on from two pages that stay as they are until then: the plan and its first fifteen extractions
(`docs/design/architecture/MOSSHOLM_CODE_QUALITY.md`, CQ-01 to CQ-10) and the report it gave
(`docs/specs/quality-report.md`). The work items below start at CQ-11.

## 1. Summary

The code is in better shape than its speed of growth suggests. It went from 143,000 to 379,000 shipped lines in nine
days, and the share of code that sits in functions of more than 150 lines did not move (6.7 %, then 6.6 %). 34 functions
out of 13,551 pass 200 lines. 45 % of all Rust lines are tests. Crates, domains, formats and lints have mechanical rules.

Three things do not hold:

1. **The CI has stopped saying anything.** Since 2026-12-27, 269 runs of the main branch failed and one passed. A new
   blocking check would be one more red line among others.
2. **Long functions grow back under the limit of the report.** It tells a growth of 30 lines in one change. `load_packs`
   grew in 31 commits since 2026-12-26 and never by 30: 248 lines that nothing told.
3. **The cheap checks run too late.** Agents may run no `xtask`, so a stale code map or a link that goes up is found by
   the CI after the push. The code map alone failed 20 of the last 40 finished runs.

So the order is: make the CI mean something, run the cheap checks before the push, give the report a memory, add one
reviewer that reads it, then mend seven places of the code, each on evidence. No rewrite, no new analysis tool, no
baseline file, and no metric of shape that blocks.

**Three decisions are the owner's**: section 18.

## 2. How this was measured

- At commit `48f194875`, 2,254 Rust files of `crates/`. Nothing was compiled and no test was run.
- With a real parser (tree-sitter) in a script outside the repository, not with `cargo xtask quality diff`. Both agree on
  every length that `MOSSHOLM_CODE_QUALITY.md` gives and that could be measured at the same commit (`run_scripts` 760 and
  618, `load_packs` 353 and 238, `decode_preimage` 577 and 63, `apply_world_messages` 413 and 355).
- "Shipped" leaves out tests, benches and examples. Lengths go from the signature to the closing brace.
- **Cognitive** is an approximation of the published metric: each `if`, loop and `match` costs one, plus one per level it is
  nested in. Use it to rank, not to compare with another tool's numbers.
- Git: commits without merges since 2026-12-18 for how often files change; the CI through `gh`, its last 400 runs.
- **Read, and not only measured**: the functions and types named in section 6, `xtask`'s `quality`, `deps_check`, `all` and
  `ci`, the hooks, the workflows, the reviewer. The rest of the code was measured and not read: this page does not say it
  is sound. Clones, allocations, change detection and contention in the ECS were not audited: that takes captures of the
  running game, not a reading.

## 3. Baseline

### By crate (shipped functions)

| Crate | Functions | p95 lines | Longest | > 150 | > 200 | Cognitive > 60 | Structs of 20 fields |
|---|---:|---:|---:|---:|---:|---:|---:|
| `game_server` | 4,282 | 55 | 676 | 27 | 13 | 6 | 16 |
| `game_client` | 3,568 | 55 | 361 | 12 | 5 | 3 | 10 |
| `game_content` | 2,403 | 68 | 364 | 19 | 10 | 9 | 14 |
| `game_voxel` | 742 | 49 | 347 | 4 | 3 | 3 | 2 |
| `game_sim` | 448 | 49 | 393 | 2 | 1 | 1 | 0 |
| `game_worldgen` | 358 | 70 | 140 | 0 | 0 | 1 | 1 |
| `game_persistence` | 329 | 47 | 138 | 0 | 0 | 0 | 1 |
| `game_script` | 280 | 41 | 217 | 1 | 1 | 1 | 1 |
| `game_bots`, `game_net`, `game_protocol`, `game_profiler*`, `game_work`, `game` | 536 | 15 to 81 | 146 | 0 | 0 | 0 | 1 |
| `xtask` | 605 | 64 | 243 | 5 | 1 | 0 | 2 |
| **All** | **13,551** | **58** | **676** | **70** | **34** | **24** | **48** |

### Over time

The last row is `48f194875`; the others, the main branch as that day began.

| Day | Shipped lines | > 150 | > 200 | > 400 | Cognitive > 60 | Share of function lines in those > 150 |
|---|---:|---:|---:|---:|---:|---:|
| 2026-12-16 | 57,966 | 3 | 0 | 0 | 0 | 1.4 % |
| 2026-12-24 | 142,858 | 28 | 10 | 1 | 15 | 6.7 % |
| 2026-12-27 | 238,795 | 41 | 21 | 2 | 19 | 6.6 % |
| 2026-12-30 | 331,492 | 59 | 32 | 3 | 25 | 6.7 % |
| 2026-12-31 | 345,512 | 63 | 30 | 1 | 22 | 6.4 % |
| 2027-01-02 | 378,715 | 70 | 34 | 1 | 24 | 6.6 % |

The extractions of 2026-12-30 show, and so does what came after.

### Where complexity and change meet

Commits since 2026-12-18 times the cognitive sum of the file, `xtask` left out. These are where a reader's time is best
spent; being in the list is no fault.

| File | Commits | Cognitive sum | Longest function | Verdict after reading |
|---|---:|---:|---:|---|
| `game_content/src/screens/load.rs` | 65 | 442 | 364 | One subject (judging a look). Watch `kind` |
| `game_content/src/creatures/load.rs` | 34 | 369 | 188 | Not read |
| `game_server/src/inventory/system.rs` | 54 | 210 | 134 | One owner by INV-23, several reasons to change: F-09 |
| `game_content/src/content_hash.rs` | 68 | 128 | 191 | Not read; order is the format, so a flat list is expected |
| `game_client/src/screens/view.rs` | 51 | 162 | 253 | Not read |
| `game_server/src/startup.rs` | 139 | 56 | 174 | The place where everything is put together: names 24 domains, as it must |
| `game_script/src/host.rs` | 31 | 250 | 217 | Not read |
| `game_server/src/scripts/run.rs` | 60 | 129 | 676 | F-02 |
| `game_content/src/blocks/packs.rs` | 80 | 78 | 285 | F-04 |
| `game_sim/src/physics/player.rs` | 30 | 199 | 393 | Left in CQ's review, and stable since (393 lines) |

Half of the commits touch 6 Rust files or fewer, one in ten more than 31.

## 4. What protects the code already

| Protection | Where | State |
|---|---|---|
| Dependencies between crates | `deps-check`, INV-11 | Works, blocks |
| Order of the domains in a crate | `domain_order.txt` | Works, blocks: `game_server`, `game_client`, `game_voxel`, `game_content`. Two links still go up, both in `game_server`, each with its reason |
| Pairs of domains in the other crates | `mutual_domains.txt` | Works, blocks; 4 lines left. It does not see a way round through a third domain |
| Shape of a change | `quality diff` | Works, advises. Renames, moves and unreadable code are handled honestly |
| Panics, `unsafe`, determinism | Clippy and three `clippy.toml` | Works, blocks. No lint is switched off by `allow` in the code: at least 85 `#[expect]`, which the compiler takes back when they serve no more |
| Formats | `protocol-check`, pins, golden bytes, INV-15 | Works, blocks |
| Cost in time | `perf/budgets.json`: budget, debt, date, owner, reason | Works. It is the model to copy for any debt that is accepted |
| Correctness, security, mods | `reviewer` | Works, with the limit of F-08 |
| Exceptions | `#[expect(.., reason)]`, `up .. # why`, a budget's `debt` and `why` | Three, each beside its rule. No fourth is needed |
| Reports of several agents | `target/` is each working tree's own | No worktree overwrites another's report |

## 5. What is missing

| Asked for | State | Answer here |
|---|---|---|
| A CI whose red means something | Lost since 2026-12-27 | CQ-11 |
| Cheap checks before a push | Forbidden to agents | CQ-12 |
| Growth over several changes | Missing | CQ-13 |
| The quality report in a command that is run | Missing: neither `all`, nor the CI, nor the reviewer names it. Three saved reports were found, all of 2026-12-30 | CQ-14 |
| A review of the design | Missing: the reviewer is told "not style" | CQ-15 |
| Copies that are not whole functions | Missing | CQ-18 |
| Ways round in every crate | Partial | CQ-19 |
| Complexity times change | Missing | CQ-28 |
| Cohesion, duplicated rules, responsibility | No reliable measure exists | The reviewer, CQ-15 |

## 6. Findings

Priority: P0 a risk now, P1 prevents debt, P2 mends it, P3 optional. Level: section 8.

### F-01 · The main branch is red, always · P0 · IMPORTANT

- **Where.** `.github/workflows/ci.yml`. Runs by day: 2026-12-26, 9 passed and 46 failed; from 2026-12-27 to 2027-01-01,
  1 passed (`55fbc9f72`) and 269 failed.
- **Evidence.** Steps that failed in the last 40 finished runs: tests on Windows 37, tests on Linux 34, code map 20, Clippy
  19, Clippy of the development features 15, block families 10, client tests with `debug_remote` 6, names of the engine 5,
  protocol pins 5, configuration examples 4, `deps-check` 2, Clippy of `load_test` 2.
- **Why it matters.** `AGENTS.md` tells an agent that a job that failed before its commit is not its own. When every job
  fails, every failure is somebody else's. The definition of done ("by the CI's run of the commit") cannot be met.
- **Also.** In the job `architecture` the steps follow one another: a stale code map hides the budgets and the licences.
  `pack-reference --check` and `script-api --check` are in `cargo xtask ci` and not in the workflow.
- **Since.** The run of `48f194875`, read once it was over: seven jobs of nine pass. Three tests are left, the same on both systems:
  `rivers_of_the_heights_stand_still` (`game_worldgen/tests/heights.rs:166`), a hole without its `MS-..` name under "Drops and recipes"
  of `MODDING_SURFACE.md`, and four types read from RON that `pack_reference.rs` does not know (`Fields`, `Making`, `RawEntries`,
  `WayReport`). `modding-surface` and `pack-reference` find the last two in under a second.
- **Mend.** CQ-11, CQ-12.

### F-02 · Long functions grow back a few lines at a time · P1 · IMPORTANT

- **Where.** `crates/xtask/src/quality/compare.rs:17`, `GROWS_BY = 30`, compared with the base of one change.
- **Evidence**, commits without merges since 2026-12-26:

| Function | Commits that made it grow | Of them by less than 30 | Lines those added |
|---|---:|---:|---:|
| `load_packs` (`game_content/src/blocks/packs.rs:322`) | 31 | 31 | 248 |
| `run_scripts` (`game_server/src/scripts/run.rs:300`) | 44 | 37 | 300 |
| `begin_step` (`game_server/src/creatures/mind/steps.rs:553`) | 17 | 15 | 172 |
| `LookCheck::kind` (`game_content/src/screens/load.rs:1019`) | 17 | 15 | 158 |
| `load_items` (`game_content/src/items/load.rs:227`) | 19 | 16 | 156 |
| `apply_edit_requests` (`game_server/src/edit/systems.rs:201`) | 16 | 14 | 119 |

- **Consequence.** The extraction of 2026-12-30 took `load_packs` to 238 lines; it is at 285. `run_scripts` went to 618, and
  is at 676. From 400 lines any new branch is told, which covers `run_scripts` alone.
- **Mend.** CQ-13. Not a lower limit per change: the calibration already threw out 17 signals of 25 as noise.

### F-03 · Whose player a command acts on is written thirteen times · P2 · REVIEW

- **Where.** `Sessions::player_of_link` (`game_server/src/session/sessions.rs:181`) asks its caller for a closure that reads
  the owner. Thirteen files of `game_server/src/commands/` write it, twelve in the same words: `apart.rs:45`, `body.rs:62`,
  `fluid.rs:60`, `gauge.rs`, `give.rs:66`, `harm.rs`, `improve.rs`, `mode.rs`, `noclip.rs:48`, `repair.rs`, `status.rs`,
  `vitals.rs:55`, `why.rs:120`.
- **Why it matters.** That closure is the check which keeps a second link of an identity from acting on the first link's
  player (INV-28). Every copy read here is right. The next one is written by hand too.
- **Mend.** CQ-20. **Risk**: two queries of one system that borrow the same component; `&ControlledBy` is only read.
- **Tests first.** A second link of an online identity runs each of the thirteen commands: none acts.

### F-04 · `load_packs` keeps nine lists in step · P2 · REVIEW

- **Where.** `game_content/src/blocks/packs.rs:322`. Nine vectors made with `with_capacity(order.len())` (`loaded`,
  `declared`, `dirs`, `item_files`, `projectile_files`, `body_files`, `sky_files`, `gauge_files`, `mode_files`), filled in
  one loop, then joined again by `.zip(&dirs)` seven times.
- **Why it matters.** They hold one thing, the packs in the order they load. Every new kind of file adds a vector, a
  `push` and a `zip`: that is how the function grows (F-02), and why 80 commits touched the file. A `push` in the wrong
  place would pair a pack with another's files, and no type would say so.
- **Accidental**: the order of the steps and the gathering of errors are needed, the lists are not.
- **Mend.** CQ-21. **Risk**: the order of errors, content ids and the content hash. Golden hashes hold the last two.

### F-05 · Three copies of "a rule for each state of a block" · P2 · REVIEW

- **Where.** `ReservoirRules::new` (`game_server/src/mechanisms/reservoirs.rs:257`), `SenseRules::new` (`senses.rs:282`) and
  `SignalRules::new` (`signals.rs:243`): find the type, gather its ids, give each state index its first id, number the
  rules, fill the table by block id.
- **Evidence.** The comment "By state index: an id of its own for each, in whichever order the world has them" is there
  three times. Only `signals.rs` says why the first id is kept: another is what a world has of an older content.
- **Why it matters.** It is a rule about old worlds, hard to see and easy to lose in the fourth mechanism.
- **Mend.** CQ-22. Runs at start-up, never in a tick.

### F-06 · A frame's edits are followed by seven counters kept by hand · P2 · REVIEW

- **Where.** `FrameEdits` (`game_server/src/edit.rs:167`), 40 fields, 100 commits. Six say how far a reader went in
  `records`: `data_followed`, `sensed`, `matched`, `moved`, `kept`, `fluids_followed`. A seventh, `poured`, counts the last ones.
- **Evidence.** The six readers repeat "skip what was read, read, set to the length" in two styles: `edit.rs:524` and
  `:548` (a slice), `frame/matches.rs:102`, `movers.rs:17`, `reservoirs.rs:298`, `senses.rs:162` (`iter().skip`).
  `follow_block_work` (`edit.rs:530`) follows the same records and has none, since it is called once.
- **Why it matters.** A seventh reader that forgets the last line handles a change twice. Nothing but its tests would tell.
- **Not a God struct.** The other fields are what one frame hands on, with one owner and a clear end.
- **Mend.** CQ-23.

### F-07 · A new block component is written in four lists that do not care · P2 · INFO

- **Where.** `type_connects` (`game_content/src/blocks/components/connects.rs:25`), `problem` (`blocks/shapes.rs:251`),
  `state_shapes` (`blocks/shapes/states.rs:76`), beside `scope` (`components.rs`). Each names nearly all 56 variants.
- **Why it matters.** `game_content/AGENTS.md:81` asks it of `scope` alone, where each variant needs an answer. The other
  three look for one, two or three variants. They cost lines in every change that adds a component, and are the first
  three copies a search for duplicates finds.
- **Doubt.** `problem` judges, and being made to think of a new component there has a value. Keep that one.
- **Mend.** CQ-25, if the owner agrees that `scope` is enough of a reminder.

### F-08 · The reviewer cannot see a diff · P1 · REVIEW

- **Where.** `.claude/agents/reviewer.md`: "the current diff or named files", with the tools `Read, Grep, Glob`. None
  reads git. Without a list from its caller it reads files and not a change.
- **Mend.** `target/quality/diff.json` lists each changed function with its file and line, and `Read` opens it. CQ-15.

### F-09 · `ItemSystem` has one owner and five reasons to change · P2 · REVIEW

- **Where.** `game_server/src/inventory/system.rs`, 2,027 lines, one `impl` from line 291 to 1505, 54 commits. It is among
  the three files most often named by commits that correct something (5 since 2026-12-24, by the words of their subjects).
- **Right.** INV-23 wants every change to a stack to go through here. A second owner would be a fault.
- **Questionable.** Clicks, wear and mending, improvements, scripts and payment of edits are in one block, and seven
  operations come twice, for a player and for a container: `mend`/`mend_in`, `improve`/`improve_in`, `craft_for`/`craft_in`,
  `give`/`give_into`, `take`/`take_from`, `set_data`/`set_data_in`, `put_inside`/`put_inside_in`.
- **Mend.** CQ-27, after a reading of its own: this one read its outline.
- **The reading, 2027-01-02.** There are nine pairs: `take_slot` and `take_inside` too. Each container half has one caller outside the
  tests, `scripts/items.rs`, in the arm beside its player half. Under both is one function already (`mend_by`, `betters_at`, `destroy`,
  `write_data`, `inside::put`...). Eight differ only in whose slots they are: the owner, which slots are there, which are filled, what
  they take. That is now `Slots`, made in one place from a player or a container (`Whose`). `moves::Holder` is not that: it is an end
  of a move, and copies what it is given. `give` and `give_into` stay two: a player is given what fits, a container all or nothing.
- **Not cut.** One owner for every change of a stack is INV-23, and the rest of the file is what happens to stacks. What is long and apart
  has its file already (`actions`, `inside`, `moves`, `lying`). No second system.

### F-10 · Four checks of what is saved for a player · P2 · INFO

- **Where.** `game_persistence/src/database/players.rs:80`, `:107`, `:134`, `:161`: gauges, statuses, cooldowns, modes.
- The rule "once a tick, in the session it starts" is the same in all four, the rest is not. It guards against a lost or
  doubled save, so a fifth copy that forgets half of it costs a player's state. CQ-24.

### F-11 · The instructions pass the size they set themselves · P1 · REVIEW

- **Evidence.** `AGENTS.md` is 33,566 bytes, past the 32 KiB that Codex reads by default, alone. `docs/agents/KIT.md` says that
  the root file and the longest crate file pass it together "by a few KiB": with `game_client/AGENTS.md` they are 55,334.
- **Why it matters.** What is past the cap is not read: the end of `AGENTS.md` is "Definition of done", "Do not" and the
  skills. The command table takes most of the file, with the options of commands that agents may not run.
- **Mend.** CQ-16.

### F-12 · Pages that no longer say what is · P1 · INFO

- `docs/specs/quality-report.md`, "What may fail the CI": says that most domains of the client and the server are in one
  group each. Since the orders of 2026-12-30 and 31 that is no longer so.
- `MOSSHOLM_CODE_QUALITY.md`, "Existing work": 68 allowed pairs. There are 4.
- `CLAUDE.md` says that a hook runs `cargo check` at the end of a turn. The owner's settings turn it off, as the rule
  against compiling wants; the page should say so.

### Looked at, and left alone

| What | Measure | Why it stays |
|---|---|---|
| `About::of` (`scripts/commands.rs:101`) | 263 lines, cyclomatic 95, **cognitive 1** | A table written as a `match`. The best argument against a limit on cyclomatic complexity |
| `Mind::begin_step` | 299 lines, twice as long in four days | One subject, one arm a step; the long arms already have a `begin_*` of their own. The next step that is added takes its body out with it |
| `LookCheck::kind` | 364 lines | One rule a widget, no state shared between arms |
| `run_scripts` | 676 lines, 36 values injected, most inside tuples | It owns the order of events and effects (CQ-02). Counted parameters say 16: tuples hide the rest from Clippy too |
| `settle_edits` | 219 lines, cognitive 12 | The order of the mechanisms, by hand, as `game_server/AGENTS.md` asks |
| `script_api/description.rs`, 3,297 lines; `BlockCounters`, 76 fields; `UiTheme`, 52 | | Declarations |
| `Creatures` (38 fields) | `creatures.rs:360` | Private fields with one owner. Many are queues of one tick: group them when a change needs it |
| `read_block_files` in the client and the server | Word for word | Both say why: `game_content` does no I/O, and neither crate may name the other. A crate for twenty lines costs more |
| `pace` in `game_content/src/creatures.rs` and `creatures/rules.rs` | 102 shared windows | Looks copied and is not: the server cuts `EatItem` in two steps, and only the first one walks |
| `mesh_surface_tile`, `arrive_sky`, `place_formations` | Cognitive 91 to 140 | Algorithms on a hot path, with golden results. No change without a bench and a reason |

No P0 defect of correctness was found in what was read. That is no proof for what was not.

## 7. The design

Five parts, each an addition to something that is there.

```
 while working        quality diff            what this change does, and since a week    advises
 before the push      text checks of xtask    code map, order, names, environment        block
 after the change     cargo xtask all         all of it, then the quality report         owner's command
 before the merge     reviewer, maintainer    read target/quality/diff.json              advise, the author answers
 after the push       CI                      the same checks, each told apart           blocks
```

- **The memory of debt is git.** No file lists the long functions: thirty agents would fight over it, and it would be written again
  to go green. The report reads what the function was a week ago.
- **One place for each exception**, the one its rule has.
- **A number advises, a rule blocks.**

## 8. Metrics, limits and levels

### What is measured

| Metric | Verdict | Why |
|---|---|---|
| Length of a function | Keep, 200, and growth over 7 days (new) | Easy to check, hard to cheat. 34 shipped functions |
| Branches | Keep, as a count | Tells growth of a list from growth of logic |
| Nesting | **Add**, told from 6 levels | 6 functions today. The existing scan can count braces of control words. Nearly independent of length (rank correlation 0.28) |
| Cyclomatic | No | A `match` of 95 flat arms is the easiest code there is. 302 functions pass 15 |
| Cognitive | No, not in the tool | Ranks well, but length and nesting together find the same ones. A third number to explain |
| Length of a file | Keep, 1,200 | 17 files. At 800 there are 41, most of them one subject |
| Fields of a struct | Keep, 15, told when a change gets there | 98 structs; 30 are files or wire formats |
| Parameters | Clippy, where there is no Bevy (CQ-17) | 103 systems pass 7, by nature. 20 other functions do |
| Links, ways round | Keep; blocks through `deps-check` | Right every time it says no |
| Same code | Keep whole functions, **add** runs of 45 tokens (CQ-18; 60 was the plan, and F-10 has 48) | Found F-03, F-05 and F-10, which the report cannot see |
| Public items | No | `unreachable_pub` and private modules do it better, and a `pub(crate)` count says nothing |
| How often a file changes, and with which | P3, on demand (CQ-28) | Useful to choose what to read, useless on one change |
| Cohesion (LCOM and others) | No | Rust splits `impl` blocks and Bevy splits state over resources: the number would be noise |

### The limits that were asked about

| Proposed | Would point at | Kept |
|---|---:|---|
| Function 80 lines | 339 | No: p95 is 98 in systems, 108 in the loaders of content |
| Function 150 lines | 70 | As the start of watching growth, not as a signal |
| File 800 lines | 41 | No, 1,200 |
| Struct 20 fields | 48 | No, 15, on change only |
| Cyclomatic 15 | 302 | No |
| Nesting 5 | 36 | 6 |
| Parameters 7 | 123, of which 103 systems | Only in crates without systems |

### By kind of code

| Kind | p95 / p99 lines | Read it so |
|---|---:|---|
| Bevy systems (975) | 98 / 204 | Length counts; parameters do not. More than ten: ask which of them another system could own |
| Registration (`plugin`, 309) | 55 / 137 | Flat lists. Growth without branches is INFO |
| Loading and judging content (352) | 108 / 290 | The worst kind, and the one that grows: 10 of the 34. One `match` arm or one helper for each kind |
| Algorithms (`game_voxel`, `game_worldgen`, `game_sim`, 1,548) | 57 / 107 | A long one may be right. Never cut without a bench |
| Wire, save and file formats, generated code | | Not judged by size. Formats have their own check |
| Tests (12,516) | 54 / 94 | Never a signal |
| `xtask` (605) | 64 / 124 | As shipped code |

### Levels

| Level | Meaning | What it asks | Examples |
|---|---|---|---|
| INFO | True, and maybe of no interest | Nothing | A flat list that grew; a long function that was touched, with its length; a file past 1,200 |
| REVIEW | Look, then say yes or no | One sentence in the commit message if it stays | Past 200 lines; 30 lines more in 7 days, for a function past 200 or with more branches, once every 30 lines; nesting of 6; a copied run; a new link between domains |
| IMPORTANT | Two REVIEW signals at one place, or a finding of a reviewer with its consequence | Mended or answered before the merge | Past 200 lines with a new domain named from it |
| BLOCKING | A rule is broken, the same answer every time | Mended, or an exception in a change of its own | `deps-check`, Clippy, formats, generated files |

No signal of shape is BLOCKING.

### What the new signal would have said

Tried on history: existing functions, 150 lines or more now, 30 more than at the start of 2026-12-30. It names 14, all
most of them over several commits. Two are flat lists under 200 lines (`screens::plugin`, `insert_scripts`): INFO. Twelve are
REVIEW, first `begin_step`, `creatures/load.rs` `step`, `Skin::spawn`, `answer_touches`. That is four a day, for about a hundred
commits a day. Three of the twelve got no harder to follow (`wit::write`, `Hands::work`, and `load_items`, longer and simpler): likely
noise. Whether the others deserved a look was judged for `begin_step` and `kind` only: CQ-13 reads the rest before it is kept.

Compared with the first day alone it misses `load_packs`, cut inside the window and grown since. So the comparison is with the shortest of one commit a day,
not with the first.

## 9. God modules

A module is looked at when **three** of these meet, and the report or the reviewer can say each:

1. long, or wide, or grown over the week (report);
2. named in commits of unrelated subjects (`git log` of the file);
3. a new domain named from it (report);
4. groups of functions that share no field (reading);
5. its tests need most of the server to start (reading).

Extraction is asked for only with a second reason: a rule written twice, or a caller that needs one part alone. That is the
bar the fifteen extractions of 2026-12-30 used, and it left `settle_edits`, `step_player` and `Creatures` alone for good reasons.

What is extracted has one owner, takes what it needs as arguments, stays below its callers in the order of the domains, adds no
`pub`, no trait and no context object that carries every service. In Bevy: a `SystemParam` groups what is *always* used
together (`ItemSystem`), never what one system happened to need.

Registries, dispatchers and `startup.rs` name everything by nature. The question there is only whether a **rule** has settled
in them: an arm that decides, rather than hands over.

## 10. The maintainability reviewer

**A second agent, not a longer first one.** `reviewer` already carries security, formats, determinism and modding, and is told to
leave style alone. Two readers with one question each find more than one with two, and this one need not run each time.
The plugin `pr-review-toolkit` has general agents; none knows the order of the domains, the report or what was decided here.

**When.** At the end of a branch, if the report holds a REVIEW signal, or the change adds a module, or a `pub` to a crate's root.
Not for content, docs, tests, or a change without a signal. That is a fact the author reads off the report, not a judgement.

Draft of `.claude/agents/maintainer.md`:

> Reads a change for what it will cost later: whose responsibility it is, what it copies, what it ties together. Not for bugs,
> security or mods (`reviewer`), nor for style.
>
> Read `target/quality/diff.json` (say so and stop if it is missing, `complete: false`, or of another commit), the
> `AGENTS.md` of each crate touched, and "Looked at, and left alone" in this page. Then read each changed function whole, its
> callers, and its neighbours in the module.
>
> Answer from the code: (1) Does it belong here, or in a domain that owns the subject already? (2) Does it bring this module a second
> reason to change? (3) Is there something that does this, here or under another name? Search by what it does and by its types.
> (4) Is a rule written twice? Would one place keep order, error text and ownership? (5) Who uses the abstraction today? One user is
> a question, none is a finding. (6) What could be taken out with the same behaviour? (7) What does it newly tie together, and could
> it be an argument? (8) Can it be tested without starting the rest? (9) What would the next change of this kind touch? Count the
> files. (10) Does it allocate, copy, lock or sweep where it did not, in a tick, a frame or a chunk? Does it keep determinism?
> (11) Is everything that is `pub` used outside?
>
> A finding needs a `file:line`, the change that will go wrong or cost more because of it, and a smaller alternative in two lines.
> Without the second it is a taste: leave it out. At most five. No rewrite beyond what the change touches. "Nothing to say" is a
> good answer, and often the right one.

**Is it worth it?** Run on five merged branches first, three with signals and two without. Kept if the owner finds half of its
findings true and useful, and if it says nothing of the two others. Else removed.

**The trial, 2027-01-01.** Two commits, as features land here in one commit. Each agent had the tree of that day, the patch and the report,
and not this page. Every finding was then looked up in the code, nothing was run.

| Commit | Report | Findings | True | Worth mending |
|---|---|---|---|---|
| `a974a6d9e`, creatures that bring others | 5 REVIEW | 5 | 5 | 4 |
| `794e5a766`, statuses that end themselves | none | 1: the rule of the gauges is written twice, and the two differ | 1 | 1 |

So it did not keep quiet of the change without a signal, and was right: the copy is written in other words, which the report cannot see. That it
can say nothing was never seen, and five is the most it may give: if it starts to fill its list, it goes. One reading costs about 165,000
tokens, so the owner kept it without the three others.

## 11. Debt

- **A change that touches a function past 200 lines** does not leave it with more branches, or says why in its message
  (`Kept long: ...`). It need not shorten it.
- **Existing debt stays in sight**: every long function that is touched is told with its length, as INFO, signal or not.
- **Mended in passing** only where the change is: a file the change does not need is another commit.
- **An exception to a rule** is written beside the rule, with its reason, what it covers and when to look again, in a commit
  apart from the one that needs it. `#[expect]` disappears by itself: the compiler says when it no longer serves. `deps-check`
  already refuses a line whose link is gone.
- **Nothing is written again to go green.** There is no baseline to write. References stay under INV-15.

## 12. Lints

Cargo lets a crate inherit the workspace's lints or have its own, not both. So a narrower rule goes at the top of `lib.rs`, as
`game_protocol` does for `indexing_slicing`.

| Lint | Today | Proposal |
|---|---|---|
| `too_many_arguments` | Allowed everywhere; 17 places already say `#[expect]` with a reason | `#![warn]` in the crates where no system passes seven: `game_voxel`, `game_content`, `game_worldgen`, `game_persistence`, `game_protocol`, `game_script`, `game_net`, `game_work`, `game_profiler`. Functions past 7 without a reason: 4 in `game_content`, 2 in `game_voxel`, 1 in `game_worldgen`. `game_sim` has systems, yet only 3 functions pass, all with a reason: include it |
| `type_complexity` | Allowed everywhere | The same crates. How many places: unknown, only Clippy can say. **Counted on 2027-01-01 by its own sum: about 45 pass its limit, most of them tables of tests, rows read from the database and closures. None would be a defect, so it stays allowed** |
| The same in the client and the server | | Leave allowed: 102 systems would each need an `#[expect]` that says "a system" |
| `indexing_slicing` | `game_protocol`, `game_content::snapshot` | Add it in the modules of `game_server` that read messages: `intents.rs` has no indexing today. Not in the whole crate: 62 places, most on fixed arrays or whole slices |
| `cognitive_complexity`, `too_many_lines` | Off | Leave off: the first is a retired measure of Clippy's nursery, the second has one limit for all kinds of code |
| `pedantic`, `restriction` as groups | Off | Leave off |

## 13. CI and workflow

| When | What | Who |
|---|---|---|
| While working | `quality diff`, `rustfmt` | Agent, if decision 1 is yes |
| Before the push | `codemap`, `deps-check`, `env-check`, `engine-names`, `modding-surface`, `pack-reference` | Agent, same |
| After a change | `cargo xtask all`, which ends with the quality report | Owner |
| After the push | The workflow, then `python tools/ci/errors.py` | CI, agent |
| Each week | `long-tests`; the trend (CQ-29) | CI |

- **Why the cheap checks are cheap.** `xtask` has no dependency. Those above read text and call `cargo metadata`: they build
  `xtask` and no engine. `families`, `grow`, `config-template` and `script-api` build game crates, and stay the owner's. Measured on
  2027-01-01: 13 s the first time in a worktree, then 0.2 to 1.3 s a check, 2.5 s for `quality diff` over twenty commits.
- **Modes.** They exist: `all` writes, `ci` verifies and writes nothing, `check` is quick. No new one.
- **Formats.** The JSON exists. The text goes in the summary of the GitHub job as it is. No Markdown writer, and no comment on pull
  requests: work lands by direct pushes.
- **Resolved debt** is told already ("Long functions that got shorter", "Domains that no longer all do").
- **A failure says** what, where, why, and the command that shows it again. `deps-check` does; the code map says what to run and
  not why.

## 14. Agents

To add to `AGENTS.md`, in "Before writing a step":

> Find who owns the behaviour (`docs/CODEMAP.md`, then `LSP`), and search for something that does it already. Say in the plan
> which domain it goes in and why, and the simplest thing that works.

And in "Definition of done":

> Read your own diff, then `target/quality/diff.json`. Each REVIEW signal is mended or answered in one line of the commit message.
> What is not solved is said.

The rest of what was asked for is there already: no disabled check, no weakened test, INV-15, no unrequested refactoring, no claim of
a test that was not run. Saying it twice makes it weaker.

**To take out**: the command table keeps the command and its use in one line, and its details go to `docs/COMMANDS.md`. Target: under
24 KiB for `AGENTS.md`. Then `docs/agents/EVALS.md`, tasks T2 and T4, before and after.

## 15. Tests of the tool

The report has 42 tests already. What was asked for, against them:

| Case | State |
|---|---|
| God module | To write: three signals at one file give IMPORTANT |
| Large and cohesive; large declaration | To write: INFO at most |
| Bevy system with many dependencies | To write: nothing |
| Function cut in two for show | `a_long_function_that_is_cut_is_told_as_such`; to write: the parts nested in one context stay visible by its fields |
| Duplicated rule | `a_rule_written_a_second_time_is_told_once`; to write: a copied run inside two functions, and the two false friends, a closure in its own function and a list of `match` arms |
| Mathematical algorithm | To write: length told once, no more |
| Generated code | `what_is_not_measured_is_named_or_counted` |
| Cycle | `a_way_round_without_a_mutual_pair_is_told_whole` and others |
| Justified exception | `order.rs`: `a_new_link_that_goes_up_is_refused_until_it_is_listed`, `a_link_that_is_gone_leaves_the_list` |
| New, existing, resolved regression | The first two are there for one change; to write: over a week, one that crept, one cut inside the window |
| Same result on Windows and Linux | Runs in both jobs of the CI. To write: a path with `\` and a file with CRLF |

Figures to publish with CQ-13 and CQ-18, on the ten commits of `quality-report.md` and ten since: signals, those not worth a look,
and what a reader found that the tool did not. First figures: 17 of 25 not worth a look with the limits before 2026-12-30; at least
3 of 12 for the new signal (section 8).

Of the 45 largest copied runs that identical tokens find, about a third are a closure inside its own function, or the component lists of
F-07. They are left out before anything is told.

## 16. Backlog

Size: S one file or two; M one module and its tests; L several.

### P0

**CQ-11 · A green main branch**
- Problem and evidence: F-01.
- Solution: one branch that does only this, from the failures of one run, in this order: Clippy, generated files, tests on Linux, then
  Windows. Meanwhile `tools/ci/errors.py` marks each error that the last run over before had too: an agent sees at once if it is its own. Once green, a red job is mended or reverted before other work is pushed.
- Touches: what fails; `tools/ci/errors.py` and its tests. Depends on: nothing. Size: S, three tests as of `48f194875`.
- Done when: three runs in a row pass, and a push that breaks a test is named by the script.
- Check: `python tools/ci/errors.py --wait all`. Performance: none.

**CQ-12 · Cheap checks before the push, each told apart in the CI**
- Problem and evidence: F-01; 20, 5 and 2 failures of 40 runs that a check of text finds.
- Solution: (a) `AGENTS.md` lets agents run the named text checks; (b) in the job `architecture`, each step runs even if one before it
  failed (`if: ${{ !cancelled() }}`); (c) `pack-reference --check` joins it, and `script-api --check` the job `generated`.
- Touches: `AGENTS.md`, `.github/workflows/ci.yml` (protected). Depends on: decisions 1 and 2. Size: S.
- Done when: a run with a stale map still says what the budgets and the licences are; a week later the map fails fewer than one run in ten.
- Check: the run itself. Performance: none.

### P1

**CQ-13 · Growth over a week**
- Problem and evidence: F-02.
- Solution: `quality diff` also reads one commit a day of the last seven, the changed files only, and compares each function that the change
  touches with its shortest length there. Adds nesting, and the levels of section 8.
- Touches: `crates/xtask/src/quality/`, `quality-report.md`. Depends on: nothing. Size: M.
- Done when: on `0afcf20` it asks about `load_packs` (`5103cb8` was written here first: it adds six lines, and takes it past no step);
  on `d57008bf1` it gives no more than three signals it did not give; the whole report stays
  under 10 seconds more on the owner's machine; without seven days of history it says so.
- Check: `cargo nextest run -p xtask --locked`; `cargo xtask quality diff --base 5103cb8^ --head 5103cb8`. Performance: none in the game.

**CQ-14 · The report where it is read**
- Problem: section 5. Solution: last step of `cargo xtask all`, which it never fails; in the CI, a step that prints it in the job's summary.
- Touches: `all.rs`, `ci.yml`. Depends on: CQ-13 for the levels; decision 2. Size: S.
- Done when: `all` leaves a fresh `target/quality/diff.json`, and a base that is missing is one line, not a failure.
- Check: `cargo xtask all`. Performance: none.

**CQ-15 · The maintainability reviewer, and a reviewer that sees the change**
- Problem and evidence: F-08, section 10. Solution: `.claude/agents/maintainer.md`; one line in `reviewer.md` to take its list of files from
  `diff.json`; one line in `CLAUDE.md` for when.
- Depends on: CQ-12 (a) or CQ-14. Size: S. Done when: the trial of section 10 is written down, with the owner's verdict. Performance: none.

**CQ-16 · Shorter instructions**
- Problem and evidence: F-11, F-12. Solution: section 14; the stale sentences of F-12 corrected.
- Depends on: decision 1, for what the table says. Size: M.
- Done when: `AGENTS.md` is under 24 KiB, no rule is lost (list each one moved), and the two tasks of `EVALS.md` do no worse.

**CQ-17 · Lints where there is no Bevy**
- Problem: `Cargo.toml` allows two lints everywhere for a reason that holds in three crates. Evidence and solution: section 12.
- Touches: `lib.rs` of ten crates, seven functions. Size: S. Done when: Clippy passes, and a helper of eight parameters in `game_voxel` fails it.
- Each `#[expect]` gives its reason; no parameter struct is made to please the lint. Check: `cargo clippy --workspace --all-targets --locked -- -D warnings`.
  Performance: none.

**CQ-18 · Copied runs**
- Problem and evidence: F-03, F-05, F-10, none of which the report can see. Solution: 60 tokens in a row, the same in two shipped functions, one
  of them touched by the change; not inside one another, not lists of patterns. REVIEW, never more.
- Touches: `quality/scan.rs`, `compare.rs`. Depends on: CQ-13 (levels). Size: M.
- Done when: it finds the three above on the commits that brought them, and at most one in three of its signals deserves no look on twenty
  commits. Else it is not merged. Check: as CQ-13.

**CQ-19 · One way to order domains**
- Problem: two mechanisms for one rule; `mutual_domains.txt` has 4 lines left and does not see longer ways round.
- Solution: an order for `game_persistence`, `game_worldgen`, `game_bots`, then the others with more than one domain; the 4 pairs become `up` lines
  with a reason, or are cut. Then `mutual_domains.txt` and its code go.
- Touches: `deps_check/`, `INVARIANTS.md` (INV-11), `quality/cycles.rs` (`is_pair`). Size: M.
- Done when: `deps-check` has less code than before and refuses a way round of three domains in `game_persistence`. Check: `cargo xtask deps-check`. Performance: none.

### P2

Each is one commit or two, a test of today's behaviour first, no gameplay, byte or message changed.

| Item | Problem | Solution | Touches, size | Done when | Check, performance |
|---|---|---|---|---|---|
| **CQ-20** own player of a command | F-03 | A `SystemParam` in `commands` that holds the sessions and two read-only queries, and answers the entity for a call. Commands keep their own words for a refusal | `game_server/src/commands/`, M | The closure is written once for commands; the second-link test covers all thirteen | `-E 'package(game_server) and test(commands::)'`; none, a command is rare |
| **CQ-21** packs in order | F-04 | One list of the packs in load order, each with its source, manifest, blocks and tags; each step maps over it | `blocks/packs.rs`, M | No `zip(&dirs)`; content hash, ids, and the order of errors of a pack with two faults unchanged | `-E 'package(game_content)'`; start-up only |
| **CQ-22** a rule for each state | F-05 | One function that gives, for a type, its ids and the first id of each state. Each mechanism keeps its own table | `mechanisms/`, M | The comment on older content is there once; a test with two ids for one state | `-E 'package(game_server) and test(mechanisms::)'`; start-up only |
| **CQ-23** readers of the records | F-06 | A small type for a place in `records`, with one method that gives what is new and moves on | `edit.rs`, `edit/frame/`, S | No reader sets its place by hand; a record added between two reads is seen once by each | `-E 'package(game_server) and test(edit::)'`; in the tick: no allocation, `bench-world` before and after |
| **CQ-24** saves of a player | F-10 | One helper for "once, in its session", used by the four | `database/players.rs`, S | The four messages unchanged, a test for each refusal | `-E 'package(game_persistence)'`; one look-up as today |
| **CQ-25** lists of components | F-07 | `type_connects` and `state_shapes` name what they read, then `_`; `scope` and `problem` stay whole | `game_content`, S, needs the owner's yes | A new component touches two lists, not four | `-E 'package(game_content)'`; none |
| **CQ-27** `ItemSystem` | F-09 | First a reading, written down: what the seven pairs share, who calls each. Then perhaps one path for "a holder", which `moves::Holder` may already be | `inventory/system.rs`, L | A decision with evidence; INV-23 untouched, one system | `-E 'package(game_server) and test(inventory::)'`; in the tick |

CQ-26 is no work item: it is the rule for `begin_step`, `kind` and `load_items`. The next change that adds an arm takes its body out with it.

### P3

- **CQ-28 · `quality hot`.** Files by commits times branches, over a window, and what changes with what. On demand, no history kept. S. Done when it
  gives section 3's table in under 30 seconds.
- **CQ-29 · The trend.** One line a week in a file of the weekly run: the row of section 3. Only if somebody has looked at CQ-28 twice. S.

## 17. Order, acceptance, risks

**Order.** CQ-11 and CQ-12 first, together. Then CQ-13, CQ-14, CQ-15, each reviewed alone. CQ-16, CQ-17, CQ-19 beside them, in separate
worktrees: they share no file but `AGENTS.md`. CQ-18 after CQ-13. P2 when its domain is open anyway, CQ-20 and CQ-21 first. Gameplay goes on throughout.

**The whole is accepted when**, a month later: the main branch is green more often than not and a red job has an owner; the share of lines in
functions past 150 is no higher than 6.6 %; no function passed 400 lines without a sentence that says why; the reports were read, which the
commit messages show; and nobody had to write a baseline again.

**Performance.** P0, P1 and P3 touch nothing that ships. In P2, only CQ-23 and CQ-27 are in a tick: three runs of each build in turn, same world
(`bench-world`, `fly-bench --world ... --still`), p95 and p99 of the tick. Nothing proposed adds a system, an event, a lock, a virtual call or a
hash. The algorithms of meshing, light, generation and physics are left alone.

| Risk | Answer |
|---|---|
| The CI stays red and all this stays paper | CQ-11 is first, and the rest does not pretend to block before |
| The new signals are noise | Each has a figure to reach before it is merged; two are dropped if they miss it |
| Agents answer every signal with the same sentence | The second reviewer reads the sentence; it is the thing to look at after a month |
| Extractions that only move lines | Two reasons are needed, not one (section 9) |
| The text scan is fooled by new syntax | It says "unknown" today, and agreed with a parser on the lengths compared |
| The instructions lose a rule as they shrink | CQ-16 lists each one moved |

### Rejected

| Approach | Why |
|---|---|
| `syn` or tree-sitter in `xtask` | The scan agrees with a parser on what it measures. `xtask` has no dependency, which is why its checks are cheap |
| `rust-code-analysis`, `cargo-geiger`, `cargo-modules`, SonarQube and the like | They measure a state, not a change; know nothing of tests against shipped code, or of our domains. One more thing to install and keep |
| A Clippy limit on length or complexity that fails | `About::of`: 263 lines, cognitive 1. It would be met by cutting tables in pieces |
| A file of accepted long functions, which only shrinks | Written by thirty agents at once, conflicts at each merge, and is written again to go green. Git knows already |
| A score for the repository | Says nothing that can be mended |
| One reviewer for everything | Section 10 |
| A hook that runs the report after each edit | Hundreds of runs for one reading |
| A month of cleaning | The share of long code has not moved in nine days. What is needed is that it stays so |
| Splitting `startup.rs`, `settings.rs`, `description.rs` | Long because there is much to declare |

## 18. Decisions for the owner

1. **May agents run the checks of `xtask` that only read text** (`quality diff`, `codemap`, `deps-check`, `env-check`, `engine-names`,
   `modding-surface`, `pack-reference`)? They build `xtask`, never Bevy. **Yes, 2027-01-01**: CQ-12 (a) is written in `AGENTS.md`.
2. **May `.github/workflows/ci.yml` change** as CQ-12 and CQ-14 say? **Yes, 2027-01-01.**
3. **Is it agreed that no measure of shape fails the CI?** **Yes, 2027-01-01**, and to ask again in a month.
