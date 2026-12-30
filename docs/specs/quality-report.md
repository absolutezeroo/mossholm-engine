# The quality report

What is built of CQ-08, CQ-09 and CQ-10 of `docs/design/architecture/MOSSHOLM_CODE_QUALITY.md`.

`cargo xtask quality diff [--base REVISION] [--head REVISION]` says what a change does to the shape of the code. It is
to read: it fails for nothing it finds. What must hold is checked where it was (`deps-check`, clippy, the tests).

| Step | Content | State |
|---|---|---|
| R1 | The comparison of two revisions, printed and written in `target/quality/diff.json` (CQ-09) | written 2026-12-30 |
| R2 | The ways that domains lead round to one another, against those of before (CQ-08) | written 2026-12-30 |
| R3 | The ten changes below read, false alarms and misses noted (CQ-10) | to do, by the owner and an agent |
| R4 | What of it fails the CI, if anything | after R3 |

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
  number changed (`#[cfg]` variants), a domain that may be another one renamed.

## What it points at

| Signal | When |
|---|---|
| long function | shipped, goes past 200 lines, or had more and gets 30 or more; new or moved, more than 200 |
| long file | shipped, more than 1,200 lines and longer than it was; with its longest function and its tests |
| wide struct | shipped, 15 named fields or more and more than it had: everything moved into one value |
| same code twice | a function the change wrote, of 8 lines of code or more, that is another's word for word |
| new link | a domain names another for the first time; with the functions of those modules that got branches |
| ways round | a group of domains that all lead to one another is new, grew, or joins two; with the shortest way |

A group that was there stays listed and is no alarm, nor is a long file that was not touched. Two domains that name each
other are the business of `deps-check`; the report only recalls it.

A rule written twice in two different ways, a responsibility in the wrong place and a needless layer are not seen: they
take a reader.

## Ten changes to read it on

One command each, `cargo xtask quality diff --base <commit>^ --head <commit>`. For each: what it pointed at that deserved
no look (false alarm), and what a reader finds that it did not say (miss).

| Commit | What it is | False alarms | Misses |
|---|---|---|---|
| `2ab465c25` | interface: what a mod's screen asks | | |
| `37d9e2bad` | interface, a pure extraction | | |
| `15782df60` | server, a pure extraction | | |
| `4070990b3` | simulation of creatures, with content and saves | | |
| `776218d08` | creatures again, with a migration | | |
| `d57008bf1` | modes: large, across every layer | | |
| `1209deee8` | the scripts' API, with its generated contract | | |
| `a4a9acce6` | content above all | | |
| `56320e143` | tests alone | | |
| `e670413ca` | links between domains cut and listed | | |

A signal may fail the CI later only if it is a rule: the same answer each time, and wrong each time it says no. A long
function is none. An exception to such a rule is written with its reason, who asked for it, what it covers and when to
look at it again, in a change of its own: never in the one that breaks the rule.
