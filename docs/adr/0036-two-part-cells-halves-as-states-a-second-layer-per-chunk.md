---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted
date: 2026-12-17
decision-makers: the owner
consulted: research `reports/Cases à deux matériaux.md` (four research agents, a report writer)
---

# ADR-0036: Two-part cells: halves as states, a second layer per chunk

## Context and problem statement

After testing B3's slabs and stairs (2026-12-17), the owner asked for cells holding two
materials, each part breakable on its own, and for no half-block gaps: a full block placed on a
bottom slab fills its empty upper half as a half of its own material, every material gets halves
automatically, and a stair placed against a slab's empty half keeps the part of the stair that
fits there. Today a cell is one `u16` `BlockId` everywhere (storage, wire, journal, mesher,
prediction), and ADR 0035 merges two halves only when they are the same block. The research
found no base game doing this natively; every mod that does keeps the second material in a
block entity, and their trackers show light leaks, invisible blocks after a reload and the wrong
half broken.

## Decision drivers

- One answer to "what is in this cell", identical on client and server in the same frame
  (prediction, INV-01/05), read by every consumer (collision, aim, mesher, support, journal).
- World ids are append-only and never reclaimed (ADR 0009); packs of ~200 materials are the
  target (ADR 0029).
- A chunk without mixed cells costs nothing more on disk or on the wire.
- No item duplication once items exist (I1, INV-24).
- Reuse the existing storage, codec, migration and protocol procedures.

## Considered options

1. **A second paletted layer per chunk** holding the second part of mixed cells only.
2. **One combined state id per material pair** (39,800 ids at 200 materials, 61 % of a world's
   lifetime ids; generated lazily would break ADR 0009 and prediction).
3. **A block entity / side table** per mixed cell (what the mods do; a second save, sync and
   prediction path; block entities do not exist yet).
4. **A sub-voxel grid** (Chisels & Bits, Vintage Story microblocks: ~512 bytes per cell).

## Decision

Chosen option: **halves as ordinary states, the second part in a second layer per chunk
(option 1)**, because it costs no world ids per pair, nothing for chunks without mixed cells,
and keeps every consumer on one cell-level query shared by both sides.

1. **Halves are states.** A `halves` field of the block file (a component in this ADR's first wording), on by
   default for every type whose default state is a `SOLID` full cube (`halves: false` opts out; `bedrock` opts out), adds a `part`
   property: `whole` (default, what is placed), and the six halves `down`, `up`, `north`,
   `south`, `east`, `west` (vertical halves now, the owner's answer of 2026-12-17). A half's
   shapes are the full cube's clipped to that half in the **world** frame, after the state's
   `axis`/`facing` turn (a lying log's lower half stays a horizontal slab); its appearance is
   the material's, cropped like a slab's side. Shaped blocks forming parts (stairs) get the
   same `part` values, their shape clipped to the half (a north stair's `up` part is its upper
   step's quarter, its `down` part its lower step); an empty clip is no state. A type past 64
   states is refused at load with its position. The hand-written `cobblestone_slab` is retired
   for `cobblestone[part=down]` (old test worlds are not kept).
2. **A cell holds one or two parts.** Layer 0 is the cell's block as today; a chunk gains an
   optional second `ChunkStorage` layer, absent until a mixed cell exists, holding the second
   part. A cell is normalized by one pure function: the second part is air or a part opposite
   the first (`down`+`up`, `north`+`south`, `east`+`west`), the two never intersect, and two
   halves of one type are the `whole` state. `VoxelWorld::cell`/`set_cell` read and write a
   `CellValue`; collision, selection, support, occlusion and corners read the union of the
   parts.
3. **Placement fills the free half** (an amendment to ADR 0035, in the shared resolver): a full
   block clicked on a half's open face becomes the half of its material filling it; a stair
   becomes its part clipped to that half (on a bottom slab, its upper step: the slab is the
   missing step in its own material; under a top slab, its lower step); a half placed there
   stays a half; a block with no halves (a plant, a torch) is refused there. The aim names the
   aimed cell as today; a second click on a now-full cell is `TargetChanged`.
4. **Breaking takes one part**, the one the hit lies on (`part_at`, a pure function of the
   cell and the hit in 1/256): `Edit::Break` carries the hit (protocol v15), the server refuses
   a hit on no present part; a `whole` block always breaks whole (no way to get two halves
   from one block). The other part stays, normalized.
5. **Items count material in halves** (the owner's answer): a full block is two halves; filling
   a free half with a full block consumes one half and gives the other back, or half items
   exist from the start (I1 decides the item form, never the rule).
6. **Persistence and the wire carry the layer as a separate optional payload**: the chunk codec,
   `MAX_ENCODED_CHUNK_LEN` and the committed `chunk.data` CHECK stay; a new migration adds
   `chunk.parts BLOB NULL` with its own length CHECK, another `chunk_edits.second` (the second
   part, 0 = air), so a journal row holds the whole cell value; `ChunkData` gains
   `parts: Option<ChunkPayload>`, `BlockChanged` becomes a cell change, `EditResult::Rejected`
   carries a cell (protocol v15, changelog, goldens, a fuzz target).

> Summary: in the context of cells that must hold two materials, each breakable, facing a world
> id budget that never shrinks and a client that must predict every edit, we choose halves as
> ordinary states and the second part in an optional second layer per chunk, read through one
> normalized cell value, to keep prediction exact and pairs free of ids, accepting a storage,
> wire and persistence change across about thirty files.

### Consequences

- Positive: any two materials pair at no id cost; chunks without mixed cells are unchanged in
  size; one mechanism a fluid layer (ADR 0017) can reuse with its own storage.
- Negative: a broad change (storage, codec boundary, persistence, wire, `VoxelWorld`, the padded
  sample, the client's pending edits); +7 ids per material with halves (≈ +1,400 at 200
  materials, within budget); protocol v15, two migrations.
- For agents and the code: a new cell-level API in `game_voxel`/`game_sim`; "one id per cell"
  code paths move to `cell`; new INVARIANTS entry: a cell is always normalized; a full block
  breaks whole.

### Confirmation

Steps, each behind its failing tests (the report's table): T1 halves (states, world-frame clip,
opt-out, 64-state check), T2 `CellValue`, normalize (proptest: idempotent, parts never
intersect, same type collapses to `whole`) and cell shapes, T3 fill and part breaking in the
resolver (targeting at y 127/128/129 identical on both sides, obstruction and corners per part),
T4 protocol v15 (hostile hits and payloads refused before allocation), T5 migrations (restart
restores a mixed cell, a crash keeps whole-or-nothing), T6 client (both meshers, the
`unit_faces` oracle on mixed cells, prediction equal to the server, a scripted run on the real
binary). Called into question if a 200-material pack's halves pass half the id budget, or if
a mixed-cell chunk's message exceeds what lightyear 0.31 delivers (measure before T4).

## Open points and references

Proposed defaults, for the owner to confirm with this ADR:
- a block without halves clicked on a half's open face: refused (decision 3);
- which types get halves: every `SOLID` full cube but `bedrock`, opt-out per type (6);
- the second layer is the fluid layer's mechanism with a separate storage (8);
- mining time per part, keyed by cell and part (9);
- no interior face between two parts; AO like a cube when the cell occludes all faces (10);
- a lone upper half floats, as top slabs do (11).

Not verified: how lightyear 0.31 handles a `ChunkData` of ~131 KB worst case (test before T4).
Light (B4) and drops (I1) follow their own ADRs. References: `reports/Cases à deux matériaux.md`
and its notes in `research_notes/Cases à deux matériaux/`; ADR 0005, 0009, 0012, 0024, 0033,
0034, 0035.

## Implementation notes

- **T1 (2026-12-18), automatic halves.** `part=whole` is left out of state keys
  (`game_voxel::IMPLICIT`): `mossholm:stone` stays the whole stone's key, so every world row
  and every name keeps its meaning (a stored row resolves exactly, never as a default filled
  in), and `mossholm:stone[part=down]` is its lower half; a key writing `part=whole` out names
  no state (one key per state). Automatic halves go to a full solid cube only while its
  states, seven times as many, stay within 64 and its longest key with `part=north` within
  the 96-byte name cap (no position is reported: there is nothing wrong with the file): a block valid before never becomes an error
  (`halves: true` past the cap is refused as too many states). `halves: false` opts a block
  out (the shipped `bedrock`); `halves: true` on a shaped block is refused until shaped parts
  (the stair rule, T3). Halves are not placeable yet, so the hand-written `cobblestone_slab`
  stays until T3 makes halves placeable, then is retired. No format change: `part` is an
  ordinary property, carried by the snapshot and the hash like any other. `part` is
  reserved for every block (a pack declaring its own `part` property, or naming it in
  `default` or `value_aliases`, is refused). Budgets: a cube takes seven ids instead of one
  (≈ 1,400 at 200 materials); a world opened by T1 appends the pack's halves once (+78 rows
  for the shipped pack), and its content hash changes (one warning). A world losing halves
  (a cube opting out or becoming shaped) warns at start-up, its half rows becoming whole
  blocks. `content-report --against` an earlier report marks every cube's shapes as changed.

