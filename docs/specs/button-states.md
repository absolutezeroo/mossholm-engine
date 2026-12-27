# The states of a button (UI-01)

First step of `docs/design/ui/MOSSHOLM_UI_ARCHITECTURE.md`, approved by the owner on 2026-12-27.

## Why

A menu's button and a mod screen's are drawn by two pieces of code. A screen's button shows a texture
per state (`textures`); a menu's accepts the same field, and ignores it without a word. A menu's
button shows its state by the theme's colour alone, painted behind its image: an almost opaque image
hides it, so that Play looks the same hovered, pressed and disabled.

## Design

- **Format**: none new. `Button(textures: (normal, hover, pressed, disabled))` works in a menu as in
  a screen. A state left out shows `normal`; without `textures`, the element's `image`; without
  either, the theme's colours. In a menu the size may be left out: a menu's button has the theme's.
- **One rule**: `ui::button::face`. `ButtonFace` is the state (disabled, then pressed, then hovered,
  then at rest), a component every `UiButton` has. One system reads it from the widget, a second
  paints it: the theme's colour, and the texture where there are some.
- **Later** (not now): a tint per state or a transition changes the painting system alone, which
  has the state of every button and what it is drawn with.
- **Nothing on hover but a handle**: the four textures are asked for when the button is built and
  held by it. A change of state writes `ImageNode::image`: no load, no entity spawned, no `Node`
  touched, so the clicked area and the nine-slice (`slice`, the same for every state) stay.
- **Focus** is the outline of `ui::focus`, drawn over any state; it is not a state.
- **The engine names no texture**: the names are the packs'.

Kept as they are: names, tab order, shortcuts, actions, and packs that write no `textures`.

## Approaches weighed

1. Textures per state, in the packs (**chosen by the owner**): whole control, a few small files more.
2. A tint by the engine: no file, but it mostly darkens, and is the same for every pack.

## Not here

Transitions, tints, named styles, layout, keyboard focus in mod screens (their buttons take none
today), a label that moves when pressed.

## Plan

Each step: the tests, seen to fail, then the code.

1. **The shared state** (`crates/game_client/src/ui/button/face.rs`, its tests in `face/tests.rs`;
   `ButtonPictures` and `picture_buttons` leave `screens/view.rs`).
   Tests: the order of the states; a state left out shows `normal`; through every state the button
   keeps its entity, children, bounds and slice, and only shows handles it already held; focus
   changes no face, and hover no focus; a screen's button shows its states.
2. **The menus** (`crates/game_client/src/looks.rs`, `game_content/src/screens/load.rs`).
   Tests: a menu's button takes `textures` without a size, a screen's still needs one; an unknown
   texture is refused; Solo's Play from a pack with file names of its own shows its four states and
   asks once; a pack with `image` alone, and one with neither, are drawn as before.
3. **The game pack**: hover, pressed and disabled of `mh_action` and `mh_soft`, painted by
   `tools/screen_textures/build.py`, and every menu that draws them.
   Test: the shipped menus load, with nothing refused.
4. **Seen**: `cargo xtask menu-check --offscreen` before and after, `OWNER_CHECKS.md`, `DESIGN.md`,
   the code map, the pack reference.

## Failure modes

Disabled while pressed; a button built disabled; a row built again while hovered; the same image in
two states; textures of a pack named otherwise; a press that slides off the button.
