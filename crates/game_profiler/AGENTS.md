# game_profiler: local rules

Where the time goes, in the ordinary build (ADR 0077): `Measure` (a named scope), `Pool` (a thread
pool: busy, waiting, given up), `Journey` (an item from stage to stage, its waits apart from its
work) and `capture` (a recording between two moments, written as a Perfetto file and as a page of
text). How each works is in its `//!` doc.

- **Std only, no Bevy, no `unsafe`.** It reads the clock: `game_sim`, `game_voxel` and
  `game_worldgen` never use it (INV-05, INV-21); their callers measure around them.
- **Names are fixed text of the code, values are numbers.** No function takes free text about what
  is measured: a player's name, an address, a token or a path has no way into a capture. Never add
  one that does.
- **Off costs one atomic load** for a scope. Pools and journeys always count (a few operations per
  task or item, never per cell): their gauges would be wrong if they started half way.
- A scope is for work of 10 µs and more, never inside a loop over cells: two clock reads and a lock
  nobody else holds cost tens of nanoseconds.
- An item's stages are recorded once, by its owner, when it ends: with why it was wanted and how it
  ended. "Finished" is not "used": a result thrown away has an ending of its own.
- What a capture lost is written in it. Never hide a limit that was reached.
- The field numbers of `perfetto.rs` are Perfetto's public format: change them only against its
  `.proto` files, and open the file with `trace_processor` after a change.
