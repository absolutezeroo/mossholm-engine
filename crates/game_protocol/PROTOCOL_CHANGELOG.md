# Network protocol changelog

One entry per `PROTOCOL_VERSION` increment (the most recent at the top).
Format: `## v<N> — YYYY-MM-DD` then the list of changes on the wire and the related ADR if needed.

Format goldens (checked by `cargo xtask protocol-check`): a snapshot modified or deleted, or added together with a format source, requires an increment and an entry; a golden added alone (coverage of the existing format) requires an entry here. Folders: `crates/game_protocol/tests/snapshots` (messages) and `crates/game_net/tests/snapshots` (replicated components, input, lightyear registration order); file `crates/game_protocol/tests/lan_golden.rs` (the LAN token exchange and discovery, exact bytes).

## v86 — 2027-01-02

- A player goes from one realm to another (ADR 0109). `WorldToClient::EnterRealm`, last, on the `World` channel, before the first chunk of the new one: its epoch, a varint of 32 bits; an option of the name of its file; an option of a varint of 16 bits, its sky by its place in the registry snapshot; one raw byte, 0 or 1, whether `DayTime` counts its hour in a day of its own; an option of a varint of 16 bits, how far it goes in chunks each way; the chunk of the arrival. Since this version a `ChunkData`, a `BlockChanged` and all that names a place are of the realm of the last one, the main one until the first.
- Its mark on two other channels, sent once the client answered: `FarToClient::EnterRealm { epoch }`, last, and `CreaturesToClient::EnterRealm { epoch }`, last. Between `WorldToClient::EnterRealm` and the mark of its epoch, a client throws away what comes on that channel.
- `ClientIntent::RealmEntered { epoch }`, last, on the intents' channel. Until it comes the server does nothing of what names a place or a creature, and takes acknowledgements of chunks and tiles for those of the land left.
- `WorldToClient::StaysInRealm`, last, no field: the player asked to go to another realm and stays in its own.
- Goldens, for the owner's review: `world_to_client__golden_wire_format` (three lines added), `edit_messages__golden_wire_format`, `far_messages__golden_wire_format` and `creature_messages__golden_wire_format` (one each); `PROTOCOL_VERSION` 86: the LAN token request's and announcement's version byte becomes `56` (`tests/lan_golden.rs`).

## v85 — 2027-01-01

- What a player died of (ADR 0086). `WorldToClient::Died` ends with a count, 5 at most, of lines, the last thing first: one raw byte of variant, 0 a harm, its name then a varint of 32 bits, what it took in thousandths, or 1 a protection that ended, the name of its status; then a varint of 16 bits, how many seconds before. None when the gauge that killed is not its player's to see, nor for one who entered the world dead.
- Goldens, for the owner's review: `world_to_client__golden_wire_format` (the two lines of `Died`); `PROTOCOL_VERSION` 85: the LAN token request's and announcement's version byte becomes `55` (`tests/lan_golden.rs`).

## v84 — 2027-01-01

- What is improved looks so wherever it is (ADR 0107). A stack that lies ends, after the way it points, with one raw byte, 0 or 1: whether something improves it, and nothing of by what. A `Lying` message carries 24 events at most, 25 until then.
- So does one that flies, after how often it bounced. A `Flights` message carries 26 events at most, 27 until then.
- `PlayerWorn` ends with a varint of 32 bits: a bit for each item, in their order, the first the lowest, set for one that is improved.
- Goldens, for the owner's review: `world_to_client__golden_wire_format` (a byte more on each stack that lies and each that flies), `wire_format__golden_component_bytes` (a byte more on what is worn); `PROTOCOL_VERSION` 84: the LAN token request's and announcement's version byte becomes `54` (`tests/lan_golden.rs`).

## v83 — 2027-01-01

- What stacks are improved by (ADR 0107; `docs/specs/item-components.md`, C8). `UiToClient::Label` says it after the bar: a count, 16 at most, then for each an option of a varint of 16 bits, the place of the improvement in the registry snapshot, none for one that no pack of the world has, and its level, one raw byte.
- `PlayerHand` ends with one raw byte, 0 or 1: whether what is held is improved, and nothing of by what.
- In the registry snapshot, after the projectiles, a count of improvements, in name order, each its name, its highest level, the numbers of the items it may be on, and the places of those it is never beside. `CONTENT_HASH_VERSION` 44.
- Goldens, for the owner's review: `ui_messages__golden_wire_format` (a byte more on the label, and a line added), `wire_format__golden_component_bytes` (a byte more on each hand, and a line added), `the_preimage_layout_is_pinned` (the version byte `2c`, and a count of 0); `PROTOCOL_VERSION` 83: the LAN token request's and announcement's version byte becomes `53` (`tests/lan_golden.rs`).

## v82 — 2026-12-31

- What is drawn, thrown and flies (ADR 0106; `docs/specs/item-components.md`, C7). `ClientIntent::LetGo { tick }`, last, on the edits' channel: the use that `Consume` holds is let go, for the item to do what it does then. `Consume` with no item still ends it for nothing.
- `WorldToClient::Flights`, last, on the `World` channel: a count, 27 at most, of events: one that leaves (0) or is there (1), with its number, its projectile, an option of the item it is drawn as, its place, its speed and how often it bounced; or one that ended (2), its number, its place and why (0 a block, 1 a body, 2 its time).
- A stack that lies says after its speed, by an option, the way it points while it is stuck in a block: a yaw, a varint of 16 bits, and a pitch, one raw byte. So a `Lying` message carries 25 events at most, 28 until then.
- `PlayerAction`: a player may be `Drawing` (3), since a tick and for so many ticks to its full power.
- In the registry snapshot, each item type ends with an option of how it is drawn (two varints of milliseconds), one of what it throws (a count of item numbers, none when it is itself, and a varint of its speed in thousandths of a block a second) and one of the number of what it flies as. After the bare hand, a count of projectiles, each its name, its weight and drag, its size, how long it flies, an option of how it bounces, the blocks it goes through and an option of the item it is drawn as. `CONTENT_HASH_VERSION` 43.
- Goldens, for the owner's review: `world_to_client__golden_wire_format` (two lines of stacks that lie, and a new one), `edit_messages__golden_wire_format` and `wire_format__golden_component_bytes` (a new line each), `the_preimage_layout_is_pinned` (the version byte `2b`, and a count of 0); `PROTOCOL_VERSION` 82: the LAN token request's and announcement's version byte becomes `52` (`tests/lan_golden.rs`).

## v81 — 2026-12-31

- What scripts say over the game (ADR 0071, `docs/specs/displays.md`). Two variants appended to `UiToClient`: 14, `DisplayShown { screen, shown }`, a varint of 16 bits, the place of a screen of the registry snapshot, then one raw byte, 0 or 1; 15, `DisplayValue { screen, value, now }`, the same number, one raw byte, then a `ScreenValue`. They name no session: several are shown at once, and nothing is asked of one.
- A client ignores a value of a screen that is not shown so, and one of another kind than its definition says.
- Goldens, for the owner's review: `ui_messages__golden_wire_format` (three lines added); `PROTOCOL_VERSION` 81: the LAN token request's and announcement's version byte becomes `51` (`tests/lan_golden.rs`).

## v80 — 2026-12-31

- What is seen of a creature besides what it does (ADR 0102). A variant appended to `CreatureEvent`: 7, `Shows { id, what }`, a varint of 32 bits, then an option of one raw byte before a string of 32 bytes at most, a name `[a-z0-9_]+`, refused when it is none. Sent after `Here` for one of which something is seen, and when that changes.
- Goldens, for the owner's review: `creature_messages__golden_wire_format` (one line added); `PROTOCOL_VERSION` 80: the LAN token request's and announcement's version byte becomes `50` (`tests/lan_golden.rs`).

## v79 — 2026-12-31

- What items say of themselves (ADR 0023, ADR 0091; `docs/specs/item-components.md`, C2). In the registry snapshot, each item type has, after the option of the block it places, what it asks for that: how many of it go, a varint of 16 bits; an option of how far, a zigzag varint of 32 bits in 1/4096 of a block; and a count of the blocks it goes on, then their names. Its tool, an option until then, is a count, 8 at most, then each as before. It ends with how its stacks move where they lie: its weight, a varint of 16 bits, an option of one raw byte, how much of it is out of a fluid, one raw byte, its bounce, and a varint of 16 bits, how long it slides, all in percent. `CONTENT_HASH_VERSION` 42.
- Stacks that lie (ADR 0091) move so on both sides: no byte of a message changes, and one of an item that says nothing moves as it did.
- Goldens, for the owner's review: `the_preimage_layout_is_pinned` (the version byte `2a`); `PROTOCOL_VERSION` 79: the LAN token request's and announcement's version byte becomes `4f` (`tests/lan_golden.rs`).

## v78 — 2026-12-30

- Bodies that hold on to solid blocks: up their sides, along them, and under them (ADR 0097, `docs/specs/fauna.md`). `MoveInput::modes` has a second bit, `CLING`, 2, honoured only for a body whose file lets it. `MoveState::prev_modes` keeps it while the body did hold on, with a bit no input can set, 64, for what holds on to what is over it. No byte is added, but both sides must step such a body alike; every other one moves as it did.
- In the registry snapshot, what each body can ends with `cling`, an option of one raw byte, 0 or 1, and each body with how it does it: two options of varints of 16 bits, its speed and the share its sprint reaches, in thousandths. `CONTENT_HASH_VERSION` 41.
- Goldens, for the owner's review: `the_preimage_layout_is_pinned` (the version byte `29`); `PROTOCOL_VERSION` 78: the LAN token request's and announcement's version byte becomes `4e` (`tests/lan_golden.rs`).

## v77 — 2026-12-30

- The tags of blocks that a server sends with its packs' files (ADR 0012) are `<pack>/tags/blocks/<name>.ron` in the list, no more `<pack>/block_tags/<name>.ron` (ADR 0011, amendment of 2026-12-30): a client of an earlier version refuses that path, and this one the former. No byte of a message changes, nor the registry snapshot.
- Goldens, for the owner's review: `PROTOCOL_VERSION` 77: the LAN token request's and announcement's version byte becomes `4d` (`tests/lan_golden.rs`).

## v76 — 2026-12-30

- What the player may look for in a screen's list, and put it in the order of (ADR 0071, `docs/specs/screen-lists.md`). In the registry snapshot, each list ends with two counts more, 8 at most each, of its columns' names, strings: those searched, those that order it. The client refuses what a pack could not say. `CONTENT_HASH_VERSION` 40. No message changes: neither what is typed nor the order chosen leaves the client.
- Goldens, for the owner's review: `the_preimage_layout_is_pinned` (the version byte `28`); `PROTOCOL_VERSION` 76: the LAN token request's and announcement's version byte becomes `4c` (`tests/lan_golden.rs`).

## v75 — 2026-12-30

- The rows of a screen's list (ADR 0071, `docs/specs/screen-lists.md`). Three variants appended to `UiToClient`: 11, `ListShown { session, list, extent }`, a varint of 16 bits, one raw byte, then a `ListExtent`, a new enum of one variant, `Whole`; 12, `ListRows { session, list, loaded, rows }`, the third one raw byte, 0 or 1, the last a count of bytes, 1150 at most, then the rows one after the other; 13, `ListGone { session, list, rows }`, the last a count, 100 at most, of rows' numbers.
- A row is its number, a varint of 64 bits, an option of one raw byte, the place of the reason nobody may choose it for, then a count of columns, 8 at most, each a `ScreenValue`. The bytes of rows are read apart from their message: a client that cannot read them drops the message.
- `InputValue::Row` of a row that its player's list shows is taken from now on. No byte changes.
- Goldens, for the owner's review: `ui_messages__golden_wire_format` (three lines added); `PROTOCOL_VERSION` 75: the LAN token request's and announcement's version byte becomes `4b` (`tests/lan_golden.rs`).

## v74 — 2026-12-29

- Creatures fly when their body can and `MoveInput::FLY` is held (ADR 0097, added on 2026-12-30, before any build of this version was given out): no byte changes, but both sides must step them so.
- What a status does to how fast blows follow one another (ADR 0101). `HandsChange`, the end of each status of a player (`Statuses`, replicated), ends with `recover`, a zigzag varint of 16 bits, in percent more.
- Goldens, for the owner's review: `golden_component_bytes` (the line of two statuses: one byte more each); `PROTOCOL_VERSION` 74: the LAN token request's and announcement's version byte becomes `4a` (`tests/lan_golden.rs`).

## v73 — 2026-12-29

- Whether players may harm one another in the world (ADR 0101). A variant appended to `WorldToClient`: 25, `PlayersHarmPlayers(bool)`, one raw byte, 0 or 1. Sent when it is not what the client holds, which is no until told.
- `players_behind` of `ClientIntent::Strike` counts from now on: no byte changes.
- Goldens, for the owner's review: `world_to_client__golden_wire_format` (one line added); `PROTOCOL_VERSION` 73: the LAN token request's and announcement's version byte becomes `49` (`tests/lan_golden.rs`).

## v72 — 2026-12-29

- A row of a list as what an input of a screen holds (ADR 0071, `docs/specs/screen-lists.md`). A variant appended to `InputValue`: 1, `Row`, an option of a varint of 64 bits, the row's number. No list is shown yet: the server takes no row but none.
- In the registry snapshot, an input may be of kind 1, a row: the name of its list, a string. Each screen ends with its lists, a count, 4 at most, each its name, a count of columns, 1 to 8, each as a value is, and a count of reasons, 16 at most, each a string. The client refuses what a pack could not say. `CONTENT_HASH_VERSION` 39.
- Goldens, for the owner's review: `ui_messages__golden_wire_format` (two lines added); `the_preimage_layout_is_pinned` (the version byte `27`); `PROTOCOL_VERSION` 72: the LAN token request's and announcement's version byte becomes `48` (`tests/lan_golden.rs`).

## v71 — 2026-12-29

- How a bare hand strikes, and which modes strike (ADR 0101). In the registry snapshot, an option of `strikes`, laid out as an item's, comes after the last item, before the bodies; each mode's rules have `strikes`, one raw byte, 0 or 1, after `throws`. `CONTENT_HASH_VERSION` 38.
- No new message. Whoever holds nothing, or what does not strike by itself, sends `ClientIntent::Strike` too.
- Goldens, for the owner's review: `the_preimage_layout_is_pinned` (the version byte `26`, one zero more after the item types); `PROTOCOL_VERSION` 71: the LAN token request's and announcement's version byte becomes `47` (`tests/lan_golden.rs`).

## v70 — 2026-12-28

- A player strikes (ADR 0101). A variant appended to `ClientIntent`: 21, `Strike { tick, players_behind, creatures_behind }` on the edits' channel: a varint of 32 bits, then two raw bytes, how many ticks before it the others were drawn. The server alone finds who is struck; it answers nothing.
- `PlayerAction` (replicated) ends with `struck`, one raw byte that goes up by one at each blow its player begins.
- Two variants appended to `CreatureEvent`: 5, `Hurt { id, by }`, the last a string, the kind of harm; 6, `Dies { id }`, after which it is no more.
- Goldens, for the owner's review: `edit_messages__golden_wire_format` and `creature_messages__golden_wire_format` (one line added each); `golden_component_bytes` (the four lines of `PlayerAction`: one byte more); `PROTOCOL_VERSION` 70: the LAN token request's and announcement's version byte becomes `46` (`tests/lan_golden.rs`).

## v69 — 2026-12-28

- What a player does to a creature (ADR 0102). A variant appended to `ClientIntent`: 20, `UseOn { tick, item, creature }`, a varint of 32 bits, an option of a varint of 16 bits, a varint of 32 bits. No answer: the creature's own events tell what comes of it.
- A variant appended to `CreaturesToClient`: 1, `Takes { kind, items, bare }`, a string, a count of varints of 16 bits, 256 at most, and one raw byte, 0 or 1. It comes before the first creature of a kind on which something may be used.
- Goldens, for the owner's review: `creature_messages__golden_wire_format` and `edit_messages__golden_wire_format` (two lines added to each); `PROTOCOL_VERSION` 69: the LAN token request's and announcement's version byte becomes `45` (`tests/lan_golden.rs`).

## v68 — 2026-12-28

- How an item strikes (ADR 0101). In the registry snapshot, each item ends with an option of its `strikes`, after whether it spares blocks: `reach`, a zigzag varint of 32 bits in 1/4096 of a block, `chain_ms`, a varint of 32 bits, then a count of blows, 1 to 8, each its `arc` in degrees, a varint of 16 bits, `every_ms` and `lands_ms`, varints of 32 bits. The client refuses values a pack could not say. What a blow takes, how many it strikes and how it pushes are the server's alone. `CONTENT_HASH_VERSION` 37.
- No message yet: nobody strikes.
- Goldens, for the owner's review: `the_preimage_layout_is_pinned` (the version byte `25`); `PROTOCOL_VERSION` 68: the LAN token request's and announcement's version byte becomes `44` (`tests/lan_golden.rs`).

## v67 — 2026-12-28

- What an item in hand holds is opened as a container is (ADR 0088, amended). In the registry snapshot, a screen's group of slots may be `from: Held` (a new holder, 4, after the others), and a screen has none of it beside `from: Block`: the client refuses one that has. `CONTENT_HASH_VERSION` 36.
- No new message. The server answers `ClientIntent::UseItem` of such an item with `UiToClient::OpenScreen`, then tells what is inside as `Slots` of `Container::Screen`, at the revision of the player's own inventory; the same `SlotAction`s move the stacks. What an item accepts, collects and shows, and how many its slots hold, are the server's alone.
- Goldens, for the owner's review: `the_preimage_layout_is_pinned` (the version byte `24`); `PROTOCOL_VERSION` 67: the LAN token request's and announcement's version byte becomes `43` (`tests/lan_golden.rs`).

## v66 — 2026-12-28

- What a player gives a mod's screen (ADR 0071, amended). Two variants appended to `ClientIntent`: 18, `ScreenInput { session, input, value }`, a varint of 16 bits, one raw byte, then an `InputValue`, a new enum of one variant, `Choice`, one raw byte, the option's place; 19, `ScreenConfirm { session, action, offer }`, the last a varint of 32 bits. They share the queue and the rate of `ScreenAction`, which the server refuses from now on for an action that commits the player.
- Three variants appended to `UiToClient`: 8, `ScreenInput { session, input, now, answer }`, an `InputValue` then an option of an `InputAnswer`, a new enum (accepted, not allowed, too fast, dead); 9, `ScreenOption { session, input, option, refused }`, the last an option of one raw byte, a reason's place; 10, `ScreenOffer { session, action, offer }`, the last an option of a varint of 32 bits. Every `ScreenInput` and `ScreenConfirm` of an open session is answered, those past the rate too.
- In the registry snapshot, each screen ends with its inputs, a count, 16 at most, each its name, the kind (0, a choice: a count of options, 2 to 32, each a string, then an option of the one it starts on, a string) and a count of reasons, 16 at most, each a string; then its confirmations, a count, 64 at most, each its action and a count of names, all strings. The client refuses what a pack could not say. `CONTENT_HASH_VERSION` 35.
- Goldens, for the owner's review: `ui_messages__golden_wire_format` (nine lines added); `the_preimage_layout_is_pinned` (the version byte `23`); `PROTOCOL_VERSION` 66: the LAN token request's and announcement's version byte becomes `42` (`tests/lan_golden.rs`).

## v65 — 2026-12-28

- What a status lets a body do (ADR 0086, amended). In `Statuses` (component 10), the `body` of each status ends with three fields, after `cannot`: `glide` and `glide_fall`, zigzag varints of 16 bits, how much faster a glider goes across and comes down, in percent; `can`, one raw byte: bit 0, it flies, bit 1, it glides. `cannot` has a bit 6, it does not glide. Set by the server alone.
- `MoveState::prev_modes` (replicated, predicted) has a bit 7: the last tick glided. It is the simulation's: `MoveInput::modes` with that bit is read as without it, as any bit but noclip's.
- Bodies move otherwise: one that may glide does while its input holds JUMP off the ground (`MOVEMENTS` in `game_sim/tests/golden_trajectory.rs`). Those that may not move as before. No new client message.
- In the registry snapshot, a body has `glide` after `fly` (options of its `speed`, its `fall` and its `half_life_ms`, varints of 16 bits) and its `can` ends with an option of `glide`. The client refuses values a pack could not say. `CONTENT_HASH_VERSION` 34.
- Goldens, for the owner's review: `golden_component_bytes` (the line of two `Statuses`: three values more for each); `the_preimage_layout_is_pinned` (the version byte `22`); `golden_trajectories` (one leg added, the others as they were); `PROTOCOL_VERSION` 65: the LAN token request's and announcement's version byte becomes `41` (`tests/lan_golden.rs`).

## v64 — 2026-12-28

- What a player wears, for the others to draw (ADR 0100). A new component, `PlayerWorn`: a count, 32 at most, then the number of each item worn, a varint of 16 bits, in the order of the slots they are worn in. Set by the server alone, from what lies in its place in the player's inventory, and at that player's turn as `PlayerHand` is; replicated to who sees the player and to itself, not predicted. Registered last (component 13). What is seen of each item is the client's own files' to say; a number of no item is not drawn.
- In the registry snapshot, each slot a screen's group shows of what is worn is its number, a varint of 16 bits, then its name, a string: an empty slot has a name and a picture. The client refuses one that is no `pack:name`. `CONTENT_HASH_VERSION` 33.
- Goldens, for the owner's review: `golden_component_bytes` (two lines of `PlayerWorn` added); `golden_registration_order` (one line added); `the_preimage_layout_is_pinned` (the version byte `21`); `PROTOCOL_VERSION` 64: the LAN token request's and announcement's version byte becomes `40` (`tests/lan_golden.rs`).

## v63 — 2026-12-27

- What a status changes of the hands (ADR 0086). In `Statuses` (component 10), each status ends with `hands`, after `body`: `mine`, a zigzag varint of 16 bits, how much faster in percent, then `reach`, a zigzag varint of 32 bits, how much further in 1/4096 of a block. The client works out how long it mines and what it reaches with the function the server judges by, which bounds their sum. Which statuses an item gives while it is held or worn is the server's alone.
- What a player wears (ADR 0100) is in slots of its inventory from 8192 on, one item each, one for each slot of the content's packs, 32 at most: told by `UiToClient::Slots` and moved by the same `SlotAction`s as the others. The server refuses there what is not worn there.
- In the registry snapshot, a screen's group of slots may be `from: Worn` (a new holder, after the others), and each group ends with a list: the numbers of the worn slots it shows, a count, 32 at most, then a varint of 16 bits each, none for another holder. `CONTENT_HASH_VERSION` 32.
- Goldens, for the owner's review: `the_preimage_layout_is_pinned` (the version byte `20`); `golden_component_bytes` (the line of two `Statuses`: two values more for each); `PROTOCOL_VERSION` 63: the LAN token request's and announcement's version byte becomes `3f` (`tests/lan_golden.rs`).

## v62 — 2026-12-27

- The highest value of a gauge as a player has it (ADR 0086). In `WorldToClient::Gauges`, each gauge ends with `max`, a zigzag `i32` in thousandths: a status may move it from the registry's. The client takes one under the gauge's lowest value for that value. Sent with the values, when it moves too. `CONTENT_HASH_VERSION` does not move.
- Goldens, for the owner's review: `world_to_client` (the line of `Gauges`: each ends with its highest value); `PROTOCOL_VERSION` 62: the LAN token request's and announcement's version byte becomes `3e` (`tests/lan_golden.rs`).

## v61 — 2026-12-27

- Game modes (ADR 0099). A new component, `PlayerMode`, one raw byte: the number of the mode a player is in, its place among the modes of the registry snapshot. Set by the server alone, replicated to everyone and predicted by its owner. Registered last (component 12). A client that reads a number of no mode plays by the rules of a mode that says nothing.
- `PaysForBlocks` (component 10) is gone, its mode saying as much: `Statuses` and `PlayerHurt` are now components 10 and 11.
- `MoveAbilities` ends with `aloft`, one byte: the player flies all the time, whatever its input says.
- Three variants appended to `SlotAction`, on the same channel and at the same rate as the others, refused to a player whose mode has no catalogue: 11, `Take { item, count, to, revision }`, two varints of 16 bits, an option of a slot and a varint of 32 bits, new items of a type, at most a stack; 12, `Discard { from, count }`, as `Drop`, gone for good; 13, `DiscardAll { revision }`, a varint of 32 bits. A `revision` is the one of the player's inventory that the client saw: at another, nothing is destroyed. Answered by the slots that change.
- In the registry snapshot, each item ends with one byte, whether it spares blocks where they break at once; and after the fluids, last of all, the modes: a count, 64 at most, then each mode's name and its rules, in name order, then an option of the number of the one a new world proposes. The client refuses names out of order and rules a pack could not say. `CONTENT_HASH_VERSION` 31.
- The tabs of the catalogue are the client's alone: neither hashed nor sent.
- Goldens, for the owner's review: `golden_component_bytes` (each `MoveAbilities` ends with one more byte, one line of it added, `PaysForBlocks` gone, two lines of `PlayerMode`); `golden_registration_order` (above); `ui_messages` (four lines added); `the_preimage_layout_is_pinned` (the version byte `1f`, one byte more for the item, two at the end); `PROTOCOL_VERSION` 61: the LAN token request's and announcement's version byte becomes `3d` (`tests/lan_golden.rs`).

## v60 — 2026-12-27

- Mending in a grid (ADR 0092). In the registry snapshot, each thing a recipe takes ends with `mends`, a varint of 16 bits after `keeps_data`: how many of its uses are given back, in a hundred, 0 for none. The client refuses a recipe whose `mends` is over 100, or is for a thing that hands on nothing or never wears. `CONTENT_HASH_VERSION` 30.
- No message: mending is `SlotAction::Craft` of a recipe.
- What a player waits for before it uses an item again (ADR 0023). In the registry snapshot, each item ends with an option of its `cooldown`: how long, a varint of milliseconds, then the name of its group, a string. The client refuses one out of 50 to 3,600,000 or whose name is none. Still `CONTENT_HASH_VERSION` 30.
- Blocks worked by what is in hand (ADR 0041). In the registry snapshot, after the recipes: a count of blocks, then each block's name and its rules. A rule is the items that work it (a count, then their numbers in order), how many go (a varint), a byte for each state of the block (the faces it answers on, one bit each), whether the cell over it must be empty (one byte), then what it makes: 0 and a block's name, or 1 and a count of properties, each its number and its value's. The client refuses names, numbers and lists a pack could not say. What comes out of the block and what is left of the item are not sent. Still `CONTENT_HASH_VERSION` 30. No message: it is an `Edit::Interact`.
- New variant 7 of `UiToClient`, `Cooldown { item, since, until }`, three varints: from the server's tick `since` to its tick `until`, the player uses nothing of the group of `item`. Sent on the `Ui` channel to that player alone, when a use starts it and, once for each group, as it enters. Nothing is sent as time passes. `ClientIntent::UseItem` and `Consume` sent meanwhile are refused and not answered.
- New variant 24 of `WorldToClient`, `ItemBroke { item, at }`: the item's number, a varint of 16 bits, and a place, three zigzag varints. Sent on the `World` channel to the clients near a player whose item lost its last use, 16 a tick at most for each client and from fewer chunks away than `Sound` (2), for them to start what their packs say of that item. A client may ignore it.
- Fluids taken and poured with what is in hand (ADR 0047). Two variants appended to `Edit`: 4, `Scoop { cell, expected }`, three zigzag varints and the fluid's state, a varint of 16 bits; 5, `Pour { against, face, fluid }`, three zigzag varints, one byte and the fluid's state. They name no item: the server uses the one selected.
- In the registry snapshot, after the blocks worked: a count of fluids, 256 at most, then each fluid's name, the blocks it washes away (a count, 8,192 at most, then names in order) and the items that hold it (a count, then each full item's number and its empty one's). The client refuses what a pack could not say. What is heard is not sent. Still `CONTENT_HASH_VERSION` 30.
- Goldens, for the owner's review: `the_preimage_layout_is_pinned` (the version byte `1e`, two more counts at the end); `edit_messages` (two lines added); `PROTOCOL_VERSION` 60: the LAN token request's and announcement's version byte becomes `3c` (`tests/lan_golden.rs`); `ui_messages` and `world_to_client` (one line added to each).

## v59 — 2026-12-27

- What creatures say, and what tells one from another (ADR 0097, amended). `CreatureEvent::Here` ends with `own`, one byte: the same for a creature as long as it lives, the client draws its coat and its size by it. New variant 4 of `CreatureEvent`, last of the enum: `Calls { id, call }`, `call` being a name `[a-z0-9_]+` of 1 to 32 bytes whose form is checked at decode. 39 bytes at most, and 119 for `Here`: 10 events stay under 1,200 bytes. Sent on `CreatureChannel`, once for each call of a creature the client was told of; for it to play, nothing else. No new client message.
- Groups, calls, what one makes of the light and the weather are the server's alone, and coats, sizes and sounds the client's: neither hashed nor sent. `CONTENT_HASH_VERSION` does not move.
- 58 is another branch's: this one never was it.
- Goldens, for the owner's review: `creature_messages` (one byte ends the first line, one line added); `PROTOCOL_VERSION` 59: the LAN token request's and announcement's version byte becomes `3b` (`tests/lan_golden.rs`).

## v57 — 2026-12-27

- What creatures are doing (ADR 0097). New variant 3 of `CreatureEvent`, last of the enum: `Acts { id, act, looks_at }`: `act`, an option of a name `[a-z0-9_]+` of at most 32 bytes whose form is checked at decode; `looks_at`, an option of a new enum, `Looked`: `Player` (0), the place of a player's feet, three zigzag varints, or `Creature` (1), an id. 57 bytes at most. Sent on `CreatureChannel` when one of the two changes, and after `Here` for a creature that does something. For the client to draw alone.
- What a creature needs, senses and decides by is the server's alone: neither hashed nor sent. `CONTENT_HASH_VERSION` does not move.
- Goldens, for the owner's review: `creature_messages` (one line added); `PROTOCOL_VERSION` 57: the LAN token request's and announcement's version byte becomes `39` (`tests/lan_golden.rs`).

## v56 — 2026-12-27

- No byte changes, but lying stacks move otherwise: all the fields that reach one act on it, no longer the 8 nearest (ADR 0093, amended). A client of version 55 would draw them on another way than the server's.
- Goldens, for the owner's review: `PROTOCOL_VERSION` 56: the LAN token request's and announcement's version byte becomes `38` (`tests/lan_golden.rs`).

## v55 — 2026-12-27

- Creatures (ADR 0096). A new channel, `CreatureChannel`, ordered and reliable, server to client, registered last (channel 11), with its own message, `CreaturesToClient` (message 11): variant 0, `Events { events }`, at most 10, in order, each a variant byte then: `Here` (0) `id`, a varint number of the server's run, `kind`, a name `pack:name` of at most 64 bytes whose form is checked at decode, `body`, a varint of 16 bits, `state` and `input`; `Does` (1) `id`, `state`, `input`; `Gone` (2) `id`. A `state` is its position and its velocity, three zigzag varints each, then seven bytes: its posture, `on_ground`, `jumping`, `coyote_ticks`, `jump_buffer_ticks`, `prev_buttons`, `prev_modes`. An `input` is a `MoveInput`. Under 1,200 bytes.
- Sent to the clients whose player is near, when a creature comes, does something else or goes, and every two seconds for one that moves: the client works out the way between with the server's own function. No new client message.
- What a creature does by itself is the server's alone, and its look the client's: neither hashed nor sent. `CONTENT_HASH_VERSION` does not move.
- Goldens, for the owner's review: `creature_messages` (new); `golden_registration_order` (two lines added); `PROTOCOL_VERSION` 55: the LAN token request's and announcement's version byte becomes `37` (`tests/lan_golden.rs`).

## v54 — 2026-12-27

- Blocks that draw what lies in the world, or push it away (ADR 0093). In the registry snapshot, what each state does to a body's motion ends with an option of its field: whether it repels (one byte), its reach in blocks (one byte), its strength (a varint, thousandths of a block per second each second), whether it fades (one byte) and its speed (a varint, thousandths of a block per second). The client refuses values out of their ranges. `CONTENT_HASH_VERSION` 29.
- No message: the client works out the way of a lying stack with the same function as the server, fields included.
- Goldens, for the owner's review: `the_preimage_layout_is_pinned` (the version byte `1d`); `PROTOCOL_VERSION` 54: the LAN token request's and announcement's version byte becomes `36` (`tests/lan_golden.rs`).

## v53 — 2026-12-27

- What mods show on a stack's tooltip. `WireStack` ends with `mark`, a varint of 32 bits, 0 for a stack with no data: stacks of different data have different marks, and the client neither merges nor spreads across them. New variant 6 of `UiToClient`, `Label { mark, label }`: `lines`, at most 4, each a text of 64 bytes and at most 4 values of 32; `bar`, an option of a varint of 16 bits, 10000 when full. Sent before each message of slots that shows its mark. Under 1,200 bytes.
- `MAX_SLOT_CHANGES` is 42, no longer 48, so that the largest `Slots` stays under 1,200 bytes.
- Goldens, for the owner's review: `ui_messages` (the two lines of `Slots` end each stack with its mark, one line added); `PROTOCOL_VERSION` 53: the LAN token request's and announcement's version byte becomes `35` (`tests/lan_golden.rs`).

## v52 — 2026-12-27

- Blocks that work alone (ADR 0092). New variant 4 of `UiToClient`, `ScreenCourse { session, value, from, to, ticks }`: a varint, one byte, two zigzag varints and a varint. A number of the open screen goes evenly from `from` to `to` in that many server ticks. Sent on the `Ui` channel to the player whose screen shows the block, at its opening and when the course of the work changes, never as time passes: at most two for a change.
- What became of a craft (ADR 0092). New variant 5 of `UiToClient`, `RecipeMade { session, recipe, times, stop }`: three varints of 16 bits and an option of a new enum, `RecipeStop` (`Lacking` 0, `NoRoom` 1, `NotHere` 2, `Changed` 3, `Refused` 4, `NotNow` 5). One for each `SlotAction::Craft` done or refused on an open screen, and for a `FillGrid` that laid nothing; none for what the rate drops. Sent on the `Ui` channel before the slots that change.
- What the slots of a container accept, the time a recipe takes, how often it gives a thing and what burns are the server's alone: neither hashed nor sent. A stack put where it does not go is answered by the slots as they are.
- Goldens, for the owner's review: `ui_messages` (three lines added); `PROTOCOL_VERSION` 52: the LAN token request's and announcement's version byte becomes `34` (`tests/lan_golden.rs`).

## v51 — 2026-12-27

- Making things (ADR 0092). `SlotAction::Craft` (variant 9), never answered until now, is laid out anew: `recipe`, a varint; `times`, a varint of 16 bits, no longer one byte; `to`, an option of a slot. New variant 10, `FillGrid { recipe, times }`, two varints. Both inside `ClientIntent::Slot`, on the same channel and at the same rate as the other slot actions; answered by the slots that change.
- The slots of a player's grid are slots of `Container::Player` from 4096 on (`FIRST_GRID_SLOT`): in the clients' actions and in `UiToClient::Slots` alike.
- The registry snapshot ends with the recipes: the kinds of place, each a name and an option of an item; then the recipes, each its name, the numbers of its kinds, what it takes (`items`, `count`, `wears`, an option of what it `leaves`, `keeps_data`), an option of its shape (`columns`, one byte a place, `mirrored`), what it gives as items and counts, and an option of its group. Each slot group of a screen ends with its `columns` (one byte) and the kinds of place it is (a list of names, 8 at most), and `SlotHolder` has a new variant 2, `Grid`. `CONTENT_HASH_VERSION` 28.
- Goldens, for the owner's review: `ui_messages` (the line of `Craft` ends with one more byte, two lines added); `the_preimage_layout_is_pinned` (the version byte `1c`, two more `00` at its end); `PROTOCOL_VERSION` 51: the LAN token request's and announcement's version byte becomes `33` (`tests/lan_golden.rs`).

## v50 — 2026-12-27

- Stacks lying in the world (ADR 0091). New variant 23 of `WorldToClient`, `Lying { events }` on `WorldChannel`: at most 28 events, in order, each a variant byte then: `Here` (0) and `Came` (1), a stack (`id`, a varint number of the server's run; `kind`, `count`, `at` and `vel`, each three zigzag varints); `Moves` (2) `id`, `at`, `vel`; `Rests` (3) `id`, `at`; `Count` (4) `id`, `count`; `Taken` (5) `id`, `to`, `left`; `Gone` (6) `id`, `why`, one byte. To the clients whose player is near, when something happens to one; nothing for one at rest. Under 1,200 bytes.
- No new client message: `SlotAction::Drop` is now obeyed.
- Goldens, for the owner's review: `world_to_client` (two lines added); `PROTOCOL_VERSION` 50: the LAN token request's and announcement's version byte becomes `32` (`tests/lan_golden.rs`).

## v49 — 2026-12-27

- Using the item in hand (ADR 0050). New variant 17 of `ClientIntent`, `UseItem { tick, item, at }` on the edits' channel: an item type and an option of a block, sent once when the use button is pressed on an item that neither places a block nor is consumed, aimed at no block that answers. No answer.
- Goldens, for the owner's review: `edit_messages` (two lines added); `PROTOCOL_VERSION` 49: the LAN token request's and announcement's version byte becomes `31` (`tests/lan_golden.rs`).

## v48 — 2026-12-26

- Items that are consumed (ADR 0086). New variant 16 of `ClientIntent`, `Consume { tick, item }` on the edits' channel: `item` is an option of an item type, what the player holds its use on, or none once it does no more. The server times it itself, checks the item in the selected slot, and answers with what it replicates.
- `PlayerAction` (replicated) ends with `consumed`, one raw byte that goes up by one at each item its player consumed, and `Act` has a new variant 2, `Consuming { since, needed }`, laid out as `Mining`.
- The registry snapshot's items say how each is consumed: after its tool, an option of a varint of milliseconds and a list of at most 16 of a gauge's name and a zigzag `i32` in thousandths, sorted by name: the gauges that must be under a value for it to begin. `CONTENT_HASH_VERSION` 27. What consuming one does is the server's alone.
- Goldens, for the owner's review: `edit_messages` (two lines added); `golden_component_bytes` (the `PlayerAction` lines end with one more byte, one line added); `the_preimage_layout_is_pinned` (the version byte `1b`); `PROTOCOL_VERSION` 48: the LAN token request's and announcement's version byte becomes `30` (`tests/lan_golden.rs`).

## v47 — 2026-12-26

- The harm that struck a player (ADR 0086). New replicated component `PlayerHurt`, not predicted, registered last (component 12), to every client that sees the player: `by`, an option of the harm's name (`pack:name`, at most 64 bytes, its form checked at decode), then `times`, one byte that goes up by one at each tick something struck it. How much it took is not told: a player's gauges stay its own client's. Sent once a tick at most, and only when struck.
- The looks of statuses and harms (`assets/statuses/`, `assets/harms/`) are the client's packs': neither hashed nor sent.
- Goldens, for the owner's review: `golden_registration_order` (one line added); `golden_component_bytes` (two lines added); `PROTOCOL_VERSION` 47: the LAN token request's and announcement's version byte becomes `2f` (`tests/lan_golden.rs`).

## v46 — 2026-12-26

- Container screens (ADR 0088, `docs/specs/containers.md`). No new message: `UiToClient::Slots` and `SlotAction` already name `Container::Screen { session }`, now sent and obeyed.
- The registry snapshot's screen definitions say whose slots each group shows: one byte after a group's count, `Player` (0) or `Block` (1). `CONTENT_HASH_VERSION` 26.
- Goldens, for the owner's review: `PROTOCOL_VERSION` 46: the LAN token request's and announcement's version byte becomes `2e` (`tests/lan_golden.rs`).

## v45 — 2026-12-26

- Statuses (ADR 0086). New replicated and predicted component `Statuses`, registered last (component 11), to every client that sees the player: at most 32 of `name` (`pack:name`, at most 64 bytes, its form checked at decode), `times` (one byte), `until` (an option of a varint tick, the first it is over at) and `body`, what it changes of the way the body moves: seven zigzag `i16` in percent (`walk`, `sprint`, `jump`, `gravity`, `climb`, `swim`, `fly`), then one byte of what it may not do. Sent when a status is given, renewed or ends; never as time passes.
- No client message. The packs' `statuses/` files are neither hashed nor sent: what a client predicts comes with the player.
- `/status` is a command like the others.
- Goldens, for the owner's review: `golden_registration_order` (one line added); `golden_component_bytes` (two lines added); `PROTOCOL_VERSION` 45: the LAN token request's and announcement's version byte becomes `2d` (`tests/lan_golden.rs`).

## v44 — 2026-12-26

- Gauges (ADR 0086; `CONTENT_HASH_VERSION` 25). The registry snapshot ends with the packs' gauges: a varint count, then for each its name (`pack:name`, a text) and its bounds (`min`, `max`, zigzag `i32`, in thousandths). The client refuses more than 64, a name out of order or of another form, and bounds that cannot be.
- New variant 21 of `WorldToClient`, `Gauges(GaugesNow)` on `WorldChannel`: `tick`, then at most 64 of `gauge` (one byte, the place in that list), `value` and `rate` (zigzag `i32`, in thousandths and thousandths a second). To the player it is about alone, as it enters and when a value was set or a rate changed; never as time passes. At most 711 bytes.
- Death (ADR 0086). New variant 22 of `WorldToClient`, `Died { words }` on `WorldChannel`: an option of a text of at most 160 bytes, the key of what is said of it. To the player that died alone, once.
- New variant 15 of `ClientIntent`, `ComeBack`, without a field: a dead player asks to come back. The server only takes note of it on a player that is dead, and does nothing of it otherwise.
- `MoveAbilities` (replicated) ends with `inert`, one byte: whatever its input says, the player's body does nothing by itself.
- `/gauge` and `/harm` are commands like the others.
- Goldens, for the owner's review: `world_to_client` (three lines added); `edit_messages` (one line added); `golden_component_bytes` (the five `MoveAbilities` end with `00`); `the_preimage_layout_is_pinned` (the version byte `19`, an empty list at the end); `PROTOCOL_VERSION` 44: the LAN token request's and announcement's version byte becomes `2c` (`tests/lan_golden.rs`).

## v43 — 2026-12-26

- The emotes a mod's script offers a player (ADR 0050, `emotes.offer`). New variant 20 of `WorldToClient`, `EmotesOffered { emotes }` on `WorldChannel`: at most 64 names `pack:name`, the count and each name's form checked at decode. Sent to one player when its list changes, once an emote's cooldown at most. The client's wheel shows those alone; the server refuses a request for another.
- No client message: a request stays `ClientIntent::Emote`. While a script decides emotes, the server plays none by itself.
- Goldens, for the owner's review: `world_to_client` (one line added); `PROTOCOL_VERSION` 43: the LAN token request's and announcement's version byte becomes `2b` (`tests/lan_golden.rs`).

## v42 — 2026-12-26

- What a mod's script tells a player (ADR 0050, `players.tell`). New variant 19 of `WorldToClient`, `Notice { text, seconds }` on `WorldChannel`: a text of at most 256 bytes, checked at decode, then a raw byte. Sent to one player, at most 4 a tick; the client shows it as plain text over the game for that many seconds, at most 4 at once.
- No client message: a mod's `/name` is a command like the others.
- The registry snapshot may carry a block type's press with property 255 and no value (`interact(action: use)`): it answers to a press and changes nothing, so a client sends `Interact` for it and writes the state it had. The preimage's layout and the content hash of existing content are unchanged.
- Goldens, for the owner's review: `world_to_client` (one line added); `PROTOCOL_VERSION` 42: the LAN token request's and announcement's version byte becomes `2a` (`tests/lan_golden.rs`).

## v41 — 2026-12-26

- Sounds a rule or a command starts (ADR 0084). New variant 18 of `WorldToClient`, `Sound(SoundStarted)` on `WorldChannel`: `sound`, `pack:name`, then `at`, both as in variant 17 (`Particles`). Sent to the clients within 5 chunks that hold its chunk, at most 16 a tick each; the client bounds what it starts and ignores a sound it has no pack for.
- No client message: `/sound` is a command like the others. No recording is sent this way: they are files of the packs.
- Goldens, for the owner's review: `world_to_client` (two lines added); `PROTOCOL_VERSION` 41: the LAN token request's and announcement's version byte becomes `29` (`tests/lan_golden.rs`).

## v40 — 2026-12-26

- Particles a rule or a command starts (ADR 0083). New variant 17 of `WorldToClient`, `Particles(ParticlesStarted)` on `WorldChannel`: `effect`, `pack:name`, a text of at most 64 bytes whose form is checked at decode, then `at`: variant 0, a block (three zigzag `i32`), or 1, a point (three zigzag `i32`, in 1/4096 of a block). Sent to the clients within 5 chunks that hold its chunk, at most 16 a tick each; the client bounds what it starts and ignores an effect it has no pack for.
- No client message: `/particle` is a command like the others.
- Goldens, for the owner's review: `world_to_client` (two lines added); `PROTOCOL_VERSION` 40: the LAN token request's and announcement's version byte becomes `28` (`tests/lan_golden.rs`).

## v39 — 2026-12-26

- A server sends its packs' files (ADR 0012, amendment of 2026-12-26). `PreGameToClient::Announce` ends with `assets`: an option of 32 raw bytes, the hash of the server's list of files, `00` when it sends none. New variants of `PreGameToClient`: `Manifest` (index 3: the list, postcard under zstd, at most 1 MiB) and `AssetPart { file: u16, offset: u32, bytes }` (index 4: at most 16 KiB of one file). New variants of `PreGameToServer`: `RequestManifest` (index 2) and `RequestAssets` (index 3: one bit a file of the list, at most 512 bytes). Lengths are checked before anything is allocated. Each client message is accepted once a link; the server sends the parts within a window of bytes not yet confirmed.
- Goldens, for the owner's review: `pre_game` (the announcement ends with `00`, lines added for the new messages); `PROTOCOL_VERSION` 39: the version byte in `lan_golden.rs` becomes `27`.

## v38 — 2026-12-26

- Wires on walls and ceilings (ADR 0075, second amendment of 2026-12-26; `CONTENT_HASH_VERSION` 24): in the registry snapshot, what a block type shows of signals ends, after its three `bool`s, with a varint count, then a raw byte each (`Face as u8`): for each of its states the side it lies on, or none at all when it lies on the block under it in every one. The client refuses a count that is neither, and a byte that names no side.
- A block type may have 256 states, 64 before (ADR 0033, amendment of 2026-12-26): the client takes a snapshot that holds one.
- Goldens, for the owner's review: `the_preimage_layout_is_pinned` (the version byte `18`); `PROTOCOL_VERSION` 38: the LAN token request's and announcement's version byte becomes `26` (`tests/lan_golden.rs`).

## v37 — 2026-12-26

- The weather (ADR 0081). New variant 16 of `WorldToClient`, `Weather(WeatherNow)` on `WorldChannel`: `previous`, an option of a spell, `present`, a spell, `next`, an option of a spell; a spell is a raw byte, the place of its weather from 0 among those the rules of the world's sky list (in the registry snapshot since v35), and a varint `u64`, the world's clock when it begins. Sent to each client when its player enters the world, to all when a spell begins or when a person asks for another weather; never by a timer, and never in a world whose sky has no weather. The client goes from `present` to `next` by itself. Nothing tells the secret the weather is drawn with, nor what follows `next`.
- No client message: `/weather` is a command like the others.
- Goldens, for the owner's review: `world_to_client` (two lines added); `PROTOCOL_VERSION` 37: the LAN token request's and announcement's version byte becomes `25` (`tests/lan_golden.rs`).

## v36 — 2026-12-26

- The biome of each column of a chunk (ADR 0019, amendment of 2026-12-26). `WorldToClient::ChunkData` ends with `biomes`: a variant, then for 0 one raw byte, the biome of every column, and for 1 a list of at most 1,024 runs, row by row (`x + 32 z`), each a raw byte, its biome, and a varint `u16`, the columns it goes on for. A biome is its place, from 1, among those the rules of the world's sky list (in the registry snapshot since v35), 0 for any other. Runs that do not name each of the 1,024 columns once are refused at decode; a place past the list is read as 0. Two bytes for most chunks, some 100 where biomes meet, 2,051 at most.
- Goldens, for the owner's review: `world_to_client` (each chunk ends with `00 00`, one line added); `PROTOCOL_VERSION` 36: the LAN token request's and announcement's version byte becomes `24` (`tests/lan_golden.rs`).

## v35 — 2026-12-26

- Content version 21 is used by no version.
- Skies (ADR 0080, ADR 0081; `CONTENT_HASH_VERSION` 23): the registry snapshot's preimage ends, after the screens, with a list of the skies' rules in name order, then an option (one byte, then a varint) of the place of the one worlds have. A sky: its name; its parts of the day (at most 8: name, the hour it begins at in thousandths, the seconds it lasts); the hour a world begins at in thousandths; the days of its cycle (a raw byte); its biomes (at most 255: name, what falls there 0 warm, 1 cold, 2 nothing, an option of the height it falls cold from); an option of its first weather's place; its weathers (at most 64: name, the least and the most seconds it lasts, the seconds it takes to come, how much falls in thousandths, then the weathers it comes after, each its place and a weight). Checked by the client as a pack's file is, each list's length before it is allocated.
- `WorldToClient::DayTime`, appended last (index 15), on the `World` channel (ADR 0080): the server's tick, the world's clock then (a `u64`), the number of the day, the ticks since it began, the rate of the hours in 1/65,536 (`0` stands still), and whether the clock runs. Sent when a player enters the world, when a command moves the hour and when the clock stops or starts; at most 32 bytes. The client computes the hour from it and from the parts of the sky's day; it bounds the rate and the ticks itself.
- Goldens, for the owner's review: `world_to_client` (one line added); `the_preimage_layout_is_pinned` (the version byte `17`, two `00` at the end: no sky, none for worlds); `PROTOCOL_VERSION` 35: the LAN token request's and announcement's version byte becomes `23` (`tests/lan_golden.rs`).

## v34 — 2026-12-26

- `CONTENT_HASH_VERSION` 21 is not used here: it is set aside for a change that comes after this one.
- Where a wire goes (ADR 0075, amendment of 2026-12-26; `CONTENT_HASH_VERSION` 22): in the registry snapshot, each block type ends, after what mining it takes, with an option of what it shows of signals: `00`, or `01`, then for each of its states (a varint count, the type's own) one byte of the sides by which a wire is drawn to it (a bit each, `1 << Face`), then three `bool`s: it conducts, it is a wire that points, it climbs. The client works out from it how each wire is drawn; how strong a signal is stays the server's. It refuses a count that is not the type's, or a side that is none.
- Goldens, for the owner's review: `the_preimage_layout_is_pinned` (the version byte `16`, a `00` after each type); `PROTOCOL_VERSION` 34: the LAN token request's and announcement's version byte becomes `22` (`tests/lan_golden.rs`).

## v33 — 2026-12-26

- The packs of the world (ADR 0072, amendment of 2026-12-26). `PreGameToClient::Announce { content_hash, packs }`: after the hash, the ids of the packs the server's world plays with, in load order, the engine's first: a list of at most `MAX_WORLD_PACKS` = 256 texts of at most `MAX_PACK_ID_BYTES` = 64 bytes, both checked at decode. The client draws players with what those of its own packs bring, and leaves the ids it has no pack for. A server whose packs do not fit does not start.
- A look may name a layer another pack adds to the character (ADR 0043, amendment of 2026-12-26): `LookName` also takes `:`, still 32 bytes at most. No byte of an earlier look changes; a v32 peer refuses such a name.
- A look names the geometry parts it wears (ADR 0082). `Appearance` ends with a list of at most `MAX_LOOK_PARTS` = 6 `LookName`s, one byte `00` when there are none. A whole look is refused at decode past `MAX_APPEARANCE_BYTES` = 1180, so that its message stays under 1,200 bytes: a shape, 8 layers and 16 colours with the longest names always fit, and leave room for 2 parts with names as long.
- Goldens, for the owner's review: `pre_game` (the announcement's line ends with a list of two ids); `appearance_golden.rs` and `wire_format` component bytes (the look now wears a part, `01 0c` then its name); `PROTOCOL_VERSION` 33: the version byte in `lan_golden.rs` becomes `21`.

## v32 — 2026-12-26

- What lies under a far view tile's samples (ADR 0046, amendment of 2026-12-26). `TILE_FORMAT_VERSION` 2: the bytes in `FarToClient::Tile`'s payload hold, after the tops' palette indices, as many for the blocks under them (block 0: nothing known), then a byte a sample for how many cells high the top is, then a byte a sample for the cells of air under it. Both are 0 for a block seen through the top (a fluid's bottom), both at least 1 for the ground under a top that hangs. The palette holds up to 2,048 blocks. The client refuses any other combination and a ground below the world, as any tile it cannot read. A payload is at most `MAX_TILE_PAYLOAD_LEN`, which grows with the format.
- No message changes. Goldens, for the owner's review: `game_voxel/tests/far_golden.rs` (the version byte, and the three new parts); `PROTOCOL_VERSION` 32: the version byte in `lan_golden.rs` becomes `20`.

## v31 — 2026-12-26

- No byte differs from v30. The golden of the registry snapshot had stayed at v27's bytes while the code wrote v29's (the ramps); it is brought up to date after v30 was pushed, and golden bytes never change at an unchanged version.
- Goldens, for the owner's review: `the_preimage_layout_is_pinned` (the version byte `14`, a `00` after each shape: v29's change); `PROTOCOL_VERSION` 31: the LAN token request's and announcement's version byte becomes `1f` (`tests/lan_golden.rs`).

## v30 — 2026-12-26

- Placing costs the block in a world without cheats (ADR 0024, step I4). A replicated component with no field, not predicted, registered last (id 10): `PaysForBlocks`, on each player of such a world; its client shows the first places of the inventory as the block bar and sends `ClientIntent::Slot(SlotAction::SelectHotbar)` (v22) with the place picked.
- Goldens, for the owner's review: `wire_format` component bytes (one line added) and registration order (id 10 added).
- `PROTOCOL_VERSION` 30: the LAN token request's and announcement's version byte becomes `1e` (`tests/lan_golden.rs`).

## v29 — 2026-12-26

- 28 is not used: the change it was set aside for came after this one, as v30.
- Ramps (ADR 0008 and ADR 0034, amendments of 2026-12-25; `CONTENT_HASH_VERSION` 20): in the registry snapshot, each shape of the shape table ends, after its boxes, with one raw byte: 0 for boxes alone, else `1 + side + 4 * from`, the ramp its only box is cut to: `side` is the one it rises to (0 −X, 1 +X, 2 −Z, 3 +Z) and `from` the height of its low end in sixteenths (0 to 15), its high end being the box's top. The client refuses a byte whose shape the loader would refuse.
- The simulation walks on ramps, which no earlier version has: no byte of a message changes, and a body beside no ramp moves as before.
- Goldens, for the owner's review: `the_preimage_layout_is_pinned` (the version byte `14`, a `00` after each shape), `golden/movement_rules.txt` (scenarios added, none changed); `PROTOCOL_VERSION` 29: the version byte in `lan_golden.rs` becomes `1d`.

## v27 — 2026-12-25

- Emotes (ADR 0074). `ClientIntent::Emote { tick, emote }`, appended last (index 14), on the `Intent` channel: the last tick its client had simulated, which the server waits for (a second at most, as for an edit), and an option of an `EmoteName`, a text `pack:name` of at most `MAX_EMOTE_NAME_BYTES` = 64 bytes, checked at decode. None ends the one played. Not answered; the server refuses what it has no rule for, what comes too soon and what its player's movement would end.
- A replicated component, not predicted, registered last (id 9): `PlayerEmote { played }`, an option of `EmotePlayed { emote, since, still }`: the name, the server's tick it started at, and whether it ends when its player moves.
- Goldens, for the owner's review: `edit_messages` (two lines added), `wire_format` component bytes (three lines added) and registration order (id 9 added).
- `PROTOCOL_VERSION` 27: the LAN token request's and announcement's version byte becomes `1b` (`tests/lan_golden.rs`).

## v26 — 2026-12-25

- Screen definitions in the registry snapshot (ADR 0071, step I3d; `CONTENT_HASH_VERSION` 19): the preimage ends, after the bodies, with the screens in name order: a count (at most `MAX_SCREENS` = 256), then per screen its `namespace:name` text, its slot groups (name, count), values (name, kind) and actions (name), each list at most 64 long. A screen's number in `UiToClient::OpenScreen` is its place there. The client refuses a definition the loader would refuse, as any other snapshot it cannot use.
- The server now answers `ClientIntent::OpenInventory`, `ScreenAction` and `CloseScreen` (v22): it opens the screen its game pack names as `inventory_screen` and sends `OpenScreen`.
- Goldens: `the_preimage_layout_is_pinned` (the version byte `13`, and one byte at the end of each preimage: no screen), for the owner's review; `PROTOCOL_VERSION` 26: the version byte in `lan_golden.rs` becomes `1a`.

## v25 — 2026-12-25

- What the others see in a player's hand (ADR 0074; 24 is not used: it was set aside for a change merged after this one). `ClientIntent::Hold { item }`, appended last (index 13), on the `Intent` channel: an option of an `ItemTypeId`, sent when the player appears and when what it holds changes. No rule reads it. Not answered; the latest one counts.
- A replicated component, not predicted, registered last (id 8): `PlayerHand { item }`, an option of an `ItemTypeId`, changed every `gaze_update_ticks` at most; an id that names no item is sent as none.
- `PlayerAction` ends with `used`, one raw byte: a wrapping count of the blocks placed or used.
- Goldens, for the owner's review: `edit_messages` (two lines added), `wire_format` component bytes (a byte at the end of each `PlayerAction`, `PlayerHand` added) and registration order (id 8 added).
- `PROTOCOL_VERSION` 25: the LAN token request's and announcement's version byte becomes `19` (`tests/lan_golden.rs`).

## v23 — 2026-12-25

- What the others see a player do (ADR 0074). `MoveInput` ends with `pitch`, one raw byte (`i8`): how far up the camera looks, `127` for straight up and `-127` for straight down (`-128` counts as `-127`). No rule reads it. Every value is valid; an input is now at most 7 bytes.
- `ClientIntent::StopMining { tick }`, appended last (index 12), on the `Intent` channel: the player mines no more what its last `Mine` started. Not answered; it waits its turn among the edits, as `Mine` does. A client that never sends it is seen to stop one second past the block's time.
- Two replicated components, not predicted, registered last: `PlayerGaze { yaw: u8, pitch: i8 }` (two raw bytes, the yaw in 256ths of a turn; every `gaze_update_ticks`, 3 by default, while it changes) and `PlayerAction { act, broken }`, `act` being `Nothing` or `Mining { since, needed }` (the server's tick, and the ticks the block takes), `broken` a wrapping count of the blocks gone.
- Goldens, for the owner's review: `move_input` (a `00` at the end of every line, two lines added), `edit_messages` (one line added), `wire_format` component bytes (a `00` at the end of each `MoveAction`, six lines added) and registration order (ids 6 and 7 added).
- `PROTOCOL_VERSION` 23: the LAN token request's and announcement's version byte becomes `17` (`tests/lan_golden.rs`).

## v22 — 2026-12-25

- Inventories and screens (ADR 0025 and 0071, step I3). Four `ClientIntent` variants at the end, on the intent channel: `Slot(SlotAction)` (8; ten actions, `Move`, `Split`, `Merge`, `QuickMove`, `Drop`, `Swap`, `Sort`, `QuickStack`, `SelectHotbar`, `Craft`, each source a `Seen`: container, slot, item id, count, revision), `OpenInventory` (9), `ScreenAction { session, action }` (10), `CloseScreen { session }` (11). A split names at most 64 slots. No server answers them yet.
- A new server-to-client channel, `UiChannel` (10, ordered reliable, default priority), and its message `UiToClient` (10): `Slots` (a container's changed slots at a revision, at most 48 per message, `clear` on the first of a container sent whole), `OpenScreen`, `ScreenValue`, `CloseScreen`. Nothing sends it yet.
- `ItemId` is now on the wire, a `u64` varint, never 0.
- Goldens: `ui_messages__golden_wire_format.snap` added, `wire_format__golden_registration_order.snap` (one channel and one message appended), pending human review; the version byte in `lan_golden.rs` becomes `16`.

## v21 — 2026-12-25

- The packs' bodies (ADR 0055, bodies step 8; `CONTENT_HASH_VERSION` 18): the registry snapshot's preimage ends, after the item types, with the bodies in name order: a count (at most `MAX_BODIES` = 1024), then per body its `namespace:name` text and every field of `game_content::Body` in order, each an option of an integer (lengths in 1/4096 of a block, speeds and shares in thousandths, durations in milliseconds) or of a `bool`; then an option of the number of the body players have. The client refuses names out of order, a value out of its range, a number no body has, and a body the simulation cannot make (`Bodies::of_packs`), as any other snapshot it cannot use. A `BodyId` is now 0 for the engine's body, else 1 plus the body's place in that list.
- Golden: `the_preimage_layout_is_pinned` (the version byte `12`, and two bytes at the end of each preimage: no body, none for players), for the owner's review.
- `PROTOCOL_VERSION` 21: the LAN token request's and announcement's version byte becomes `15` (`tests/lan_golden.rs`).

## v20 — 2026-12-25

- Which body a player has (ADR 0055, bodies step 5): replicated component 5 appended, `BodyState { body: BodyId(u16), posture: Posture }`, a varint and the index of `Standing`, `Sneaking`, `Swimming` or `Flying`. Set by the server, sent to everyone who sees the player, predicted by its owner. Every player has the body 0 (the engine's), standing, until packs define others.
- A jump that letting go cuts short (ADR 0055, bodies step 7): `MoveState` ends with `jumping`, a `bool`. Only a body whose `jump.min_height` is given sets it: always `00` today.
- Goldens: `wire_format__golden_component_bytes.snap` (each `MoveState` one byte longer, `BodyState` added) and `wire_format__golden_registration_order.snap` (one component appended), approved by the owner on 2026-12-25; the version byte in `lan_golden.rs` becomes `14`.

## v19 — 2026-12-25

- Mining and tools (ADR 0021 and 0023, step I1; `CONTENT_HASH_VERSION` 17): in the registry snapshot's preimage each block type ends, after where its cells lie, with an option byte (0: it breaks at once), then its ticks (a `u16` varint), an option of its tool class's name, a tier byte, a `bool` (it requires the tool) and the wrong-tool percent (a `u16` varint); each item type ends, after what it places, with an option of its class's name, a tier byte and its speed (a `u16` varint, percent). The registry refuses values out of bounds (`TypeError::BadMining`, `ItemError::BadTool`). Golden `the_preimage_layout_is_pinned` edited, pending human review.
- `ClientIntent::Mine { tick, block, item }` (variant 7, at the end): a player starts mining `block` with `item` in hand (`None`: bare hands), after simulating `tick`. It goes on the `Intent` channel before the break it times and is not answered; a break of a block that takes time is refused (`EditResult::Rejected`) unless the server applied this message that long before, less its tolerance (ADR 0023). At most 25 bytes, within `MAX_INTENT_SIZE`. Golden `edit_messages__golden_wire_format` edited, pending human review.
- `PROTOCOL_VERSION` 19: the LAN token request's and announcement's version byte becomes `13` (`tests/lan_golden.rs`).

## v18 — 2026-12-25

- Item types (ADR 0023, step I0; `CONTENT_HASH_VERSION` 16): the registry snapshot's preimage ends, after the block tags, with the item types in name order: a count (at most 65,536), then per type its `namespace:name` text, the most a stack holds (a `u16` varint, 1 to 999, 1 for an item that wears), an option of the uses it takes before it breaks (a `u16` varint) and an option of the name of the block it places. The client refuses names out of order, a number out of range and a block it was not sent (`SnapshotError::InvalidItems`). No message changes. Golden `the_preimage_layout_is_pinned` edited, pending human review.
- `PROTOCOL_VERSION` 18: the LAN token request's and announcement's version byte becomes `12` (`tests/lan_golden.rs`).

## v17 — 2026-12-23

- Blocks that are pushed (step K22, ADR 0057): `WorldToClient` variant appended, 14 `BlocksPushed { push: BlockPush { mover: BlockPos, toward: Face, ticks: u16, out: BlockId, cells: at most MAX_PUSHED_CELLS = 65 ([i8; 3]) } }`, sent on the `World` channel before the `BlocksChanged` of the same frame that move those blocks: each cell a block left, as an offset from the mover's, the side they all went to, and what came out of the mover's own cell when it is one of them. It says how to draw the changes and nothing else: a client that ignores it holds the same world. At most 219 bytes; one cell more is refused at decode; the client bounds the time and drops a cell out of the world. Golden `world_to_client__golden_wire_format.snap` gains a line, pending the owner's review.
- Blocks of several cells (ADR 0056, step K20; `CONTENT_HASH_VERSION` 15): each block type in the registry snapshot's preimage ends, after what it leaves, with an option byte (0: one cell), then a count and per state three signed bytes, where its part lies from the first one, a count (at most `MAX_PARTS` = 16) and per part that may take the cell aimed at one byte, and a byte, 1 when the other parts take the place of replaceable blocks. The registry refuses cells that make no one block (`TypeError::BadMultiCell`). No message changes, the meaning does: an `Edit` may write several cells, each told by its own `BlockChanged` before the one `EditResult`, so client and server must both run this version. Golden `the_preimage_layout_is_pinned` edited, pending human review.
- What a block leaves in its place (ADR 0033's amendment of 2026-12-23, step K23; `CONTENT_HASH_VERSION` 14): each block type in the registry snapshot's preimage ends, after what its states take from light, with an option byte (0: it leaves nothing), then three optional block names (broken by a player, washed away, left without its support), each a 0 or a 1 and a `namespace:name` text, and a byte, 1 when what is left keeps the properties both blocks have. The registry refuses a name that is not another of its types, a fluid on either side, or no name at all (`TypeError::BadRemains`). The meaning moves too: a break may write another block than air, so client and server must both run this version. Golden `the_preimage_layout_is_pinned` edited, pending human review.
- What blocks take from light (ADR 0042's amendment of 2026-12-23, step K14; `CONTENT_HASH_VERSION` 13): each block type in the registry snapshot's preimage ends, after what a press does, with a count (0, or its states) and three bytes a state, the levels taken from the red, green and blue light entering it, each at most 15 (`BadLight`; another count is the registry's `DampeningCount`). Golden `the_preimage_layout_is_pinned` edited, pending human review.
- Blocks that come down (step K12, ADR 0045 amendment of 2026-12-22): `WorldToClient` variant appended, 13 `ColumnsFell { columns: at most MAX_FALLEN_COLUMNS = 48 (FallenColumn { bottom: BlockPos, height: u16, distance: u16 }) }`, sent on the `World` channel before the `BlocksChanged` and `BlockChanged` of the same frame that move those blocks. It says how to draw the changes and nothing else: a client that ignores it holds the same world. At most 1,010 bytes; one column more is refused at decode; the client bounds each height and distance by `MAX_FALLEN_CELLS` = 256. `BlocksChanged` now also writes blocks other than air (its layout does not move). Golden `world_to_client__golden_wire_format.snap` gains a line, pending the owner's review.
- Presses (ADR 0041's amendment, block components step K9; `CONTENT_HASH_VERSION` 11): each block type in the registry snapshot's preimage ends, after what its states do to a body's motion, with what a press does: `0`, or `1`, the property's index, a count and per value an option of the value written, a count and per state the faces it answers on (a mask; none: every face), and a sneaking byte (0 to 2, another `BadOption`); the registry refuses the rest (`BadInteract`). `Edit::Interact` keeps its bytes and gains a meaning: it also presses these blocks. Golden `the_preimage_layout_is_pinned` edited, pending human review.
- The `mount` trait (ADR 0034's amendment of 2026-12-24): no byte changes, the meaning does: `game_sim::placement_state` writes a block type's reserved `mount` property from the face clicked, and on a floor or under a ceiling its `facing` is the way the player looks. Client and server must agree on the placed state: both run this version.
- `PROTOCOL_VERSION` 17: the LAN token request's and announcement's version byte becomes `11` (`tests/lan_golden.rs`).

## v16 — 2026-12-23

- A block edit says when it was made (ADR 0070): `ClientIntent::EditRequest` gains `tick` between `seq` and `edit`, the last tick the client had simulated (a varint, 1 to 5 bytes; the largest intent but commands and looks grows from 36 to 41 bytes). The server applies the edit once it has simulated that tick. Golden `edit_messages__golden_wire_format.snap` (five lines) and the version byte in `lan_golden.rs`, pending the owner's review.

## v15 — 2026-12-23

- The players are told when the world stops saving: `WorldToClient` variant appended, 12 `SavesStopped` (no field, one byte), sent once on the `World` channel to each client in game when the server's saves halted (a commit that kept failing: a full disk, a damaged database). Nothing else changes: the edits were already refused, without a reason. Golden `world_to_client__golden_wire_format.snap` (one line appended), pending the owner's review.
- A login refused after `Ready` says why (ADR 0012, amendment of 2026-12-23): `RefusalReason` variants appended, 5 `AlreadyPlaying` (the identity plays or joins on another connection), 6 `NotSaving` (the world can no longer be saved), 7 `PlayerUnavailable` (the player's rows cannot be used, or no player can be created) and 8 `PlayerLoadTimeout` (its rows took too long to load). `PreGameToClient::Refused` may now come after `Ready` for these reasons; until now the server said nothing and the client waited for ever. Golden `pre_game__golden_wire_format.snap` (four lines appended) and the version byte in `lan_golden.rs`, pending the owner's review.

## v14 — 2026-12-13

- Swimming in the shared simulation (ADR 0047, step W6, ADR 0008 amendment; folded into this unreleased version): no byte changes, the meaning does: a body in a fluid moves as the fluid's `FluidMotion` says, and a fluid in an unloaded chunk freezes it. Dry bodies move as before, bit for bit.
- Fluids on the wire (ADR 0047, step W5; folded into this unreleased version): `WorldToClient::ChunkData` ends, after its sky, with its fluid layer (an option of a payload bounded and decoded like the blocks: each cell's fluid state, air for none; the client drops a chunk whose layers break `check_fluid_layers`); `WorldToClient::FluidsChanged` (variant 11, appended) carries fluid writes of one chunk as `BlocksChanged` carries blocks (same layout, bound of 128 cells and revision rule); `EditResult::Rejected` gains `actual_fluid`, the refused cell's fluid. A fluid displaced by a block change is never sent: the client derives it from the change, by `BlockRegistry::fits_fluid`, as the server does. Goldens `world_to_client__golden_wire_format.snap` (one trailing `00` per dry `ChunkData`, two cases added) and `edit_messages__golden_wire_format.snap` (the refusal's added fluid), pending the owner's review.
- Three more values of a movement surface (ADR 0051; folded into this unreleased version, `CONTENT_HASH_VERSION` 10): in the registry snapshot's preimage each surface ends, after `bounce`, with `sneak_bounce` (one byte, at most 100), `bounce_max` (a `u16` varint: thousandths of a block, at most 64,000, or 65,535 for no cap) and `sprint` (a `bool`); a value out of range is `TypeError::BadSurface`. The simulation applies them, on the client's prediction as on the server. Golden `snapshot__tests__the_preimage_layout_is_pinned.snap` moves by the version byte only, pending the owner's review.
- Blocks that move bodies (ADR 0051, block components step K5b; folded into this unreleased version and into `CONTENT_HASH_VERSION` 9): each block type ends, after how its states are climbed, with what each does to a body's motion, none (a count of 0) or one entry per state (`TooMany` past the states, `TypeError::BadMotion` for another count or a value out of range), each an option of its drag (speed, fall, rise, jump as `u16` varints, then `sprint` and `sneaking`), of its carry (the direction as a face's index, the speed as a varint, `walking`, `sneaking`) and of its lift (the direction, the speed and the time in ms as varints, the reach's byte, `fades`, `floats`, `sneaking`); any on a fluid is `BadFluid`. The preimage golden gains one more `00` per block type. The simulation applies them, on the client's prediction as on the server.
- Climbing (ADR 0051, block components step K5; folded into this unreleased version and into `CONTENT_HASH_VERSION` 9): each block type in the registry snapshot's preimage ends, after its surfaces, with how each state is climbed, none (a count of 0) or one entry per state (`TooMany` past the states, `TypeError::BadClimb` for another count or a speed past 20,000), each an option of the up, down, sideways and sneaking speeds as `u16` varints (thousandths of a block per second), then `push` and `jump` as `bool`s; any on a fluid is `BadFluid`. The shared simulation climbs them (`game_sim::climbs_at`); no field is added to `MoveState`. Golden `snapshot__tests__the_preimage_layout_is_pinned.snap` moves by the version byte and one `00` per block type, pending the owner's review.
- Surfaces in the shared simulation (ADR 0051, block components step K3; folded into this unreleased version): no byte changes, the meaning does: a walker's ground momentum, accelerations and jump come from the surface under it (`game_sim::surface_at`), and a floor in an unloaded chunk freezes it. Ordinary ground moves as before, bit for bit. A fall onto a surface with a `bounce` goes back up (step K4), and a jump never lowers an upward speed.
- Movement surfaces (ADR 0051, block components step K2; folded into this unreleased version and into `CONTENT_HASH_VERSION` 7): each block type in the registry snapshot's preimage ends, after whether it holds fluid, with each state's movement surface, none (a count of 0, every state ordinary ground) or one per state (the list's bound is the state count, `TooMany`; another count `InvalidRegistry`), each `slip`, `speed` and `jump` as `u16` varints then `bounce` as one byte (`slip` 600 to 990, `speed` and `jump` at most 2000, `bounce` at most 100: `TypeError::BadSurface`; every state ordinary ground sent as a list is `NonCanonical`). Golden `snapshot__tests__the_preimage_layout_is_pinned.snap` moves by the version byte and one `00` per block type, pending the owner's review.
- Fluids' pair rule (ADR 0047, water step W2; folded into this unreleased version, `CONTENT_HASH_VERSION` 6): the registry snapshot's preimage gains, after each block type's fluid motion, whether it holds fluid (one byte, `0` or `1`; another byte is `BadOption`), and the registry refuses it on a fluid type (`TypeError::BadFluid`). A client judges which cells hold a fluid as the server does (`BlockRegistry::holds_fluid`). The preimage golden moves by the version byte and one `00` per type: pending the owner's review.
- Fluids (ADR 0047, water step W1; folded into this unreleased version and into `CONTENT_HASH_VERSION` 5): `BlockFlags::LIQUID` (bit 5) marks the states of a fluid type, never with `SOLID` or `OPAQUE` (`RegistryError::FluidFlags`); the registry snapshot's preimage gains, after each block type's branching, its fluid motion (`0`, or `1` then seven `u16` varints: half-life and sprint half-life in milliseconds, swim, sprint, rise, sink and current speeds in thousandths of a block per second), checked by the registry (`TypeError::BadFluid`: ranges, the reserved `fluid_level` and `fluid_falling` properties). The preimage golden moves by the version byte and one `00` per type: pending the owner's review.
- The `placed` trait (ADR 0045's open point, the owner's choice of 2026-12-21; folded into this unreleased version): no byte changes, the meaning does: `game_sim::placement_state` sets a block type's reserved `placed` property to `true` when a player places it (generation writes the default, `false`), and the server's collapses never take a placed owned cell. Client and server must agree on the placed state: both run this version.
- Collapses (ADR 0045, forests stage X1; folded into this unreleased version): `WorldToClient` variants appended, 9 `StructureCollapsed { cut: BlockPos, toward: Face, seed: u32 }` (a structure fell when the member at `cut` broke: the changes that follow remove it; `toward` the side it falls to, away from its breaker; `seed` a draw for the client's animation, stage X2) and 10 `BlocksChanged { chunk: ChunkPos, revision: ChunkRevision, cells: at most MAX_CHANGED_CELLS = 128 ChangedCell { index: u16, block: BlockId } }` (cells of one chunk changed in order, each one revision: `revision` is the last, so the client's revision plus the count; more cells go in several messages; at most about 790 bytes). Decoding bounds the count (`BoundedList`); the client checks each index below 32,768, each block id against the registry (an unknown one ends the connection, as `BlockChanged`'s) and the revisions as that many `BlockChanged`. Sent on the `World` channel after the cut's own `BlockChanged`, only for the chunks a client holds. Golden `world_to_client__golden_wire_format.snap` (two lines appended: the collapse and a three-cell change), pending the owner's review.
- The far view (ADR 0046, stage L5; folded into this unreleased version): a new channel, `game_net::FarChannel` (server to client, reliable ordered, priority `FAR_CHANNEL_PRIORITY` 0.25, below the world channel's 0.5), registered after everything else, carrying a new root enum `FarToClient`: 0 `Tile { key: WireTileKey, revision: u32, payload: TilePayload }` (the compressed `game_voxel::SurfaceTile`, at most `MAX_TILE_PAYLOAD_LEN` bytes, checked before allocating), 1 `TileUnload { key }`, 2 `FarView { chunks: u8 }` (the granted far view). `WireTileKey` is a level byte and two zigzag `i16`, refused at decode outside levels 1 to 4 or the world. `ClientIntent` variants appended, 5 `SetFarView { chunks: u8 }` (a request, clamped by the server to `FAR_VIEW_MAX` = 128 and its cap) and 6 `TileAck { count: u16 }` (flow control, names no tile). Golden `tests/snapshots/far_messages__golden_wire_format.snap` and `game_net`'s registration order snapshot (one channel and one message more), pending the owner's review.
- Branching blocks in the shared simulation (forests stage B4, ADR 0034 amendment of 2026-12-21; folded into this unreleased version): no byte changes, the meaning does: the step-up never climbs onto a branching block, as it never climbs onto a connected one. A client and a server of different builds would disagree where a branch crosses a walker's path a step above its feet.
- The `slab` trait is the `half_cell` trait (the owner's rule of 2026-12-21: engine names are mechanisms; folded into this unreleased version): the reserved property that `game_sim::placement_state`, the placement resolver and `BlockRegistry::normalize_cell` read is `half_cell` (values unchanged: `bottom`, `top`, `double`, `north`, `south`, `east`, `west`), no longer `slab`. No byte of the layout moves; a registry naming the old property places those blocks as plain blocks, so a client and a server must agree on the name: both run this version. Worlds are not migrated: stored keys `…[slab=…]` resolve to the renamed property's default state (`bottom`: ADR 0033 drops `slab` and fills `half_cell`), so tops, doubles and vertical halves of an older world become bottom halves, and a chunk holding a mixed cell is quarantined (two bottoms make no cell; `cargo xtask world-check` names it). See ADR 0035's amendment of 2026-12-21.
- Branching blocks (forests stage B2, ADR 0034 amendment of 2026-12-21; folded into this unreleased version): the registry snapshot's preimage gains, after each block type's sky cap, its branching (`0`, or `1`, its `solid_from`, then a count and one radius byte per state), `CONTENT_HASH_VERSION` 4. The decoder bounds the count by the type's states (`TooMany`); the registry refuses a count other than the states', a radius outside 1 to 8, a `solid_from` outside 1 to 9 or a branching type with corners or connected variants (`TypeError::BadBranching`); another option tag is `BadOption`. A client derives every branch's arms from its neighbours as the server does (`BlockRegistry::variant_at`); nothing else moves. Golden `snapshot__tests__the_preimage_layout_is_pinned.snap` (the version byte, and every type one byte longer: not branching), pending the owner's review.
- Players' looks (ADR 0043 amendment of 2026-12-21, step CH4b; folded into this unreleased version): `ClientIntent` variant appended, 4 `SetAppearance(Appearance)` on the existing `IntentChannel`: the look a client declares, by names (`Appearance { shape: LookName, layers: at most MAX_LOOK_LAYERS = 8 (category, layer), colors: at most MAX_LOOK_COLORS = 16 (channel, palette entry u8) }`, each `LookName` 1 to `MAX_LOOK_NAME_BYTES` = 32 bytes of `[a-z0-9_/]`, checked at decode), at most 1,108 bytes. The server resolves it against its own player character (unknown names fall back to its defaults, never refused), at most once per `appearance_cooldown_ticks`, and replicates the result as the component `game_net::PlayerAppearance` (registered after the existing components, registration index 4); nothing is persisted. Goldens `tests/appearance_golden.rs` (exact bytes) and `game_net`'s `wire_format__golden_component_bytes.snap` and registration order snapshot (a `PlayerAppearance` line each), pending the owner's review.
- Speleothems (caves step C7, ADR 0034 amendment of 2026-12-20; folded into this unreleased version and into `CONTENT_HASH_VERSION` 3): each block type's connection flags byte (before only `0` or `1`, full faces) gains bit 1, the type connects vertically (its connected variants read by the cell below, bit 0 of the mask, and above, bit 1, instead of its four sides: a `tapered` speleothem); a byte past `0b11` is refused (`BadOption`), and so is the vertical bit on a type without connections. No layout moves: a fence's byte is unchanged. A client built before this refuses a snapshot carrying the bit rather than drawing speleothems as fences (review of C6 to C8). This step moves no byte of the preimage golden (its typed lamp connects nothing; the golden's pending change is the sky cap's version byte, above).
- Light through leaves (ADR 0042 amendment of 2026-12-20, step W5 T1; folded into this unreleased version): the registry snapshot's preimage gains each block type's sky cap after its light (`0`, or `1` and the level 1 to 14), `CONTENT_HASH_VERSION` 3. Golden `crates/game_content/src/snapshot/snapshots/` (the typed lamp caps the sky at 9), pending the owner's review.
- Cutout blocks (ADR 0022 stage D, step W5 T2; folded into this unreleased version and into `CONTENT_HASH_VERSION` 3): `BlockFlags::CUTOUT` (bit 7, `render: cutout` in a block file: drawn through a second, alpha-tested material, never opaque) joins `BlockFlags::KNOWN`, so a snapshot carrying it is valid; no byte of the layout moves.
- Open sky (ADR 0042 step L5; folded into this unreleased version): `WorldToClient::ChunkData` ends with `sky: SkyMask` (`Open`, `Closed`, or `Columns([u32; 32])`: bit `x` of row `z`, column open), the columns the sky reaches above the chunk's top; `WorldToClient::SkyChanged { pos: ChunkPos, sky: SkyMask }` appended (variant 8): a held chunk's mask changed. At most 161 more bytes in a `ChunkData`; `SkyChanged` at most 177 bytes. Golden `tests/snapshots/world_to_client__golden_wire_format.snap` (every chunk case with its mask, one `SkyChanged`), pending the owner's review.
- Block light (ADR 0042 step L2; folded into this unreleased version): each block type ends, after its joined groups, with each state's light, none (a count of 0) or one per state (`LightCount` otherwise), each three bytes, red, green, blue levels at most 15 (`BadLight`); a type none of whose states emits writes none. Golden pending the owner's review.
- Joined sides (ADR 0041; folded into this unreleased version): each block type ends, after its swing, with the connection groups its sides join (a count, at most `MAX_JOINS` = 16, `TooMany`; each a `namespace:name` text; the registry refuses them unsorted, repeated or without a horizontal `facing`, `TypeError::BadJoins`). A fence or wall joins a neighbour offering it a side (`BlockRegistry::offers_side`: a gate's left and right, across its facing, whatever its opening). Golden pending the owner's review.
- Interact (ADR 0041; folded into this unreleased version): `Edit` variant appended, 3 `Interact { block: BlockPos, face: Face, hit: [u8; 3] (raw bytes, as `BreakPart`'s), expected: BlockId }`: interact with the aimed cell whose state the client sees as `expected`; `game_sim::resolve_interact` decides the state written (a `swing` opens away from the player or closes), a stale `expected` (another change came first, a duplicate) is refused (`EditError::Stale`), a closing on any player refused (`ObstructedByPlayer`). It rides `EditRequest`/`EditAck` as the other edits; at most 29 bytes, under `MAX_INTENT_SIZE`. Golden `tests/snapshots/edit_messages__golden_wire_format.snap` (one interact added), pending the owner's review.
- Swung properties (ADR 0041; folded into this unreleased version): each block type in the registry snapshot ends, after its full-faces byte, with the property an interact swings (an option: 0 none, or 1 then the property's index; another tag `BadOption`); the registry refuses an index that names no property of three values beside a horizontal `facing` (`TypeError::BadSwing`). Golden `snapshot__tests__the_preimage_layout_is_pinned.snap` (every typed type one byte longer), pending the owner's review.
- Block tags (ADR 0040; folded into this unreleased version): the registry snapshot's preimage ends, after the shape tables, with the block tags shared code reads (those a type's `requires_support` names in `on` as `#ns:tag`): a count, then per tag its name (a `namespace:name` text) and its members as block type numbers. The decoder bounds the tags at one per id and their members at most one per id over all tags (`TooMany`), refuses a member past the types (`BadTagMember`), and the registry refuses an unsorted, repeated or invalid tag (`InvalidTag`) and an `on` naming a tag the table lacks (`UnknownSupportTag`); the loader keeps the same membership bound. A type's `on` list may hold `#ns:tag` beside block names. The client resolves a plant's support through the tag exactly as the server (`BlockRegistry::stands_on`); a list naming only an empty tag stands on nothing. Golden `snapshot__tests__the_preimage_layout_is_pinned.snap` (each layout one byte longer: no tag), pending the owner's review.
- What a state needs to stand (step B3-5a, ADR 0034; folded into this unreleased version): a block type no longer carries a support byte; each shape set ends with the needed face (0 none, 1 + the face) and the needed area (a support reference, 1 full or 2 + a footprint index); the decoder refuses a face past the six (`BadNeed`), a missing area (`BadShapeRef`) and, through the re-encoding check, an area naming nothing. The footprint bound is seven per id. Each block type also carries, after its connection group, the blocks it stands on (`requires_support`'s `on`: a count then the names, sorted, each a type of the snapshot: `UnknownSupportBlock`, `InvalidSupportBlocks`; at most one name per id over all types, `TooMany`). Golden updated, pending the owner's review.
- Step-up (ADR 0008 amendment of 2026-12-19; folded into this unreleased version): no byte changes, the shared simulation's meaning does: a walker on the ground, not jumping, stopped sideways steps onto a collision box's top within `game_sim::STEP_HEIGHT` (9/16 block), never onto a fence or wall; walking off a ledge at most that high, it follows the ground down instead of falling. A client and a server of different builds would disagree on every stair, so both must run this version.
- Connected blocks, fences (step C2, ADR 0034 amendment of 2026-12-19; folded into this unreleased version): each block type in the registry snapshot ends, after its corner variants, with its connected variants (a count, none or one entry per state, `ConnectionCount` otherwise, at most one per id over all types, `TooMany`; each entry 16 masks of a collision then a selection shape index, a missing shape `BadShapeRef`, a box invalid for its role `BadShape`) and its full-faces byte (0 or 1, else `BadOption`). The shape table's bound is no longer ten shapes per id plus two: it is computed from what the types declared (two per set, eight per corner state, 32 per connected state, two per id for the flags' sets, plus the empty and full shapes), so a pack of many fence geometries is not refused by its own server. Golden `game_content`'s `snapshot__tests__the_preimage_layout_is_pinned.snap` (every type two bytes longer), pending the owner's review.
- Mixed slab cells (step M4, ADR 0036 amendment of 2026-12-18; folded into this unreleased version): `Edit` variant appended, 2 `BreakPart { block: BlockPos, face: Face, hit: [u8; 3] (raw bytes, 1/256 of the cell per axis) }`: break the part of a cell holding two slabs that the hit lands on (`game_sim::part_at`); a plain `Break` of such a cell is refused. `WorldToClient::ChunkData` ends with `parts: Option<ChunkPayload>` (the chunk's second layer when it holds mixed cells, bounded as the blocks: `MAX_CHUNK_PAYLOAD_LEN`). `WorldToClient` variant appended, 7 `CellChanged { pos, first: BlockId, second: BlockId, revision }`, sent instead of `BlockChanged` when the cell written holds two parts. `EditResult::Rejected` ends with `actual_second: BlockId` (the second part there, air for a single block). Clients check every received pair against the registry (`BlockRegistry::is_normal_cell`): an unknown id ends the connection, a pair that makes no cell is dropped. `MAX_EDIT_WORLD_SIZE` grows from 25 to 28 bytes. Nothing makes a mixed cell before the saves carry them (step M5). Goldens `edit_messages__golden_wire_format.snap` and `world_to_client__golden_wire_format.snap` updated, pending the owner's review.
- Sneaking placement (step M1, ADR 0036 amendment of 2026-12-18; folded into this unreleased version): `PlaceAim` ends with `sneak: bool` (one byte): a slab clicked on a side while sneaking is placed vertical against it. `MAX_INTENT_SIZE` grows by one byte. Golden updated, pending the owner's review.
- Corner variants (step B3-6a, ADR 0034; folded into this unreleased version): each block type ends with its corner variants, none or one entry per state (`CornerCount` otherwise; at most one per id over all types, `TooMany`), each the collision and selection shape indexes of its four corners (`Corner::ALL`: outer left, outer right, inner left, inner right; a missing shape `BadShapeRef`, a box invalid for its role `BadShape`). The shape table's bound becomes ten shapes per id plus two. Golden updated, pending the owner's review.
- Placement meaning (step B3-2b, ADR 0035; no byte changes, folded into this unreleased version): `Edit::Place`'s `against` is the **aimed cell** (the cell whose selection shape the ray hit), never rewritten by the client; where the block goes is decided by `game_sim::resolve_place` from the world (the aimed cell when the block replaces it or completes a slab, else the neighbour across `face`), so `Edit::cell()` is gone (`game_sim::edit_cell` instead) and an `EditAck` refusal names that destination once the server's checks decided it (after the reach and the shared resolver), else the aimed cell (a refusal before the reach never describes the world beyond it). The aim's `hit` must lie on `face` of the aimed block's selection (within 4/256 of a block), else the placement is refused as a changed target. `PlaceAim::at_face_centre(face)` builds the aim of a click on a full block's face centre (tools, bots, tests).
- Registry snapshot, content version 2 (step B1-5, ADR 0033): the preimage (`game_content::encode_preimage`, the `RegistrySnapshot` payload and the content hash's input) appends, after the blocks, the block types (`Vec<(name: String, properties: Vec<(name: String, values: Vec<String>)>, default: Vec<u16>)>`, aliases never included) and the state of each id (`Vec<Option<(type: u16, state index: u16)>>`, one per id, `None` for a placeholder; empty for an untyped registry). `CONTENT_HASH_VERSION` 2 (its first byte). The client decodes it by hand with a bound on every list before it is allocated (types at most one per id, at most 16 properties and 64 values each, the values of all types together at most one per id), then `BlockRegistry::with_states` and the canonical re-encoding; a refused list is `SnapshotError::TooMany`. A property now has at least two values (content rule), which makes that bound hold. No message, channel or registration change.
- Block flag bit 6 `REPLACEABLE` (bit 5 stays reserved for `LIQUID`, ADR 0017) (step B1-6b: the `replaceable` component, per state) joins `BlockFlags::KNOWN`, so a client of v13 would refuse a snapshot that has it; `PLACEABLE` is now set on each block's default state only (a placement names the default state, ADR 0033).
- Placement by inputs (step B1-7, ADR 0033 decision 5): `Edit::Place` gains a trailing field `aim: PlaceAim { hit: [u8; 3] (raw bytes, 1/256 block per axis), yaw: u16 (varint, `MoveInput::yaw`'s units), pitch: i16 (zigzag varint, 16,384 = straight up) }`; `block` now names the block's default state and the server writes the state `game_sim::placement_state` computes from the face and the aim (the client predicts it with the same function), into an air or `REPLACEABLE` cell. Every value of the aim is valid (the player's choice). The largest `EditRequest` grows from 26 to 35 bytes. Golden `tests/snapshots/edit_messages__golden_wire_format.snap` (the unaimed place one 5 bytes longer, a new aimed place), pending the owner's review.
- Block types in the snapshot (step B1-10): each type also carries its support (one raw byte: 0 none, 1 below; another value refused, `SnapshotError::UnknownSupport`) and its connection group (`Option<String>`, a `namespace:name` text within the name bound; a tag other than 0 or 1 refused, `BadOption`). `try_edit` refuses a block that needs a support below where the block below is not `SOLID` (`EditError::NoSupport`, the usual refusal). Golden `snapshot__tests__the_preimage_layout_is_pinned.snap` (the typed lamp now stands on a block and has a group), pending the owner's review.
- Block shapes in the snapshot (step B3-1a, ADR 0034): each block type also carries the declared shape set of each of its states (`Vec<u16>`, empty when it declares none), and the preimage ends with the registry's shape tables: shapes (each a list of at most 8 boxes, six raw bytes per box: `min` then `max` in sixteenths), footprints (16 `u16` rows each) and sets (collision and selection shape indexes, six face supports: 0 none, 1 full, 2 + a footprint index, then the occlusion byte). The client's decoder bounds every list before allocating it (a type's declared sets none or one per state, all types' together at most one per id: `ShapeSetCount`, `TooMany`) and refuses a missing entry (`BadShapeRef`) or a box invalid for its role (`BadShape`). A face support is kept in one form: a full footprint is written as full, an empty one as none. Golden `snapshot__tests__the_preimage_layout_is_pinned.snap` (both registries gain their tables; the typed lamp declares a lower half and a footprint), pending the owner's review.
- `PROTOCOL_VERSION` 14: the LAN token request's and announcement's version byte becomes `0e` (`tests/lan_golden.rs`).
- Golden: `game_content`'s `snapshot__tests__the_preimage_layout_is_pinned.snap` (the untyped layout two bytes longer, and a typed registry's), pending the owner's review.

## v13 — 2026-12-13

- Noclip (step D5-8a, ADR 0031 "Noclip and spectator", amending ADR 0026): `MoveInput` gains a trailing `modes: u8` (one raw byte; bit 0 = `MoveInput::NOCLIP`, `ALL_MODES` = `0b1`, the seven other bits spare and ignored by the simulation), so an input is at most 6 bytes; `game_sim::MoveAbilities` gains a trailing `noclip: bool` (one byte: may noclip, set by the server only); `game_sim::MoveState` gains a trailing `prev_modes: u8` (one raw byte: the modes in effect on the previous tick, `NOCLIP` only if honoured). Each is a field appended at the end of a postcard struct: no registration order change, no new message or channel.
- The simulation honours `NOCLIP` only while flying and with `MoveAbilities::noclip`, and clears it otherwise before anything reads it (a client setting it without the grant moves exactly as before, proptest `the_noclip_bit_without_its_ability_or_flight_changes_nothing`).
- Command names (step D5-10, ADR 0031 "completion, first phase", the ADR's `CapabilitiesChanged`): `WorldToClient` variant appended, 6 `CommandNames { first: bool, names: at most MAX_COMMAND_NAMES_PER_PART = 32 texts of at most MAX_COMMAND_NAME_BYTES = 32 bytes }` on the existing `WorldChannel` (reliable, ordered): the commands the player may run, sent at spawn and whenever its rights change what it may run, in parts (`first` starts a new list, the following parts append); bounds checked at decode; the fullest part is 1,059 bytes. Golden: `tests/command_golden.rs`.
- `PROTOCOL_VERSION` 13: the LAN token request's and announcement's version byte becomes `0d` (`tests/lan_golden.rs`).
- Goldens: `tests/snapshots/move_input__golden_wire_format.snap` (two `modes` cases, every line one byte longer) and `game_net`'s `wire_format__golden_component_bytes.snap` (`MoveState`, `MoveAbilities`, `MoveAction` one byte longer, a v13 case each), pending the owner's review.

## v12 — 2026-12-13

- Commands (step D5-3, ADR 0031): `ClientIntent` variant appended, 3 `Command { request_id: u32 (varint), line: CommandLine }` on the existing `IntentChannel`; `WorldToClient` variant appended, 5 `CommandReply { request_id: u32 (varint), outcome: CommandOutcome }` on the existing `WorldChannel`. No new channel nor registration: the `game_net` goldens are unchanged. The line is the raw text the player typed without its `/`, at most `MAX_COMMAND_LINE_BYTES` = 512 bytes of UTF-8 (varint length then bytes), refused at decode past it before any copy. `CommandOutcome { Done(ReplyText), Failed { failure: CommandFailure, start: u16, end: u16 } }` (the byte span of the failing part of the line); `ReplyText { key: text of at most 64 bytes, args: at most 8 texts of at most 96 bytes }` (a message key and its arguments, translated by key later); `CommandFailure { Empty, TooLong { max: u16 }, TooManyTokens, UnterminatedQuote, UnknownCommand, MissingArgument(text of at most 32 bytes), UnexpectedArgument, NotAnInteger, OutOfRange { min: i64, max: i64 } (zigzag varints), NotAChoice, Refused(ReplyText), RateLimited }`, appended at the end only. Every bound is checked at decode (`BoundedText`, `BoundedList`). The largest command and reply stay under 1,200 bytes.
- `ClientIntent` is no longer `Copy` (it carries a text); nothing on the wire changes for its other variants.
- `PROTOCOL_VERSION` 12: the LAN token request's and announcement's version byte becomes `0c` (`tests/lan_golden.rs`).
- Golden: `tests/command_golden.rs` (exact bytes, watched by `cargo xtask protocol-check`); tests `tests/command_messages.rs` (round trips, any bytes, bounds at decode, cutting, largest sizes).

## v11 — 2026-12-12

- New datagram outside lightyear: the LAN discovery announcement (step LAN-3, ADR 0018 amendment of 2026-12-12). A host whose world is open to LAN multicasts `LanAnnouncement { magic: [u8; 4] = "VXAN", protocol_version: u32 (varint), port: u16 (varint), name: String (varint length, UTF-8) }` to `DISCOVERY_GROUP` 239.255.86.79, `DISCOVERY_PORT` 45860, TTL 1; one datagram per announcement, at most `MAX_ANNOUNCEMENT_LEN` = 160 bytes. `magic` and `protocol_version` stay the first two fields in every version: `decode_announcement` reads them alone first, and another version is `LanWireError::OtherVersion(v)` whatever follows. Refused at decode: a wrong magic, trailing bytes, port 0, a name past `MAX_ANNOUNCED_NAME_CHARS` = 32 characters, blank, or with a control or invisible formatting character (`is_hidden`, `world_store`'s rule). Never the access code.
- `PROTOCOL_VERSION` 11: the token request's version byte becomes `0b`.
- `LanWireError`: `WrongMagic`'s text no longer names the token request; `OtherVersion(u32)` appended (an error type, not on the wire).
- `MAX_TOKEN_LIFETIME_SECS` = 300 (a constant, not on the wire): the host's ceiling for a token's life, which guests now check.
- Golden: `tests/lan_golden.rs` (the announcement's bytes, the request's new version byte); tests `tests/lan_discovery.rs`. No lightyear channel or registration change.

## v10 — 2026-12-12

- New exchange outside lightyear: the LAN token request (step LAN-2, ADR 0018 amendment of 2026-12-12, `reports/First game menu M0.md`). Over a TCP connection to the host's LAN address and the game's UDP port number, one frame each way, each a big-endian `u16` length then postcard bytes: `TokenRequest { magic: [u8; 4] = "VXLN", protocol_version: u32 (varint), access_code: u32 (varint, 0 to 999,999), device: DeviceId([u8; 16]) }` (at most 30 bytes, frames past `MAX_REQUEST_LEN` = 64 refused before reading), and `TokenReply { Token(ConnectTokenBytes), Refused(TokenRefusal) }` with `ConnectTokenBytes` exactly 2,048 bytes (varint length, then the netcode connect token, refused at decode for any other length) and `TokenRefusal { WrongCode, TooManyAttempts, OtherVersion, Full, InvalidDevice }` (frames past `MAX_REPLY_LEN` = 2,056 refused). Decoding refuses trailing bytes and a wrong magic.
- The connect token's 256 bytes of user data name the guest's device: `VXDEV001`, the 16-byte `DeviceId`, then zeros (`device_user_data`); the integrated server resolves the `lan_device` identity from it (`TokenUserData` on the link, never a message; INV-28). Any other layout names no device.
- `PROTOCOL_VERSION` 10: a guest of another version is refused with `OtherVersion` before any token is minted.
- `RefusalReason`: variant appended at the end, 4 `NoIdentity` (`PreGameToClient::Refused`, `02 04`): the server has no identity for the link (a LAN guest whose token names no device); the client disconnects itself as for the other refusals.
- A request with an access code past 999,999 is refused at decode (`LanWireError::CodeOutOfRange`); `TokenRequest`'s `Debug` never shows the code.
- Golden: the exact bytes pinned in `tests/lan_golden.rs` (a file of its own, watched by `cargo xtask protocol-check` like the snapshot folders, reviewed in the diff; not an insta snapshot), `NoIdentity`'s bytes included; round trip, size, hostile input and user data tests in `tests/lan_tokens.rs`. No lightyear channel or registration changes: the `game_net` goldens are unchanged.

## v9 — 2026-12-12

- New channel `game_net::PreGameChannel` (`OrderedReliable`, bidirectional, `rtt_resend_min_delay` of 100 ms: lightyear 0.31.0 never resends a reliable message while its resend delay is zero, which it is before the first RTT estimate), registered **last** (channel 8), then two messages: `PreGameToClient` (message 7, server to client) and `PreGameToServer` (message 8, client to server). No existing id moves.
- `PreGameToClient { Announce { content_hash }, Snapshot(RegistrySnapshot), Refused(RefusalReason) }` and `PreGameToServer { RequestSnapshot, Ready { content_hash } }`; `WireContentHash([u8; 32])` (32 raw bytes, BLAKE3); `RefusalReason { Timeout, Violation, Stopping, HashMismatch }`. `RegistrySnapshot { decompressed_len: u32, payload: SnapshotPayload }`: varint length then the raw bytes, refused at decode past `MAX_SNAPSHOT_COMPRESSED_LEN` (4 MiB) before any copy. The payload is zstd over the content preimage (the `CONTENT_HASH_VERSION` byte, then the canonical postcard of the block list: a varint count, then per block in id order its name (varint length and bytes), flags byte and three map colour bytes), checked by `game_content::verify_snapshot` against the announced hash; `decompressed_len` past `MAX_SNAPSHOT_LEN` (4 MiB) is refused before decompressing. Both caps are `game_voxel` constants re-exported here. The client's messages are at most 33 bytes.
- Semantics (from branch N8-3 on): the server creates the player and streams chunks only after `Ready`; `ClientIntent`s before `Ready` are dropped and counted. In this branch nothing sends them yet. ADR 0012, amendment of 2026-12-12 (reports/Registry sync N8.md, branch N8-2).
- The preimage is a wire format too: its golden (`crates/game_content/src/snapshot/snapshots/`) and sources (`content_hash.rs`, `snapshot.rs`, `game_voxel`'s `registry.rs`) are now watched by `cargo xtask protocol-check`.
- Goldens: new `tests/snapshots/pre_game__golden_wire_format.snap`, new `game_content` `snapshot__tests__the_preimage_layout_is_pinned.snap`, `game_net` `wire_format__golden_registration_order.snap` (channel 8 and messages 7 and 8 appended). Pending human review.

## v8 — 2026-12-10

- `ChunkPayload::Encoded`: same layout (varint length, then the bytes), new content. The bytes are now `ChunkStorage::encode_compressed`, zstd level 1 over the `encode` bytes, decoded by `ChunkStorage::decode_compressed` (decompression bounded to `MAX_ENCODED_CHUNK_LEN`, 65 538 bytes, then the usual validation). `MAX_CHUNK_PAYLOAD_LEN` grows from 65 538 to 65 825 bytes, zstd's worst case for the largest encoded chunk; the length varint stays 3 bytes at most. `Uniform` is unchanged (never compressed).
- Why: generated surface chunks shrink from 8 344 to 430 bytes on average (ratio 19.4; lz4 gave 9.7). Measured by `cargo bench -p game_worldgen --bench chunk_codec`; ADR 0005, note of 2026-12-10. Chunk streaming was spending most of its time in fragmenting, encrypting and reassembling packets of uncompressed chunks.
- No new channel, registration or variant; goldens unchanged (the protocol golden's `Encoded` payload is opaque bytes, not a real compressed chunk).

## v7 — 2026-12-10

- `ClientIntent`: variant appended at the end, 2 `SetViewDistance { chunks: u8 }` (one raw byte: 2 bytes encoded). The client's requested view distance, the horizontal radius in chunks of the world streamed around its player. A request, never trusted: every byte decodes; the server clamps it to `VIEW_DISTANCE_MIN..=VIEW_DISTANCE_MAX` (2 to 32, new constants of `game_protocol`, counted when out of range), caps it at its streaming radius (dedicated: `streaming_radius`; integrated: the code ceiling 32 unless `streaming_radius` is set explicitly), applies at most one change per `view_distance_cooldown_ticks` (new server setting, default 15) per link, a later request replacing the pending one (counted). It names a radius around the server-validated position, never a chunk (INV-18 holds).
- `WorldToClient`: variant appended at the end, 4 `ViewDistance { chunks: u8 }` (2 bytes encoded): the radius the server now streams to this client, sent once per applied request after the `ChunkUnload`s a shrink causes. The client fits its fog to it (and to its own request until it arrives).
- No new channel nor registration: both ride `IntentChannel` and `WorldChannel`, already registered; the `game_net` goldens are unchanged.
- Semantics: ADR 0014, amendment of 2026-12-10 (view distance); the cylinder radius becomes per link, the half-height stays the server's.
- Golden: `tests/snapshots/edit_messages__golden_wire_format.snap` (two `SetViewDistance` lines, `02 0c` and `02 ff`, and one `ViewDistance` line, `04 08`, added). Pending human review.

## v6 — 2026-12-09

- `MoveInput`: field appended at the end, `fly_speed: i8`, the requested fly speed **level** relative to the base fly speed (0 = base, the `Default`; each step ≈ ×√2). One raw byte (postcard `i8`, two's complement): at most 5 bytes encoded instead of 4. Every value is valid: the simulation reads it only while flying, clamps it to its table (`game_sim::FLY_SPEED_MIN..=FLY_SPEED_MAX`, -4 to 6, ×0.25 to ×8) and caps it at the server-granted maximum. ADR 0026, amendment of 2026-12-09.
- `game_sim::MoveAbilities` (replicated, predicted): field appended at the end, `max_fly_speed: i8` (one raw byte, 2 bytes encoded in all), the fastest level the server grants (dedicated server: `max_fly_speed` in `server.ron`, default 2; integrated server host: 6). Registration order unchanged.
- Goldens: `tests/snapshots/move_input__golden_wire_format.snap` (every line gains the `fly_speed` byte and column, four level cases added), `game_net` `wire_format__golden_component_bytes.snap` (`MoveAbilities` lines gain a byte, two cases added; `MoveAction` lines gain a byte, one level case added). `wire_format__golden_registration_order.snap` unchanged. Pending human review.

## v5 — 2026-12-09

- `MoveInput.buttons`: bit 7 gets a meaning, `MoveInput::FLY` ("wants to fly", a held mode the client toggles locally); `ALL_BUTTONS` is now `0xFF`. Bytes unchanged (still at most 4), semantics changed: the simulation flies only if the player's `MoveAbilities.fly` allows it and otherwise clears the bit before use. While flying, `JUMP` moves up and `SNEAK` moves down instead of crouching; `SPRINT` speeds up the horizontal flight. ADR 0026.
- `game_net`: new replicated and predicted component `game_sim::MoveAbilities { fly: bool }` (postcard: one byte), registered **last** (component 3, after the `ClientIntent` registration): no existing id moves. Set by the server only (at player spawn, from `FlightPolicy`).
- `MoveState` bytes unchanged: `MoveState::flying()` reads `FLY` from `prev_buttons`, which keeps it only when it was allowed.
- Goldens: `tests/snapshots/move_input__golden_wire_format.snap` (one `FLY` case added), `game_net` `wire_format__golden_component_bytes.snap` (`MoveAbilities` and a `FLY` input added) and `wire_format__golden_registration_order.snap` (`MoveAbilities` appended). Pending human review (`.snap.new` files).

## v4 — 2026-12-08

- `ClientIntent`: variant appended at the end, 1 `ChunkAck { count: u16 }` (varint, at most 4 bytes encoded). Cumulative flow control of the server's in-flight chunk window over the ordered `World` channel: "I received `count` more `ChunkData`". Names no chunk (INV-18); the server frees at most the chunks in flight, counts the excess and caps the acks read per frame.
- No new channel nor registration: `ChunkAck` travels on `IntentChannel`, already registered (v3); the `game_net` registration golden is unchanged.
- Semantics unchanged from ADR 0014 (step S2): the server now sends only the interest cylinder, nearest first, within the window, and `ChunkUnload` past the hysteresis; `BlockChanged` only to clients holding the chunk; `EditResult::Rejected.actual` is also air when the editor was not sent the chunk.
- Golden: `tests/snapshots/edit_messages__golden_wire_format.snap` (two `ChunkAck` lines added). Pending human review.

## v3 — 2026-12-08

- New root enum `ClientIntent` (client to server, reliable ordered intent channel): variant 0 `EditRequest { seq: u32, edit: Edit }`. At most 26 bytes.
- `Edit` (now defined in `game_protocol`, reused as is by `game_sim::try_edit`): variant 0 `Break { block: BlockPos }`, variant 1 `Place { against: BlockPos, face: Face, block: BlockId }`.
- `WorldToClient`: variants appended at the end, 2 `BlockChanged { pos: BlockPos, block: BlockId, revision: ChunkRevision }`, 3 `EditAck { seq: u32, result: EditResult }`. At most 25 bytes.
- `EditResult`: variant 0 `Accepted`, variant 1 `Rejected { pos: BlockPos, actual: BlockId }` (the server's actual block, air if it has none).
- `game_net`: channel `IntentChannel` (`OrderedReliable`, client to server, priority 1.0) and message `ClientIntent` registered **after** the input (channel 7, message 6): no existing identifier moves. `ChunkData` now carries the chunk's current revision (0 while it is unmodified).
- Goldens: `tests/snapshots/edit_messages__golden_wire_format.snap` (new), `game_net` `wire_format__golden_registration_order.snap` (modified). Pending human review.
- Semantics: ADR 0014 (edits acknowledged by `seq`, revision per chunk, single `World` channel) and ADR 0003 amended (intent channel).

## v2 — 2026-12-07

- Added the root enum `WorldToClient` (server to client, future reliable ordered `World` channel): variant 0 `ChunkData { pos: ChunkPos, revision: ChunkRevision, payload: ChunkPayload }`, variant 1 `ChunkUnload { pos: ChunkPos }` (idempotent).
- `ChunkPayload`: variant 0 `Uniform(BlockId)` (varint `u16`), variant 1 `Encoded(EncodedChunk)` = varint length + raw bytes of `ChunkStorage::encode` (`CHUNK_FORMAT_VERSION` 1, uncompressed), at most `MAX_CHUNK_PAYLOAD_LEN` = 65 538 bytes, refused at decoding before allocation beyond that.
- `game_voxel` types now serialisable: `ChunkPos`/`BlockPos`/`SubBlockPos` (3 × `i32` zigzag varint, order x, y, z), `BlockId` (`u16` varint), `ChunkRevision` (`u32` varint), `Face` (variant index, order NegX, PosX, NegY, PosY, NegZ, PosZ).
- Step N3 (`game_net`, no increment: no network build existed before): first lightyear 0.31.0 registration, in this order: channel `WorldChannel` (`OrderedReliable`, server to client, priority 0.5), message `WorldToClient`, replicated and predicted components `SimPos`, `SimVel`, `MoveState` (serde from `game_sim`), input `MoveAction` (= the bytes of `MoveInput`, `serde(transparent)`) through `InputPlugin`. netcode `protocol_id` = `0x564F584D << 32 | PROTOCOL_VERSION`. From now on, changing these components or this order is a format change (increment).
- `game_net` goldens (`tests/wire_format.rs`) added afterwards, without increment: they freeze v2 as is.
- Semantics: report "Network server and procedural generation"; ADR 0014 (server-pushed streaming) and ADR 0003 amended; serde on `game_voxel`: ADR 0004.

## v1 — 2026-12-07

- Added `MoveInput { yaw: u16, buttons: u8 }`: the movement input of one tick (client to server). `yaw` covers a full turn on 16 bits; `buttons`: bit 0 forward, 1 back, 2 left, 3 right, 4 jump (held), 5 sprint, 6 crouch, bit 7 unused. Every combination is valid; at most 4 bytes encoded. Not registered in `game_net` yet. Semantics: ADR 0008; integers without floats: ADR 0007.

## v0 — 2026-12-07

- Initial version (no message defined).
