---
status: Accepted (2026-12-23)
date: 2026-12-07
decision-makers: project owner
---

# ADR-0001: Flat Cargo workspace with a virtual manifest, crates split by layer

## Context and problem statement

The game has a client, a server and shared code: simulation, protocol, voxels. It needs a split that keeps compilation fast (Bevy is heavy), makes the boundaries checkable and stays simple for a solo developer who is new to Rust.

## Decision drivers

- Compile time of the everyday loop (`cargo check -p …`).
- Layer boundaries checked by the compiler and CI rather than by discipline.
- Little maintenance of the structure.
- Upgrading Bevy in one go.

## Considered options

1. A single crate with `client/`, `server/`, `shared/` modules, and features.
2. Hierarchical workspace (`crates/shared/net/…`).
3. **Flat `crates/*` workspace with a virtual manifest** (recommended by matklad, author of rust-analyzer).

## Decision

Chosen option: **3**.
- Virtual manifest, `resolver = "3"`, `edition = "2024"`.
- Versions centralised in `[workspace.dependencies]`, lints in `[workspace.lints]`, metadata in `[workspace.package]`.
- Each folder has the exact name of its crate. Internal crates at `version = "0.0.0"`, `publish = false`.
- Automation in an `xtask` crate.

Crates:
- `game_voxel`, `game_protocol` (without Bevy);
- `game_content` (without Bevy or I/O, depends on `game_voxel` only): added by ADR 0010 (2026-12-07);
- `game_sim` (Bevy ECS without rendering);
- `game_net` (networking glue);
- `game_persistence` (without Bevy);
- `game_server`, `game_client` (binaries);
- `game` (the player's binary, client + integrated server; `game_client` and `game_server` also become libraries): added by ADR 0018 (2026-12-08);
- `xtask`.

> Summary: in the context of a client/server MMO in Bevy, facing the cost of compilation and the risk of coupling, we choose a flat, layered workspace to get checked boundaries and fast iterations, accepting a little ceremony (one `Cargo.toml` per crate).

### Consequences

- Positive:
  - the pure crates compile and test in a few seconds;
  - forbidden dependencies are detected by `cargo xtask deps-check`;
  - changing the networking library only touches `game_net`.
- Negative:
  - more files;
  - a shared type must live in the right crate (often `game_protocol` or `game_voxel`).
- Bevy is declared `default-features = false` at workspace level. Features are additive and a workspace dependency cannot be optional, so each crate enables its own.
- `unsafe_code = "forbid"` at workspace level. A crate that would need `unsafe` cannot override it: see INV-07.
- Rust 1.100 enables the `cargo::unused_dependencies` lint (warn): only declare a dependency when it is used.

### Confirmation

`cargo xtask deps-check` in CI. Every new crate goes through an update of this file and of `ARCHITECTURE.md`.

## Pros and cons of the options

### 1. Single crate
- Pro: simple at the start.
- Con: every change recompiles everything, Bevy with rendering ends up in the server, nothing checks the boundaries.

### 2. Hierarchical
- Pro: visual grouping.
- Con: the tree degrades over time, paths get long.

## Open points and references

- Should `game_worldgen` be split from `game_server` from the start? Proposal: no, do it when worldgen exceeds a few thousand lines.
- Is a `default-members` needed to exclude the client from server CI jobs? To be seen depending on CI time.
- matklad, *Large Rust Workspaces* (2021); Cargo Book, *Workspaces*.
