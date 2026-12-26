# game_work: local rules

How much work runs at once behind the frame (ADR 0089): `Places`, shared by the client's pools and,
in single player, by the server's. How it works is in the `//!` doc of `src/lib.rs`.

- **Std only, no Bevy, no `unsafe`.** It reads the clock (a turn's length is its cost): `game_sim`,
  `game_voxel` and `game_worldgen` never use it (INV-05).
- **Nobody blocks for a place.** A task without one gives its thread back and is woken later; the only
  way to take one from ordinary code is `Places::take`, which never waits.
- **A place is held while a task runs, never while it waits** for an answer (a database, another
  task).
- **No waker is called, replaced or dropped under the lock**: it may free a task, whose end takes the
  lock again.
- New work behind the frame that lasts more than a millisecond is a `Kind`, with its share; every
  kind gets its turn, whatever the others ask.
- The number of places comes from the settings (`meshing.background_places`), never from here.
