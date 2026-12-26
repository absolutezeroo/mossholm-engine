# Mod screens: build plan

Follows ADR 0071. The interface is built first; Luau (ADR 0050, roadmap S0 to S6)
plugs into it afterwards.

## Seams kept for Luau

- **One set of operations on a screen**: a named element's text, image, visibility and enabled
  state are changed through one client type, whoever asks (a value, a declared behaviour, later
  a script).
- **Actions are server events**: a click becomes a typed event naming the screen and the action.
  The engine handles it today; a mod's script handles the same event later.
- **Names in files, indexes on the wire**: a script refers to elements, values and actions by
  name.
- **Texts are keys** (ADR 0073): a look's fixed text is a key of the pack's language files; a text
  value is shown as the server sent it.
- S0, which chooses how Luau runs, also checks that the choice could run on the client.

## Steps

| Step | What it delivers | Depends on |
|---|---|---|
| U1 | `game_content`: `screens/<name>.ron` (definition) and `assets/screens/<name>.ron` (look), parsed, validated, capped. Not hashed and not sent yet. | ADR 0071 |
| U2a | `game_client`: a look drawn with `bevy_ui` (box, text, image, button), fed by local values, with the declared behaviours and reload on change. Opened by a development command, without a server. | U1 |
| U2b | Slot and slot grid, with placeholder contents. | U2a |
| I0 to I2 | Items, tools, inventory persistence (already in the roadmap). | |
| I3 | Sessions on the `Ui` channel, slot actions, definitions in the content hash and snapshot: **one** protocol bump. | I2, U2b |
| I4 | The survival inventory and a chest written as pack files (ADR 0071's confirmation). | I3 |
| S0 to S6 | Luau, on the seams above. | U2a for S6 |
| C5 | The server sends looks and textures (`assets.md`). Needed before a modded server is opened to others. | |

Before I4: how a pack adds to the HUD (ADR 0071, open points).

The engine's own menus stay written in Rust. The visual screen editor is not planned.

## Failure modes, written as tests before the code

- U1: unknown names, duplicate names, a look without its definition, depth and element caps,
  a missing texture, every error collected with its file (and position for syntax). Texture sizes
  are checked where the images are decoded (U2a).
- U2: a screen opened twice in one frame, closed while being built, reloaded with a broken file
  (the last good one stays), a value missing or of the wrong kind, a window smaller than the
  screen.
- I3: listed in ADR 0071's confirmation.
