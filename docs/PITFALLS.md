# Known pitfalls

Defects that reviews found in this repository, grouped by cause, with the rule that prevents
each. Read it before writing a step; add to it when a review finds a new kind of defect (the
cause, the rule, the real case). The aim: the review finds nothing but minor points.

## 1. Write the failure modes first

Most defects were in paths nobody wrote down: the happy path worked, the second click, the
failure half way or the concurrent action did not. Before writing a step, list for each action:

- **twice**: the same request twice in one frame, or again before the first finished;
- **half way**: it fails in the middle (a file in use, a full disk, a dead thread): what is left
  on disk or in memory, and can it be finished or retried;
- **concurrently**: with what else can it run (a world starting while the store lists, a leave
  while the server starts, a reply arriving after the session ended);
- **interrupted**: the window closes, the process is killed, the connection drops;
- **unheard**: it is refused or stops for good, and that is only counted or logged: who is waiting
  for it, what do they see, and until when;
- **hostile peer** (network code): what it can make grow (entities, maps, logs, CPU per packet),
  per peer and in total.

Each item becomes a test written before the code, seen failing, then passing; then mutate the
rule once to prove the test catches its removal.

Real cases: two activations in one frame started two worlds (M0-4); a Play on a world deleted
since the list was shown made it again, empty (M0-6); a deletion stopped by a file in use left
data the menu could no longer reach (M0-5); a blocking `send` could freeze the server thread
once the client stopped reading (M0-3a). A login refused after `Ready` was only counted, so the
client stayed on its loading screen for ever; saves that halted were one line in the server's log,
and the players went on building for nothing; the error that stopped the game closed its console
with it (audit of 2026-12-23).

## 2. Bevy 0.20: verify, never assume

- **An observer's commands apply after it returns.** A component it inserts (such as
  `InteractionDisabled`) is not visible to a second trigger in the same frame: guard with a
  resource or local written at once (`SoloScreen::played`, `Submitted`).
- **Entering the same state again does not reset its sub-states**: `NextState::set(Title)` kept
  the Solo screen. Set the sub-state itself (`MenuScreen::Main`).
- **Every run condition of a system is evaluated**, even when an earlier one is false: one that
  reads a resource must take it as `Option`.
- **`On<Add<T>>`**, not `On<Add, T>`; a plugin cannot be added after `App::finish`.
- **Event propagation** (`FocusedInput`) bubbles up to a `Window`; a test with a fake window
  entity loops for ever.
- Read the source in `~/.cargo/registry/src/` for any behaviour the code depends on; a test that
  relies on it says so in a comment.
- **A click focuses only a `TabIndex` entity** (`PointerFocusPlugin`, 0.20.1): on anything else
  the bubbling `AcquireFocus` reaches the window and clears the focus. Text fields without
  `TabIndex` could never be typed into (found by the owner on the real game, 2026-12-12).
- **A shader compiles only when the game builds its pipeline.** Tests that read a `.wesl` as text
  pass on a shader that does not compile: `skin.wesl` and `skin_prepass.wesl` named a struct field
  `layout`, a WGSL reserved word, and the players were not drawn (found on the real game, step
  CH3d of ADR 0043). Run the game and read its log after any new or changed shader; a mirror test
  of a shader struct also refuses WGSL reserved words
  (`skin_material::tests::the_skin_info_struct_matches_and_uses_no_reserved_word`).
- **`height: percent(100)` does not bound a UI root.** Bevy lays each root out in a grid row that
  grows with its content: the options' last button stood 7,000 pixels down and nothing scrolled,
  while the same column in a parent of a fixed height passed its test. A root is `vh(100)` tall, and
  a screen's layout is tested whole, on a real layout (`ui::test_support::add_layout`).

## 3. Track state explicitly, never infer it

A counter that inferred "still waiting" from components present at removal decremented twice:
lightyear replaces `Connected` before it despawns a disconnected link (LAN-1a). Mark what is
counted (`Pending`) and act when that marker goes, exactly once.

A removal's final `removed_blocks` re-read the set it had stored and added the new ids, so ids
whose pack had come back meanwhile stayed "removed" and their blocks, placed again, would have
come back as placeholders nobody was asked about (ADR 0037, review of steps 4-5). State derived
from what is loaded now (still a placeholder?) is recomputed where it is written, never carried
over from an older read.

A graph walk's "visited" set must be keyed by everything that decides where the walk goes
next, not by the node alone. Cave culling marked a chunk seen the first time it was reached;
what a chunk lets through depends on the face it is entered by, so a tunnel first reached
through its closed side was never crossed from its open end, and the cave behind it was hidden
(audit V5 §1, 12 of 24 orientations). Key the visit by (node, the state that matters), and test
the second route into a node, turned every way.

A rule that reads neighbours needs three answers, not two: yes, no, and **not loaded**. The flow
of water step W7 handled the unknown in one of its three questions; in the others an unloaded
cell read as a wall, so a settled fall whose lower chunk loaded a few ticks late spread sideways
for good. Make the helper return `Option` so that every caller must say what it does with the
unknown, and test a reload with the chunks coming back one at a time, in every order, with ticks
between: a test that reloads everything at once cannot see it.

A cell holds up to two blocks. A push moved whole `Cell`s, but the message it went in and the check
for a player in the way read `cell.first` alone: clients lost a half for good at the right revision,
where nothing could notice it, and a half could close on a player. Code that takes a `Cell` reads
`cell.parts()`, and its test moves a cell of two halves; the same for any type that grew a second
part.

And a block fills up to sixteen cells. The first form of `responds` let each cell of a block hear and
look for itself: with a rule "open while a pressed plate is beside", the half of a door that touches
the plate opened it and the other half closed it, for ever. A rule about a block reads what is beside
any of its cells, leaves its own cells out, and answers once; its test gives the block two cells and
touches one.

What makes a block wait is the same question asked elsewhere: both cells of a two-cell clock were put in
the schedule, one per chunk, so a clock whose chunks loaded at different ticks told the time twice for
good. One cell of a block carries what the block owes; its test loads the two chunks at different
ticks.

A mechanism that answers what it moves feeds itself. A piston that answers a signal on the side it
pushes sends the signal away, draws back without it, and starts again: no single chain is long, so no
bound on chains stops it. Before shipping a block that both senses and moves, list the sides it senses
and take out those it changes.

## 4. One function per intent

`open_or_create` served both "start a server on this world" and "play the world chosen in a
list"; the second must never create (`open_existing_world`, M0-6). When two callers mean
different things, give them two functions, and name the dangerous one.

The same for a rule: one place. `game_content`'s component combination rules were written by
hand one by one and drifted: `branching` judged its exclusions over the root list and the
permutations, `connected` and `tapered` over the root list alone, so a `shape` in a connected
block's permutation loaded and was silently ignored. They are now rows of one table
(`components/rules.rs`), judged over every list, the table itself tested (a row per
component, each pair once, no contradiction).

## 5. Network code: bounds and logs at design time

Apply `.agents/skills/server-authority-review/SKILL.md` while designing, not only in review:

- bound everything a peer can make grow, per peer **and** in total (waiting links, their
  packets per second), and never let ignored peers count against the honest ones' limits;
- never an address in `info` or `warn` logs (a public one names the machine): log the kind of
  failure, the full error at `debug`;
- a library's own logs count too: lightyear logs every new UDP address at `info` (filtered in
  the default log filters).

A server that "resolves, never refuses" what a client declares must still give the result a
floor. Looks were resolved to the nearest valid look, and an empty look was valid: a client
declaring no layer was replicated as is and drawn as nothing for everyone (audit V5 §2). Name
what the resolved value must always contain (a body), enforce it in the validation every side
runs, and test the hostile declaration on the server.

A network default is wrong inside one process: the integrated server's link kept netcode's 3 s
timeout, so any stall longer than that ended a single player's session for good, and the tests
waiting on it hung at random on a loaded machine. Check every timeout a transport inherits, and
keep a test's own deadline below the runner's kill, or its message is never seen.

A log line is a write. Bevy's `LogPlugin` writes to the standard error on the thread that logs,
so an `info!` in the tick waits for the console, the disk or whoever reads the pipe: the server
stalled for up to 62 ms after a line, and stopped for good when nobody read its log. Any output a
library does for you (logs, panic messages, metrics) counts under INV-09: find which thread
writes it, and test it with an output that takes nothing.

## 6. Tests that can fail

- Assert the exact expected value (`[Create, Refresh]`), not `.first()` or `.is_some()`.
- A property test must check something its generator does not already guarantee.
- Prove a timing-based check cannot pass by accident (state the margin in the test).
- Every new rule gets a mutation check: remove it, see the test fail, restore it.
- **A proof that bypasses the input path does not prove it.** `game/menu fill` and tests that
  set a field's text directly never typed a key nor clicked: the text fields shipped unusable
  while every check was green. For each kind of widget, at least one test or scripted run goes
  through the real events (a pointer press's `AcquireFocus`, a `KeyboardInput`), and the
  owner's manual check covers what no script can drive.

## 7. Docs follow the code in the same commit

Several reviews found stale sentences (a removed function still documented, a default folder
changed). Search the crate's `AGENTS.md` and `docs/` for the names a change touches.

## 8. Rewriting stored history

Fixing missing ids with an in-place `UPDATE chunk_edits SET block = 0` looks simple and breaks
mixed cells: a row whose first part was the removed block would replay into a pair no rule
allows, and the chunk would be quarantined (ADR 0037's research). Stored history is replayed,
fixed as a whole and written back the way the game writes it (a checkpoint, which deletes the
journal in the same transaction), never patched row by row. A consent or a confirmation is bound
to exactly what it allows and to the moment: a token derived from the set alone consented again
when the same set was lost later (Forge 1.12's sticky flag); it also hashes the world and how many
removals it accepted.
