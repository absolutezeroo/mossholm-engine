# The quality report

What is built of CQ-08, CQ-09 and CQ-10 of `docs/design/architecture/MOSSHOLM_CODE_QUALITY.md`.

`cargo xtask quality diff [--base REVISION] [--head REVISION]` says what a change does to the shape of the code. It is
to read: it fails for nothing it finds. What must hold is checked where it was (`deps-check`, clippy, the tests).

| Step | Content | State |
|---|---|---|
| R1 | The comparison of two revisions, printed and written in `target/quality/diff.json` (CQ-09) | written 2026-12-30 |
| R2 | The ways that domains lead round to one another, against those of before (CQ-08) | written 2026-12-30 |
| R3 | The ten changes below read, false alarms and misses noted, the limits set by them (CQ-10) | done 2026-12-30 |
| R4 | What of it fails the CI | nothing, agreed by the owner on 2027-01-01: see the end |
| R5 | What grew over a week, blocks deep in one another, what each signal asks (CQ-13 of `CODE_QUALITY_AND_MAINTAINABILITY.md`) | written 2027-01-01 |
| R6 | Runs of code copied among other lines (CQ-18) | written 2027-01-01 |

## What is compared

From the last commit that `--base` (`origin/mossholm/foundation`) and `--head` share, to `--head`: the working tree if
it is not given, with what is not committed. The older sources are written in a folder of `target/quality/` and taken
away again; the repository's index and worktrees are not touched. Without a base that git knows, nothing is compared:
the command fails, and the file says `complete: false` with no list at all.

The scan is that of the code map (text, no compiler), with a version number of its own in the file: two files of
different versions are not to be compared. It reads the Rust files of `crates/`. The other files that changed are
counted by kind, those that a command writes are named as generated.

- **Shipped code** is what the modules of the libraries and binaries reach, without what is under `#[cfg(test)]`.
  Everything else is **tests and tools**, counted apart and without signals.
- **A function** is known by its module, the `impl` or `trait` it is in, and its name. One gone and one come with the
  same code are one, moved or renamed; with 60 % of their lines in common, likely one. A length is then told as
  before, so that a rename hides none.
- **Branches** are the `if`, `while`, `for`, match arms, `&&`, `||` and `?` that are written, but for those in a macro's
  arguments. It is no measure of how hard code is to follow. A comment changes a length and never this count.
- **Unknown** is written as such: a function inside a macro, a signature the scan cannot end, functions of one name whose
  number changed (`#[cfg]` variants), a domain that may be another one renamed. The tests inside `proptest!` are read.

- **Depth** is how many `if`, `else`, `while`, `for`, `loop` and `match` the deepest line of a function is in. An `else if` is no
  deeper than its `if`, and what a condition holds is over before its block opens.

## What it asks

| Level | What it means |
|---|---|
| INFO | true, and perhaps of no interest: a long function that is touched, a long file, a flat list that grows |
| REVIEW | look, then mend it or say why it stays in the message of the commit |
| IMPORTANT | signals that meet: two kinds about one function, a function that grows as its module first names another domain, or three signals of several kinds in one file |

None fails the command. Those that ask the most come first.

## What it points at

| Signal | When |
|---|---|
| long function | shipped, goes past 200 lines, or had more and gets 30 or more; from 400, any new branch; new, more than 200. INFO: moved, or touched and still long |
| long function, over a week | shipped, 150 lines or more, 30 more than at its shortest in the last 7 days, and the change takes it past a multiple of 30. REVIEW past 200 lines or with more branches than it had then, else INFO |
| deep nesting | shipped, gets to 6 blocks in one another, or deeper |
| long file | shipped, goes past 1,200 lines, or had more and gets 100 or more; with its longest function and its tests |
| wide struct | shipped, gets to 15 named fields, or had them and gets 5 or more: everything moved into one value |
| number in the code | a constant with a number comes in the shipped code of `game_server` or `game_sim`, under a name and value that were not there: perhaps a pack should say it (`docs/MODDING_SURFACE.md`). Not one named `DEFAULT_`, `MAX_`, `MIN_` or `MOST_`: a setting or a bound |
| same code twice | a function the change wrote, of 8 lines of code or more, that is another's word for word |
| copied run | 45 words of code in a row or more, marks counted, that a function the change wrote has as another: a rule copied among other lines. Once for all that have it. Not code that moved, nor a list without a `;`, nor two copies changed alike |
| new link | a domain names another for the first time; with the functions that got branches in the modules that were there. A domain that comes is one line, with all its links |
| ways round | a group of domains that all lead to one another is new, grew, or joins two; with the shortest way |

Long functions that lost 30 lines or more are told too: a change meant to cut one shows that it did.

**The week is read in git**, one commit a day before the one compared from, for the files of the functions the change makes longer.
Nothing is kept in a file: thirty branches would write it, and it would be written again to go green. A function is followed by its
file and its name; its past stops where it had others, or where two had its name. With less than seven days of history, it is said.

A group that was there stays listed and is no alarm, nor is a long file that was not touched. Two domains that name each
other are the business of `deps-check`; the report only recalls it.

A rule written twice in two different ways, a responsibility in the wrong place and a needless layer are not seen: they
take a reader.

## Ten changes it was read on

One command each, `cargo xtask quality diff --base <commit>^ --head <commit>`, on 2026-12-30, with the first limits: any
line more in a file of 1,200, any field more in a struct of 15. The lengths were measured again by another script, which
found the same.

| Commit | What it is | False alarms | Misses |
|---|---|---|---|
| `2ab465c25` | interface: what a mod's screen asks | none | the file is named, not `element`, 437 -> 449 lines |
| `37d9e2bad` | interface, a pure extraction | none | `element` cut from 449 to 260 lines |
| `15782df60` | server, a pure extraction | none | `apply_edit_requests` cut from 294 to 201 lines |
| `4070990b3` | simulation of creatures, with content and saves | 5 of 7: files of 4 and 5 lines more, structs of 2 to 4 fields more | none seen; the two links it names are real questions |
| `776218d08` | creatures again, with a migration | 1 of 2: a struct of 1 field more | none seen |
| `d57008bf1` | modes: large, across every layer | 9 of 12: the same two kinds; 12 of its 18 links are those of new domains; tests renamed are said gone | `load_packs`, 408 -> 429 lines; `decode_preimage`, 559 -> 567 |
| `1209deee8` | the scripts' API, with its generated contract | 1 of 2: a file of descriptions | the file is named, not `run_scripts`, 698 -> 716 lines |
| `a4a9acce6` | content above all | none | `element` again, 311 -> 335 lines: under the limits, then as now |
| `56320e143` | tests alone | none | none seen |
| `e670413ca` | links between domains cut and listed | 1 of 1: a file of 4 lines more | none seen; it says which group the cut opened |

17 of the 25 signals deserved no look, all of them a little more of what was already large. The limits above are what
came of it, with the long functions followed more closely from 400 lines and those cut told. One thing stays as it
is: a short test that is renamed is told gone. The other, a function that grew by less than 30 lines at each change, is R5's.

What broke in `4070990b3`, a file of content that no longer loaded, is nothing the shape of the code could tell: that is
what the tests are for.

## The week, on twenty-two changes

Read on 2027-01-01: the ten above and twelve since. `load_packs` had grown by 248 lines in 31 commits that told nothing; `0afcf20` now
tells it. The first rule told a function at each change for as long as the week remembered it: eleven signals more on `d57008bf1`
alone. Told once every thirty lines, it is two there, and ten in all on the twelve changes measured again. Whether each deserved a look was judged
for `begin_step`, `kind`, `load_packs` and `load_items` only.

Lengths and depths were compared with those of a parser (tree-sitter) for the 26,063 functions of `48f194875`: every length is the same,
and three depths differ, where a `match` is inside a condition.

## What the copied runs were tried on

On 2027-01-01, with a script of the same rule before it was written in `xtask`, on commits of 2026-12-28 to 2027-01-01 drawn by lot.

- It finds the three copies that the plan names and nothing had told: whose player a command acts on (`beaf72cc5`, `b7214b1a8`), a rule
  for each state of a block (`f6becbf4a`), and what is checked of a save (`beaf72cc5`, `e8a880ab9`).
- At 50 words, 80 commits gave 11 signals, one of no interest: a rename made in two copies that were there. It is left out since.
- At 45, 40 other commits gave 2. The ten that had the most gave 22, four of them at most of little interest.
- It misses a rule written again in other words: the gauges of `statuses/swings.rs`, say. That takes a reader.

## What may fail the CI

Nothing, for now. A signal may only if it is a rule: the same answer each time, and wrong each time it says no. A long
function is none. The nearest to one is a new way round between domains, and `deps-check` refuses it already: the domains of
every crate have an order (`domain_order.txt`).

An exception to such a rule is written with its reason, who asked for it, what it covers and when to look at it again, in
a change of its own: never in the one that breaks the rule.
