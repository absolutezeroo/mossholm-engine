---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-23)
date: 2026-12-22
decision-makers: the owner (chose bevy_enhanced_input on 2026-12-22)
consulted: research `reports/In game options menu.md`, `research_notes/In game options menu/input_rebinding.md`
---

# ADR-0049: Client input goes through bevy_enhanced_input actions, with bindings stored in the game's own format

## Context and problem statement

The client reads hard-coded physical `KeyCode`s in many systems. The owner wants every gameplay key rebindable from the options menu (ADR 0048), which needs actions between keys and systems, stored bindings, conflicts and resets, without touching the wire or the simulation.

## Decision

- Gameplay input goes through **bevy_enhanced_input** (0.27, Bevy 0.20) actions, in one context per input state (in game, menus). The owner chose it over the research's recommendation of a small own layer, for its conditions (hold, tap, chord) and future gamepad support.
- The actions fill today's `MoveInput` bits and the client's own triggers: the wire (`input_native`), the server and `PROTOCOL_VERSION` are unchanged. lightyear's `input_bei` feature is refused: it changes the network format.
- Bindings are stored in a `keys` section of `client.ron` in the game's format: per action up to two slots, each a physical key, a mouse button, a wheel direction or nothing; defaults in code, the file keeping only the player's changes, a bad entry reset to its default with a warning. They are translated into the crate's bindings at load and on change, so the file never depends on the crate.
- Debug chords (F3 + key), F4 and the console's logical "/" stay outside the rebindable set in v1. Key labels come from key events seen, falling back to the US name (no OS call, no `unsafe`).

Rejected: an own layer (conditions and gamepads to write ourselves), leafwing-input-manager (heavier, no rebinding example), lightyear's input features (network format change).

### Consequences

- A new workspace dependency, checked by `cargo deny`, that followed Bevy 0.20 six days late.
- No system reads a gameplay `KeyCode` directly any more.
- Tests: today's controls reproduced action by action, AZERTY by physical position, a bad entry recovers, conflicts both ways. Open: whether the fly double tap is a crate condition or stays the game's timer.

## Amendment of 2026-12-31: controllers

An action has its buttons of a controller beside its keys, each device its own list (`keys.pads` in `client.ron`, `pads` in a pack's `client_actions.ron`), so that who changes a key keeps the button. The menus' own keys stay keys: in the interface a controller presses them, which one place translates (`player::pad`). Reasons: `docs/specs/keys-and-pads.md`.
