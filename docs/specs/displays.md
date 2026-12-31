# What shows over the game shares the screen (UI-10)

The owner gave the rest of the interface's plan to be finished without waiting for each specification to be accepted (2026-12-31): the
decisions below are taken, each with its reason, and are the owner's to change. It follows `UI-10` of
`docs/design/ui/MOSSHOLM_UI_EXTENSIONS.md`, and ADR 0086 for the displays of gauges.

## Why

Each display places itself, `at` so many pixels from a corner, and knows nothing of the others. Life and hunger of the game pack are 73 pixels from
the bottom because its block bar is 60 high; a second pack that shows a gauge there draws over them, and so does a taller bar of a third.
Subtitles, statuses and messages are kept apart by numbers written in three files. And no player can move any of it.

## 1. What a pack writes

A display says **where it would like to be**, and the game gives it a place:

    // assets/ui/hud/quest.ron
    (
        place: (at: TopRight, line: 3, order: 0, or: BottomRight, priority: Normal),
        root: (kind: Panel, layout: (direction: Column, padding: 8), children: [ .. ]),
        short: (kind: Text(value: "wood")),
    )

| | |
|---|---|
| `at` | One of eight regions: the four corners, `Top`, `Bottom`, `Left`, `Right`. Not the middle: it is where the player aims |
| `line` | How far from the edge, 0 the nearest. Without it, after all those that say one |
| `order` | From left to right among those of the same line of `Top` or `Bottom`, which stand side by side. In the other regions each has a line of its own |
| `priority` | `Extra`, `Normal` (without it) or `Essential`: who gives way first when there is no room |
| `or` | The region it goes to when its own has no room, in its shorter form if it has one |
| `short` | The same said in less: shown in the place of `root` before anything is left out |

- Displays that ask for the same line, region and order stand in the order of their full names (`pack:name`): the order in which packs are loaded changes nothing.
- The words that name a display to the player who arranges them are the text `<pack>.hud.<name>`; without it, its name.
- The displays the engine draws may have a `place` too, in their look: `block_bar`, `notices`, `messages`, `statuses`, `subtitles`, `crowded`. Not the crosshair,
  which is where the aim is.
- **A look without `place` is drawn as before**, over the whole window, where it says. It takes no room from the others, and only `hidden` can be changed by the player, in `client.ron` alone: without a place it has no frame to take in the screen where they are arranged. An old pack is not
  touched; an old block bar with new displays may be drawn over by them, as it was.
- With a `place`, the root is as large as what it holds or as its `layout` says, in pixels or in percent of the window. It has no `at`, and nothing in the look has `responsive` rules: the room it
  would answer to is given by the same rules. `short` is for that.
- How far from the edges they stand, how far from one another, and how much of the middle is left clear are the theme's: `display_margin`, `display_gap`, `display_clear`.

## 2. Who gets the room

One function without state, `ui::places::arrange`: the window, what is shown and its sizes, what the player chose, and out come the places. It is asked again when one of them changes.

1. What the player placed stands where they put it. The others go round it.
2. Each region is filled from its edge, line after line. One that would cover what is already there goes further in, until it is clear of it.
   `Top` and `Bottom` stop at half the height, and nothing automatic covers the middle.
3. When a line has no room left, one display of its region gives way and all is done again: first `short`, then the region of `or`, then it is not shown. The first to give way is the one of
   the least priority, then the one that came from another region, then the furthest from the edge.
4. The block bar, the notices and the messages never give way. A message that lasts four seconds takes no place from a notice: neither can push the other out. In a window so low
   that one of them has room nowhere else, it goes over the middle before it covers another.
5. What is left out is counted, and the look `crowded` says how many, where there is room left for it.

A display that shows nothing (its condition does not hold, its pack is gone) has no size and takes no place.

**Not done**: a display is not made smaller by the game to fit; only the player changes its size. Text that shrinks as a quest arrives is worse than one line less.

## 3. The player arranges them

From the pause menu, "Arrange the displays". The game goes on behind.

- Each display has a frame with its name, those that show nothing now included. The frame is dragged; it holds to the edges, to the middle lines and to the sides of the others when it comes near them, unless Alt is
  held.
- Without the mouse: Tab goes from one to the next, the arrows move it by 8 pixels, with Shift by 1; `+` and `-` change its size from 50 to 200 %; Delete hides it or shows it; Backspace puts it back; Ctrl+Z undoes; Escape goes back to the pause.
- The same as buttons in the look `arrange`, which a pack restyles as any menu: done, undo, larger, smaller, hide or show, reset, reset all.
- Notices and messages can be moved, not hidden: "this world no longer saves" has to be read.
- It is kept in `client.ron`, section `displays`, by the full name of each: the nearest of nine points of the window, the distance from it, the size, whether it is hidden. A window of another size keeps the distance from that point and brings the display
  back inside.
- **What is kept of a pack that is gone stays in the file**, takes no room, and is found again if the pack comes back.
- Another world with other packs has the same block bar: the arrangement is the player's, not the world's.

## 4. What scripts say in a display

A display reads gauges, and a gauge is a number that measures a body. A quest has a title and a boss a name: nothing let a script write one. This is the hole a second pack would meet first.

**A display `shows` a screen of values alone.** The definition of a screen (`screens/<name>.ron`) already says names, kinds and bounds, checked at start and known to both sides before a player joins. One that has only `values`, none of them an item, may be shown over the game as well as opened:

    // screens/errand.ron
    (values: [(name: "title", kind: Text(max_length: 48)), (name: "done", kind: Number(min: 0, max: 5)), (name: "last", kind: Flag)])

    // assets/ui/hud/errand.ron
    (shows: "errand", place: (at: TopRight, line: 1), root: (kind: Panel, children: [(kind: Text(value: "title")), (kind: Progress(value: "done")), ...]))

| | |
|---|---|
| `displays.show(player, screen)` | Shows it to that player, with none of its values given; one that is shown stays as it is |
| `displays.set_number`, `set_flag`, `set_text` `(player, screen, name, value)` | Gives a value, judged as those of an open screen are |
| `displays.hide(player, screen)` | It goes, with what it says |

- In such a display a name is first one of the screen's values, else a gauge: life may stand beside the name of the boss. `visible_if` compares a number between the bounds of its file as it does a gauge, or names a flag, its own before a rule of the modes that has the same name. A name that this world does not have is told in the client's log, and what reads it is left out.
- It has no session: nothing is asked of the player there, and several are shown at once, 16 at most.
- A player is told once a tick at most of a value, with the last one, and only when it differs. 64 messages a tick, the rest in the next ones, the first changed first.
- Any pack may show any, as any may open any screen; a second pack draws it its own way with a display that `shows` the same screen and `replaces` the first.
- Nothing is saved: a player who comes back is shown it again by the script, in `players.on_joined`. It goes with the session, and when the scripts are read again, since who wrote it knows of it no more.
- A text is shown as it is given, on one line that wraps where the look says, never looked up as a key: a title may be a player's own words. The words that never change are the look's, by key. A sentence in the reader's language is the look's too, with what the script gives put in it: `Text(text: .., with: [..])` (`docs/specs/rich-text.md`).
- **No value that is an item** (`ValueKind::Item`): an item and how many. No look draws one yet, not even in an open screen, where only the columns of a list are drawn as items: a display that took one would show nothing of it. The picture of an item is said by its name: a text value `my_pack:thing` put in `<item:{0}>`.
- No script reads what is shown: it is what scripts said.

A line that lasts a while and goes by itself is still `players.tell`; a bar over a creature, a mark in the world or a number that flies off a blow are drawn in the world, not here: they need a rule of who may
know what, and are a feature of their own.

## 5. Failure modes, each a test

- The same displays in both orders of loading: one arrangement.
- 640 × 360, 960 × 540, 1280 × 720, 2560 × 1080, 5120 × 1440, with everything the game can show at once: nothing covers anything, the block bar is whole, the middle is clear.
- A window with no room at all; a display wider than the window; sizes of 0 and not finite.
- A display that grows and shrinks at each frame: the others follow, none flickers between two forms at one size.
- A choice for a pack that is not there; a file with 10,000 choices, a size of 0 or 100,000 %, a distance out of the window.
- Undo after nothing, reset of what was not moved, the pause closed while one is dragged, the link lost meanwhile.
- A script that shows a screen that asks something, one that is not declared, a text too long, a value never given, a value before it is shown, a thousand changes in a tick, one hidden and shown again in a tick, a player who left.

## 6. Steps

| Step | What | State |
|---|---|---|
| 1 | `place`, `short` and their checks in `game_content`; the theme's three sizes | written 2026-12-31 |
| 2 | `ui::places`: the arrangement, the client's displays placed by it; the shipped looks say their place; `crowded` | written 2026-12-31 |
| 3 | The player's choices in `client.ron`, their sizes | written 2026-12-31 |
| 4 | The screen where they are arranged | written 2026-12-31 |
| 5 | What scripts say in a display, with its example (`content/examples`, the errand) and its test | written 2026-12-31 |

## Decisions

1. **Regions and lines, not coordinates** (chosen), or a grid of cells. Cells would let a pack say exactly where, and two packs collide again.
2. **A display without `place` is left as it was** (chosen), or placed by its corner. The second would move what a pack made on purpose.
3. **Two forms at most, written by the pack** (chosen), or the engine dropping decoration by itself. It cannot tell what is decoration.
4. **One arrangement for all worlds** (chosen). By world, a player would do it again for each.
5. **Scripts tell values, the look is the pack's file** (chosen), or a script that builds a display. The second would send looks to clients, which INV-17 and ADR 0071 leave out.
6. **What it may say is a screen's definition** (chosen), or a kind of file of its own. The second would say names, kinds and bounds a second time, in the registry snapshot too, for the same thing.
