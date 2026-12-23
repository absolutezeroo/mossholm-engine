---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Proposed
date: 2026-12-22
decision-makers: the owner (asked for it on 2026-12-22: development only, never in a player build)
consulted: research agents (`reports/AI game control and bots.md`, `research_notes/AI game control and bots/`)
---

# ADR-0054: AI agents play the real client offscreen, through an MCP server over the debug channel

## Context and problem statement

The owner wants an AI agent to control the whole game while developing it, as horizon-rust/horizon allows. The debug channel of ADR 0027 already gives status, screenshots, keys, camera and menus, but an agent cannot read the world around the player, wait for a result, run a command or cancel a held key. It cannot break or place a block unless the game window is focused, which takes the computer away from the owner. How does an agent get full control without a second way into the game, and without a window?

## Decision drivers

- Development only: nothing of it in a player build (ADR 0027, INV-20).
- What an agent proves must hold for a player: the same input path, the same server checks, no protocol change (INV-01).
- The owner keeps using the computer while an agent plays.
- `stop` always works; no action leaves a key pressed.
- As few new crates and dependencies as the layering allows.

## Considered options

1. **Extend the ADR 0027 channel, run the client offscreen, and put a thin MCP program in front.**
2. Extend the channel only; agents keep using `curl` or a new `cargo xtask` CLI.
3. A headless agent client that speaks the protocol (an extended `game_bots`).
4. `bevy_brp_mcp`, the ready-made MCP server for Bevy's remote protocol.

## Decision

Chosen option: **1**.

- **Offscreen client.** A validated client setting starts the full client without winit: the camera draws into an image and a stand-in primary `Window` entity keeps the player's focus and grab code unchanged. `game/screenshot` captures that image. Break and place are supported in this mode; in an unfocused visible window they fail with a reason. There is no agent-only branch in the player's input path. This rests on a prototype (step A1 of `docs/specs/ai-control-and-bots.md`); if it fails, this ADR is revised before anything is built on it.
- **Start, then poll.** The transport keeps serving one short request at a time. An action answers with an id at once; its state, the numbered events and the waits are polled. Every action has a deadline in ticks, and `stop` cancels it and releases every injected key.
- **Results come from the server.** An edit is done only once the server accepted it. Refused by the client, refused by the server and never answered are three different results. Cells not loaded are never reported as air.
- **One new crate, `game_remote`.** Its library is the table of methods and their parameter types, without Bevy; `game_client` uses it under `debug_remote`. Its binary `game_mcp`, behind the feature `mcp`, serves about nine tools over stdio with `rmcp` (3.17.0, Apache-2.0, checked on crates.io on 2026-12-22), kept in one file. It outlives the game and reads the session token again at every call. No tool calls an arbitrary method. Text written by players is returned only in labelled data fields.
- **Navigation and tasks are a module**, `game_client/src/debug/agent/`, its core free of Bevy systems. The load-test bots stay a separate system (ADR 0030), so no second user justifies a crate.
- **Real time.** No action depends on a stopped world. Freezing with one clock shared by the client and the integrated server is tested apart (step F1).

> Summary: in the context of developing the game with AI agents, facing a channel that sees and does too little and needs a focused window, we choose to extend it, run the real client offscreen and serve it over MCP, to let an agent do what a player does without taking the computer, accepting one new crate, `rmcp` in a development tool, and a platform mode to maintain.

### Consequences

- Positive: one path into the game for `curl`, `fly-bench`, `menu-check` and MCP; the existing scripted runs can move offscreen; a session can become a replayable scenario.
- Negative: about ten new packages in a development program; `rmcp` had three major versions in 2026; bugs specific to a real window (focus, resize, vsync) stay invisible offscreen and keep a short manual check.
- For agents and the code: with step A4, `game_remote` gets its rows in `ALLOWED_DEPS`, `FORBIDDEN_DEPS`, the workspace map of `AGENTS.md` and `docs/ARCHITECTURE.md`, and a CI pass for the `mcp` feature. ADR 0027 is amended with step A3 (action ids, `stop`, a total deadline per connection). The skill `debug-running-game` follows each step.

### Confirmation

- `cargo xtask deps-check`: `game_remote` has no Bevy, and no shipped binary enables `debug_remote` or `mcp`.
- A test compares the table with the methods the game really registers.
- `cargo xtask menu-check` passes offscreen while another program has the focus.
- Called into question if the full client cannot run without winit, or if `rmcp`'s churn costs more than the few hundred lines of a hand-written server.

## Pros and cons of the options

### 1. Channel, offscreen client, MCP
- Pro: reuses the transport, its security checks and the player's code; images and typed arguments reach the agent directly.
- Con: a platform mode and a small program to maintain.

### 2. Channel and CLI only
- Pro: no new dependency.
- Con: `curl` already does it; no inline images; no cancellation tied to the agent's call; not what the owner asked for.

### 3. Headless protocol client
- Pro: light, no GPU.
- Con: no picture, no menus, no prediction or rendering: it cannot test what a player sees. Bots hold no world today.

### 4. `bevy_brp_mcp`
- Pro: exists.
- Con: depends on `bevy`, and expects Bevy's own transport and methods, which ADR 0027 replaced for security.

## Open points and references

- Not verified: the full client updating without winit; the chosen `rmcp` features compiling here; how Claude Code counts images against its output limit.
- For the owner: `rmcp`; committing `.mcp.json` and letting the MCP program start and stop the game; whether to build the freeze if F1 passes; commands that prepare a scene (teleport, set blocks), which would be cheats behind a capability.
- Horizon is LGPL: ideas from its public documentation only, no code.
- Plan: `docs/specs/ai-control-and-bots.md`.
