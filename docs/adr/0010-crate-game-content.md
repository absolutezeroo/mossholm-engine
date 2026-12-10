---
status: Proposed
date: 2026-12-07
decision-makers: project owner
consulted: Claude agent (report `reports/Modular content and voxel mods.md`)
---

# ADR-0010: `game_content` crate, pure and Bevy-free, for packs, ids and the content hash

> Direction approved by the owner on 2026-12-07. Status left at "Proposed": to be moved to "Accepted" after review.

## Context and problem statement

ADR 0009 makes content come from RON packs. Something has to read the manifests, resolve dependencies, validate definitions, assign the world table's ids and compute the content hash. This logic is pure and shared: the server runs it on startup, the client needs it to verify the received snapshot (ADR 0012) and for the local demo loop. The block registry types already live in `game_voxel` (the mesher needs them), but upcoming items and recipes do not belong there. The crate map of ADR 0001 provides no place for this code.

## Decision drivers

- Logic testable without Bevy or files (tests in a few seconds).
- Respect for the map: `game_voxel` without Bevy, `game_sim` without I/O, `game_protocol` limited to the wire format.
- Exact sharing between client and server (same hash, same validation).
- Few extra crates for a solo developer.

## Considered options

1. Put everything in `game_voxel`.
2. Put loading in `game_server` (and duplicate it on the client side).
3. **New `game_content` crate, without Bevy or I/O, depending on `game_voxel` only.**

## Decision

Chosen option: **3**.

- `crates/game_content` contains:
  - RON parsing of the `pack.ron` manifests and of definitions (`blocks.ron`, later `items.ron`, `recipes.ron`, mobs);
  - the validation that collects all errors (ADR 0009);
  - dependency resolution and load order (ADR 0011);
  - id assignment, the pure function `assign_ids(existing_table, definitions) -> table` (ADR 0009), and building the `Vec<BlockDef>` list passed to `BlockRegistry::new`, unknown substitutes included;
  - computing the **content hash** over the canonical encoding of the definitions (ADR 0012).
- **Allowed dependencies**: `game_voxel` only, among internal crates. Planned external ones: `serde`, `ron`, `semver`, `thiserror`, `postcard` and a hash crate (ADR 0012), declared in `[workspace.dependencies]` when first used (INV-14).
- **Forbidden**: Bevy, any I/O (files, network, clock). The binaries (`game_server`, `game_client`) read the files and pass `&str` (or bytes) to the pure functions.
- **May depend on `game_content`**: `game_sim`, `game_server`, `game_client`. Not `game_protocol` (the wire format does not know about packs), nor `game_persistence` (it stores the name→id table without needing the pack logic).
- The block registry **types** (`BlockRegistry`, `BlockFlags`, `BlockDef`, `AIR_NAME`) stay in `game_voxel`, because the mesher reads them and `game_voxel` depends on nothing.
- Crate creation: at step A4 of the plan (first parsing of `blocks.ron`), not before. The `cargo xtask deps-check` rule (`FORBIDDEN_DEPS` in `crates/xtask`) is updated in the step that creates the crate, not by this ADR.

> Summary: in the context of content loaded from packs by the server and verified by the client, facing a crate map that has no place for pure content logic, we create `game_content`, without Bevy or I/O, depending on `game_voxel` only, to get identical and testable loading on both sides, accepting one more crate.

### Consequences

- Positive: validation, load order and the hash are tested by fast unit tests and proptest, without Bevy.
- Positive: client and server share the same code for the hash: a mismatch is a bug, not an implementation divergence.
- Negative: one more crate to compile and to keep in the map.
- **ADR 0001**: the list of crates gains `game_content`. Note added in ADR 0001.
- Code and agents: `AGENTS.md` (workspace map) and `docs/ARCHITECTURE.md` (code map) are updated by this ADR; `crates/xtask` (`deps-check`) and `Cargo.toml` will be when the crate is created. The crate will have its own `AGENTS.md` (rules: no I/O, `deny_unknown_fields`, collected errors, no `HashMap` iteration).

### Confirmation

- `cargo xtask deps-check` (once updated) rejects Bevy in `game_content` and any dependency of `game_content` on an internal crate other than `game_voxel`.
- Review: no `std::fs`, `std::net` or clock in `game_content`.
- To be called into question if `game_content` stays limited to blocks after the inventory arrives: it could then be merged back into `game_voxel`.

## Pros and cons of the options

### 1. Everything in `game_voxel`
- Pro: no extra crate.
- Con: `game_voxel` (coordinates, chunks, meshing) takes on RON, semver, manifests, then items and recipes that have nothing to do with voxels.

### 2. Loading in `game_server`
- Pro: file reading and parsing in the same place.
- Con: the client needs the same hash and the same validation; the code would have to be duplicated or the client would have to depend on the server (forbidden).

## Open points and references

- Crate name: `game_content` proposed (consistent with `game_*`).
- `semver` 1.0.28, `ron` 0.12.3: verified on crates.io on 2026-12-07.
- Report `reports/Modular content and voxel mods.md`, section "Where each piece lives in the crate map".
