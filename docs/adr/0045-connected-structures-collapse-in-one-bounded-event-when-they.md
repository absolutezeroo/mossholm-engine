---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-23)
date: 2026-12-21
decision-makers: the owner
consulted: research `reports/Dynamic trees and felling.md` (notes in `research_notes/Dynamic trees and felling/`)
---

# ADR-0045: Connected structures collapse in one bounded event when they lose the ground

## Context and problem statement

The owner wants trees like the Minecraft mod Dynamic Trees: cutting a tree's base brings the whole tree down at once, without breaking every block (2026-12-21). The owner also set the rule this must follow: "tomorrow I want to create a block that breaks everything, I can: that's modularity". So felling must not be code written for trees: it must be an engine capability any pack's blocks opt into (a giant mushroom, a crystal pillar, a mod's structure), trees being its first user. Today a broken block only drops what stands on it through ADR 0038's support rule, one neighbour at a time; nothing removes a whole connected structure, and ADR 0029 forbids any sweep or tick that would do it lazily.

## Decision drivers

- Modularity: a pack declares the behaviour in data, with no engine code naming its blocks (INV-16, ADR 0039).
- ADR 0029: the cost follows the player who breaks, bounded, never a sweep of the loaded world.
- Server authority and persistence: one atomic edit (ADR 0024 journal), never a half-removed structure.
- Bandwidth: a felled tree of hundreds of cells must not cost hundreds of messages per watching player.
- Players' builds are never taken by a felling.

## Considered options

1. **A generic `collapse` component**: a block type declares which structure it belongs to; breaking a member removes, in the same server event, every part of the structure that no longer reaches the ground, bounded by a cap; clients animate the fall.
2. **Tree-specific felling code** in the server, keyed on the survival pack's tree blocks.
3. **ADR 0038's support chain only**: each block needs the one below it; removal cascades one support check at a time through the budgeted update queue.
4. **Scripts only (ADR 0013)**: leave felling to a mod hook `on-block-broken`.

## Decision

Chosen option: **1, a generic `collapse` component**, because it is data any pack uses, bounded by construction, and atomic; option 4 stays the way to go beyond it.

- **Data.** `collapse(structure: "ns:name", cap: ..)` on a block type (per type, shared): blocks of one structure name are members. Membership and the links between members come from the shapes' derived connections (ADR 0034: fences, speleothem stacks, a branching block's six-face masks): two members are linked when their connection says so. A structure may name the blocks a member **owns** (`owns: (blocks: "#ns:tag", cluster: ..)`, the cluster a shape of cells around a member): the tree's leaves around its twigs. Nothing in the engine names a tree.
- **Grounded.** A connected part of the structure is grounded when one of its cells connects into a full face of a block that is not a member, or touches an unknown or unloaded cell (ADR 0038's "unknown never breaks").
- **The event.** On a validated break of a member, the server floods from the broken cell's linked neighbours through links, at most `cap` cells (and a `server.ron` ceiling, `collapse_max_cells`, about 4,096, which a pack may lower, never raise). Every part not grounded falls: its cells become air, and its owned cells go by ownership stamps (cells stamped by a removed member's cluster, minus those stamped by a surviving member's, the same stamps generation used). Over the cap, only the broken cell breaks. Blocks resting on what fell go through ADR 0038's existing lost-support path (a collapse only writes air).
- **Atomic.** One tick's journal (ADR 0024), all or nothing against the modified-chunk caps: if every chunk the structure spans cannot be admitted, the whole collapse is refused and only the broken cell breaks. Drops, once items exist, join the same transaction (INV-07).
- **Wire.** One `StructureCollapsed { cut, toward, seed }` message, then one `BlocksChanged { chunk, revision, cells }` per chunk, on the ordered `World` channel: no geometry travels, the client holds the blocks and derives the links. Both are new messages: a `PROTOCOL_VERSION` bump, bounded decoding, a fuzz target, a `reviewer` pass (separate ADR 0012/protocol work at its step).
- **The fall** is the client's alone: before applying the edits it copies the falling cells, meshes them with the terrain mesher and rotates the mesh about the cut toward `toward`. No damage at first; if damage comes, the server computes the swept arc once at the cut.
- **Builds are safe** by content: the survival pack's tree blocks (`<wood>_branch`, the `branching` component) are their own blocks, not placeable (the owner's choice of 2026-12-21), so no player-placed log is ever a member. A pack that lets players place members accepts that they collapse.
- **Beyond it**: a behaviour no component covers ("a block that breaks everything around it") is a server-side script (ADR 0013, `on-block-broken -> list<command>`), held to the same caps and budgets.

> Summary: in the context of trees that must fall at once and of a modularity where any pack block can behave so, facing ADR 0029's cost rule and the need for atomic, cheap updates, we choose a generic `collapse` component (structure membership from derived connections, a bounded flood, grounding, ownership stamps, one journaled event, a client-side fall), to achieve Dynamic-Trees-like felling for any content, accepting a cap above which only the cut cell breaks and two new protocol messages.

### Consequences

- Positive: trees, giant mushrooms, crystal pillars or a mod's structures fall the same way, declared in data; one event per break, bounded; a felled tree costs two to three small messages per watching client instead of hundreds (about 1.2 to 1.4 KB against 4 to 5 KB for a 350-cell tree, estimate).
- Negative: a structure larger than the cap does not collapse (by design); correctness depends on the links being the structure's real topology: for trees, the invariant that a branching cell touches no cell of its own type but its parent and children (ADR 0015 forests amendment, enforced by the grower, the code validator and generation's priority pruning); a protocol bump and a new persistence path (one journal for many cells).
- Code and agents: `game_content` gains the component (validation, snapshot and hash if the client needs membership to animate: it does, so `CONTENT_HASH_VERSION` + 1); `game_server` gains the collapse system (flood, grounding, stamps, journal); `game_protocol` the two messages; `game_client` the fall animation. INVARIANTS: a collapse is always bounded by the smaller of its type's cap and `collapse_max_cells`, and is all or nothing.

### Confirmation

- Headless server tests: cut a limb (only beyond it falls), cut the base (all falls, the stump stays), a cap reached (only the cut cell breaks), an unloaded neighbour counts as grounded, a refused admission leaves nothing removed, a neighbour tree's leaves survive; a test pack's non-tree structure collapsing with the same component.
- Protocol golden, fuzz target and `reviewer` pass on the two messages; a bot load test with 100 clients watching repeated collapses.
- Called into question if a measured collapse of a capped structure costs more than a tick's budget on the server (then the flood is spread over ticks with the structure locked).

## Pros and cons of the options

### 1. A generic `collapse` component
- Pro: data-driven, reusable by mods, bounded, atomic, cheap on the wire.
- Con: needs derived links that equal the real structure (the tree invariant) and a cap.

### 2. Tree-specific felling code
- Pro: simplest for trees alone.
- Con: engine code naming game content (against ADR 0039); no other structure can fall; the owner's modularity rule refuses it.

### 3. ADR 0038's support chain
- Pro: no new mechanism.
- Con: a support need is local (one neighbour), so a branching tree cannot express "held by the trunk", and the cascade costs one update per cell through the queue, hundreds of messages, a visible collapse spread over ticks.

### 4. Scripts only
- Pro: fully general.
- Con: every pack would rewrite the same flood; the script host (ADR 0013) does not exist yet; a declarative component is predictable and checkable at load.

## Implementation note (forests stage X1, 2026-12-21)

- **Membership stays on the server.** The client needs no membership to animate: the cells that fall are exactly those the `BlocksChanged` after a `StructureCollapsed` remove, which it copies before applying them (stage X2). So `collapse` is a server-scoped component (`game_content::Scope::Server`), carried by `ServerRules::collapse` (type name to `CollapseRule`) to the world's ids (`game_server::edit::CollapseRules`, built when the world opens); the registry, its snapshot and `CONTENT_HASH_VERSION` are unchanged (the decision above expected a hash bump).
- **Links and the ground**, as implemented (`game_server/src/edit/collapse.rs`): members of one structure are linked when face neighbours, two branching members only when of one type (their arms join); a part is held by an unknown cell, or by a full face of a block that is neither a member nor owned (a branching member: only below, where its arm goes into a full top face, the rule `branch_arms` draws). A component of the flood stops as soon as it is held.
- **Owned cells**: `owns: (blocks, around, radius, height)`, the disc a feature cover stamps (`cover_offsets`' rule), never naming a member; an owned cell goes when a removed member (a fallen one, or the cut itself) of radius `around` or less stamps it and no member left (of any structure owning that block, in its own disc) does; a cell where such a keeper could stand that is not known keeps it (ADR 0038). Cutting a twig's tip therefore takes the leaves it alone held, nothing else. The survival pack gives each `<wood>_branch` the widest cover its kinds grow (the jungle's: the giant's 3, 3, 1), so a felling takes its own leaves and keeps a neighbour's. Owned cells are bounded at four per cell of the cap.
- **Wire**: `BlocksChanged` carries at most 128 cells (the protocol's 1,200 bytes), each cell one revision, so a chunk's changes split into several messages without new rules for the client; protocol v14 (unreleased).
- **Measured** (release, 2026-12-21, `collapse_of_generated_structures_measured`): every member without a member under it in a generated jungle (seed 42), 2,085 cuts: the slowest plan 3.9 ms, the largest fall 185 members and 594 owned cells, well inside a tick. Default `collapse_max_cells` 4,096 (the code ceiling); the pack's trees cap at 2,048.
- **The fall** (stage X2): the client copies the cells the changes after a `StructureCollapsed` remove, meshes them with the terrain mesher (without the random texture turns the shader takes from the world position) and turns them a quarter about the cut toward `toward`, the angle growing as the square of the time, over `client.ron`'s `fall.fall_ms`, then takes them away; `seed` is unused so far. (2026-12-23, audit A17: meshed in a task, never in the frame; the fall starts when its pieces show.)
- A 2×2 base holds while one of its four cells stands (each is a member linked to the rest).
- **Player-placed owned blocks** (the owner's choice of 2026-12-21, open point (1) below): a `placed` trait marks a block a player places (`placed=true`, `game_sim::placement_state`); `CollapseRules` never counts such a state as owned, so leaves a player places stay when a tree is felled. The survival pack's leaves carry it.
- **Open, for the owner** (review of X1): (1) owned blocks may be placeable (resolved above): the survival pack's leaves are, so leaves a player places within a felled tree's disc, stamped by no member left, go with it, against the driver "builds are never taken" (options: generated leaves of their own, not placeable, as the wood; a persistent state; or accept it); (2) no per-tick budget on collapses: each is bounded (3.8 ms measured at worst), their number per tick only by the players and the edit cooldown (6 ticks); the bot load test with clients felling and watching is this ADR's confirmation, still to run.

## Open points and references

- The cap's default, from a measured collapse of the largest shipped tree (stage X1).
- Whether a pack may let players place members (a "built structure collapses" game rule) or a `persistent` state per member, decided when items come (stage L1).
- Damage and a falling-entity physics: deferred; the swept-arc computation if wanted.
- Research: `reports/Dynamic trees and felling.md`; Dynamic Trees (MIT), Vintage Story `ItemAxe.cs` (bounded flood, 2,500 cells), Rust devblog 186 (client-side fall).

## Amendment (2026-12-22, block components K1; status Accepted, 2026-12-25): `falls`, a column that settles in one event

The owner chose on 2026-12-22 a generic gravity component among the four core block components (`docs/specs/block-components.md`, steps K11 to K13), with two binding answers: the final state is written at once and clients animate the fall; a block landing where it cannot stay breaks until items exist (then it drops). Research: `reports/Generic block components and behaviours.md` ("`falls` settles whole columns in one journaled event") and its notes `research_notes/Generic block components and behaviours/falling_and_growth.md` (part C). A fall is a degenerate collapse: cells moved instead of removed, so it shares this ADR's event, journal path and client animator (the roadmap's order for X2: "block gravity first, a generic falling-block component"). It is also the "rule that is not break-only" ADR 0038 asked to be decided apart: this amendment is that decision.

- **Data.** `falls(area: ..)` on a block type (per type, root list, `Scope::Server`: the client never judges a fall, so the registry snapshot and `CONTENT_HASH_VERSION` do not change). A cell **holds** a `falls` block above it when it offers a support covering `area` of its top face (default `full`), the same `BlockRegistry::stands_on` test `requires_support(side: down)` makes; a cell is **passable** when it is air or `replaceable`. The `RULES` row excludes `requires_support` (two answers to one lost support), `half_cell` (a half shares its cell), `branching` and `collapse`. Engine text names the mechanism only; the pack's files name what falls.
- **Triggers are events only** (INV-30), through `BlockUpdates`: an applied change queues the `falls` cell above it (`dependents` gains the `falls` row, as for a block standing on the floor), a placement queues the placed cell itself, and ADR 0038's acquire scan lists unsupported `falls` cells (interior and borders) as it lists unsupported dependents. A checked `falls` cell that is not held emits a **column job** instead of a break. A job stores only its trigger cell: it is planned from the world when it runs and applied in the same tick, so no stale plan is ever applied.
- **The job.** Gather the contiguous run of `falls` cells upward from the trigger, at most `fall_max_column_cells`; scan down from the run's bottom through passable cells, at most `fall_max_distance`; the whole run shifts down together, order and states kept (a block entity, once ADR 0033's exist, moves in the same set). The result, "sources become air, destinations get the blocks, the replaceable cells they take are broken", is **one edit set** journaled in the tick's commit (ADR 0024): nothing is in flight, so a stop before the commit leaves the column hanging (its next load re-judges it), a stop after leaves it landed, and no block exists in two places or none. Admission is all or nothing against `max_modified_chunks`, as for a collapse; a refused job is held like a capped break (retried when the cap releases or at the next load, never on a timer); nothing runs while the saves refuse edits. The vacated cells queue their dependents as any change does; a non-`falls` block over the run stays where it is.
- **Bounds and budget.** Each job counts as one check of `block_updates_per_tick` (default 256, ceiling 4,096) and costs at most `fall_max_column_cells + fall_max_distance` cell reads; both are new `server.ron` settings, defaults 64 and 64 with code ceilings of 256 each, placeholders until K12's bench measures them. A fall that reaches `fall_max_distance` with passable cells below lands there and its new bottom cell is queued again (the continuation is the same rule, not a special case), so a long fall spreads over ticks. A wide sheet is one job per column: 10,000 columns at 256 jobs a tick finish in about 40 ticks (1.3 s at 30 Hz), the cost following the edit that started it.
- **Unknown holds.** An unloaded or ungenerated cell met by the scan (below, or the run's next cell above) counts as holding: the job lands above it or stops gathering, and the cell waiting on it is parked against that chunk (`SupportCatchUp::park`) and judged when it loads. A fall never loads a chunk and never deletes a block (Luanti's loss at `ignore`, Minecraft's MC-119909).
- **Landing.** The run lands on the first non-passable cell that holds it. A first non-passable cell that does not hold it (a partial top: a post, a torch-like block, a bottom half) breaks the whole run: its cells become air, with no item until items exist, then a drop in the same transaction (INV-07). **A player** whose box overlaps a destination cell: the run lands anyway (the world is the server's) and the player is lifted onto the run's top by a server correction, bounded by `fall_max_column_cells`; open, see below. **The fluid layer** (ADR 0047): open, decided with water W7 (displace, stop on it, or a `becomes` variant); until then a fluid cell counts as holding, which never destroys a fluid.
- **Later data.** The planned `push` reaction component may say what a falling block does to what it meets (break a fragile block and pass through it, or stop on it); impact damage from the fall distance at the landing tick waits for health.
- **Wire.** One new variant appended at the end of `WorldToClient`, `ColumnsFell { columns: BoundedList<FallenColumn, N> }` with `FallenColumn { bottom: BlockPos, height: u16, distance: u16 }` (each bounded by its ceiling at decoding, N keeping the message under 1,200 bytes), sent once per tick to the clients holding a chunk a column touches, before that tick's `BlocksChanged` that carry the cells. A new variant is a `PROTOCOL_VERSION` + 1, a `PROTOCOL_CHANGELOG.md` entry, the golden test, a fuzz target and a `reviewer` pass (K12). Reusing `StructureCollapsed` with `toward: down` was set aside: it changes that message's meaning (also a bump) and would carry one message per column.
- **Client.** The X2 animator (`game_client/src/terrain/fall.rs`) copies the source cells before applying the changes and moves their mesh down from the old height with a gravity curve, at most `fall.fall_ms`; collision holds the landed cells at once, and the landed cells are left to the animation until it ends (K13 picks how: a hidden-cell mask at remesh, or a remesh at the end). The client predicts no fall. Its own bounds (`MAX_FALL_CELLS`, `MAX_FALLS_PER_FRAME`) apply: past them the change is applied unanimated.

> Summary: in the context of gravity blocks for any pack under ADR 0029's cost rule, facing the duplication, ghost and loss bugs of in-flight falling entities, we choose an instant settle (one bounded column job from the event queue, one journaled edit set, one animation event), to achieve falls that a crash, an unload or a budget cannot split, accepting that collision lands before the picture and one protocol bump.

**Considered options.** (1) **Instant settle**, this amendment: no second owner of the block exists at any moment, bounded per job and per tick, shares collapse's path; no cited engine ships it, so its edge cases are ours to test. (2) **A falling entity**, as Minecraft, Luanti and Vintage Story do: the in-flight entity is a second owner between "source removed" and "destination placed", the root of ghost air (MC-173002), loss into unloaded chunks (MC-119909, Luanti's deletion at `ignore`) and portal duplication; it needs persisted in-flight state, a despawn timeout, and none of them budgets the cascade (Luanti's unbounded 11-neighbour DFS on every dig and place). (3) **One cell per check** through the support queue, as `requires_support` breaks today: a column of N cells takes N checks and N messages spread over ticks, a falling pile stays visibly half-moved, and a cell that moves rather than breaks is no longer the break-only closure ADR 0038's order argument relies on.

**Consequences.** ADR 0038's "same final state whatever the order" no longer holds strictly: a run that lands next to a dependent before that dependent is judged can give it a support. Final states stay deterministic for a given event order; the tests assert that, not order independence. `game_content` (component, `RULES` row, content report), `game_voxel` (the `falls` row of the need table and scan), `game_server` (the job in `edit/updates.rs`, settings, metrics `fall_jobs`, `fall_cells`, `fall_broken`, `fall_parked`), `game_protocol` (the variant), `game_client` (the column animation); INVARIANTS: a fall is always bounded by its two settings and applied as one edit set or not at all.

**Confirmation.** Written first (K12): a kill test (the server stopped between planning and commit, and after it: the column wholly hanging or wholly landed after reopening); a proptest over random columns, edits and budgets that the multiset of blocks is conserved (minus the documented breaks) and no cell is written twice in a tick; chunk-border tests (a run crossing y = 31/32, a fall into the chunk below, the chunk below unloaded: parked, then landed when it loads, in both load orders); a continuation test (a fall longer than the cap lands in several jobs at the same final cell); an admission-refused test (nothing moved); the budget (a 10,000-column sheet within `block_updates_per_tick` per tick, idle ticks cost zero checks); the protocol golden and fuzz target; a bot load test with clients watching repeated falls (asked first). Called into question if a capped job's cell reads cost more than a measured share of the tick (then a separate `fall_jobs_per_tick` budget), or if players report the collision-before-picture gap (then a landing-tick deferral, which changes neither persistence nor the wire format's cells).

**Open questions for the owner.** (a) A player in the landing cell: lifted onto the run (the rule above), or the fall stops above the player's box and is re-checked when the player leaves (needs the K8 scheduler, else the run hangs until an edit or a reload). (b) Generation: a generated cave under a `falls` block leaves it unsupported, and ADR 0038 judges no freshly generated interior; either the generator never writes an unsupported `falls` cell (a worldgen test, as for supports) or such cells hang until an edit touches them (Minecraft's behaviour). (c) The fluid layer, with water W7. (d) The defaults of `fall_max_column_cells` and `fall_max_distance`, from K12's bench.

### As built (K11 to K13, 2026-12-23)

What the steps changed of the amendment above, each a choice for the owner to confirm:

- **What stops a fall** is any block neither air nor `replaceable`, whatever its shape, and one that falls itself even if `replaceable` (a pile of such blocks would crush itself); `area` is judged where the run **lands**, never where a block stands. A block placed on a post therefore stays there, and one that comes down onto the post does not hold. Judging `area` everywhere made a placement break in the player's hand.
- **`bad_landing`** says what happens there: `breaks` (the default), `rests`, or `becomes` another block. Each block of the run is judged on what is under it by then, so the first may break and the next rest on what it became.
- **A run is one block type**, each block in its own state. Another type that falls over it is judged after it, as its own fall.
- **A player is a floor**, not lifted (open question a): the run stops over their head, or stays, and is tried again every `fall_retry_ticks` (`server.ron`, default a third of a second) until they leave. Moving a player from the server fights their prediction, and buries them under a deep column.
- **The fluid layer** (open question c): `in_fluid` on the component: `sinks` (the default: it goes through, and takes the fluid's place where it lands), `floats` (it rests on it), or `becomes` another block where it lands in it.
- **`delay_ms`** hangs a block first, on the schedule the fluids use (`flow::Schedule`), in memory only: a chunk's next load finds what still hangs. **`max_distance`** is the type's own bound: past it the run breaks in the air, whatever the server's `fall_max_distance`, which only cuts a fall into ticks.
- **The cost** counted against `block_updates_per_tick` is the blocks brought down, not the job: a tick moves about as many blocks as it could break. Turns take half of it at most (rounded up; the setting starts at 2), so a hanging sheet never starves the queue.
- **Room among the modified chunks** is the flows' share (no player's), whole or not at all; a refused fall is held until a modified chunk unloads.
- **A load** judges the falling blocks of a chunk **edited since it was generated** (its revision is not 0). What generation left hanging stays until something near it changes (open question b: the common behaviour). Two limits follow: a block hanging in an unedited chunk above an edited one, unloaded before its turn, waits for the next change near it; and an edited chunk's naturally hanging blocks come down at its next load.
- **The picture** (K13, `game_client/src/terrain/fall/columns.rs`): the cells landed in are drawn as they were, fluid and light included, until the copy gets there (`Drops`, read by every chunk mesh), so nothing shows twice. A fall takes `fall.drop_ms` (300) for one block, growing as the square root of the height, at most `fall.drop_max_ms` (1,200). A fall that goes on at the next tick leaves when and where its first copy gets there. Past 4,096 cells waiting or 32 copies in a frame, blocks are where they landed at once.

## Amendment (2026-12-23, block components K18; status Accepted, 2026-12-25): `span` and `chance`, roofs that cave in

The owner chose cave-ins among the block components (2026-12-22). A roof that caves in is a block that falls, held by one more thing, so it is two parameters of `falls` rather than a component of its own: its delay, its landing and what it becomes are already there.

- **`span`** (0 to 8, default 0): over nothing, the block stays while a cell at most that many steps **sideways** holds it. The steps go through blocks that span too, whatever their type. What holds is one of those that stands on something, the full side of a block that never falls (a beam, an ore in the seam), or the edge of the world. A loose block (`span: 0`) holds nothing by its side. A gap closes over up to twice the span.
- **Only the block's own layer is looked at.** A block that hangs under a roof is not held by it: held from above, everything over a cave would hold for ever.
- **What it does to a cave.** A cut brings down what it alone held, then what that held; the layer above has its own edge, one span further in. A roof therefore stops at a dome, or fills its room, and the cost is the volume that falls, never the cave's size.
- **`chance`** (0.001 to 1, default 1), for any block that falls: drawn each time it is found held by nothing, from its place and the tick, never again once it hangs or is on its way; one that stays is asked again at the next change near it. It keeps a mine tense without making every cut fatal.
- **Events only** (INV-30). A change also queues the blocks over nothing it may have held (`FallRules::leaning`: those within the widest span, through blocks that span, in its layer and in the one over it). A change with no such block beside it reads a few cells, and a frame's changes are looked at together, so a large one reads each cell around it a few times, not once per change.
- **Never at a load.** A chunk edited once would have all its natural roofs judged, far from the edit. So what was left to judge of a roof when its chunk unloads or the server stops, and a support taken from the other side of a border while the roof's chunk is not loaded, leave it hanging until something near it changes: no block is lost, and nothing falls by surprise at a login.
- **Unknown holds**: a block a chunk not loaded may hold waits for it (`SupportCatchUp::park`), past a corner too.
- **Bounds.** What one judgement reads grows as the span's square: it counts for one check, and one more per 32 cells (`FallRules::weight`: 2 at a span of 4, 5 at 8).

**A fall cut short** (past `fall_max_distance`, over a player or a chunk not loaded) is remembered as one (`FallUpdates::stopped`, in memory): it goes on whatever is beside it, without a new delay nor draw, and lands where it is if something is under it by then, `area`, `bad_landing` and `becomes` included.

**Set aside.** A strength that flows from the ground through every block, as survival building games have it: each change re-computes a structure of any size, which must be known whole. A distance kept in the block's state, as leaves often have it: a property and a write for every block of rock.

**For the owner.** No block of the survival pack spans yet: with `falls(span: 4, becomes: ..)`, plain rock would cave in, a player's bridge or floor of the same rock too. It is one line in the block's file once the choice is made.
