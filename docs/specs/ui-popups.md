# Choices, tooltips and messages (UI-06, third part)

**The owner accepted the five recommendations on 2026-12-28** (at the end), with these points: reuse the components, let packs change all of
how they look, keep them responsive and old looks as they were; **messages are typed**; the context menu stays on the roadmap; the engine imposes
nothing of the survival pack's style. All but the context menu is written (amendments of ADR 0079). After
`docs/specs/ui-long-lists.md`.

## Why

- **A choice among many is made one by one.** The kit has one widget for it, the `Cycler`: two arrows. For the size of the screen or the
  language, the player presses an arrow ten times without seeing what is offered.
- **A disabled button does not say why**, nor what a short word means: the row or the page must have room for it.
- **What was just done is not told.** An order of the worlds that could not be saved is a line of the log. What lasts has a place in game
  (`notices`), and nothing on the title.

## What there is, and what follows

- Every choice is already the same thing for the engine: a name (`cycler:sort`), words, the one chosen, and `ValueChange<usize>`. **Another way
  to draw it changes nothing for who reads it.**
- Bevy 0.20 has the behaviour of a list box (`ListBox`), of radio buttons (`RadioGroup`) and of what is placed beside something and turns to the
  side with room (`Popover`), without any look. Its `Popover` goes by its parent: in a `Scroll`, it must also escape the cut (`OverrideClip`).
- A `Scroll` is emptied and filled again, and a long list throws rows away. What is open over a row must go with it.
- One Escape does one thing (`EscapePresses`), in an order: the screen, the search, a question, a question over everything.
- **Confirmations exist**: a question holds the keyboard and starts on the answer that changes nothing (`ui::recall`). Checked on 2026-12-28: Tab
  stays among the answers, Escape gives the safe one, the focus comes back after. The mouse is held only by a question over every
  screen, which covers the window; one asked inside a menu (Solo) replaces its list and leaves the rest of the menu to the mouse, whose
  buttons drop the question or do not touch it.
- The slots of screens have a tooltip of their own, of items (`screens::tip`). It stays as it is.
- The rule of the catalogue of elements: one is added **when a real screen needs it**.

## 1. A choice, drawn three ways

    (kind: Cycler(of: "sort")),                       // as today
    (kind: Dropdown(of: "sort"), layout: (width: Px(220))),
    (kind: Radio(of: "sort"), layout: (direction: Row, gap: 8)),

- All three take the same names, and a look with any of them satisfies what requires `cycler:<name>`. No new name for packs to learn.
- **Dropdown**: a button with the choice made. Click, Enter or Space opens the list, on the choice made (not Down, which goes from row to
  row in the options); Up, Down, Home, End, Page Up and
  Page Down go through it, a letter goes to the next choice that begins with it (accents aside, `search::folded`). Enter or a click chooses and
  closes; Escape, Tab or a click elsewhere closes and changes nothing.
- The list is under its button, or over it where there is more room, never out of the window, and scrolls past the height its look gives.
- **Radio**: every choice in sight, one marked. Tab stops on the group once, the arrows choose. For a few words at most: a look that puts
  many there makes a tall group, not an error.
- **What they look like is made of ordinary elements**, so that styles, textures per state, icons and `responsive` need nothing new:

      (kind: Dropdown(of: "sort"), children: [
          (kind: Button(on_click: [Do("open")]), children: [(kind: Text(value: "choice"))]),
          (kind: Popup, layout: (height: Px(340)), children: [      // once for each choice; its height is the most it takes
              (visible_if: "other", kind: Button(on_click: [Do("choose")]), children: [(kind: Text(value: "choice"))]),
              (visible_if: "chosen", ..),
          ]),
      ])
      (kind: Radio(of: "sort"), children: [ .. ])                    // once for each choice

- Without children, they are drawn as `assets/ui/menus/choices.ron` says. The engine's is neutral, of the theme's colours; a pack replaces it
  whole. It also draws the long choices of the options.
- The **rows of the options** go by themselves: the engine makes a Dropdown past **five** choices (the size of the screen, the language) and a Cycler below.

## 2. What is open over a menu

One mechanism for the dropdown now, for a context menu one day (`ui::popup`):

- One at a time. Opening another, leaving the menu, filling its `Scroll` again or losing its button closes it, and **nothing is chosen**.
- The focus is in it while it is open, and back on its button after; if that is gone, `recall`'s rules find the next.
- Escape closes it before everything else in the menu; only a question over all screens comes first.
- The click that closes it does not also press what is under it.
- It is by the id of its item, never by a row: a list read again under it cannot make it act on another world.

## 3. Tooltips

    (kind: Button(on_click: [Do("reverse-order")]), tip: Text("mossholm.solo.reverse_tip"), children: [..]),
    (kind: Button(on_click: [Do("play")]), tip: Value("status"), children: [..]),

- On any element of a menu but a `Scroll`, a `Popup`, a `Template` and a `Slot`: a text of the language files, or a value of the item it is in (of a list, a
  template or a choice). A value with nothing to say has no tooltip. Not a value of the menu itself: some are written anew where they are shown, and
  no menu needs one said twice.
- Shown after half a second under the pointer, or with the keyboard's focus there as long; gone at the first key, click or scroll.
- **On a disabled button too**: that is where it is most needed.
- It takes no click, never the focus, holds no button. Words wrap at the width its look gives. It is under the element, or over it where there is more room.
- It is never the only place of what a player must know: `required` does not count it.
- Its look is `assets/ui/menus/tips.ron`, with the value `tip`: one for the whole game, made of ordinary elements and replaced whole by any pack. Not the
  theme as first proposed: a pack could not have given it a texture.

## 4. Messages

- What happened, once: "The world was deleted", "The settings could not be saved". **What lasts stays in `notices`**, in game.
- A look of its own, `assets/ui/menus/messages.ron`, over every screen and menu, picked by nothing: a list `messages`, its value `message`, its
  conditions `error` and `done`.
- Four seconds, eight for an error; three at once, the others wait, sixteen at most. The same message again, while it is there, starts its time over rather than being
  told twice. "Less motion" changes nothing of these times.
- **Typed**: a message is a variant of one enum, with what it names; its kind (`error`, `done`), its text's key and its time follow from the variant.
  No free string is ever shown.
- Any part of the client tells one with an event (`Tell`); the server and the mods do not: they have `notices`, already bounded.
- First ones: a world deleted, an order or a setting that could not be saved. The error of the world list stays above the list: it lasts until
  the next request.

## 5. The context menu waits

A world has two actions, both on its row. A right click that repeats them teaches nothing and hides nothing. It comes with the first third action
(rename, copy, open the folder), each of which is work of the `game` binary first. Section 2 is made for it.

## Compatibility

Every look read today is read as it was, and draws the same but for the options' long choices. `Dropdown`, `Radio`, `tip` and `messages.ron` are only
added. A pack without `messages.ron` has the engine's.

## Failure modes, each a test first

1. Open, then: the list read again, the row thrown away by a long list, the menu left, the window resized, another opened. Nothing chosen, one Escape for
   each thing, the focus where it should be.
2. No choice, one, two hundred; the one made no longer among them; words longer than the window; at the bottom and the side of a window of 640 x 360.
3. A click outside over a Delete button: it closes, and asks nothing.
4. The same choice made by a Cycler, a Dropdown and a Radio tells the same `ValueChange<usize>`, once, and none when it is the same.
5. A tooltip on a disabled button, on a row that goes, on a value that becomes empty; under a question that opens.
6. Forty messages in a frame; the same ten times; one told while a menu closes.
7. The shipped looks and the menus of older packs, unchanged.

## Out of scope

Several choices at once, choices typed freely, menus inside menus, messages with buttons or a history, dragging.

## Order of work

1. `ui::popup` and the Dropdown, over a test menu. 2. The options' rows, then the order of the worlds in the survival pack. 3. Radio. 4. Tooltips. 5. Messages.
Each a commit that builds alone and is of use alone.

## Decisions for the owner

1. **Other drawings of the same choice** (recommended), or new widgets with names of their own: clearer in a look, but each menu must then offer both.
2. **The options' rows change by themselves past five choices** (recommended), or a look says which: the engine alone knows how many there are.
3. **Tooltips on any element, by keyboard too** (recommended), or on buttons with the mouse alone.
4. **Messages apart from `notices`** (recommended), or one place for both: what lasts would be pushed down by what passes.
5. **The context menu waits for a third action** (recommended), or it is made now with Play and Delete.

## Approaches weighed

What was kept is the second for the choices: Bevy's `Popover` goes by its parent, which a `Scroll` cuts, and its `ListBox` wants items of its own
where a look must be able to put any button.

1. Bevy's behaviours under looks of ours (first proposed): keys and roles for screen readers come with them. Each is tried first against the points of
   section 2; one that does not hold is written here instead, as the scroll of long lists was.
2. Everything written here: no surprise, but the keyboard of a list box is already done and tested in Bevy.
3. Bevy's own styled widgets (`bevy_feathers`): made for editors, with a look of their own that packs could not change.
