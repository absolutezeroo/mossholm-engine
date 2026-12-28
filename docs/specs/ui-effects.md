# Visual effects of the interface: tint, gradient, shadow, breathing (UI-06)

**The owner accepted the five recommendations on 2026-12-28** (at the end). After `docs/specs/ui-motion.md`, which left loops for
later. Will amend ADR 0079.

## Why

- **Words over a picture are hard to read**, so the survival pack lays one flat dark colour over its whole landscape, in six menus. A gradient
  would darken where the words are, and a shadow under the words would do the rest.
- **The same picture in another colour is another file** today: a dim icon, a red one.
- **The landscape does not live.** The prototype had a light that comes and goes on it, made by a system that knew the file's name.

## What Bevy gives, and what follows

- `BackgroundGradient`, `BoxShadow` and `TextShadow` are components it already draws, clipped and with round corners. **No shader is written.**
- They are colours: none changes the size of a node, and nothing is laid out again when one changes.
- **There is no opacity of a node with all it holds.** What breathes is one element's own picture or box, never what is inside it.
- **There is no blur of what is behind a node.** It would take the picture of the menu back from the card in a pass of its own.

## 1. Still effects

    (
        kind: Image(texture: "sun", tint: "ffd9a0c0"),
    )
    (
        kind: Panel,
        frame: (
            gradient: (toward: Right, colors: ["101217e0", "10121700"]),
            shadow: (color: "00000080", at: (x: 0, y: 4), blur: 12),
        ),
    )
    (
        kind: Text(text: "mossholm.menu.solo", shadow: (color: "000000b0", at: (x: 1, y: 2))),
    )

- **`tint`**, on an Image: its colours are multiplied by this one, its opacity too.
- **`gradient`**, in a `frame`, over its `background`: two to four colours, evenly apart, `toward` one of the four sides, or `round: true` from the
  middle to the edges.
- **`shadow`**, in a `frame`: a box's own, `at` 32 pixels at most each way, `blur` 32 at most. One a box.
- **`shadow`**, on a Text and in the `text` of a style: `at` 8 pixels at most each way, no blur (Bevy has none for words).
- Colours are written as everywhere: `RRGGBB`, `RRGGBBAA`, or one of the theme's by its name.
- A `frame` is also in mods' screens and in what is shown over the game: gradients and shadows are there too. `tint` likewise.

## 2. Breathing: in a menu alone

    (
        kind: Panel,
        frame: (gradient: (round: true, colors: ["ffe0a050", "ffe0a000"])),
        breathes: (ms: 6000, least: 40),
    )

- The opacity of the element's own picture or box goes from whole to `least` percent of it, and back, in `ms` milliseconds: 1000 to 60000. **Never
  faster than once a second**: nothing in a menu may flash.
- On an Image, or a Panel with a `frame` or an `image`, that holds nothing, out of a list and of a `Scroll`, **four at most in a menu**: it costs each frame.
- What the player reads or uses does not breathe: refused on every other element, on one that holds something, and in a look without buttons (those drawn over the game).
- **It stops** with its menu, while the window does not have the focus, and with `interface.less_motion`: then it is whole, as if the look said nothing.
- All in a menu follow one clock, begun when the menu opens, so that two of the same length stay together.

## 3. Less effects

No new setting. The still effects are cheap, and are part of how a look is read; `less_motion` already stops what moves.

**A look must be readable without them**: nothing says a state by a tint or a breath alone. That is for the owner's eyes, not a rule the loader can hold.

## Cost

- Still: one more rectangle drawn for each gradient or shadow. Nothing each frame.
- Breathing: one colour written a frame for each, four at most, and none laid out again.
- Measured before and after on the title and on Solo with `cargo xtask fly-bench`'s captures, by the owner: the CPU of the interface and the GPU.

## Compatibility

Every field is optional. A look made before is drawn as it was, to the pixel. No protocol nor world format changes. A mod's screen with a gradient is refused by
older clients, as any field they do not know.

## Refused, with the file and the element

Fewer than two colours or more than four; `toward` with `round`; an `at` or a `blur` too long; an unknown colour; `breathes` out of a menu with buttons, in a list or
a `Scroll`, on what is read or used, a fifth one, on a Panel that paints nothing; a time or a `least` out of its bounds.

## Tests

1. Format: each effect, each refusal; a style's text shadow inherited, changed by a second pack, and turned off with `None`.
2. Each gives the component it should, on a node whose size and place are those it has without.
3. Breathing, on a clock of the test's: whole at the start, at its least half way, whole at the end; still when the window loses the focus and with
   less motion; no `Node` ever written; nothing left when the menu closes, after fifty openings.
4. Every shipped look that does not use them has the same components as before.

## First users

The survival pack's title: a warm light that breathes over the landscape, from the side its sun is on, and a shadow under the box that says why the last session ended. No
gradient under its buttons: its landscape is already painted darker there. The flat veil of the six other menus is what a gradient would replace, once the owner has seen this one. The engine's own looks use none.

## Later, each when a real look needs it

- **Blur of what is behind**, behind a quality setting.
- **Masks**: a picture cut to a shape. Round corners already cut.
- **Pictures in several frames**: no pack has one for its interface. Blocks have `.mossmeta`, which would be the format.
- **Outlines** apart from the border, particles over a menu.

## Order of work

1. The format and its checks. 2. The still effects in the three places that draw a `frame`. 3. Breathing. 4. The survival pack's title. Each a commit that builds alone.

## Decisions for the owner

1. **Four effects now** (tint, gradient, shadow, breathing), the others when a look needs them (recommended); or blur and animated pictures at once: more to draw with, but a
   render pass and a format that no pack would use yet.
2. **Gradient and shadow in `frame`** (recommended), so in mods' screens and over the game too; or in the menus alone: less to test, but two kinds of `frame`.
3. **Breathing in menus alone, four at most, once a second at the fastest** (recommended); or over the game too, for a low gauge for instance: useful, but it says something, so it needs a
   rule of its own.
4. **No new setting** (recommended), or one that turns the still effects off: one more line in the options, for a cost that should not be seen.
5. **The survival title as the first user** (recommended), the other menus once the owner has seen it; or all six at once.

## Approaches weighed

1. A few named effects over Bevy's own components (**proposed**).
2. A material written by a pack: everything can be drawn, but a pack's shader runs on the player's card, breaks with each version of Bevy, and cannot be
   checked when it is read. Shader packs are a subject of their own.
3. Pictures only, drawn by the artist: no code, but a gradient of the size of a 5120-pixel window is a large file, and each colour is another.
