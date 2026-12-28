# Motion of the interface (UI-04, second part)

After `docs/specs/ui-styles.md` and the keyboard through the menus (`ui/recall.rs`). **Proposed: nothing of it is
written.** Packs will depend on the format, so the owner decides it first; it then amends ADR 0079.

## Why

A button goes from one picture to another in one frame, and a menu is there or not. A short passage says
what was touched and where one comes from. It must never make the player wait, nor move what they aim at.

## What Bevy gives, and what follows

- **A click falls where a node is drawn**: `UiTransform` moves the picked area too (`picking_backend.rs`). So a
  button never moves nor grows: only what is inside it does.
- **There is no opacity of a node with all it holds**: each colour has its own. Fading a whole menu would write every
  colour of it each frame. So a menu fades in under a **veil** of its backdrop's colour, one node over it.
- A change of `Node` lays the menu out again. Motion writes colours and `UiTransform`, never a `Node`.

## 1. A button's states: in a style

    "action": (
        slice: 4,
        textures: (normal: "mh_action", hover: "mh_action_hover", pressed: "mh_action_pressed", disabled: "mh_action_disabled"),
        text: (color: "$ink"),
        states: (
            hover: (text: "$bright"),
            pressed: (text: "$ink", shift: (x: 0, y: 1)),
        ),
        motion: (hover: 100, pressed: 70, normal: 100, disabled: 0, curve: Out),
    ),

- **`motion`**: how long the passage **to** each state lasts, in milliseconds, 0 to 1000. A state left out is
  immediate. `curve`: `Linear`, or `Out` (fast then slow, the default).
- **`states`**: what a state changes beside its texture. `text`, the colour of the words; `shift`, how far what is
  inside the button moves, 8 pixels at most each way. Left out, it is as at rest.
- Both are inherited, changed by `set` and by other packs, and turned off with `None`, one property at a time, as
  the rest of a style.
- The textures pass one over the other: the one that comes appears over the one that goes. All four are
  already held; none is read from the disk.
- **Interrupted, it goes on from what is shown**: leaving a button half lit darkens it from there, in as much of
  the time as there is way left. No jump, whatever the order of the states.
- **The state itself does not wait**: the click counts at once, and a disabled button is disabled at once. Only
  what is painted follows.

## 2. A menu that opens: in its look

    (
        appears: (ms: 180, fade: true, from: (x: 0, y: 12), curve: Out),
        root: (...),
    )

- `fade`: the veil goes. `from`: where the root comes from, 64 pixels at most each way.
- The menu that closes goes at once: a single menu ever takes the keyboard and the mouse, from the first
  frame, and the focus is placed before anything moves.
- Only when the player goes from one menu to another: not when the options change page or language, nor when
  a list is filled again.
- Menus alone, not mods' screens nor displays, as for styles.

## 3. Less motion

A setting, `interface.less_motion`, on the Video page, off at first: everything reaches its end at once. The
states, their textures and their colours stay. It may be changed while a menu is open.

The system's own preference is not read: the window library does not give it.

## Cost

Only what moves is visited: a component is there while a passage lasts and goes with it. A menu at rest costs what
it does today. The clock is the real one: the pause does not stop the interface. A frame longer than the
passage ends it.

A button with `motion` has one more node for each texture other than the one at rest, made with the button and not picked. One
without it has none and is drawn as today.

**Compatibility.** Nothing written, nothing moves: packs and the engine's own menus stay as they are.

## Refused, with the file and the style or the component

A time above 1000, a `shift` or a `from` too long, `motion` or `states` on a Text, an unknown colour, a property
of another state than the four, `appears` out of a menu.

## Tests

1. Format: each property inherited, turned off, changed by a second pack; each refusal.
2. Button, on a clock of the test's: the colours half way and at the end; hover left half way (no jump, and
   the time left); hover then pressed before the end; disabled in the middle; a time of 0 in one frame; a button
   despawned half way; its `Node` and the area a click falls on never change.
3. Menu: the focus and Escape from the first frame; opening another one half way; going back quickly many
   times; no second menu ever there; a list filled again plays nothing.
4. Less motion: the same end as with motion, in one frame, for each of the above.

## First users

The survival pack's `action` and `soft` styles (100 ms, 70 ms pressed, 1 pixel down), then its title, Solo, creation
form, Multiplayer, options and pause (180 ms). Not the loading nor the death screens: nothing to wait for there.

## Decisions for the owner

1. Times, state colours and `shift` in the styles; `appears` in the looks. Proposed: yes.
2. Buttons never grow nor move, only what is in them. Proposed: yes, for the clicks.
3. A menu opens under a veil and closes at once. Proposed: yes.
4. `less_motion` on the Video page, off at first. Proposed: yes.
5. Loops (a light that comes and goes on the landscape) are left for later. Proposed: yes: they cost each frame
   and need a rule for when they stop.

## Approaches weighed

1. A few properties, in styles and looks (**proposed**).
2. `bevy_animation` clips on the interface: free curves, but a clip a button, targets by name, and
   interruptions to write anyway.
3. Times in the theme, the same for every pack: less to write, but a pack could neither choose nor turn it off
   for one button.
