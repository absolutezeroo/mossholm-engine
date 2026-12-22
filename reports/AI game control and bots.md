# Give agents the game, bots modules

An AI agent can drive the whole game for development by **extending the debug channel the repository already has** (ADR 0027), not by building a second system. The real client runs with no window, the agent acts through the player's own input path, long actions are started then polled, and a thin MCP server exposes about nine tools over stdio, which is how Horizon does it. This needs **one new crate, not three**: `game_remote`, holding the method table and, behind a Cargo feature, the MCP program. Navigation and tasks become a pure module of `game_client` compiled only with `debug_remote`, since bots and the AI player stay two systems and nothing else would use a crate. Version 1 plays in real time. Freezing the world looks feasible with one clock shared by client and server, a design the repository's earlier refusal did not examine, but nobody has run it, so it stays a separate go/no-go test. The load-test bots become modular with one trait, one file per behaviour and one ordered list, **after a golden test has locked today's decisions**. A load-test scenario must also declare what it has to exercise: the reported 100-bot baseline shows `fluid_steps` at 0, so it says nothing about flowing fluids. The largest unknown is whether the full client updates without a window at all, which is why that prototype comes before any high-level action.

**How to read this report.** It synthesizes five research notes of 2026-12-22, checked against the source of this worktree (`tools/ai-control`, 92808d2a). Nothing was compiled or run. A statement with a link was read in source or in a cited page. *Inferred* marks reasoning. **Not verified** marks what nobody has checked. Figures credited to "the fluids session" were reported by that session and not reproduced here. Horizon and Baritone are LGPL: only their public documentation informed this report, and no code may be copied.

## One crate and one module cover both the agent and MCP

### What exists already

The channel serves nine `game/*` methods over loopback HTTP with a per-session token, compiled only with the dev feature `debug_remote` ([remote.rs](../crates/game_client/src/debug/remote.rs), [ADR 0027](../docs/adr/0027-local-agent-debug-channel.md)). Horizon has the same shape: a local control socket, one command table, a CLI, and `horizon-ctl mcp` serving those commands over MCP stdio. It also offers `--offscreen` and `--headless` starts, `stop`, `wait-for` and numbered events ([Horizon agent-control.md](https://raw.githubusercontent.com/horizon-rust/horizon/main/docs/agent-control.md)). The gap is in capabilities, not in architecture.

### The target

```
Claude Code ──stdio──> game_mcp (bin of game_remote, feature `mcp`)
                          │  bounded waits, images, launch and stop of the game
                          │  loopback HTTP + token, one short request at a time
                          v
game --features debug_remote   (offscreen: image target, stand-in window)
  debug/remote/*   methods: thin shells over the method table
  debug/agent/*    pure: stand, edge, search, follow, aim, task
  player input path: actions, camera, edit_from_mouse, predict_edit
                          │  unchanged protocol
                          v
integrated or remote server (authoritative, unchanged)
```

### Where shared code lives

| Candidate | Verdict | Reason |
|---|---|---|
| Navigation crate `game_agent` | **No: a module**, `crates/game_client/src/debug/agent/` | The note justified a crate by two users, the client and later the bots. The owner's decision removes the second one. `game_client` may already use everything the module needs ([ALLOWED_DEPS](../crates/xtask/src/main.rs)) |
| Bevy-free crate for the method table | **Yes**: the library of `game_remote` | The MCP program needs the parameter types. Taking them from `game_client` would link Bevy and wgpu into a small tool |
| Separate MCP crate | **No: a binary of the same package**, `required-features = ["mcp"]` | `rmcp` and tokio stay optional dependencies that the game never enables |

The module has practical advantages. The edit builders and the aiming ray it needs are already in the client ([aim.rs](../crates/game_client/src/player/aim.rs)), so nothing moves. The local CI run already executes `game_client` tests filtered on `debug::` with this feature ([main.rs:405-440](../crates/xtask/src/main.rs)), so tests under `debug::agent::` are picked up. Keep the module's core free of Bevy systems: extracting a crate later is then mechanical.

`game_remote` needs a row in `ALLOWED_DEPS` with no workspace dependency, an entry in the row of `game_client` (optional, under `debug_remote`), and a `FORBIDDEN_DEPS` row against Bevy. Derive `schemars` schemas only under the `mcp` feature. *Inferred:* the game then gains no new external package, and workspace builds are not affected by the `serde/rc` feature that `rmcp` turns on. **Not verified:** the exact feature set was not compiled. `cargo clippy --workspace` skips a binary whose required features are off, so the local CI needs one explicit pass, as `debug_remote` already has.

## Five disagreements, five recommendations

| Question | Recommendation | Still unproven |
|---|---|---|
| Freeze between calls | Real time first; shared-clock freeze as a go/no-go test | Every freeze behaviour |
| MCP now or CLI first | MCP now, thin, with `rmcp`; no new CLI | Build of the feature set, images in practice |
| Shared code | One crate plus one module | Build cost, readability of schemas |
| Long actions | Start then poll, no concurrent transport | Polling cost on the frame |
| Edits without focus | The offscreen stand-in window; no virtual grab | The whole client running offscreen |

### Freezing: both notes are right, about different designs

Step D4 rejected freezing **the server's tick alone**. The client's estimate of the server tick then keeps running, passes the 10-tick error margin after a third of a second, and resynchronises ([Debug tooling.md:75](Debug%20tooling.md)). I confirmed the mechanism: the estimate advances by the delta of `Time<Real>` (lightyear_sync 0.31.0, `timeline/remote.rs`, `advance_remote_timeline`). That argument does not hold when both apps read **one** clock that stands still, because the delta is then zero on both sides. D4 never considered that case. Bevy provides the means with `TimeUpdateStrategy::ManualInstant` (bevy_time 0.20.1, `lib.rs`), and the repository's network tests already step client and server on one shared instant ([net/tests.rs:182](../crates/game_client/src/net/tests.rs)).

Reading the sources adds four constraints the notes missed or understated:

- **The server loop need not change for a freeze.** *Inferred:* a system in `First`, before Bevy's time system, can write the shared instant in each app. The integrated server's app is assembled in the `game` crate ([integrated.rs:617](../crates/game/src/integrated.rs)), so the hook stays out of `game_server`. The loop keeps running, so leaving while frozen still works.
- **"Step N" is exact on the server only.** lightyear applies a relative speed to the client's virtual time to stay in sync (`timeline/sync.rs`, `apply_relative_speed`), so one tick of shared time can give the client zero or two fixed steps. Promise N server ticks, never N client ticks.
- **A freeze is not perfectly still.** Edits, commands, streaming and generation run in the server's `Update`, not in the fixed step ([schedule.rs](../crates/game_server/src/schedule.rs)). An edit sent while frozen would apply at once. *Inferred:* the edit cooldown counts ticks, so only one would pass per freeze.
- **The clock must be opt-in at launch.** Telemetry measures frame time from `Time<Real>` ([telemetry.rs:87](../crates/game_client/src/debug/remote/telemetry.rs)), and `fly-bench` uses the same dev build. An always-on manual clock would change what it measures.

**Recommendation: ship version 1 in real time, and make no action depend on a freeze.** Nothing attacks an idle player today, so the need is precision (fluids, falls, mid-jump states) and not survival. Write the freeze test early, since it costs one headless test. If it passes, build `pace` for single player only and refuse it when a LAN guest is connected. If it fails, D4's conclusion stands and the headless harness remains the tool for exact timing.

### MCP now, because it was asked for and stays thin

A CLI first would be a detour. The channel already answers `curl`, and `xtask` already holds a client for `fly-bench` and `menu-check` ([rpc.rs](../crates/xtask/src/fly_bench/rpc.rs)). `xtask` is also deliberately free of dependencies ([Cargo.toml](../crates/xtask/Cargo.toml)), so it cannot host an MCP library. MCP adds what a shell lacks: inline screenshots, typed arguments, and cancellation that can call `stop`.

Use `rmcp` with default features off plus `server` and `transport-io`, without macros, and confined to one file. Version 3.17.0 is Apache-2.0 with a minimum Rust of 1.88 ([crates.io](https://crates.io/api/v1/crates/rmcp)). The alternative, an estimated 400 to 600 hand-written lines, would have to support two protocol eras: the 2026-07-28 revision removed the `initialize` handshake ([MCP changelog](https://modelcontextprotocol.io/specification/2026-07-28/changelog)), and Claude Code falls back to the older one when needed ([Claude Code MCP](https://code.claude.com/docs/en/mcp#mcp-client-runtimes)). The cost is churn: three major versions in 2026 ([rmcp changelog](https://github.com/modelcontextprotocol/rust-sdk/blob/main/CHANGELOG.md)).

The ready-made `bevy_brp_mcp` is not a shortcut: it depends on `bevy` ([crates.io](https://crates.io/crates/bevy_brp_mcp)) and targets Bevy's own remote protocol, while this channel has its own transport, token and method list.

Four rules follow from how Claude Code treats a stdio server:

- The server must outlive the game, because an exited server stays failed until someone reconnects it by hand ([Claude Code MCP](https://code.claude.com/docs/en/mcp#stdio-servers-that-exit-or-fail-to-start)). It re-reads the token file at each call, since the game writes a new token at each start ([http.rs](../crates/game_client/src/debug/remote/http.rs)).
- Its waits stay under two minutes, after which a call in the main conversation moves to the background ([Claude Code MCP](https://code.claude.com/docs/en/mcp#automatic-backgrounding-of-long-tool-calls)).
- Its tool list is static, whatever the game's state.
- `.mcp.json` points at an installed copy, not at the shared build folder. *Inferred:* Windows locks a running executable, so an open session would block another tree's rebuild.

Proposed tools: `session`, `observe`, `screenshot`, `act`, `wait_until`, `stop`, `menu`, `camera`, `measure`. Expose no "call any method" tool. Return text written by other players only in labelled data fields.

### Start then poll keeps `stop` available

The listener serves one connection at a time and waits up to 5 s for the game ([http.rs:345-470](../crates/game_client/src/debug/remote/http.rs), [remote_settings.rs](../crates/game_client/src/debug/remote_settings.rs)). A blocking action would therefore lock out `stop`. Threads would not solve the real limit: every handler runs on the main thread, once per frame, after `Last` ([remote.rs:15](../crates/game_client/src/debug/remote.rs)). If a frame is stuck, no transport can stop anything. **So `act` returns an id at once, `game/action {id}` reads its state, and every request lasts about one frame.** Waits work the same way: the game evaluates the condition each tick, and the MCP process polls.

`stop` works in every case only if these four rules hold:

1. It cancels the running action **and** releases every injected key, including a `game/key` hold. Holds last up to 60 s today and cannot be cancelled ([key.rs](../crates/game_client/src/debug/remote/key.rs)).
2. Every action carries its own deadline in ticks, so a dead agent never leaves a key pressed.
3. The game keeps the last results and numbered events, so a lost reply loses nothing.
4. Each connection gets a total deadline. Today's socket timeout applies per read, so a client that drips bytes can hold the listener longer.

Under a freeze, tick deadlines and `duration_ms` holds stand still. `stop` must act in the frame, not in the fixed step.

### Editing offscreen needs no new hook in the player's code

Break and place require a grabbed cursor ([control.rs:488](../crates/game_client/src/player/control.rs)), and grabbing requires a window that reports itself focused ([camera.rs:217](../crates/game_client/src/player/camera.rs)). Bevy's `Window` has `focused: true` by default (bevy_window 0.20.1, `window.rs:498`), and without winit nothing changes it. *Inferred:* the first injected click grabs, the next one edits, through exactly the code a player uses, and the desktop pointer never moves.

**Recommendation: agents edit in the offscreen mode, with no virtual grab.** The virtual grab would add an agent-only branch inside the player's input path, and the repository's own rule is that "a proof that bypasses the input path does not prove it" ([PITFALLS.md §6](../docs/PITFALLS.md)). In a visible window without the grab, `break` and `place` must fail with a clear reason. Reconsider if the prototype fails, or if the owner wants to watch an agent play in a visible window.

The stand-in must be a real `Window` entity: keyboard events bubble up to it, and the repository already recorded an endless loop with a fake one ([PITFALLS.md §2](../docs/PITFALLS.md)). The camera needs an image target and `IsDefaultUiCamera`, or no interface is drawn (bevy_ui 0.20.1, `ui_node.rs`). `game/screenshot` targets the primary window today ([screenshot.rs:90](../crates/game_client/src/debug/remote/screenshot.rs)) and must capture the camera's image instead. The run needs its own `client.ron`, with `window.remember` off, because the client saves the window's size and place ([placement.rs](../crates/game_client/src/video/placement.rs)).

## What a player can do that the channel cannot

| Player ability | Today | Fix |
|---|---|---|
| Look straight down or up | `game/look` stops at -80 and +60 degrees ([look.rs:66](../crates/game_client/src/debug/remote/look.rs)); first person, the default, allows 89 ([camera.rs:148](../crates/game_client/src/player/camera.rs)) | Use the camera's own range; report pitch and view |
| Break, place, interact | Needs focus and grab; no completion signal | Offscreen mode, then awaited actions |
| Type text in a field or the console | Injected keys carry no text ([key.rs:214](../crates/game_client/src/debug/remote/key.rs)) | `game/key text`, already planned as D5-7b ([ROADMAP](../docs/ROADMAP.md)) |
| Run a command and read its reply | Impossible | `game/console`, also D5-7b, through the console's submit path |
| Mouse wheel zoom, pointer motion, drag, scroll a list | Impossible | Wheel injection first; pointer only if a test needs it |
| Choose a block by name | Step by step past the ninth; the list is not exposed | `select {block}` and the placeable keys |
| Know what is around | Only the aimed cell | `cells`, `find`, `block` over what the client holds |
| See other players, light at a cell, fluids, falling structures | Screenshot only | Fields of `observe` and `block` |
| Notice what happened (chat replies, refusals, chunks, falls) | Nothing in order; edits only in `inspector.edits` | Numbered event ring with an explicit `lost` count |
| Read console, notices, field contents, LAN address and code | Screenshot, or partly through `game/menu` | Extend `game/menu`; keep the access code out of logs |
| Know that a key hold, a move or a screenshot has ended | Impossible; the screenshot path returns before the file exists | Action state and events |
| Fill a form as a player does | `fill` bypasses typing | Text injection, with one scripted run per widget |

**Not verified:** whether injected Tab, Enter and arrows drive menu focus, and whether key capture in the options accepts injected keys. A placement refused by a *remote* server carries no reason on the wire, so the tool must say `not_sent_by_server` and never guess ([edit_trace.rs](../crates/game_client/src/net/edit_trace.rs)).

**Perception.** Text comes first: absolute coordinates, a summary, and small slices by height with a legend. Unknown cells are never shown as air, and predicted cells are marked apart from confirmed ones. Screenshots serve light, shading and layout. The slice format is extrapolated from studies of 2D grids; a test of ten questions on known scenes would settle it.

**Actions.** They must compose real inputs: turn the camera, check what the crosshair hits, press the bound action. An edit is `done` only once the server has accepted it. For walking, plan with a budgeted A* over standing positions, and prove every edge that is not flat ground by running the real `step_player` forward. A hand-written movement model would drift from the simulation. `goto` never digs or places. The jump distances in the navigation note were computed by hand and need a test first.

## Modular bots: lock first, split, then demand proof of work

### The design

Adding a behaviour today means editing one central `match`, fields shared by every profile, a return type that knows only edits, and four named weights ([behaviour.rs](../crates/game_bots/src/behaviour.rs), [config.rs](../crates/game_bots/src/config.rs)). The replacement is a small object-safe trait with a pure `decide(seen, act)`, one file per behaviour holding its parameters and tests, and one ordered list that generates the enum, the mix and the configuration section. The harness owns sequence numbers, pacing, answers and counters, so a behaviour gets its metrics for free. Behaviour trees, one Bevy plugin per behaviour and automatic registration are rejected: a load test wants a fixed action rate and a stable order, not cleverness.

### Why the golden test comes first

A bot's decisions depend on the number and order of random draws. `Behaviour::new` draws a heading and an edit delay for **every** profile, including those that use neither ([behaviour.rs:92](../crates/game_bots/src/behaviour.rs)), and `Mix::pick` walks the weights in list order ([config.rs:81](../crates/game_bots/src/config.rs)). Removing a "useless" draw or sorting the list would silently change which bot does what. The golden file must go through `pick` and then the constructor, cover all profiles over thousands of ticks, and stay out of the refactor's diff.

### The baseline, and how to compare against it

The fluids session reports, for `voxel/foundation` at 73ddf6d2 with `cargo xtask load-test --bots 100 --threads 8 --seconds 180`:

| Tick p50 | Tick p99 | Tick max | Bots | `fluid_steps` |
|---|---|---|---|---|
| 8.60 ms | 15.77 ms | 52.2 ms (one slow tick, 42.9 ms of it in `receive`, cause not investigated) | kept up | 0 |

This is the "before" point for the refactor, with three cautions. The p99 sits just under the 16 ms budget, and the pass rule refuses any plateau tick over 33.3 ms ([analysis.rs:196](../crates/xtask/src/load_test/analysis.rs)), so if that 52.2 ms tick fell in the plateau the run counts as a **failure**: compare p50 and p99, not the verdict. Earlier runs saw about ±20 % noise on a shared machine ([lt8_runs.md](../research_notes/Server%20load%20testing%20with%20bots/lt8_runs.md)), so one run proves little. And the history in this worktree holds no load-test line, so these numbers exist only as reported. *Inferred:* the cleanest comparison runs old and new bots alternately, at least three times each, against the same server code, with the reported figures as a sanity check. The bots crate is unchanged between 73ddf6d2 and this branch.

### A scenario declares what it must exercise

The server already writes `fluid_steps`, `fluid_changes` and `fluid_waiting` in each interval row ([file.rs:433](../crates/game_server/src/metrics/file.rs)), but the verdict reads none of them. **A scenario should carry a `requires` list, and a run that misses it should fail**, with a message such as "measured nothing: `fluid_steps` rose by 0 on the plateau". A warning would be ignored. Three details matter:

- `fluid_steps` and `fluid_changes` count since the server started ([metrics.rs:139](../crates/game_server/src/metrics.rs)). The check must use the **increase over the plateau**, or a flow that ended during warm-up would pass. `fluid_waiting` is a level: check its maximum.
- A missing field reads as 0 today ([analysis.rs:72](../crates/xtask/src/load_test/analysis.rs)). An unknown counter name must be its own error.
- The same rule serves bots: "the `builder` behaviour had at least N edits accepted".

`xtask` cannot read RON, so let `game_bots --describe` print the resolved scenario as JSON: mix, requirements, rights needed, and a fingerprint. The fingerprint also repairs the history key, which holds only the configuration's file name ([load_test.rs:346](../crates/xtask/src/load_test.rs)), so an edited mix compares with its older self.

### Starting a large flow: pour, do not dig

| | `/pour` by a bot | Digging beside a sea |
|---|---|---|
| Rights | Capability `mossholm.fluid`, a cheat ([capability.rs](../crates/game_server/src/roles/capability.rs)) | None |
| World | Must allow cheats; throwaway only | Ordinary |
| What the bot must know | Nothing: it pours where it stands ([fluid.rs](../crates/game_server/src/commands/fluid.rs)) | Where the coast is. Bots hold no world, so this means a fixed seed and a scripted walk that breaks whenever generation changes |
| Control of size and moment | Good: number, place and tick of each source | Poor: one cell per edit, at most one edit per 6 ticks |
| Realism | Skips the edit path | Exercises edit, wake-up and flow together |

**Recommendation: `/pour` for measurement, digging later** as a check for a world-aware bot. The behaviour itself should be generic: it sends a configured command line at an interval, so the fluid's name stays in the scenario file and out of the engine's code.

Granting the right to that bot only takes some care. `admins` in `server.ron` does **not** work on a fresh world: numbers not yet given to a player are ignored at start ([startup.rs:64-87](../crates/game_server/src/startup.rs)). It would also give far more than one capability. The operator console does work: it accepts `/grant <player> mossholm.fluid <minutes>` on stdin for a player who is online ([console.rs](../crates/game_server/src/commands/console.rs), [permissions.rs](../crates/game_server/src/commands/permissions.rs)). The sequence, *inferred* from those sources:

1. The runner writes `allow_cheats: true` in the run's `server.ron`, only when the scenario asks for it.
2. The bot sends `/whoami`, whose reply contains its player number ([builtin.rs:76](../crates/game_server/src/commands/builtin.rs)), and writes that number in its stats file.
3. The runner sends the grant on the server's stdin. That stream is closed today ([fly_bench.rs:290](../crates/xtask/src/fly_bench.rs)) and must become a pipe.
4. The bot waits until the server's command list includes `pour`, then starts once the plateau has begun. It must not retry blindly: a link refused too often in a row is no longer answered ([limiter.rs](../crates/game_server/src/commands/limiter.rs)).

One source will not make a large flow. The defaults allow **256 fluid cells per tick in all but 32 per chunk** ([server.ron.example:209-214](../config/server.ron.example)), so filling the budget takes at least eight chunks flowing at once. The scenario needs several sources spread over chunks, from a walking bot or from a few individually granted ones. How many is to be measured.

## Ordered steps, each with its proof

The two tracks are independent and can alternate. Each step is meant as one small pull request. Load tests and visible runs need the owner's agreement first.

### Bots

| Step | Content | Proof | Needs |
|---|---|---|---|
| **B1** | Golden test of today's decisions, on unmodified code | Fails when one draw is removed, two entries are swapped, or numbering starts at 0 | none |
| **B2** | Make `--bots-config` absolute before starting the bots. The bots run inside the run folder ([load_test.rs:277](../crates/xtask/src/load_test.rs)) and open the path as given, so the command written in `crowd.ron` cannot find its file (read, not run) | Unit test on the arguments; `--dry-run` shows the absolute path | none |
| **B3** | Extract the trait, four files and the list; amend ADR 0030 | B1's file absent from the diff; alternating load tests, old against new bots, beside the reported baseline | B1 |
| **B4** | Harness: numbering, pace guard, answers, counters per behaviour | Every behaviour runs thousands of ticks with nothing held back; B1 still passes | B3 |
| **B5** | Open configuration, `--describe`, fingerprint in the plan key | Old files give the same bots; a comment edit keeps the fingerprint, a weight edit changes it | B4 |
| **B6** | `requires` and its verdict | Tests on sample rows: zero increase fails, warm-up-only flow fails, unknown counter is an error | B5 |
| **B7** | Command behaviour, scoped grant, `flow` scenario | In-process test: only the granted bot can pour. Then 100 bots with and without the flow, `fluid_steps` rising on the plateau, both ticks reported | B6 |
| **B8** | Coverage test: every client intent is sent by some behaviour or excused in writing | Adding a variant breaks the build; a stale excuse fails | B4 |
| **B9** | View distance, looks and far-view tile acks, off by default | Own scenario with its own `requires` | B6 |

If fluid measurement is urgent, B6 and B7 can directly follow B4. The fingerprint then comes after them, and the runner reads the requirements from a minimal `--describe`.

### AI control

| Step | Content | Proof | Needs |
|---|---|---|---|
| **A1** | **Windowless prototype** of the full client | See the list below; go/no-go | none |
| **A2** | Offscreen mode as a validated setting; screenshots from the camera's image | `menu-check` passes offscreen; `status`, look, keys and screenshot work while another program has focus | A1 |
| **A3** | `stop`, action ids, event ring, connection deadline; amend ADR 0027 | Tests: stop during a chord and a 60 s hold, two starts in one frame, session ending mid-action, ring overflow, an event fired before the wait | none |
| **A4** | `game_remote`: method table, parameter types, then `game_mcp` over today's methods | Every example parses; the table equals the registered methods; an agent opens a world, walks, takes a screenshot and stops | A2, A3, D2, D3 |
| **A5** | Full pitch range, view in `status`, text injection, console with replies | A typed `/whoami` returns its reply; a world name is typed key by key | A3 |
| **A6** | `observe`, `cells`, `find`, `block`, list of placeable blocks | Unknown is never air; bounds hold; frame cost read with `game/profile` | A3 |
| **A7** | `look_at`, `select`, `break`, `place`, `interact` | Headless tests with the real server: accepted, refused by each side, never answered; then one offscreen run | A2, A6 |
| **A8** | `goto` on flat ground, then steps, jumps and drops; `step_player` bench and jump-reach test first | Property test: the real simulation walks every returned path; every task ends | A7 |
| **A9** | Scenario files run both on the real client and headless in nextest | One past bug replayed as a test that fails without its fix | A7 |
| **F1** | Freeze test, headless, on the shared clock | 60 s still, then resume: no disconnection, no timeline shift, no long rollback; the server steps exactly N ticks | none (cheap, any time) |
| **F2** | `pace`: freeze, step, resume, single player only | Leave and quit while frozen both save; refused with a LAN guest; `stop` works while frozen | F1 passed, A3, D4 |

**A1 must show:** ten minutes of updates without a panic; terrain, character, HUD and menus all in the image, with colours matching a window capture; injected clicks that grab, break and place; no window, no focus taken, no pointer moved; and frame time against the windowed build. Terrain GPU tests already render this way ([gpu_tests.rs](../crates/game_client/src/terrain/gpu_tests.rs)), but the whole client has only been assembled without winit, never updated ([schedule/tests.rs](../crates/game_client/src/schedule/tests.rs)). If A1 fails, fall back to an unfocused visible window plus the virtual grab, and re-plan A2 and A7.

## Risks, open points and the owner's decisions

### Risks

| Risk | Guard |
|---|---|
| The tool reports success on a prediction | `done` only after the server's acknowledgement; the reply restates the cell before and after |
| The agent proves something a player cannot do | Only composed inputs; never an `EditRequest` of its own; line of sight required even though the server does not check it |
| Offscreen hides window-only bugs (focus, resize, vsync) | Keep a short windowed check by the owner for those flows |
| Text from other players steers an agent that also has a shell | Labelled data fields, capped length, never in descriptions or errors. Screenshots cannot be labelled |
| The dev channel reaches a player build | `game_remote` optional under `debug_remote`; extend `deps-check` to assert it |
| The bot refactor changes the load unnoticed | B1, the append-only list, alternating runs |
| A cheat right leaks into other scenarios | Cheats only in worlds whose scenario asks; one capability, one player, limited minutes |
| Offscreen runs load the machine | Cap the frame rate; stop only the game that the MCP server started |

### What remains unproven

- The full client updating without winit; pipelined rendering to an image; gamepad code without winit.
- Any freeze or step, including lightyear's other wall-clock reads, such as packet receive times and round-trip measurement.
- `rmcp`'s chosen features compiling here; how Claude Code counts an image against its output limit; whether it validates structured results.
- The costs of `step_player`, cell reads and the event ring.
- How many sources make a flow that fills the budget, and what that does to the tick at 100 bots.
- The cause of the 42.9 ms `receive` tick. An earlier 202 ms `receive` tick, at the first connection, was traced to a clock calibration and fixed ([lt8_runs.md](../research_notes/Server%20load%20testing%20with%20bots/lt8_runs.md)), so this is probably another cause (*inferred*).

### Decisions for the owner

| | Question | Recommended answer |
|---|---|---|
| **D1** | Should an agent also be able to play in a visible window while you use the computer? | **Not now.** Offscreen first; add it, with the virtual grab, only if you want to watch |
| **D2** | Accept `rmcp` and about ten new packages in a dev-only program? | **Yes**, confined to one file |
| **D3** | Commit `.mcp.json`, let the MCP server start and stop the game, and pre-approve its read-only tools in `.claude/`? | **Yes** to all three, offscreen starts only. The last one edits protected configuration |
| **D4** | Is a still world between calls worth building if F1 passes? | **Yes, after A7.** It helps with fluids and falls; nothing else waits for it |
| **D5** | Add commands to prepare scenes (teleport, set and fill blocks)? They would be cheats in the shipped server; none was found today, although a teleport capability is registered | **Teleport first**, as its own step. Block commands once two scenarios need them |

## Conclusion

The two halves of the request share less code than they seem to, but they share one rule: **a tool must prove it did what it claims.** For the agent, that means waiting for the server's answer instead of trusting a prediction. For the bots, it means a verdict that fails when the feature under test never ran. The baseline is the first case: a sound measurement of 100 players that says nothing about fluids, and nothing in its verdict would have told us.

Start with **B1, A1 and F1**. Together they need no new dependency and no change to player code beyond a prototype branch, and they answer the three questions on which the rest of the plan depends.
