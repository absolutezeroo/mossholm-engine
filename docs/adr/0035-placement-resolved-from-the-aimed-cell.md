---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted
date: 2026-12-17
decision-makers: project owner
consulted: the owner's engine audit (docs/MOSSHOLM_AUDIT_CONCEPTION_V3.md, D01 and D02), reports/Slab placement study.md
---

# ADR-0035: Placement resolved from the aimed cell by one shared function

## Context and problem statement

ADR 0033 made placement send inputs (`Edit::Place { against, face, block, aim }`, protocol
v14) and let `game_sim::placement_state` choose the state. Where the block goes is still
`face.neighbor(against)`, and the client rewrites `against` when it aims at a replaceable
block (it takes the block behind along the ray as the support). Two cases show this is not a
contract but an accident (`reports/Slab placement study.md`): a second slab half cannot go into
its slab's cell (the neighbour above is written, a half-block gap), and a side click on a
plant standing on solid ground is refused when the cell behind it is air (characterized by
`game_client` `a_side_click_on_a_plant_needs_a_support_behind_it_today`). Decide what a click
means before B3's shapes make more blocks partial.

## Decision drivers

- The client never chooses the final state nor where it goes; client prediction and server
  decision are one function (INV-01, INV-05).
- One meaning per coordinate: the aimed surface, the support the rules check, the cell written.
- A refusal never writes elsewhere (no silent redirect to a neighbour).
- No protocol growth per kind of block.

## Considered options

1. **Keep v14's meaning** (`against` = the support, written cell = its neighbour), with the
   client's rewriting. Works for cubes. Fails for completing a cell and for side clicks on
   plants.
2. **A message variant per gesture** (place beside, complete, replace). Grows the protocol with
   the packs' blocks; the client picks the gesture, so the server trusts a choice it can make
   itself.
3. **One shared resolver**: the client sends the aimed cell, face and aim; a pure `game_sim`
   function returns the destination, the support checked and the state. Chosen.

## Decision

Chosen option: **3**.

- `Edit::Place`'s bytes stay; its meaning changes: `against` is **the aimed cell** (the cell
  whose selection shape the ray hit, ADR 0034), never rewritten by the client.
- `game_sim::resolve_place(registry, world, against, face, block, aim) -> Result<Resolution, EditError>`
  decides, in order: the **destination** (the aimed cell when the incoming block replaces it,
  `REPLACEABLE`, or completes it, a compatible partial state; else the neighbour across
  `face`); the **support** checked, from the incoming block's rule (its `requires_support`
  footprint against the offered support of the destination's neighbour, ADR 0034), never "the
  cell behind along the ray"; the **state**, `placement_state` plus the composition rule.
  `try_edit` calls it; the client predicts with it; the server decides with it; reach is
  measured to the aimed cell; caps apply to the destination's chunk.
- **Composition** in B3: a `slab` trait with values `bottom`, `top`, `double` (default
  `bottom`); placing a slab into a cell holding the other half of the **same** slab type
  writes `double`; different materials never merge.
- The player overlap is tested against the **collision boxes of the state written**, not the
  whole cell (a player standing on a bottom slab does not block its top half from beside;
  one inside the top half does).
- A target changed between the click and the decision is refused with the actual block, as
  today.
- **Wire**: no byte changes; the meaning change of `against` and of `Edit::cell()` is folded
  into the unreleased protocol v14 (no remote; the local `main` is far behind), recorded in its
  changelog entry; if v14 ships before this lands, it is v15. A new `Edit` variant only if a
  future block has two gestures on the same (cell, face, hit): none of the audit's witnesses
  does.

> Summary: in the context of blocks that complete or replace a cell, facing a placement rule
> that only knows "the neighbour of the clicked face", we choose one shared pure resolver of
> the destination, support and state from the aimed cell, to keep prediction exact and the
> protocol stable, accepting a meaning change of `Edit::Place` and a shape-aware ray first.

### Consequences

- Positive: a slab completes in its cell; a plant is replaced from any side when it stands on
  solid ground; a wall mount checks the face it hangs on; the client does no geometry the
  server trusts.
- Negative: `try_edit`'s placement part moves into the resolver (one more pure function to
  prove); the resolver needs the selection shapes of ADR 0034 before it can merge safely
  (without them a click into a slab's empty half would merge).
- What changes for agents or the code: `game_sim` gains `resolve_place`; `game_client`'s
  `aim::place_edit` stops rewriting `against`; `Edit::cell()` stops being a pure function of
  the message (callers use the resolver); the D01 characterization test is updated on purpose;
  `game_protocol`'s changelog records the meaning.

### Confirmation

- The study's seven tests: merge on the slab's top; a ray through the empty half places
  beyond; a player on the slab blocks only what overlaps it; the plant's side click places;
  two clients completing one slab in one frame (the second refused with `double`); the merged
  cell restored after a restart and an old slab row resolved to `bottom`; a top slab's bottom
  face merges, its occupied side places beside.
- Prediction equals the server for every case (end to end over the in-memory link).
- Called into question if the resolver cannot tell two gestures apart from (aimed cell, face,
  hit) for a real block: then a generic gesture variant, through INV-06.

## Amendment (2026-12-17): what step B3-2b settled

Details the decision, changes none of it:

- **A changed target is detected from the aim**: the hit point (`PlaceAim::hit`, 1/256 of the
  aimed cell) must lie on the face named of one of the aimed state's selection boxes, within
  4/256 of a block (the client's `f32` point near the world's edge; faces on the 1/16 grid are
  16 units apart); otherwise `EditError::TargetChanged`. That is how the second of two clicks
  completing one slab is refused (its top is no longer at half height) instead of placing a
  slab above, and how a placement naming air is refused.
- **Placing beside** a block still needs that block `SOLID`; replacing (`REPLACEABLE`) or
  completing (the other half of the same slab, clicked on its open face, or placed into a
  cell holding the other half) needs nothing of the aimed block.
- **The support rule** stays B1's (`requires_support(side: below)`: a `SOLID` block below the
  destination) until B3-5 compares footprints.
- **The server** measures reach to the aimed cell first, then asks `game_sim::edit_cell` for
  the destination (its chunk carries the modified-chunk caps; a destination out of the world
  or unloaded is refused as such); a refusal names the destination once it is decided, else
  the aimed cell. Never earlier: naming the destination of an out-of-reach or rate-limited
  placement told a client whether any loaded block far away was full and the cell beyond it
  free (review of B3-2b). `Edit::cell()` is removed.
- **A slab** needs its lower half's `shape`, every box within y 0 to 8, filling the cell once
  doubled: the open face at half height and the refused second click hold for every slab.
- **The `slab` trait** is written for the bottom half: `top` is it flipped, `double` both
  halves (the full cube when they fill the cell); `half` and `slab` on one block are refused.

## Amendment (2026-12-21): the trait's name is `half_cell`

The owner's rule of 2026-12-21 (AGENTS.md invariant 10): the game pack is a mod like any
other, so the engine names mechanisms, never game things. The `slab` trait and its reserved
property are renamed `half_cell` (component `half_cell`, property `half_cell` with the same
values; `BlockRegistry::half_cell_side`, `half_cell_with_side`, `half_cell_double`). Nothing
else changes: the pack's blocks keep their names (`stone_slab`). Worlds are not migrated
while the game is unpublished: a stored key `…[slab=…]` resolves through ADR 0033's rules
(`slab` dropped, `half_cell` filled with its default), so every half of such a world becomes
its block's `bottom` state (tops, doubles and vertical halves included, the other rows
aliases of it), and a chunk holding a mixed cell no longer reads as cells (two bottoms make
no cell): its load fails and the chunk is quarantined, never regenerated. `cargo xtask
world-check` names such chunks. A world without these blocks is unaffected. Protocol v14
entry.

## Open points and references

- The smallest experiment that could refute it (the study): the resolver and the shape-aware
  ray on one slab type, before any collision or rendering work.
- Wall mounting's orientation from the clicked face: settled by ADR 0034's amendment
  "Wall mounting (B3-5b)", without a new trait (`placement_state` turns an orientation
  property so the state's need faces the clicked block; `requires_support(side: behind)`).
- Research: the owner's audit D01 and D02, `reports/Slab placement study.md`; Bedrock's
  placement traits and filters as references for separating orientation and allowed faces.
