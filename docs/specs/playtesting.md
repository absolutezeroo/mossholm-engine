# Automated playtesting: reports, replays, CRAFT-01

The guide is `docs/design/gameplay/MOSSHOLM_AUTOMATED_PLAYTESTING.md` (its ids: QA-01 to QA-13, CHEST-01...). This is
what is built of it, in order, accepted by the owner on 2026-12-29.

| Step | Content | State |
|---|---|---|
| P0 | CHEST-01: two players, one stack, a cut link, a restart (`tests/connection/chest.rs`) | done 2026-12-29 |
| P1 | What a case leaves: manifest, trace, report, world (`tests/connection/support/evidence.rs`; QA-04) | done 2026-12-29 |
| P2 | `cargo xtask qa issues` and `qa replay` (QA-04, QA-05) | done 2026-12-29 |
| P3 | What two cases share, in `support/pair.rs`; the check of the stored stacks as a balance of several items | written 2026-12-29 |
| P4 | CRAFT-01: a full inventory, a hopper at work, a tool's last use, a grid closed or cut off (`tests/connection/craft.rs`) | written 2026-12-29 |
| P5 | BREAK-01, which the guide does not have: two players, one block, a tool at its last use (`tests/connection/breaking.rs`) | written 2026-12-29 |

Not in it: cases made from the packs, exploration, reduction, a coverage ledger, campaigns, what a player sees and
hears (QA-06, QA-08 to QA-13), a server killed rather than closed (`game_persistence`'s kill tests), and a scenario
format, which comes with A9 of `ai-control-and-bots.md` once two cases show what it must say.

## A case

A test of the binary `connection` that plays real clients against the real server. It owns a `Case`, declared before
whatever holds the world's files, and tells it where it is: `Prepare`, `Play`, `Settle`.

| Verdict | When |
|---|---|
| `passed` | the test ended |
| `failed` | a rule was judged and is broken (`Case::judge`, `Case::check_total`) |
| `blocked` | a panic while preparing: nothing was tried |
| `inconclusive` | any other panic, a wait past its deadline included: it proves no defect by itself |

Its two players are a `Pair` (`tests/connection/support/pair.rs`): what they send goes through it, so that the trace has
it; `cut` stops one's link without a word; `close` lets both leave and closes the file. Its server has the rules of the
blocks that hold, show and move stacks (`NetOptions::container_rules`), which the harness of the other tests leaves out.

Where a stack is in the end is read in the rows of the closed file, by the test's own SQL: a check that went through
the server's code would share its mistakes. A case says what there must be of each item (`Expected`): what there was,
more what it made on purpose, less what it used; and where, when one place alone is right.

## What it leaves

`target/qa/last/<test>/` at every run, `target/qa/runs/<test>-<ms>-<pid>-<n>/` when it did not pass. Never sent anywhere:
throwaway worlds and made-up players only.

- `manifest.json`: `format`, `case`, `operation`, `parameters`, the test by its `package`, `binary` and `test`, `commit`
  and `modified`, `protocol`, `content` (the hash the server announced), `seed`.
- `trace.jsonl`: one line for each thing sent, told, held, cut or read: `tick`, `who`, `did`, `what`. Stacks are named by
  their rank in the trace and the ticks inside a message are left out, so two runs read the same.
- `report.json`: `at_ms`, `verdict`, `issue`, `stage`, `waited_for`, and for a broken rule `severity`, `rule`, `item`,
  `shape`, `when`, `expected`, `found`.
- `world.sqlite`, unless the database was still open (`world_kept`).

**The issue** is the name that runs which ended the same way share: `rule/operation/item/shape`, for example
`inventory.closed_total/container.take/mossholm_survival:iron_ingot/duplicated`; for a run that broke no rule,
`verdict/operation/what was waited for`. No world, place, tick nor id in it.

## Where it departs from the guide

- **No shared `issues.jsonl`**: nextest runs each test in a process of its own, and all would write it. Issues are
  grouped when they are read.
- **A replay plays the case again** rather than its messages: the case is a script with a fixed seed on a new world.
- **No `first_bad_tick`**: a test cannot read what the server's containers hold, so it would be made up. `when` says which
  look found it.
- **No cursor in the count**: the server has none, a stack held by the pointer is in its slot until the action.
- **The trace is written at every run**: a test may not read a variable that would ask for it (INV-22), and a run that
  passed is what a failure is compared with.

## Reading and replaying

`cargo xtask qa issues` groups the runs kept by issue, the most frequent first, with the first and the last run and the
commits. A folder it cannot read is named and fails the command. It closes and deletes nothing: `target/qa/runs/` is
emptied by hand.

`cargo xtask qa replay <run folder> [--times N] [--migrated]` runs that one test again, on a new world each time:

- it reads what the test left, never whether nextest calls it a success; a report older than the attempt, or none, stops
  the replay (not built, not found, killed);
- an attempt counts only if it ends in the same issue; another failure is listed apart;
- once the content's hash or the protocol changed, it stops there as incompatible, unless `--migrated`;
- it prints the first line that differs for each of those the trace speaks of, against the first attempt that did not end
  the same way, or the first one. Neither the ticks nor the order between two of them are compared: both may move without
  anything being wrong;
- it adds a line to `replays.jsonl` in the run's folder. The runs its attempts left are listed there, and `qa issues`
  counts them apart: replaying makes no new occurrence.

## CRAFT-01

| Test (`craft::`) | What must be true |
|---|---|
| `as_many_are_made_as_there_is_room_for` | eight asked, room for three: three logs go, twelve planks come, the client is told three and `NoRoom` |
| `a_hopper_and_two_players_share_what_there_is` | the same while a hopper empties the chest the guest takes from: what the guest asks on an old view is refused whole, no log is lost nor made twice, and the hopper goes on after the restart |
| `the_last_use_of_a_tool_makes_one_and_leaves_what_it_leaves` | the product is made, the bottle left empty, the tool worn out, and a second try makes nothing |
| `without_room_the_last_use_is_not_spent` | nothing is taken, worn nor made |
| `a_grid_closed_without_room_falls_into_the_hopper` | what lay in the grid falls at the player's feet, and the hopper brings all of it to the chest |
| `a_grid_cut_off_is_given_back_when_its_player_returns` | it is saved with its player, and in its inventory at the next session |

Each ends as CHEST-01: the file read, the world opened again by both, the file read again. No shipped recipe wears a tool
nor leaves anything, so the two tests of the last use add a recipe of their own; every shipped tool can be mended, so
its last use leaves it worn out rather than gone.

## BREAK-01

`breaking::a_block_broken_by_two_goes_once_and_wears_one_tool`. Each player has a tool with one use left (written in the
closed file between two sessions: `wear_out`), both mine the same block and break it in the same tick. One is accepted,
whichever the server hears first; its tool is worn out and the other's is as it was; the block gave one item; each
client is told once that it went. The file is read, the world opened again by both, the file read again: the block is
gone, and the tools as they were left.

What a run of the edits notes for the systems after it (the use owed, the block gone and by whom, the sounds) is
pinned without a network by `edit::systems::paid_tests`.
