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
- **By tasks, behind the frame**: bands of 64 rows each, and the picture before stays until the new one is whole. During a drag one is drawn at a time, then the
  next as the character is turned by then.
- **Nothing is kept of what is not seen**: the picture goes with the screen, and as soon as its panel is hidden.
- **One pixel of it is one of the window.** It had 320 on its longest side until 2027-01-01, and was made two or three times larger on an ordinary screen: it was
  blurred. 2160 at most now, the height of a 4K screen.
- Its pose is that of a body that stands, worked out apart: in first person, the model in the world is bent for its own player's eyes and has no head.

## The choices made

1. **Drawn on the CPU**, not by a camera.
2. **Still**: it does not breathe nor walk. Moving, it would be drawn at each frame.
3. **What it holds is not drawn**, nor the colours of statuses, nor the light of where the player stands.
4. **First use**: the survival inventory, on the left. The recipes take its place when they open: both would not fit in the canvas of 320 by 240.
5. **Not creatures**: no screen shows one yet. What draws the character (`character/raster.rs`) will draw them the day one does.

## Models of anything else (UI-14)

**Written on 2026-12-31**, the owner having asked for the rest of the interface without waiting for each spec.

What was asked: a cached picture or a view one turns, of a block, a tool or a creature. The two were compared:

| | A picture kept | A view one turns |
|---|---|---|
| Cost | Once for each item, two a frame at most, then nothing | A picture again at each step of a drag, as the character's; a camera's pass at each frame otherwise |
| Fits | A slot, a row, a sentence, a tooltip | One thing at a time, large |
| Asked for by | Every slot | No screen: neither a shop, nor a recipe, nor a mode shows one thing apart |

**The picture is the one that was missing.** A block and an item with a picture had theirs; an item with a `.glb` had none, and its slot said its name.
It is drawn from the model once loaded (`character/held/modelled.rs`), by what draws the character (`character/pieces.rs`): its head at the upper right,
its edge at the upper left, as the picture of an item is. `icon: (turn: .., size: ..)` of its look changes that, as for a block. Until it is
drawn, by a task, or if it cannot be (no such file, more than 20 000 triangles), the slot says the name, as before. A file read again (F3+R of the characters) has its picture drawn again.

**The view one turns is not written.** A screen that shows one item apart would ask for it: a `Figure` that says of what. It would be drawn as the
character is, on the CPU and only when it changes, and end with the screen. A creature the same way, the day a screen has one.
