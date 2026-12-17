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

## Open points and references

- The smallest experiment that could refute it (the study): the resolver and the shape-aware
  ray on one slab type, before any collision or rendering work.
- Wall mounting's orientation from the clicked face (`orientable(from: face)`) and
  `requires_support(side: behind)`.
- Research: the owner's audit D01 and D02, `reports/Slab placement study.md`; Bedrock's
  placement traits and filters as references for separating orientation and allowed faces.
