---
status: Accepted (2026-12-23)
date: 2026-12-22
decision-makers: project owner
consulted: Claude agent (research `reports/Optimized Minecraft style water.md`, notes `research_notes/Optimized Minecraft style water/`)
---

# ADR-0047: Fluids live in their own chunk layer and flow by budgeted scheduled events

> Supersedes ADR 0017 (static water, Proposed, never built). The owner's choices of 2026-12-22 are recorded in "Decision": a separate fluid layer, the flat sky cap first, lava shipped with water, fast draining.

## Context and problem statement

The world has no fluid. `sea_level` only picks shore blocks, so the seas are dry sand basins. Several planned steps wait on water: mangroves (forests F5), flooded caves (C11), underwater plants (G4), liquids in a partial cell (audit D04-1, D06), and the shader packs.

The owner wants water "in the same style as Minecraft, but better optimised". That means Minecraft's levels, flow, infinite sources and swimming, without Minecraft's fluid lag. MC-135289 has been open since 1.13: removing water there costs 81 ms per tick, with peaks over 150 ms. The cause is bursts of rescheduled cells under one global cap, not still water.

ADR 0017 chose water that never flows, as an ordinary block. It also names a game block (`core:water`), which ADR 0039 now forbids in engine text. Several questions must be settled before any code: how a fluid is stored beside blocks, how flow is scheduled and bounded under ADR 0029, what goes on the wire and to disk, how the client draws and swims in it, and what a pack declares.

## Decision drivers

- **Server cost follows player activity** (ADR 0029, INV-30). Still fluid costs nothing. A flood costs a bounded budget per tick and slows only its own chunks. Nothing sweeps the loaded world, and there are no random ticks.
- **Minecraft's feel**: 8 levels, down first, a slope search, renewable sources, a current that pushes, swimming. The owner judges the result in game.
- **Data-driven and engine-neutral**: a pack declares any fluid (the survival pack's water and lava, a mod's own). The engine names the mechanism (`fluid`), never the content (INV-16, ADR 0039).
- **Any block can be flooded**: fences, slabs, stairs, plants and mangrove roots stand in fluid without a state per pair (ADR 0033 decision 4 refused a `waterlogged` property).
- **Deterministic prediction**: swimming is predicted and replayed (ADR 0007, 0008). Fluid contact must read the same data on client and server.
- **Video memory and frame time** (4 GB target, 32-chunk view): a sea must not cost per-cell geometry.

## Considered options

Representation:
1. A fluid as an ordinary block in layer 0 (ADR 0017's choice, with flow added).
2. A fluid in ADR 0036's second layer.
3. **A third, sparse fluid layer per chunk.**

Flow:
- a. Static fluid only (ADR 0017).
- b. Minecraft's scheduled ticks under one global cap.
- c. **Scheduled events per chunk under a fair, per-tick budget, paused outside observed chunks, rebuilt by a scan at load.**
- d. Finite volumetric fluid (Terraria, Dwarf Fortress).

## Decision

Chosen options: **3 and c**.

### Representation: the fluid layer

- A fluid is a block type of a pack carrying the `fluid` trait. Its states are ordinary registry states, so the palette, codec, content hash, tags and ADR 0037's removal of missing content apply unchanged. The registry marks those states with the `LIQUID` flag, which takes bit 5 (reserved for it since ADR 0017) and joins `BlockFlags::KNOWN`.
- `VoxelWorld` gains a fluid layer beside the second layer: an optional `ChunkStorage` of fluid states per chunk.
  - A dry chunk pays nothing.
  - An ocean chunk is a uniform fluid layer over a uniform air layer.
- **One rule decides which (block, fluid) pairs may share a cell**:
  - air holds any fluid;
  - a block holds one only if it declares `holds_fluid`;
  - a block whose collision is the full cube never holds one;
  - layer 0 and the second layer never hold a `LIQUID` type.
- Placing a block into a fluid cell keeps the fluid when the block holds fluid, and displaces it otherwise. Breaking a block leaves its fluid in place.

### What a pack declares

- **The `fluid` trait** generates two reserved properties: `fluid_level` (0 to 7, 0 being a source) and `fluid_falling` (a bool). That makes 16 states, under the 64-state cap, of `Shared` scope. The trait carries three groups of fields:
  - **Spread** (server scope):
    - `spread_delay_ms`, plus `drain_delay_ms` for draining: the owner's choice of 2026-12-22 is that unfed flowing fluid drains faster than it spreads;
    - `reach` (1 to 8), `drop_off` (levels lost per cell), `slope_search` (cells searched for a way down; 0 spreads evenly);
    - `renewable { min_adjacent_sources, needs_support_below }` (or absent).
  - **Motion** (shared, read by the predicted controller), in per-second units: retention, swim acceleration, sink, current push, swim-up and sprint retention. Content load converts them once to the 30 Hz fixed-point constants, with integer roots and no `powf` (ADR 0007).
  - **Consequences** (server scope), named by mechanism: breathable or not, contact damage, ignition, extinguishing, fall-damage reset. They are parsed and validated now, and act once health and fire exist.
- **The fluid's appearance** (ADR 0022) declares its render bucket (translucent or opaque), its still texture and frame rate, its fog colour and its fog distance. No new flag bit is spent on this.
- **A block-side `floodable` component** says what fluid does to a block it reaches: blocks it, washes it away, destroys it, or holds it.
- **A pack-level interaction table**: (fluid tag, which side touches, other fluid tag or block tag) → the block written. It covers mixing results for any pair of mods.

### Flow: scheduled, budgeted, observed, rebuilt

- **The rules are Minecraft's**, read from the fluid's data. A cell tries to flow down first. Otherwise it spreads toward the nearest way down within `slope_search` cells, or in all four directions when there is none. A cell loses `drop_off` per cell. Renewal follows the `renewable` rule. A flowing cell takes its level from its neighbours, so an unfed one drains, after `drain_delay_ms`.
- **Scheduling**:
  - Each chunk with pending flow holds an ordered, de-duplicated set: due tick → local cells, kept in a `BTreeMap`, so the order is deterministic.
  - Only three things schedule a cell:
    - a block or fluid change next to it, hooked where `FrameEdits::record` updates the sky;
    - its own change, which notifies its neighbours;
    - the catch-up at load.
- **Budget**: a `server.ron` setting `fluid_updates_per_tick` (with a ceiling), dealt round-robin over the chunks with due work, plus a per-chunk cap. Overflow stays pending, never dropped. Backlog is attributed to the player whose edit seeded it, for rate limits and telemetry. Flowed cells respect `max_modified_chunks` the way support breaks do. Default values come from a bench of a broken dam, never from a guess.
- **Observation**:
  - Flow runs only in chunks held by some player's streaming window. Elsewhere it stays pending and frozen, and resumes under the same budget when a player comes near.
  - Flow never loads a chunk. A cell whose neighbour lies in an unknown chunk neither flows into it nor drains toward it: it is parked with ADR 0038's machinery.
- **Persistence of pending flow**: none. A pure `scan_fluids`, beside `scan_supports`, runs in the acquire task. It lists the cells whose state differs from what their neighbours imply and feeds them to the catch-up, as ADR 0038 does for supports. Every flowed cell is journaled with its tick, in the same transaction as the cell changes.
- **Generation writes only still fluid.** A test proves that no generated fluid can flow. The first sea fills air at or below `sea_level`, only in columns whose terrain top is below it. It is an optional `worldgen.ron` setting naming the fluid by id (`None` behaves as before).

- **Amended by ADR 0052 (Proposed, agreed with the water work on 2026-12-22).** The per-chunk queue above is ADR 0052's shared scheduler of scheduled block events, kind `flow`; the rules of this section stand. What the agreement fixes:
  - `fluid_updates_per_tick` is `flow`'s sub-cap inside `scheduled_events_per_tick`, validated at most that budget, so a flood never starves a revert or a growth stage in its own chunk (a flow event costs a slope search and up to five writes, a revert one read and one write).
  - A `flow` entry's expected state is the cell's fluid type, not its level: firing re-evaluates the neighbourhood, as Minecraft checks only the fluid type of a scheduled fluid tick. Only cells holding fluid are scheduled; air next to fluid fills from its neighbour's event.
  - Scheduling a cell already owed a `flow` keeps the earlier due tick and takes the new expected state, so the merge never makes a live entry stale.
  - Every write to the fluid layer goes through one server function that schedules the cell and its neighbours (frozen where unobserved, parked where unknown). A proptest proves it: once the queue drains after any edit sequence, `scan_fluids` finds nothing.
  - Pack delays stay in milliseconds and are converted to ticks at load; due ticks count ADR 0052's world clock.
  - The block components plan builds the scheduler (its K8) with a `flow` stub that W7 fills; if W7 comes first, it builds it in ADR 0052's shape.

**As built at water step W7 (2026-12-22, before ADR 0052's scheduler)**, in `game_server`'s `edit/flow` (`flow.rs` the rules of one cell and the scan, `flow/schedule.rs` the turns to come, `flow/frame.rs` the tick):

- The schedule lives in memory, in ADR 0052's shape: per chunk, cells in due order, each once, the earlier turn kept, served round-robin. When the shared scheduler comes, `flow` moves into it; the rules do not change.
- **No per-chunk cap on what waits, and no attribution of a backlog to a player.** A chunk holds each cell at most once, so its queue is bounded by its 32,768 cells, and the budgets bound the work: `fluid_updates_per_tick` (256), `fluid_updates_per_chunk_per_tick` (32) and `fluid_borders_per_tick` (16, each worth 512 cells read: a border is read over several ticks when it holds more, full audit A27). Pouring is an admin's command until buckets exist; attribution comes with them.
- **Not seeded by the player who poured**: a cell that flows into a chunk nobody modified counts against the global `max_modified_chunks`. Past it the turn comes again a second later.
- A block never forms in a cell a player's body is in: that turn too comes again.
- **An unloaded cell is unknown, never a wall.** A cell whose next move hangs on one (the cell below it, or a way down within its slope search) writes nothing: a fed fluid stays, so a guess would be for good. Instead of a parked list, two chunks **meet** once both are loaded, under their own budget, the 13 pairs of a chunk's 26 neighbours included: the cells of each that may depend on the other are judged again. Two chunks as generated never meet: nothing generated flows (unless the content changed since the world was made: ADR 0038's implementation notes, and the amendment of 2026-12-25 below).
- **A block or a source that comes or goes also tells the fluid within the slope search of it**, 64 such changes a tick, so a settled world owes nothing when it loads back (proptest). Minecraft tells the six neighbours only.
- **What a reaction gives must stay by itself and keep fluids out**: a block with `floodable`, `requires_support` or `holds_fluid` is refused at load, since the reaction would come again for ever.
- **Measured** (`measure_floods`, by hand, optimised with debug assertions, the owner's machine): a dam 96 cells long and 12 deep, 0.4 ms a tick median and 6.5 ms at most; 144 springs at once, 0.5 ms median and 8.6 ms at most, of a 33 ms tick. Optimised without assertions (profile `profiling`, 2026-12-22): 0.34 ms median and 4.7 ms at most for the dam, 0.41 ms and 7.0 ms for the springs. The default budget stands.
- A pack writes what two fluids make in the `reactions` of the fluid that turns (`with`, `side`, `state`, `gives`), at most 16, and which blocks a flow washes away with `floodable` (any fluid, or those it names). The first reaction that fits wins.
- **Richer reactions** (step W11, the owner's request of 2026-12-22): a row also reacts with a block (`with`), turns its own cell or the other's (`turns`), gives a block or a fluid's source, one or several drawn by weight, and may wait until the contact has lasted `delay_ms`.
  - A row whose `with` is what it gives, with a delay, makes a flow harden cell after cell. A block that looks half hardened is a block of its own with the `timed` component (ADR 0053), given by a row: the flow keeps no state between fluid and block.
  - A contact is counted in memory only: a restart or an unload counts it anew. The fluid flows on meanwhile.
  - Every chain of reactions ends: the loader refuses a cycle between types, across packs, and a fluid given in place of a flow (it would run dry and the first flow in again).
  - A settled fluid that touches a block it reacts with, both as generated, waits for a change beside it, as all generated fluid does.
  - What a row draws comes from the cell, the tick and the count of turns: server only, no secret, not reproduced by a replay.
- `/pour <fluid>` and `/drain [radius]` ask the flow for writes (capability `mossholm.fluid`, a cheat): one path writes the fluid layer.
- The messages of a tick's flow are, per chunk, runs of at most 128 cells in revision order (`FluidsChanged`), and one `BlockChanged` for each block it makes or washes away.

### Wire, persistence and the client

- **Protocol**: `ChunkData` gains a trailing optional fluid payload, and `WorldToClient::FluidsChanged { chunk, revision, cells }` is appended. Above a threshold, a re-sent chunk replaces a long batch. No new channel. `PROTOCOL_VERSION` 14 is still unreleased, so the change folds into it if it lands first (INV-06: changelog, goldens).
- **Persistence**: a new migration adds the fluid layer to the `chunk` rows and a fluid column to `chunk_edits`. Restore replays the three layers. `world-check` and ADR 0037's removal see the layer.
- **The client never predicts flow.** It applies fluid changes like block edits, and the shared resolver predicts a player's own placement into fluid.
- **Rendering**:
  - Translucent fluids go to a third terrain bucket with a blended material. There is no order-independent transparency: Bevy 0.20.1's OIT panics with MSAA and needs about 95 MiB at 1080p.
  - Each chunk's translucent quads are ordered in the index buffer at mesh time, by facing and plane distance, because Bevy sorts transparent meshes per entity and never per triangle.
  - Opaque fluids (lava) use the same fluid meshing in the opaque bucket.
  - Faces between two cells of the same fluid are never drawn. Still tops of equal height, tint and light merge greedily, which is the saving Minecraft never made.
  - Sloped tops of flowing cells take a per-cell path.
  - Per-fluid data comes from a storage buffer indexed by block id. Animation reads the shader's time.
  - The surface is visible from below.
  - The aim ray passes through fluid.
  - The fog changes when the eye is in fluid.
- **Swimming**:
  - A pure `fluid_contact(world, registry, aabb)` feeds a third branch of the controller, beside fly and walk. `JUMP` swims up, `SNEAK` sinks, `SPRINT` sprint-swims, and a kick replaces step-up when leaving fluid.
  - A fluid cell in an unknown chunk freezes the move, as unknown solids do.
  - Breath, drowning and the fall-damage reset are server consequences and are not predicted.
  - ADR 0008 is amended at that stage, with replay tests.
- **Light** (ADR 0042):
  - Fluid cells feed the client's light engine: a fluid's `light` component (lava) emits from the fluid layer.
  - The sky passes through fluid under the fluid type's flat `sky_cap`. Per-cell attenuation, as Minecraft does, is decided only after an ocean scenario in the light benches (the owner's choice of 2026-12-22).
  - The server's sky masks do not change, since a fluid blocks no sky.

### Lava now

The survival pack ships two fluids from the first content stage (the owner's choice of 2026-12-22):
- **water**: translucent, renewable, fast draining;
- **lava**: opaque, slow, losing two levels per cell, not renewable, emitting light.

The interaction table writes their mixing results once flow exists. Lava's damage and ignition are declared and wait for health and fire.

> Summary: in the context of a world that needs seas, rivers and flooded caves played like Minecraft, facing Minecraft's burst lag, the ban on naming game content in the engine and the need for any block to stand in water, we decided for pack-declared fluids in their own chunk layer, flowing by Minecraft's rules through a per-chunk scheduled queue under a fair per-tick budget, only where players observe, rebuilt by a scan at load, drawn as merged translucent quads and swum in through a shared fixed-point contact. We accept a storage, wire and persistence change as wide as ADR 0036's, and a flow speed bounded by the budget during large floods.

### Fluid above the sea (amendment of 2026-12-23, `docs/specs/worldgen.md` steps R2 and R3; Proposed)

- **A level per block column** (`Column::level`) replaces the single sea level: everything that asked the sea level asks the column.
- **Generated fluid may flow in shape, never in time.** Where a course steps down, the generator writes the flowing and falling states the flow would have settled on, so INV-33 holds unchanged: nothing is scheduled, no tick is spent.
- **Damage is not healed.** A ramp or a fall a player disturbs flows like any other fluid; a course is not refilled from upstream, and never runs dry either, since each of its cells is a source.
- **A course may hold another fluid than the sea** (`courses.fluid`, 2026-12-24, step M4), or none. It then ends against a bank one column before the sea, so that nothing generated has a reaction owed.

### Which worlds distrust the fluid they generated (amendment of 2026-12-25, audit MONDE-01; Accepted by the owner and built the same day)

**Before.** A world distrusted its generated fluid when the hash of its block registry differs from the one it was made with (`creation_content_hash`). It is the test ADR 0038 needs for supports, reused as it is for fluids, and it is wrong for them both ways:

- *It says yes too often.* Any block a pack or the game adds changes the hash, for good. Every wet border of two generated chunks is then queued at each load, for a sea nothing has set in motion.
- *It misses what does set fluid in motion.* The hash covers the registry, which clients also hold: shapes, `holds_fluid`, how a body swims. `spread`, `reactions` and `floodable` are the server's own data and are not in it. A pack that only lowers `drop_off` leaves the world trusting land whose ramps no longer rest.

**What it costs today is bounded.** The generated borders come after the changed ones, within `fluid_borders_per_tick` and `max_waiting_fluid_borders`, and a chunk that unloads takes its own away. Computed, not measured: 16 players exploring make about 1,000 borders a second, which the budget absorbs; the queue would grow past about 75 to 100 players who all explore. What is lost first is the check itself, where players move fastest.

**Options.**

1. *Change nothing.* Bounded, but the budget goes to borders that owe nothing, and a changed `spread` stays unseen.
2. *Compare today's `spread` with `fluid_spread` of `world.ron`.* About a day. It records `drop_off` and `renewable` only: a changed `slope_search`, reaction, `floodable` or shape would be missed, and the last two are caught today.
3. *A fingerprint of what the flow reads of the blocks the world generates.*

**Recommendation: 3.**

- When the world is made, the server hashes, for each block and fluid type its frozen generator settings name, in name order and state by state: whether fluid fits its cell and which faces stop it, its `floodable`, and for a fluid its `drop_off`, `slope_search`, `renewable` and `reactions`. Delays are left out: they say when a fluid moves, not whether it does.
- The settings are frozen in `world.ron`, so the list never changes: an added block leaves the fingerprint alone, a changed one that the land is made of does not.
- A reaction names other blocks. Those the land never holds do not matter, but the row is hashed as written: a needless yes costs what every yes costs today.
- It goes in the world's metadata under a key of its own, beside `creation_content_hash`: no migration, no change of `world.ron`, nothing on the wire.
- The world distrusts its generated fluid, interiors and borders, when the fingerprint of the day differs. Supports keep ADR 0038's test: they cost a lookup a block, no queue.
- A world without the key records it at its next opening if its content is still the one it was made with; otherwise it goes on as today.

**As built.** `game_content::fluid_rest_hash` hashes it; `world_meta` keeps it as `fluid_rest_hash`.

- *The names* are every word of the frozen texts that is a block type's name, not a list the generator gives: no place of the settings can be forgotten, and one name too many (a comment's) costs a check that finds nothing.
- *The states* are told by their properties, not by their ids or their block's name of the day: a renamed block changes nothing.
- *Two flags* where there was one: `SavedBlocks::judging_generated` (supports, ADR 0038's test) and `SavedBlocks::distrusting_fluid`. The second also makes a generated chunk's own fluid cells be looked at, off the tick, as a saved chunk's are; before, only its borders were.
- *What a world learns* is hashed with the spread recorded in its `world.ron`, by which its generator lays fluid, not with the packs' of the day. For a world made before the fingerprint, reactions, `floodable` and `slope_search` changed before it was learnt cannot be told.
- *A land of two generators* (ADR 0020, amendment of 2026-12-25) is distrusted whatever its fingerprint.

**Accepted risk.** A change of the flow's own code is seen by neither test: it asks for a `GENERATOR_VERSION` bump when generated fluid no longer rests (`no_generated_fluid_can_flow`).

### Fluids carried (amendment of 2026-12-27, `docs/specs/item-components.md` step C3; Proposed)

An item's `pours` names the fluid it holds, the item it is once empty, and what is heard. The empty item says nothing of it: every fluid that some full item names it for, it takes, so a mod's fluid goes in the game's empty item with one file. Two full items for one fluid and one empty item are refused at load.

- **Two edits**, appended to `Edit`: `Scoop { cell, expected }` and `Pour { against, face, fluid }`. They name a cell and a fluid state, never an item: the server uses the stack it counts in the slot selected, as for `worked` (ADR 0041), and refuses what that item does not hold or take (`NotCarried`). Both sides follow one function, `game_sim::resolve_poured`.
- **A whole source only.** A flow is never taken, and `expected` that is no longer there is refused, so that a source asked for twice in a tick is given once.
- **Where it goes**: the cell aimed at, if the fluid may share it, or if it is replaceable or washed away by that fluid; else the cell across the face. A source of the same fluid is passed over; a flow, or another fluid, gives its place. A part of a block of several cells is never poured into: such a block goes whole. The two do not react there: what is around does, by its own rules.
- **It is an edit like any other**: reach, rates, caps, areas, the right to build, journal. A mod's scripts and the areas see a break of the fluid when it is taken, and a placement when it is poured.
- **The exchange is in the tick's transaction** with the fluid. One of a stack becomes the other item in its own slot when it is the last, else where there is room, and without room the edit is refused (`NoRoom`) before anything changes. The client does not count the room: it predicts, and is undone.
- The table travels with the recipes in the registry snapshot (`CONTENT_HASH_VERSION` 30), with what each fluid washes away, which only the server knew. The sounds are the server's alone.
- What a mod keeps on the item is lost when it becomes the other, as when one is consumed.
- An item that pours places no block, holds no stacks and does not wear; the empty one, and a full one that is not consumed, wait for no `cooldown`.
- Not built: an amount on a stack, a fluid taken from or put in a block that stores it, creatures that are carried.

### Consequences

- Positive:
  - A loaded ocean costs the server nothing, and its far geometry is a few quads per chunk.
  - A flood costs at most the budget and slows only its own chunks, so a water lag machine saturates its own share.
  - A mod adds a fluid as one block file, one appearance and interaction rows, with no engine change.
  - Mangroves, underwater plants and submerged fences need no new representation.
- Negative:
  - About thirty files change across storage, codec, `VoxelWorld`, the padded mesher sample, persistence, the wire and client pending edits, as ADR 0036 did.
  - A new migration.
  - `CONTENT_HASH_VERSION` 5.
  - Existing worlds are refused when `worldgen.ron` gains a sea (the unpublished-worlds policy).
  - Water gravity and the minimum push sit near the controller's velocity unit (4 to 6 % rounding): a finer sub-unit or tuning by feel at the swimming stage.
  - Flow speed under a large flood depends on the budget, so a big dam break may advance slower than Minecraft's.
- For agents and the code:
  - `BlockFlags::LIQUID` (bit 5) joins `KNOWN`. ADR 0033 decision 7's text is corrected: bit 7 is `CUTOUT`, and `CONNECTS` was never a flag (connection groups travel with block types).
  - The engine's words are `fluid`, `liquid`, `flow`, `level`, `source` and `swim`. `water`, `lava`, `ocean`, `river` and `ice` stay in pack files and tests (`cargo xtask engine-names`).
  - A new invariant, after INV-30: generated fluid is still, and flow never loads a chunk nor runs outside observed chunks.
  - `docs/GLOSSARY.md` gains fluid layer, fluid state, `floodable`, pending flow and fluid contact.
  - The plan and its stages are in `docs/specs/water.md`.

### Confirmation

- **Data and storage**: validation tests per field. The pair rule's tests. Same-fluid culling: a 2×2×2 block of fluid in air gives its 24 outer faces in both meshers and the oracle. A deep uniform ocean chunk is meshed as empty.
- **Generation**: the "no generated fluid can flow" sweep; goldens unchanged with `sea: None`.
- **Server flow**:
  - a divan bench of a broken dam and a poured cave sets the budget's default;
  - a flood load-test scenario (ADR 0030) shows the tick's p99 within budget;
  - idle seas show zero flow work in the metrics;
  - a flood stopped mid-way (unload, restart, a kill at a failpoint) resumes to the same settled state as an uninterrupted one.
- **Swimming**: terminal-speed tests against Minecraft's speeds per second (swim 2.0, sprint 4.0, current 1.39 blocks/s), the ledge exit, the freeze on unknown fluid, replay determinism.
- **On the real binary**: the owner's look in game.
- **Would call the decision into question**: the fluid layer's memory or encoding cost on coast chunks; a bench showing flow under the per-chunk cap too slow to feel like Minecraft; a translucent sorting artefact the mesh-time order cannot fix.

**As built at water step W8 (2026-12-22)**, the running fluids' look:

- A surface leans between corner heights, each the weighted mean Minecraft takes over the four cells around the corner, rounded to the packed vertex's sixteenth of a block. Level faces still merge: a still sea stays one quad a chunk.
- Under a ceiling (2026-12-24, asked by the owner): a source or a fall under a block that covers it reaches it wherever no open surface and no open cell meets the corner, and such a surface is not drawn. Minecraft leaves a film of air there, seen under every wide block of a sea. A fluid beside open water keeps its level, so nothing rises around a block that lies on the sea.
- A fluid's look names a second texture, `flow`, for its sides and for a surface that runs, turned to one of 16 directions. The direction fits the packed vertex by a seventh face value and the occlusion bits a fluid leaves unused: no byte more a vertex.
- The textures stand still until block textures are animated (ADR 0022 stage C, the block components' session); a flow texture is painted running down, so an animated strip needs nothing more here.

**Measured at water step W9 (2026-12-22)**, light under a fluid (`ocean_arrive` in `benches/light.rs`: a sea's surface chunk arriving, 20 cells deep):

- The flat `sky_cap` cost 1.39 ms, each capped cell lit by the flood. The column fill now goes on through capped cells, their even level coming from the chunk above too: **0.39 ms**, against 0.28 ms for the same ground dry, the light unchanged (the oracle's proptest, seas included).
- A level lost per cell of depth, Minecraft's rule, costs the same 0.39 ms: the fear that it defeats the sky's fast path does not hold once that path takes a level per cell. The choice is one of look alone and **the owner's**: the flat cap stays until then. (Measured with a cap per depth; the rule itself, an amount per fluid in its pack, is not built.)

## Pros and cons of the options

### 1. A block in layer 0
- Pro: no new storage, no migration; every reader already sees it.
- Con: nothing can stand in fluid; a `waterlogged` state per block multiplies states (refused by ADR 0033); mangroves, underwater plants and D04-1 would force the migration later.

### 2. ADR 0036's second layer
- Con: it competes with a mixed slab pair for one slot, and `normalize_cell` admits only two half-cell halves. Ruled out by ADR 0036 itself.

### 3. A separate fluid layer
- Pro: any block can be flooded; dry chunks pay nothing; fluid states reuse the whole registry machinery. Bedrock, Vintage Story and Hytale do the same.
- Con: the wide change listed in the consequences.

### a. Static fluid
- Con: not the feel the owner asked for; walls of motionless water at a dug edge.

### b. Minecraft's global scheduled ticks
- Con: one global cap (65,536 a tick in Java) lets one flood stall everyone; bursts reach 81 to 150 ms per tick.

### d. Finite volumetric fluid
- Con: settle passes, roaming single-level puddles and duplication bugs (Terraria, Dwarf Fortress), which become exploits on an authoritative server; not Minecraft's feel.

## Open points and references

- The default budget, the per-chunk cap and the drain delay come from benches and the owner's test in game.
- Measurements before deciding: per-cell light attenuation (an ocean scenario in `benches/light.rs`), and dynamic re-sorting of translucent quads (only after an artefact is seen).
- Done at W10a: flooded caves (C11), as still bowls declared by the pack rather than an aquifer grid (`docs/specs/water.md`). Later: rivers from ADR 0016's coarse map, freezing and melting as catch-up rules (never random ticks), a swimming pose and its hitbox.
- Research: `reports/Optimized Minecraft style water.md` and its notes; ADR 0017 (superseded), 0029, 0033, 0036, 0037, 0038, 0042, 0044, 0046.
