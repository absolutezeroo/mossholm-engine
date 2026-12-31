# Ways to lay out, each driven by a screen (UI-12)

`docs/design/ui/MOSSHOLM_UI_EXTENSIONS.md`, UI-12. The owner asked on 2026-12-31 for the rest of the interface to be written without waiting for each spec: the decisions below were taken so, each with what it was weighed against.

## 1. What is wrong

The canvas of a mod's screen, 320 by 240, always fits its window, and a look could not know that there is more. The recipes of the game's inventory were hiding the character: the three parts take 406, and nearly every window has 426 or more.

## 2. What is added

**Rules on the window.** `responsive`, which menus have, in a mod's screen too, with the same properties. What `when` bounds is the window, in the pixels of the look: 426 by 240 at 1280 x 720 and at 3840 x 2160, 480 by 270 at 1920 x 1080, 341 by 256 at 1024 x 768. Never less than the canvas, unless the window is smaller than that. A menu's rules measure the parent; here most parents are as large as what they hold, which a rule would change in turn. The window is changed by nothing in it, so a rule goes on any element, the root included.

**`gives_way_to`.** A property of a rule, in a mod's screen only:

    (name: "character", layout: (responsive: [(when: (max_width: 410), gives_way_to: "recipes")])),

In a window narrower than 410 the character is not shown while the recipes are. A button shows and hides the recipes, and knows nothing of the room.

Refused when the file is read: a name that no element has; an element that gives way to itself, to what is in it, or round to itself through others, since all of them asked for would show none; the property in a menu, whose conditions are the engine's.

**In place.** The nodes are changed where they are (`game_client/src/screens/room.rs`): the stack in hand, the search typed, the focus and the scroll stay. A window that changes the size of a pixel has the nodes built again, as before.

## 3. What packs and scripts may do

Packs: all of it. A look without rules is as it was. Scripts: nothing: what a script shows is a value, and the room is the player's.

## 4. What was asked for, and is not written

| Demand | Today | What would ask for it |
|---|---|---|
| Cards on as many columns as fit | A `List` in a row goes on as many lines as it takes, a `SlotGrid` has its columns; the look gives the width | A list whose width follows the window |
| Tags on several lines | The same `List`, and the strips of tabs | Tags that are not a list |
| Sections that open and close | `Toggle` on a named Panel | Several that close one another, or remembered from one opening to the next |
| A divider the player moves | Two Panels | A screen whose two halves are both too small |
| A free colour | The colours of the packs, as buttons | An appearance that takes any colour |
| A table | Rows with columns of the same width in the look, titles over them, the order chosen | Columns as wide as their longest word |
| Trees, maps, wheels | The wheel of the emotes, drawn by the engine | A feature that needs one |

## 5. Failure modes, each a test

- From wide to narrow and back, several times, with the recipes open: the same nodes, one or both shown.
- A window that changes the scale: built in its room at once.
- A window that stays: nothing written.
- Names unknown, itself, inside, in a circle.

## Decisions

1. **The window** (chosen), or the parent as in menus. The parent would need a size of its own in every look, for one that is the window's in the end.
2. **An element gives way** (chosen), or a condition on the room for `visible_if`. The second needs a condition of two things, the room and what is shown, so a language of conditions.
3. **By a width said in the look** (chosen), or as soon as the two do not fit, measured. What is measured changes with what is shown, and a word longer in another language would change the arrangement.
4. **The button knows nothing** (chosen), or a click that says other things by the room. A script or another button that shows the recipes gets the same.
