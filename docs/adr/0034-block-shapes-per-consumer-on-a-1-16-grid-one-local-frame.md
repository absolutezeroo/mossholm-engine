---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted
date: 2026-12-17
decision-makers: project owner
consulted: research agents (reports/Block system.md and research_notes/Block system/, reports/Block states B1.md), the owner's engine audit (docs/MOSSHOLM_AUDIT_CONCEPTION_V3.md, D04 and F04), reports/Slab placement study.md
---

# ADR-0034: Block shapes per consumer on a 1/16 grid, one local frame

## Context and problem statement

Step B3 of `docs/ROADMAP.md` gives blocks shapes other than the full cube: slabs, stairs,
fences, posts, thin plates, plants without collision. Today one flag, `SOLID`, means five
things at once: collision (`game_sim` `move_aabb`, full cells), the player overlap of a
placement (`try_edit`, `Aabb::block(cell)`), what the aiming ray hits and the camera stops
on (full cells), what a block placed on top needs (`Support::Below`), and, with `OPAQUE`,
which faces the mesher hides. A slab breaks every one of them (the owner's audit, D04-5 and
D04-6; `reports/Slab placement study.md`). B1 made orientation a property (`facing`, `axis`,
`half`), but the appearance turns only for `axis`, so a `facing` block can have an invisible
orientation (D04-4). Decide how a state describes its shapes, how they turn with it, and
what each consumer reads, before writing any of it.

## Decision drivers

- Prediction stays exact: client and server read the same integer shapes (INV-05, ADR 0007).
- The full cube keeps today's cost on every hot path (collision, meshing, ray).
- A mod author describes a new shape with data, without Rust naming a block (ADR 0021, 0033;
  the audit's criterion: T1 to T5 without a block-named condition).
- One meaning per question: what stops a body, what a cursor selects, what a face offers to a
  neighbour, what hides a neighbour's face.
- Bounded memory at the 65,536-id cap, shapes shared between ids.

## Considered options

1. **Keep `SOLID` and `OPAQUE`, add a per-state "model" for rendering only.** Cheapest; slabs
   look right but collide, select and support as cubes. Rejected: it is the five-meanings
   problem with a sixth.
2. **One shape per state used by every consumer.** One box list; a fence would collide at its
   drawn height, a plant would select and collide the same, a ladder could not be thin for
   selection and climbable for movement. Rejected: the references all separate them
   (`reports/Block system.md`: Minecraft's hitboxes, Luanti's node boxes).
3. **Shapes per consumer, boxes on a 1/16 grid, compiled per state and shared, one local
   frame for everything that turns.** Chosen.

## Decision

Chosen option: **3**.

1. **Boxes on a 1/16 grid.** A shape is a list of axis-aligned boxes with corners in sixteenths
   of a block, `0 ≤ min < max ≤ 16` on each axis (a collision box may reach 24 upward, for
   fences, as Minecraft's 1.5-block hitbox), at most `MAX_BOXES_PER_SHAPE` (8, a format cap).
   One sixteenth is 256 simulation units (1/4096 of a block), so every box converts to exact
   integers.
2. **Four shapes per state, each with its own meaning**, declared by components (ADR 0033's
   closed enum, per state through permutations where they may vary):
   - **collision** (what stops a body; `game_sim`): default the full cube for a `solid` block,
     none otherwise;
   - **selection** (what the aiming ray hits; also what the placement's player-overlap test
     and the camera use, each with its own policy): default the collision shape, else the full
     cell for a non-air block;
   - **support offered**, per face: none, full, or a footprint (the face's area covered, a
     16×16 mask) — what a neighbour that needs a support may stand on (the audit's D04-5);
   - **occlusion**, per face: which of its faces fully hide a neighbour's face (full only in
     B3; partial masks deferred until a measured need).
   The component vocabulary: `shape(collision: [...], selection: [...])` with named shared
   profiles (`full`, `none`, `slab_bottom`, ...) from the pack (D05's profiles), and
   `support(faces: {...})`; a missing component keeps today's meaning, so every existing
   block file loads unchanged.
3. **`SOLID` splits.** Collision, support and selection read their own compiled column; `SOLID`
   stays only as a derived "has collision" bit for code that has not moved yet, and goes once
   every reader uses the shapes. `requires_support(side: below)` (B1-10) compares the incoming
   block's needed footprint with the offered support of the face below (a full face for the
   B1 rule), never `SOLID` again.
4. **One local frame.** A state's shapes, supports, appearance faces and, later, ports are
   authored in the block's frame: front −Z, right +X, up +Y. The state's orientation
   (`facing`, `axis`, `half` and the `slab` trait of ADR 0035) is compiled into one rotation
   (and a vertical flip for `half=top`) applied to all of them at load, so a texture never
   turns without its shape (T1). A six-way `facing` uses a fixed roll; no 24-orientation
   property unless a block needs one. The appearance's front face (missing today) is added to
   appearance files with this frame.
5. **Compiled per state, shared.** At load each state gets a shape class byte (`empty`, `full`,
   `boxes`, Azalea's fast path) and indexes into deduplicated tables (`shapes`, `footprints`),
   in the registry; the snapshot and the content hash carry them (a new `CONTENT_HASH_VERSION`
   and protocol bump). Full cubes take the class byte's fast path everywhere.
6. **Consumers** (each in its own step):
   - `move_aabb` sweeps the player box against the boxes of the cells it crosses (one extra row
     below for boxes taller than a block), integers only; step-up stays deferred (ADR 0008);
   - the ray walks cells as today, then intersects the hit cell's selection boxes and goes on
     through their empty parts; the camera keeps a wider margin;
   - the mesher hides a face only against a neighbour's full occluding face; box faces are
     emitted per box. Fractional positions need a vertex format change: the audit's D06 asks
     to first try the current format with exact fractional conversion (a 1/16 step over 0 to
     32 is exact in binary16), measured before any new layout;
   - connections (`connects`) stay derived at use: a 4- or 6-bit neighbour mask selects one of
     the precomputed unioned shapes; never stored (`reports/Block states B1.md`).

**Amendment (2026-12-20, caves step C7 of `docs/specs/caves.md`, research `reports/Cave biomes and speleothems.md`; status Proposed, written by the agent the owner delegated the caves to): vertical connections (speleothems).**
- A connected type may read the cells **below and above** it instead of its four sides (`BlockTypeDef::connects_vertically`; `BlockRegistry::connection_mask` then gives bit 0 below, bit 1 above: a cell continues the stack when it holds a connected block of the same `connects` group). The variants stay derived when read, never stored (audit D04-2), through the one entry point every reader uses (`variant_at`: the mesher's padded sample, the simulation's collision, the aiming ray).
- The `tapered(base, middle, tip)` component (needs `half` and `connects`; never with `corners`, `connected`, `shape`, `orientable` or `slab`; nothing past the cell) compiles each state's variants: on the side the state is attached to (below for `half=bottom`, above for `half=top`) rock and on the other more stack is the base, stack on both the middle, nothing beyond it the tip; each part turned with the state. Three parts, not Minecraft's five thickness states: a fourth part would need a cell two away, which no shape rule reads.
- Encoding: the type's connection byte gains bit 1 (vertical); a fence's byte is unchanged, so no layout moves (folded into the unreleased content hash 3).

> Summary: in the context of blocks that must stop being full cubes, facing one flag that
> means five things, we choose per-consumer shapes of boxes on a 1/16 grid, compiled per state
> into shared tables and turned by one local frame, to keep prediction exact and the full cube
> fast while letting packs describe shapes as data, accepting a new snapshot layout, a vertex
> format experiment and more compiled tables.

### Consequences

- Positive: a slab collides, selects and supports as a slab; a plant selects without
  colliding; a fence collides higher than it looks; textures, shapes and supports can never
  disagree on orientation; full cubes keep their fast paths.
- Negative: four new compiled columns and two shared tables in the registry, the snapshot and
  the hash; the mesher, collision and ray gain box paths with their own proofs (the greedy
  mesher's `unit_faces` proof only covers cubes: F04-C's independent reference for small box
  scenes is needed); B3 lands in several steps.
- What changes for agents or the code: `game_voxel` gains `Shape`, the 1/16 box type and the
  compiled tables; `game_content` gains the `shape` and `support` components and profiles;
  `game_sim` reads shapes in `move_aabb` and the placement overlap; the client's ray, camera
  and mesher read them. `SOLID` readers move one by one; INV-05's integer rule covers the boxes.

### Confirmation

- The audit's five witnesses as tests: T1 an oriented cube whose texture, shape and support
  turn together in the four rotations; T2 the slab (with ADR 0035); T3 a wall mount needing a
  footprint; T4 a fence group between two packs (visual connection only); T5 a plant that
  selects without colliding and survives a save and a pack change.
- Collision: a proptest that `move_aabb` against boxes never ends inside a box, on positive
  and negative coordinates and chunk borders; full cubes give bit-identical results to today.
- Ray: every hit lies on a selection box; a ray through a slab's empty half goes on.
- Meshing: an independent reference on sixteenths for small scenes (two bottom slabs hide their
  shared face; a slab against a cube leaves 128 of 256 sixteenths of the cube's face visible).
- Called into question if real content needs more than 8 boxes per shape or partial occlusion
  shows a measurable overdraw cost, or if the current vertex format fails the fractional
  experiment.

## Amendment (2026-12-17): what step B3-1b settled

Details the decision, changes none of it:

- **Profiles.** The audit's D05 verdict (an offline generator experiment before any profile
  field in the pack format) comes first: until it runs, a file writes `full`, `empty` (collision
  only: a block is always selectable) or inline `boxes([(x0, y0, z0, x1, y1, z1)])`; pack-wide
  named profiles (`slab_bottom`, ...) follow that experiment.
- **Support** names faces of the local frame (`down`, `up`, `front` −Z, `back` +Z, `left` −X,
  `right` +X): `none`, `full` or `area([(u0, v0, u1, v1)])` rectangles on the face's plane, in
  the axes of `game_voxel::Footprint`; a face left out offers what the collision covers there.
- **Selection** by default is the collision clipped to the cell (a fence's post is selected up
  to its cell's top), or the full cell when there is no collision; a collision box always
  starts inside its cell.
- A permutation's `shape` or `support` replaces the root's whole: a field it leaves out takes
  the default, not the root's value.
- **Occlusion** has no component in B3: an `opaque` block hides the faces its selection covers
  whole.
- **`SOLID`**: the file's `solid` is the default collision (the full cube or none); a state's
  `shape(collision: ...)` replaces it, and `SOLID` is derived from the result.
- **The turn** of a state: `half=top` flips it, then `facing` turns it about the vertical
  (`north` unturned) or tips its front up or down, and `axis` lays its up along x or z. A
  collision box rising past the cell turns only about the vertical; any other state carrying
  one is a load error.
- A type declares shapes only when a list holds `shape`, `support` or `requires_support` (since B3-5a): other blocks keep their
  flags' shapes and their snapshot bytes.
- **Needed support (B3-5a)**: `requires_support(side, area)` is each state's, turned with it, kept in its shape set; one rule places and breaks (`stands_on`: the neighbour's offered support covers the needed area); the server queues only the neighbours whose needed face touches a change. The per-type support byte is gone. The side is local: on an `orientable(axis)` block `below` follows the axis, and a `facing=up` block's needs turn with its front. A type may also name the blocks it stands on (`on: ["mossholm:dirt", "mossholm:grass"]`, the owner's choice of 2026-12-17: a flower grows on soil, not on stone), hashed and carried by the snapshot with the type; a placeholder below counts as named (a removed pack never drops what stood on its blocks). Named groups (a pack-extensible "fertile soil") come with the tags ADR (G4) and will be written in the same place.
- **Wall mounting (B3-5b)**: `requires_support` also takes `side: behind` (local back, +Z) and `side: above`. No new trait and no snapshot field: `placement_state`, when the state its table gives needs a support away from the clicked block, turns one orientation property (`facing`, `axis`, `half`, in that order, values in order) to the first state whose need faces the clicked block; so a wall mount sits with its back to the wall clicked, a six-way one also on floors and ceilings. The audit's witness T3 is a server test: a mount needing the upper part of a stair's back falls when the stairs turn round.
- **Appearances in the local frame (B3-5c)**: a state's appearance turns with the turn its shapes take: each world face shows the face of the file the turn brings there, its image turned by the quarter turns that carry it as the rotation (`facing`, `axis`) carries the face; a flip (`half=top`) swaps top and bottom but turns no image (an image cannot be mirrored: sides stay upright, as Minecraft's `uvlock`). Compass names in appearance files are the default orientation's, the local frame, and `front`, `back`, `right`, `left` may be written. The audit's witness T1 is a test: a front texture, a front shape and a front support turn together in the four facings. Lying logs now turn opposite faces opposite ways (the B1-9 table turned every bark face one way).
- **Corners (B3-6a)**, the owner's choice of 2026-12-17 (Minecraft-like stair corners, derived when read, never stored): a `corners` component (per type, with `orientable(family: horizontal)`, never a block name) gives each state four variants made at load from its shape in the local frame (outer on a side: the shape and itself turned so its back is on that side, in common; inner: both together, as disjoint boxes), turned as the state; the snapshot and the hash carry them (collision and selection only). `BlockRegistry::corner_at(id, neighbour)` picks one from the front and back neighbours: behind it a perpendicular corner block of the same half makes an outer corner on the side its back points to, else in front of it an inner corner on that side, unless the cell continuing the straight run holds one like it; unknown cells count as none. Collision, the aim and drawing read the variant (`collision_at`, `selection_at`); the state's occlusion and offered support are narrowed to what every variant shares (the two outer corners' common part), so nothing a neighbour reads depends on a cell two away (no cascade, no chunk border case). Consequence: a bottom stair forming corners offers only its lower half on its back and sides, nothing on its top, and hides only the face below it; a wall mount needing the upper part of a stair's back (T3) needs stairs without `corners`, and when the pack's stairs gain `corners`, mounts already placed there fall at their support's next change (`compare_reports` marks the change as a risk). A type without `half` makes corners only with types without one. A union keeps a collision box rising past the cell whole (a part cut from it could lie wholly above the cell). A player's edit (a placement or a break) that would turn a neighbour forming corners into a shape holding a player is refused (`ObstructedByPlayer`, predicted alike: the player steps aside; Minecraft breaks and pushes the player instead); only players' edits are guarded: a server-side break (a block update) or a neighbour chunk loaded later may still change a corner around a player, who walks out (a box already overlapped never holds a move). A returning player's placement waits for the neighbours a corner reads. Corners are read from loaded neighbours only: a neighbour the client has not received yet counts as none, a short prediction difference until it arrives.
- **Meshing (B3-4)**: a block is drawn as its **selection** boxes (no separate render shape in
  B3); a face is hidden by a neighbour occluding the face it touches; only blocks occluding
  all six faces darken AO, and boxes carry none. D06's experiment held: sixteenths are exact in
  the 24-byte layout's `Float16` positions and UVs (below 128), so the layout is unchanged; the
  shader finds an interior face's cell from its plane rounded to a sixteenth.

## Amendment (2026-12-19): connected blocks, fences first

Accepted by the owner on 2026-12-19. Research `reports/Connected blocks and fences.md`; the owner's
choices of 2026-12-19: a fence collides one block tall (one jumps over it), connects to full
blocks, fences of different groups do not join, gates wait for an interaction edit.

- **Derived, never stored** (ADR 0033 decision 4): a connected type has one state per
  orientation it declares (a fence: one), no connection property. Its shape is chosen when read
  from a **mask** of its four horizontal neighbours, in a fixed order (north, east, south,
  west), computed by one pure function read by every consumer (collision, the aim, drawing, the
  placement's overlap and `neighbours_obstruct`, the server's placement of a returning player),
  as corners are.
- **The mask rule**: a side connects when its neighbour is known and either is a connected type
  of the same `connects` group, or offers a full face on the touching side while the type
  accepts full faces (`full_faces`, per type; read from the whole cell, so a mixed cell's two
  halves count together). A connected type's own sides offer only its post, so two groups
  never join and no rule reads a cell two away. An unknown neighbour (not loaded) counts as not
  connected; a placeholder of a removed pack offers full faces (the audit's D05), so arms stay
  toward it.
- **A group names a material class, never a species** (the owner's rule of 2026-12-19: stone
  joins everything that is stone, wood every kind of wood): every wooden fence (oak, spruce,
  birch...) is in one group, every stone one (stone, cobblestone...) in another; the panes and
  walls of a class will join its group. A pack adding a wood joins the wooden group, which is
  witness T4. Until the tags ADR (G4, the audit's "tags across packs"), a group is a name
  written in each type's `connects`; with tags, the material classes become tags (`wood`,
  `stone`) that any pack's block may carry, and a group will be one of them (the owner's
  direction of 2026-12-19), so a block joins a class by its tag instead of repeating a name.
- **Variants**: a type writes `connected(post: boxes([..]), arm: boxes([..]), full_faces: ..)`
  in its local frame (the arm toward the front, north); the loader compiles the 16 variants by
  **concatenating** the post and the arm turned toward each connected side (never `union`,
  which would cut rails apart and exceed the box cap), each within `MAX_BOXES_PER_SHAPE`; the
  state's occlusion is none and its offered support is what every variant shares (a fence's
  post; see walls below). No collision box rises past the cell
  (the owner's choice: one block). `corners` and `connected` exclude each other.
- **Snapshot**: the variants are carried with the type (collision and selection per variant),
  in the hash and the report; the decoder's bound on the shape table is computed from the
  entries it has read (each type's declared sets and variants) instead of a fixed multiple of
  the ids, so a pack of many fence geometries is not refused by its own server.
- **Known divergence window**, as for corners: a neighbour the client has not received yet
  counts as not connected, so the client predicts the arm late until the chunk arrives.
- **Gates and panes** follow: panes are fences with another geometry; gates need a stored
  `open` state, connectable faces per state, and an interaction edit that does not exist yet.
- **Walls** (the owner's choices of 2026-12-19, added after the fences were built): fences for
  wood, walls for stone, never a stone fence or a plank wall (realism; a log palisade is the
  woods' wall, later); a wall is one block tall like a fence; a straight run, joined on two
  opposite sides only, drops its post and its two arms meet in one smooth wall
  (`connected(.., straight_post: false)`; arms that touch merge as rails through a post do).
  Since the post is then not in every variant, a connected state offers on each face **what
  every variant offers** (as corners do), which for a fence is its post: a smooth wall offers
  nothing on its top (its straight run stops below it) and the middle of its foot below.

## Amendment (2026-12-21, forests stage B0, research `reports/Dynamic trees and felling.md`; status Proposed): branching blocks, a radius and six-face connections

The owner chose Dynamic-Trees-like trees for the survival pack: branches of varying thickness joining in every direction, a whole tree falling at once (ADR 0045). The engine gets a **generic** shape mechanism for it, the `branching` component, which knows nothing of trees (the owner's rule of 2026-12-21: the engine names the mechanism, never the game's content; a mod's coral, chorus or vines use it as the survival pack's trees do):

- **A stored radius, derived connections.** A `branching(solid_from: ..)` component (a trait: per type, root list; never with `orientable`, `half`, `slab`, `corners`, `connected`, `tapered`, `connects`, `shape`, `support` or `requires_support`) gives the type a reserved property `radius` of 1 to 8 (default 8): a centred core box of half-width `radius` sixteenths (radius 8 the full cube, which occludes, blocks the sky and greedy-meshes like any cube). Connections are never stored (ADR 0033 decision 4): six stored booleans times eight radii would be 512 states, past the cap of 64, and every edit would rewrite its neighbours. One cell of view gives no taper, so the radius must be stored; that is why speleothems stopped at three parts.
- **Six-face connections, computed on read.** A side connects when the neighbour is a single cell of the **same type** (never a material class: the survival pack's oak limb never joins a birch limb); the bottom face also connects to any full face (a stem stands on the ground); an unknown neighbour never connects; any other block never connects.
- **Option M, an arm at the thinner of the two radii** (the owner's choice of 2026-12-21 on the B0 renders `tools/tree_branches/render_options.py`, against option D, each arm at its own cell's radius, which drew a square collar wherever a thin branch left a thick one): a variant is the core (half-width `radius`) plus, toward each connected face, an arm of half-width `min(radius, neighbour's radius)` extended to the cell's face. Core plus six arm radii make about 447,000 distinct shapes, too many for the `u16`-indexed tables: so branching variants are **computed on read**, never tabulated. `ShapeVariant` gains `Branch { arms: [u8; 6] }` (each 0 = no arm, else the arm's half-width; with the state's own radius, everything the shape needs), `variant_at` reads it from the six neighbours, and `collision_at`/`selection_at` return the shape built from it (an owned small shape, at most 7 boxes, under `MAX_BOXES_PER_SHAPE` = 8; a cache keyed on the variant if a profile asks for it). Nothing of it enters the snapshot or the content hash beyond the type's `branching` component (its `solid_from` and each state's radius): the client derives the same shapes. Radius 8 with every arm at 8 is the full cube. When both arms along the core's axis (its thickest arm's, upright on a tie) are as wide as the core, `branch_boxes` gives one box through the cell in place of the core and those two arms (stage B3: the same cells, a third of the faces to draw).
- **Per consumer.** Collision and selection: the variant's boxes, except that parts thinner than the type's `solid_from` (1 to 9; 9: nothing collides) have no collision; the survival pack's trees set 3, so radius 1 and 2 are walked through (the owner's choice of 2026-12-21: never stuck in a crown); thicker branches collide and can be walked on; step-up never climbs onto them. A state's own shapes, what a reader knowing no neighbour sees, are its core alone. Support offered: what the core's collision covers on each face, so only radius 8 offers any (stage B2: the core reaches no face below 8, and an arm is not there in every variant); a branching type needs no support of its own: what holds the structure up is its link to the ground, which ADR 0045's collapse judges, not a cell. Occlusion and `OPAQUE`: radius 8 only, when the block file is opaque (light, sky, AO and cave culling see through thinner branches, as through fences).
- **The topology invariant** (owned by whatever places the blocks; for the survival pack's trees the generator, ADR 0015 forests amendment of B0): a branching cell touches no cell of its own type except its parent and its children, so derived connections equal the structure's real branching and ADR 0045's flood detaches exactly what lies beyond a cut.
- **Thick trunks** are 2×2 (or larger) columns of radius-8 cells, never Dynamic Trees' trunk shells (radius 9 to 24 in eight directions: 128 states, past the cap, and diagonal cells reading two cells away).

## Amendment of 2026-12-25: a ramp, the one shape that is no box; status Proposed

`shape(collision: ramp(from: 0, to: 16))` rises over the whole cell, from `from` sixteenths at the
block's front to `to` at its back (`0 <= from < to <= 16`). Two blocks make a gentler slope
(`from: 0, to: 8`, then `from: 8, to: 16`).

- **It is a box cut by its top.** The shape keeps the one box it is cut from (`Shape::boxes`) and,
  beside it, its `Ramp`: a reader that knows only boxes sees more than there is, never less. Those
  that must be exact read `Shape::ramp`: movement, overlap, aim, the hit's check, the outline.
- **It stays upright and alone:** it turns about the vertical only, and is refused with a half, a
  corner, a connected shape, and in `union` and `intersection`.
- **It offers** its bottom and its high side whole, on its flanks the squares wholly under the
  incline, nothing on top.
- **Its look is made from it** when its file gives no other: a free model (ADR 0076) of its faces,
  so neither the meshers nor the shaders know of ramps.
- **In the snapshot** each shape ends with one byte that says its ramp (protocol 29, content hash 20).

Not done: corners between two slopes, ramps over part of a cell.

## Open points and references

- Partial-face occlusion masks (deferred: full faces only in B3).
- Step-up and stairs' comfort: decided in ADR 0008's amendment of 2026-12-19 (step-up onto box tops within 9/16 block, never a connected block; a ground snap going down).
- Liquids sharing a cell with a block (ADR 0017): not in B3.
- Light through partial shapes: ADR of B4.
- Research: `reports/Block system.md` (shapes section, sources: Minecraft hitboxes and
  VoxelShapes, Luanti node boxes), `reports/Block states B1.md` (per-state columns, Azalea's
  class byte, derived connections), the owner's audit D04 and F04, `reports/Slab placement
  study.md`. Versions not verified again for this ADR.

## Amendment of 2026-12-19 (ADR 0038): content changes act at the next load

A block that no longer stands after a content change (a pack narrowing its support rule, or an
ADR 0037 removal taking its support) no longer waits for its support's next change: the owed
support checks are rebuilt when its chunk next loads, and it falls then, through the normal
break path. The count is logged at start-up and reported by `cargo xtask world-check`.

## Amendment of 2026-12-23 (step K6): eight and sixteen ways to face; status Proposed

- **Two families of `orientable`**, `eight_way` and `sixteen_way`, generate the reserved property
  `rotation`: sixteenths of a turn from north, clockwise seen from above (`0` north, `4` east),
  every second one for eight ways. A value means the same in both, so a block may go from eight
  to sixteen and keep its placed states.
- **Shapes stay on the grid.** The collision, the selection and the support of a state make its
  nearest quarter turn (halfway between two, the one before it, so `2` is still north). A box
  turned by 22.5° is no box: turning it would need another collision, on the server and in the
  prediction, for a post or a board where nobody feels the difference. A block that wants none
  gives a collision that looks the same from the four sides.
- **The look makes the rest** (ADR 0022, amendment of 2026-12-23), and the outline of the aimed
  block follows it. Such a block needs a `shape` whose selection leaves its cell unfilled and,
  when `opaque`, covers no whole side: refused at load, since turning it would leave a hole. Never
  with `half_cell`: a half would cross the other one.
- **Placed** facing the player, the nearest of its ways; one of the four sides while sneaking, and
  always for a block whose needed support is beside it.
- **Not taken:** a number of `steps` (4 is `horizontal`; 32 or more is past what a cell's states
  should pay for a look), and a choice between the look and the face clicked (a block hung on
  the face clicked is `horizontal` with `requires_support(side: behind)`).

## Amendment of 2026-12-24: a block on the wall, the floor or the ceiling; status Proposed

- **A trait, `mount`**, generates the reserved property `mount`: `behind` (the default, upright),
  `below` (laid on its back) or `above` (hung by it). It needs `orientable(family: horizontal)`:
  with the four ways it makes twelve poses. Its shapes, support and look are written once, upright.
- **The turn**: the back (+Z of the local frame) goes against what holds the block, and its bottom
  points the way of `facing`, in both; then a state turns as any other does.
- **Placed** by the face clicked. On a side `facing` comes away from it, as for any wall mount; on a
  floor or under a ceiling it is the way the player looks, so its top comes toward them.
- Beside `half`, `half_cell`, `corners`, `swing` or `joins` it is refused: each reads an upright
  block's half or sides.
- **Stored worlds** keep their blocks: a key without `mount` is the default's, `behind`, the only way
  such a block hung before. An older build refuses the content as it does any other change of it.
- **Not taken:** `orientable(family: facing)`, which already hangs a block on all six faces but always
  lays it the same way on a floor or a ceiling; twelve values in one property, which would have
  turned `facing` into another list for the blocks that gain it.
