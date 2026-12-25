---
status: Accepted (2026-12-23)
date: 2026-12-07
decision-makers: project owner
consulted: Claude agent (report `reports/Modular content and voxel mods.md`)
---

# ADR-0009: Data-driven content, `BlockId` = id in the world's name→id table

> Direction approved by the owner on 2026-12-07. Accepted on 2026-12-23.

## Context and problem statement

The game must be moddable: blocks, then items, recipes and mobs must come from files, not from code. Today, what a block "is" is scattered across placeholders: `BEDROCK = BlockId(u16::MAX)`, `is_breakable` and `is_placeable` in `game_sim/src/edit.rs`, `is_solid` ("non-air") in `collision.rs`, `is_opaque` in the mesher, `block_color` and `GRASS`/`DIRT`/`STONE`/`SAND = BlockId(1..4)` in `game_client`. ADR 0005 writes "`BlockId(u16)`: global registry" without saying where the ids come from or how they survive a pack being added or removed. This semantics must be settled before writing the first saved world, because it freezes the disk format.

## Decision drivers

- Disk format stability: a saved chunk must stay readable when packs are added, removed or put back.
- Speed: `game_sim` and the mesher test a block flag in their inner loops.
- No content loss when a pack disappears.
- Determinism (INV-05): same set of packs, same ids.
- Simplicity for a solo developer: no remapping to maintain if it can be avoided.

## Considered options

1. Compiled global ids (`#[repr(u8)]` enum, Veloren style).
2. Names in each chunk's palette (Minecraft style): changes the chunk format of ADR 0005.
3. Ephemeral runtime ids + per-world name→id table, palettes remapped on load (Luanti style).
4. **Per-world, append-only name→id table, whose id is directly the runtime `BlockId`.**

## Decision

Chosen option: **4**.

- **Three identities per block.**
  - The **namespaced name** `namespace:path` (`core:stone`): stable identity in content files and in the database. Current rule of `is_valid_name` (`game_voxel`): two non-empty parts in `[a-z0-9_]`. The namespace is the pack id (ADR 0011). The `/` in the path, proposed by the report, is not accepted for now; adding it later is compatible (the rule widens).
  - The **world id**: a `BlockId(u16)`, assigned once and for all in a **per-world persisted name→id table**.
  - The **flags** `BlockFlags(u8)` (`SOLID`, `OPAQUE`, `BREAKABLE`, `PLACEABLE`, `UNKNOWN`), in a flat table indexed by `BlockId`: the only thing read by `game_sim` and the mesher.
    - Supplemented by ADR 0017 (2026-12-07): `LIQUID` flag (bit 5), for static water: not solid, not opaque, rendered translucent, passed through by aiming.
- **The world table is the `BlockId` space.** On startup, the server reads the persisted table, keeps every existing id, appends new names **at the end** in a deterministic order (pack load order, then sorted by name, never the order of a `HashMap`), and **never reuses an id**. No chunk palette is remapped: the codec of ADR 0005 and its goldens do not change.
- **`BlockId::AIR = 0` is the only fixed id**, reserved for `core:air` (`AIR_NAME`). It is the only block constant allowed in code outside tests.
- **Existing types** (`crates/game_voxel/src/registry.rs`, step A1): `BlockDef { name, flags, color }`; `BlockRegistry::new(defs)` gives `BlockId(i)` to `defs[i]` and rejects an empty list, a first block other than `core:air`, a duplicate, an invalid name or more than 65,536 entries (ids 0 to 65,535). The registry is immutable after construction. `flags(id)` returns `BlockFlags::UNKNOWN_BLOCK` for an id outside the table; `name(id)`, `color(id)` and `id_of(name)` return `Option`. The loader (ADR 0010) builds `defs` **in the order of the world table**, so the registry's ids are the table's.
- **"Unknown block" substitute.** A name in the table whose pack has disappeared keeps its id; the loader gives it a substitute definition: `UNKNOWN_BLOCK` flags (solid, opaque, `UNKNOWN`, neither breakable nor placeable), magenta colour, **same name**. The player does not fall through, the original block is neither broken nor duplicated, and putting the pack back restores the content without a migration (Luanti's `CONTENT_UNKNOWN` model).
- **Aliases (later, step B2)**: `"old:name" -> "new:name"` in the data; on startup, the new name takes over the old one's id. Not implemented as long as no rename requires it.
- **File format: RON.** All content structs carry `#[serde(deny_unknown_fields)]` (a typo is an error, not a default value); `#[serde(default)]` gives the values of a standard full cube. Validation in two passes: serde (syntax and types, with line and column) then a hand-written pass (names, namespace, duplicates, cap, cross-references) that **collects all errors** into a `thiserror` error. No variants or `parent` inheritance at first.
- **The base game is the `core` pack** (`content/core/pack.ron`, `blocks.ron`), loaded by exactly the same code as mods.
- **Items in the SQL database: stored by name.** An item row stores the name of its type (`text`), never a numeric id. Numeric ids are only used where size matters: chunk blobs and the network.
- **Persistence of the table** (step C1, skill `persistence-change`, falls under this ADR): `block_names(id integer PRIMARY KEY CHECK (id BETWEEN 0 AND 65535), name text UNIQUE NOT NULL)` (`integer` because `smallint` is signed and too small for a `u16`) and `world_packs(pack_id, version, hash)`. Loading and inserting new names in a single transaction, on startup, outside the tick.
- **No hot reload of gameplay data**: it would change the `BlockId`s and the prediction under the client's feet. Bevy hot reload stays reserved for client visuals, in dev.

> Summary: in the context of a moddable voxel game whose chunks are already saved as numeric ids, facing the risk of losing or corrupting blocks when packs change, we choose a per-world, append-only name→id table that directly provides the `BlockId`s, plus an "unknown" substitute that keeps the name, to get an unchanged chunk format and no content loss, accepting one world per server process and a cap of 65,536 ids over the whole life of the world.

### Consequences

- Positive: chunk codec, palettes and goldens of ADR 0005 unchanged; no remapping on load; removing then putting back a pack is lossless.
- Positive: a flag test costs an indexed access and a mask, like a `#[repr(u8)]` enum.
- Negative: a single world per server process (two worlds would have two tables).
- Negative: 65,536 ids over the whole life of the world, air included, since no id is reused (estimate: more than enough for this project; to be watched if third-party mods arrive in large numbers).
- **ADR 0005**: "`BlockId(u16)`: global registry" now means "id in the world's name→id table (this ADR)". Note added in ADR 0005.
- **ADR 0006**: an item's type is stored by name. Note added in ADR 0006.
- Code and agents:
  - the placeholders listed in the context disappear (steps A2, A3, A5); `game_sim` receives the registry as a `Resource` and only reads it; the mesher receives `&BlockRegistry` (insta snapshots possibly modified: human review);
  - a `BlockId` coming from the network or from a mod is validated by the registry (`name(id)` / `flags(id)`), never indexed directly (INV-03); an unknown id yields a typed error;
  - new invariant INV-16 (content as data, ids never reused) in `docs/INVARIANTS.md`; terms added to `docs/GLOSSARY.md`.

### Confirmation

- Unit tests and proptest of `registry.rs` (air at 0, id outside the table → `UNKNOWN_BLOCK`, name/id round trip, rejection of invalid registries): in place.
- Proptest of the assignment (step C1): existing ids never change, no id is reused, `core:air` stays 0, same input ⇒ same table.
- Server test (step C2): removing a pack keeps the ids and produces substitutes; putting it back restores the blocks.
- Review: no `BlockId(n)` constant other than `BlockId::AIR` outside tests (mechanical check to add to `cargo xtask`).
- To be called into question if a server must host several worlds in the same process, or if the table approaches 65,536 ids.

## Pros and cons of the options

### 1. Compiled global ids
- Pro: the fastest and simplest, no file to load.
- Con: no mod possible without recompiling; every block addition is a code change.

### 2. Names in each chunk's palette
- Pro: self-describing chunks, no global table.
- Con: changes the chunk format and its goldens (ADR 0005), bigger chunks, name resolution on every load.

### 3. Ephemeral ids + remapping on load
- Pro: proven model (Luanti), several worlds per process possible.
- Con: rewriting every palette on load and save; two id spaces that must never be confused.

### 4. World table = `BlockId` space
- Pro: no remapping, unchanged chunk format, unknown content preserved for free.
- Con: one world per process, cap of 65,536 ids over the whole life of the world.

## Open points and references

- Exact colour and rendering of the unknown substitute on the client side (magenta proposed).
- Allowing `/` in the path of names (`core:wood/oak`): to be decided when a family of blocks justifies it.
- Report `reports/Modular content and voxel mods.md` and notes `research_notes/Modular content and voxel mods/`; minecraft.wiki (*Chunk format*, *Registry data*, *Data component format*); Luanti `lua_api.md`, `world_format.md`, `mapblock.cpp`; Veloren `block.rs`.
- `ron` 0.12.3: verified on crates.io on 2026-12-07 (not yet in `[workspace.dependencies]`).

## Amendment of 2026-12-19 (ADR 0037): missing content is removed after a backup

The "unknown block" substitute stays what a world shows until a person decides: at every open,
the placeholders not yet removed are the world's **missing content**, and the world opens only
once they are removed (single player: a panel; dedicated server:
`--remove-missing-content=<token>`), after a verified `VACUUM INTO` backup. Removed blocks become
air; their `block_names` rows stay, so ids are never reused (INV-16 unchanged). "Removing then
putting back a pack is lossless" holds until a removal is accepted: after it, the pack gets its
ids back, not its blocks, and the backup is the way back. See ADR 0037.

## Amendment of 2026-12-25 (ADR 0072, Proposed): no `world_packs` table

The table `world_packs(pack_id, version, hash)` was never built. The packs a world plays with are
in its `world.ron` (`game_pack` and `packs`): they are needed before the database is opened.
