---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted
date: 2026-12-19
decision-makers: the owner (accepted 2026-12-19)
consulted: research `reports/Lost support catch up.md` (three research agents, a report writer), the owner's audit V4 (V4-2, F03-B)
---

# ADR-0038: Lost support checks are rebuilt when chunks load, never stored

## Context and problem statement

A block that needs a support (`requires_support`, ADR 0033 and 0034) breaks when the cell
across its needed face stops supporting it, through an event-driven, budgeted queue
(`edit/updates.rs`). Seven routes lose such a check for good today: the dependent's chunk not
loaded when its support breaks (a chunk generated later next to an edited one included), the
support's chunk unloaded before a queued check, the cell's own chunk unloaded while queued, a
full queue, the modified-chunk cap, a stop or a crash (the queue lives in memory), and content
changes (an ADR 0037 removal, a pack narrowing a support rule) that nothing judges. The owner's
audit V4-2 asks that the same blocks stand after a restart whatever the budget (F03-B). No
engine studied (Minecraft, Cuberite, Luanti, Vintage Story, Terasology) catches such checks
up; Minecraft avoids the question with a loaded, non-ticking border ring.

## Decision drivers

- The same final state whatever the budget, the load order or a crash (F03-B).
- Never break on an unknown neighbour.
- Cost follows player activity (ADR 0029, INV-30): work on load (which follows movement) and
  on events, never a periodic sweep; player cascades never starved.
- One break path (journal, revision, broadcast, caps, halt), no protocol or schema change.

## Considered options

1. **Persist the pending queue** in the per-tick journal (a table, a migration).
2. **Rebuild the owed checks at chunk acquisition**, off the tick, and judge borders when
   they become complete.
3. **Change nothing** (today's loss).

## Decision

Chosen option: **2**, the owner's decision of 2026-12-19, with their answers to the research's
open points.

- **Why it suffices.** A break only writes air, air supports nothing, and a cell's offered
  support depends on that cell alone (ADR 0034: corners and connected variants offer what
  every variant shares). So the set of blocks that end up broken is the closure of the cells
  unsupported at the start, the same in every order and with every budget. Three exceptions,
  written into the tests: the modified-chunk cap (which chunk takes the last slot), player
  edits made meanwhile, and any future rule that is not break-only (a falling block that
  lands). A persisted queue (option 1) would cover only two of the seven routes and cost a
  table written every tick, a migration and kill tests.
- **The scan.** In the acquire task, off the tick, on the **replayed** chunk (checkpoint and
  journal, the output of `replay`): a per-id table of needed faces (built once per world
  registry), filtered on the palette first, so a chunk holding no such block costs at most
  256 lookups. It returns the interior cells already unsupported and six sorted lists of
  border cells, one per face their support lies across. Only these reach the tick. A
  **freshly generated chunk's interior is not judged**: a generator writing an unsupported
  block is a generator bug, which a worldgen test asserts never happens (the owner's choice:
  no burst of saves for a defect); its border lists are judged like any chunk's (a neighbour
  edited before it was generated may have lost the support).
- **Three answers.** The support check answers supported, unsupported or unknown across a
  face. Unknown never breaks: the cell waits in a pending list for that neighbour.
- **Border completion.** When a chunk is integrated, for each face in `Face::ALL` order: a
  loaded neighbour makes this chunk's list for that face and the neighbour's pending list
  toward it candidates (both sides); a neighbour in the world but not loaded keeps the list
  pending; a face out of the world or toward a chunk the server will never have drops it.
  Unloading a chunk drops its own lists (its next load rebuilds them).
- **Budget and priority.** Direct consequences first (unbudgeted, ADR 0033 amendment of D03),
  then the cascade queue (`block_updates_per_tick`), then catch-up with its own budget,
  `support_catch_up_per_tick` (checks, not breaks; default 256, ceiling 4,096 until a load
  test measures it) and its own cursor. Catch-up never goes through the cascade queue.
- **Lost insertions** while a chunk stays loaded (a full queue, the cap) mark it for a rescan,
  off the tick, from a shared snapshot; a capped break is retried when the cap releases or at
  the next load, never on a timer.
- **The normal break path** (`break_if_unsupported`): modified chunk, revision, journal row,
  `BlockChanged`, the cap and the halt rule; nothing while the saves refuse edits; candidates
  dropped once halted. The client judges no support and does not change.
- **Content changes take effect at load (amends ADR 0034).** A pack narrowing a support rule,
  or an ADR 0037 removal, makes the blocks that no longer stand fall when their chunk next
  loads, no longer "at their support's next change". The count is logged at start-up and
  reported by `cargo xtask world-check`; the missing-content panel says it in one sentence.
- **Reporting.** Counters (`catch_up_checks`, `catch_up_breaks`, `parked`, `dropped`,
  `capped`) in the server metrics and one start-up line; no journal field (it would need a
  migration).
- **Scope.** The index is support-specific. The trigger, "a chunk integrated, a border became
  complete", is an event light (B4), block entities (B5) and mods' "its chunk loaded" wake-ups
  (ADR 0033) will reuse.

> Summary: in the context of support checks lost to stops, budgets, unloads and content
> changes, facing blocks left standing in the air for good, we choose to rebuild the owed
> checks at each chunk load off the tick and judge borders when both sides are known, to
> reach the same blocks whatever the budget, order or crash without storing a queue,
> accepting that content changes make blocks fall at their chunk's next load.

### Consequences

- Positive: F03-B holds; a crash or a stop loses no consequence; no schema or protocol change;
  idle worlds visit nothing.
- Negative: a constant factor on each acquisition (a palette filter, a 32,768-cell pass for a
  chunk holding a support-needing block), to measure; a burst of breaks may follow a content
  change at the chunks' next loads.
- Code: `game_voxel` (the need table, the pure scan), `game_server` (three-answer check,
  `SupportCatchUp`, the setting, the scan in `acquire`, border completion in
  `collect_generated` and the spawn insertion, rescans, metrics), `game_worldgen` (a test:
  no unsupported cell in a generated chunk), `game_client` (one sentence in the
  missing-content panel). Docs: ADR 0034 amendment, INV-30 note, GLOSSARY ("support
  catch-up", "border completion"), ROADMAP V4-2, D03, F03-B.

### Confirmation

Tests written first: F03-B as a pure test on the existing `Scene` harness (two dependent
columns, one interior and one crossing y = 31/32, the cause saved, the queue dropped, the
chunks integrated in both orders at budgets 1, 8 and 64: the same final state and per-chunk
revisions equal to real breaks; zero break with an unknown neighbour; a block written between
two checks judged as itself; a flat check counter over idle frames; mutation-checked without
the both-sides step and without the interior list); a proptest against a brute-force fixpoint
on the fully loaded world; a restart on a real file; the scan's cost with `fill_radius_32` and
the acquire histograms. Called into question if the scan adds more than a few percent to
acquisition time, or if a non-break-only rule arrives (then its own ADR).

## Pros and cons of the options

### 1. Persist the queue
- Pro: keeps the intermediate order; cost bounded by edits.
- Con: covers two routes of seven; a table, a migration and kill points for each commit step.

### 2. Rebuild at acquisition
- Pro: covers every route, crash-consistent for free (the scan reads the committed prefix).
- Con: work at every load (filtered by the palette); content changes act at the next load.

### 3. Change nothing
- Pro: no code.
- Con: blocks float for good; the audit's acceptance fails.

## Open points and references

- The catch-up budget's default, from a load test (ADR 0030).
- A Luanti-style marker (the content hash a chunk was last settled under) could later
  attribute falls to a content change in the report: an optimization, not a correctness need.
- Research `reports/Lost support catch up.md` and its notes (Minecraft
  `block_ticks`, `UpgradeData`, chunk load levels; Cuberite; Luanti LBMs, node timers,
  `ignore`; Vintage Story; Terasology; Factorio); ADR 0024, 0029, 0033, 0034, 0037; INV-30.

## Implementation notes (2026-12-19, after review)

How the decision was built, where it differs in detail from the text above:

- **No rescan.** A cell past the cascade queue's bound goes straight to the catch-up's
  candidates (never lost); a break the modified-chunk cap refuses is held, by chunk, and one
  chunk's held cells are released per modified chunk the unload sweep frees (judging more
  would only hold them again; never retried on a timer).
- **A caught-up break's consequences stay in the catch-up**, under its budget, never in the
  players' cascade queue.
- **Halted saves**: candidates wait and are never judged (nothing could be saved); memory
  stays bounded by the loaded chunks.
- **Generated chunks' interiors** are judged too when the world's content changed since the
  world was made (`follow_content_change`, the spawn area alike): a pack may have narrowed a rule
  the generator's blocks follow. Without such a change they stay the generator's (its test).
  Until 2026-12-23 only the opening that found the change judged them, so a chunk nobody visited
  in that session was never judged (audit A45); the content hash of the world's creation is now
  kept (`creation_content_hash`), and a world made before it is always judged. The cost: in such
  a world, one lookup more per block needing a support, and the borders of generated fluids
  compared within `fluid_borders_per_tick`, after those of the chunks somebody changed. ADR
  0047's amendment of 2026-12-25 (Proposed) gives fluids a test of their own.
- **`cargo xtask world-check`** counts the blocks that no longer stand inside their chunk
  (`falls`); those across a chunk border are judged at load, not counted.
- Sizes of the catch-up's structures are kept as counters (reading them costs nothing).

