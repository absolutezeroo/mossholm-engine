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
- **with no way out**: what a refusal leaves closed, and what the person reading it can do now, with
  what they have (not "restore a backup" when the game made none, nor a backup copied beside the
  old database's `-wal`, which corrupts it);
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
with it; one unreadable chunk among the 203 around the spawn closed a world for good (audit of
2026-12-23).

## 2. Bevy 0.20: verify, never assume

- **`World::trigger` does not apply the commands of the observers it runs**; `Commands::trigger` does, before the next command. A
  test that triggers a press then a click on the world calls `flush` between them, as in the game, or the click sees no press.
- **A text with `min_width: 0` or `min_height: 0` has no size** (Bevy 0.20 takes the least size for the size when it measures a
  text): the messages were as wide as their picture. A node with words goes through `ui::look::of_words`.
- **An observer's commands apply after it returns.** A component it inserts (such as
  `InteractionDisabled`) is not visible to a second trigger in the same frame: guard with a
  resource or local written at once (`SoloScreen::played`, `Submitted`).
- **Entering the same state again does not reset its sub-states**: `NextState::set(Title)` kept
  the Solo screen. Set the sub-state itself (`MenuScreen::Main`).
- **Every run condition of a system is evaluated**, even when an earlier one is false: one that
  reads a resource must take it as `Option`.
- **A caught panic ends its system, not the chain.** The systems chained after it run on what it left
  half done: the one that sends a tick's edits sent changes the failed one had not journaled, and
  the chunk no longer opened. What must not happen without the step before asks whether it finished.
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
  CH3d of ADR 0043). `shading::shader_tests` now builds every pipeline of the client on a device that
  draws nothing: a new shader or a new material gets its line there; a mirror test
  of a shader struct also refuses WGSL reserved words
  (`skin_material::tests::the_skin_info_struct_matches_and_uses_no_reserved_word`).
- **A storage buffer counts in every stage it is bound for**, read there or not. `AsBindGroup` binds for
  the vertex and the fragment stage by default, and a card may take eight in a stage, Bevy's included:
  write `visibility(..)`. `wgpu` gives the refused pipeline as if it were ready and tells the error one
  update later, so a test that stops at "ready" does not see it.
- **What a library counts is not what it takes.** The mesh buffers added up to 2.7 GiB and the card
  gave 4.9: buffers of exactly 128 MiB, a few bytes longer once wgpu made them, sat one by one in
  its blocks of 256. A resource bounded by a budget is measured where it is taken (`game/memory`,
  `nvidia-smi`), and a size that is a power of two leaves room for what a lower level adds.
- **The passes of the card do not add up to its frame.** Occlusion culling took the opaque pass from
  5.5 to 1.2 ms and the frame grew by 1 ms: the time was in compute jobs of Bevy no pass times, one
  per blended mesh, repeated by the change. Judge a change of the rendering by the frame, compare it
  with the sum of the passes, and before running a step of a library again, count what it does once.
- **Blended entities that share a mesh are not drawn from far to near.** Bevy sorts them, then makes one
  draw of neighbours with the same mesh and material group, and with culling on the card each instance
  takes its number when its thread gets there. Up to 32 came out in order on the card it was seen on, the
  33rd did not. What is blended gets a mesh of its own, as each chunk has, or is sorted by us.
- **`height: percent(100)` does not bound a UI root.** Bevy lays each root out in a grid row that
  grows with its content: the options' last button stood 7,000 pixels down and nothing scrolled,
  while the same column in a parent of a fixed height passed its test. A root is `vh(100)` tall, and
  a screen's layout is tested whole, on a real layout (`ui::test_support::add_layout`).
- **On the client, `Time<Virtual>` is lightyear's**: it slows it by up to a tenth, and may stop it, to
  stay in step with the server. A wait that a person or a limit counts reads `Time<Real>`, its frames
  bounded (`net::silence::waited`). Real case: the notice of a silent server came late, and its test
  failed only on a loaded machine.
- **A loaded asset may never be whole.** `load_state` says `Loaded` for a model whose image is missing,
  and `is_loaded_with_dependencies` stays false for ever: one pack's body without its image would have
  kept every player invisible. What waits for a model gives it up through
  `character::assets::never_loads`, which asks `recursive_dependency_load_state` too.

## 3. Track state explicitly, never infer it

A counter that inferred "still waiting" from components present at removal decremented twice:
lightyear replaces `Connected` before it despawns a disconnected link (LAN-1a). Mark what is
counted (`Pending`) and act when that marker goes, exactly once.

A removal's final `removed_blocks` re-read the set it had stored and added the new ids, so ids
whose pack had come back meanwhile stayed "removed" and their blocks, placed again, would have
come back as placeholders nobody was asked about (ADR 0037, review of steps 4-5). State derived
from what is loaded now (still a placeholder?) is recomputed where it is written, never carried
over from an older read.

A missing file means two things: never made, or lost. A world without its `world.sqlite` was
always taken for a new one, so a database an antivirus had moved away was made again, empty, and
the world opened without what its players had built (audit A09). When something is made on first
use, leave a mark that it was made (`world.started`), durable only after the thing itself, and
refuse when the mark is there alone. "Open or create" in one call hides the question.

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

Two counts of one thing are one count written twice. The stack in a player's hand was in the count of what it may place
and in the count of what it may work blocks with: a placement and a press accepted in one frame were both paid by its
last item, and the loot of the second had already come out. What one count spends is spent in every other, and
what is given waits until what it costs was taken.

An argument left out of a command is in `args` too, as `ArgValue::Absent`: a list that is not empty does not say that
anything was asked. `/pvp`, `/danger` and `/weather` took it so, and to ask one of them in a realm beside the main one made
the rule that realm's own: it no longer followed the world. Match the value that is said, never the length of the list.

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

A rule about a set is checked where the set is put together, and by everything that says "this
is fine". Former block names were checked pack by pack, so two packs claiming one name loaded and
the first took the other's blocks (audit A79); the height of the land was checked by the generator
alone, so the content report passed a pack the server then refused (audit A76).

A rule of the players that is extended to others goes through the same function, or lists what
that one does. Fluids gave creatures their status as a command does, so that one that `extend`s
grew without end where a player's is only renewed; and a harm that is a `kind_of` another was
resisted by players alone.

## 5. Network code: bounds and logs at design time

Apply `.agents/skills/server-authority-review/SKILL.md` while designing, not only in review:

- bound everything a peer can make grow, per peer **and** in total (waiting links, their
  packets per second), and never let ignored peers count against the honest ones' limits;
- never an address in `info` or `warn` logs (a public one names the machine): log the kind of
  failure, the full error at `debug`;
- a library's own logs count too: lightyear logs every new UDP address at `info`, an `error`
  per input that corrects a simulated tick and one per pong nobody waits for
  (`game_net::LIGHTYEAR_LOG_FILTER`, in every binary). What compiles the scripts wrote gigabytes at `trace` before the
  first tick, so the server never began: a new library that logs gets its line in `log_writer::filter`;
- bounding how many messages are read is half of it: bound what one message holds too. An input
  message named the same player hundreds of times, within the limit of 16 messages a frame;
- what a peer must confirm before a buffer empties is a buffer the peer controls: a reliable
  channel keeps what it never acknowledges. Bound it from what the server itself counts
  (`game_net::UnconfirmedBytes`), and check an old "it stops by itself" again whenever a new
  message lets the peer start it over (the view distance requests did). Count the messages as
  well as the bytes: an answer of ten bytes uses one of the 65,536 numbers of its channel, and
  one peer that confirms none makes them come round in minutes.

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

Bytes derived from a state that changes are made when they are read, not when it changes. Each
changed chunk was compressed at the end of each tick, "once per revision", so a chunk under a
flow cost a compression per tick though nobody received it. Mark what is out of date, encode on
the first read, share the result, and give one door to the readers, so none takes the old bytes.

What is sent in order never waits for something that may never come. A client's chunks go out
nearest first and stop at the first one not there yet: one chunk whose load always failed was
"tried again later", for ever, and nothing farther ever came. Bound the wait, go on without it,
and say what brings it back.

A per-tick budget counts work, not items whose cost varies. The fluids' borders were taken sixteen
a tick, "bounded", when one of them may read no cell or 16,384: joining above a sea cost seconds of
heavy ticks. Count the unit the time goes to (cells read, bytes), and make a large item resumable,
its progress reset when what it was reading is replaced.

What is left to do is kept, not found again. A cursor put back to the start on every change walks
everything already handled again, for every player, on every tick; so does asking each of a hundred
players for as many candidates as the whole tick may start. Keep the set of what is left (or of
what changed), and merge the players' orders one item at a time (audit A26: the far view cost 8 ms
after each edit, choosing the chunks to generate 3 ms per tick).

## 6. Tests that can fail

- Assert the exact expected value (`[Create, Refresh]`), not `.first()` or `.is_some()`.
- A property test must check something its generator does not already guarantee.
- Prove a timing-based check cannot pass by accident (state the margin in the test).
- **"Both agree" is not "both are right".** The greedy mesher was checked against the naive one,
  and both left out the side of a branch around a limb as wide as it: they share the rule. What is
  hidden, merged or skipped gets a test from its definition (a face left out has something in
  front of all of it), over every shape, not over a few chosen ones.
- Every new rule gets a mutation check: remove it, see the test fail, restore it.
- A result that depends on the machine is the same twice on that machine: running a function twice
  in one test proves no determinism. Compare with a recorded value, on every system (audit A58).
- **A proof that bypasses the input path does not prove it.** `game/menu fill` and tests that
  set a field's text directly never typed a key nor clicked: the text fields shipped unusable
  while every check was green. For each kind of widget, at least one test or scripted run goes
  through the real events (a pointer press's `AcquireFocus`, a `KeyboardInput`), and the
  owner's manual check covers what no script can drive.
- **A test that starts after the loader says nothing of what the loader gives.** Bodies of packs were
  checked on a copy of the shipped skeleton, edited: a body read from a file was always refused, as
  Bevy marks the root of a skeleton only in a model that has clips. What reads a file is tested at
  least once from a file, one that lacks all it may lack.

**A flag that excuses the next event is cleared on every way out.** The client let the next change of a price
through without its pause after a choice of the player, and only a change cleared the flag: a choice the server
refused left it set for a change that came minutes later (UI-08). Test the flag with each answer there may be.

**A script's loop over players is tried with a full server.** One event asks 64 commands at most, and one
more loses the event, and stops the script if it goes on: six commands for each player at a stall failed at eleven players (UI-08).
Spread them, one player an event, and keep a scenario with as many players as a server takes.

## 7. A feature that nobody but us can change

It works, its tests pass, and a mod can do nothing with it. Found by reading every subject on 2026-12-30: how far a
creature hears a step and how long it remembers were constants beside a `senses` of its file; `items.on_block_gives`, promised
by an ADR, was never written and stood in no list; recipes could be replaced by another pack and loot tables could not. The rule:
the questions of `docs/MODDING_SURFACE.md` are answered before the code, and what is put off gets its line in the roadmap
at once, never in an ADR alone.

## 8. Docs follow the code in the same commit

Several reviews found stale sentences (a removed function still documented, a default folder
changed). Search the crate's `AGENTS.md` and `docs/` for the names a change touches.

## 9. Rewriting stored history

Fixing missing ids with an in-place `UPDATE chunk_edits SET block = 0` looks simple and breaks
mixed cells: a row whose first part was the removed block would replay into a pair no rule
allows, and the chunk would be quarantined (ADR 0037's research). Stored history is replayed,
fixed as a whole and written back the way the game writes it (a checkpoint, which deletes the
journal in the same transaction), never patched row by row. A consent or a confirmation is bound
to exactly what it allows and to the moment: a token derived from the set alone consented again
when the same set was lost later (Forge 1.12's sticky flag); it also hashes the world and how many
removals it accepted.
