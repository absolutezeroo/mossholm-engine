---
# Possible statuses: Proposed | Accepted | Rejected | Deprecated | Superseded by ADR-XXXX
status: Accepted (2026-12-23)
date: 2026-12-22
decision-makers: the owner (options menu scope of 2026-12-22)
consulted: research `reports/In game options menu.md`
---

# ADR-0048: The options menu edits the client's settings live, and the game writes `client.ron` at runtime

## Context and problem statement

ADR 0020 reads `client.ron` once at start-up and rewrites it only then. The owner wants an options menu (2026-12-22) showing every setting of that file, applied at once, opened from the title and pause menus. So the game must change settings while it runs and write the file itself, without losing it, without writing what the environment forces, and without describing each setting twice. This amends ADR 0020 for the client's file.

## Decision

- Each `section!` field may carry menu metadata: label, unit, step, scale, page, level (player, advanced, developer) and apply mode (live, next session, restart). The menu's rows are generated from it; a field without it is a developer setting.
- Every change goes through one setter, checked by the file reader's own rule, that updates the running resource and the file layer together; reset and undo use it too.
- A setting forced by an environment variable is shown read-only, naming the variable, and never written.
- One writer saves `client.ron` off the main thread: the latest text wins, one write in flight, the existing atomic write, a bounded retry when Windows refuses the rename, a failure shown in the menu. A slider saves on release; the screen flushes on close and the app on exit. The `.bak` is made once per session; a file from a newer game or a read-only file is never written.

Rejected: hand-written screens (every setting described twice), Bevy reflection with a generic inspector (a debug UI, `Reflect` on every settings type).

### Consequences

- A setting appears in the menu by being declared once; the menu cannot accept a value the file would refuse.
- A few settings read once at start-up move to change detection to be live; the others are marked restart.
- Each save writes this process's whole view of the file: with two clients on one `client.ron`, the last to save wins. Accepted; a second client can use its own file (`VOXEL_CLIENT_CONFIG`).
- Tests: metadata on every field, ranges equal to the file's, coalesced writes, guards, an environment-forced value never written, `.bak` once, flush on exit. Details: `docs/specs/options-menu.md`.
