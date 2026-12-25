---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-25)
date: 2026-12-23
decision-makers: project owner
consulted: Claude agent (notes in `research_notes/Generic block components and behaviours/`, searches of 2026-12-23)
---

# ADR-0060: A block spreads onto the cells around it, judged on the cell it takes, when something there changes

Applies ADR 0029 (no random ticks) to blocks that cover their neighbours; builds on ADR 0052 (scheduled changes), ADR 0053 (`timed`) and ADR 0058 (the tests of `responds`). Step K17 of `docs/specs/block-components.md`.

> Accepted on 2026-12-25: asked whether to accept it, the owner left the decision to the agent that day, with thorough research wherever there was a doubt. It was checked against the code first; the differences are in the amendment "As built, checked on 2026-12-25".

## Context and problem statement

A ground cover comes back over bare ground, a moss gains a wall. Other engines do it by looking at random cells of every loaded chunk: Minecraft on random ticks, from the cover to a cell near it ([Grass Block](https://minecraft.fandom.com/wiki/Grass_Block)); Hytale's `SpreadTo` on random ticks too ([Block Ticking](https://doctale.dev/plugin-development/blocks/block-ticking/)); Luanti's grass by an ABM that runs on the bare cell and looks for a cover beside it ([an example](https://sources.debian.org/src/minetest-mod-ethereal/20181016-1/dirt.lua)). INV-30 forbids all three: a world where nothing happens must cost nothing, and nearly every surface cell of ours is such a cover.

## Decision drivers

- An idle world costs zero: no entry in memory, no row, no look, for a cover with nothing to take.
- A pack adds a cover without touching the blocks it covers.
- Bounded against a hostile pack: a cover that takes everything, or two that take each other for ever.
- A late or starved server gives the same world a little later, never another one.

## Considered options

1. **Declared on the cover, judged on the cell it takes, begun by a change near that cell.**
2. **Judged on the cover**: each cover that has something to take keeps a timer.
3. **`timed` on the block that is covered** (`needs: [near(cover)]`, `becomes`), already possible.
4. **Random ticks**, or a sweep of the chunks players see.

## Decision

Chosen option: **1**. A change exposes a few cells and may touch hundreds of covers: judging the cells is the smaller side, and a cell is taken once whatever stands around it.

- **The component**, `spreads(onto, within, up, down, at_least, after, jitter, needs, target_needs, keeps)`, on the cover (per type, root list only):
  - `onto`: the blocks it takes, full names or tags, each cell becoming the cover;
  - `within` (1), `up` (1), `down` (1): how far from a cover a cell may be, at most 4; `at_least` (1): how many covers have to be there;
  - `after`: how long a cell with a cover in reach takes to be one (`min(2)`), a second to a day, since it counts only while the chunk is loaded; `jitter` (50): up to so many hundredths shorter or longer, drawn for each cell;
  - `needs`: tests on the cover; `target_needs`: tests on the cell to take (`not(beside(..))`, `sky_open`), those of `timed`;
  - `keeps` (true): the values of the properties both have.
- **When a cell is judged.** When a change of the frame is within reach of it, by the marks of ADR 0053's K16. A cell of a block some cover takes, whose tests hold and that has a cover in reach whose own hold, owes a change `after` later: an entry in memory, of the spreads' own and not of ADR 0052's scheduler, whose bound for a chunk refuses a player's press when it is reached: a wide front must never take a button's place. Any other owes nothing and nothing is kept of it.
- **When it is due** it is judged again. A cover still there: it becomes that cover, the nearest, ties in a fixed order. None: the entry goes. What it became is a change like any other, so the front moves by itself, a cell and an `after` at a time, and stops where nothing is left to take.
- **Loading.** A saved chunk that was changed since it was generated is searched off the tick for the cells that were waiting, which begin again. A generated one is not: its surface is the generator's, as for the support rule (ADR 0038). Time away does not count, and at most one `after` of progress is lost: a front depends on the chunks around, which are not there.
- **The other way**, a cover that dies when something is put on it, is not a spread: it is a `responds` with `after`, or a `timed` with `needs`.
- **Bounds.**
  - Its own (`server.ron`): cells taken for each tick and for each chunk in it, only in chunks some client holds; cells judged for each tick, what is read counted; cells that wait in one chunk. Past the last, a cell stays as it is until something changes near it, or until its chunk loads if that one was edited since it was generated.
  - A block has at most 8 covers, and each reads 4,096 cells at most to judge a cell, refused at load past them; the server counts what all of them read.
  - `onto` never names the cover itself, and covers never take each other in a circle: refused at load with the circle named, as `becomes` does. By spreads alone, every cell therefore changes a bounded number of times, and a spread ends. A block that spreads and turns back by itself (`timed`, a `responds`) goes on for as long as its pack says, in observed chunks: its own times and the budgets of a tick bound it.
  - Never beside `fluid`, `half_cell`, `branching`, `collapse` or `multi_cell`, on the cover or the covered.
  - A state that already owes a change (`timed`, a revert, an `after`) is not taken, nor is a cell whose fluid the cover would push out, nor air.
- Growth by a spread counts among no player's modified chunks, as for `timed`.

> Summary: in the context of covers that come back over what is bare, facing the ban on random ticks, we declare the spread on the cover and judge it on the cell to take when something near it changes, so that an idle world costs nothing, accepting that a front stands still while its chunk is away.

### Consequences

- Positive: no new table, no new clock; a pack's cover works on the blocks of another; option 3 stays for a block that turns by itself.
- Negative: a world's generated bare cell beside a cover stays bare until something changes near it; a cell left past the bound begins again at the next change, or at the next load of an edited chunk.
- For the code: a `Component` variant and its `RULES` row, `LoadedPacks::spreads` (server data, outside the hash), `edit/spreads.rs` beside `timed.rs`, its marks shared (`edit/marks.rs`), a scan in the acquire task.

### Confirmation

- A headless world of covers alone: no entry, no judgement, over many ticks.
- A cell dug bare is taken, the front ends, with a starved budget and across a reload.
- Hostile packs: a circle, itself, a reach or a time out of bounds, a tag that names the cover.
- Called into question if marks near a front dominate the tick in the load test.

## As built at K17

- A tag in `onto` may hold blocks no cover takes (a half, a member of a structure, a fluid): they are left out, since the tag has other readers; named alone, one is refused.
- A chunk that was edited once is searched whole at its next load: a cell its generator left bare beside a cover then counts, as one dug does.
- A cell that only a chunk not loaded would tell of waits for it, and is judged when it comes. A front that reaches a chunk not loaded stops there, if that one comes back unchanged since it was generated: it goes on at the next change near it. So does a cell that was waiting in such a chunk when it left. Between covers of two types, a cell also waits for the chunk where the nearer may be.
- A due cell becomes the nearest cover of that moment, which may not be the one that made it wait; it keeps the time it had.
- The survival pack's `grass_block` comes back over `dirt` under the open sky, in 2 to 6 minutes.

## As built, checked on 2026-12-25

The decision and "As built at K17" are what the code does. To add:

- The time a cell waits counts in the server's ticks, in memory alone: a restart begins it again, as a load does.
- `onto` has at most 16 names. At most 4,096 cells wait for one chunk that is not loaded (`MAX_PARKED`); past them a cell is left, as past the bound of its own chunk.
- The defaults (128 cells a tick, 16 in a chunk, 1,024 judged) are not measured.

## Open points

- Whether time away should move a front, in the chunks loaded together. Recommendation of 2026-12-25: no, as built. What a front does depends on the chunks around it, which come back at other times. None of the games looked at catches this up: Minecraft's grass needs a random tick ([Grass Block](https://minecraft.wiki/w/Grass_Block)), Vintage Story's a server tick ([BlockSoil](https://github.com/anegostudios/vssurvivalmod/blob/master/Block/BlockSoil.cs)), and Luanti's game turns catching up off for it (`catch_up = false`, [functions.lua](https://github.com/luanti-org/minetest_game/blob/master/mods/default/functions.lua)).
- Light as a test: only the open sky today (ADR 0042, ADR 0053). Recommendation of 2026-12-25: the same answer as for `timed`, and at the same time: one cell's light, worked out when it is judged, once a pack asks. The three games above ask for light, from a lamp too.
- The budgets of a tick, and whether the marks near a front weigh on it: open until the load test runs a wide front.
