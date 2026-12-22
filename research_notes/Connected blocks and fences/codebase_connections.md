# Connected blocks (fences, later walls, panes, gates) in the current codebase

Scope: what the engine already has for connections, what the stair-corner machinery of step B3-6
gives a 4-bit connection mask, and what each consumer, the snapshot and the tests would need.
Read only, no build. Sources are repository paths with line numbers (state of branch
`voxel/foundation`, 2026-12-19). Statements marked **Opinion** are mine, not the code's or a
document's.

## 1. What exists for connections today, and who reads it

### Takeaway
`connects(group: "ns:name")` is parsed, validated, carried per type into the registry, the
content hash, the snapshot and the content report, and answered by two pure predicates
(`connects_group`, `connects`); **nothing outside tests reads it**. No mask function, no
`CONNECTS` flag bit and no connection shapes exist yet. The rule that connections are derived at
read time and never stored is decided (ADR 0033 decision 4, ADR 0034 decision 6, D04-2).

### Cited Findings
- Component `Connects { group: String }`, documented as "connects to the blocks of its group
  (`namespace:name`, any pack's: fences of two mods may share one), for the shapes of B3. Per
  type (root list only)"; scope `Shared` (read by sim, mesher, snapshot, hash) —
  [components.rs L97-99, L189-200](crates/game_content/src/blocks/components.rs)
- The group is extracted from the root list by `type_connects` (L319-337) and a group that is not
  a `namespace:name` id is refused at its line (L417); placing `connects` in a permutation is
  refused ("`connects` is the same for every state") —
  [components.rs](crates/game_content/src/blocks/components.rs),
  [components/tests.rs L624-634](crates/game_content/src/blocks/components/tests.rs)
- `BlockTypeDef::connects: Option<String>` ("blocks of one group connect to each other (fences,
  walls; their shapes come with B3)"); `TypeEntry::new` refuses an invalid group
  (`TypeError::InvalidGroup`) and bounds its length with the other texts —
  [registry/state.rs L48-50, L131-132, L179-202](crates/game_voxel/src/registry/state.rs)
- `BlockRegistry::connects_group(id)` and `connects(a, b)` (both in one group, symmetric) —
  [registry.rs L622-635](crates/game_voxel/src/registry.rs)
- The only callers of `connects`/`connects_group` are tests: the B1-10 fixture where `fence` and
  an oriented `gate` share `othermod:wooden_fences` and connect both ways, stone does not —
  [components/tests.rs L390-418, L586](crates/game_content/src/blocks/components/tests.rs)
  (grep over `crates/` for `.connects(` / `connects_group(` finds no other caller).
- Hash: the group is hashed as an option after the default values (step B1-10) —
  [content_hash.rs L82-90](crates/game_content/src/content_hash.rs); snapshot decode of the
  option and its `BadOption` refusal — [snapshot.rs L357, L418](crates/game_content/src/snapshot.rs),
  [snapshot/tests.rs L611-640](crates/game_content/src/snapshot/tests.rs); content report and
  comparison print and diff it — [report.rs L110, L399-400, L593-608](crates/game_content/src/report.rs),
  [report/compare.rs L213, L368-372](crates/game_content/src/report/compare.rs)
- The reserved flag bit `CONNECTS` (bit 7) is decided but not implemented: `BlockFlags` defines
  bits 0-4 and `REPLACEABLE` bit 6 only —
  [ADR 0033 decision 7](docs/adr/0033-block-states-and-components.md),
  [registry.rs L62-75](crates/game_voxel/src/registry.rs)
- Rule in force: "connections, stair corners, fire faces ... are derived when used (Luanti's
  way), from neighbours read identically on client and server (an unloaded neighbour = not
  connected)" — [ADR 0033 L46](docs/adr/0033-block-states-and-components.md); ADR 0034:
  "connections (`connects`) stay derived at use: a 4- or 6-bit neighbour mask selects one of the
  precomputed unioned shapes; never stored" —
  [ADR 0034 L95-96](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md);
  ROADMAP D04-2 "B3's connection masks keep it" — [ROADMAP.md L116](docs/ROADMAP.md)
- The B1 research's plan: "Computing a mask costs 4-6 neighbour reads, only for blocks with a
  `CONNECTS` flag. An unloaded neighbour counts as 'not connected' identically on both sides";
  "`connects` blocks precompute 16 or 64 unioned shapes per block, so collision does
  `table[mask]`"; storing fence booleans would write "up to 5 rows across chunk borders" per
  placed fence — [reports/Block states B1.md L245, L259](reports/Block%20states%20B1.md)
- The B1 report's richer vocabulary `connects(group, to, sides, full_faces)` was proposed but
  only `group` was implemented — [reports/Block states B1.md L190](reports/Block%20states%20B1.md),
  [components.rs L99](crates/game_content/src/blocks/components.rs)
- ROADMAP schedules the witness: "T4 with fences after B3-5" —
  [ROADMAP.md L110](docs/ROADMAP.md); ADR 0034 confirmation: "T4 a fence group between two packs
  (visual connection only)" —
  [ADR 0034 L122](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md)
- No fence, wall, pane or gate exists in the base pack (`content/mossholm/blocks/` listing);
  stairs use `corners` (`cobblestone_stairs.ron`, `oak_planks_stairs.ron`, the
  `stone_and_wood.ron` family) — [families/stone_and_wood.ron L57-63](content/mossholm/families/stone_and_wood.ron)
- An existing fence-like fixture: a post `shape(collision: boxes([(6, 0, 6, 10, 24, 10)]))`,
  selected only up to its cell's top `(6,0,6)-(10,16,10)`, and its snapshot verifies —
  [shapes/tests.rs L348-369](crates/game_content/src/blocks/shapes/tests.rs); a tall collision
  under `half=top` is refused (cannot tip over) —
  [shapes/tests.rs L251-272](crates/game_content/src/blocks/shapes/tests.rs)

### Inferences
- The predicate and the per-type data exist; the work for fences is entirely "B3's connection
  masks": a mask function, the compiled per-mask shapes, and their consumers.
- Because nothing reads `connects` server-side, T4's failure mode ("a decorative texture creates a
  server link") cannot happen today; a test can pin that it stays so.

### Gaps
- No document fixes which neighbours besides the group count (full faces, gates); see section 4.

## 2. The stair-corner machinery (B3-6) and how far it generalises to a 4-bit mask

### Takeaway
B3-6 built exactly the pipeline fences need, specialised to four variants: variants compiled at
load per state, interned into the shape tables right after the type's sets, carried by hash and
snapshot, picked at read time by a pure function of the horizontal neighbours, and read by every
consumer through two shared functions (`collision_in`, `selection_in`) plus the mesher's
`push_boxes`. Generalising means replacing the fixed `[_; 4]` and the `Corner` key by a
variant index, adding a mask function beside `corner_at`, and widening one snapshot bound.

### Cited Findings
Compile (game_content):
- `shapes::compile` detects `Component::Corners` and, per state, pushes
  `corner_variants(...)` next to the state's `StateShapes`; output `Compiled { shapes, corners:
  Vec<[CornerShapes; 4]> }` — [shapes.rs L346-413](crates/game_content/src/blocks/shapes.rs)
- `corner_variants` builds each variant from the state's *local* shapes by turning
  (`CellTurn::about_y`) and `Shape::intersection` (outer) / `Shape::union` (inner), then the
  state's turn; it **narrows** the state's offered support and occlusion to the part every
  variant shares, "so what a neighbour reads never depends on the corner (no rule reads two
  cells away)" — [shapes.rs L415-478](crates/game_content/src/blocks/shapes.rs); `narrowed`
  L480-493.

Registry (game_voxel):
- `BlockTypeDef::corners: Vec<[CornerShapes; 4]>`, one per state or none, else
  `TypeError::CornerCount` — [registry/state.rs L59-61, L135-136, L278-280](crates/game_voxel/src/registry/state.rs)
- `build_shapes` interns each state's sets, then each state's four `(collision, selection)`
  pairs into `ShapeTables` (deduplicated by value), stored as `corner_shapes:
  Vec<[[u16; 2]; 4]>` — [registry.rs L244-268](crates/game_voxel/src/registry.rs)
- Lookups: `forms_corners`, `corner_entry`, `corner_indexes`, `collision_at(id,
  Option<Corner>)`, `selection_at(id, Option<Corner>)` (fall back to the state's own shape),
  `type_corner_shapes` — [registry.rs L650-689, L799-806](crates/game_voxel/src/registry.rs)
- The read-time rule `corner_at(id, neighbour: impl Fn(Face) -> Option<BlockId>) ->
  Option<Corner>` reads only front/back (and side, for "continues") neighbours by the reserved
  `facing` and `half`, never a block name; "Unknown cells count as no such block" —
  [registry.rs L691-755](crates/game_voxel/src/registry.rs)
- `Corner` (4 values, `Corner::ALL` storage order) and `CornerShapes { collision, selection }`
  — [shape.rs L265-294](crates/game_voxel/src/shape.rs)

Hash and snapshot (game_content):
- Preimage per type: "each state's corner variants (none: it forms no corners), the collision
  then the selection shape of each corner" as varints —
  [content_hash.rs L101-110](crates/game_content/src/content_hash.rs)
- Decoder: corner list length must be 0 or the type's state count (`SnapshotError::CornerCount`),
  all types together at most one per id (`TooMany`), each read as `[[u16; 2]; 4]` and resolved
  through the tables (`corner_shapes`, `BadShapeRef`/`BadShape`) —
  [snapshot.rs L313-314, L394-413, L433-440, L503-519](crates/game_content/src/snapshot.rs)
- Shape table bound: "at most ten shapes per id (a set's two, and a corner state's eight) plus
  the empty and full ones", computed as `ids.saturating_mul(10).saturating_add(2)
  .min(65536)`; `MAX_BOXES_PER_SHAPE` boxes per shape; footprints seven per id; one set per id —
  [snapshot.rs L537-584](crates/game_content/src/snapshot.rs)
- Report: corner shapes enter each type's shape digest and its attributed preimage bytes
  ("a count then eight shape indexes per state") —
  [report.rs L464-468, L529, L578-615](crates/game_content/src/report.rs)
- The B3-6a change was folded into the unreleased protocol v14 (golden updated, "the shape
  table's bound becomes ten shapes per id plus two") —
  [PROTOCOL_CHANGELOG.md L13](crates/game_protocol/PROTOCOL_CHANGELOG.md);
  `CONTENT_HASH_VERSION` is 2 — [content_hash.rs L22](crates/game_content/src/content_hash.rs);
  `PROTOCOL_VERSION` 14 — [game_protocol/src/lib.rs L47](crates/game_protocol/src/lib.rs)

Consumers (each reads the derived variant, identically):
- Simulation collision: `collision_in(world, registry, block, cell)` = `corner_at` from
  `world.block(face.neighbor(cell))` then `collision_at`; one lookup for a block forming none;
  used by `block_collides` and the movement's `push_boxes` (mixed cells: both parts) —
  [game_sim physics/collision.rs L147-190, L216-244](crates/game_sim/src/physics/collision.rs)
- Aim / placement hit: `selection_in` (same pattern) —
  [game_sim edit/resolve.rs L267-281](crates/game_sim/src/edit/resolve.rs); `aimed_selection`
  L148-161.
- Placement overlap: the written state's collision **with the variant it forms there**
  (`collision_in(world, registry, state, pos)` before writing: the rule reads neighbours, not
  the cell) — [resolve.rs L134-145](crates/game_sim/src/edit/resolve.rs)
- `neighbours_obstruct`: for the four horizontal neighbours that `forms_corners`, recompute their
  corner as if `written` were at `pos`, refuse the edit if their new boxes overlap a player
  (placements and breaks) — [resolve.rs L222-265](crates/game_sim/src/edit/resolve.rs),
  [game_sim edit.rs L93, L125, L149](crates/game_sim/src/edit.rs)
- Meshers: `push_boxes` draws `selection_at(block, corner)` with the corner read from the padded
  34³ sample (`padded.get(add(p, face.offset()))`), shared by naive and greedy meshers —
  [mesher.rs L351-374](crates/game_voxel/src/mesher.rs); whether a cell is drawn as boxes is
  decided on the base selection: `drawn_as_boxes` = `!registry.selection(block).is_full()` —
  [mesher.rs L329-331](crates/game_voxel/src/mesher.rs)
- Client ray and camera: `ray_cell` → `game_sim::selection_in`, `collision_cell` →
  `game_sim::collision_in` — [game_client terrain/chunks.rs L322-376](crates/game_client/src/terrain/chunks.rs);
  aim `selection_in` — [player/aim.rs L85](crates/game_client/src/player/aim.rs)
- Server placement of a returning player: `room` waits (`Room::Wait`) while a block forming
  corners has an unloaded horizontal neighbour (`corner_unknown`; a chunk that will never load
  counts as known: none), then uses `block_collides` and `rising_cells` —
  [game_server session/placement.rs L145-200](crates/game_server/src/session/placement.rs)

### Inferences
- What generalises unchanged: the "variant chosen from neighbours, shapes precomputed per state,
  interned" model; the narrowing of support and occlusion to what all variants share (for an
  additive fence the common part is the mask-0 shape, i.e. the post); the five call sites, which
  already go through `collision_in` / `selection_in` / `push_boxes` / `neighbours_obstruct` /
  `corner_unknown`.
- What must change (code-level list):
  1. `game_voxel`: a variant container wider than `[CornerShapes; 4]` (e.g. per-state
     `Vec<CornerShapes>` with a per-type variant kind, or a separate `connections:
     Vec<[CornerShapes; 16]>`), its `TypeError` count check, `build_shapes` interning, a
     `type_*_shapes` accessor; a `connection_mask(id, neighbour) -> Option<u8>` beside
     `corner_at`; `collision_at`/`selection_at` keyed by a variant index instead of
     `Option<Corner>`; a single "derives its shape from neighbours" predicate replacing
     `forms_corners` at the call sites.
  2. `game_content`: a component that authors the arm pieces, a compile step producing the 16
     variants per state, the narrowing, refusals (a type with both `corners` and connection
     shapes; base selection full).
  3. `game_sim`: `collision_in`, `selection_in`, `neighbours_obstruct` read the generic variant
     (each is a few lines).
  4. `game_server`: `corner_unknown` generalised to any neighbour-derived block.
  5. `game_voxel` mesher: `push_boxes` picks the variant the same way (padded sample).
  6. Hash, snapshot, report: one more list per type (or a widened one), its decoder bound, the
     attributed bytes, golden, changelog entry; folded into unreleased v14 as B3-6a was, and
     `CONTENT_HASH_VERSION` if the hashed layout changes (rule in
     [game_content AGENTS.md](crates/game_content/AGENTS.md): "Any change to what is hashed
     bumps `CONTENT_HASH_VERSION`").
- Per-type shape count for a fence (one state): up to 16 collision + 16 selection shapes, but
  mask 0 equals the state's own shapes and all fences of one geometry (a family of materials)
  intern to the **same** shape entries, so each further material adds only its 32 index pairs.

### Gaps
- No test today covers a variant count other than four; the snapshot's `[[u16; 2]; 4]` read is
  hard-wired (snapshot.rs L411).

## 3. Does the rising collision box (`MAX_COLLISION_TOP` 24, `RISE`, `rising_cells`) already handle a 1.5-high post and arms?

### Takeaway
Yes for geometry: any collision box (post or arm) may rise to 24/16, the movement probes the
row below for rising boxes and keeps only boxes whose top passes 16, and `union` keeps rising
boxes whole. Arms therefore collide at 1.5 blocks like the post, once `collision_in` returns the
mask variant. The only new requirement is that the probe of the row below derives that cell's
mask from its own neighbours, which `collision_in` would do.

### Cited Findings
- `MAX_COLLISION_TOP = 24` ("1.5 blocks: a fence"), `MAX_BOXES_PER_SHAPE = 8` ("a format cap:
  the snapshot refuses more"); a collision box fits when inside the cell horizontally, top ≤ 24,
  bottom inside the cell — [shape.rs L20-25, L107-117](crates/game_voxel/src/shape.rs)
- `RISE` = half a block in sim units; `rising_reach` probes the row just below the swept region
  when it starts within `RISE` of that row's top; `move_aabb` adds those cells' boxes only for
  moves going down or sideways; `push_boxes(..., rising_only)` keeps only `one.max[1] > GRID`
  boxes — [collision.rs L44-55, L99-114, L192-244](crates/game_sim/src/physics/collision.rs)
- `overlaps_solid` and the server's `room` use the same rule (`block_collides` +
  `rising_cells`) — [collision.rs L131-145](crates/game_sim/src/physics/collision.rs),
  [placement.rs L173-182](crates/game_server/src/session/placement.rs)
- `Shape::union` keeps a rising box whole ("a part cut from it could lie wholly above the cell,
  which no collision box may") and never returns the full cube when a box rises —
  [shape.rs L201-238](crates/game_voxel/src/shape.rs)
- Existing tests: "a fence post" in `physics/collision/tests/shapes.rs` (listed in
  [game_sim AGENTS.md](crates/game_sim/AGENTS.md), collision bullet).
- Camera: "A box rising past its cell (a fence's post) counts only within its own cell" —
  [chunks.rs L322-326](crates/game_client/src/terrain/chunks.rs)

### Inferences
- Minecraft-style collision (post plus one box per connected side, each 24 high) fits in at most
  5 boxes, or 3 if opposite arms are written as one through-bar (collision boxes may overlap:
  `Shape::collision` checks only fit and count, [shape.rs L144-165](crates/game_voxel/src/shape.rs)).
- Rising arms in the probed row read neighbours of a cell under the player, possibly in a chunk
  the player's swept region does not touch: an unloaded one counts as "not connected" (section
  6).

### Gaps
- Not verified by running tests: whether `fits_collision`'s rule (`min[1] < GRID`) and the
  probe handle an arm whose bottom is above 0 (e.g. a collision arm from y 6); nothing in the
  code suggests a problem.

## 4. Which neighbour faces count as connectable

### Takeaway
The code offers three ingredients: the group predicate (`connects`), the offered face support
(`support_offered(id, face) == FaceSupport::Full`, a full face, with mixed cells answered by
`cell_support_offered`), and the reserved `facing` property (how `corner_at` reads an oriented
neighbour). There is no notion yet of "which faces of a block connect" (a gate connects on its
sides only). Unknown neighbours: the documented rule is "not connected", the same as corners.

### Cited Findings
- Group: symmetric `connects(a, b)` — [registry.rs L630-635](crates/game_voxel/src/registry.rs);
  the audit: "« même groupe ? ». Cette relation symétrique suffit pour une clôture"; directional
  ports justified only for technical mods —
  [MOSSHOLM_AUDIT_CONCEPTION_V3.md L322-345](docs/MOSSHOLM_AUDIT_CONCEPTION_V3.md); ROADMAP
  D04-7 "A visual connection does not decide a flow (ports) | Waits: phase 6 / technical mods;
  `connects(group)` stays the simple path" — [ROADMAP.md L121](docs/ROADMAP.md)
- Full face: `support_offered(id, face)` returns a `FaceSupport` (`None`, `Full`, `Footprint`),
  **`Full` for an unknown id** (a placeholder of a removed pack offers full faces) —
  [registry.rs L763-771](crates/game_voxel/src/registry.rs); a mixed cell supports as its parts
  together (`cell_support_offered`, `stands_on_cell`) — [game_voxel AGENTS.md](crates/game_voxel/AGENTS.md),
  "Cells of two parts"
- Orientation of a neighbour: `corner_pose` reads the reserved `facing` (4 values) and `half` by
  property name, never by block name — [registry.rs L739-755](crates/game_voxel/src/registry.rs)
- The B1 fixture already pairs a fence with an `orientable(family: horizontal)` gate in one
  group — [components/tests.rs L393-417](crates/game_content/src/blocks/components/tests.rs)
- Unknown: "an unloaded neighbour = not connected" — [ADR 0033 L46](docs/adr/0033-block-states-and-components.md);
  corners: "Unknown cells count as no such block: the corner is that of the cells both sides
  know" — [registry.rs L698-699](crates/game_voxel/src/registry.rs)
- Corner narrowing makes a stair's side faces offer only the common part; the same rule on a
  fence makes its sides offer only the post's footprint, never `Full` —
  [shapes.rs L463-477](crates/game_content/src/blocks/shapes.rs)

### Inferences
- **Opinion (recommended rule):** a fence connects across horizontal face `f` iff the neighbour
  is known and either (a) it is in the same group **and** its own connectable faces include
  `f.opposite()`, or (b) the fence type opts into full faces and the neighbour cell offers
  `FaceSupport::Full` on `f.opposite()` (`cell_support_offered`, so mixed slab cells count as
  their parts). Because fences narrow their own side support to the post, two fences of
  different groups never connect through rule (b), which reproduces Minecraft's
  wood/nether-brick separation without names.
- **Opinion (gates):** per-state "connectable faces" (a 4- or 6-bit world-face mask compiled
  from local faces turned by `turn_of`, like supports) is the smallest addition that lets a gate
  connect on its left and right only, reusing the local-frame machinery instead of a
  gate-specific Rust condition (D00 forbids block-named conditions,
  [ROADMAP.md L110](docs/ROADMAP.md)). It is the `sides` of the B1 report's vocabulary.
- **Opinion (unknown):** keep "unknown = not connected" for fences: it is the ADR rule, matches
  corners, and the mesher never sees unknown cells (it meshes only chunks whose 26 neighbours
  are loaded). Treating unknown as connected would not remove client/server divergence either,
  it would only move it.
- A placeholder (block of a removed pack) offers full faces, so with rule (b) a fence keeps a
  visible arm toward it, consistent with D05 ("removing a pack never drops what stood on its
  blocks").

### Gaps
- Minecraft-specific exclusions (fences not connecting to leaves, etc.) have no data hook today;
  `support_offered` is a collision/support notion, not a "connectable" notion.
- One group per type (`Option<String>`); a pane connecting to panes and to walls would need
  several groups or a second rule.

## 5. Cross-pack (T4): how to prove two packs' fences connect

### Takeaway
The loader is single-pack (multi-pack loading waits for A6/C5, phase 6), so a true two-pack load
cannot be tested yet. But the group text is free (`othermod:...` is accepted in the base pack's
namespace) and `BlockRegistry` takes `BlockTypeDef`s of any namespace, so T4 can be proved at the
registry level and through the snapshot.

### Cited Findings
- Single-pack loader: `load_core_pack`, `load_core_pack_with_sources`; the report states
  "single-pack loader: no load order" — [blocks.rs L348, L371](crates/game_content/src/blocks.rs),
  [game_content AGENTS.md](crates/game_content/AGENTS.md) ("Content report"); F05 "Waits:
  multi-pack loading (A6, C5, phase 6)" — [ROADMAP.md L166](docs/ROADMAP.md)
- Block ids come from the path (`blocks/stone.ron` of pack `mossholm` is `mossholm:stone`), so
  one load holds one namespace — [game_content AGENTS.md](crates/game_content/AGENTS.md)
- A group of another namespace is accepted from a pack file (`othermod:wooden_fences`) —
  [components/tests.rs L393-401](crates/game_content/src/blocks/components/tests.rs)
- `BlockTypeDef` is a plain struct with `name`, `connects`, `shapes`, `corners`; registry tests
  build them by hand (`connects: None` in [registry/state/tests.rs L38, L55, L167, L262](crates/game_voxel/src/registry/state/tests.rs));
  the name only has to be a valid `namespace:path` (`is_valid_name`,
  [registry/state.rs L192-195](crates/game_voxel/src/registry/state.rs))
- The audit's T4: "Un lien visuel peut exister sans flux logique ... Échec: une texture
  décorative crée un lien serveur ou une entrée accepte une autre entrée"; use the existing
  fixtures (components/tests.rs L390-418, snapshot tests) before new ones, and fill one line per
  consumer, "sans effet" included —
  [MOSSHOLM_AUDIT_CONCEPTION_V3.md L131-140](docs/MOSSHOLM_AUDIT_CONCEPTION_V3.md)
- ADR 0033 also says the engine will maintain server-side networks per connection group
  ("`connects(group)` declares the connection groups; the engine maintains each group's networks
  incrementally ...") — [ADR 0033 L57](docs/adr/0033-block-states-and-components.md); this
  pulls against T4 and D04-7 (visual link ≠ flow).

### Inferences
- **Opinion (T4 test plan):**
  1. Registry level (`game_content` tests, beside `support_and_connection_groups_compile_into_the_type`):
     two types of different namespaces, e.g. `packa:oak_fence` and `packb:birch_fence`, both
     `connects: Some("shared:wooden_fences")`, with compiled fence variants; assert the mask
     each derives with the other as neighbour, and that a `packc:stone_fence` of another group
     does not connect.
  2. Snapshot: the registry round-trips through `build_snapshot`/`verify_snapshot` and the
     client's copy gives the same `collision_in`/`selection_in` (pattern of
     [shapes/tests.rs L775-776](crates/game_content/src/blocks/shapes/tests.rs)).
  3. "Visual only": assert nothing server-side depends on the group (no block update queued,
     no journal row, no `BlockChanged` for neighbours when a fence is placed beside another: the
     edit writes exactly one cell), which fails the day a group starts creating server links.
  4. When multi-pack loading lands, the same assertions on two real pack folders.
- The ADR 0033 "networks per group" sentence and T4/D04-7 should be reconciled (e.g. a later
  `network`/`power` component distinct from `connects`), before anyone builds on `connects` for
  flows.

### Gaps
- No multi-pack loader to exercise ids, load order and hash of two packs together.

## 6. What meshers, client, persistence, protocol and determinism need

### Takeaway
Meshers and client need only the generic variant pick (their padded sample and world already
have the neighbours, and remeshing of neighbour chunks after a border edit already exists).
Persistence needs nothing. The wire messages need nothing; the registry snapshot layout changes
(a protocol-check event, folded into unreleased v14 like B3-6a). Determinism is preserved if the
mask is a pure integer function of `world.block` reads in a fixed face order, as `corner_at` is.

### Cited Findings
- Meshers: `push_boxes` already reads neighbours from the padded sample for corners —
  [mesher.rs L357-374](crates/game_voxel/src/mesher.rs); a chunk is meshed only once its 26
  neighbours are loaded, and an edit on a border remeshes the affected neighbour chunks (up to
  7) — [game_client AGENTS.md](crates/game_client/AGENTS.md) (meshing bullets),
  [game_voxel AGENTS.md](crates/game_voxel/AGENTS.md) ("An edit on a border also invalidates the
  meshes of the affected neighbors")
- Faces between boxes of one shape are not culled ("overdraw only"); a box face on the cell
  boundary is hidden only if the neighbour occludes it — [mesher.rs L351-360](crates/game_voxel/src/mesher.rs)
- Client consumers already route through `game_sim::selection_in`/`collision_in` —
  [chunks.rs L327-376](crates/game_client/src/terrain/chunks.rs)
- Persistence and wire: corners added no message, only the snapshot layout —
  [PROTOCOL_CHANGELOG.md L13](crates/game_protocol/PROTOCOL_CHANGELOG.md); the snapshot code is
  watched by `cargo xtask protocol-check` ("a layout change is a protocol bump") —
  [game_content AGENTS.md](crates/game_content/AGENTS.md) ("Registry snapshot")
- Determinism rules: no `HashMap` iteration, integers only, unknown never read as air —
  [game_sim AGENTS.md](crates/game_sim/AGENTS.md); `corner_at` takes `impl Fn(Face) ->
  Option<BlockId>` and is integer-only — [registry.rs L700-737](crates/game_voxel/src/registry.rs)
- Server's returning-player placement waits for horizontal neighbours of a corner block
  (`corner_unknown`) — [placement.rs L162-200](crates/game_server/src/session/placement.rs)

### Inferences
- Client/server divergence window (applies to corners today): a fence at a chunk border whose
  neighbour chunk the client has not received yet derives "no arm" on the client while the
  server, holding that chunk, derives an arm; a player touching that arm would be corrected. The
  movement freezes only when its *own* swept cells are unknown, not the fence's neighbours. This
  is rare (nearest-first streaming sends neighbours early) and is the documented ADR 0033 trade;
  **Opinion:** accept it as for corners, and name it in the ADR amendment.
- `neighbours_obstruct` must include fences: a fence placed east of a cell where a player stands
  beside a post grows that neighbour's east arm around the player.
- Mixed cells: the mask's full-face test should read `world.cell` (both parts), not
  `world.block` (first part only) — `block` "reads the first part only"
  ([game_sim AGENTS.md](crates/game_sim/AGENTS.md), "Cells of two parts").

### Gaps
- No measurement of the extra cost per collision query (4 neighbour reads per fence cell in the
  swept region, as for stairs); expected negligible but unmeasured.

## 7. Estimates and limits

### Takeaway
A fence type needs **one state** (no property: connections derived, `waterlogged` excluded by
ADR 0033), so one id. Per state, 16 variants × (collision, selection) = 32 shape indexes. Two
rails per arm with one box per rail gives 9 boxes for the four-arm selection, which exceeds
`MAX_BOXES_PER_SHAPE` (8) if built with `Shape::union`; writing opposite arms as through-rails
(allowed overlap) caps it at 5. The snapshot's shape-table bound (10 per id + 2) assumes corners
and must be revisited for 32 per state.

### Cited Findings
- No `waterlogged` property; `contains_fluid` reserved for a separate layer —
  [ADR 0033 L46](docs/adr/0033-block-states-and-components.md); ids are one per state, 64 states
  per type cap — [ADR 0033](docs/adr/0033-block-states-and-components.md), [game_content AGENTS.md](crates/game_content/AGENTS.md)
- `Shape::union` returns **disjoint** boxes (each new box minus what is covered,
  `Box16::minus` up to six parts) and fails `TooManyBoxes` past 8; `Shape::intersection` the
  same cap — [shape.rs L46-70, L201-262](crates/game_voxel/src/shape.rs)
- `Shape::selection` / `Shape::collision` accept overlapping boxes (sorted, deduplicated, fit
  and count checked only) — [shape.rs L144-165](crates/game_voxel/src/shape.rs)
- The authoring cap is the same 8 per `shape` component ("a shape has more than 8 boxes") —
  [shapes/tests.rs L300-305](crates/game_content/src/blocks/shapes/tests.rs)
- ADR 0034 makes 8 a format cap and says it is "Called into question if real content needs
  more than 8 boxes per shape" —
  [ADR 0034 L52, L125-130](docs/adr/0034-block-shapes-per-consumer-on-a-1-16-grid-one-local-frame.md)
- Drawing uses the selection shape (no separate render shape): `push_boxes` draws
  `selection_at(...)` boxes — [mesher.rs L374](crates/game_voxel/src/mesher.rs)
- Snapshot shapes bound `ids*10 + 2` capped at 65,536 addressable entries; boxes are six raw
  bytes; indexes are varints — [snapshot.rs L537-560](crates/game_content/src/snapshot.rs),
  [content_hash.rs L101-110](crates/game_content/src/content_hash.rs), changelog B3-1a
  ("six raw bytes per box") [PROTOCOL_CHANGELOG.md L18](crates/game_protocol/PROTOCOL_CHANGELOG.md)

### Inferences (my arithmetic, not measured)
- Box counts, Minecraft-like geometry (post 6..10, 0..16 drawn; rails 7..9 wide at y 6..9 and
  12..15; collision post + arms 0..24):
  - collision: 1 + k boxes for k arms (max 5), or ≤ 3 with through-bars;
  - selection/drawn, one box per rail per arm, disjoint: 1 + 2k (max **9**, over the cap);
  - selection/drawn with opposite arms merged into through-rails crossing the post: 1 + 2 ×
    (axes with an arm) (max **5**); rail faces inside the post are hidden (overdraw only, as
    `push_boxes` already accepts).
  - Consequence: variants must be assembled by concatenation with merging, not by
    `Shape::union` (which would cut through-rails into disjoint pieces and exceed 8).
- Shape table growth for the first fence geometry: ≈ 16 collision shapes (48 boxes) + 16
  selection shapes (≈ 64 boxes) ≈ 112 boxes × 6 B + 32 length bytes ≈ **0.7 KB**; each further
  material of the same geometry adds no shape (interning), only its type entry plus 32 index
  varints (≈ 32-64 B, 1-2 bytes each) plus the group string. Negligible against
  `MAX_SNAPSHOT_LEN` (4 MiB).
- Snapshot bound: an honest registry where many ids are fence states with *distinct* geometries
  could pass 10 shapes per id (worst case 2 + 32 = 34 per id), and `build_snapshot` would then
  refuse the server's own registry at start-up. **Opinion:** compute the bound from what was
  already read (2 + 2 × sets + 2 × declared variant slots, then `min(65,536)`) instead of a
  fixed per-id multiplier; the types are decoded before the tables, so the count is known.
- Selection = drawn: a ray between two rails goes through to the cell behind (the gap is not
  selectable), unlike Minecraft's arm outline. **Opinion:** acceptable for a first fence
  (Luanti's connected nodeboxes default the selection to the drawn box, from my own knowledge,
  not verified here); a separate render shape belongs with G4 render kinds.
- Walls (Minecraft's low/tall sides and post) are not a 4-bit problem (3 values per side plus a
  post bit derived from the cell above: up to 162 variants). **Opinion:** first walls as 4-bit
  masks with a post unless straight, tall/low later. Panes are the fence case (4-bit, group +
  full faces). Gates need stored `open` state and an interaction edit, which does not exist
  (`Edit` has `Place`, `Break`, `BreakPart` per [PROTOCOL_CHANGELOG.md L10](crates/game_protocol/PROTOCOL_CHANGELOG.md)).

### Gaps
- Exact preimage bytes would need the authored fence and `cargo xtask content-report` (not run:
  read-only task).
