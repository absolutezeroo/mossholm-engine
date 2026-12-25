# Inventory protocol (step I3): build plan

Follows ADR 0025 (closed slot intents with expectations, slot deltas on a `Ui` channel) and ADR
0071 (screen definitions and sessions). Status: accepted by the owner (2026-12-25). The server already holds and saves
inventories (step I2); nothing about them is on the wire yet.

## Scope

I3 makes a player's inventory visible to its client and lets the client ask for changes. It does
not draw the inventory or the hotbar (I4, written as screen looks of a pack), open a container
(B5), craft (I5) or drop an item into the world (no dropped items yet).

## Commits

Each builds and is tested on its own. The messages change once (ADR 0071): protocol 22 comes
with I3a, with every message of the list below, whether or not the server answers it yet.

| Commit | What it delivers |
|---|---|
| I3a | The messages: the `Ui` channel, `SlotAction`, the screen session messages. Goldens, proptests, bounds. The server drops what it does not handle yet. |
| I3b | The server sends an inventory: whole on join, then the changed slots, with a revision. The client keeps a mirror, shown by the debug channel's status. |
| I3c | Slot actions: move, split, merge, swap and hotbar selection, each through the one item system. Quick moves, sorting, dropping and crafting are refused by name. |
| I3d | Screen sessions: open, values, actions, close. One per player. The server loads the screen definitions, which enter the content hash and the snapshot (`CONTENT_HASH_VERSION` 19, a protocol bump of its own if 22 is already merged). |
| I3e | Wear: a tool loses one use on a finished break and is destroyed at its last one. A new migration (`item.wear`) and `ItemOp::Wear`. |

## Messages

- Client to server: a new `ClientIntent` variant carrying a `SlotAction` (ADR 0025's ten, closed),
  one for a screen action (session number and action index), one to close a session.
- A `SlotAction` that names a source slot carries `expect` (the `ItemId` and quantity the client
  sees there) and the revision it saw. A mismatch changes nothing and sends the inventory again.
- Server to client, on `Ui`: the whole inventory, changed slots, open and close a screen, values.
  A slot is its index, the item type's snapshot id, the `ItemId`, the quantity (and the wear).
- A slot group of a definition names its container: the player's inventory from a first slot, or
  the container the session was opened on.

## Server rules

- The server computes every result; the client's message names slots and counts only.
- Bounded before use: slot indexes, counts, session and action indexes; slot actions are
  rate-limited per link, and a refused one is counted, logged at `debug` only.
- An action on a slot goes through `ItemSystem`: journaled before the inventory changes, refused
  while the world is not being saved, and nothing for an entity that is leaving (INV-27).
- A resync is sent at most once per frame per player, whatever the refused actions ask.

## Failure modes, written as tests before the code

- Twice in one frame: the same move repeated, the second refused by `expect`; two resyncs make one.
- Half way: a split or a swap with no id left, or with the journal halted, changes nothing.
- Concurrent: an action racing a `/give` into the destination slot; a revision one change old.
- Interrupted: the player leaves with actions queued; a session closed while its action travels.
- Hostile: slot, count and index out of range, a session never opened, ten thousand actions.
- Conservation: a proptest of random actions against a model inventory, and the kill tests with
  wear.

## The owner's choices (2026-12-25)

1. **The hand stays the client's claim until I4.** I3 adds the selected slot on the server; the
   claimed tool goes, and placing consumes blocks, with I4, which shows the inventory. Making the
   inventory rule before that, with no drops or crafting, would leave no usable tool.
2. **A pack names its inventory screen** in its manifest; the client asks to open its inventory
   and the server opens that screen. Only the server opens a screen (ADR 0071), and engine code
   names no pack's screen (INV-16).
