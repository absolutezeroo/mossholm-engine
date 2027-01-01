# The interface without a mouse, and easier to read

UI-13 of the roadmap (`docs/design/ui/MOSSHOLM_UI_EXTENSIONS.md`, section 9). Decided by the agent on 2026-12-31, the owner having left the choices of the interface to it.

The menus are used whole from the keyboard. A mod's screen was not: only one that asks something had stops for Tab, and no slot, recipe, item of the catalogue or tab could be reached. No controller did anything. A player who reads badly could make the whole interface larger, nothing else.

## 1. The keyboard on the slots

**The keys move a pointer.** The slot that has the keyboard is under the pointer for everything that asks: its colour, its tooltip, the recipe laid in the grid, the number keys of the catalogue. A key pressed there is a click there. So a slot does by the keyboard what it does by the mouse, a mod's look says nothing more, and what a later step gives to the pointer the keys have.

| Key | Does |
|---|---|
| Arrows | The nearest slot or button that way, in the whole screen; from a button too. At the end of the recipes, of the catalogue and of its tabs, the next row |
| Tab, Shift+Tab | The next control. Rows of slots are one: the keyboard comes back where it was in them |
| Enter | A click: takes the stack, puts it down, makes, chooses a tab |
| Space | A right click: takes half, puts one |
| Shift with Enter | As with the mouse: sends the stack away, makes all |
| Ctrl+Enter | A double click: gathers |
| R | A middle click: sorts; in the catalogue, a whole stack |
| Delete, Shift+Delete | Throws one of what is in hand, all of it. Nothing in hand: nothing. No move out of the slots throws |
| Escape | Puts back what is in hand, then closes |

- These are the interface's own keys, as Enter and the arrows of the menus: they are not in the list of the player's keys. A key of the player's that is also one of these (the inventory's, on R) does both.
- A key held repeats the arrows alone: a held Enter takes one thing.
- **A column is kept**: going down through a short row and out of it comes back under where it began.
- The mouse has the pointer again as soon as it moves, turns its wheel or a button goes down. Until then nothing is pointed at where it was left, on a button either. The keyboard then stays where it was, for the next arrow.
- What is in hand is drawn at the corner of the slot, not over what it holds.
- Every screen has this, those that ask nothing too.

## 2. A controller

**In the interface, a controller presses the interface's keys.** One place translates; every menu, list, field and slot works as from the keyboard, and what is written later does too.

| Button | In the interface | In the game, by default |
|---|---|---|
| Cross, left stick | Arrows (held, they repeat) | Stick: walk, whole speed in eight ways. Cross: up the view, left and right the previous and next item, down throw |
| South (A) | Enter | Jump |
| East (B) | Escape | Sneak |
| West (X) | Space | Pick the block aimed at |
| North (Y) | Shift+Enter | Inventory |
| Shoulders | Shift+Tab, Tab | Previous, next item |
| Triggers | - | Left: use. Right: break |
| Left stick pressed | R | Sprint |
| Right stick | Page Up, Page Down | Look |
| Right stick pressed | Delete | - |
| Start | Escape | Pause: nobody else's |

- The buttons of the game are the player's, on a page of the options and in `client.ron` (`keys.pads`, by names such as `PadSouth` or `StickUp`), apart from the keys: who changes a key keeps the button. A pack's action says its own, `pads`.
- **A press that opened a screen does nothing in it**, and one that closed it does nothing in the game: a button counts where it went down. In the interface it is
  the interface's alone: Y, which opens the inventory in the game, does not close it, it is Shift+Enter there. The cross and the stick are also
  read by an action that a screen listens to, if the player gives it one.
- A window that has not the focus reads no controller, and lets go of what was held: the system tells every window of them.
- Sensitivity, the dead zone and the vertical way are settings (`client.ron`, section `pad`).
- The right stick is a mouse that moves: the free camera and the wheel of the emotes have it too, and the mouse's own sensitivity counts.
- Several controllers are one. One that is taken away lets go of all it held.
- Typing a text from a controller needs the system's own keyboard.

## 3. Easier to read

| Setting | Does |
|---|---|
| `interface.text_scale`, 1 to 1.5 | Larger texts, apart from the interface's size: menus, screens, displays, tooltips. A menu asks for as much more room, and its rules (`responsive`) count the room as if the words were of their usual size: what stands in a window stands in it with larger words |
| `interface.contrast` | Backgrounds opaque behind words, borders and the focus wider and brighter. A light tint that words would be lost on stays one, and what covers the game or says nothing over it stays as it is |
| `interface.hud_opacity`, 0.3 to 1 | What is over the game, but for notices and messages |

The interface's size, less motion and the arrangement of the displays were there.

## 4. What packs may do

Nothing to write: a look has all of it. A theme may give `contrast: (..)`, the colours and widths it takes when the player asks for contrast, over those the game makes of it. A pack's action names its buttons of a controller, `pads`, beside its `keys`.

## 5. Left out

- Touch: no device to try it on.
- A size for the system's cursor: the system has it.
- Reading aloud: the widgets say what they are to the system (AccessKit); nobody tried it with a reader, so nothing is claimed.
- Vibration.
- Pictures of buttons, and hints that change with the device in hand: their names in the options, as for the keys.
- Walking slowly by pushing a stick a little: the message a client sends of its moves has ways, not speeds.

## 6. Failure modes, each a test

- An arrow with nothing focused; past the last slot; from a slot that is gone; into what is hidden or scrolled out of sight.
- A held Enter; a mouse that moves while the keys point; a stack in hand as the screen closes.
- A button held while a screen opens and closes; a controller taken away with a stick pushed; two controllers.
- Larger texts in the smallest window.

## 7. Steps

| Step | What | State |
|---|---|---|
| 1 | The keyboard on the slots, every screen | written 2026-12-31 |
| 2 | The controller | written 2026-12-31 |
| 3 | Larger texts, contrast, opacity | written 2026-12-31 |

## Decisions

1. **The keys move the pointer** (chosen), or each thing of a screen answers keys of its own. The second is as many places to forget one.
2. **The nearest thing that way, by where it is drawn** (chosen), or neighbours written in the looks. No look has them, and a second pack that restyles a screen would have to write them again.
3. **A controller presses keys in the interface** (chosen), or is a second input that every widget reads. The first leaves one behaviour to try.
4. **Fixed keys in the interface** (chosen for now), or in the player's list. They are those of every system, but for `R`; the actions of the game stay the player's.
5. **A theme made from the pack's** for contrast (chosen), or one the engine ships. The second would be over the colours of a pack that never heard of it, dark words on dark included.
