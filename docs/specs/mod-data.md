# Mod data, and the way to mods that add whole systems

Plan, written 2026-12-27. Steps 1a (data on item stacks), 1b (stacks inside a stack) and 1c (data on blocks) are written; the rest is not.

The owner's goal (2026-12-27): the freer scripting is the better; someone must be able to remake
Applied Energistics, Botania or Create in this game. None of the three is possible today. Mods
stay server-side: whatever a mod shows that no pack file can say, the engine has to offer.

## The steps

The engine gives mechanisms, set by pack files; Luau decides the rules. A mod that walked its own
cables at every tick would not hold with 100 players (ADR 0029).

| Step | What | Needed by |
|---|---|---|
| 1 | Data on item stacks and on blocks (this file) | all three |
| 2 | A mod is told of all that happens to its blocks: placed, gone, moved, a neighbour changed (below) | all three |
| 3 | Networks of connected blocks, and calls from one mod to another | cables, pipes, shafts, add-ons |
| 4 | Recipes and crafting ([`items-in-the-world.md`](items-in-the-world.md), L3 and L4) | autocrafting, processing machines |
| 5 | Items in the world: dropped, carried by belts ([`items-in-the-world.md`](items-in-the-world.md), L1 and L2) | altars, belts |
| 6 | Entities: projectiles, then creatures | bursts, mobs |
| 7 | Structures that move | contraptions |

Screens that list and search thousands of entries come with step 4.

## Step 1: what a mod writes

```lua
items.data(player, slot) -> Value?
items.set_data(player, slot, value)                 -- nil takes it away
containers.data(at, slot) -> Value?
containers.set_data(at, slot, value)
blocks.data(at) -> Value?
blocks.set_data(at, value)
items.give(player, item, count, data?)              -- and containers.give
items.take_slot(player, slot, count)                -- and containers.take_slot
```

A block holds data only if its file says so: `components: [keeps_data]`. Any item stack may.

`Value` is what `storage` keeps: numbers, strings, booleans, tables of them. A write is asked like
any change (`items.give`): what cannot be made is told by `server.on_refused`, not answered.

## Decided, and why

- **Each mod has its own compartment** in a stack or a block. It reads and writes that one alone,
  so no mod breaks another's by mistake. Sharing goes through step 3's calls between mods.
- **Data is of each item, not of the stack.** Splitting copies it to both halves. A thing whose data
  is an amount (a tank, a mana tablet) therefore declares `max: 1`; the script API's docs say so.
  Items kept inside an item are another thing (below).
- **What destroys by name only takes stacks without data**: `items.take`, `containers.take`, and
  paying for a block from another slot than the one in hand. `count` counts the same stacks, so
  what is counted can be taken. A stack with data is destroyed by naming its slot.
- **What moves never looks at data**: drag, swap, quick move, sort, `deposit`, `withdraw`.
- **A block's data follows its item.** The engine does it alone, as part of what a block gives
  (ADR 0092): no mod has to copy it, and none can double it. A mod that wants a block to keep
  nothing gives it `drops` without the block itself.

## A call that writes data is one transaction

Without this a disk is duplicated: two players take from it in the same tick, both handlers read
it full. Or the data is emptied and the gift then fails for want of room.

- A handler call that writes data has **all** its commands applied at once, right after it
  returns and before the next call runs. Those about items are worked out on copies, in the order
  asked, and made together: all of them, or none. They come before the rest of what the handler
  asked, which is dropped with them.
- Within the call, a read sees what the call wrote. The next call sees the truth.
- Dropped for one part, the mod is told (`server.on_refused`, naming that part).
- `blocks.set` then `blocks.set_data` on the same cell works: the order is kept.
- A call that writes no data behaves as today.
- A "before" hook (`on_using`, `on_putting`...) writes no data: what it read may change before
  the write is made. When it asks to, nothing it asked is made, its refusal apart.
- `storage` and timers are not part of a call's transaction: a mod that moves something from a
  stack into `storage` undoes it in `server.on_refused`.

## Item stacks: every case

- Two stacks merge only when name and compartments are equal byte for byte (and wear, as today).
  Every place that compares names today compares this: drag, merge, quick move, sort, `give`,
  `/give`, what a consumed item leaves.
- Equal tables must write equal bytes: the guest sorts a table's keys (numbers, then strings).
  The format does not change; what was saved before still reads.
- `set_data` on an empty slot, or a slot past the inventory: refused.
- Where items are free (cheats), a hand holds no stack: `data` is nil, `set_data` is refused.
- A tool that wears keeps its data; destroyed at its last use, the data goes with it.
- A consumed item: its data goes with the one consumed; the rest of the stack keeps it.
- `/give` and `give` without data make plain stacks.
- Death and leaving change nothing: the inventory is kept, so is its data.
- An item type the content lost is kept with its data. A mod removed: its compartment is kept,
  read by nobody, and still keeps the stack apart from plain ones.
- `items.slot` does not carry the data, which may be large.

## Blocks: every case

- `keeps_data` is refused at load where `container` is (`falls`, `fluid`, `multi_cell`, `half`,
  `half_cell`, `branching`, `collapse`, `replaceable`, `requires_support`, `floodable`, a `push`
  other than `stays`): a block that moves or shares its cell keeps none. Moving data comes with
  step 7.
- The data belongs to the block type in the cell. A change of state keeps it; **any** change of
  type removes it, whatever made it (a player, a script, a rule, time). A machine with an
  `on` look is one type with a state, not two types.
- Removed, it is removed in the same tick's batch as the block's change. A new block of the same
  type starts with none.
- A cell whose chunk is not loaded: `blocks.data` is nil (and so is `blocks.get`), `set_data` is
  refused. Data comes with its chunk, so nothing waits and no "loaded" event is needed.
- A block without `keeps_data`, air included: `set_data` is refused. A block that loses
  `keeps_data` in an update keeps what it had until it goes.
- A chunk never saved is saved with the first data put on one of its blocks: a generated chunk is
  given none back.
- A `blocks.set` made before a refused write stays when another one is what failed: a block
  placed is not taken back.
- Placed from the stack in hand that has data, a `keeps_data` block gets that data; from another
  slot, only plain stacks pay. Placed free, it starts empty. A block that does not keep data is
  never paid with a stack that has some, and a stack that holds stacks is never placed.
- A placement that would put a block or a chunk past its bound of bytes is refused.
- A block that goes gives its data to one item of itself among what it gives, however it goes.
  When it gives no item of itself (another table, the wrong tool, blocks that are free, turned
  into another by a rule that gives nothing), the data is gone with it.
- Items of one block with equal data merge, on the ground as in an inventory; with unequal data
  they stay apart.
- A block and its data taken away and put back in one tick: each change in the order made, so
  the data is on one item or on the block, never both.
- The hand that pays is the one the server holds when it makes the placement: a client that
  changes slot right after placing may see the new slot's stack pay, with its data.

## A stack that holds stacks (a disk, a backpack)

Items kept inside an item are not data: a script writing `{ "ns:item" = 500 }` could forge or
double them, and could not keep what another mod wrote on them. The engine holds them, as a chest
does: each is a real stack of the world, owned by the stack that holds it.

The item's file says what it holds: `holds: (slots: 63, per_slot: 4096)`. A mod moves stacks in
and out, never writes them:

```lua
items.inside(player, slot) -> {InnerStack}                 -- with their slot; containers too
items.put_inside(player, slot, from_slot, count)           -- from the player into it
items.take_inside(player, slot, inner_slot, count)         -- from it to the player
containers.put_inside(at, slot, from_slot, count)          -- between two slots of one container
containers.take_inside(at, slot, inner_slot, count)
```

- They are moves: the same operations as between two slots, in the tick's transaction, so nothing
  is made or lost. A stack keeps its data, its wear and its own id inside.
- A holder stacks to 1. A stack inside may pass its item's usual stack, up to `per_slot` (65535 at
  most), and comes out in stacks of the usual size. An item that stacks to 1 stays alone.
- A holder that is not empty goes in no other holder, so nothing holds itself.
- The type may say what goes in (`accepts`, `rejects`), a put of anything else being refused, and that what its player
  picks up goes in first (`collects`): C5 of [`item-components.md`](item-components.md).
- A holder that is not empty is destroyed by nothing: `take`, placing, consuming and wear leave it.
- A holder may also be a stack lying on the ground (items in the world, roadmap I5):
  the server finds where a holder is as a player, a container or a chunk, and what changes inside
  it is unconfirmed there.
- It follows the disk everywhere: inventory, chest, restart. Its inside is read with what holds
  the disk (the player, the container), so a script reads it at once.
- Bounds: `slots` of one holder (1024 at most), and the stacks inside all the holders of one
  inventory or container together (`server.ron`); past it a put is refused.
- The item type losing `holds` in an update keeps its stacks, unreachable until it says so again.
- A screen shows them as it shows any item (`screens.set_item`), a page at a time; searching
  among thousands comes with step 4's screens.
- Saved as `item.owner_kind` 2, `owner_id` the holder's id: no column, and a migration so that an
  older build refuses the world, as for containers.

## Bounds (INV-30)

`server.ron`, each under a ceiling in code: bytes of one stack's compartments together (16 KiB),
of one cell's (32 KiB), of one chunk's cells (256 KiB), bytes a pack may write in a tick (as
`storage`). Past one, the write is refused and nothing changes. A screen of 36 full stacks is
never sent to the client with its data. Nothing walks the world.

## Saved

- A new migration: `item.data BLOB`, and a table `cell_data(chunk, local, data BLOB)`. An older
  build then refuses the world.
- A stack's data changes through `inventory::ItemSystem` alone, as a new `ItemOp::SetData`
  journaled in the tick's batch (INV-24); `item_events` notes the change without the bytes.
  `Split` copies the data.
- Block data rides the same batch as the chunk's edits. A chunk is not unloaded while a write of
  its data is unconfirmed. A block that time turned into another while its chunk was away loses its
  data when the chunk comes back. A row that cannot be read leaves the block without data, logs it, and
  is not written over before the mod writes.

## What the player sees (1e)

The client is never sent the data. A mod chooses what shows on a stack's tooltip:

```lua
items.set_label(player, slot, { "A line", { "ns.label.stored", 12, 1000 } }, 0.5)
containers.set_label(at, slot, lines, bar)
blocks.set_label(at, lines, bar)                 -- what the block's item will show
items.give(player, item, count, data, lines, bar)
items.set_label(player, slot, nil)               -- takes it away
```

- Up to 4 lines under the item's name. A line is a text or a key of the language files (64
  bytes), with up to 4 values (32 bytes each) that stand for `{0}`, `{1}`... A player reads the
  text of their own language.
- A bar from 0 to 1.
- One label a pack on a stack, kept in the stack's data under a name no script reads as data
  (`~pack`). Two packs' lines follow one another in the order of their names, 4 in all, and the
  first bar shows.
- It is data: stacks whose labels differ do not stack, it goes with the stack everywhere the data
  goes (containers, the ground, a placed block and back), it is saved with it, and it counts in
  `stack_data_bytes`, `block_data_bytes` and the writes of a tick. A handler that decides an action
  writes none.
- A stack with a label alone has data: `items.take` leaves it, and it places from the hand only.
- On the wire a stack has a `mark`, 0 without data, the same for the same data; the label of a
  mark is sent before the slots that show it. The client neither merges nor spreads across marks.
  Two different data may share a mark (one chance in four billion): their tooltips are then the
  same until they move, and the server alone decides what stacks.

The tooltip is the one that showed the item's name (`screens/tip.rs`), its look the slot's in the
screen's `.ron` (`SlotLook`, `tip_*`): text size and colours, padding, the bar's colours and size,
where it is (above the slot, at an offset from it, or following the pointer: `tip_follows`) and how
long the pointer waits for it (`tip_delay`, milliseconds). It stays inside the window, over every
screen, and there is none while a stack is picked up, nor once its slot is gone. The recipe book
and what a grid makes show their name only. The hotbar in play has none: the cursor is held.

## Order of work

1. **1a** data on stacks: persistence, merge rules, API, the transaction.
2. **1b** stacks inside a stack.
3. **1c** data on blocks.
4. **1d** from a block to an item and back (placing from the stack in hand).
5. **1e** labels and bars.

Each builds and is tested alone. 1a changes what a tick commits: its kill tests are extended
(`persistence-change`), and the `reviewer` pass is run before it is merged.

## Tests

Conservation over random sequences of slot actions, script gives and takes with data (no stack
gains or loses data, none is created), stacks inside holders included; a holder never destroyed or
put in another while full; two handlers taking from one disk in one tick; a gift with
no room drops the data write; split and merge of equal and unequal data; equal tables built in two
orders merge; each bound; a block's data gone with each way a block changes; unload and reload;
a world saved before the migration still opens.

## Not in step 1

Data on entities and players (players have `storage`). Reading another mod's compartment. Data on
blocks that move. `blocks.on_broken` telling what the broken block kept. Naming items.

## Step 2: what a mod hears of its blocks

A block is a mod's when its type names one of the mod's scripts (`script(id: ..)`). That script
alone hears:

```lua
blocks.on_changed(function(e) ... end)          -- e.at, e.was, e.block
blocks.on_neighbor_changed(function(e) ... end) -- e.at, e.block, e.beside, e.there
```

`on_changed` is for its own cell: placed, gone, or in another state. `on_neighbor_changed` is for
a cell against one of its six faces. Both run the tick after the change, once it is settled.

### Every case

| What happens | Heard |
|---|---|
| A player places, breaks or uses it | yes, after `on_placed`, `on_broken`, `on_used` |
| It breaks for want of a support, or collapses | yes |
| It falls, or a piston moves it | yes: gone from one cell, come to another (it keeps nothing, so nothing ties the two) |
| A fluid washes it away or forms one | yes |
| A rule, a timer, growth, a press that reverts, a signal's strength: another state or block | yes |
| Only the fluid in the cell changes | no |
| Another script's `blocks.set`, or its own | yes, but for one asked while hearing a change |
| Two halves in one cell | each half's script hears the cell, `was` and `block` naming its own |
| It changes while its chunk is away (growth caught up) | no |
| A generated chunk already holds it | no |

### Loops

What a handler of one of the two events sets raises neither, for anybody: two scripts cannot answer
each other's changes for ever. It also means a third mod beside that cell is not told of that one
change. The same holds for what is asked on hearing the refusal of such a command. What the engine then
does, a block that falls for want of it, is told. A loop through something that takes time, a
timer or a container read, is not cut: it turns once a tick at most, within each script's
budget.

### Bounds (INV-30)

The cost is that of the changes made: up to two scripts for the cell and six blocks beside it.
Nothing is looked at where nothing changed. A script's queue holds 4096 events, news of blocks
no more than half of it, so that a flood leaves room for the rest; what does not fit is dropped,
counted and logged. Queued events are lost with a stop. So an event is news, not the
state: a script reads the cell (`blocks.get`) before acting on what it keeps.

Telling a mod of the blocks of a chunk that loads is left to step 3: its networks say it.

## Step 3a: mods that talk

A mod reaches another in two ways, both without one script running inside another.

```lua
mods.has("other:machines")                       -- is that script loaded and running
mods.send("other:machines", "charge", { n = 5 }) -- a message, heard the next tick
mods.on_message(function(e) ... end)             -- e.sender, e.topic, e.value
storage.set("public:rates", { iron = 2 })        -- kept as any key, and readable by all
mods.read("other", "public:rates")               -- what that pack publishes, at once
```

A direct call (one script running a function of another and reading its answer) is not offered: it
would run one sandbox inside another, with two budgets and loops to bound. A question is a message
and its answer another; what is asked often is published.

| Case | What happens |
|---|---|
| The target is not loaded, is stopped, or hears no message | the send is refused (`server.on_refused`) |
| A script sends to itself | heard, the next tick |
| Two scripts answer each other for ever | one exchange a tick at most, within each budget |
| The value is past a kept value's size | refused, as `storage.set` refuses it |
| Many messages at once | a quarter of the receiver's queue holds them, so the news of blocks still comes; past it they are dropped and counted |
| Empty messages without end | each counts 64 bytes beside what it carries |
| New scripts take over at a reload | what was published is read as before |
| A stop | messages not yet heard are lost; a reload keeps what waits |
| `mods.read` of a key that does not start with `public:` | nothing |
| `mods.read` of a pack that is not there, or a key never set | nothing |

The sender's name is the engine's: a message cannot claim to come from another script.

## Step 3b: networks of connected blocks

A block says in its file that it belongs to networks, and by which faces:

```ron
components: [
    network(kind: "ns:power", sides: [up, down]),
    network(kind: "ns:items"), // every side
]
```

Two blocks against each other are of one network of a kind when each offers that kind on the face
they share. The engine keeps the networks of the loaded world; a mod asks and is told:

```lua
networks.at(pos, "ns:power")                  -- the network of the block there, nothing if none
networks.count(network, block?)               -- how many blocks, or how many of that block
networks.members(network, block?, after?)     -- their places, 256 at a time, those after `after`
networks.on_changed(function(e) ... end)      -- e.kind, e.network, e.at (one of the script's blocks)
```

### Every case

| What happens | The networks |
|---|---|
| A block is placed | it joins the network beside it, makes one, or joins several into the largest |
| A block goes, or turns a face away | what stays joined keeps the number for the largest piece; each other piece is a new network |
| A block turns into another with the same faces | same networks, told again |
| A state changes that changes neither the block nor its faces | nothing: `blocks.on_changed` says it |
| A chunk loads | its blocks join as the chunk enters the world, and are told at the next tick |
| A chunk unloads | its blocks leave: a network cut there is two until it comes back |
| A block of several cells | its cells join like any blocks, by the faces each offers: without `sides` they are joined |
| A cell of two halves | no network: `network` with `half_cell` or `fluid` is refused in a pack file |
| A piston or a fall moves a block | it leaves one cell and joins at the other |
| A server starts | nothing is saved: networks are built as chunks load, and told then |
| A change a handler of a `blocks` event asks | the networks follow and are told; no `blocks` event is |
| A change a handler of `networks.on_changed` asks | the networks follow and nobody is told, of the blocks nor of the networks: it cannot loop |

A network keeps nothing of its own: what must last is in its blocks (`blocks.set_data`). Its number
holds while the server runs and the network is not cut or joined into a larger one; a number that
is gone counts no block and lists none. A network that disappears whole is told to nobody.

`on_changed` is told once a tick to each script a member names, whatever changed in it.

### Bounds (INV-30)

Joining costs the smaller networks; cutting costs the pieces other than the largest, walked from
every side of the cut at once so that a loop closes early. A loaded chunk whose palette holds no
such block is not read, and the others are scanned off the tick; joining their cells is bounded by
the chunks a tick takes in. Members are read 256 at a time. At most 4 kinds a block.

## Next: what the owner's guide asks (`docs/refs/Mossholm_Luau.md`)

The guide was written against API 0.5.0; what it asks still holds. In this order.

1. **An exchange that is one operation.** Today `items.take` takes all or nothing and `items.give`
   gives what fits, each on its own: a shop takes the price of a buyer whose inventory is full. One
   command says what is given, what is due, between whom, and a tag; the script is told whether it
   was done, and shows sounds and messages only then. It must hold: not enough to pay, nothing
   made; no room for the whole reward, nothing taken; two buyers of one unit, one purchase;
   closed or stopped half way, the outcome is saved; no success shown before it is confirmed. To
   settle with its design: whether a `storage` write can be part of it.
2. **What each mod costs and loses**: events received, run, put off and dropped, the age of the
   oldest waiting, refusals by command, stops. `/scripts profile` gives events and steps only.
3. **Migrations of `storage`**: tested over saves of several versions; a script reading a newer
   version stops without writing over it.
4. **An example pack for each capability.**
5. A burst of signals with several mods measured, general callbacks against those of `script`.

## Step 4a: an exchange that is one operation

A handler opens a transaction; what that call asks of items, containers, fluids, blocks and their data
is made at once or not at all. It is the mechanism a call that writes data already had, asked for by
name and answered.

```lua
screens.on_pressed(function(e)
    transactions.open("buy", e.player)
    items.take(e.player, "ns:coin", 3)
    items.give(e.player, "ns:apple", 1)
    sounds.play("ns:sold", ...)        -- heard only if the exchange is made
end)

transactions.on_ended(function(e)      -- e.tag, e.done, e.why, e.player
    if not e.done then players.tell(e.player, e.why, 3) end
end)
```

| Case | What happens |
|---|---|
| Not enough to pay | nothing made, nothing given; `done = false` |
| No room for the whole reward | nothing taken: a gift is whole or refused |
| Two buyers of one unit kept in a container | the calls are made one after another: the second finds it gone |
| Something else asked (a sound, a message to a player, a teleport) | made after, only if the transaction is; its own refusal undoes nothing |
| What the handler wrote in `storage`, its timers, `mods.send` | part of it: taken back, or not sent, if it is not made. A timer whose firing the handler heard has fired either way |
| Several `blocks.set` | all or none: each judged on the world as it is, then whether they stand with all of them there; a block may stand on another of them |
| A cell set twice | the transaction is refused |
| `transactions.open` twice in a call | refused |
| While an action is decided | nothing is made |
| Too many commands, saves stopped, a player gone | `done = false`, with why |
| The server stops | the items, blocks, `storage` and timers of a made exchange are saved in one transaction of the database; `on_ended` may never be heard |
| A handler of `on_ended` that opens another | `on_ended` is heard a tick later: once a tick at most; what it follows from is carried over |
| A queue full of events | the end of a transaction is queued all the same: each answers one handler that ran |
| The fluid a block keeps (`fluids.put`, `take`, `move`, ADR 0098) | part of it, each judged on what those before it leave: a machine takes its water and gives its item, or neither |
| Stock kept in a block's data, two buyers in one tick | the calls are made one after another, each before the next runs: the second reads what the first left |
| A tag | 1 to 256 bytes, the script's own: it names which request ended |
| Two presses of a button | two requests: a script that wants one remembers it |

## Step 4b: what each mod costs and loses

`/scripts profile` gives the totals; `/scripts profile pack:name` one script, and the server's log
has a line for each. Counts are since the script was last asked about.

| What | Meaning |
|---|---|
| received | events queued for it, those dropped included |
| events, steps | what its handlers ran and spent |
| waiting, oldest | events still waiting now, and how long the first of them has |
| dropped | events lost because too many waited |
| refused | refusals of its own commands, by command, those its handlers of refusals are not told of among them; an exchange counts the one command that refused it, and what a failed decision or exchange drops with it is not counted |
| stopped | why it is stopped: its failure, too many steps and too long a call among them |

| Case | What happens |
|---|---|
| Asking about one script | the others keep their counts |
| A name no script has | said so |
| A reload | the new scripts count from nothing |
| Many refusals | one count a command name: the list stays as short as the contract |

## Step 4c: a pack's data over its versions

```ron
// pack.ron
(id: "ns", version: "2.0.0", api_version: 1, data_version: 2)
```

```lua
storage.on_upgrade(function(event)          -- { was = 0, version = 2 }
    if event.was < 2 then
        local page = storage.keys("disk/")      -- 256 at a time
        while #page > 0 do
            for _, key in page do
                storage.set(key, converted(storage.get(key)))
            end
            page = storage.keys("disk/", page[#page])
        end
    end
end)
```

The server saves, for each pack, the version its data was brought to. It compares it with
`data_version` when it starts and when the scripts are read again (`/scripts reload`).

| Case | What happens |
|---|---|
| Same version | nothing |
| The pack is newer | `storage.on_upgrade` is heard first, before any other script of the pack runs |
| The handler ends well | its writes and the new version are saved together |
| The handler fails, or runs too long | nothing is written; every script of the pack stops; tried again at the next start or reload |
| The pack is older than the data | every script of the pack stops, nothing is written; the log and `/scripts profile pack:name` say why |
| No script hears the upgrade | the version is recorded: the data needs nothing |
| A script of the pack did not load | the upgrade is not made, and the pack stops: the script left out may be the one that makes it |
| Two scripts of the pack hear it | the pack stops: one handler makes one change whole |
| A new world | upgraded from 0, over nothing: a handler makes each step by what it finds |
| Data written before the pack declared a version | upgraded from 0 |
| A stopped pack's deciding handlers | they refuse the action, as any stopped script; a pack not upgraded yet too, for the one tick before it is |
| Its timers | kept as they were, heard once the pack runs again |
| Its `storage.on_upgrade` opens a transaction that is not made | as a failure |
| The saved version cannot be read | the pack stops, nothing is written |

The upgrade is one call with the steps of a script's loading, ten times a call's time, 16
questions for each key a pack may keep and four times what it may keep written; what the pack
may keep in all stays, the version not counted.

Data on items and blocks is not swept (INV-30): a script converts it where it meets it, by a
version of its own in the data.

`storage.keys(prefix, after?)` gives the pack's keys that begin with `prefix`, in byte order,
256 at a time, those after `after`. A key that begins with the byte 31 is the engine's: never
given, never kept.

## Step 4d: an example for each capability

`content/examples/`, an add-on loaded only when `packs` of `server.ron` names it: one script for
each capability, its blocks, and a scenario (`cargo xtask mod-test examples`).

| Script | What it shows |
|---|---|
| `shop` | `transactions`: paid and given together or not at all, success said once confirmed |
| `ledger` | `mods`: hearing another script, trusting the sender the engine names |
| `visits` | `data_version`, `storage.on_upgrade`, `storage.keys` page by page |
| `cables` | `networks`: asked and heard, never walked |
| `lock` | deciding (`blocks.on_using`, `containers.on_taking`...), data on an item, who may open what (K34 of [`block-mechanisms.md`](block-mechanisms.md)) |
| `kiosk`, with `bank` of `content/examples_bank/` | a contract between two mods (step 6) |

A change of the script API is checked against them by playing the scenarios.


## Step 5: recipes and what lies on the ground

So that a mod can craft by itself and work with items that lie in the world.

### 5a: recipes

Reads, module `recipes`: `get(name)` gives what a recipe takes and gives; `giving(item)`,
`taking(item)` and `at(kind)` give names, 64 at a time in name order, those after the last one.

Commands: `items.craft(player, recipe, times)` and `containers.craft(at, recipe, times)` take
what the recipe takes anywhere in the inventory and put what it gives there. The script is the
place: the kind the recipe is made `at` and the shape of its grid are not asked for, the server
trusting its mods as it does for `items.give`. In a handler that writes data or opens a
transaction, it is made with the rest or nothing is.

| Case | What happens |
|---|---|
| Unknown recipe | Reads give nothing; the command is refused |
| `times` is 0 or past 1024 | Refused |
| Not enough of an ingredient | Refused, nothing taken |
| No room for all it gives and leaves | Refused, nothing taken |
| Stacks with data | Never spent by name, except by an ingredient that `keeps_data`, which prefers one: its data and wear go to the first thing given |
| `keeps_data` with `times` above 1 | Refused |
| An ingredient that `wears` | Uses are taken from the most worn tools first, a tool breaking at its last |
| An ingredient that `leaves` something | That is put in the same inventory |
| Two ingredients that accept the same item | The one that accepts the fewest items is served first |
| A chance | Drawn by the server; room is asked for all of it, whatever the draw |
| A container | Its slot rules hold for what is put in it |
| Items of a holder | A stack with stacks inside is never spent |
| Saves refusing | Refused |

### 5b: what lies on the ground

Module `ground`. A stack that lies has an `id`, good while it lies there and never to be kept:
after a restart it may name another.

Reads: `stack(id)`, `stacks(from, to, after)` (a box of 16 cells a side at most, 64 stacks at a
time by id), `data(id)`.

Commands, each all or nothing and each part of a transaction: `drop` (new items), `take`
(destroyed), `store` (into a container), `give` (into a player's inventory), `eject_container`
and `eject_player` (a slot's stack onto the ground, with its data).

Event: `blocks.on_item_rested`, heard by the script of the block a stack came to rest in or on.

| Case | What happens |
|---|---|
| The id names nothing (taken, joined, gone, unloaded) | Reads give nothing; the command is refused |
| Fewer items than asked | Refused |
| A box too wide, or past the world's edge | Refused |
| A cell whose chunk is not loaded, or whose stacks are being read | Refused |
| The chunk has its `lying_per_chunk` stacks | Refused: a script never takes another's place |
| No room in the inventory or container for all of it | Refused |
| A stack with stacks inside | Moved whole; never destroyed (`take` refused) |
| What a player threw a moment ago | A script may take it at once: it judges by itself |
| Two takes of one stack in a tick | The second sees what the first left |
| Dropped on what destroys items | Destroyed as any stack |
| A transaction that fails | Nothing moved, nothing made |
| Saves refusing | Refused |
| A stack that joins another as it comes to rest | The event names the one that stays |
| A stack woken (its block gone) that rests again | Heard again |
| More than 64 come to rest in a tick on scripted blocks, or 1024 on any | The others are not heard; the operator is told once |

Bounds (INV-30): nothing walks over the ground or the recipes each tick. An event costs two
block lookups a stack that came to rest, and only while some script hears it. The recipes are
indexed by item once. A move costs 16 commands of a tick.

## Step 6: a contract between two mods

`mods.has` only says that a script runs. Two mods that work together also have to agree on what they
say: a version, a unit, and what becomes of what was paid when one of them answers late, refuses or
is not there. It is a convention over `mods.send` (L1 of
[`MOSSHOLM_LUAU.md`](../design/gameplay/MOSSHOLM_LUAU.md)), shown by two packs, with no change of
the API: `examples:kiosk` sells from the account `examples_bank:bank` keeps.

- Every message carries the contract's major version and the unit it counts in. A side that does not
  speak that major, or count in that unit, refuses: nothing is converted.
- A request has a number of its own. The bank keeps the last receipt of each client for each
  player, so a request heard twice takes nothing twice, and one called off takes nothing later.
- The asking side writes the request down before it sends it, and forgets it only when it is over:
  messages are lost with a stop, so a request with no answer is called off, again and again, until
  the bank says it is.
- The bank takes orders from the scripts it names: any script can send a message.

| Case | What happens |
|---|---|
| The bank is not loaded | the kiosk takes coins in hand |
| The bank counts in another unit, or speaks another major | refused, nothing converted; the kiosk takes coins from then on, until the scripts are read again |
| Not enough on the account | nothing taken, the player is told |
| A second press before the answer | refused by the kiosk: one request at most for each player |
| The ticket does not fit, or the player left | the price goes back to the account |
| The answer is late, or lost with a stop | the request is called off and the price goes back; a late "charged" is ignored |
| A bank taken away while a request waits | the kiosk takes coins; the call to cancel is sent again until a bank answers it |
| A request heard twice | the same outcome, nothing taken twice |
| Storage full | nothing taken: the receipt is written before the account changes |

The mod simulator was taught what this needs: a transaction now ends with `transactions.on_ended`
there too, `Fails` makes the next one not be made, and `Lag` makes the scripts run apart in time.
