---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-26)
date: 2026-12-26
decision-makers: project owner
consulted: Claude agent
---

# ADR-0079: The game's own menus are looks in packs, filled by a closed list of engine elements

## Context and problem statement

The owner's rule of 2026-12-26: everything the interface shows is set in `.ron`, the game's own menus as much as mod screens. The menus' colours and sizes already come from a pack's theme file; what is on each menu and where is still code. ADR 0071 gave mod screens a free look, but a menu needs things a mod screen does not: actions only the engine can do (create a world, join, quit), text fields, settings rows and lists of worlds, servers and packs.

## Decision drivers

- A pack changes the look, the placement and the pieces of any menu without engine code.
- One format and one interpreter for every piece of interface (ADR 0071's).
- A menu can never be left unusable: there is always a way back and a way to quit.
- A server never changes the menus a player uses to leave it or to reach other servers.
- No second copy of each layout kept in code.

## Considered options

1. A theme only: colours and sizes are data, each menu's layout stays code.
2. Menus are looks of ADR 0071's catalogue, with a few elements only the engine can fill.
3. A second format written for menus.
4. Menus built by scripts (Luau, ADR 0050).

## Decision

Chosen option: **2**.

> Summary: in the context of a game whose packs own its whole interface, facing menus that need engine actions and lists, we decided for ADR 0071's looks with a closed list of engine elements and actions, to get free menus from one interpreter, accepting that what the list cannot say needs a new engine element.

**Files.** `assets/ui/menus/<menu>.ron`, one per menu (title, solo, create, multiplayer, pause, options, loading, saving, the confirmations). The engine pack ships all of them; a later pack's file of the same name replaces it whole. The engine pack's files are also built into the program: a missing or refused file falls back on them, so no layout is written in code.

**Catalogue.** The elements of a screen look (panel, text, image, button), and:

- `Button` with an engine action (`Do("quit")`), from a closed list, each menu allowing its own;
- `TextField` bound to a named field of the menu (world name, seed, server address);
- `List` over a named source (worlds, servers, LAN worlds, packs, keys), with the look of one row, whose texts and buttons are bound to the row;
- `Setting` (one named setting) and `Settings` (the rows of a section, from its `section!` metadata), each drawn by the engine's widgets;
- `Tabs` and `Scroll`, and `Notice`, `Warning` and `Version` where the engine has something to say.

The widgets (switch, slider, cycler, text field, scrollbar) stay engine code, styled by the theme.

**Required pieces.** Each menu declares the actions and fields it cannot do without (Back or Cancel, Quit on the title, the confirmation's two answers). A look that leaves one out is refused whole. What the engine must add by state (Resume, Open to LAN, a warning before deleting) is shown or hidden by a condition from a closed list, never by the look.

**Trust.** Menus come from the packs installed on the player's computer only. A server's pack never replaces one (when looks are sent to clients, roadmap C5, engine menus are left out).

**Words** stay keys of the language files (ADR 0073).

### Consequences

- Positive: a pack restyles or rearranges every menu; mod screens and menus share the validation, the interpreter and the live reload.
- Negative: the engine's list of elements and actions is a format packs depend on: adding is easy, renaming or removing breaks packs.
- Negative: the menus' code is rewritten one menu at a time; until then both ways exist.
- Negative: free placement lets a pack make an ugly or confusing menu; only the required pieces are guaranteed.
- Code: `game_content` validates the menu looks; `game_client`'s `menu/` keeps each menu's behaviour and loses its layout. No protocol, hash or save change.

### Confirmation

- Loader tests: an unknown action or source, a required piece left out, a file too large or too deep.
- Each menu's existing tests run against the shipped look, found by the same button names; `cargo xtask menu-check` passes.
- No `Node` is laid out in `src/menu/` once every menu is moved.

## Pros and cons of the options

### 1. Theme only
- Pro: done already; no new format.
- Con: the owner requires layouts too.

### 2. ADR 0071's looks with engine elements
- See Consequences.

### 3. A format of its own
- Con: two interpreters, two validations, two things for a pack author to learn.

### 4. Scripts
- Pro: any behaviour.
- Con: no mod runtime yet (roadmap S0 to S6); a menu must work before any server or mod code runs.

## Settled when accepted

- Units: menus stay in logical pixels.
- A server never restyles a menu, the pause menu included.
- The title and the pause menu are moved first, since they use only buttons and texts.

## Amendment of 2026-12-28: `responsive` rules

A menu's element may change with the room its parent leaves inside its padding, in the interface's own pixels: `layout: (.., responsive: [(when: (max_width: 900), direction: Column)])`. The owner chose a list of rules over a single width, so that a pack may set several thresholds and combine width and height.

- `when` takes `min_width`, `max_width`, `min_height` and `max_height`; all those written hold together, a minimum reached and a maximum not.
- Every rule that holds applies in the order of the file, property by property, the last one kept. The layout depends on the room alone.
- A rule changes `direction`, `width`, `height`, `max_width`, `gap`, `padding`, `grow` or `hidden`, and nothing else: a rule never adds, moves or removes an element.
- **Required pieces** hold in every room: `hidden` is refused on anything but a decoration.
- A rule that measures a parent whose size follows its content is refused, as it could never settle.
- Menus only: a mod's screen has its own canvas, and a display of gauges takes none.

**The least room.** The interface's automatic scale stops at 0.8, so a small window leaves a menu less than the 1280 x 720 every menu was made for. A look says in how little it stands with `least_room: (width: 800, height: 450)`, from that to 1280 x 720. One that says nothing keeps 1280 x 720: the interface is then drawn smaller while the menu is there, and a pack made before loses no button.

Packs depend on this format: a bound or a property may be added, none renamed or removed, and the order of priority does not change. Details and limits: `docs/specs/interface-room.md`.

## Amendment of 2026-12-28: named styles

A pack says once how its buttons are drawn, in `assets/ui/styles.ron`, and an element takes it with `style: "action"`. The owner chose one file a pack, inheritance by `base`, and everything put in place when the packs are read.

- A style draws (`image`, `slice`, `textures`, `text`) and never lays out nor acts, so it cannot take a required piece away.
- Inheritance is property by property, a single texture included. A property left out is inherited, `None` turns it off, and `set` changes one for one element.
- Order: the theme, the bases, the style, `set`, the element's own fields.
- Names are the pack's own, or `pack:name` of a pack it depends on. By that whole name a later pack changes a style or a colour of another in every menu, without a copy of any menu; it cannot change its `base`.
- Colours are named once and used as `$name`.
- A wrong style is left out alone; a menu that uses it is refused, as for any error. A menu without styles is read as before.
- So far: the Button and the Text of menus. The engine's own menus use none, as the program reads them without a pack.

Packs depend on this format: a property, a table or a kind of element may be added, none renamed or removed, and the order does not change. Details: `docs/specs/ui-styles.md`.

## Amendment of 2026-12-28: reusable components

A pack says once how a few elements are put together, in `assets/ui/components/<name>.ron`, and a menu puts them in its look with `kind: Component(of: "question", ...)`. The owner chose typed things given, all put in place when the packs are read, and a component replaced whole.

- It lists what it is given: `texts`, `actions` and `parts` (whole elements), always needed; `images` and `styles`, which may be optional with a default. Left out, a value and `None` are three things. An Image turned off is no element.
- The element that uses it says `visible_if` and `place`, a closed list (`at`, `from`, `width`, `height`, `max_width`, `margin`, `grow`), which wins over the component's own layout and `responsive` rules one property at a time.
- What a component names is of its author's pack, what it is given is of the giver's. The names of its elements are of one use, always the same for the same files; actions, lists, fields and values are common.
- A later pack takes its place with `components/<pack>/<name>.ron`, which must be usable exactly as the first was; otherwise the first stays.
- Components, then styles, then every check there was, on the whole look. Elements are counted while they are written, and a problem names the components it came through.
- So far: menus. The engine's own use none.

Packs depend on this format: a table, a placed property or an optional thing may be added, none renamed or removed. Details: `docs/specs/ui-components.md`.

## Amendment of 2026-12-28: motion

A style says how long a button takes to pass to each state (`motion`) and what a state changes of what is inside it (`states`); a menu's look says how it opens (`appears`). The owner chose these few properties over free animations.

- The state never waits: a click, a disabled button and the focus count from the first frame. Only what is painted takes time.
- A button never moves nor grows, since a click falls where it is drawn: what is inside it is shifted.
- A passage interrupted goes on from exactly what is shown, between any states.
- `appears` has a `veil` and a `from`, each alone or both. The veil takes no click, and is not shown between two menus with the same thing furthest behind. A menu closes at once.
- `interface.less_motion` puts everything at its end at once.
- What says nothing moves nothing: looks made before, and the engine's own menus, are as they were.

Packs depend on this format: a property or a curve may be added, none renamed or removed. Loops, particles and other effects are later works. Details: `docs/specs/ui-motion.md`.

## Amendment of 2026-12-28: pictures and values of what is listed

A list may say what holds of each of its items (`visible_if` inside a row), and give each a picture kept by the game (`Preview`). The world list is the first with both; its values are given one by one, `details` staying as it was.

- Conditions are names from a closed list, computed from typed data. A look compares nothing: its cost is known, and a wrong name is refused when it is read. What a row must offer is checked in each case an item may be in.
- A `Preview` says which textures of the pack stand for the picture until it is read, or when there is none. The engine names none.
- The picture of a world is `preview.png` in its folder. The client asks for it by the world's id and never knows where it is; it is judged (plain file, 1 MiB, PNG, 512 pixels a side) before it is decoded, and one refused is as if there were none.
- A world is never opened to draw its row, and nothing of a world depends on its picture.

Packs depend on this format: values, conditions and fields may be added, none renamed or removed. Details: `docs/specs/ui-previews.md`.

## Amendment of 2026-12-28: searching and ordering a list

The world list can be searched and put in another order. The owner chose what is searched (name, mode, packs), three orders that can be turned round, and that the order is remembered and the search is not.

- The widgets `field:search` and `cycler:sort`, the actions `clear-search` and `reverse-order`, the values `found` and `direction`, and the conditions `searching` and `no-match` are all optional: a look made before is as it was.
- A look with the search keeps it outside the `Scroll`, which is built again, and shows something when `no-match` holds; otherwise it is refused.
- A `TextField` may have a `hint`, a text shown while it is empty.
- What is compared, how, and what the keys do are the engine's: a look only places the parts.

Packs depend on this format: an order, a value or a condition may be added, none renamed or removed. Details: `docs/specs/ui-search.md`.

## Amendment of 2026-12-28: a choice drawn otherwise

A choice among many was made one arrow press at a time. The owner chose other drawings of the same choice rather than new widgets.

- A `Dropdown` or a `Radio` takes the name of any `Cycler` of the menu, and satisfies what requires `cycler:<name>`: the menu cannot tell which one a look has.
- What they look like is ordinary elements, built once for each choice in a `Popup` or a `Radio`: the value `choice`, the conditions `chosen` and `other`, the actions `open` and `choose`. A look where a choice could not be made is refused.
- Without children, they are drawn as the look `choices` says, which any pack may replace. The engine's names only the theme's colours.
- A setting with more than five choices is drawn so by itself: only the engine knows how many there are.

Packs depend on this format: a value or a condition may be added, none renamed or removed. Details: `docs/specs/ui-popups.md`.

## Amendment of 2026-12-28: what is said beside an element

An element of a menu may have a `tip`: `Text` with a key of the language files, or `Value` with a value of the item it is in. It shows while the pointer rests on the element or the keyboard is on it, on a disabled button too.

- How it is drawn is the look `tips`, with the value `tip`, replaced whole by any pack. The engine's names only the theme's colours.
- It takes no click and no focus, and nothing a player has to know is there alone: `required` does not count it.
- When it shows and where it goes are the engine's.

Details: `docs/specs/ui-popups.md`.

## Amendment of 2026-12-28: what just happened

What passes is told apart from what lasts (`notices`): a look `messages`, over every menu and the game, with the list `messages`, its value `message` and its conditions `error` and `done`.

- What may be told is a closed enum of the client (`PlayerMessage`), each with its words in the language files; never a free string, and nothing from the server or a mod, which have `notices`.
- Three at once, sixteen waiting at most; four seconds, eight for an error. These are the engine's, not the look's.

Details: `docs/specs/ui-popups.md`.

## Amendment of 2026-12-28: what may be done with an item

A row held one button for each action, and three more were wanted (rename, copy, show the folder). The owner chose an element that a look composes rather than a menu drawn by the engine.

- `Actions` is a Button that does `open` and one `Popup`, with the actions, values, conditions and tips of the item it is in. A look says which actions are there and how all of it is drawn; the engine, when it opens, closes and what the keys do.
- A right click on the row and the Menu key open it too, beside its button. A right click presses nothing in such a row.
- Only the items of `worlds` have it, since their menu builds what it opens. Another list is added with the screen that needs it.
- `rename`, `copy`, `show-folder` and the condition `copying` are optional; with `rename`, a look must have its question. A look made before is as it was.

Packs depend on this format: an action may be added, none renamed or removed. Details: `docs/specs/world-actions.md`.

## Amendment of 2026-12-28: visual effects

The same picture in another colour was another file, words over a picture needed a flat veil, and nothing of a menu lived. The owner chose four named effects over Bevy's own components rather than shaders written by packs.

- `tint` on an Image; `gradient` and `shadow` in a `frame`, so in mods' screens and over the game too; `shadow` on a Text and in the `text` of a style.
- `breathes`: the opacity of an element's own picture and box goes down and back. In a menu with buttons alone, on what holds nothing, four at most, once a second at the fastest. It is whole with `less_motion` and while the window is not in use.
- None changes a size nor a place, and there is no setting for the still ones.
- Blur, masks and pictures in several frames wait for a look that needs them.

Packs depend on this format: an effect may be added, none renamed or removed. Details: `docs/specs/ui-effects.md`.
