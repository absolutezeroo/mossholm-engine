---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-24)
date: 2026-12-24
decision-makers: project owner
consulted: Claude agent (documentation of LDLib2, a Minecraft UI library)
---

# ADR-0071: Mod screens are free layouts in packs, split from a server-side definition of what they bind

## Context and problem statement

Inventories, chests and mod machines need screens, and the engine names no game content (INV-16), so screens come from packs. The owner wants a mod to give a screen its own look and placement: a screen the engine lays out by itself is not enough. Players install no mod: a mod lives on the server, which sends the client everything it needs to draw, as data and never as code (the owner's rule of 2026-12-24, ADR 0012). The inventory messages (ADR 0025, roadmap I3) and the screen session messages should land in one protocol bump, so this is decided before I3.

## Decision drivers

- Freedom of look: a mod places anything anywhere, with its own textures.
- Server authority: the client sends intents and never writes a value.
- No mod to install and no pack code on the client: joining a server is enough (ADR 0012).
- Changing a look costs neither a protocol change nor room in the registry snapshot (4 MiB preimage).
- Cost follows the screens players have open (ADR 0029).

## Considered options

1. The pack lists a screen's content, the engine lays it out.
2. One file per screen, content and layout together, hashed and sent in the snapshot (roadmap U0 as first written).
3. Two files: a server-side definition, hashed, and a client-side look holding a free layout.
4. Mod code builds screens on the server and sends the tree.

## Decision

Chosen option: **3**, the split blocks already have between definition (ADR 0021) and appearance (ADR 0022).

> Summary: in the context of an authoritative server and packs that need their own screens, facing the need for free layouts without trusting the client or filling the snapshot, we choose a hashed definition of what a screen binds and a client-side look that places it, to get full freedom of look, accepting two files per screen that must agree.

**Definition** (`screens/<name>.ron`, server and client, in the content hash): the closed list of what a screen can exchange: slot groups bound to containers, values (number, flag, text or item, each bounded) and actions. Each has a name; the wire uses its index.

**Look** (`assets/screens/<name>.ron`, in the server's pack, not in the content hash): the server sends it and its textures to the client as verified assets (roadmap C5), so a player installs nothing. It is a tree of elements from a closed catalogue, placed with `bevy_ui`'s flex, grid and absolute positioning. It refers to the definition by name. First catalogue: box, text, image (stretched, nine-sliced, or revealed by a value in a direction, which covers gauges and arrows), button (emits an action), slot and slot grid (each slot can be placed alone). Elements have hover, pressed and disabled appearances. An element's text, image and visibility may follow a value, so the server changes an open screen without sending a new layout. A new element is added when a real screen needs it.

**Behaviour on the client** is declared in the look (hover, tabs, scrolling, opening and closing panels, animations) and needs no round trip. It only changes properties of named elements. There is no expression language: a computed value comes from the server. Scripts sent by the server and run sandboxed on the client are left for a later ADR (it would change ADR 0012); they would change the same properties of the same elements, so nothing built here is replaced.

**Sessions**, on ADR 0025's `Ui` channel:

- Only the server opens a screen. A player has at most one.
- Values go server to client only, sent on change to the players viewing them.
- The client sends a slot action (ADR 0025) or an action index with its session number. The server checks the session, the index, reach, permission and rate, and drops anything from a closed session.
- The server closes a session when the block or container is gone, the player is out of reach or leaves.
- Drag and drop stays on the client until the drop, which is one slot action.

**Caps**, in validated config or constants checked at load: slot groups, values and actions per definition; elements and depth per look.

**Errors.** A look that names something its definition lacks is a load error. A definition without a usable look is drawn with a plain engine layout, so nothing a player owns becomes unreachable.

### Consequences

- Positive: a look can change without touching the server, the hash or the protocol; players install nothing.
- Positive: the server never trusts or parses a layout.
- Negative: two files to keep in agreement; the engine's plain fallback layout to maintain.
- Negative: asset transfer (roadmap C5) is needed before a modded server can be joined; until then a player needs the mod's files by hand. The client treats looks and textures as hostile bytes: bounded, format-checked, hash-verified.
- Negative: a server chooses the looks, and a look can mislabel a button: the server's checks still bound what a click does.
- Negative: with no client code, anything the catalogue cannot express needs a new engine element, and any logic costs a round trip to the server.
- Code: `game_content` validates both files; new messages are appended, with `PROTOCOL_VERSION` + 1, changelog and goldens (INV-06), in I3; `server-authority-review` applies.

### Confirmation

- Loader tests: unknown names, caps, a look without its definition.
- Server tests: stale session, index out of range, action out of reach, two players on one container, flooding.
- The survival inventory and one chest are written as pack files with no engine code naming them. If either cannot be built from the catalogue, the catalogue is revisited.

## Pros and cons of the options

### 1. Content list, engine layout
- Pro: smallest; every screen is usable and consistent.
- Con: no freedom of look, which the owner requires.

### 2. One hashed file
- Pro: one file; client and server cannot disagree.
- Con: every visual change moves the content hash; layouts eat the snapshot's cap.

### 3. Definition and look
- Pro and con: see Consequences.

### 4. Server code builds the tree
- Pro: dynamic screens (what LDLib2 does).
- Con: no mod runtime yet (ADR 0050, roadmap S0 to S6); a layout on the wire. S6 is how a mod gets dynamic screens: its server code opens these screens, sets their values and receives their actions.

## Open points and references

- C5 comes much later in the roadmap than I3: bring it forward?
- A HUD (hotbar, gauges) is shown all the time and is not one of these sessions: how a pack adds to it is decided before I4.
- Units of a look: logical pixels with a whole-number interface scale, or free scaling? Affects pixel art. Closed by the amendment below.
- Text fields, lists and scrolling: added with the first screen that needs them; a text field needs a bounded string message.
- Visual screen editor: set aside until the rest is done.
- LDLib2, source of ideas for elements and layout: https://low-drag-mc.github.io/LowDragMC-Doc/en/ldlib2/ui/ (no code taken).

## Amendment (2026-12-24, the owner's choice): a look is scaled by a whole number

A look's lengths are in its own pixels. A client multiplies them by the largest whole number that keeps a canvas of 320 × 240 look pixels in the window, at least 1: pixel art stays sharp, and a screen's size changes in steps as the window grows.

## Amendment of 2026-12-28: the player's character

- `Figure(turn: ..)` draws the player's own character in a screen, standing; a drag turns it. It needs a width and a height.
- It is drawn on the CPU when it changes, never by a second camera, and nothing is kept of it while it is not shown.
- Proposed by the agent, awaiting the owner's review. Details: `docs/specs/ui-figures.md`.

## Amendment of 2026-12-28 (the owner's choice): the player gives a screen inputs, and confirms what it was shown

- "Values go server to client only" stays true of values. A definition also lists `inputs`, what the player gives: a choice among a few options, so far. The client sends an intent; the server judges it, holds it and answers it. Scripts are told of what is already accepted.
- An option is refused for a reason that the definition lists by name: each client words it in its language.
- An action listed in `confirms` commits the player to inputs and values. It is pressed for an **offer**, a number the server makes for what the player was told, taken once and only while it stands: neither a double click, a replayed message nor an old value does anything. Nothing in it is of a trade.
- A look draws an input with a `Radio` or a `Dropdown`, and may show each state of both. Which elements a menu, a mod's screen and a display take is one table (`game_content::screens`, `contexts`).
- The kinds to come (yes or no, number, line of text) are variants appended to the definition's `InputKind` and to the wire's `InputValue`, with no other message nor event.
- Protocol 66, `CONTENT_HASH_VERSION` 35. Definitions without the two lists load as they were. Details: `docs/specs/screen-inputs.md`.

## Amendment of 2026-12-30 (the owner's choice of 2026-12-28): a screen has lists that the server fills

- A definition also names `lists`: rows of values, set by scripts in *sources* that one player, some, or everyone may see. The server checks who may, as a source is shown and as a row is chosen.
- A row is chosen as any input is, by a number never used again, and confirmed by the same offers: any change of the row ends them.
- The whole list goes to the client, 5,000 rows at most, then only what changes; the bytes are bounded for a player, for a tick and by what the link may take. No page is asked for by the client.
- Protocol 72 and 75, `CONTENT_HASH_VERSION` 39. Definitions without a list load as they were. Details: `docs/specs/screen-lists.md`.

## Amendment of 2026-12-31: a screen of values is shown over the game

- A definition with only `values`, none of them an item, may also be shown over the game, by a display of `assets/ui/hud/` that `shows` it. "At most one screen at a time" stays true of those that are opened: these have no session, since nothing is asked of the player there, and several are shown at once.
- The server tells each player which are shown and what their values are; the client keeps what fits the definition alone.
- Protocol 79; no change of the content hash. Decided by the agent, the owner having left the choices of the interface to it on 2026-12-31. Details: `docs/specs/displays.md`, section 4.
