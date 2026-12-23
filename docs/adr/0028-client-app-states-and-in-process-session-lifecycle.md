---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-23)
date: 2026-12-12
decision-makers: the owner
consulted: research agents (reports/First game menu M0.md)
---

# ADR-0028: Client app states and in-process session lifecycle

## Context and problem statement

The owner asked on 2026-12-12 for a first menu (step M0): a title screen with Solo (list and create worlds, then play), Multiplayer (join an address) and, from a solo game, Open to LAN. Basic, but built so no large refactor follows. Today the `game` binary opens its world and starts the integrated server before the window, the client connects once and never leaves a session (N8 decision D16 deferred in-process reconnection), and nothing in the client knows "menu" from "in game". The question: how does the client move between the title, a session and back, within one process, and who owns the integrated server's life?

## Decision drivers

- One code path: a solo session, a network session and a LAN guest's session go through the same states and the same reset (ADR 0018: no shortcut for the host).
- Never block the window: opening, generating, saving and closing a world are blocking work.
- No leak between sessions: the next session must start from exactly the state of a fresh app.
- Small, testable headless: each piece checked without a window.
- Bevy 0.20.1 and lightyear 0.31.0 as they are, verified in their sources (the report's citations).

## Considered options

1. **Top-level `AppState` with sub-states** (`Title`, `Session`, `Leaving`; `ClientPhase` a sub-state of `Session`), a new lightyear client entity per session, the integrated server as a runtime resource whose thread owns its world from open to close.
2. **One flat state enum** mixing menu screens and connection phases.
3. **Restart the process between sessions** (no in-process reset).

## Decision

Chosen option: **1**, because it keeps the connection phases (`ClientPhase`, step N8-5) intact under a session, lets each plugin reset what it owns when the session ends, and keeps blocking work on the server thread.

> Summary: in the context of a client that must go from a title menu to a solo, network or LAN session and back without restarting, facing lightyear's per-session client state and blocking world I/O, we choose a three-level Bevy state graph with an explicit session reset and a runtime integrated server owning its world, to achieve one code path with no leak between sessions and a window that never freezes, accepting a dozen resources to reset by hand and a "Saving world" screen on quit.

### Consequences

- Positive: solo, network and LAN share the flow; a session's end is one transition; the menu can show errors instead of exiting; LAN guests (ADR 0018) reuse the same pieces.
- Negative: every client plugin must reset what it owns at `OnExit(AppState::Session)` (a resource-snapshot test is the net); quitting waits for the final save on screen.
- What changes for agents and the code:
  - `AppState { Title (default), Session, Leaving }`; `MenuScreen` sub-state of `Title`; `ClientPhase` a sub-state of `Session`, still derived every frame by `follow_phase` (which runs only in `Session`: a system reading an absent state panics); a computed `Loading` state (`Connecting | AwaitingAnnounce | LoadingContent`); `Pause` sub-state of `ClientPhase::InGame`. Transitions with `set_if_different` (renamed from `set_if_neq` in 0.20). UI roots and session entities carry `DespawnOnExit`. No state-scoped resources exist in 0.20.1: session resources are reset by systems in a `SessionReset` set.
  - A new lightyear `Client` entity per session (its connect token expires; a crossbeam pair cannot be reused); leaving triggers `Disconnect` while linked and despawns the entity the next frame (the disconnect packets leave in that frame's `PostUpdate`; skipping it makes a quick rejoin fail with `ClientIdInUse` for about 3 s). lightyear resets its own state on `Disconnected` (replicated entities, receivers, timelines); the game resets the rest (the report's audit: `VoxelWorld`, `WorldInbox`, `ChunkRevisions`, `PredictedEdits`, `MeshQueue` tasks, chunk entities, `Appearances`, `SelectedBlock`, `TargetedBlock`, input latches, connection resources).
  - Gameplay input runs only while `Pause` is `Running` and no text field has focus (`ButtonInput` is not cleared by text fields).
  - The integrated server is started at runtime from the menu; its thread opens the world (lock, database), generates the spawn area, runs, saves and closes the world, and reports progress on a channel; `Leaving` polls `JoinHandle::is_finished()` behind a "Saving world" screen, never joining on the main thread before it is done; `main` keeps a slot to stop a running server when the window closes. A start error returns to the title with a notice, never exits the game.
  - World management (list, create, delete) is a store in `game_server` with no Bevy and no UI; the menu sends requests, `game` adapts them on `IoTaskPool`.
  - The menu uses Bevy 0.20's own widgets (`bevy_ui_widgets`: `Button`/`Activate`, `TextInput`, `ListBox`, `ModalDialog`; `bevy_input_focus`), wrapped in a small in-house kit; never the deprecated `bevy_ui::Interaction`/`Button`, no egui.

### Confirmation

Headless tests (no window): the state graph never panics in `Title`; two sessions in a row in one client app (connect, leave, reconnect) end with the same resources as a fresh app; two worlds in a row in the `game` binary's tests with the lock released and the thread joined; a lost session returns to the title with a notice; keys typed in a focused field move nothing. Called into question if lightyear 0.31.0 cannot run two sessions in one process cleanly (then: a process restart behind the menu, option 3).

## Pros and cons of the options

### 1. Three-level state graph, new client per session, runtime server
- Pro: the N8 phases stay as they are; one reset point; no blocking on the main thread.
- Con: the reset must be complete (audited, tested).

### 2. One flat state enum
- Pro: fewer types.
- Con: menu screens and connection phases change for different reasons and at different times; the flat enum would be set from both the UI and `follow_phase`, which races (the N8-5 lesson: derive the phase, never set it from events).

### 3. Restart the process between sessions
- Pro: no reset to get right.
- Con: slow, loses the window and settings state, and leaves LAN guests and the host on different paths.

## Open points and references

- Unverified until the M0 tests run: two lightyear sessions in one process without warnings; a paused server clock and lightyear's time sync (solo pause, step P-1).
- Owner decisions (16, all accepted on 2026-12-12 as recommended): `reports/First game menu M0.md`, section "Open decisions for the owner". Among them: a display name in `world.ron` version 2, digit-only seeds, a per-user worlds folder for `game`, a rendered "Saving world" screen, Multiplayer shown but disabled without `dev`, the standalone client starting at the title with an auto-join when `connect_addr` is set.
- Implementation note (step M0-5, 2026-12-12): the display name of decision 3 needs no `world.ron` version 2. Version 1 already has a `name` field (the folder name at creation, never checked against anything), so the display name goes there: no new key (`deny_unknown_fields` is unaffected), old worlds show their folder name, older builds still open new worlds. `name` is a label, never an identity: a world is named by its folder. Renaming still needs a mutable place (an ADR 0020 amendment).
- Related: ADR 0012 (pre-game phases), ADR 0018 (integrated server and LAN, amended the same day), ADR 0020 (configuration, `default_worlds_dir`).

## Amendment of 2026-12-22: the options screen

The options menu (ADR 0048) is one screen reached from two places: `MenuScreen::Options` (a sub-state of `AppState::Title`) and `Pause::Options` (a sub-state of the in-game pause), both mapping to a computed `OptionsOpen` state that spawns and despawns the screen, so its code exists once. Escape goes back one level (a key capture, then a tab's sub-page, then the screen it came from) and never resumes the game from Options. The pause does not freeze the simulation (step P-1), so a setting changed from the pause applies to the running world. Plan: `docs/specs/options-menu.md` stage O-4.
