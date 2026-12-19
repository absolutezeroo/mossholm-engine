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

1. **Halves are states.** A `halves` component, on by default for every type whose default
   state is a `SOLID` full cube (`halves: false` opts out; `bedrock` opts out), adds a `part`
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

## Amendment of 2026-12-18: slabs only, written slabs, vertical slabs

The owner narrowed the decision after T1 (automatic halves, commit 935b4ab, reverted by the
next commit): **only slabs change; everything else behaves as in Minecraft**.

- **Mixed slabs** stay: two slabs of different materials share one cell, each breakable on
  its own (the second layer per chunk of decision 2 holds the second slab, decisions 2, 4 and
  6 unchanged); two slabs of one material still make its `double` state.
- **Slabs come only from slab blocks a pack writes** (the `slab` trait, as `cobblestone_slab`
  today): no automatic halves, no `part` property (decision 1 withdrawn; `cobblestone_slab`
  stays).
- **No gap filling**: a full block, a stair or anything but a slab placed against a slab's
  empty half goes to the neighbouring cell, as in Minecraft (decision 3 withdrawn but for
  slabs: a slab clicked on another slab's open face fills that half, whatever its material).
- **Vertical slabs** are kept: the `slab` trait gains the four vertical halves (a slab
  against a side of its cell), with a placement rule to settle at its step.
- Items counted in halves (decision 5) holds for slabs: a slab is a half; a double slab or a
  mixed cell breaks into its slabs, never more.
- **M1 (2026-12-18), vertical slabs.** The `slab` trait's values are `bottom`, `top`, `double`,
  then `north`, `south`, `east`, `west` (appended: stored keys keep their meaning); a vertical
  half is the lower half turned so its bottom lies against that side, its texture turned with
  it. Sneaking (the movement's sneak key, left Ctrl; `PlaceAim::sneak`, protocol v14) while
  clicking a side places the vertical half against the clicked block, the owner's choice;
  otherwise placement is as before. Two halves of one slab on opposite sides make `double`,
  vertical ones included.
- **Protocol version (note of 2026-12-19, the owner's audit V4).** The decisions above name
  "protocol v15"; the changes were in fact folded into **v14**, which had never left the
  development machines: one version, its changelog entries, its goldens (`PROTOCOL_VERSION`
  is 14). The next change after v14 ships takes v15.


## Amendment of 2026-12-19 (ADR 0037): a half whose content is missing

A mixed cell whose half belongs to missing content is no valid cell (V4-1). Once its removal is
accepted (ADR 0037), the missing half becomes air and the cell is normalized: a missing second
half leaves the first as a single block, a missing first half lets the second become the single
block, both missing leave air. A chunk is never kept with such a pair: until the removal, the
world does not open.
