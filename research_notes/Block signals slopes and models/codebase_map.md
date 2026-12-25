# Codebase map for a block `signal` and for shapes beyond boxes

Read on branch `content/signal` (HEAD ec9eab43), 2026-12-25. Reading only: nothing was built, run or measured. Paths are relative to the worktree root, shortened as: `E/` = `crates/game_server/src/edit/`, `C/` = `crates/game_content/src/blocks/`, `V/` = `crates/game_voxel/src/`, `S/` = `crates/game_sim/src/physics/`, `T/` = `crates/game_client/src/terrain/`. "Findings" are read in the code or in an ADR; anything deduced is under "Inferences".

## 1. How a block change becomes a judged `responds` rule, and which propagation can be reused

### Takeaway
A change is a record of the frame. The last settling step (`notice`) tells the block itself and its six neighbours, and they are judged at the next tick, so a line of blocks costs one tick per block and stops at 256. No code evaluates a network of signals; the nearest "whole structure in one event" code is the collapse flood (`E/collapse.rs` `plan`) and the push gather (`E/pushes.rs`), not the fluids.

### Cited Findings
**Order of a tick** (`E/systems.rs` `settle_edits`): fire scheduled events and reverts 301, age (`timed`) 308, `spread` 316, `respond` 324, `flow` 333, `settle` (supports, falls, pushes) 340, `wake` (fluids) 341, `schedule` (reverts owed) 342, `notice` 343, `update_sky` 353, `judge_time` 356, `judge_spreads` 366, `update_surface` (far view) 380, `journal` 383.

**Events and rules**
- `Event` is `Pressed`, `Changed`, `FluidChanged`, `Beside(Face)`, `Told{word,from}`, `After`, `Loaded`, `SteppedOn/Off`, `Entered`, `Left` (`E/responses.rs:51-70`).
- `judge` is pure and returns nothing, "waits for chunk", or `Run{at,from,to,tells}`; the first rule that matches wins (`E/responses.rs:363-410`).
- Two blocks in one cell hear nothing (`E/responses.rs:294`). A block of several cells answers once, through its first part (`whole`, `E/responses.rs:149`).
- Neighbour tests are three-valued: a rule whose answer depends on an unknown chunk waits for that chunk (`E/around.rs:32-71`). `Sides::turned` turns tested sides with the state (`E/around.rs:124-137`); block sets are bitsets of types (`E/around.rs:176`).
- `respond` runs due events round-robin over observed chunks (`E/responses/frame.rs:58-122`). `answer` applies a run through `change` and puts each `tells` at `now + 1` with generation + 1 (`127-182`).
- `notice` walks every record: own event, then six `Beside` (`E/responses/frame.rs:186-248`). A chunk whose palette holds no answering block costs no cell read (`211-219`).

**Bounds** (`E/responses.rs:35-47`, `E/responses/updates.rs:22-29`)

| Bound | Value |
|---|---|
| Responses per tick | 256 default, 4,096 ceiling |
| Per chunk per tick | 64 |
| Chain of rules | 256 default (`max_response_chain`), 4,096 ceiling |
| Cells one event may read | 64 |
| Queue, whole server / per chunk | 65,536 / 4,096 |
| Chunks looked at per tick | 1,024 |

- The queue keeps one entry per (cell, event), with the earliest due time and the smallest generation (`E/responses/updates.rs:95`). Past a cap the event is dropped, counted, and logged once. The chain bound is `goes_on` (131).

**What ADR 0058 already says about a signal**
- Its option 3, "a signal system of its own first", was set aside (`docs/adr/0058-…md:30,35`).
- Recommendation of 2026-12-25: `max_response_chain` goes on counting rules; a line told block to block takes a tick each and ends at 256 blocks, 8.5 s away, "that is what a signal is for", and its ADR should work out a whole line in one evaluation (`0058:105-106`).
- "A named rule" (rules written once in a pack file) is a separate open point: `oak_door`, `piston` and `sticky_piston` repeat the same two rules (`0058:108`).

**Propagations that exist**

| Code | How it works | Bounded by | Fit for "evaluated at once" |
|---|---|---|---|
| Fluids, `E/flow/frame.rs:28-55,214-315`, `E/flow/schedule.rs:78-114` | one cell per turn, due-ordered per chunk | 256 turns per tick, 32 per chunk | No: cellular, many ticks |
| `spreads`, `E/spreads/frame.rs:24,73,125` | marks cubes, then draws one cell | budget weighted by cost | No |
| `responds` | one rule per event | see above | No |
| Collapse, `E/collapse.rs:192-365` | breadth-first flood from the cut's six neighbours, one component at a time; reads through a cached closure returning `Option<Cell>` | `cap` ≤ `collapse_max_cells`; past it `Plan::OverCap` | Yes: pure, whole, all or nothing |
| Pushes, `E/pushes.rs:372` (`judge`), `657` (`gather`) | gathers in fixed order, all or nothing; waits on an unknown chunk | 65 cells moved (`E/pushes/frame.rs:18`) | Yes, for the "wait on a chunk" part |

- Collapse is applied all or nothing over its chunks, with one event and batches (`E/settle.rs:28-104`).
- An unknown cell makes a collapse component "held" (`E/collapse.rs:256-259`); in a push it parks the push.

### Inferences
- **Copy `collapse::plan` for the walk** (pure function, `read` closure, cap, `OverCap`) and the pushes for parking on an unknown chunk. Unlike a collapse, a network cannot take "unknown" as "held": it must wait or treat the edge as cut. ADR 0058's standing choice for machines is that they stop at the edge of the held chunks.
- **Natural place in the tick**: a step after `settle` and before `notice`, so that blocks placed or broken this frame are seen and the endpoints it changes are noticed once, at `now + 1`. Its writes would still be judged by `wake`, `schedule` and `settle` unless the order is thought through; `settle` runs before.
- `collapse::plan` uses `HashMap` for lookups only, and takes its order from the queue. A signal walk needs the same care: its order of writes must come from the walk or a sort.
- A network larger than its cap needs a defined result. `OverCap` ("nothing happens") is the precedent; for a line, "carries nothing past the cap" is stable where "keeps its old state" is not.

### Gaps
- No bench or budget measures `responds`, `collapse` or `pushes`, so no cost per evaluated cell is known.
- The research behind "evaluate the whole network" is only cited in ADR 0058 and `reports/Modular block components.md`; I did not read those external sources.

## 2. How a component is declared, validated and compiled, and every place a new one touches

### Takeaway
Server-only data goes in `ServerRules`, never in the registry, its snapshot or its hash. A new server component touches about 12 places in `game_content` and about 10 in `game_server`; the compiler finds most, and five are silent.

### Cited Findings
**Where data lives**
- `Scope` is `Trait`, `Shared` or `Server` (`C/components.rs:747`), with an exhaustive `scope()` (758-799). Server today: `script`, `collapse`, `falls`, `push`, `responds`, `timed`, `spreads`, `floodable`.
- `ServerRules` is "never in the registry, its snapshot or its hash" (`C/packs.rs:73-92`) and is built at `C/packs.rs:332-402`.
- Shared data is the hashed preimage itself: a layout change of `content_hash.rs`, `snapshot.rs`, `snapshot/decode.rs` or the registry is a protocol bump (`crates/game_content/AGENTS.md`).

**Places in `game_content`**

| Place | Found by the compiler? |
|---|---|
| `enum Component` `C/components.rs:155-653`, `scope()` 758-799, `name()` 804-842 | yes |
| Module list 40-54 and re-exports 63-121 of the same file | yes |
| Its own `C/components/<name>.rs` and tests | n/a |
| Exhaustive `match` in `C/components/connects.rs:28-67` | yes |
| Exhaustive `match` in `C/shapes.rs:241-320` | yes |
| Exhaustive `match` in `C/shapes/states.rs:80-127` | yes |
| `one_of_each` and its numbering, `C/components/tests/combinations.rs:130,311,365` | yes, in tests |
| `RULES` row (needs, excludes, because) `C/components/rules.rs:46-395` | not by the types |
| `C/components/check.rs` (model: line 167, `spreads::problems`) | no |
| `check_tag_readers` `C/packs.rs:111-133` if it names tags | no |
| Name problems `C/packs.rs:262-292`; `ServerRules` field and its filling 73-92, 332-402 | field yes, check no |
| "Does nothing" warnings `C/idle.rs` (`_ => return None`, 171) | no, optional |

- If it generates a property of its own, the name joins `RESERVED` (`C/components.rs:128-141`). Limits: 32 components, 32 permutations, 4,096 bytes a component (143-150).
- The content report prints each type's components as written, for all components (`crates/game_content/src/report.rs:54-55`). `REPORT_FORMAT` is **21**.
- If clients must read it: registry field, `content_hash.rs`, `snapshot/decode.rs`, `report/size.rs`, `report/types.rs`, `CONTENT_HASH_VERSION` + 1, `PROTOCOL_VERSION` + 1, changelog, goldens, pins.

**Places in `game_server`** (list kept in `crates/game_server/DESIGN.md:213-222`)
- `E/<name>.rs` and its folder; `E/rules.rs:19-43` `ContentRules`; `E/updates.rs:64-94` `BlockUpdates`.
- `E/updates/chunks.rs:17-32,47,72,138` (`ChunkOwes`, arrival, unload), `E/updates/counters.rs`, `world/acquire/saved_blocks.rs`. These destructure without `..`, so they do not compile until handled.
- **Silent**: the call in `settle_edits`; the call in `tick` of `E/test_game.rs`; bounds in `config/settings.rs` and `world/limits.rs`; a block in `E/updates/chunk_tests.rs`.
- Generated files to refresh: `config/server.ron.example` (`cargo xtask config-template`), `docs/CODEMAP.md` (`cargo xtask codemap`).

**Documents**: the `signal` row of `docs/specs/block-components.md:108`, ADR, `INVARIANTS.md`, `GLOSSARY.md`, `ROADMAP.md`, `DESIGN.md` of both crates. `cargo xtask engine-names` refuses game words outside the pack (INV-16).

**Measured size of a like change**: commit 247efb66 (`spreads`) is 50 files, 2,651 insertions.

**What the pack does today**: tag `#mossholm_survival:signals` marks blocks with `pressed: true` (lever, button with a 1,500 ms revert, pressure plate). `oak_door` and the two pistons each repeat two `responds` rules and a `powered` memory property (`content/mossholm_survival/blocks/*.ron`).

### Inferences
- Roles (gives, carries, reads) and the reach can all be `Scope::Server`: the client sees only the resulting block states. Then **no protocol bump, no hash change, no golden moves**.
- The exception is a look derived from neighbours (a wire's arms). `connects` with `connected` already gives it from shared data, without a new component.
- A press by a player is predicted (`interact`); what the network does after it is not, and arrives as ordinary changes. That is how `responds` already behaves.

### Gaps
- I did not check whether a `connected` block may join a block of another type that does not itself connect (a wire reaching a lever) beyond the group rule `connects` in `V/registry/geometry.rs:81-86`.

## 3. Chunk borders, unloaded or unobserved chunks, loading, journal and sending

### Takeaway
Everything stops at what is loaded and observed, and waits rather than guesses. Every record is journaled in the tick's transaction before it is sent. A network that changes many cells today would send one message per cell, so batches are the first thing to add.

### Cited Findings
- **Borders**: the edit code addresses `BlockPos` across chunks; no mechanism is limited to one chunk.
- **Unloaded**: a rule that needs an unknown chunk is parked on it (`E/responses/updates.rs:148`) and comes back through `integrated` (199). `unloaded` (213) forgets what the chunk owed. Events are not stored: a stop loses the answer (`docs/adr/0058-…md:66`).
- **Not held by a player**: `respond` runs only observed chunks (`E/responses/frame.rs:58-122`).
- **Loading**: a chunk is scanned off the tick for blocks with a `loaded` rule, after a palette test (`E/responses.rs:346`; `world/acquire/saved_blocks.rs:313` `answers`). Changes that time made before arrival are noticed as `Changed` (`E/responses/frame.rs:228-231`).
- **Writing**: `change` (`E/scheduled.rs:368-394`) refuses when a player is in the way (`Later`, retried after `revert_retry_ticks`), when the modified-chunk room is full (`admits_flows`, `crates/game_server/src/world/unload.rs:163`), or when the chunk has no cached message.
- **Modified chunks**: 4,096 in memory by default, 16,384 ceiling (`world/unload.rs:59-64`). Changes nobody made by hand count as "flowed", on their own quota (147, 157).
- **Journal**: one row per record, in the tick's transaction, before sending (`E/outcome.rs:40`). An unjournaled frame halts the saves (`E/systems.rs:409-414`).
- **Sending**: records outside a collapse, a flow or a fall go out as one `BlockChanged` or `CellChanged` each (`E/outcome.rs:84-130`, closure `singles`). `BlocksChanged` holds at most `MAX_CHANGED_CELLS` = 128 cells of one chunk (`crates/game_protocol/src/world.rs:246`; built by `blocks_changed`, `E/outcome.rs:185`).
- **What the client makes of a batch**: while a `StructureCollapsed` is open, a `BlocksChanged` cell that becomes **air** near the cut is copied as a falling piece; any other message closes the fall (`crates/game_client/src/net/world_sync.rs:295`, `world_sync/arrivals.rs:283-296`). A `ColumnsFell` or `BlocksPushed` must come right before its own changes (`world_sync.rs:299-304`).

### Inferences
- A signal can reuse `BlocksChanged` **without a protocol change**. State changes never write air, so the open-fall rule does not catch them; the batch must not sit between a push or fall message and its cells.
- After a restart nothing re-evaluates a network by itself. Either strengths are block states (saved with the chunk, so the loaded world is already settled) or arriving chunks must be scanned. States saved on both sides of a border can disagree if one chunk changed while the other was unloaded: a border check on arrival is needed (`SupportCatchUp`, `E/updates.rs:124`, is the model).
- A network crossing into an unloaded chunk has two sound choices: the unknown edge carries nothing now and is re-evaluated on arrival, or the whole evaluation waits. The first keeps local machines alive and is closer to the "stop at the edge" rule.

### Gaps
- No figure exists for the client's cost of remeshing the chunks a long line crosses when it toggles.

## 4. The state cap, the cost of a 0 to 15 strength, and per-chunk side data

### Takeaway
A plain wire with 16 strengths costs 16 ids and fits. Strength times anything else soon passes the 64-state cap (16 × 4 is the most). The fluid layer is a model for side data, but it is a second layer of block ids with its own wire format, not a byte per cell.

### Cited Findings
- `MAX_STATES_PER_BLOCK = 64` (`V/registry/state.rs:29`), enforced in `state/entry.rs:203`, in `game_content` `properties.rs:104`, and by the snapshot decoder.
- Ids are `u16`: `V/registry/build.rs:37`, `report.rs` `MAX_IDS`, and SQL `CHECK (id BETWEEN 0 AND 65535)` in migrations 20261210120000 and 20261213200000.
- ADR 0057 notes that raising the cap changes what a client accepts: a protocol version and an amendment of ADR 0033.
- Connections are derived when read, never stored (ADR 0034; `ShapeVariant`, `V/shape.rs:293-303`).
- `reports/Modular block components.md:206,211` advises at most a small level (≤ 16 values) in a state, and never an energy quantity; larger aggregates belong to a server-side network object.
- **Fluid layer**: a second `ChunkStorage` (`V/fluid/layer.rs:37`), an optional part of `ChunkData`, its own message `FluidsChanged`, a column in `chunk` and `chunk_edits` (migration 20261222), read by mesher, light and simulation.
- **Lighter precedent**: `timed_cell`, one server-only SQL row per cell (migration 20261223120000).

### Inferences

| Wire design | States | Verdict |
|---|---|---|
| 16 strengths | 16 | fits |
| 16 strengths × 4 facings | 64 | exactly the cap |
| 16 strengths × 6 facings, or × 16 stored connections | 96, 256 | refused |
| on/off × 6 facings × another bool | 24 | fits |

- With on/off carriers and a distance limit kept in the rule, not in the state, a carrier costs 2 ids per other state and a toggle writes each cell once. With 0 to 15 in the state, one lever move can rewrite every cell of the line and remesh it, for a number no reader may need.
- A side layer for strengths would cost a migration, a protocol version, a new message, and a client meaning. Only worth it if a strength must sit beside an unrelated block in the same cell.

### Gaps
- Ids in use by the survival pack were not counted (`cargo xtask content-report` prints them; I ran no cargo). The pack has 146 block files.

## 5. Can a network's change avoid waking every neighbour's rules?

### Takeaway
Yes. `Answered::fluid_alone`, a set of record indexes, already makes `notice` treat some records differently. A second set could make it skip carrier-to-carrier changes, but the other steps that read records must be looked at one by one.

### Cited Findings
- `fluid_alone` is filled by the flow (`E/flow/frame.rs:319`) and read by `notice` to choose `FluidChanged` over `Changed` (`E/responses/frame.rs:220-227`).
- `made` ranges carry the generation of the rule that made a record (`E/responses/frame.rs:23-51`).
- What one record costs elsewhere: `settle` (up to six support lookups `E/updates.rs:415`, falls 290, pushes 352); `wake` for fluids, skipped when no fluid layer is near (`E/flow/frame.rs:390-462`); `schedule`; `mark_stale`; `update_sky`; `judge_time` and `judge_spreads` marks; `update_surface`; a journal row; a message; a client remesh.
- A mechanism that answers what it moves feeds itself: `docs/PITFALLS.md` §3. The piston does not listen on its front for that reason.

### Inferences
- Recommended rule: carrier records raise no `Changed` nor `Beside`; the network itself tells its **readers** whose input changed, once each, at `now + 1`. It is `told` with a different sender, so doors and pistons keep `responds` as their output side.
- A strength change alters neither shape, support, light occlusion nor fluid fit in the ordinary case, so `settle`, `wake` and `update_sky` find nothing. They still pay their lookups. A pack may give a powered state its own light, so light must not be skipped.
- Records made by a network must keep a generation, or a clock built from two readers would escape `max_response_chain`.

### Gaps
- None found beyond the missing measurements noted in section 1.

## 6. Consumers of `Shape`, `Box16` and the collision boxes, and what a sloped top needs

### Takeaway
The simulation clamps moves against world-aligned boxes and reports three hit booleans; nothing can hold a height that varies inside a cell. A true wedge touches about nine simulation functions, the aim ray, the server's touch test and the hit checks. Occlusion, light and cave sight only read "whole face hidden" bits and need nothing.

### Cited Findings
**The type** (`V/shape.rs`): `Box16{min,max:[u8;3]}` in sixteenths; at most 8 boxes; collision top at most 24. `Shape` is a sorted `Vec<Box16>` with private content; `collision` and `selection` are its only constructors (146-153). `union` 206, `intersection` 246, `covers_cell` 185, `face_support` 558, `turned` 585 all work box by box. `StateShapes` holds collision, selection, six supports, the occlusion bits and the need (474-483).

**Simulation**

| Where | What it assumes | What a sloped top needs |
|---|---|---|
| `S/collision.rs:476-500` `clamp_axis` | a solid is one span per axis; overlap on the two others is strict | Y clamp against the height under the body's footprint; X/Z must not stop on the low side |
| `S/collision.rs:56-102` `move_aabb` | Y first, then the larger horizontal axis; result is `hit_x/y/z` | rising while moving sideways is a Y move caused by X/Z: a pass after the horizontal one |
| `S/collision.rs:119-169` `collect`, `381-405` `push_boxes` | everything becomes `Vec<Aabb>` | a second list for wedges, or a tagged solid |
| `S/collision.rs:181-290` `step_up` | candidate heights are box tops (219-225); support needs `one.max.y == current.min.y` (282-284) | exact equality never holds on a slope |
| `S/collision.rs:296-345` `overlaps_solid`, `block_collides` | box against box | wedge against box; also used by placement of returning players and by noclip |
| `S/player.rs:580-609` ground snap | `move_aabb` straight down by at most `step_down` | works if the Y clamp knows wedges |
| `S/player.rs:628-656` | `hit_x`/`hit_z` zero the speed; `on_ground = stepped \|\| (hit_y && vel.y < 0)` | climbing must set neither `hit_x` nor lose the ground |
| `S/edge.rs:16-55` `kept_on_ground` | sweeps sideways, then down by `drop` | sideways sweep is stopped by a rising slope unless `move_aabb` climbs it |
| `S/surface.rs:36-69,115-150` | floor read half a block under the feet's middle, by box in mixed cells | right for the low half; near the thin edge it reads the block below |
| `S/swim.rs:157-160`, `S/motion.rs:84` | "collides with nothing" as a yes or no | nothing |
| `S/player.rs:669-679` `ledge_above` | two box sweeps | follows `move_aabb` |

**Edits, shared by client and server**
- `shape_holds` (`crates/game_sim/src/edit/writes.rs:257-272`): a player's box against each box. It would refuse a placement in the empty corner of a slope if the wedge were taken as its bounding box.
- `hit_on` and `hit_in` (`edit/resolve.rs:507-548`): a hit must lie on a box **plane** of the clicked `Face`, within a tolerance. A slope has no such plane, so hits on it would be `TargetChanged`.
- `Need`/`FaceSupport` (`V/shape.rs:414-509`) are 16×16 footprints per face. A wedge's triangular side is a footprint staircase, its bottom and back `Full`, its top `None`.

**Client**
- Aim: `raycast_cells` and `first_box` (`V/spatial/raycast.rs:134-268`) return a `Face`, used for placement and sent on the wire. Outline and mining square are drawn per box (`crates/game_client/src/player/aim.rs:124-160`).
- Camera: `collision_cell` (`T/chunks/cells.rs:18-40`) uses the same `RayCell::Boxes`.
- Eye smoothing lags a rise made on the ground (`player/camera/eye.rs:22-45`), so a continuous climb is a steady lag up to its maximum.

**Server**
- `touches` (`E/responses/bodies.rs:118-156`): stepped-on and entered tests, box against box.
- Spawn and returning players: `block_collides` (`crates/game_server/src/session/placement.rs:259,269`).
- Aim validation goes through `game_sim`; reach is measured to the cell, not to the shape.

**Only read whole-face bits or "full cube"**
- Light: `V/light/region.rs` (`occludes`), `V/light/world/cells.rs:206-215`, `V/light/sky.rs:20`.
- Cave sight: `V/chunk/connectivity.rs:67`. Mesher culling and AO: `V/mesher.rs:586-599`.
- Fluids: `V/registry/behaviour.rs:208` (a type that holds fluid shares its cell with one unless its collision is the full cube), `V/mesher/fluid/slope.rs:66-71`.
- World generation: `crates/game_content/src/worldgen/features.rs:514`, `worldgen/validate.rs:287`.
- Mixed cells: `V/cell.rs:146-203`, through `union`. Pushes and falls use `writes_obstruct` and supports. Bots run `game_sim` and hold no shape code of their own.

**`one_way`** (solid from one side) is a planned row of `docs/specs/block-components.md`; it is not in the code.

**Standing decision**: ADR 0008 says the controller is "to be called into question if the game needs many non-cubic shapes (slopes, half blocks)" (`docs/adr/0008-…md:58`).

### Inferences
- **Cheapest true slope**: one collision primitive, a wedge whose top is a height linear in x or z (integers: rise per unit is 1 at 45°, or a small fraction). The body's support is the highest point under its box, that is, one edge of its footprint: one integer evaluation, no square root, no trigonometry, within ADR 0007.
- **A staircase of boxes is possible today with no format change**: 8 boxes of 2/16. It has real defects: `step_up` keeps the first top that goes farther, so a walker advances at most one riser (512 units) a tick against a sprint of 763 (`S/player.rs:68`), and `hit_x` then zeroes its speed. It also uses the whole box budget, so `corners` variants of it would exceed 8 boxes and be refused.
- A slope flipped (`half=top`) or laid on its side has no walkable top. Limiting the wedge to the four horizontal facings, plus a ceiling form that only blocks, keeps the primitive small.
- The aim ray can report `PosY` for a hit on the slope, but `hit_on` then needs a matching rule: the plane test replaced by "on the slope within the tolerance".

### Gaps
- I did not design the seam between two wedges (top of one, bottom of the next) nor the strict-overlap behaviour at a shared edge; both need tests first.
- Behaviour of `step_up` on a staircase of boxes is deduced from the code, not run.

## 7. The mesher path today, and what is missing for free models, crossed plants and sloped faces

### Takeaway
A free still look made of flat or full boxes, turned and scaled, already exists: `body: false` with `moving` parts that never move (corals, kelp, seagrass, cobweb; 19 of the pack's looks use `body: false`, the lever, door and plate with parts that do move). What is missing is geometry that is not a box, `offset` on such looks, neighbour culling and a far view. The packed vertex can already hold a wedge's flat triangles; only the slope's normal has no encoding, and there is room for one.

### Cited Findings
**Boxes** (`V/mesher/boxes.rs:29-170`)
- Any block whose selection is not the full cell is drawn as its **selection** boxes (`V/mesher.rs:552`). Six quads per box, never merged, no AO, the cell's own light, flat (148-162).
- A face on the cell's side is hidden when the neighbour occludes it, or by a join (91-105). Faces between boxes of one shape are drawn (overdraw).
- Both meshers call this one function, so the proof that greedy equals naive (`V/mesher/unit_faces.rs`) keeps such quads whole and compares them bit for bit.
- Greedy merging concerns cubes only (`V/mesher/greedy.rs:92-105`): box cells are listed apart.

**Vertex** (`T/vertex.rs:1-33`): 12 bytes.
- Positions are sixteenths, 0 to 512 per axis (10 bits). The mesher asserts exact sixteenths (`sixteenths`, 262-270).
- The face field has 3 bits and all eight values are used: six faces, 6 = flowing top, 7 = moved.
- The normal and the UV axes come from the face; UVs are the position along those axes (`T/vertex.wesl:118-126`).
- In a face-7 vertex, the 5-bit x field holds 0 = finely turned, 1 = moving part, 8 to 24 = an offset (`MAX_OFFSET` 8, bias 16).

**Precedent for a slope**: a flowing fluid's top leans between four corner heights, one quad per cell, in both meshers (`V/mesher/fluid.rs:17-19,150-187`). It is drawn with the upright normal of its face.

**Moving parts** (ADR 0059)
- Limits: 8 parts, 8 boxes each, 4,096 boxes and 1,024 poses for all looks (`V/appearance/moving.rs:18-24`). Coordinates in 1/256 of a block; turns in thousandths of a degree.
- The mesher only lists the cell (`V/mesher/moving.rs:27-65`): not in a two-part cell, lit by its own cell, hidden only when all six neighbours hide it and the part never leaves the cell.
- The client writes face-7 vertices naming a cell, a box number and a corner (`T/vertex/part.rs:59-90`; `T/moving/quads.rs`). The shader reads both tables and builds position, UV and the true turned normal (`T/terrain.wesl:188-217`). `shaded: false` gives the up normal.
- Flat boxes draw two faces; a face without area is skipped (`T/moving/quads.rs:94`).
- Neither the protocol, the content hash nor a stored format holds any of this (ADR 0059).

**`offset`**
- Refused beside `moving`: "a part would leave its block" (`crates/game_content/src/appearance/moving/check.rs:38-43`).
- Suits only looks drawn as boxes, hiding no neighbour, not branching (`V/appearance/offset.rs:131-136`), and not a finely turned state (`appearance/turned.rs:61-70`). Two looks use it today: `dripstone_spike`, `crystal_bud`.
- In the box path it is per quad (`mesh.moved`, `V/mesher/boxes.rs:136-138`).

**Far view** (ADR 0046): a tile is the top height and top block id per sample, meshed as columns with one colour per block (`V/far.rs:112-118`, `V/mesher/surface.rs:1-11`). No box, part or offset is read. In an edited column the top is the highest block that is not air, whatever its shape (`crates/game_server/src/far/edits.rs:42-78`), so a plant, a wire or a slope already shows there as a whole block one higher.

**What copies geometry elsewhere**: falls and pushes mesh their blocks through the same meshers, with `PaddedChunk::standing_at` (`V/mesher.rs:284`) and `without_random_turns` (`T/moving/quads.rs:85`).

### Inferences
**(a) Free still model in an appearance file.**
- Short path: raise the use of `moving` boxes (they already do rotation, scale, flat sheets, tints, three render modes). Nothing on the wire changes.
- For real triangles or skewed quads: a new face-7 mark. Values 2 to 7 and 25 to 31 of the x field are free. A vertex could name a corner in a storage buffer (position, normal, UV): word 0 has 15 bits left once the cell is written, so 32,768 corners. The 12-byte layout and the memory budget stay.
- The loader must bound vertices per look and in total, and `most_box_faces` with its report line (`V/mesher/cost.rs`) must count them.
- Selection and collision stay boxes in the block file, so a model never changes play.

**(b) Crossed planes for plants.**
- They exist (`content/mossholm_survival/assets/blocks/kelp.ron`, `seagrass.ron`). Missing is `offset`.
- For a part the field that holds a distance is taken by `PART` and the "held" bits, so the offset cannot be packed the same way. The shader knows the chunk's transform and the cell, so it could compute `block_hash` itself, as it already ports `random_quarter_turns` bit for bit; the look's offset numbers would sit in the pose or box table. The mesh's bounds (`reach`) must grow by up to half a block.
- Alternatively, a `sheets` form drawn by `push_boxes` with real vertices, limited to turns the `Away::Turned` path knows (sixteenths of a turn).
- Far view: a plant is already a whole block of its average colour in edited columns. A shape hint per sample would change the tile format; skipping blocks that are thin or not solid in `column_top` would not. Skipping changes the pictures already stored, and generated tiles must follow the same rule.

**(c) A sloped face.**
- Triangular sides, back and bottom fit today's vertex: a quad with two equal corners, positions in sixteenths, UVs from the position, so the texture is cut and not stretched.
- The slope itself fits too with face `PosY`, as a fluid's top does, but is then lit as flat ground. A right normal needs one free face-7 mark with a facing and a rise.
- Culling: a wedge can declare `occludes` for its full bottom and back with no new code. Hiding a triangle against the same triangle next door needs a rule like `covered_by_a_join` or `covers_from_behind`; the footprint staircase of section 6 could be compared instead.
- AO: only blocks that occlude all six faces darken corners, so a wedge neither gives nor takes AO, like stairs. Rows of slopes will look flatter than cubes.
- Put it in one function called by both meshers, as `push_boxes`, and the unit-face proof holds as it is.

### Gaps
- Not checked: whether a tile already stored would be rebuilt if that top rule changed.
- The cost of parts against plain quads in the vertex stage is not measured by any budget.

## 8. Formats that change, formats that do not, and budgets at risk

### Takeaway
A wedge in the shape tables moves the content hash, the snapshot, the protocol version and several goldens the owner must accept. A client-only model or sheet moves none of them. A walkable slope that changes how existing bodies move would need a protocol version even with no byte changed.

### Cited Findings
**Current versions**: `PROTOCOL_VERSION` 21 (`crates/game_protocol/src/lib.rs:61`), `CONTENT_HASH_VERSION` 18 (`crates/game_content/src/content_hash.rs:38`), `CHUNK_FORMAT_VERSION` 1, `TILE_FORMAT_VERSION` 1, `REPORT_FORMAT` 21, `WORLD_FORMAT_VERSION` 3.

**Where a box is written**
- `content_hash.rs:333-360`: a shape is a count, then six raw bytes per box; there is no tag that says "box".
- `snapshot/shapes.rs:108-152` reads it, bounded, and rebuilds through `Shape::collision` and `Shape::selection`. Re-encoding must give back the same bytes.
- `report/size.rs:164` counts `6 × boxes`; `report/types.rs:202-203` digests shapes; `ShapeSpec` is the pack's form (`C/shapes.rs:65-73`).

**Goldens** (`crates/xtask/src/protocol_check/pins.txt`): the preimage layout snapshot, and the version byte in `lan_golden.rs`. Movement: `crates/game_sim/tests/golden_trajectory.rs` pins six legs, and `MOVEMENTS` ties a new fingerprint to a new `PROTOCOL_VERSION`. The legs share one registry (`tests/support/course.rs:204`). Mesh sizes are pinned by `MESH_SIZE_GOLDEN`. An agent never accepts any of them (INV-15).

**Budgets** (`perf/budgets.json`, budget / accepted debt)

| Budget | Figures | Threatened by |
|---|---|---|
| `mesh-greedy-rough` | 1,000 / 2,600 µs | a new test per cell in `Columns::new` |
| `mesh-greedy-branches` | 1,000 / 1,250 µs | more unmerged geometry |
| `mesh-job-lit-caves`, `mesh-job-current` | 1,500 / 4,200 and 3,400 µs | the same |
| `terrain-mesh-memory-vd32` | 1.5 / 2.7 GB | larger vertices; slopes used in world generation |
| `client-frame-p99-vd32` | 20 / 30 ms | many parts or models |
| `sim-players-shapes` | 4,000 µs per 1,000 players, measured 1.11 to 1.62 ms | wedge tests in the sweep |
| `sim-players-flat` | 4,000 µs | any cost added to the full-cube path |
| `server-tick-p99` | 16 ms | a large network evaluated in one tick |

### Inferences

| Change | Hash / snapshot | Protocol | Movement goldens | Stored data |
|---|---|---|---|---|
| `signal`, server-only, states and `BlocksChanged` | no | no | no | no |
| `signal` read by clients, or a side layer | yes | yes | no | layer: a migration |
| Wedge in the shape tables | yes: 18 → 19, a tag per shape | 21 → 22 | only if existing legs move; a new leg is added | no |
| Slope as 8 boxes in a pack file | new content only, no layout | no | no | no |
| Free model or sheets, client-only | no | no | no | no |

- A wedge should be its own kind beside the box list (`Shape` becomes boxes plus an optional wedge), so all box-only code keeps its fast paths and a full cube still costs one comparison.
- `game_sim` must keep the full-cube test first in `push_boxes`: `sim-players-flat` measures exactly that.
- Version 21 is already on `origin/mossholm/foundation` (`git show`, same constant), so a wedge is version 22. The header of `pins.txt` lets only a version not merged yet change again.
- A signal needs a budget of its own (cells walked per tick). None exists for block mechanisms, and `server-tick-p99` would be the only alarm.

### Gaps
- No performance figure here was measured by me; all come from `perf/budgets.json`.
