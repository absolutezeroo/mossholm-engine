---
status: Proposed
date: 2026-12-25
decision-makers: the owner
consulted: Claude (research of 2026-12-25, `reports/Professional in game profiler.md`)
---

# ADR-0077: The game's own profiler records, and Perfetto shows

## Context and problem statement

When chunks come late in a fast flight, nothing said why. The mesh queue was one number, the
background threads were not measured, and nothing told a wait from work or a mesh shown from a mesh
thrown away. Each question cost a build with other features, a flight and a guess. What measures
the game must be in the build that is run, follow an item from thread to thread, and give data that
a person and an AI agent both read.

## Decision drivers

- One build for every measure: a rebuild of Bevy costs minutes.
- Threads, waits and items, not only systems.
- Little code to keep, no dependency that ties us to a viewer's version.
- Nothing about a player leaves the machine or enters a file.

## Considered options

1. Tracy (`trace_tracy`): Bevy's own integration, with a live viewer.
2. puffin and its viewer.
3. A recorder of our own, and Perfetto's viewer and SQL.

## Decision

Chosen option: **3**. The crate `game_profiler` (std only) records four things: named scopes
(`Measure`), thread pools (`Pool`), items from stage to stage (`Journey`) and queue lengths
(`count`). A capture between two moments is written as a Perfetto trace, in its protobuf format by
an encoder of our own of about a hundred lines, and as a page of text.

> Summary: in the context of finding why a frame or a chunk is late, facing measures spread over
> builds and tools, we choose to record in the game and to borrow the viewer, accepting to maintain a
> small recorder.

### Consequences

- Positive: any `debug_remote` build answers `game/capture`; `cargo xtask fly-bench --capture`
  prints why a flight went as it did; `cargo xtask profile --query` answers in SQL without a window.
- Negative: a scope is put by hand where the work is. A system without one is only seen with
  `game/profile` (Bevy's own spans), as before.
- The pools and journeys always count, in every build: a few operations per task or item.
- The scopes are a setting (`debug.profiler`), on in `debug_remote` builds, off for players.
- INV-05 and INV-21 hold: `game_sim`, `game_voxel` and `game_worldgen` do not depend on the crate;
  their callers measure around them.
- Privacy: a name is text of the code (`&'static str`) and a value is a number, so no function takes
  a player's name, an address or a token. A capture does hold chunk positions, which tell where a
  player went: it stays on the machine unless its owner sends it.

### Confirmation

The crate's tests read its Perfetto files back with a decoder of their own, and
`cargo xtask profile --query` opens a real one. `cargo xtask deps-check` holds who may use the
crate. If the scopes cost more than 1 % of a frame in a flight with them on against one with them
off, they are cut down before anything else.

## Pros and cons of the options

### Tracy
- Pro: the richest live view, GPU zones, locks.
- Con: a feature to build with; its files are read by one version of its own code; no notion of an
  item that goes from thread to thread.

### puffin
- Pro: small, a viewer in the game.
- Con: one global frame, no waits, no items.

### Our recorder and Perfetto
- Pro: one file for the timeline and for SQL; the format is documented and stable.
- Con: the timeline is a web page (it reads the file in the browser), and not live.

## Open points and references

- Whether players' builds keep the last seconds in memory for a report after a hitch: the owner's
  choice, not made.
- The server's half (tick, generation, compression) and per-system times without Bevy's `trace`.
- `reports/Professional in game profiler.md` and its notes.
