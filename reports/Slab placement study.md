# Slab placement study: what a click means before B3

The owner's engine audit (`../docs/MOSSHOLM_V4/MOSSHOLM_AUDIT_CONCEPTION_V3.md`, 2026-12-16, "first mandate")
asks for a read-only trace of one scenario, a slab completed in its own cell, from the click
to the restored world, comparing today's neighbour placement with a second half placed in the
same cell. This study answers it on the code at `805350f` (2026-12-17). Nothing here changes a
contract; it prepares the B3 ADR.

## What changed since the audit's commit (`50aaf60`)

| Audit item | State now |
|---|---|
| B1-10b, a block losing its support | Done (`8109700`): event-driven, budgeted queue, chunk encoded once per frame. |
| F02-A, an accepted edit without its broadcast | Fixed (`0eb54ba`): a loaded chunk without its cached message refuses the edit **before** the world changes (`EditRejection::NotCached`); a break checks the same. The revision is bumped per change (`ChunkMessages::bump_revision`), the payload re-encoded once per changed chunk at the end of the frame (`FrameEdits::encode`): D02's first step. |
| D03, when a consequence is judged | The owner chose "end of the tick" (`0eb54ba`): the cell above each direct change is judged after the frame's edits, whatever the budget. |
| F04-A, the fixture using every component | Test `the_audit_fixture_uses_every_component_and_its_limits_hold` (`805350f`): every assertion holds. |
| D01, the side click on a plant | Characterized by `a_side_click_on_a_plant_needs_a_support_behind_it_today` (`805350f`): refused today. |

## The trace today, for a full cube

| Stage | Code | What it assumes |
|---|---|---|
| Aim | `game_client/src/player/aim.rs` `aim` → `game_voxel::raycast` with `chunks::is_targetable` (any non-air block) | Every non-air cell is a full cube to the ray: the hit is the cell's box, its `face` the cell face entered, its `point` on that face. |
| Intent | `aim::place_edit` | `against` = the hit block, or, when the hit block is `REPLACEABLE`, the block behind it along the ray (so the written cell is the plant's). `block` = the default state; `aim` = the hit point in the **support's** cell, yaw, pitch. |
| Shared rules | `game_sim::try_edit` (`edit.rs`) | `against` loaded and `SOLID`; cell = `face.neighbor(against)` must be air or `REPLACEABLE`; state = `placement_state(block, face, aim)`; a `Support::Below` state needs a `SOLID` block under the cell; no player's box overlaps `Aabb::block(cell)` (the full cell). |
| Server | `game_server::edit::check_and_apply` | Reach measured to `against` from the server eye; caps on the cell's chunk; the cached message checked first (F02-A). |
| Effect | `FrameEdits::record`, `settle`, `encode`, `journal` | One cell written; revision + 1; journal row `(pos, revision, BlockId)`; the cell above judged at the end of the frame (D03). |
| Wire | `BlockChanged` then `EditAck` on the ordered world channel | A refusal carries the cell's actual block (`EditResult::Rejected { pos: cell, actual }`). |
| Client reconciliation | `game_client/src/net/edits.rs` | The predicted cell holds the server's `BlockChanged` until the ack; a refusal restores `actual` at the same cell. |
| Persistence | `world/save.rs`, `world/acquire.rs` `restore` | Rows store `BlockId`s of the world's table; any state is a row like any other; `restore` checks ids against the registry. |
| Physics | `game_sim/src/physics/collision.rs` | A `SOLID` cell is `Aabb::block(cell)`, a full cube. |
| Camera | `player/camera.rs` (`chunks::is_solid`) | A `SOLID` cell stops the camera as a full cube. |
| Meshing | `game_voxel` mesher | A face is hidden by an `OPAQUE` neighbour, whole. |

Everything below the intent already works per cell and per `BlockId`: it does not care what a
state looks like. The assumptions that break on a slab are the **full cell** ones: the ray,
the occupancy rule, the player overlap, the collision, the camera and the face culling.

## The three coordinates, case by case

| Case | Aimed surface | Support the rules check | Cell written | Today |
|---|---|---|---|---|
| Cube on the ground | ground's top face | `against` (the ground) `SOLID` | the cell above | correct |
| Plant, clicked from above | plant's top (as a full cell) | the ground under the plant (`against` rewritten) | the plant's cell | correct |
| Plant, clicked on its side (T5, D01) | plant's east face | the cell **behind** the plant along the ray | the plant's cell | **refused** when that cell is air, though the plant stands on solid ground (characterization test) |
| Second half on a bottom slab (T2) | the slab's top, at half height | the slab, as a compatible partial shape | the slab's cell | **impossible**: the ray sees a full cell and hits its top at full height; the slab is not air nor `REPLACEABLE`, so the cell above is written: a gap of half a block |
| Wall mount (T3) | the wall's face | an area of that face the mount needs | the cell in front | the cell is right, the support is not checked (only `against` `SOLID`); no orientation from the clicked face |
| Target changed between click and decision | the initial one | its precondition fails | none | correct: refused, `actual` restored, no redirect to a neighbour |

## Option A: keep the neighbour rule (v14 as is), add shapes

**First failure.** The slab's second half (T2). Even with collision and rendering made
shape-aware, "face → neighbour cell" cannot express completing a cell: clicking a bottom
slab's top writes a bottom slab in the cell above. The plant's side click (D01) also stays
refused, since the client's rewriting of `against` picks a support from the ray, not from the
block being placed.

**What it keeps.** No protocol semantics change, no resolver. Sufficient if B3 is limited to
shapes that never combine in a cell and if side clicks on plants are accepted as refused.

## Option B: one shared resolver decides the destination

A pure function in `game_sim`, run by the client to predict and by the server to decide,
turns an intent into a resolution:

```text
resolve_place(registry, world, intent: { aimed cell, aimed face, hit, yaw, pitch, block })
    -> Ok(Resolution { destination cell, support cell(s) checked, state written })
     | Err(refusal)
```

- `against` becomes **the aimed cell**, always: the client no longer rewrites it. The
  resolver picks the destination: the aimed cell itself when the incoming block completes it
  (a compatible half) or replaces it (`REPLACEABLE`), else the neighbour across the face.
- The support checked follows the **incoming** block's rule (`requires_support`, later a
  footprint on a face, D04-5), never "whatever cell lies behind along the ray": the plant's
  side click places when the ground under the plant is solid.
- The state comes from `placement_state` as today, plus the composition rule: a bottom half
  and a top half of the same slab type make the full state (Minecraft's `type=double`).
- A refusal never writes elsewhere; a target changed meanwhile refuses with the actual block,
  as today.

**First failure.** Targeting. The resolver can only merge if the client knows it hit the slab,
not the empty half above it: with today's full-cell ray, a click into the empty upper half of a
bottom slab's cell hits that cell and would merge where the player meant the cell beyond. So
option B needs the **selection shape** from B3 (D04-6): the ray walks cells as now, then
intersects the cell's selection boxes and goes on through their empty parts.

**Second failure.** The player overlap: `try_edit` refuses when any player box overlaps the
whole cell. A player standing on a bottom slab (feet at half height) would block the top half
for no reason: the check must use the **collision boxes of the state written**, not the cell.

**State model.** The `half` trait has two values (`bottom`, `top`); a completed slab is a third
state. Either a `slab` trait with `bottom`, `top`, `double` (one type, one placeable default,
`placement_state` choosing `bottom`/`top`, the resolver `double`), or a separate full block
named by the slab's definition. The first keeps one family per material and is the shape the
audit's D05 profiles generate; it needs no change to the registry (3 states, well under 64).

## Is protocol v14 enough?

Yes for slabs, with a change of meaning: the bytes of `Edit::Place { against, face, block, aim }`
stay; `against` changes from "the support" to "the aimed cell", and `cell()` from
`face.neighbor(against)` to "whatever the resolver decides". For slabs the intent is
unambiguous from (aimed cell, face, hit) once the ray is shape-aware: top of a bottom half or
bottom of a top half merges; a side click on the occupied half places beside it (Minecraft's
behaviour); a click cannot land in the empty half. INV-06 asks a version bump and an ADR for a
semantics change: v14 is not released (no remote, the local `main` is at v0), so the change can
be folded into the v14 changelog entry, decided in the B3 ADR. A new `Edit` variant is needed
only if a future block has two gestures on the same (cell, face, hit); none of T1 to T5 does.

`Edit::cell()` is used by the server's reach and cap checks and by the client's prediction:
with option B both call the resolver instead. The server measures reach to the aimed cell (as
now, `targeted()`), and checks caps on the destination's chunk.

## Tests that decide between A and B

1. **Merge**: a bottom slab at (0, 1, 0) on stone; click its top. B writes `slab[type=double]`
   at (0, 1, 0), predicted equal to the server; A writes a bottom slab at (0, 2, 0).
2. **Empty half**: same slab; a ray through the empty upper half towards a wall behind. B (with
   the selection shape) places against the wall; a full-cell ray would merge.
3. **Player on the slab**: feet at y = 1.5 on the bottom slab; the top half overlaps the player:
   refused. A player beside it: accepted. A full-cell overlap refuses both.
4. **Plant side click** (the characterization test, flipped): B places into the plant's cell
   on the ground's support; the test is updated on purpose.
5. **Concurrent halves**: two clients complete the same slab in one frame: the first merges,
   the second is refused with `actual = double`, never redirected.
6. **Restore**: the merged cell survives a restart (`restore` reads its row like any state) and
   an old world without the `type` property resolves its slab rows to `bottom` (B1-4's default
   fill).
7. **Rotation and faces**: a top slab clicked on its bottom face merges; on its side in the
   occupied half places beside it.

## Migration cost and old worlds

- No stored data changes: rows are `BlockId`s, a `double` state is a new row appended by
  `assign_block_ids`. Worlds made before keep their ids (B1-4).
- No wire byte changes; a meaning change of `against` folded into the unreleased v14 (or v15
  if v14 ships first).
- Code: the resolver in `game_sim` (replacing `try_edit`'s occupancy and support part and the
  client's `place_edit` rewriting), the shape-aware ray and player overlap, the slab trait. The
  collision, camera and culling changes are B3's anyway, in either option.

## The F02-A path, separately

Fixed in `0eb54ba`: a missing cached message is refused before anything is applied, for edits
and breaks. What remains is the late failure (a chunk that cannot be encoded after the change):
the saves halt, the client got its `BlockChanged` and `Accepted` (the record exists and the
revision was bumped), and new clients would read the previous payload at the new revision until
a restart. It needs an invalid storage to happen (the encoder only fails past its size caps);
the protective halt stays, as the audit advises.

## Recommendation

**Option B**, built in B3, in this order:

1. The selection shape and the shape-aware ray (the ray's first failure under B).
2. The resolver in `game_sim`, `against` as the aimed cell, the incoming block's support rule,
   the overlap against the written state's collision boxes; the D01 characterization test
   flipped on purpose.
3. The `slab` trait (`bottom`, `top`, `double`) and its composition rule.
4. Collision, camera and culling on boxes (B3's own work in either option).

**Smallest experiment that could refute it**: tests 1, 2 and 3 above on a single slab type,
with the shape-aware ray and the resolver only (no collision or rendering work): if the
resolver cannot tell merge from neighbour from (aimed cell, face, hit) in one of them, or if
prediction and server disagree, the protocol needs a new gesture variant and option B must be
revised before the ADR.
