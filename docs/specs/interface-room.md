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
- Rules on the root, on what is not a Panel, a List, an Image or a Text, or in a display of gauges (a mod's
  screen has had rules since, on its window: `docs/specs/layout-primitives.md`); more than 16; bounds no room is within; a rule that changes
  nothing.

**A limit.** The room is read from the last layout: a menu that opens shows its base layout for one
frame, and one more for each element with rules around another.

**First user.** Solo: beside the list from 900, the creation panel is above it under that, a row with its
two buttons; its picture is hidden where the panel is too low for the three. Under 620, the buttons of a
row go under the world's name. All four questions stay whole.

The others, all made for 800 x 450: the title's logo and gaps shrink, the pause's padding too; the
creation form, Multiplayer and the options take the whole height, lose their heading's decoration and
their picture, and the narrow column gets narrower; the rows of the options put what changes a setting
under its words.

### The scale (written, not compiled yet)

The automatic part stops at **0.8**: a text of 15 is never under 12 pixels unless the player asks for
smaller. The room is then 1200 x 675 at 960 x 540 and 800 x 450 at 640 x 360. The player's choice
enlarges the interface until 800 x 450 is left, instead of 1280 x 720: 125 % does something in a
1280 x 720 window, where it did nothing. Under 640 x 360 the interface shrinks again: 800 x 450 is always
left.

**A menu made before.** A pack's menu laid out for 1280 x 720 would lose its last buttons in 800 x 450. So
a menu says in how little it stands, `least_room: (width: 800, height: 450)`; one that says nothing keeps
1280 x 720, and the whole interface shrinks as before while it is there. It is a promise of the pack's:
nothing checks it when the file is read. The engine pack's own menus say nothing, but for the console,
which is over the game.

**Tests.** Every widget of the shipped title, pause, Solo, creation form, Multiplayer and options, at
640 x 360, 960 x 540, 1024 x 768, 1280 x 720, 1280 x 360, 800 x 900, 2560 x 1080 and 5120 x 1440 and at 50,
100 and 150 %: whole in the window and over nothing else, or whole across its scrolled column and no
higher than it. Solo across its threshold again and again: one width, one layout, the same nodes, focus
and scroll. A name half typed and selected in the creation form through the same.

Animations and styles are not part of this step.
