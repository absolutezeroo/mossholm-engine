# The interface in any window (UI-02)

Second step of `docs/design/ui/MOSSHOLM_UI_ARCHITECTURE.md`, after `docs/specs/button-states.md`. The
owner approved on 2026-12-27 a least scale that stays readable, and a general property in place of the
`_cover_16x9` file names.

## Step 1: a picture's framing (written, not compiled yet)

`Image(texture: .., fit: Cover, focus: (x: 50, y: 30))`. `fit` is `Stretch` without it, as before;
`focus` is the point kept in sight, in percent, its middle without it. Refused: with a `fill`, with a
`slice`, a `focus` without `Cover`. The texture's own size is read, never written in the look, so any
picture covers any element. `game_client/src/ui/fit.rs`.

The landscape was cut for the whole window by its file's name, whatever the size of its element.

## Step 2: a least scale and compact layouts (proposed)

**What is wrong.** Under 1280 x 720 the interface shrinks so that 1280 x 720 of its own pixels always
fit: at 960 x 540 a text of 15 is drawn 11 pixels high, at 640 x 360, 7. No layout can ever answer to a
narrow window, as none ever has less room.

**The scale.** The automatic part stops at **0.8**: a text of 15 is never under 12 pixels unless the
player asks for smaller. The room is then 1200 x 675 at 960 x 540 and 800 x 450 at 640 x 360. The
player's choice may enlarge the interface until 800 x 450 is left, instead of 1280 x 720: 125 % does
something in a 1280 x 720 window, where it does nothing today.

**The layouts.** An element may say what changes under a width of its parent:

    layout: (gap: 14, narrow: (below: 900, direction: Column)),

- Only a few fields change: `direction`, `width`, `height`, `max_width`, `gap`, `padding`, `grow`, and
  `hidden: true` for a decoration. What a menu must offer cannot be hidden: the file is refused.
- The nodes are changed where they are, never built again: a text being typed, its cursor, the focus
  and the scroll stay.
- The width is the parent's, inside its padding. A parent whose own width follows its content would
  flicker between two layouts: such a look is refused.

**First user.** Solo: beside the list on a wide window, the creation panel goes above it under 900, its
picture hidden, and the buttons of a row go under the world's name. All four questions (delete, missing
content, repair, new land) stay whole.

**Order.** The layouts first, then the scale: a least scale alone would push buttons out of the menus
that are not compact yet. Every menu is looked at in the sizes of the design review before the scale
changes.

**Tests before the code.** Every menu, at 640 x 360, 960 x 540, 1024 x 768, 1280 x 720 and 5120 x 1440
and at 50, 100 and 150 %: each required action inside the window or in a scroll. A text half typed
through a resize. One layout for one width, whichever side it is reached from.

**To decide by the owner**: 0.8 as the least scale, and `narrow` as the packs' word for it (an amendment
of ADR 0079, as packs will depend on it).
