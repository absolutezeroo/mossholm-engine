# The player's character in a screen (UI-06, last part)

**Written on 2026-12-28 with the recommended choices, after the owner asked to finish UI-06.** They were not discussed one by one: they are at the
end, for the owner to change. Amends ADR 0071.

## Why

- **A player never sees their own character** but in third person: the inventory shows slots and nobody.
- **Blocks and items already have their picture** in every slot, drawn on the CPU as they are in the world (`held::shape::icon`). A look places one
  with a slot; nothing was missing there.

## What a look says

    (
        kind: Figure(turn: 20),
        layout: (width: Px(64), height: Px(120)),
    )

- The player's own character as its look has it: its body, its colours, the parts it wears, standing. It is as large as its place lets it.
- `turn`: the way it is turned when the screen opens, in degrees, -180 to 180. 0 faces the player.
- A drag with the primary button turns it.
- In a mod's screen only: no menu has a character before a world is joined.
- Its place, its size, its background and its frame are the look's, as of any element. The engine draws nothing round it.

## How it is drawn

- **On the CPU, no second camera.** Some twenty systems look for the one `Camera3d` (sounds, particles, culling, clouds), several of them for exactly
  one, and the light of the frame is shared by all that is lit. A camera for a picture would cost the card a pass at each frame, too.
- **Only when it changes**: another look, turn, size, or shading. Nothing is drawn at a frame where nothing changed.
- **Nothing is kept of what is not seen**: the picture goes with the screen, and as soon as its panel is hidden.
- 320 pixels at most on its longest side; a larger place shows it larger.
- Its pose is that of a body that stands, worked out apart: in first person, the model in the world is bent for its own player's eyes and has no head.

## The choices made

1. **Drawn on the CPU**, not by a camera.
2. **Still**: it does not breathe nor walk. Moving, it would be drawn at each frame.
3. **What it holds is not drawn**, nor the colours of statuses, nor the light of where the player stands.
4. **First use**: the survival inventory, on the left. The recipes take its place when they open: both would not fit in the canvas of 320 by 240.
5. **Not creatures**: no screen shows one yet. What draws the character (`character/raster.rs`) will draw them the day one does.
