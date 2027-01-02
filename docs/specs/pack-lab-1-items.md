# Pack lab 1: the items. Implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to
> implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `cargo xtask qa content [pack]` plays what the item files of any pack promise (stacks, wear, tools, what is consumed)
on the server's own rules, and lists what nobody checked.

**Architecture:** `game_content` keeps which sections each item's file says. A new domain of `game_server`, `pack_lab`, turns them
into checks, plays each on a *bench* (the whole `ServerPlugin`, no transport, one player whose link is made by hand) and fills a
ledger. An example and `xtask` are its command line, as for `creature-lab` and `loot`.

**Tech stack:** Rust, Bevy headless, RON. No new dependency.

**Spec:** [`playtesting.md`](playtesting.md), "The pack lab".

**Status:** done on 2027-01-02, but for the whole of `game_content`, still to run. The 23 tests of the lab and the 281 of `xtask` pass. `cargo xtask qa content`: 152 of the 223 checks of the game pack played, all passed; what is missing is listed there.

## Global constraints

- **Agents do not compile.** A step "Owner runs" gives the command and what must be seen (or the CI says it:
  `python tools/ci/errors.py <commit> --wait`); until then a commit says "not compiled". Tests are written before the code.
- English everywhere; no name of a game thing in engine code (`cargo xtask engine-names`): `tool`, `class`, `consumed`, never a pickaxe.
- No `unwrap`, `expect`, `panic!` nor `[i]` in `crates/game_server/src` outside tests. No `#[allow]`.
- Only a failed check makes the command fail. A hole is shown, never counted as a pass.
- What is expected is worked out by arithmetic in `pack_lab`, never by the function under test (`mining_outcome`, `actions::used`,
  `ConsumedKind`).
- `pack_lab` changes no rule of the game: no protocol version, no golden, no setting, nothing in the content hash.
- A new domain is one line of `crates/xtask/src/deps_check/domain_order.txt`, after `startup`.
- One commit a task, then a fast-forward merge into `mossholm/foundation`, no push.

## What changes since the design was told

- **Fuel waits for slice 2**: it is seen only in a block that makes recipes.
- **Wear is played at its two ends**, not over a whole tool: a new one, then one with two uses left. One use is added to the next by one
  line of code, and a tool of 1,500 uses would take minutes.
- **The example is a tool that exists**, `examples_hands:auger`, rather than a new one: two classes, 400 uses, no recipe asked of it.

## Review focus

1. **Uses that cost 0, or more than are left**: 0 wears nothing and is no check; more than are left is the last use, and the block still goes (task 4).
2. **An item that kills who consumes it**: the check reads the gauge before the player comes back, and the next check has a new player (task 5).
3. **A status given one time in two**: not judged, never told as a failure now and then (task 5).
4. **A pack without a mode where items are paid for, or without a block of a tool's class**: blocked with why, not failed (tasks 3 and 4).
5. **A panic in one check**: that one failed, named, and the others are still played on a new bench (task 3).

## Files

| File | Is responsible for |
|---|---|
| `game_content/src/items/sections.rs` (new), `items/load.rs`, `items.rs`, `blocks/packs/rules.rs` | The sections each item's file says |
| `game_server/src/pack_lab.rs` (new) | The domain: `PackLab`, `run_pack_lab`, which checks an item has |
| `game_server/src/pack_lab/ledger.rs` (new) | Checks, outcomes, counts, the text |
| `game_server/src/pack_lab/notes.rs` (new) | What a pack says in `tests/lab/` |
| `game_server/src/pack_lab/bench.rs` (new) | A server and its one player: give, mine, break, consume, read |
| `game_server/src/pack_lab/items.rs` (new) | The cases of the items |
| `game_server/src/pack_lab/tests.rs` (new) | The lab on small packs that are wrong on purpose, and on the shipped ones |
| `game_server/examples/pack_lab.rs` (new), `xtask/src/qa/content.rs` (new), `xtask/src/qa.rs` | The command |
| `content/examples_hands/tests/lab/wand.ron` (new) | The example |

---

### Task 1: an item says which sections it has

**Files:** create `crates/game_content/src/items/sections.rs`; modify `items.rs`, `items/load.rs`, `blocks/packs/rules.rs`; test in
`crates/game_content/src/items/tests.rs`.

**Interfaces:** produces
`pub struct ItemSections(BTreeMap<String, Vec<&'static str>>)` with `pub fn of(&self, item: &str) -> &[&'static str]` (empty for an
item without a file) and `pub fn is_changed_by(&self, item: &str, pack: &str) -> bool`, whether a file of `item_changes/` of that pack changes it; the field
`sections` of `ItemRules`, `item_sections` of `ServerRules`.

- [x] **Step 1: Write the failing tests**, with the small packs of `items/tests.rs`:
  - `the_sections_of_an_item_are_those_its_file_says`: those of
    `(durability: (max: 3), tool: (class: "m:cut", tier: 1, speed: 200))` are `["durability", "tool"]`; `()` has none; an item that only a block makes has none.
  - `a_section_that_another_pack_adds_is_there`: a file of `item_changes/` that adds `cooldown` gives `cooldown` too, and `is_changed_by` says that pack alone.
- [x] **Step 2: Implement** `fn said(file: &ItemFile) -> Vec<&'static str>` in `load.rs`, beside `ItemFile`, which is private to it. It
  takes `ItemFile` apart **without `..`**, so that a field more does not compile until it is named; `spares_blocks` counts when
  true, `tags` when not empty. Call it on `read` before anything is taken out of it, once the changes are laid over it.
- [x] **Step 3: Say in the `//!` of `sections.rs`** that it is the server's alone: neither in the snapshot nor in the content hash.
- [ ] **Step 4: Owner runs** `cargo nextest run -p game_content -E 'test(section)'`: passed on 2027-01-02; then the whole crate, still to run: no golden moved.
- [x] **Step 5: Commit**: "Keep which sections the file of an item says".

### Task 2: the ledger, and what a pack says of it

**Files:** create `crates/game_server/src/pack_lab.rs`, `pack_lab/ledger.rs`, `pack_lab/notes.rs`, `pack_lab/tests.rs`; modify `lib.rs`
(`mod pack_lab;`), `crates/xtask/src/deps_check/domain_order.txt` (`domain pack_lab` after `startup`).

**Interfaces:** produces

```rust
pub enum Outcome {
    Passed,
    Failed { expected: String, found: String },
    Blocked(String),
    Missing,
    /// The scenario of `tests/` that is about it, by its stem.
    Elsewhere(String),
    Excluded(String),
}
/// `thing`: `pack:name`; `check`: `section` or `section.cause`.
pub struct Entry { pub thing: String, pub check: String, pub outcome: Outcome }
pub struct Ledger(Vec<Entry>);          // sorted by check, then thing
pub struct Count { pub applicable: usize, pub exercised: usize, pub passed: usize }
impl Ledger {
    pub fn count(&self, check: Option<&str>) -> Count;
    pub fn failed(&self) -> bool;
    pub fn to_text(&self) -> String;
    pub fn to_json(&self) -> serde_json::Value;
}
// notes.rs
pub(super) struct Notes { excludes: .., scenarios: .. }
impl Notes {
    /// `files`: (name, text) of `tests/lab/`; `stems`: the scenarios of `tests/`; `checks`: every (thing, check) there is.
    pub(super) fn read(pack: &str, files: &[(String, String)], stems: &BTreeSet<String>, checks: &BTreeSet<(String, String)>)
        -> Result<Self, Vec<String>>;
    pub(super) fn of(&self, thing: &str, check: &str) -> Option<Outcome>;
}
```

A file of `tests/lab/`, unknown fields refused, 64 KiB at most:

```ron
(
    excludes: [(thing: "mymod:saw", check: "durability.mine", why: "its blocks come with another pack")],
    scenarios: [(thing: "mymod:wand", check: "durability.use", is: "wand")],
)
```

- [x] **Step 1: Write the failing tests**:
  - `a_hole_is_neither_exercised_nor_passed`: six passed, one failed, two blocked, one missing:
    `Count { applicable: 10, exercised: 7, passed: 6 }`, and the text has `7/10 exercised, 6/10 passed`.
  - `nothing_to_check_is_not_all_checked`: two excluded: applicable 0, the text has `N/A`, never `0/0` nor `100`.
  - `only_a_failure_fails`: blocked, missing and elsewhere alone give `failed() == false`.
  - `the_text_tells_what_to_look_at`: a failure reads `FAILED   m:saw: 3 uses, expected 2`; passed and excluded ones are counted, not listed.
  - `a_note_on_nothing_is_an_error`: an unknown thing, an unknown check, a scenario that is no file, an empty `why` and a
    check noted twice each give one error that names the file.
- [x] **Step 2: Implement.** The text groups by check, in the order of its name: `<check>  <exercised>, <passed>`, then its lines `FAILED`, `BLOCKED`, `MISSING`,
  `ELSEWHERE`. One last line counts everything.
- [x] **Step 3: Owner runs** `cargo nextest run -p game_server -E 'test(pack_lab)'`: 5 passed. `cargo xtask deps-check`: no link goes up.
- [x] **Step 4: Commit**: "Count what was checked of a pack, and what was not".

### Task 3: the bench, and the stacks

The one uncertain task: no test of the crate runs the whole `ServerPlugin` with a link made by hand. The next tasks wait for its run.

**Files:** create `pack_lab/bench.rs`, `pack_lab/items.rs`; modify `pack_lab.rs`, `pack_lab/tests.rs`, `lib.rs`
(`pub mod pack_checks`, what the example uses).

**Interfaces:** consumes `ItemSections`, `Ledger`, `Notes`. Produces

```rust
pub struct PackLab { /// The pack whose things are checked; `None`: the game pack.
    pub pack: Option<String>, pub content_dir: PathBuf }
pub fn run_pack_lab(blocks: &BlockRegistry, content: &PackWorldgen, lab: &PackLab) -> Result<Ledger, PackLabError>;
/// The checks of `item`, each played or not.
fn checks_of(item: &ItemType, sections: &[&'static str]) -> Vec<String>;

pub(super) struct Bench { app: App, now: Instant, player: Entity, link: Entity, seq: u32, .. }
impl Bench {
    pub(super) fn new(blocks: &BlockRegistry, content: &PackWorldgen) -> Result<Self, String>;
    /// Another player in the place of the last one, with nothing, every gauge as one who enters has it.
    pub(super) fn someone_new(&mut self);
    pub(super) fn tick(&mut self, ticks: u32);
    /// In free slots, by `ItemSystem::give_now`; how many found room.
    pub(super) fn give(&mut self, item: &str, count: u32) -> u32;
    /// One of `item` in slot 0, in hand, that has lost `wear` uses.
    pub(super) fn hold(&mut self, item: &str, wear: u16);
    /// What lies in `slot`: its name, how many, its wear.
    pub(super) fn slot(&self, slot: u16) -> Option<(String, u16, u16)>;
    pub(super) fn stacks(&self) -> Vec<(u16, String, u16)>;
}
```

- [x] **Step 1: Write the failing tests**, on a pack `m` written in a temporary folder beside the engine's:
  - `the_bench_gives_and_reads_a_stack`: `m:coin` of `(stack: (max: 4))`; `give("m:coin", 5)` is 5, and `stacks()` is
    `[(0, "m:coin", 4), (1, "m:coin", 1)]`.
  - `one_who_is_new_has_nothing`: after `someone_new`, `stacks()` is empty.
  - `a_section_the_lab_does_not_know_is_missing`: `checks_of` with the section `"glows"` gives `"glows"`, and the ledger says `Missing`.
  - `a_panic_is_one_failure`: a case of the tests that panics between two that pass: one `Failed` whose `found` has the panic's words, two `Passed`.
  - `without_a_mode_that_pays_all_is_blocked`: a pack whose only mode has `free_items: true`: every played check is `Blocked`.
- [x] **Step 2: Implement `Bench::new`** as `tests/connection/support/start.rs` builds its server, line for line where both do the
  same: `MinimalPlugins`, `ServerPlugin`, `insert_world_registry`, `insert_content_rules` (`ContentRules::new` of `content.rules`),
  `insert_loot`, then `ServerWorld::new` with a generator of seed 7 and a pregenerated radius of 1, `ItemIds::default()`, `finish`, `cleanup`, and
  `start_netcode` with `()` as transport, which binds nothing. Not `AsksNoInventory`: here the inventory is what is asked. `EditLimits` with
  `mining_tolerance_ticks: 0`. No scripts, no creatures, no database.
  The floor: 9 x 9 of the first block that is a whole cube and that a player may place, set over the land at the spawn, with 4 blocks of air on it.
- [x] **Step 3: Implement `someone_new`** as `join` of `edit/systems/paid_tests.rs` makes a link and its player (`ClientOf`, `EditLimiter`,
  `LinkIdentity`, `Rights`; `ControlledBy`, known to `Sessions`), with `player_bundle`, `PlayerGauges::entering` and
  `Inventory::default()`, whose required components bring the rest. No `Placing`: it stands there already. Its mode is the first whose
  rules have neither `free_items` nor `breaks_at_once`; with none, `Err`.
- [x] **Step 4: Implement `tick`**: `now += TICK_DURATION`, `TimeUpdateStrategy::ManualInstant(now)`, `update()`, as `Net::server_step`.
- [x] **Step 5: Implement `run_pack_lab`**: the items of the pack asked, and those it changes (`is_changed_by`); for each check, a note of the
  pack, or its case, or `Missing`. The section `tags` is `Excluded("a name that others aim at")`. Each case runs in
  `catch_unwind(AssertUnwindSafe(..))`; after a panic the bench is thrown away and made again.
- [x] **Step 6: Implement the check `stack`**: give `max_stack + 1`; expected `[(0, max), (1, 1)]`. For an item whose stack is 1, two are given.
- [x] **Step 7: Owner runs** `cargo nextest run -p game_server -E 'test(pack_lab)'`: 10 passed. **If the bench does not start**, stop
  and say what it asks for: the other way is the harness's client in memory, whose features only tests and examples have, and it is the owner's to choose.
- [x] **Step 8: Commit**: "Stand a player on a bench, and check how items stack".

### Task 4: tools, and the wear of mining

**Files:** modify `pack_lab/bench.rs`, `pack_lab/items.rs`, `pack_lab/tests.rs`.

**Interfaces:** produces
`Bench::target(&mut self, class: &str, tier: u8, rules: &ServerRules) -> Result<Target, String>` (`struct Target { kind: BlockId, block: String, ticks: u16 }`) and
`Bench::mine(&mut self, target: &Target, after: u32) -> bool`: asks `Mine`, and `Break` so that the server applies it `after` ticks after the tick
it applied the first; says whether the block went, and puts it back. An edit's cooldown is waited for before.

- [x] **Step 1: Write the failing tests**. In `m`: a block `m:rock` of `mining: (ticks: 10, tool: "m:cut", tier: 1)`, and these items:

| Item | Its file | Expected |
|---|---|---|
| `m:saw` | `durability: (max: 3)`, tool `m:cut`, tier 1, speed 200 | `tool.m:cut` and `durability.mine` passed |
| `m:heavy` | the same, `max: 5, costs: (mine: 2)` | passed: with 1 use left the block still goes, and so does the item |
| `m:kept` | `max: 1, at_end: broken` | passed: it is there, with a wear of 1 |
| `m:turns` | `max: 2, at_end: becomes("m:stub")` | passed: `m:stub`, wear 0, in the same slot |
| `m:idle` | `costs: (mine: 0)` | `durability.mine` is no check of it |
| `m:lost` | a tool of class `m:none` | both `Blocked`, naming the class |

  And `a_wrong_expectation_is_found`: the case played with an expected `max` of one more than the file's gives
  `Failed`; this is what shows that the lab can fail.
- [x] **Step 2: Implement `target`**: the first block type, by name, of that class and of a tier the tool has, that is one cell, holds no
  stacks. None: `Err("no block asks for the class `..`")`.
- [x] **Step 3: Implement the check `tool.<class>`**, for each class: `needed = ceil(block.ticks * 100 / speed)`, written here. Broken after
  `needed - 1` ticks it must be refused (left out when `needed` is 1), after `needed` it must go.
- [x] **Step 4: Implement the check `durability.mine`**, for an item that is a tool and whose `costs.mine` is over 0. With `max` and `cost`: a new one after one block
  has a wear of `cost`, or is at its end when `cost >= max`; then one held at `max - cost - 1` (when that is over 0) has a use left
  after a block; then one at `max - 1` is at its end: `Gone`, an empty slot; `Broken`, a wear of `max`; `Becomes`, the other, unworn.
- [x] **Step 5: The other causes of wear** (`use`, `work`, `strike`, `throw`, `guard`, `harmed`) are each a check `durability.<cause>` when
  they cost something and the item can do them (`strike` with `strikes`, `throw` and `guard` with `throws` or `drawn`), `Missing` for now. `work` is a check only when its file
  says it: its cost is 1 for every item.
- [x] **Step 6: Owner runs** the tests of `pack_lab`, with those of task 5.
- [x] **Step 7: Commit**, with task 5: the two share the bench.

### Task 5: what is consumed

**Files:** modify `pack_lab/bench.rs`, `pack_lab/items.rs`, `pack_lab/tests.rs`.

**Interfaces:** produces `Bench::consume(&mut self) -> bool` (asks `Consuming` for what is in hand, lets a tick go by, and says whether it began),
`Bench::gauge(&self, name: &str) -> Option<i32>` and `Bench::set_gauge(&mut self, name: &str, value: i32)`, in thousandths.

- [x] **Step 1: Write the failing tests**. In `m`: a gauge `m:life` (`max: 20, at_min: die`), and:

| Item | Its `consumed` | Expected |
|---|---|---|
| `m:broth` | `takes_s: 1, while_under: [(gauge: "m:life", value: 15)], gauges: [(gauge: "m:life", by: 5)], leaves: "m:bowl"` | passed; the gauge is put at 14.999 first; one `m:bowl` among its stacks |
| `m:flask` | `takes_s: 1`, `durability: (max: 2)` | `consumed` and `durability.consumed` passed: a wear of 1, then gone |
| `m:bane` | `gauges: [(gauge: "m:life", by: -50, harm: "m:bane")]` | passed: the gauge is at its least, and the item after it is checked as if nothing was |
| `m:maybe` | `gives: [(status: "m:warm", chance: 50)]` | passed twenty times out of twenty: the chance is not judged |
| `m:sure` | `gives: [(status: "m:warm")]` | passed, and failed when the expected status is another |

- [x] **Step 2: Implement the check `consumed`**: every gauge of `while_under` put just under its value, every other one that
  the item moves put where the whole move fits, or at the middle of its bounds when it does not; two in hand (one, for one that wears). `needed = max(1, floor(takes_ms * TICK_HZ / 1000))`, written here.
  The time runs from the tick the server answers the start, which `PlayerAction::act` shows, never from the one it was asked at.
  One tick before the end nothing is gone; at the end, one less or one use more, `leaves` there, each gauge moved by what the file says within its bounds, each status of 100 % there,
  each of `ends` gone. What a gauge does by itself meanwhile is measured first, on a player that consumes nothing for as long, and taken off.
  Two more things came while writing it: a gauge of `while_under` put a little over its value must keep it from beginning, and a status given that
  moves the same gauge at once makes the check blocked, since the two cannot be told apart.
- [x] **Step 3: Implement `durability.consumed`**, for what wears and is consumed: a wear of 1 after one, at its end after the last.
- [x] **Step 4: Owner runs** the tests of `pack_lab`: 18 passed.
- [x] **Step 5: Commit**: "Check what tools do to blocks, and items to who consumes them".

### Task 6: the command, the shipped packs, the example

**Files:** create `crates/game_server/examples/pack_lab.rs`, `crates/xtask/src/qa/content.rs`, `content/examples_hands/tests/lab/wand.ron`; modify
`crates/xtask/src/qa.rs`, `pack_lab/tests.rs`, `docs/COMMANDS.md` (the row of `qa`), `docs/MODDING_SURFACE.md` ("Items" and "A pack and its scripts"),
`docs/GLOSSARY.md` (pack lab, check), `crates/game_server/DESIGN.md`, `crates/game_server/AGENTS.md` (one row of "Where to look"), `docs/specs/playtesting.md` and `docs/ROADMAP.md` (P6).

**Interfaces:** `cargo xtask qa content [pack] [--content DIR]`, forwarded to the example as `loot` is. It fails when a check failed or
the packs do not load, and says which of the two. Writes `target/qa/content/<pack>.json`.

- [x] **Step 1: Write the failing tests**:
  - xtask, `the_pack_and_the_folder_are_handed_on`: `content mymod --content c` gives `["mymod", "--content", "<cwd>/c"]`; two packs, an
    unknown option and `--content` alone are refused.
  - `the_shipped_items_keep_what_their_files_say`: `run_pack_lab` on the repository's content, for the game pack, then for `examples_hands`: `failed()` is
    false, shown with `to_text()`; and the check `tool.*` of the auger is there twice.
- [x] **Step 2: Implement** the example (loads with `load_content`, the pack asked among the add-ons unless it is the game's) and `qa/content.rs`. `qa.rs` keeps its two other commands as they are.
- [x] **Step 3: The example's file** excludes nothing that can be played. It names the scenario of `examples_hands:snare_wand`'s `drawn`
  (`is: "snare"`), whose end is a script's, and says in a comment what the folder is for. Not of its `durability.throw`, as first
  planned: the scenario never looks at the wear, so that check stays missing.
- [x] **Step 4: The pages**, and `cargo xtask codemap`, `modding-surface`, `engine-names`, `deps-check`, `quality diff`, which an agent may run.
- [x] **Step 5: Owner runs** `cargo nextest run -p game_server -p xtask -E 'test(pack_lab) + test(qa)'`, then `cargo xtask qa content`.
  A failure on a shipped item is a finding, not a test to relax: it is told to the owner before anything is changed.
- [ ] **Step 6: Review**: the `reviewer` agent on the whole branch, then `maintainer` if `quality diff` holds a REVIEW signal.
- [x] **Step 7: Commit**: "Check the items of any pack by one command".

## Done when

- `cargo xtask qa content` counts the items of the game pack, and every failure it shows was looked at by the owner.
- A pack broken on purpose fails, and the same one mended passes.
- A new section of an item's file does not compile until it is named, and shows as missing until the lab plays it.
- The CI, or the owner, says every test passes; no golden moved.

## After the review (2027-01-02)

Nothing blocking; mended, each with its test: a gauge that goes up by itself made a right file fail (it is now put in the middle of where it may be);
a tool that gives a status in hand which changes how its player mines is blocked; when an item may begin, what it ends and what it gives now and then are
checks of their own, and so is the tier of a tool; the one status tried for `ends_all` is one that stays and that the item does not give; the
next player finds a clean floor, of a block that does nothing.

Then a reading for what it will cost later: what mends an item was told nowhere (`durability.mends`, missing); the fields of the sections read and the
content of the packs are taken apart without `..`, so that a new one does not compile until it is named; the bench knows what realms give; a block
to mine is no longer waited for, which proved nothing.

## Decided here, to correct if wrong

1. Holes never fail the command, nor the CI. To refuse that they grow may come later.
2. The lab runs no script.
3. One check is one promise, not one field: an item that is two tools has two checks.
4. `tests/lab/` beside the scenarios, since `mod-test` reads only the files of `tests/` itself.
