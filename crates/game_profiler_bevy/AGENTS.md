# game_profiler_bevy: local rules

Times every system of a Bevy app for `game_profiler` (ADR 0077), without Bevy's `trace` feature:
one build for playing and for measuring. The client calls it for its app and its render app, the
server for its own. How it works is in the `//!` doc of `src/lib.rs`.

- One function and nothing else: what a measure is belongs to `game_profiler`, which stays without
  Bevy; what is measured by hand belongs to the crate that does the work.
- A system is wrapped before its schedule first runs, never after: Bevy holds what it reads and
  writes from then on.
- Wrapped only when the profiler is on as the app starts: a player's game runs its own systems,
  untouched.
- Headless: never a rendering feature here, the server uses it.
- Never `unsafe`: what `AdapterSystem` does not let one measure (commands applied, run conditions,
  observers) is said not to be measured.
