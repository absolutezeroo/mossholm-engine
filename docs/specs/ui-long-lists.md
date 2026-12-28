# Lists that build only what is in sight (UI-06, second part)

**Validated by the owner on 2026-12-28**, the five decisions as recommended, with the precisions below. After
`docs/specs/ui-search.md`, whose measure asks for it. **Done**: tested and measured the same day ("Cost"). No change of the format of a look (ADR 0079), and no new key.

What the owner asked for beyond the proposal, and what was settled while it was written:

- Rows are not recycled, but could be one day without another design: between the plan (what goes) and the building (what comes).
- **Heights are remembered** by item, from one filling to the next and one opening to the next (`KnownHeights`). A height is dropped
  alone when its world changes (a stamp of all it says), all of them for another width or language.
- **Up, Down, Page Up, Page Down, Home and End** go from row to row, to the same button, in the list of Solo, short or long. The proposal
  thought Up and Down already did: in Solo, only Tab moved.
- **`reach`** brings the row of an item in sight by its id, without taking the focus. `game/menu` has it (`{"reach": "<world>"}`), and
  `menu-check` and `fly-bench` use it when the world they wait for is not among the buttons.
- The targets are 16.7 ms for what is done now and then with 1,000 worlds, and **4 ms** for the wheel and at rest (proposed here: a
  quarter of a frame).
- The measure tells p50, p95, p99, the longest and the entities alive. **Allocations are not counted yet**: a counting allocator is `unsafe` code,
  which the workspace forbids, or a new dependency. That is the owner's to choose.

## Why

The list of Solo builds every world it finds. The first measure (debug build, busy machine: orders of size) gives 1.6 s for a
letter with 1,000 worlds and 38 ms with 100, for a frame of 16.7 ms. Words that find nothing take 17 ms with 1,000 worlds: what costs is
the rows, built and laid out. They also cost while nothing happens: 22 ms a frame.

## What there is, and what follows

- **The rows are not all as high.** A world has a line for its packs, another for its trouble, and a narrow window puts its buttons
  under it (`responsive`). A place cannot be worked out from a number alone: heights are measured.
- **The keyboard knows only what is built.** Up and Down go through the `UiRow`s there are (`ui::focus`), Tab through Bevy's
  `TabIndex`es. A row left out would be jumped over in silence.
- **The way back goes by name** (`ui::recall`): the button of a row not built is not found.
- The wheel, the bar and "scroll into view" (`bevy_ui_widgets`) read the height of what is in the column. If that is right,
  they need no change.
- The pictures of the worlds (`previews::follow`) are already asked for as far as one column's height from what is in sight, 32 held.
- **The catalogue and the recipe book are not concerned**: they have a fixed number of places, filled as one scrolls
  (`screens::shelf`). The 10,000 entries of UI-06 are theirs. Multiplayer lists at most 32 worlds.

## 1. What is built

- The rows in sight, and those within **one column's height** above and below.
- The **first two and the last two** rows: Tab enters the list by them, from above or from below.
- The row with the focus, wherever it is, and **eight on each side** of it, so that the next one is always there.
- In place of each run of rows left out, one empty node (a *gap*), as high as they are.
- A list of **32 rows or fewer is built whole**, as today. Most players will never see the difference, nor will the lists of the other
  menus.
- At most 128 rows at once, whatever their height: a pack whose rows are empty does not bring everything back.

## 2. Heights

- Each row's is measured once laid out, and kept by the **id of its item**. A row never seen counts as the mean of
  those measured.
- A row that enters **above** what is in sight is first laid out apart, hidden and out of the flow, until its height is settled
  (a `responsive` row takes a frame or two); the gap keeps its place meanwhile. Then the row, the gap and the scroll change together, before
  one layout: what the player looks at does not move, not even for a frame. Corrected after the layout, it would jump and come back. One column's height
  ahead leaves the time for it; a jump of the bar, which has nothing to keep in place, puts its rows in at once.
- The bar's thumb may move by a few pixels as the mean becomes true.
- Another width of the column, scale, language or menu forgets them all, and the first row in sight stays in sight (`scroll::Anchor`).
- A list as wide as its rows (`spawn_list`) keeps the greatest width it had in this window, or it would change while it is scrolled.
- When the width itself changes, the first row in sight is back where it was one or two frames later: the layout answers to the
  room of the frame before, as every `responsive` element does.

## 3. Rows are not recycled

A row is built for one item and goes with it. It never becomes the row of another: a click, a key held or an answer that comes late
finds its own world, or nothing. A row that stays in what is built stays the **same entity**: its focus, its picture and the
passage of its buttons go on.

## 4. The keyboard and the way back

- Up and Down **never jump over a gap**: a key names a row by its number, and that row is built in the frame if it was not.
  Several presses in one frame each count.
- The wheel does not move the focus. The next key starts from the focused row, and brings it back in sight, as today.
- Before a list is filled again, it is told which rows must be there: that of the focus, that of the `Anchor`, that of the button
  used last (`Recall`), and, for a row that is gone, the next that is left. The rules of `ui-search.md` stay word for word: a cleared
  search goes back to the same world, a deleted world gives the focus to the next.
- Enter or Down in the search still finds the first row, always built.

## 5. Where it is

- `ui::window` (new): which rows, from the heights, the scroll and the rows required. **Pure**, without Bevy, tested alone.
- `ui::long` (new): the gaps, the measured heights, the correction, the keys, `reach`.
- `looks`: a menu gives a list as a **count, the ids, and one item on request**, so that nothing is prepared for 10,000 worlds of which
  twenty are seen. The lists that exist go on as they are.
- `menu::solo` is the first to use it. It decides in `ClientSet::Ui`, once the wheel and the keys are read and before the layout: a jump
  of the bar shows its rows **in the same frame**, not an empty place.
- A menu takes part by the way it gives its items: **the engine decides, not the look**. A look neither asks for it nor can refuse it.

## 6. Packs

No new key, no version. An item may have several elements (`visible_if` one or another) or none: its height is theirs together,
`gap` included. A `List` that is not a plain column, or not in the menu's `Scroll`, is built whole.

What changes for a pack: nothing it can see. For tools (`game/menu` of `debug_remote`, `menu-check`, `fly-bench`): a world far down a list
of more than 32 is not among the buttons until it is scrolled to or searched. A world just made or played is at the top.

## 7. Cost, and when it is done

- **By count, in the ordinary tests**: with 100, 1,000 and 10,000 worlds, at most 128 rows are built and the same number of nodes for all
  three; a frame where nothing changes builds, despawns and writes nothing.
- **By time, by hand**, with the machine idle and the `profiling` profile: `measure_the_search_over_many_worlds` again, with a scroll and a jump
  of the bar added:
  `cargo test -p game_client --profile profiling --lib measure_the_search -- --ignored --nocapture`. Aimed at: **under 16.7 ms** for a letter, a scroll and a jump with 1,000 worlds. 10,000 is measured and written down, not
  promised: the search itself (its words, the sort) is then what is left, and is measured apart.
- Reading the worlds from the disk is the `game` binary's, in a task: not part of this.

Measured on 2026-12-28 (`profiling` profile, second run of two that agree; the desktop's programs open, a load of 8 on 8 cores; the
interface laid out, not drawn), in milliseconds:

| A frame | 100: p50 / p95 / p99 | 1,000: p50 / p95 / p99 | 10,000: p50 / p95 / p99 |
|---|---|---|---|
| At rest | 0.34 / 0.47 / 0.69 | 0.34 / 0.43 / 0.70 | 0.33 / 0.46 / 0.72 |
| Scrolled by the wheel | 1.97 / 2.63 / 3.32 | 1.99 / 2.42 / 2.98 | 2.04 / 2.57 / 3.15 |
| A jump of the bar | 4.11 / 5.03 / 6.56 | 4.08 / 5.01 / 6.22 | 4.00 / 4.49 / 5.07 |
| A letter that finds all | 7.07 / 8.36 / 10.65 | 7.65 / 9.46 / 11.88 | 7.79 / 9.49 / 11.30 |
| Words that find a tenth | 6.74 / 7.77 / 10.14 | 4.74 / 6.77 / 8.39 | 5.34 / 7.15 / 8.48 |
| The list read again | 4.79 / 5.57 / 5.57 | 5.69 / 6.51 / 6.51 | 12.84 / 17.39 / 17.39 |

471 entities alive for all three at rest, 659 at most. **Both targets are met with 1,000 worlds**, and with 10,000 but for the list read
again. Rows need not be recycled. The order turned round is still to be measured: the worlds of that run had no date, so nothing moved.

## Failure modes, each a test first

1. Pure: no row, one, all of one height, of any; a scroll past the end; rows required far apart; rows of height 0; the sum of rows and gaps
   is always the whole height; nothing out of order, nothing twice.
2. Scroll 1,000 rows down then up, by wheel and by jumps: no empty place in sight, and **in no frame** does the row in sight move when a
   height turns out other than thought.
3. Down held from the first to the last of 1,000 rows, and Up back: every row once, in order. Tab and Shift+Tab over the ends.
   Several presses in one frame.
4. Press the mouse on Play, scroll until the row is gone, release: nothing is played. The order is turned round under a press: no other
   world is played.
5. The focus out of sight, then: a search, its clearing, another order, a deletion, a question and its cancelling, the way to the
   creation form and back.
6. The window made narrow then wide in the middle of 1,000 rows, the scale and the language changed: the same world in sight.
7. An item of several elements, of none; 32 and 33 rows; the list read again while it is scrolled.
8. The existing tests of Solo, unchanged.

## Out of scope

Lists that scroll sideways; the catalogue; favourites and filters.

## Order of work

1. `ui::window` and its tests. 2. The gaps, heights and correction, over a test list. 3. The keyboard and `Recall`. 4. Solo. 5. The measure.
Each step is a commit that builds alone.

## Decisions for the owner (all as recommended)

1. **Rows built and thrown away** (recommended), or recycled: quicker while scrolling, but each part of a row (focus, picture, state of
   its buttons, action) must then be reset without fault, or a click plays the wrong world.
2. **Heights measured** (recommended), or one height for all rows, given by the look: simpler, but it changes the format, and cuts the rows of
   packs that say more.
3. **The engine decides** which lists do it (recommended), or a key in the look.
4. **32 rows or fewer built whole** (recommended), or always the same way: one path only, but small lists take a risk for nothing.
5. **1,000 worlds under one frame is the promise**, 10,000 only measured (recommended), or both promised.

## Approaches weighed

1. Gaps in the place of what is out of sight, in the list's own column (**proposed**): the wheel, the bar and the layout of packs stay.
2. Rows placed by hand (`Absolute`): no gap, but the engine would do again what the layout does (width, `gap`, `center`).
3. Pages, or "show more": little code, but the list is no longer one, and a world is looked for page by page.
4. Only the first hundred found, with "refine your search": the simplest. The others could not be reached without a search.
