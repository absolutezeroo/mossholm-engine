# Block mechanisms: seen, told, and four new ones

Plan, written 2026-12-27 from the owner's guide of the same day on the components of blocks. K25 to K32
are written, the last in part; K35 and K36 were asked by the owner later the same day. It goes on from [`block-components.md`](block-components.md), whose steps end at K24, with K25 to K36.

The components that exist stay as they are. The guide's order is kept: first make the mechanisms explain themselves,
then what scripts are told of quick changes, then one new mechanism, then the load; the rest after.

## What the guide asks, against the code

| Asked | Today | Step |
|---|---|---|
| P0 `responds`: a trace by place, cause and rule | nothing: `signals`, `responses` and `pushes` only count | K25 |
| P1 `pushes`: why a push fails, which cell stops it | known and thrown away: `Judged::Stopped(cells)`, without the reason | K25 |
| P1 `timed`: next change and catching up, in the inspector | kept by the server (`timed/updates.rs`), shown nowhere; the policy exists (`while_unloaded`) | K25 |
| P0 `script`, `signal`: before and after, place, revision | before K26, the state as it became, copied at the event; not what it was, nor a revision | K26 |
| P0 `multi_cell`: one address and the part | before K26, a press gave the cell pressed, a signal the first cell: one door had two addresses. One event for a press already | K26 |
| P1 `field` | `lift` reaches 16 cells in a line, in one direction; nothing goes towards a point | K27 |
| Load: 1,000 and 10,000, at once and spread out | before K28, six scenes in `perf/scenes/` and what waits in the telemetry; no wave at once, no delay, no time to rest | K28 |
| P1 `sensor` | `entered`, `left`, `occupied` for a contact; nothing counts | K29 |
| P1 `structure_match` | nothing | K30 |
| P1 `container`: rights by side | nothing goes in or out by a side yet but by script | K31, with L4 |
| P2 `reservoir` | before K32, nothing | K32 |
| P2 `mechanical_drive` | step 3 of `mod-data.md` | K33 |
| P2 `access` | `areas.protect`, `blocks.refuse`, `containers.refuse` | K34: no component |

Left to their own plans, as the guide says: `drops` (L2, merged), `works` (L4), what a mod is told of its blocks
(`mod-data.md`, step 2), networks (step 3).

**A defect found on the way**: `blocks.on_used` said it gave "what is there now" and gave what was there before: a
script told of a press on a closed door heard `open=false` though the door was open. K26 put it right (`Deed::of`).

## Steps

| Step | What | Waits for |
|---|---|---|
| K25 | A trace of what the mechanisms decide, in the inspector and for an admin | written, to be built and tested |
| K26 | What a script is told of a block: before, after, first cell, part, revision; changes on a condition | written, the guest and all to be built and tested |
| K27 | `field`: stacks, then players, drawn to a point or pushed from it | stacks written (ADR 0093), to be built and tested; players if the owner wants it |
| K28 | The load: waves at once and spread out, delays, time to rest | written, to be run by the owner; useful before and after K27 |
| K29 | `senses`: counts what is in a box, shows it from 0 to 15 | written, to be built and tested |
| K30 | `matches`: a structure built block by block | written (ADR 0094), the guest and all to be built and tested |
| K31 | A container's groups by side, `gathers`, `throws` | written (ADR 0095), to be built and tested |
| K32 | `reservoir`, `draws`, `drains`: an amount of fluid in a block | written (ADR 0098), built 2026-12-27; its scripts written, to be built and tested; then the bucket with `pours` (C3 of `item-components.md`) |
| K33 | Shafts: speed, direction, effort | step 3 of `mod-data.md`; its own record |
| K34 | A lock as an example mod | written, its scenario to be played |
| K35 | Help to build a structure: what is missing, wrong or turned wrong, ghosts, how far it is | K30 played; its own record, since the drawing is sent |
| K36 | `senses` counts more: what containers hold, fluids, the side one came by, a speed; then light and creatures | first part written, to be built and tested |

## K25: the mechanisms explain themselves

**Written 2026-12-27, not built nor run yet.** How it works is in `crates/game_server/DESIGN.md`, "Why a block did
what it did". What differs from the plan is said below.

Aimed at, a door says: which signal reached it and from which cell, the rule that answered, what the state was and
became, and the boxes of its collision now.

**One trace for all.** `MechanismTrace`, on the server, on the model of `edit/decisions.rs`: off unless somebody
watches, and then one empty list tested for each event. Nobody watching, nothing is kept.

- **Watched**: a box of at most 32 blocks a side around a cell, by at most 4 watchers. No choice of kinds: the
  strength of each wire and each cell a fluid enters are not noted, and the rest is little.
- **An entry**: its number, the tick, the cell (the first of the block), the block, **the cause** (a player's press,
  the change of such a cell, a word told by such a cell, a signal's strength and side, a time over, a chunk loaded),
  the number of the entry it follows from if that was watched, the rule by its place in the file, and what came of it.
- **What came of it**, a closed list: changed from this to that; no rule answers in this state; the test failed, by
  its name; put off (a player in the way, no room among the changed chunks); dropped, the chain being over its bound;
  waits for a chunk; for a push, stopped by such a cell because it `stays`, is too heavy, holds stacks, is at
  the edge of the world or belongs to a block that cannot come whole.
- **Kept**: the last 256 entries of a watcher, the oldest leave first and are counted. Never written in the log.

**Where it is read**

- F3's inspector, in single player and for a host: through the mailbox the edits' decisions already use. It shows the
  last entries of the block aimed at, the part aimed at, its properties and, for a `timed` one, its stage, its next
  change in seconds, its speed and why, and what it does while unloaded.
- The debug channel, in `game/status` (`inspector.decided`) beside the block aimed at, for tests on the running game:
  no method of its own.
- `/why`, for whoever has a right of its own (`mossholm.trace`): the last entries of the block aimed at, as text, and
  for one that keeps a fluid where that may go (K32). It is
  the only way on a remote server, and asks for no new message.

| Case | What happens |
|---|---|
| A loop that feeds itself | each entry names the one before: the ring of cells is read off, and the bound that ends it |
| An event joined to one that waits | one entry, with "and so many more like it" |
| A block of several cells | one address, its first cell, whatever part is aimed at |
| The chunk unloads | what was kept stays readable, marked as gone |
| A watcher leaves | its watch ends |
| A storm in the box | the budget of the mechanisms is not touched; the ring turns, the count says what was lost |
| A guest in a host's game | nothing without the right; the inspector says the reason is unknown, as for edits |
| A rule put off again and again | one entry with the number of tries |
| The trace and the game | the same world with and without it (proptest), as for `resolve_place_traced` |

## K26: what a script is told of a block

Every event about a block (`on_broken`, `on_placed`, `on_used`, `on_signalled`, and those of step 2) carries:

| Field | What |
|---|---|
| `at` | the cell, as today: the one pressed, broken or placed |
| `origin` | the first cell of the block; `at` for a block of one cell. What a mod uses as a key |
| `part` | which part `at` is, 0 for the first |
| `block` | the state after. For `on_broken`, what was there, as its name says |
| `was` | the state before, as `blocks.get` gave it: `mossholm:air` for an empty cell, so that it can be given to `blocks.set` as it is |
| `revision` | the number the chunk had once this change was made: one more at each change of the chunk, so two are asked whether they are equal, never which is larger (it starts again after 2^32) |

- `on_signalled` gains `strength` and `came` (true or false): the script needs no property of its own to know. The
  strength is read as the block answers: 0, with `came` true, for a pulse already gone. For a block that compares, it is
  what comes to it, and `came` whether it shows anything of it.
- `blocks.origin(at)`, `blocks.revision(at)` (of its chunk; nothing while an action is decided, the edit holds it), and `blocks.properties(block)`, a table of the state's properties, so that
  no mod cuts a name into pieces.
- **A change on a condition**: `blocks.set(at, block, was?)`. With `was`, it is made only if the cell still holds it,
  else refused by `server.on_refused`. It is the rule of a press (ADR 0041), for a script that runs late.
- On a block of several cells, `blocks.set` of another state of the same block changes every part or none, whatever
  part is named; another block, or a state that would move its cells, is refused.

| Case | What happens |
|---|---|
| On, then off, two ticks running | two events, in order, each with its `was`, its `block` and its own `revision` |
| The same, but the server is late and judges both at once | the block did not change, so nothing is told: what a script hears is what the block did, never what the wire did. K25 says it, and `stretches` keeps the pulse |
| On and off within one tick | what `signal` answers is judged on the world after: no event, or one with `stretches` |
| The script runs a tick late, or its budget was spent | the events wait in order, unchanged; `blocks.get` says what is there now, and `revision` tells that it moved on |
| Opened, closed, opened again before it answers | `was` alone cannot tell; `revision` does |
| A press on the top of a door | one event, `part` 1, `origin` below |
| The first cell is in a chunk not loaded | the event waits with the rule, as today |
| A chunk unloaded, then back | `revision` is saved with the chunk and goes on from there |
| Another cell of the chunk changed meanwhile | `revision` moved on though this block did not: a reason to look again, not a proof. `blocks.set(at, block, was)` is the proof |
| `was` misspelt, or of another block | refused, the state named |
| Events a script made itself | not heard by it, as everywhere |

The API gains fields and one optional argument: a minor version, `wit/` and the guest made again
(`cargo xtask script-guest`), and the golden of the description to review.

## K27: `field`

Written for stacks, with less to say than below, as a simulation of 6,000 random cases showed what never came to rest:

- no `holds`: what is drawn is always held in the middle, else it would go through it and back for ever;
- what is drawn weighs nothing (a `strength` of 8 would not lift it otherwise), what is pushed away does;
- `repel` always fades: `falloff: none` is refused there, as what falls on the edge would jump for ever;
- `strength` is 2 to 60, not 0 to 40; no `targets` until players are drawn too;
- past 64 fields changed in one tick, whole chunks of stacks wake; `lying_moved_per_tick` still bounds the work.

What follows is the plan as it was.

The guide's pilot. A crystal that draws the stacks lying around it, when powered.

```ron
properties: { "powered": bool },
components: [
    signal(reads: [(remembers: "powered")]),
],
permutations: [
    (when: { "powered": true }, components: [
        field(mode: attract, reach: 6, strength: 8, falloff: linear, max_speed: 4, targets: [stacks], holds: true),
    ]),
],
```

It is said by state, as `light` and `lift` are: no `when` of its own.

| Field | Values | Without it |
|---|---|---|
| `mode` | `attract`, `repel` | refused |
| `reach` | 1 to 16 blocks, from the middle of the cell, a ball | refused |
| `strength` | 0 to 40 blocks per second, each second | refused |
| `falloff` | `none`, `linear` (nothing at the edge) | `linear` |
| `max_speed` | 0.1 to 20 blocks per second, of what fields give, all added | 4 |
| `targets` | `stacks`, `players` | `[stacks]` |
| `holds` | what comes within half a block stays there, in the air | true |

- **One function for both sides**, in `game_sim`, in integers: what fields add to a speed. `step_lying` calls it, so the
  client draws the same way. `players` comes second, in the predicted movement, with the owner's look at how it feels.
- **Which fields**: an index by chunk, made from the chunk's palette as it loads and kept with each change, on both
  sides. A body asks the chunks its reach touches, never the cells around it: a ball of 6 has 900 of them.
- **Order**: forces are added as whole numbers, so no order counts; then the speed is capped. All the fields
  that reach a body act on it, 64 of one chunk at most.
- **Waking**: a stack at rest is woken today by a change beside it. A field that starts, stops, moves or goes wakes
  the stacks in its reach, by the index of cells, within `lying_moved_per_tick`.
- **Walls**: the force goes through, the stack does not: its collision is as ever. Pressed against a wall, its speed
  is brought to nothing and it rests, at no cost.

| Case | What happens |
|---|---|
| Two fields that draw one stack | the sum; in the middle it rests |
| It passes the centre, comes back, and so on for ever | what `holds` is for. With `holds: false` it never rests, and `content-report` says so |
| Switched off with stacks held in the air | they wake, and fall |
| Switched on and off at each tick | each wakes them: bounded by the tick's budget, the others wait |
| Attract and repel at the same place | nothing moves; they rest |
| The field is in a chunk not loaded | does nothing until it is there; a client missing it is put right where the stack rests |
| A stack crosses into another chunk | as any (ADR 0091) |
| A field on a piston | moves with it: what it leaves and what it reaches is woken |
| In water, on a belt, in a fan | added to what they give, then `max_speed` for the field's part alone |
| A thousand stacks in one point | alike ones become one, as they do today, once at rest |
| Picked up while drawn | as ever |
| A flying player, a spectator, one without the right to interact | not drawn |
| More than 64 fields in a chunk | the lowest cells act; the operator is told once |

`lift` stays for a push in a line. A new record: a force from a distance, its index and its bounds; the content hash
and the protocol take their next numbers, since the client moves things by it.

## K28: the load

`perf/scenes/` holds 1,568 lines of signals, 6,160 lamps, 196 falls of water, 2,016 pistons and 4,032 stacks in the
air; `fly-bench --suite` plays them. What the guide asks and they do not tell:

- **At once or spread out**: 1,000 and 10,000 cells that really change, switched in one tick, and by turns over ten
  seconds; coming, then going. Two measurements of the server alone, without a window, run by name:
  `waves_measured` (lines of carriers with readers on both sides, `mechanisms/signals/tests.rs`) and `measure_waves`
  (springs on a floor, `edit/frame/flow/tests/budget.rs`). To the server a lamp is a reader like another: what it costs
  more is the client's light, which the scene `lamps` plays.
- **Counted**: changes made, the most that wait, **how late the oldest one is**, the tick's median, P99 and worst, and
  **the ticks from the switch until nothing waits**. The telemetry has what is made and what waits. The two others stay in the
  measurements: scenes never rest, and in a game what waits where no player is near is not late.
- No scene in a game for these waves: wires bring a signal a tenth of a second later at each repeater, so no lever
  switches ten thousand cells in one tick.

    cargo nextest run --release -p game_server --run-ignored only --no-capture -E 'test(waves)'

- For K27: one field alone, then 10 and 100, over 1,000 stacks at rest, switched on, left on, switched off.

Budgets go in `perf/budgets.json` once the owner has run it: no number is set before a measure.

## K29: `senses`

Written as below, but for what follows:

- `box` goes no farther than 16 cells from the block, and a chunk holds the boxes of 256 blocks at most: a block past
  them counts nothing, and the operator is told once;
- a rise shows at once, only a fall waits for `keeps_ms`;
- `only` is refused beside `players`; `shows` may be a `bool` too;
- what lies in a chunk whose stacks are not read yet is not taken for gone: the block keeps what it showed;
- its budget is as large as the one of `responds` (`responses_per_tick`), and apart from it;
- never on a half, a member of a structure (`collapse`), a fluid, nor a block of several cells.

```ron
properties: { "level": int(0, 15) },
components: [
    senses(counts: players, box: (-2, 0, -2, 2, 2, 2), shows: "level", each: 1, keeps_ms: 500),
    signal(gives: [(shows: "level")]),
]
```

- `counts`: `players`, `stacks` or `items` (all that the stacks hold). Creatures when they exist. No mass: items have
  none (ADR 0023), and a mod that wants weights counts a tag: `only: ["#ns:heavy"]`.
- `box`: in cells, in the block's own frame, turned with it, 16 a side at most. `each`: how many make one step.
  `keeps_ms`: how long it keeps a value that falls, so that a step back and forth makes no clock.
- It writes its property and nothing else; `signal` gives it, `responds` answers it. A simple contact stays `entered`.
- **Cost**: looked at when a player enters or leaves one of its cells, or a stack comes, rests or goes: an index of the
  boxes by chunk, nothing at rest. Its changes take the budget and the bounds of `responds`.

| Case | What happens |
|---|---|
| Who counts | those a plate feels: not the dead, spectators, nor those without the right to interact |
| A player across the edge of the box | in, as soon as their body meets it |
| Leaves the game, is teleported | counted out at that tick |
| The box in a chunk not loaded | what is known is counted; looked at again as the chunk comes |
| More than 15 steps | 15 |
| A sensor that opens the floor under who it counts | a loop of `responds`: its bound, and `keeps_ms` |
| Through walls | yes: it is a box. A look through a wall is a script's |
| The block needs its 16 states | the 256 of a type bound what else it may have; said at load with the count |

## K30: `matches`

Written (ADR 0094). Scripts hear `blocks.on_matched`, with `stands`, `turns` and `mirrored`; a read of the cells of a
letter is there (see "Reading its cells"); one of those that are missing is still to come. A structure built block by block: a gate, a tall furnace. `multi_cell` stays for one block placed
whole.

```ron
// world/structures/tall_furnace.ron
(
    keys: {
        "B": block(of: ["#mymod:bricks"]),
        "C": block(of: ["mymod:furnace_core"], when: { "facing": "south" }),
        "F": filled(by: ["mymod:fuel"]),
        " ": any,
        ".": empty,
    },
    layers: [["BBB", "BFB", "BBB"], ["BBB", "B.B", "BCB"], ["BBB", "B.B", "BBB"]],
    core: "C", turns: true, mirrored: false, alone: false,
)
// blocks/furnace_core.ron
matches(structure: "mymod:tall_furnace", property: "formed")
```

- The core alone has the component, and its `bool` says whether the structure is there. Everything else reads that:
  `interact`, `light`, `signal`, `responds`, later `works` and a script. Nothing else may write it.
- 16 blocks a side at most, 4,096 cells, the core once in it. Several cores may name one structure.
- `when` asks for states. What it says of sides is of the drawing, and turns with it: a core whose `when` asks for a
  `facing` gives the way the structure is built.
- **When it looks**: as the core is placed or loaded, as a chunk its box reaches into comes, and when one of its cells
  changes. For each way it may stand it keeps how many of its cells, in their order, are right: a change past the first
  wrong one is not looked at, and one that leaves a cell right costs a test. `structure_cells_per_tick` bounds the rest,
  and a look goes on at the next tick where it stopped.

| Case | What happens |
|---|---|
| A cell in a chunk not loaded | keeps what it was, and looks again as the chunk comes; it says no as soon as one that is loaded is wrong |
| Its own chunk comes back before the others | as above: it does not flicker |
| Two structures share a wall | allowed; between two that are `alone: true`, the first there keeps it, also when both go and come back |
| The one that kept it goes, or falls apart | the other has it at the next tick |
| One block changed, then put back in one tick | nothing seen |
| Formed two ways at once | the first: as drawn, the three turns, then the other way round |
| A piston takes a block out, a support is lost, a fluid flows in | falls apart at the next tick at the latest |
| The core itself pushed elsewhere | another place: it looks from there |
| A lamp of its wall blinks | one test each time, nothing gone through again |
| A state of the core changes (its `lit`) | nothing gone through again |
| Its other state would close on a player | waits until they left, as `interact` does |
| No room to save the change | tried again after `revert_retry_ticks` |
| More than 256 structures reach into a chunk | those past them do not look; the operator is told once |
| Out of the world, above or below | that cell is wrong |
| A block, a tag or a value no pack has | the file is refused at load, every mistake named |
| A core whose letter does not name it | refused at load |
| What is missing | `/why` says how many cells are right, of the way that has the most, the first wrong one and what it wants |

### Reading its cells

**Written 2026-12-30 (script API 0.21.0), not built nor run yet.** `blocks.structure(at, letter, after)`: where the
cells of the structure that stands around the core at `at` are, in the world, so that a script finds its input, its
pedestals or its fuel by the letter of the drawing, however the structure is turned.

| Case | What happens |
|---|---|
| `at` is no core, or its block does not say the structure stands | nothing |
| It says so and a cell has just changed | nothing: the cells are looked at as they are now |
| A cell in a chunk not loaded | nothing, though the block still says it stands |
| No `letter` | every cell the drawing asks something of, the core first, then from the lowest layer up |
| A letter the drawing has not, or more than one character | none |
| More than 256 | 256; `after`, the last cell given, gives the next ones |
| `after` that is none of them | none |
| Several ways stand at once | the first, as the core takes it |
| While an action is decided | nothing |
| Its cost | 8 questions of `script_reads`; each page looks at the whole structure again, so what a large one costs the tick is more than that says |

## K31: a container by its sides, and the blocks that move stacks

**Written 2026-12-27 (ADR 0095), not built nor run yet.** With it come L4's `gathers` and `throws`
([`items-in-the-world.md`](items-in-the-world.md)): without them nothing would ask for a side.

- `container(screen: .., sides: [(from: [up], group: "input", may: [put]), (from: [down], group: "output", may: [take])])`.
  Sides are of the block's own frame. Without `sides`, nothing goes in or out by itself: today's containers do not
  change. A player's hand and `containers.refuse` are as they were; the screen's `accepts` holds for all.
- `gathers(into: "all", from: [up], box: (0, 1, 0, 0, 1, 0), only: ["#ns:tag"], count: 1, every_s: 0.4)`: takes from the
  containers against it, then from what lies in its box.
- `throws(out_of: "all", to: [down], on_ground: true, only: [..], count: 1, every_s: 0.4, times: 1)`: puts into the
  containers against it, or throws into the world.
- Both are said by state. A signal that `remembers` in a property stops one, or has it move once (`times: 1`): the
  pack's `hopper`, `side_hopper` and `dropper` hold no code of theirs.

| Case | What happens |
|---|---|
| A group the screen lacks, a side or an item no pack has, no `container` | refused at load, every mistake named |
| Two entries for one side | the first whose slots take the item, though it is full |
| No room | the next side; with none left, it sleeps until a container beside it or its own changes |
| Room for some of it | that much goes, the rest stays |
| Nothing to move | it sleeps: no cost |
| A row of them | one block at a time: what came to a slot in a tick leaves it in none of that tick's moves |
| Two that fill one another | goes round as long as they stand, at their pace and within the tick's bound |
| Two that want the last item | the first of the tick; the other finds nothing |
| A container not read yet | waited for, never taken for empty |
| One that cannot be read | closed |
| The chunk beside not loaded | a `throws` waits, for its first sides come first; a `gathers` goes on with the others |
| Its own chunk comes back | goes on, and `times` does not start again |
| Pulsed again while it still throws its `times` | starts anew |
| Pulsed with nothing to give | that time is used up |
| Turned, or changed in what does not concern this | keeps its pace |
| What was just thrown to the ground | picked up once a player could, half a second later or what its item says (`taken_after_s`) |
| Something in the way of a throw | the next side |
| Too many stacks lying in that chunk | it stays inside, tried again a second later |
| A stack that holds stacks | goes whole, or not at all where those inside have no room |
| An item the content lost | stays where it is |
| A closed area (`areas.protect`) | no block outside reaches into it; one inside gives and takes outside, as its owner built it |
| Somebody has the screen open | sees it change, as for two players |
| Broken with its content | spills, as any container |
| The saves are halted | nothing moves |
| Ten thousand at once | `moves_per_tick` (256), the earliest first; the others at the next tick |
| More than 1,024 in reach of one chunk | the others do nothing, and the operator is told once |

**Left out**: taking turns between several sides (the first always comes first); a container empty of fuel that gives back
what the fuel leaves, by a side of its own; a script that names a side (`containers.give(.., side)`) or is told of these
moves; one asleep before a closed area is not woken when the area opens, but by the next change beside it.

## K32: `reservoir`

**Written and built 2026-12-27 (ADR 0098), but for its scripts below.** An amount of one fluid, kept with the cell, in
thousandths of a source. `holds_fluid` stays what it is: water that is really there and flows.

- `reservoir(holds: 8000, accepts: ["#ns:fluids"], shows: "level", sides: [(from: [up], may: [put])])`: per type. `shows`
  is a `bool` or an `int(0, n)`, for the look, a `signal` and the tests of `responds`. Without `sides`, both ways by all.
- `draws(from: [down], sources: true, amount: 250, every_s: 0.4)`: fills itself from the reservoirs against it and, with
  `sources`, from the world.
- `drains(to: [up], sources: true, amount: 250, every_s: 0.4)`: empties itself into them and, with `sources`, into the
  world.
- The last two are said by state, as `gathers` and `throws`: a signal or a hand stops them.
- The pack's `water_tank`, `lava_tank`, `fluid_pump`, `fluid_pipe` and `fluid_tap`.

| Case | What happens |
|---|---|
| A fluid no pack has, a block that is none, a side twice, no `reservoir`, no `push(reaction: stays)` | refused at load, every mistake named |
| `sources` on one that holds less than a source | refused at load |
| Room for some of it | that much goes, the rest stays |
| Full, or another fluid is there | the next side; with none left, it sleeps |
| A source and room for less than one | left where it lies |
| Less than a source left, and nothing but the world to drain into | stays inside |
| A source already lies there, or another fluid, or a block that lets none in | the next side |
| A thinner water of the same fluid lies there | becomes a source |
| The modified chunks have no room | nothing is taken nor counted, tried again a second later |
| The chunk beside not loaded | nothing there; it looks again when that one comes |
| Broken, or another type put there | what it held is lost |
| Broken and put back in one tick | empty |
| Another state of the block | keeps what it holds, and its pace where it does the same |
| A content update made it smaller | keeps all, takes no more until there is room |
| A content update took the fluid away | stays there and moves no more |
| A row that cannot be read | that block is empty, and it is logged |
| Time turned the block into another while its chunk was away | the row goes |
| Its level closes the block on a player | shown once they are gone |
| Two that fill one another | goes round as long as they stand, within the tick's bound |
| A closed area (`areas.protect`) | no block outside reaches into it; one inside gives and takes outside, as its owner built it |
| A loaded chunk nobody is near | goes on, as the blocks that move stacks |
| An area anyone may use | blocks give and take across its border; a source inside is neither taken nor made from outside |
| The saves are halted | nothing moves |
| Ten thousand at once | `fluid_moves_per_tick` (256), the earliest first |
| More than 4,096 in a chunk | the others do nothing, and the operator is told once |

**For scripts** (script API 0.10.0, written 2026-12-27, not built nor run yet): `fluids.held`, `amount`, `capacity` and
`space` read what a block keeps; `fluids.put`, `take` and `move` change it, by thousandths of a source.

| Case | What happens |
|---|---|
| No room for all of it, less of it there, another fluid | nothing is made, and the script hears `server.on_refused` |
| A name of no fluid, or with a state (`ns:block[level=0]`) | refused |
| A block that keeps none, a cell not loaded or past the world's edge | refused; a read gives nothing |
| Several in one call | each on its own; all of them or none with `transactions.open`, or when the call writes data, with its items |
| A block set, then filled, in one call | in that order; what the block before it held is gone |
| A block moved into itself | refused |
| The block's `sides`, a protected area | not asked: they are for blocks, and a script judges for itself |
| A fluid whose pack is gone | can be taken out by its name, and goes nowhere else |
| The saves are halted | refused |
| While an action is decided | no read answers, and what the script asks is made after |

**Why a fluid does not arrive** (written 2026-12-27, not built nor run yet): `/why` on such a block, and the host's F3
inspector, say what it holds, where that may go, and when it next moves some. The way is followed from block to block by
the sides that let it (`explain/fluids.rs`, `reservoirs/circuit.rs`). It only reads: no block is woken.

| Case | What is said |
|---|---|
| A block that keeps it, with room; a cell of the world where a source may be made | "can reach", which one, the room, and how many others |
| Blocks in a ring with nothing on it | "goes round through 8 blocks and finds no way out" |
| A ring whose only way out is closed, full or holds another fluid | the same, and where it is stopped and by what |
| A ring with a block that gives nothing by itself, taken from by the next | it keeps what comes: "can reach", or "comes back to this block, which keeps it" when it is the one asked about |
| The last block has nothing to give to, or what is after it is stopped | "can reach", with the room left in it, "and goes no further"; once full, "it is full" |
| A block that a signal or a hand stopped | the room left in it, and "in this state it gives nothing further" |
| A side that lets nothing by, a protected area, a fluid it does not accept, a source that lies there already | where, and which of these |
| A chunk not loaded | "what is past it is not known", and no claim that there is no way out |
| More than 512 blocks | "not followed past 512 blocks", and no claim either |
| Nothing beside it takes from it | said |
| An empty block | followed as for any fluid: what a fluid held further on would refuse is not judged |
| More than it may hold, since an update | said, with what it may hold |
| A fluid whose pack is gone | said: it stays |
| More than two places that stop it | the two nearest, then how many more |

It says what may be reached, not what is served first: a block gives by the first of its sides that takes, and tries the
next only once that one does not.

**To come**: the bucket (`pours`, C3 of [`item-components.md`](item-components.md)), which fills and empties a block by a
source.

**Left out**: an event for scripts when what a block holds changes (its level is told by `blocks.on_changed`); what a
broken block held, kept in its item; which fluid a block holds, told to clients (a tank for each
fluid draws its own); `senses` of what a reservoir holds (its level is a signal already); a fluid renamed by its pack.

## K33: shafts

Not before the networks of `mod-data.md`, step 3. What is settled now: a signal is no effort. A shaft has a speed, a
direction and an effort asked and given; a network of them is worked out at once from what turns it, as a signal's is
(ADR 0075), and stands still when asked for more than it has or turned both ways. Its own research and record.

## K34: a lock, as a mod

Written 2026-12-27, its scenario not played yet: `content/examples/scripts/lock.luau`, on a `strongbox` and an
`iron_door`, with a `key`. No `access` component: composing was enough, and no line of the engine was added for it.

What a player places is theirs. It opens for them and for who holds a key cut for it in hand; only its owner takes it
away. The script answers `blocks.on_using`, `on_breaking`, `containers.on_putting` and `on_taking`; the blocks' files
close the other ways in.

| Way in | What stops it |
|---|---|
| Using, breaking, either half of the door | the script: one lock for the block, filed under its first cell |
| A box left open by who put the key down | asked again at each move of a stack |
| A machine or a hopper beside the box | its `container` has no `sides` |
| A piston, a field | `push(reaction: stays)` |
| A signal | the door has no `signal` |
| Breaking the block under the door | the door has no `requires_support` |
| The script stops while it runs | what it decides is refused until it is loaded again |

| Case | What happens |
|---|---|
| Broken and placed again, by anybody | another lock, of who placed it: the old keys open nothing |
| A key used by its owner | a stack without a lock is cut whole; one already cut stays as it is |
| Who has only the key puts it in the box | refused: it would be locked in |
| The owner will not come back | `/locks`: an admin passes every lock, until they say so again, leave or the scripts reload (a right taken away meanwhile does not end it) |
| The script does not load (a mistake in its file) | nobody decides: every lock is open, and the log says why |
| The block goes and the script is not told (another script took it as it heard of a change, a queue half full) | its lock stays on the cell: whoever places one there next has a new one, a script that sets one there gets the old |
| Set by a script or the world, or no room left in `storage` | no lock: anybody opens it (the player who placed it is told) |
| The tick between the placing and the script hearing of it | no lock yet |

The locks share the pack's `storage` (4,096 keys unless the server says otherwise), with no share for each player: enough
for an example, and a mod for a large server would count them.

**What is missing, found by writing it**: a script does not know how many slots a player has, so a key is looked for in
the hand alone; a block that holds stacks or has several cells keeps no data of its own (`keeps_data`), so the lock is in
`storage`, taken away by `blocks.on_changed`; another mod's scripts are kept out by nothing, as anywhere. If two mods end
up writing the same lock, it becomes the engine's.

`cargo xtask mod-test` now plays in a world that remembers: the blocks of its steps, what scripts keep on blocks and
stacks, what a player holds (`Holds`, `Hands`), and the moves of a container's stacks (`Putting`, `Taking`).

## K35: help to build a structure

Asked by the owner on 2026-12-27, to be planned. A mode that shows, around a core (K30): the cells that are missing, those
that hold another block, those that hold the right one turned wrong, a ghost of what is to come, and how far it is.

- The server knows all of it already: `/why` counts it, and `matches` keeps the first wrong cell of each way it may stand.
- What is new is that a client draws it: a structure is the server's alone today (ADR 0094). Its drawing is sent to who
  asks, for the core they stand by, within a bound: a message, so a protocol version and a record.
- What each cell wants may be a choice (`any`, a tag): the ghost shows one of them, and the pointer names the others.
- To settle: who may ask (the pack says so of the structure: some are secrets), which way is shown when several are begun,
  one layer at a time or all, and what an item in the hand or a key does.

## K36: `senses`, more of it

Asked by the owner on 2026-12-27, one after the other, each a value of `counts` or beside it. What wakes a sensor decides
the order, since none may look every tick (INV-30). **The first four are written (2026-12-27), not built nor run yet.**

| Counted | What wakes it | When |
|---|---|---|
| How full a container is: `fullness`, or `held` and `only` | the containers' changes, which K31 follows | written |
| The level of a fluid: `fluid`, of those `only` names | the cells the flow writes | written |
| The level of light | the server keeps the sky's light, not the lamps': computed by the client alone today | after a study of its cost |
| The way a player came in: `came_by` | the box compared with where they were a tick before | written |
| The speed of a player: `faster_than` | how far they went in a tick, for those in a box that asks | written |
| Creatures, by category | they do not exist yet | with creatures |
| Temperature | not simulated | if it ever is |

| Case | What happens |
|---|---|
| A container not read yet, or its chunk away | read for the sensor; until then nothing is taken off what it showed |
| Unreadable | the same, for good |
| Full, or almost | the last step says full and nothing else, 0 says empty: one item in a large store shows 1 |
| Stacks of 4 and of 64 | each slot counts for the share of a whole stack it holds |
| The sensor holds stacks itself | its own cell may be in its box |
| Filled and emptied in one tick | nothing seen |
| In a closed area, looked at from outside | seen, as players are: only how much is told, and nothing moves |
| A cell half drained | 8 for a full one, 7 to 1 as it flowed: `each: 8` makes blocks of height |
| Water in a slab, a plant | counted: it is the cell's fluid |
| A box of more than 64 cells | refused for these three: each cell is looked into |
| Came in by a corner | by the side crossed last |
| Taken there (teleported, back from death), or there before the block | by no side: not counted by `came_by` |
| Turns round inside | still came by that side, until they leave the box |
| Crouches | goes nowhere: a body is followed by its feet |
| Falls, climbs, swims | a speed like another, whatever its direction |
| Taken elsewhere in a tick | not a speed |
| Starts and stops at the threshold | shows at once, and `keeps_ms` after |

Left out: how fast a stack goes, and by which side it came; a script told of the count itself.

## B1: what an update of a pack does to placed blocks

Asked by the owner in `docs/design/gameplay/MOSSHOLM_BLOCK_COMPONENTS.md`. Written 2026-12-28, not built nor run yet.
`cargo xtask content-report --out old.ron` before the update, `--against old.ron` after: nothing is read of a world,
nor written to it.

| Case | What the report says |
|---|---|
| A block renamed with `aliases` | compared with the one that claims it, called `new (was old)`; nothing more when all is the same |
| Renamed without | risk: its blocks become placeholders |
| A property renamed with `property_aliases` | note: the values are kept |
| Renamed without | risk: the property is removed, and how many states are left fewer |
| Its values changed too | read by today's name of the property, then by `value_aliases` |
| Two properties made one | the first former name in byte order is kept, the other is a property removed |
| An alias of a block, a property or a value taken away | risk: worlds not opened since lose it; none when the name or the value is back |
| An alias that comes to another value or property than it did | risk; none when its target was itself renamed that way |
| Another collision | risk, with how many states and the first |
| Selection, support or occlusion alone | risk, said apart |
| A tank of 8,000 made one of 4,000 | risk: a full one keeps 4,000 too many and takes no more before it has room. Nothing is lost |
| A container with fewer slots | risk: what lies past them is kept and not shown, until the block is broken |
| Either taken off the block | risk: what is in it stays stored, out of reach |
| More room | note |
| Another texture | nothing but the count of texture layers |

Left out: how many blocks of a world it touches (`world-check` reads a world, this does not); which fluids a tank no
longer accepts, said as a change of its component.

## Hostile use

`/why`, `game/blocks` and the trace tell where things are: a right of its own, never in what a visitor or a plain
player has, and never a cell of a chunk its watcher does not hold. `field`, `senses` and `matches` add no message from a
client. Packs: every size above is checked at load, with file and line.

## Tests

One for each row of the tables, before the code. Beyond them:

- a door switched on and off in two ticks running, its script held back, unloaded at the edge of a chunk: the states told
  are the states that were;
- a container that `stays` pushed at from each side: its stacks are the same;
- the way of a stack among random fields, equal on both sides, that ends at rest with `holds`;
- `senses` and `matches` against an oracle that looks at everything, over random changes with chunks that come and go;
- a world full of fields, sensors and structures at rest: no work in a tick, counted (INV-30).

## Decided here, for the owner to change

1. The trace is off by default and never sent to a client by itself.
2. `field` acts on stacks first, on players in a second part.
3. A sensor counts and does not weigh.
4. No `access` component until a mod proves one is needed.
5. Names: `field` as proposed; `senses` and `matches` for `sensor` and `structure_match`, since the components that act
   are verbs (`carries`, `pushes`, `responds`).
