# The interface an LLM agent needs to fully control the game (development, tests, debugging)

State of 2026-12-22. Nothing was compiled or run. Local facts were read in this worktree (`tools/ai-control`, 92808d2a) and in the lightyear 0.31.0 and bevy_winit 0.20 sources of the local Cargo cache; paths are relative to the repository root. Horizon is LGPL: only its public docs were read, for ideas, no code. Papers marked (F) were read through a summarising fetch tool: figures come from the page, but quote the PDF before relying on a decimal.

Fixed by the owner: development only; the real client is driven through a player's inputs and intents; the server stays authoritative; no network protocol change.

## 1. What should be built? (recommendation)

### Takeaway
Keep ADR 0027's channel (loopback HTTP, token, dev feature) and add four things: compact text perception of the world, **awaited actions with typed results** that go through the player's own input path, **one numbered event log with a server-side wait**, and an **input journal** that can become a test. Stay in real time. Do not pause the world in this version.

### Cited Findings
- The closest existing system, Horizon, has this shape: one JSON object per command, typed error kinds, `wait-for`, `events --since`, `input-log`, recordings, and one command table that generates both the CLI and the MCP tools — [Horizon agent-control.md](https://raw.githubusercontent.com/horizon-rust/horizon/main/docs/agent-control.md), [command reference](https://raw.githubusercontent.com/horizon-rust/horizon/main/docs/horizon-ctl-commands.md)
- Anthropic advises "a few thoughtful tools targeting specific high-impact workflows"; too many or overlapping tools distract the agent. A concise reply cost 72 tokens against 206 for the detailed one — [Writing tools for agents](https://www.anthropic.com/engineering/writing-tools-for-agents) (F)
- Playwright's MCP README says coding agents may prefer a CLI: "CLI invocations are more token-efficient: they avoid loading large tool schemas" — [playwright-mcp](https://raw.githubusercontent.com/microsoft/playwright-mcp/main/README.md) (F)
- Repository rule: "A proof that bypasses the input path does not prove it". `game/menu fill` set text directly, and the text fields shipped unusable while every check was green — `docs/PITFALLS.md` §6

### Inferences
Proposed surface (names are suggestions):

| Family | Method | Notes |
|---|---|---|
| Perceive | `game/observe {detail}` | One compact snapshot: tick, screen/mode, player, aim, held block, nearby players, pending edits, last event `seq`, input owner. Default under about 300 tokens; `detail` adds the rest of `game/status` |
| | `game/cells {min,max}` or `{around,radius}` | Client-held cells (§3); bounded; unknown is never air |
| | `game/find {block,radius,limit}` | Nearest first, with distance and whether in reach |
| | `game/block {pos}` | The inspector's description of any held cell, not only the aimed one; plus light, fluid, chunk revision, predicted or confirmed |
| | `game/screenshot {name,width?,marks?}` | Existing, plus optional downscale, projected labels, and "file ready" as an event |
| Act | `game/act {do:…, timeout_ms}` | `look_at`, `move` (ticks), `goto`, `break`, `place`, `use`, `select`, `command`, `type`, `press` (action by name) |
| | `game/key`, `game/look`, `game/menu` | Kept: the low level, needed to test the input path itself |
| | `game/stop` | Cancels the running action and releases every injected key |
| Follow | `game/events {since,kinds,limit}` | Ring buffer, monotonic `seq`, explicit `lost` count |
| | `game/wait {until,since,timeout_ms}` | Condition or event; returns at once if already satisfied after `since` |
| Record | `game/record {start,stop}` | Input journal, events, state samples (§7) |

- Serve it first as JSON-RPC plus a thin `cargo xtask play <command>` CLI: the agents here already have a shell. An MCP adapter can be generated later from the same table; it is packaging, not design.
- Order of value: (1) working edits, commands and text without focus; (2) events, wait and stop; (3) cells, find and block; (4) awaited `break`/`place`/`look_at`/`select`; (5) journal; (6) `goto`; (7) marks on screenshots.

### Gaps
- No published measurement compares interface designs for *debugging* a voxel game. The evidence is from play benchmarks and browser automation, transferred by analogy.

## 2. How do existing systems compare?

### Takeaway
Systems that work give structured text state and mid-level actions that report completion or a reason. Screenshot plus raw keys is the weakest combination everywhere it was measured.

### Cited Findings

| System | Observation | Action level | Result, wait, pacing |
|---|---|---|---|
| [Horizon](https://raw.githubusercontent.com/horizon-rust/horizon/main/docs/agent-control.md) ([commands](https://raw.githubusercontent.com/horizon-rust/horizon/main/docs/horizon-ctl-commands.md)) | `state`, `looking-at`, `entities [RADIUS]`, `block`, `blocks` (box), `find-block`, `light`, `ui` widget tree, `screenshot` | Both: `key`, `mouse`, `move … SECONDS`, and `goto`, `break`, `place`, `interact`, `look-at`, `click ID` | Typed errors; defaults `goto` 60 s, `break` 30 s, `wait-for` 30 s; `stop`; `mcp --paced`; `/tick freeze` and `step` |
| [Mineflayer](https://raw.githubusercontent.com/PrismarineJS/mineflayer/master/docs/api.md) (F) | `blockAt` (null if not loaded), `findBlocks`, `blockAtCursor`, `entities` | `setControlState`, `lookAt`, `dig`, `placeBlock`, `activateBlock` | Promises; `placeBlock` "rejects as soon as the server refuses the placement"; events `blockUpdate`, `forcedMove`, `diggingAborted` |
| [mineflayer-pathfinder](https://raw.githubusercontent.com/PrismarineJS/mineflayer-pathfinder/master/readme.md) (F) | — | Goals: near, block, get-to-block, look-at-block, follow | Statuses `success`, `partial`, `timeout`, `noPath`; reset reasons include `stuck`, `place_error`, `chunk_loaded` |
| [Voyager](https://arxiv.org/html/2305.16291) (F) | Text: names of blocks within 32, entities, position, inventory; no vision | Generated JavaScript over Mineflayer | Environment feedback, execution errors, self-verification; removing self-verification cut discovered items by 73% |
| Mindcraft (F) | [Queries](https://raw.githubusercontent.com/mindcraft-bots/mindcraft/develop/src/agent/commands/queries.js): stats, nearby block types, `!locate`, `!scanBlocks` with a top-down map per layer up to 2,048 blocks, entities (at most six per type) | [Actions](https://raw.githubusercontent.com/mindcraft-bots/mindcraft/develop/src/agent/commands/actions.js): `!goTo`, `!collectBlocks`, `!placeHere`, `!stop` | One action runner with a timeout and an interrupt flag |
| [MineDojo](https://docs.minedojo.org/sections/core_api/obs_space.html) (F) | RGB frame, 3×3×3 voxels, inventory, position, light | Low level (from memory: a per-step action vector; not checked) | Step environment |
| [Factorio Learning Environment](https://arxiv.org/html/2503.09617) (F) | Program stdout/stderr, typed snapshots that may go stale | 23 typed methods (`move_to`, `place_entity`, `can_place_entity`, `nearest`…) | Typed exceptions with context; `sleep` |
| Gemini / Claude Plays Pokémon | [Gemini](https://rentry.co/gpp-about-20250612): screenshot with grid, RAM facts as text, textual minimap (F). [Both](https://www.lesswrong.com/posts/7mqp8uRnnPdbBzJZE/is-gemini-now-better-than-claude-at-pokemon): RAM facts and annotated screenshots (F, secondary) | Buttons plus a navigator (Claude) or a pathfinding sub-agent (Gemini) | Pausing while the model thinks: not stated in these sources |
| [bevy_brp_mcp](https://docs.rs/bevy_brp_mcp/latest/bevy_brp_mcp/) 0.24.1, Bevy 0.20 (F) | ECS queries, watch, screenshot, logs | Keys, text, mouse, gamepad, component mutation | Generic engine level, no gameplay notion |
| [Godot MCP Runtime](https://raw.githubusercontent.com/Erodenn/godot-mcp-runtime/main/README.md) (F) | Control tree, 960×540 preview, "likelyBlank" verdict | Batched key, mouse, UI and wait steps | Each input reports the control hit, signals fired and what changed on screen |
| [Unreal's official MCP](https://dev.epicgames.com/documentation/en-us/unreal-engine/unreal-mcp-in-unreal-editor) (F) | Editor toolsets, scene capture | Mostly authoring; play-in-editor not mentioned | One call at a time on the game thread; Experimental; no authentication |
| [Unity MCP](https://raw.githubusercontent.com/CoplayDev/unity-mcp/main/README.md) (F) | Scenes, assets, profiling | Authoring and tests ("48 focused MCP tool entrypoints") | Runtime control not verified (tool page returned 404) |

- Raw frontier VLMs without a harness: "effectively 0% task completion" on the Pokémon speedrun track; agents "struggle with basic localization, action-distance estimation, and objective detection" — [PokeAgent Challenge](https://arxiv.org/html/2603.15563) (F)
- FLE failure modes: placing entities too close or on top of each other; one run used the same API method wrongly for 78 contiguous steps — [FLE](https://arxiv.org/html/2503.09617) (F). In v0.3 most errors of the strongest model are "pragmatic" (97.7% for Claude Opus 4.1), not syntactic — [FLE 0.3](https://jackhopkins.github.io/factorio-learning-environment/versions/0.3.0.html) (F)

### Inferences
- "Pragmatic" errors are wrong beliefs about the world. The remedy is a reply that restates the world after the action (cell before and after, where the player ended), not more API documentation.
- Engine MCP servers solve another problem (authoring, ECS inspection). They confirm the transport choices of ADR 0027 but offer no model for gameplay control.

### Gaps
- Horizon documents reply schemas only for `status` and `hello` ("more follow, a group at a time"), so its `goto` and `break` failure details are unknown without reading LGPL code.
- No primary Anthropic description of the Claude Plays Pokémon harness was found.

## 3. Which perception works for an LLM?

### Takeaway
Text first, screenshot for what only pixels show. Prefer explicit coordinates and precomputed relations ("in reach", "2 east, 1 up"); use small labelled horizontal slices for shape; never ask the model to count along a big grid or rotate a frame of reference.

### Cited Findings
- Maze solving, explicit adjacency (coordinates) against a character grid, 5×5, chain of thought: Gemini-2.5-Flash 0.86 / 0.34, Claude-Haiku-4.5 0.78 / 0.26, DeepSeek-Chat 0.74 / 0.30; GPT-5-mini shows no gap (0.30 / 0.32). At 9×9, Haiku falls to 0.24 / 0.14 — [arXiv 2604.10690](https://arxiv.org/html/2604.10690) (F)
- ASCII grids degrade with size: accuracy loss 42.7% on average, up to 84% — [Stuck in the Matrix](https://arxiv.org/html/2510.20198v1) (F)
- Counterweight: models also struggle to identify "3D shapes from coordinate lists" and with "frames of reference relative to an embodied agent"; they compute a new heading, then "forget" it. The newest frontier model tested solved several tasks completely — [Grid Spatial Understanding](https://arxiv.org/html/2603.17333) (F)
- Turning the board into a text table raised Sokoban scores (o4-mini 1.3 to 5.3, Gemini 2.5 Pro 1.0 to 6.0, Claude 3.7 Sonnet 0.0 to 0.7, several others stayed at 0) — [lmgame-Bench](https://arxiv.org/html/2505.15146) (F)
- Adding images to text is not a uniform gain: GPT-4o 32.34 to 22.56, Claude 3.5 Sonnet 32.64 to 35.48 (average progress, %) — [BALROG](https://arxiv.org/html/2411.13543) (F)
- Coordinates drawn on images helped GPT-4V on spatial tasks: +13.3 points on average — [Scaffold](https://arxiv.org/html/2402.12058) (F, 2024 model)
- Claude image cost is ⌈w/28⌉ × ⌈h/28⌉ tokens: 1920×1080 = 2,691 on the high-resolution tier, 1,560 after downscaling on the standard tier — [Vision](https://platform.claude.com/docs/en/build-with-claude/vision). By that formula 1280×720 = 1,196 and 960×540 = 700 (computed)
- For fine targets, crop the region; Claude works best with absolute pixel coordinates — [Coordinates](https://platform.claude.com/docs/en/build-with-claude/vision-coordinates)
- Playwright: use the structured snapshot for actions by default, "this is better than screenshot"; `browser_find` is cheaper than a whole snapshot — [playwright-mcp](https://raw.githubusercontent.com/microsoft/playwright-mcp/main/README.md) (F)
- Today the channel exposes one world cell, the aimed one (`target`, `inspector.target`) — `crates/game_client/src/debug/remote/status.rs`

### Inferences
- **Cells.** Return, in one reply: (a) a summary (count per block key, highest solid cell under and in front of the player, free headroom); (b) slices by Y, top to bottom, only layers that are not uniform, with x along the header and z on each row in **absolute** coordinates, one symbol per block and a legend; (c) in `list` form, `pos key` lines for sparse things. Default 9×9×5, cap about 2,048 cells per call (Mindcraft's map limit).
- Example of a slice (separators keep one symbol per token as far as possible):

```
y=64  (north is -Z, up the page)   x: 10 11 12 13 14
z=-3                                  a  a  a  .  .
z=-2                                  a  P  .  .  b
z=-1                                  a  a  a  a  ?
legend: a=ns:block_a  b=ns:block_b  .=air  P=player feet  ?=not loaded
```

- Estimated cost: about 80 cells × 1 to 2 tokens plus headers, so 150 to 250 tokens a 9×9 layer and about 1,000 for five full layers; the same 405 cells as JSON objects would cost 10 to 20 times more. Estimates, not measured with a tokenizer.
- **States.** The key in the legend must be the full state key: half-cell, corner and connected states are exactly what gets debugged here. Mixed cells and fluids need their own legend entries.
- **Direction.** Always world axes (north -Z, east +X, already the convention). Add relative offsets computed by the game; never "left" or "right" alone.
- **Knowledge limit.** Read only what the client holds, and mark predicted cells apart from confirmed ones. A difference between `predicted` and `server` is a bug signal, so it must not be merged away.
- **Interface.** Extend `game/menu`'s named buttons, fields and rows to the console log, the notices and which element has focus. Names already exist and do not depend on the label.
- **Images.** Use them for light, shading, meshing holes, animation, layout. Offer a downscale (960×540 is enough for most checks), and optional marks: cell coordinates projected onto a few named cells, not a full grid, which would hide the rendering under test. Always return the text snapshot of the same frame beside it.
- **Aim.** After any look, return what the crosshair actually hits. Most placement mistakes are visible there before the click.

### Gaps
- No study was found of LLMs reading *3D voxel slices*; the layout is an extrapolation from 2D results. A cheap local test (10 questions on known scenes, two formats) would settle it.

## 4. Which actions, and what must they answer?

### Takeaway
Offer both levels. High-level actions must be compositions of real inputs (aim, wait for the target, press the bound action), return a verdict that separates the client's prediction from the server's answer, and be cancellable.

### Cited Findings
- Horizon's error kinds: `usage`, `unknown`, `state`, `busy`, `timeout`, `connection`, `denied`, `api`; "The message names what to do next" — [agent-control.md](https://raw.githubusercontent.com/horizon-rust/horizon/main/docs/agent-control.md)
- Playwright "auto-waits for all the relevant checks to pass and only then performs the requested action", else a `TimeoutError` — [Actionability](https://playwright.dev/docs/actionability) (F)
- Mouse precision is a model weakness: 100% on clicking a location, 10% and 0% on dragging (Sonnet 3.7, Gemini 2.5 Pro) — [VideoGameBench](https://arxiv.org/html/2505.18134) (F)
- The game already knows nearly every reason: `EditError` (`Cooldown`, `OutOfWorld`, `NotLoaded`, `BreakAir`, `Unbreakable`, `NotPlaceable`, `NoSupport`, `Occupied`, `ObstructedByPlayer`, `TargetChanged`, `NotInteractive`, `Stale`…) — `crates/game_sim/src/edit.rs`
- `EditTrace` keeps each click's prediction, resolver steps and answer (`NotSent`, `Awaiting`, `Accepted`, `Rejected`, `NoAnswer`, `ChunkReplaced`). The wire carries no refusal reason; the integrated server gives its own through an in-process mailbox — `crates/game_client/src/net/edit_trace.rs`, `crates/game_client/src/debug/edit_decisions.rs`
- Some clicks leave no trace at all: `predict_edit` returns early without a connection or when `predicted.is_full()`, and `edit_from_mouse` when the cursor is not grabbed or nothing is aimed — `crates/game_client/src/player/control.rs`
- Reach is 5 blocks, the edit cooldown 6 ticks (0.2 s at 30 Hz) — `crates/game_sim/src/edit.rs`
- `game/key` answers when the keys are *queued*, holds up to 60 s, and has no cancel — `crates/game_client/src/debug/remote/key.rs`, `remote_settings.rs`
- The channel handles requests "one at a time", with a 5 s answer timeout — `crates/game_client/src/debug/remote/http.rs`, `remote_settings.rs`

### Inferences
- **A blocking `wait` or action on today's transport would block `stop` and `status` too.** Either serve each connection on its own thread (a small bound, for example 4) or make actions asynchronous: `act` returns an `id`, `wait {action:id}` follows it in slices under the timeout. Do both: the id is needed for events anyway. This is the main change to the existing design.
- Result shape:

```json
{"action":17,"do":"place","outcome":"refused","by":"client","reason":"no_support",
 "aimed":{"pos":[12,64,-3],"face":"up","block":"ns:block_a"},
 "cell":{"pos":[12,65,-3],"before":"air","after":"air"},
 "ticks":[48210,48214],"events":[901,904],"hint":"aim at a face that offers support"}
```

- Outcomes: `done`, `refused` (`by`: `client` or `server`), `failed` (a precondition), `timeout`, `cancelled`, `interrupted` (a person took over, the session ended, the screen changed). For a remote server the reason is `not_sent_by_server`; never guess one.
- `place {pos}` should choose a visible face, aim, check that the shared resolver would write the asked cell, then press. Report the resolved destination: it can differ from the neighbour across the face (ADR 0035).
- `break {pos}`: breaking is instant today, so completion means "the server's ack arrived and the cell is as expected". Wait for the ack, not for the prediction.
- `goto`: version 1 walks straight with automatic jumps and a stuck detector (no progress for N ticks), and reports `arrived`, `stuck {at,blocked_by}`, `fell`, `unloaded` or `timeout`. A* over held cells comes later. It must never dig or place by itself: in a debug tool, a side effect on the world is a defect.
- Durations in **ticks**, not frames: movement advances per 30 Hz tick.
- One action owns the body at a time (`busy` otherwise). Every ending, error included, releases the keys.
- Inject by **action name** (`mossholm.forward`) resolved through the current keymap: a rebound key silently breaks a script written with `KeyW`. Keep physical keys for testing the bindings.

### Gaps
- Whether automatic step-up or jump assistance is enough for a straight-line `goto` on this terrain: to be tried.

## 5. Waiting, events and pacing

### Takeaway
One numbered event log, and waits that take `since`. Real time is right for this game today: nothing in the world attacks an idle player. Pausing a predicted, networked game without a protocol message is a trap already analysed in this repository.

### Cited Findings
- Horizon: `events --since SEQ` (newest 256), `wait-for … --since SEQ`: "Take `last` before an action, and wait with `--since`, so the action's event can't slip in before the wait" — [agent-control.md](https://raw.githubusercontent.com/horizon-rust/horizon/main/docs/agent-control.md)
- VideoGameBench: the best models complete 0.48% in real time and 1.6% on the paused Lite version; actions are "stale" when they land — [paper](https://arxiv.org/html/2505.18134) (F)
- Voyager unpauses for `step` and pauses afterwards ([bridge.py](https://raw.githubusercontent.com/MineDojo/Voyager/main/voyager/env/bridge.py), F), with a mod "Used to pause the server when waiting for GPT-4 to reply" ([mods](https://raw.githubusercontent.com/MineDojo/Voyager/main/installation/fabric_mods_install.md), F)
- Horizon's `--paced` opens the pause menu between calls; it applies to single player only and leaves a pause opened by a person, a LAN or a server world alone — [agent-control.md](https://raw.githubusercontent.com/horizon-rust/horizon/main/docs/agent-control.md)
- Here the pause menu does **not** freeze the simulation (planned as step P-1) — `crates/game_client/src/menu/pause.rs`
- lightyear 0.31.0: the client's estimate of the server tick advances with `Time<Real>` (`lightyear_sync/src/timeline/remote.rs`); an error over `max_error_margin` = 10 ticks (333 ms at 30 Hz) snaps with a resync (`timeline/sync.rs`); inputs more than 64 ticks ahead are dropped (`lightyear_inputs/src/server.rs`)
- The repository's own conclusion: a frozen server makes the client predict ahead, resync, then roll back, and single steps have the same problem; a correct freeze needs a server-to-client message — `reports/Debug tooling.md`, step D4
- The in-process link has no silence timeout, and a test covers a 4 s client stall that keeps the session — `crates/game_client/src/net/connection.rs`, `crates/game/src/integrated/tests.rs`

### Inferences
- **Do not pause now.** A freeze by message is a protocol change, which is excluded. Pausing `Time<Virtual>` alone does not stop lightyear's `Time<Real>` estimate. Stopping both threads would also stop the client frames that serve the channel.
- The need is small: no health, hunger or creature code was found in `game_sim` or `game_protocol`. What moves alone is fluid, collapses, falling and other players. Revisit with P-1 or when creatures arrive.
- What replaces a pause: actions that end by themselves; conditions evaluated in the game every tick, not by polling; a tick on every reply; and, for exact timing, the headless harness with manual time (§7).
- **Event ring**: about 1,024 entries, `{seq, tick, t_ms, kind, data}`, `seq` never reset during the process, session changes being events. If `since` is older than the oldest entry, answer `lost: N`; never skip silently.
- **Kinds**, all already observable in the client: `screen`, `phase`, `notice`, `session_end`, `chunk_loaded` / `chunk_unloaded` (counted, not one each), `block_changed` (within a radius, with `cause: own|other`), `edit_predicted`, `edit_answered`, `command_reply`, `player_joined` / `player_left`, `collapse`, `landed`, `mode_changed`, `abilities_changed`, `resync` or `rollback`, `log` (warn and error), `screenshot_ready`, `action_ended`, `user_input`. `StructureCollapsed` and `CommandReply` already reach `net/world_sync.rs`.
- **Wait conditions**: `event`, `screen`, `phase`, `world_ready` (in game, player present, mesh queue empty, no pending edit), `cell {pos,is}`, `on_ground`, `still`, `ticks`, `action`. `world_ready` alone replaces the polling loops of `fly-bench` and `menu-check`.
- Prefer long waits to repeated `status` calls: each poll costs the model a full turn.

### Gaps
- Whether rollbacks are exposed cheaply by lightyear for an event was not checked.
- The behaviour of the "stop both threads" variant was not tried.

## 6. Sharing the machine with a person, and window focus

### Takeaway
Editing requires a focused window with a grabbed cursor today, so an agent cannot reliably break or place while the owner works in another window. Decouple the agent's clicks from the OS grab, tag every input with its origin, and stop when a person takes over.

### Cited Findings
- `edit_from_mouse` ignores clicks unless `grab_mode != None`; `grab_cursor` grabs only when `window.focused`, and releases as soon as focus is lost — `crates/game_client/src/player/control.rs`, `player/camera.rs`
- While grabbed, any real mouse motion turns the player's camera (`mouse_look`), so it disturbs an agent's aim — `player/camera.rs`
- Unfocused, `WinitSettings::game()` updates at 60 Hz at most (bevy_winit 0.20 `winit_config.rs`); fine for control, wrong for frame measurements
- A minimized window "probably stops rendering, not verified" — `.agents/skills/debug-running-game/SKILL.md`
- Horizon: a window an agent opens asks for no focus and never takes the system pointer until a person presses a mouse button inside it; each input carries `user`, `agent` or `game`; a person's input pushes a `user-input` event; local input is held back during replays — [agent-control.md](https://raw.githubusercontent.com/horizon-rust/horizon/main/docs/agent-control.md)
- Godot MCP Runtime's hidden-window mode "does not guarantee the game never takes keyboard focus" — [README](https://raw.githubusercontent.com/Erodenn/godot-mcp-runtime/main/README.md) (F)

### Inferences
- Add a "virtual grab" resource owned by the channel (feature `debug_remote` only): the player's controls accept clicks when the cursor is grabbed **or** the agent holds control. Do not fake `CursorOptions`: Bevy would then take the real pointer.
- Control modes: `shared` (default: both inputs work, a person's input is reported and interrupts the running action) and `exclusive` (local input ignored during a recorded run, with a visible banner; one key always gives control back).
- Injected events use the same Bevy messages as real ones, so the origin must be recorded where they are injected; it cannot be found afterwards.
- Option for later: start the window unfocused when launched by a script. Captures work unfocused.

### Gaps
- Not verified on Windows: rendering of a fully covered window, `Window::focused = false` at creation, off-screen captures.

## 7. From an agent session to a regression test

### Takeaway
Record inputs by tick with their origin, plus events and state samples. Use the replay on the real binary as *evidence*, and convert the scenario to the headless harness for the *test*. Do not promise an exact replay of a windowed, networked session.

### Cited Findings
- Horizon's recording: world copy, `inputs.jsonl` with ticks, `state.jsonl` every second, `events.jsonl`, `session.json`, bundled in a zip. Its replay is "best effort", "not frame-perfect and only makes sense on the same build and machine"; `state.jsonl` "is the oracle". `chat` and `command` lines are not replayed — [agent-control.md](https://raw.githubusercontent.com/horizon-rust/horizon/main/docs/agent-control.md)
- Horizon keeps animation and the world still so that before/after captures compare pixel for pixel on one GPU and driver, with a list of exceptions — same source, "Repeatable screenshots"
- FLE lets agents add runtime assertions to verify themselves — [FLE](https://arxiv.org/html/2503.09617) (F)
- `game_sim` is deterministic (INV-05) — `docs/INVARIANTS.md`. Headless client and server tests exist (`crates/game_client/src/net/tests/harness.rs`, `crates/game/src/integrated/tests.rs`), and manual time (`TimeUpdateStrategy::ManualInstant`) already drives a client and a server in `crates/game_bots/tests/one_bot.rs`
- The skill already requires it: "The channel finds bugs; it does not prove fixes" — `.agents/skills/debug-running-game/SKILL.md` §6

### Inferences
- **Two files, two purposes.** `journal.jsonl`: everything that happened (raw inputs, look, origin, events). `scenario.ron`: a short *intent* script an agent or a person can edit, with assertions:

```
world: (seed: 12345, cheats: true),
steps: [ Wait(WorldReady), Select("ns:block_a"), LookAt((12,64,-3), Up), Place,
         Expect(Cell((12,65,-3), "ns:block_a")), Expect(NoEvent("log", level: Error)) ]
```

- Replay intents and wait on conditions, not timings: that survives a slower machine, as `duration_ms` does not.
- The same scenario should run on two drivers: the real client through the channel (`cargo xtask scenario run`, evidence with screenshots), and a headless client with the integrated server (nextest). That requires the action layer (`look_at`, `place`, `wait`) to be a plain module acting on `ActionState`, camera and world, with the HTTP methods as a thin shell. This is also the natural meeting point with modular bots.
- Bots cannot run it as they are: a bot holds no world and no content (`crates/game_bots/src/lib.rs`), so it cannot aim or check a cell.
- Evidence folder per run: scenario, journal, events, first and last snapshot, screenshots, log, build and content hash, verdict. Use throwaway worlds, as `menu-check` and `fly-bench` do.
- Report the *first* divergence (tick, field, expected, got) instead of a final "failed".
- Screenshots go to a human or an agent's eye, not to a pixel assertion, until time-driven animation can be fixed to a tick.

### Gaps
- No engineering article on turning LLM sessions into game regression tests was found; the design is assembled from Horizon and from this repository's practice.

## 8. What can a player do today, and what does the channel miss?

### Takeaway
Movement, looking, menus and simple clicks are covered. Missing: commands and their replies, free text, the mouse wheel, editing without focus, choosing a block by name, seeing any cell but the aimed one, seeing other players, and following what happened.

### Cited Findings
Sources: `crates/game_client/src/input/action.rs`, `player/control.rs`, `player/camera.rs`, `player/aim.rs`, `player/input_gate.rs`, `console.rs`, `menu/*.rs`, `debug.rs`, `debug/remote/*.rs`, `crates/game_protocol/src/{edit,input,world}.rs`, `crates/game_server/src/commands/*.rs`. "Do" = the channel can perform it, "See" = it can observe the result as data.

| Player ability | Do | See | Remark |
|---|---|---|---|
| Walk, strafe, sprint, sneak, jump | yes, `game/key` | partly | No completion signal; sneak and sprint not in `status` |
| Turn the view | yes, `game/look` | yaw only | **Pitch limited to -80..60 although first person, the default, allows ±89**: cannot look straight down or up. `status.facing` has no pitch |
| Fly (double tap), up, down | yes, by timing two taps | yes | No direct "fly on" |
| Fly speed (wheel) | yes, `game/fly` | yes | |
| Noclip | yes, `game/fly` | yes | Sets the wish without going through `/noclip` |
| Zoom in third person (wheel) | **no** | **no** | No wheel injection |
| First / third person (F5) | yes, key | **no** | View not in `status` |
| Break a block, or a part of a mixed cell | focus and grab needed | yes, `inspector.edits` | First click may only grab the cursor |
| Place a block (sneak: vertical half, no interaction) | focus and grab needed | yes, `inspector.edits` | Resolver steps included |
| Interact (blocks with a transition) | focus and grab needed | yes, `inspector.edits` | |
| Choose a block (1-9, E, Q) | yes, keys | `holding` | **The list of placeable blocks is not exposed**; past the ninth, only step by step |
| Open the console | yes, T | **no** | Console state not exposed |
| Type and send a command | **no** | **no** | Injected keys carry no text (`text: None`), and the console field is not a `UiField`, so `fill` cannot reach it |
| Read replies, completion, command history | **no** | **no** | Screenshot only |
| Commands available: `help`, `whoami`, `noclip`, `pour`, `drain`, `role`, `grant`, `revoke`, `remember` | **no** | **no** | **There is no teleport, give, set-block or time command**: scenes cannot be prepared quickly |
| Title, worlds (create, play, delete), pause, leave, quit | yes, `game/menu` | yes | The reply shows the state *before* the action |
| Fill form fields | bypass, `fill` | **no** | Field contents not returned; the typing path is not exercised |
| Options: rows, tabs, reset, undo, display confirmation | yes, `set`, `activate` | yes | Bypasses sliders, cyclers and key capture |
| Rebind a key by pressing it | not verified | row value | Scripts using physical keys then break |
| Pack settings and pack keys | yes, as rows and keys | rows | Pack actions not listed |
| Join by address, access code, LAN list | yes | buttons and notice | |
| Open to LAN | yes | **no** | Address and code shown in the menu only |
| Click or drag at a screen position, scroll a list, move focus | buttons only | **no** | No pointer motion |
| Debug chords F3+1, 2, 4, G, B, C, H, F, N; F3; F4 | yes, chords | partly | Which views are on is not exposed; F3+C goes to the log |
| Free camera | yes, `game/camera` | yes | Aiming is off meanwhile |

What a player *sees* and the channel does not report as data: any cell other than the aimed one; other players (position, look); light at a cell (`TerrainLight::light` exists); fluids; falling structures; the biome against a remote server (present in single player as `server.biome`); messages, notices outside menus, and the log.

- `game/status` already returns `inspector.target` and `inspector.edits`, but the skill does not mention them — `debug/remote/status.rs` against `SKILL.md`

### Inferences
Smallest fixes with the largest effect:
1. `game/look`: use `OrbitCamera::pitch_range()` instead of the third-person constants; add pitch and view to `status`.
2. A console line sent through the console's own submit path, with the reply matched by `request_id` (the client already does the matching).
3. Injected keys that carry text and a logical key, so real typing is tested (PITFALLS §6).
4. The virtual grab of §6.
5. `select` by block key, and the list of placeable keys.
6. Document `inspector` in the skill.
7. Scene preparation: with no protocol change, new server commands (`/tp`, `/setblock`, `/fill`) are possible, since the client sends a raw line and "new commands… never change these types" (`crates/game_protocol/src/command.rs`). They are cheats, need a capability and belong to the owner's decision. Without them, every scenario must walk and place by hand.

### Gaps
- Not checked: whether injected Tab, Enter and arrows drive the menus' focus navigation, and whether key capture accepts injected keys.

## 9. Risks to settle at design time

### Takeaway
The main dangers are a tool that lies (says "done" on a prediction), one that proves nothing (bypasses the input path), and one that widens the attack surface.

### Cited Findings
- Channel rules to keep: loopback only, token, no mutating built-in, methods added with `add_method`, tunables in `RemoteSettings` — `docs/adr/0027-local-agent-debug-channel.md`
- Horizon marks other people's text (chat, names, logs) as untrusted data for the agent — [agent-control.md](https://raw.githubusercontent.com/horizon-rust/horizon/main/docs/agent-control.md)
- INV-18 and INV-21: the client never names a chunk nor receives the seed — `docs/INVARIANTS.md`

### Inferences
- High-level actions must reuse `break_edit`, `place_edit` and `predict_edit` through the bound action, never send an `EditRequest` of their own.
- `cells` reads the client's `VoxelWorld` only. A server-side reading ("what does the server hold here?") is valuable for desync bugs, but single player only and labelled as such.
- Command replies, player names and log lines are data: put them in their own fields and say so in the skill.
- Bound everything: cells per call, events kept, wait duration, concurrent requests.
- ADR 0027 needs an amendment: it lists the methods, and concurrency changes. The method-table test must follow.
- Write as tests first: wait with an event that fired before the call; ring overflow; two actions at once; session ending during an action; a person clicking during `goto`; stop while a chord is half pressed; edit refused by the client, by the server, and never answered.

### Gaps
- The cost of the event ring and of cell reads on the frame is unmeasured; expected small, to be checked with `game/profile`.
