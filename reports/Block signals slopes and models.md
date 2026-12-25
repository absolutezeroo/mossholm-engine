# Evaluate signals whole, build slopes as wedges

Mossholm should add three separate things, in this order. **First, a server-only `signal` component** with three roles (gives, carries, reads). A whole line is evaluated in one step, the carriers' states show only on or off, and the strength is recomputed from the sources each time instead of being stored. This changes no protocol version, hash layout or stored format, and it replaces the pair of rules now copied in `oak_door`, `piston` and `sticky_piston`. **Second, client-only free models**: a short form for crossed planes, then rotated elements, drawn with today's 12-byte vertex in a mesh of their own per chunk. **Third, one new collision primitive, a wedge** whose top is a height computed in integers. It is the only one of the three that moves the content hash (18 to 19), the protocol (21 to 22) and a movement golden. Slopes made of eight boxes load today without any engine change, but they are not a good stopgap: in a Python copy of the current step rule, a walker keeps only 77 % of its speed on them and a sprinter 67 %, while four-box slopes keep full speed with rises of a quarter block. Nothing in this report was measured in Rust or in the game. Every cost is a count, a computation or another project's figure, so each part starts with a bench.

## How to read the evidence

Four kinds of statement are kept apart. A **sourced fact** carries a link. A **fact of the code** carries a path and line, read on branch `content/signal`. An **inference** is marked *inferred* or stated as a recommendation. A result from a **Python model** is marked [py]: throwaway scripts that count operations or replay integer rules, not the game's code. The research notes ran some of these. I ran two more for this report, one for the signal recompute and one for the step rule. They are in `/tmp/claude-1000/s/059170444694/scratchpad/block-signals-report/` and will not survive a cleanup.

Paths are shortened: `E/` is `crates/game_server/src/edit/`, `V/` is `crates/game_voxel/src/`, `C/` is `crates/game_content/src/`, `S/` is `crates/game_sim/src/`, `T/` is `crates/game_client/src/terrain/`.

## A signal: one bounded evaluation, with nothing new to store

### What exists, and why it stops at one block

A block hears only the six cells around it. `oak_door`, `piston` and `sticky_piston` each hold the same two `responds` rules: when a neighbour of tag `#mossholm_survival:signals` has `pressed: true`, set `powered` and open; when none does, clear both (`content/mossholm_survival/blocks/*.ron`). A change is noticed for the next tick (`E/responses/frame.rs:186-248`), so a line of blocks telling each other costs one tick per block and ends at 256 rules, about 8.5 seconds away. ADR 0058 says that is what a signal is for, and asks that its ADR work out "a whole line in one evaluation, as one event" (`docs/adr/0058-*.md`, open questions).

Other games show what to avoid. Minecraft's default wire recomputes one wire at a time: turning off 15 wires takes **64 strength changes and 2,688 block updates** where 15 changes suffice ([SpaceWalkerRS](https://gist.github.com/SpaceWalkerRS/25052d03ff956b988c50a75a08619545)). Mojang's rewrite computes every strength first, then notifies, but was announced as an experiment "not aimed at any future release at this time" ([24w33a](https://www.minecraft.net/en-us/article/minecraft-snapshot-24w33a)). *Inferred*: once players have built machines, evaluation order is a public contract, so it must be fixed before the first release. Quasi-connectivity teaches a second rule. Pistons there read a place whose changes do not reach them, and can stay wrong until something else updates them ([Minecraft Wiki](https://minecraft.wiki/w/Tutorial:Quasi-connectivity)). A reader must read only places that notify it.

### Options

| Option | For | Against | Verdict |
|---|---|---|---|
| A. 16 strengths in the carrier's block state | Saved with the chunk; each cell can be checked against its neighbours; cheapest evaluation (visits only what changes) | 16 ids per other state against a cap of 64 (`V/registry/state.rs:29`), so 16 strengths × 6 facings is refused; every strength change is a journal row, a sent cell and a remesh | Allowed as a *display*, never as the engine's truth |
| B. On/off in the state, strength in server-side chunk data | 2 ids; few messages; cheap evaluation | A migration; two representations to keep in step | Later, in memory only, if the bench asks for it |
| **C. On/off in the state, strength recomputed from the sources** | 2 ids; nothing stored; a wrong state heals at the next evaluation | Reads about 2 to 4 times more cells on lines and planes, 7.6 times in a solid volume | **Recommended** |
| D. A stored network object | One read gives the value | Joining, splitting and saving to maintain; little gain when strength falls per block | No |
| E. `tell` from block to block | Exists | One tick per block, ends at 256 | No |

Option D is what [Factorio](https://wiki.factorio.com/Circuit_network) and [Vintage Story](https://github.com/anegostudios/vssurvivalmod/blob/master/Systems/MechanicalPower/MechanicalPowerMod.cs) do, for values that are the same everywhere in the network. The useful lesson from Factorio is that recomputing only on change gave up to 12 times the speed in circuit-only saves ([FFF-155](https://www.factorio.com/blog/post/fff-155)).

What on/off saves on the wire depends on the build [py, research notes]. A lone line of 15 switching off changes 15 cells either way. With a second source at the far end, it is 7 strength changes against **0** on/off changes. On a plane with one of two nearby sources off, it is 225 against 56.

### What a pack writes

The closest precedents are Bedrock's conductor, producer and consumer components ([Microsoft](https://github.com/MicrosoftDocs/minecraft-creator/blob/main/creator/Reference/Content/BlockReference/Examples/BlockComponents/minecraftBlock_redstone_producer.md)) and [Terasology's](https://github.com/Terasology/Signalling/tree/develop/src/main/java/org/terasology/signalling/components). Bedrock leaves the reaction to a script, and its event fires on placement and load too, so its community wiki calls a door-like block "currently impossible" ([Bedrock Wiki](https://wiki.bedrock.dev/blocks/redstone-components)). Mossholm's door already avoids that with its `powered` memory. The component should take that memory over. Proposed form, names to be settled in the ADR:

```ron
// A source (a lever, a button, a plate).
signal(gives: [(when: {"pressed": true}, level: 15)])

// A carrier. `lit` is a bool the file declares; the engine writes it.
signal(carries: (loss: 1, shows: "lit"))

// A reader (the door). `remembers` is a bool the file declares.
signal(reads: (
    at_least: 1,
    remembers: "powered",
    rises: [change(property: "open", action: set(value: "true"))],
    falls: [change(property: "open", action: set(value: "false"))],
))

// A repeater needs no new mechanism: it reads behind and gives in front, one tick later.
signal(
    reads: (sides: [back], remembers: "on"),
    gives: [(when: {"on": true}, level: 15, sides: [front])],
)
```

`sides` is optional everywhere, defaults to all six, and turns with the block, as `Sides::turned` does for `responds` (`E/around.rs:124-137`). The piston leaves out its front, as today. Levels combine by **maximum**, which does not depend on order. A link exists only if both blocks have a side there: Mesecons' rule, which lets two mods meet without naming each other ([internal.lua](https://github.com/minetest-mods/mesecons/blob/master/mesecons/internal.lua)). Solid blocks do not conduct, so strong and weak power are not needed.

The loader refuses a level or loss outside 1 to 15, a `shows` or `remembers` that is not a declared property, and `signal` beside `half_cell`, `branching` or `fluid`. It also refuses a carrier whose shown states differ in shape, support, push or fall. *Inferred*: that last rule guarantees that writing a carrier never drops a support or moves a body, which matters because supports are settled earlier in the tick.

The wire's arms need no new code. `connects` and `connected` already derive them, and a lever may declare the group without being `connected` itself (`V/registry/geometry.rs:83`, `C/blocks/components/rules.rs:95-100`). The limit is that arms join the four horizontal sides only.

### The algorithm and its bounds

One pure function does everything: `levels(targets, read) -> level per target`. With maximum level `L` and a loss of at least 1, a source more than `L - 1` steps from a cell gives it nothing. So:

```text
roots    = cells of this frame's records whose old or new block has a signal role
targets  = carriers within L-1 steps of a root
region   = carriers within L-1 steps of a target      (so within 2(L-1) of a root)
sources  = levels given to a cell of the region by a block beside it
fill     = buckets from L down to 1; a cell takes a level once, offers level-loss to its links
write    = targets whose shown state differs, in (chunk, local index) order, all or nothing
tell     = each reader beside a written carrier or a changed source, once, at now + 1,
           where it looks again (one with at_least > 1: beside any target)
```

The fill uses maxima only, so the result cannot depend on order. A ring cannot keep itself lit, because no old strength is ever read. [py] Against a full recomputation, this gave **no mismatch in 6,000 random flat cases and 3,000 with one-block climbs**, each changing 1 to 3 sources or carriers at once. A control that read only `L - 1` steps was wrong in 1,293 of 3,000 cases, so the double radius is necessary. The incremental alternative (remove, then re-add) was also exact in 16,000 cases of the research notes, but it needs every strength to be stored.

| Layout, `L` = 15 [py] | Cells that can change | Cells read by option C |
|---|---|---|
| Middle of a long line | 29 | 57 |
| Full flat plane | 421 | **1,625** |
| 100 roots in one 32 × 32 plane | not counted | 5,486 (one shared region) |
| Solid volume of carriers | 4,089 | 30,913 |

Network size never matters, only what lies within 28 steps. A cap of 4,096 cells per evaluation, the default of `collapse_max_cells`, therefore covers any flat build with one root and refuses dense volumes. Three settings go in `server.ron`: cells per evaluation (4,096), cells per tick (8,192) and cells written per tick (2,048). **These are starting values, not measurements.** The nearest figure in the repository is a warning: a collapse plan, also a flood over a `HashMap`, took 3.9 ms at worst on a generated jungle (`docs/adr/0045-*.md:81`), against a 16 ms budget for the whole tick at p99. A dense array over the region will probably be needed.

Evaluation belongs after `settle` and before `wake`, `schedule` and `notice` (`E/systems.rs`), so this tick's edits, pushes and falls are seen and journaled together. Carrier records are kept in a set, as `fluid_alone` is (`E/responses/frame.rs:29,221`), so that `notice` wakes no neighbour for them. The network tells its readers itself. Work past a tick's budget waits in a deduplicated queue, at least one evaluation runs each tick, and one evaluation is never split.

**Clocks are the real threat**, not large networks. An output that feeds an input always costs a tick, and reader events carry their generation, so `max_response_chain` still ends a loop. A loop through `after` is a clock by ADR 0058's design, with a 100 ms minimum. On a full plane that is 10 toggles of 421 cells a second: 4,210 journal rows a second. At 6 bytes a cell at most (two `u16` varints), it is about 25 KB/s for each client watching. The per-tick write limit bounds the total. A per-source rate limit with a visible effect, like Mesecons' overheating ([services.lua](https://github.com/minetest-mods/mesecons/blob/master/mesecons/services.lua)), can follow.

### Chunk borders and loading

An evaluation whose region touches a chunk that is not loaded should **wait for that chunk**, as rules and pushes do. Like rules, it runs only where a client holds the root's chunk. The result is then exact or absent, never a guess, and the freeze is local: it reaches at most 28 steps, less than a chunk's 32. Loading land to follow a wire, as Mesecons does ([util.lua](https://github.com/minetest-mods/mesecons/blob/master/mesecons/util.lua)), would make cost follow wire length and break INV-30.

A stop loses what was queued or waiting. The answer is ADR 0038's: never save the queue, rebuild it at load. An arriving chunk whose palette holds a signal block has its carriers and readers evaluated again, within the budget. A full plane across a chunk reads 3,180 cells [py]. Larger sets can be cut into pieces, because each target is exact on its own.

### Failure modes to write as tests first

| Failure | Expected behaviour |
|---|---|
| Pressed and released before one tick's evaluation | One evaluation on the final world; no message |
| Two sources, one removed | Cells still fed stay lit, with no dark flash |
| Ring of carriers, its source removed | All dark |
| Region over the cap | Nothing written; counted; operator told once; tried again when something near changes |
| Tick budget spent | The root waits; two changes of it make one evaluation |
| Region touches an unloaded chunk; that chunk never comes | Waits; forgotten at unload; done again at load |
| Server stopped with roots waiting | Same final world after the reload |
| No room among the modified chunks | Nothing written; retried after `revert_retry_ticks` |
| Door closing on a player | The door's change waits, as today |
| Piston pushing the carrier or lever that feeds it | Both ends are roots; ends as a clock at the pushes' pace |
| Door of two cells touching two carriers | One reader, the sides of both parts |
| Door opened by hand, then its chunk reloads | Stays open: only a change of `powered` acts |

### What it touches and what changes format

A similar component, `spreads`, took 50 files and 2,651 insertions (commit `247efb66`). The path is listed in `crates/game_server/DESIGN.md` ("Adding a block mechanism"), and four places there are seen by no compiler: the call in `settle_edits`, the one in `edit/test_game.rs`, the bounds, and `updates/chunk_tests.rs`. Sending needs one addition. Ordinary records leave as one message each (`E/outcome.rs`, closure `singles`), so signal records must use `BlocksChanged`, which holds 128 cells (`crates/game_protocol/src/world.rs:246`). They must not come between a push or fall message and its own cells.

**No format changes**: the component is `Scope::Server`, outside the registry, its hash and the snapshot (`C/blocks/packs.rs:73`). The cost to accept is one round trip: the press is predicted, the line and the door are not.

**First version**: the three roles, on/off display, `sides`, `at_least`, one unnamed channel, six-sided links, and the door and pistons moved to `reads`. **Later**: links that climb a one-block step (exact in the model), named channels, crossing wires, `shows` with an integer level, longer delays, a comparison of two inputs, an in-memory strength cache, prediction by the client.

## Free models: same vertex, separate mesh, no new format

### What exists

A free still look already works. `kelp` draws two crossed sheets with `body: false` and `moving` parts that never move, turned 45° and scaled by 1.2728 (`content/mossholm_survival/assets/blocks/kelp.ron`). Four things are missing: `offset`, refused beside `moving` (`C/appearance/moving/check.rs:38-43`); faces hidden by neighbours; a distance at which they stop; and geometry that is not a box. The limits are 8 parts per block, with 4,096 boxes and 1,024 poses across all looks (`V/appearance/moving.rs:18-26`).

Most engines studied settle on the same subset, **a cuboid that may have zero thickness, plus a rotation**. Minecraft Java allows -16 to 32 sixteenths and, since 1.21.11, free angles on three axes ([Minecraft Wiki](https://minecraft.wiki/w/Model)). Hytale has only cubes and quads, with at most 255 nodes ([plugin documentation](https://github.com/JannisX11/blockbench-plugins/blob/master/plugins/hytale_plugin/about.md)). Luanti and Vintage Story also accept meshes. A true wedge cannot be written as one cuboid, so slopes need their own drawing.

### Options

| Option | For | Against | Verdict |
|---|---|---|---|
| A. Extend `moving` parts with an offset | Smallest change; rotation and scale exist | Two table reads per vertex; stays in the terrain mesh, so no distance cut; shares 4,096 boxes with real moving parts | Keep for what moves |
| B. Real vertices on the 1/16 grid | No table; crossed planes fit | A 22.5° corner is off the grid; the normal comes from the face index | Too narrow alone |
| C. A second pipeline with a vertex of about 20 bytes | Any position, normal and UV | A second format, shader and set of tests; more memory | Only if D fails its bench |
| **D. The 12-byte vertex naming a corner in a storage buffer, in a separate mesh per chunk** | Any geometry; same pipeline; can be dropped by distance without remeshing cubes | Vertex cost of the table read unknown; one more mesh for each chunk that has models | **Recommended** |

Option D reconciles two notes. The format has room. A face-7 vertex marks its kind in a 5-bit field where 0, 1 and 8 to 24 are taken (`T/vertex.rs`, `T/vertex/part.rs`), so a free value can mean "model corner". Once the cell is written in word 0, 15 bits remain: **32,768 corners, or 8,192 quads, for all looks together**. The table holds position, normal and UV, so off-grid angles and corners outside the cell, the two reasons given for a wider vertex, no longer need one. The separate mesh, the other note's best idea, does not depend on the vertex size.

Memory is the reason to care. At 72 bytes a quad with 4-byte indices, a cross costs 288 bytes with doubled faces and 144 with two-sided quads. A quarter of the surface planted at view distance 32 would add about 311 MB with four quads per plant (computed, not measured), against a terrain mesh budget of 1.5 GB already exceeded (accepted debt 2.7 GB, `perf/budgets.json`). So: **two quads per cross, back faces drawn, cutout rather than blending, and a distance cut from the start.**

### What a pack writes

This goes in the appearance file, client side only. Lengths are written in sixteenths and turns in degrees, as for moving parts, and stored as they are: integers in 1/256 of a block and in thousandths of a degree. No NaN or infinity can get past the loader.

```ron
// The short form most plants need.
(
    textures: all("fern"),
    body: false,
    model: cross(planes: 2, width: 14, height: 16),
    offset: (sideways: 4, step: 1),
    until: 8,          // chunks; past it, not drawn
)

// The general form.
model: elements([
    (from: (0, 0, 8), to: (16, 16, 8), turn: (0, 45, 0), about: (8, 8, 8),
     two_sided: true, shade: up, faces: {front: (texture: "leaf", uv: (0, 0, 16, 16))}),
])
```

`shade: up` lights a sheet like the ground under it. Java moved from a boolean to a direction for this ([Minecraft Wiki](https://minecraft.wiki/w/Model)). `offset` uses the block hash that `Offset::at` already computes (`V/appearance/offset.rs`). Collision and selection stay boxes in the block file, so a model never changes play. Which faces a neighbour hides must be computed from the final geometry, never declared, or a pack could open holes through the terrain.

### Bounds, light and failures

The looks are data a server will send to players, so they are hostile until checked. The loader bounds file bytes, elements per look (proposal: 32), quads in total (8,192, from the vertex) and corners *after* rotation (proposal: at most half a block outside the cell). It refuses elements flat on two axes, unknown textures and nesting. The danger is per chunk, not per model: 32,768 cells of a 32-element look is 6.3 million quads. **The mesher needs a cap per chunk mesh**, past which cells are drawn as their selection boxes and the look is named in the log.

A model takes its own cell's light, flat, as boxes do today (`V/mesher/boxes.rs`). Interpolating the cell's eight corners, as [Luanti](https://github.com/luanti-org/luanti/blob/master/src/client/content_mapblock.cpp) does, is a later refinement. Other cases to test: a chunk's bounds must grow by the offset or plants vanish at the screen's edge; falling or pushed blocks must not take a new offset as they move; both meshers must call the same function, so the greedy-equals-naive proof still holds.

### Far view

In an edited column, the far view's top is the highest block that is not air, whatever its shape (`crates/game_server/src/far/edits.rs`, `column_top`). A planted flower, a wire or a slope already shows far away as a whole block. *Recommended*: a block with **no collision box** does not count as a top. The server knows this without reading appearances. The tile format does not change, but tiles already drawn would, and the generator's `feature_tops`, which counts cutout blocks (`crates/game_worldgen/src/tops.rs:25`), must follow the same rule. Whether stored rows would be rebuilt was not checked. Tinting the ground with the plant's colour, as Distant Horizons does ([Config.java](https://gitlab.com/distant-horizons-team/distant-horizons-core/-/blob/main/core/src/main/java/com/seibel/distanthorizons/core/config/Config.java)), can come later.

**First version**: `cross` with `offset`, `until`, the separate mesh, and the far-view rule. **Second**: `elements`. **Later**: an offline importer from Java block JSON, like `cargo xtask mossmeta`, and a Blockbench plugin if creators ask. Loading `.bbmodel` directly is a mistake: Blockbench itself advises against it ([documentation](https://www.blockbench.net/wiki/docs/bbmodel)).

## Slopes: a wedge is a height function

### Options

Most block games fake it. Luanti's More Blocks uses 4 boxes ([defs.lua](https://github.com/minetest-mods/moreblocks/blob/master/stairsplus/defs.lua)), Copycats+ uses 8 ([CCShapes.java](https://github.com/copycats-plus/copycats/blob/HEAD/common/src/main/java/com/copycatsplus/copycats/CCShapes.java)), and Hytale's drawn roof slopes use the hitbox type `Stairs`, according to a community dump ([roof block](https://hytale.isaacguru.com/wiki/hytale/Rock_Stone_Cobble_Roof)). Terraria, in 2D, puts the box's bottom corner on the incline ([community port](https://github.com/DreadLord025/Terrustaria/blob/HEAD/crates/tr-app/src/collision.rs)). No published integer wedge under a 3D box was found, so the design below rests on arithmetic and 2D models.

I replayed `step_up`, the speed rule and the ground snap on long 45° staircases [py]. The model has floors only: no third axis, no ceiling.

| Collision | Walk speed kept, today's rule | Sprint speed kept, today's rule | Rise per tick (units) | With "farthest candidate wins" |
|---|---|---|---|---|
| 2 boxes a cell | 100 % | 100 % | 0 to 2,048 | same |
| 4 boxes a cell | 100 % | 100 % | 0 to 1,024 | same |
| **8 boxes a cell** | **77 %** | **67 %** | 0 to 512 | 100 %, rise 512 to 1,024 |
| Wedge (research notes) | not applicable | not applicable | 588 constant at walk | 100 % |

The cause is in the code. `step_up` tries tops from the lowest and returns the first that goes farther (`S/physics/collision.rs:219-287`). With eight boxes, the next riser stands 512 units on, less than one tick's walk of 588, so the move is cut there and `hit_x` zeroes the speed (`S/physics/player.rs:628-656`). The slopes note's figure of 512 to 1,024 units per tick for eight boxes holds only with the corrected rule.

| Option | For | Against | Verdict |
|---|---|---|---|
| A. 4 boxes | Works today at full speed; inner corner fits in 7 boxes | Quarter-block jolts, for other players too; looks like stairs, since boxes are what is drawn | Usable by packs now |
| B. 8 boxes | Finer | Slow today; uses the whole budget of 8 boxes, so no corners | Not recommended |
| **C. Wedge as a height function** | Exact in `i32`; smooth; one solid per ramp | Every reader of shapes gains a case; protocol 22 | **Recommended** |
| D. Plane tests with sliding, or a physics library | General | Normals, square roots, seam cases; against ADR 0007 and ADR 0008 | No |

ADR 0008 says the controller is to be questioned "if the game needs many non-cubic shapes (slopes, half blocks)", so option C needs an amendment there.

### Data model and arithmetic

```ron
shape(collision: ramp(from: 0, to: 16))    // sixteenths, rising from front to back
// a gentle slope is two blocks: ramp(from: 0, to: 8), then ramp(from: 8, to: 16)
```

`ramp` becomes a third form of `ShapeSpec` beside `full`, `empty` and `boxes` (`C/blocks/shapes.rs:65`). In the engine, `Shape` keeps its box list and gains an optional ramp, so a full cube still costs one comparison. Outer and inner corners are the minimum and maximum of two ramps, and add no mathematics.

The floor under a body is the ramp's height at the body's **highest contact corner**. With positions relative to the cell, all products stay under 16.8 million:

```text
height at x       = h0 + ceil((x - x0) * (h1 - h0) / (x1 - x0))
farthest x at y   = x0 + floor((y - h0) * (x1 - x0) / (h1 - h0))
```

`div_euclid` gives both roundings; a plain `/` is wrong for negative values. The two formulas always agree on whether a body stands on the ramp or is stopped by it, and agreement is what prevents jitter. [py, research notes] Over 300,000 cases the height was never under the true one and less than one unit above. Over 24,000 walks with cells shuffled every tick, the result never changed and nothing was entered. Using the centre of the feet instead would sink the body 0.3 block into a 45° slope.

Three rules complete it. **Climbing**: the rise a ramp gives is bounded by the horizontal move times the grade, not by the step height. `step_height` belongs to each body (`body.walk.step_height`), so a pack's body with none could otherwise never climb, and a body faster than 2,304 units a tick would stop dead at 45°. Vintage Story's pre-release separates the two in the same way ([BehaviorPlayerPhysics.cs](https://github.com/anegostudios/vsessentialsmod/blob/master/Entity/Behavior/BehaviorPlayerPhysics.cs)). **Descending**: the ground snap must reach at least the same distance. Without the snap, the research notes' model had the body in the air for 53 of 65 ticks. **Speed**: the horizontal speed stays unchanged on a walkable slope, which needs no square root. Up to 45° is walkable; steeper is a wall from the side and a floor from above. Sliding waits.

### What it touches

| Reader | Rule for a wedge |
|---|---|
| `clamp_axis`, `collect`, `overlaps_solid`, `block_collides` (`S/physics/collision.rs`) | A ramp beside the boxes, with exact tests; full cube still tested first |
| `step_up` | The ramp's height at the target joins the candidates; the farthest wins, then the lowest |
| `hit_on`, `hit_in` (`S/edit/resolve.rs:507-548`) | They require a hit on a box's plane, so an aim at the incline would be refused: accept a point on the incline, reported as `PosY` |
| Aim ray (`V/spatial/raycast.rs`) | Clip by the inclined plane; still one of six faces, so the edit message keeps its form |
| Placement on a body (`S/edit/writes.rs:257`), plates (`E/responses/bodies.rs:118`) | Exact test, not the bounding box |
| Support, light, cave sight, face hiding | Bottom and tall back full; flanks and incline hide nothing. They read whole-face bits: no change |
| Mesher | Its faces (two are triangles) in one function shared by both meshers; the incline needs its true normal, through the same table as models |

A wedge drawn through that table is why free models should come first.

**Formats.** A shape is hashed as a count then six bytes a box, with no tag (`C/content_hash.rs:338-346`), so a wedge changes the layout: `CONTENT_HASH_VERSION` 18 to 19, `PROTOCOL_VERSION` 21 to 22, the snapshot, the golden bytes and the pins. Stored chunks are untouched. If "farthest wins" is applied only where a ramp is present, existing trajectories do not move and only a new golden leg is added. Applying it everywhere also repairs fine staircases, but may move the existing legs.

**Failure modes to test first**: ramp to ramp and ramp to block, both ways; ridge and valley; entering by the flank; diagonal entry into corners; a low ceiling over a ramp; a ramp placed on a player; an unloaded chunk at the top; negative coordinates; very fast bodies; shuffled cells; and, as a property, never inside the exact solid.

**First version**: the straight ramp with any whole `from` and `to`, four facings, drawn with its true normal. **Second**: outer and inner corners, reusing how stairs form theirs. **Later**: ceiling ramps, sliding, hiding equal flanks, slopes in world generation (a memory risk).

## Where the notes disagree

| Question | Positions | Retained, and why |
|---|---|---|
| Where strength lives | 16 states; on/off with strength in saved chunk data; on/off with the limit kept in the rule | Recomputed, not stored. A note calls stored interiors consistent at load, but that fails if a root was waiting when the server stopped, as events are not saved |
| Loss per block | Default 0 (a plain boolean); always at least 1 | At least 1. It is what bounds every evaluation |
| Unloaded edge | Carries nothing; keeps the last strength; waits | Waits. Keeping the last strength left the near side too low in 411 and too high in 749 of 6,000 cases until the chunk returned [py] |
| Over the cap | Nothing past the cap; refuse all | Refuse all. A partial result would depend on the walk |
| Eight-box slopes | "Work today"; lose speed | Both true: they load and climb, at 67 to 77 % speed [py] |
| Climbing a ramp | Through `step_up`; a separate pass | The rise has its own bound, not the step height |
| Model vertices | 12 bytes with a corner table; a wider vertex in its own mesh | 12 bytes *and* its own mesh |
| Cost of a flood | "No figure exists" | One does, for collapses: 3.9 ms at worst, ADR 0045 |

## What to measure, and what only the owner can decide

**Never measured**: the Rust cost of an evaluation per cell; the client's cost of remeshing the chunks a line crosses; the journal under a clock; the vertex cost of table reads; frame time with dense plants; the cost of a wedge in the sweep. **Only tried in Python**: exactness of the signal recompute, every cell count above, the wedge's arithmetic and seams in 2D, and the speeds on staircases. The third axis, ceilings and moving bodies were tried nowhere.

| Part | Measure before accepting | Alarm |
|---|---|---|
| Signal | Bench of 57, 1,625 and 4,096 cells; load test with 100 clocks; journal rows per second; client remesh of a 15-cell line and a full plane | New budget per evaluation; `server-tick-p99` 16 ms |
| Models | `fly-bench` with a quarter of the surface planted: parts, corner table and wide vertex compared | `client-frame-p99-vd32` 20 ms (debt 30); `terrain-mesh-memory-vd32` |
| Slopes | `sim-players-flat` unchanged; a new `sim-players-slopes`; the golden trajectories | 4,000 µs per 1,000 players |

| Decision for the owner | Recommendation |
|---|---|
| Do packs see a strength, or only on/off? | On/off first; integer display later |
| Range of 15 blocks, then a repeater? | Yes; the cost grows with the square of the range on a plane |
| May wires climb one-block steps in version 1? | Better to include it if the bench allows. Without it, a floor wire cannot follow terrain |
| Does the rule "a component comes with every parameter from its first version" (`docs/specs/block-components.md`) apply here? | Fix the full list of names in the ADR; refuse the unbuilt ones by name |
| Is evaluation order a public promise? | Yes, written in the ADR |
| A machine near unloaded land waits: acceptable? | Yes, as in ADR 0058 |
| Do plants stop counting as far-view tops? | Yes, knowing that far pictures change |
| Correct `step_up` everywhere, or only near ramps? | Only near ramps first; everywhere as a separate change with the goldens reviewed |
| Is 45° the steepest walkable slope, at constant horizontal speed? | Yes; 45° is the default in [Godot](https://docs.godotengine.org/en/stable/classes/class_characterbody3d.html), [Rapier](https://github.com/dimforge/rapier/blob/master/src/control/character_controller.rs) and [Vintage Story's pre-release](https://github.com/anegostudios/vsapi/blob/master/Math/CollisionTester.cs) |
| Protocol 22 for wedges | Group it with another protocol change if one is near |
| Named rules in a pack file (open in ADR 0058) | Close the point: `reads` removes the only repetition found |

## Conclusion

The three features look like one request but carry very different risk. A signal is mostly a question of *when to look*: the engine already has the queue, the budgets, the load-time rebuild and the batches, and lacks only a function that reads 28 steps at once. The less obvious result is that storing the strength, which every redstone-like design takes for granted, is an optimisation here rather than a need. Starting without it means there is no saved value that can be wrong, and a cache can be added behind the same function if the bench asks for one.

Slopes are the opposite case: little code, but every reader of a shape is involved, and client and server must agree to the unit. The eight-box shortcut shows why the seam tests come first. It loads, it climbs, and nothing would have reported that a third of a sprinter's speed was gone.
