# Searching and sorting the worlds (UI-06, first part)

**Validated by the owner on 2026-12-28**, the five decisions as recommended, with the precisions below. After
`docs/specs/ui-previews.md`. Amends ADR 0079.

What the owner asked for beyond the proposal, and what was settled while it was written:

- Every order can be **turned round** (`reverse-order`, and the value `direction`: "Latest first", "A to Z"). Worlds without a
  date stay last both ways.
- What an order says nothing of keeps **the order of the list** the game gives (not the name, as proposed first): the last
  played first.
- A button empties the search (`clear-search`), disabled while there is nothing to empty; **Ctrl+F** goes to the field.
- Escape: the question first, then the search, then the menu.
- The parts are not of the world list: the comparison is `game_client::search`, the field and its keys
  `menu::search`, the place kept in a list `ui::scroll::Anchor`.
- The measure is a test run by hand over 100, 1,000 and 10,000 worlds
  (`measure_the_search_over_many_worlds`), layout included, not `menu-check`. Its first numbers are in "Cost": the list that
  builds only what is in sight is decided from it.
- Favourites, filters and that list are apart.

## Why

Solo lists every world, the last played first. With a hundred of them, one is found by scrolling alone.

## What there is, and what follows

- A menu may already have a `TextField` and a `Cycler`, which the engine names and reads (the creation form). No new
  kind of element is needed.
- What is outside the `Scroll` is built once. The search is there, so what is typed, the cursor and the focus stay while
  the list changes under it.
- What a menu hides is not built (Tab would stop on it). So a search fills the list again, as a deletion does today.
- The recipe book and the catalogue look for lower case letters: "ete" does not find "Été".

## 1. In a look

    (kind: TextField(of: "search", hint: "mossholm.solo.search"), layout: (width: Px(280))),
    (kind: Cycler(of: "sort")),
    (kind: Button(on_click: [Do("reverse-order")]), children: [(kind: Text(value: "direction"))]),
    (kind: Button(on_click: [Do("clear-search")]), children: [(kind: Text(text: "mossholm.solo.clear"))]),
    (kind: Text(value: "found")),
    (kind: Text(text: "mossholm.solo.no_match"), visible_if: "no-match"),

- `field:search` and `cycler:sort` are widgets of `solo`, **never required**: a look made before has neither, and
  is as it was. A look with `field:search` must show something while `no-match` holds.
- `hint`, new on a `TextField`: a text shown while the field is empty. It takes no click and is never typed.
- `found`, a value: "3 of 100" during a search, nothing otherwise. It may be outside the `Scroll`.
- `no-match`: a search finds none of the worlds. `empty` still means that there are no worlds. `searching`: something is typed.

## 2. What is found

- A world is found when **each word typed** is somewhere in its name, its mode or its added packs, in any order.
- Upper case and accents do not count, either way: "ete" finds "Été" and "ÉTÉ" finds "ete". Other
  writings are compared letter for letter.
- 64 characters at most. Plain words: no pattern, nothing to escape.
- Its text is made ready once, when the list is read or the language changes, not at each letter.

## 3. The orders

| Order | Ties |
|---|---|
| Last played, the latest first (as today) | as the list is |
| Name, A to Z, accents aside, numbers by their value ("World 2" before "World 10") | as the list is |
| Trouble first: `blocked`, then `asks`, then `ready` | last played |

The order chosen is kept in `client.ron` (`interface.world_order`, `interface.world_order_reversed`). The search is not.

## 4. The keyboard and the way back

- Opening Solo gives the focus to what has it today, not to the search. Down, from the field, goes to the first world.
- **Enter** goes to the first world found, on Play, and starts nothing. **Escape** empties the field if there is something in it;
  a second one goes back, as today.
- Clearing the search **returns to the same world**: the one that had the focus, else the first that was in sight, is in sight
  again where it was.
- What was searched stays through a question, a deletion, and the way to the creation form and back. A world just made
  empties the search, so that it is seen. Leaving Solo for the title forgets it.
- Answers go by the world's id: an order that changes under a click never plays another world.

## 5. Cost

- The list is filled again when **what is found changes**, not at each letter: "mo" then "mos" with the same worlds writes nothing.
- One filling a frame at most, whatever was typed in it.
- Each filling builds every row found. So it is **measured first**, by the test named above. If a thousand worlds take more than
  one frame of 16.7 ms, the next specification is the list that builds only what is in sight (`ui-long-lists.md`); nothing of this look would
  change for it.

First numbers (2026-12-28, debug build, the game open beside it on a busy machine: **orders of size, not to compare**; the
rows of 1,000 are slower than those of 10,000 would have them):

| Worlds | List read | Letter that finds all | A tenth found | Same worlds found again | Nothing typed |
|---|---|---|---|---|---|
| 100 | 41 ms | 38 ms | 10 ms | 2.3 ms | 1.4 ms |
| 1,000 | 5.5 s | 1.6 s | 341 ms | 62 ms | 22 ms |
| 10,000 | 15.5 s | 5.1 s | 1.8 s | 158 ms | 118 ms |

What costs is the rows built and laid out: words that find nothing take 17 ms with 1,000 worlds, a frame where
nothing changes 22 ms. A thousand worlds are far over one frame.

## Compatibility

Old looks and old `client.ron` are read as before. Nothing changes on the network nor in a world's folder.

## Tests

1. Words: several, in another order, accents both ways, spaces alone, 64 characters, other writings, a name that is only
   signs.
2. Orders: ties, "World 2" and "World 10", no date; the choice kept and read back; an unknown one refused as any setting.
3. Menu, over 100 worlds: filter, open a question, cancel, clear, and be on the same world; delete the last one found;
   create one during a search; the list read again while typing; the field keeps the focus and its text throughout.
4. Fillings counted: none when the same worlds are found; one for ten letters in a frame.
5. Format: the hint, the new names, a look with a search and nothing for `no-match`, the engine's and older looks.
6. Pictures: those of the worlds found are asked for first, and none is read again.

## First users

The engine's own Solo and the survival pack's: the search and the order above the list, one over the other in a narrow
window.

## Out of scope

Searching in Multiplayer, the options or the packs, though the same parts would do; filters to tick; favourites; the
recipe book and the catalogue, which could take the same comparison later.

## Order of work

1. The comparison and the orders (no interface). 2. The widgets, the hint, the look. 3. The measure with a thousand worlds.

## Decisions for the owner (all as recommended)

1. **What is searched**: name, mode and packs (recommended), or the name alone.
2. **The orders**: the three above (recommended), or without "Trouble first".
3. **The order chosen is remembered** from one game to the next (recommended).
4. **Escape empties the search first** (recommended), or goes back at once.
5. **The focus** stays off the search as Solo opens (recommended: Enter plays, as today), or starts in it.

## Approaches weighed

1. Widgets the engine names, the comparison in the engine (**proposed**).
2. A search any `List` gets by itself: less to write in a look, but each list must say what is compared and what the
   order is, which only this one knows today.
3. Rows hidden instead of built again: quicker, but the keyboard would go through what is not seen.
