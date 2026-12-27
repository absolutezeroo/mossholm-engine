# The interface in any window (UI-02)

Second step of `docs/design/ui/MOSSHOLM_UI_ARCHITECTURE.md`, after `docs/specs/button-states.md`. The
owner approved on 2026-12-27 a least scale that stays readable, and a general property in place of the
`_cover_16x9` file names.

## Step 1: a picture's framing (done)

`Image(texture: .., fit: Cover, focus: (x: 50, y: 30))`. `fit` is `Stretch` without it, as before;
`focus` is the point kept in sight, in percent, its middle without it. Refused: with a `fill`, with a
`slice`, a `focus` without `Cover`. The texture's own size is read, never written in the look, so any
picture covers any element. `game_client/src/ui/fit.rs`.

The landscape was cut for the whole window by its file's name, whatever the size of its element.

## Step 2: layouts that answer to their room, then a least scale

The owner approved on 2026-12-28 a least automatic scale of 0.8, the player's own choice kept, and the
order below; and asked for a list of rules, `responsive`, in place of a single width.

**What is wrong.** Under 1280 x 720 the interface shrinks so that 1280 x 720 of its own pixels always
fit: at 960 x 540 a text of 15 is drawn 11 pixels high, at 640 x 360, 7. No layout can ever answer to a
narrow window, as none ever has less room.

### The rules (written, not compiled yet)

    layout: (gap: 14, responsive: [
        (when: (max_width: 900), direction: Column),
        (when: (max_width: 900, max_height: 500), gap: 6),
    ])

- `when` bounds the room the element's **parent** leaves inside its border and padding, in the
  interface's own pixels: `min_width`, `max_width`, `min_height`, `max_height`, one at least. All those
  written hold together. A minimum is reached, a maximum is not: `max_width: 900` and `min_width: 900`
  share every room between them, without a gap or an overlap.
- Every rule that holds applies, in the order of the file, property by property: where two say the same
  thing, **the last one is kept**. The layout is a function of the room alone, never of what it was.
- What changes: `direction`, `width`, `height`, `max_width`, `gap`, `padding`, `grow`, `hidden`.
- The nodes are changed where they are, never built again: a text being typed, its cursor, its
  selection, the focus and the scroll stay. The keyboard's widget is brought back in sight if its column
  was laid out again.

**What is refused** when the file is read (`game_content/src/screens/responsive.rs`):

- `hidden` on anything but a decoration: a panel, an image or a fixed text, without a condition, holding
  nothing else. No action, field, list or value of a menu can disappear.
- A rule that measures a parent whose size follows what it holds: the rule would change what chose it,
  and flicker. The parent needs a size of its own on the side measured: pixels, a percentage of a parent
  that has one, or `grow` where it is alone to take what is left. What is measured then depends only on
  what is above it.
- Rules on the root, on what is not a Panel, a List, an Image or a Text, in a mod's screen (its canvas has
  a fixed size) or in a display of gauges; more than 16; bounds no room is within; a rule that changes
  nothing.

**A limit.** The room is read from the last layout: a menu that opens shows its base layout for one
frame, and one more for each element with rules around another.

**First user.** Solo: beside the list from 900, the creation panel is above it under that, a row with its
two buttons; its picture is hidden where the panel is too low for the three. Under 620, the buttons of a
row go under the world's name. All four questions stay whole.

### The scale (next)

The automatic part stops at **0.8**: a text of 15 is never under 12 pixels unless the player asks for
smaller. The room is then 1200 x 675 at 960 x 540 and 800 x 450 at 640 x 360. The player's choice may
enlarge the interface until 800 x 450 is left, instead of 1280 x 720: 125 % does something in a
1280 x 720 window, where it does nothing today.

**Order.** The layouts first, then the scale: a least scale alone would push buttons out of the menus
that are not compact yet. Every menu is looked at in the sizes of the design review before the scale
changes. Until then no window leaves less than 1280 x 720, so the rules of Solo never hold in the game:
only the tests, which set the scale to come, show them.

**Tests.** Solo, at the scale to come, at 640 x 360, 960 x 540, 1024 x 768, 1280 x 720, 1280 x 360,
800 x 900, 2560 x 1080 and 5120 x 1440 and at 50, 100 and 150 %: each action inside the window, or whole
across the list. The same width from both sides, again and again: one layout, the same nodes, the same
focus and scroll. A text half typed and selected through the change. The other menus get the same tests
with their rules.

Animations and styles are not part of this step.
